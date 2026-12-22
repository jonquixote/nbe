//! The master spectrum analyzer (SPEC v0.4.35 row 1; the operator's D1 of
//! 2026-12-06: "full compression control as they do on DAWs with graphs of
//! the hz spectrum").
//!
//! OFF by default (the operator's rule of 2026-12-07): while off, the audio
//! thread reads one atomic per block and does nothing else. While on, the
//! audio driver copies each master block, mixed to mono, into a ring
//! ([`AnalyzerRing::push`], after the render, never inside it); the tick
//! takes the last second ([`AnalyzerRing::latest`]) and computes the
//! spectrum off the audio thread ([`third_octave_dbfs`]). It reads the
//! program and never changes it.
//!
//! The spectrum is a Welch average: 8192-point Hann-windowed FFTs, half
//! overlapped, over the window, summed into the 30 ISO 266 third-octave
//! bands from 25 Hz to 20 kHz. A band reads the mean square of what falls
//! in it, in dB relative to a full-scale sine: a full-scale sine reads 0 in
//! its band.

/// The ISO 266 third-octave centres, Hz, 25 Hz to 20 kHz: the bands the tick
/// carries, in order (`masterSpectrumDb`).
pub const BAND_CENTRES_HZ: [f64; 30] = [
    25.0, 31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 500.0,
    630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0, 8000.0,
    10000.0, 12500.0, 16000.0, 20000.0,
];

/// The floor a band reads with nothing in it, dB.
pub const FLOOR_DB: f64 = -120.0;

/// One FFT: 171 ms at 48 kHz.
pub const FFT_N: usize = 8192;
const RING: usize = 65536;

/// The last [`RING`] mono samples the master bus played, newest last.
pub struct AnalyzerRing {
    buf: Vec<f32>,
    write: usize,
    filled: usize,
}

impl Default for AnalyzerRing {
    fn default() -> Self {
        Self {
            buf: vec![0.0; RING],
            write: 0,
            filled: 0,
        }
    }
}

impl AnalyzerRing {
    /// One interleaved stereo block, mixed to mono. Allocates nothing.
    pub fn push(&mut self, interleaved: &[f32]) {
        for [l, r] in interleaved.as_chunks::<2>().0 {
            self.buf[self.write] = 0.5 * (l + r);
            self.write = (self.write + 1) % RING;
        }
        self.filled = (self.filled + interleaved.len() / 2).min(RING);
    }

    /// Forget what was played (the analyzer switched on again).
    pub fn clear(&mut self) {
        self.filled = 0;
    }

    /// The last `n` samples played (fewer if fewer were), oldest first.
    pub fn latest(&self, n: usize) -> Vec<f32> {
        let n = n.min(self.filled);
        let start = (self.write + RING - n) % RING;
        (0..n).map(|i| self.buf[(start + i) % RING]).collect()
    }
}

/// In-place iterative radix-2 FFT; `re.len()` a power of two.
fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
        }
        len <<= 1;
    }
}

/// The 30 bands' levels, dB re a full-scale sine, of `samples` at
/// `sample_rate`; [`FLOOR_DB`] each when there are fewer than one FFT's worth.
pub fn third_octave_dbfs(samples: &[f32], sample_rate: u32) -> Vec<f64> {
    if samples.len() < FFT_N {
        return vec![FLOOR_DB; BAND_CENTRES_HZ.len()];
    }
    let window: Vec<f64> = (0..FFT_N)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / FFT_N as f64).cos())
        .collect();
    let w2: f64 = window.iter().map(|w| w * w).sum();
    let mut power = vec![0.0f64; FFT_N / 2 + 1];
    let mut frames = 0usize;
    let (mut re, mut im) = (vec![0.0; FFT_N], vec![0.0; FFT_N]);
    let mut start = samples.len() - FFT_N;
    loop {
        for i in 0..FFT_N {
            re[i] = samples[start + i] as f64 * window[i];
            im[i] = 0.0;
        }
        fft(&mut re, &mut im);
        for (k, p) in power.iter_mut().enumerate() {
            *p += re[k] * re[k] + im[k] * im[k];
        }
        frames += 1;
        if start < FFT_N / 2 {
            break;
        }
        start -= FFT_N / 2;
    }
    // Parseval with the window's energy: the one-sided bins' mean square.
    let scale = 2.0 / (FFT_N as f64 * w2 * frames as f64);
    let bin_hz = sample_rate as f64 / FFT_N as f64;
    let edge = 2f64.powf(1.0 / 6.0);
    BAND_CENTRES_HZ
        .iter()
        .map(|&fc| {
            let lo = ((fc / edge) / bin_hz).ceil() as usize;
            let hi = (((fc * edge) / bin_hz).floor() as usize).min(FFT_N / 2);
            // A band narrower than a bin (the lowest) takes its nearest bin.
            let (lo, hi) = if lo > hi {
                let k = (fc / bin_hz).round() as usize;
                (k, k)
            } else {
                (lo, hi)
            };
            let ms: f64 = power[lo..=hi].iter().sum::<f64>() * scale;
            // Re a full-scale sine's mean square, 1/2.
            (10.0 * (ms / 0.5).log10()).max(FLOOR_DB)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, amp: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (amp * (2.0 * std::f64::consts::PI * hz * i as f64 / 48_000.0).sin()) as f32)
            .collect()
    }

    /// A −10 dBFS sine at 1 kHz reads −10 in the 1 kHz band and nearly
    /// nothing two bands away; at 100 Hz, in the 100 Hz band.
    #[test]
    fn a_sine_lands_in_its_band_at_its_level() {
        for (hz, band) in [(1000.0, 16), (100.0, 6), (8000.0, 25)] {
            let s = third_octave_dbfs(&sine(hz, 10f64.powf(-0.5), 48_000), 48_000);
            assert!((s[band] - -10.0).abs() < 0.5, "{hz} Hz: {:.2}", s[band]);
            assert!(s[band - 2] < -40.0, "{hz} Hz two below: {:.2}", s[band - 2]);
            assert!(s[band + 2] < -40.0, "{hz} Hz two above: {:.2}", s[band + 2]);
            // A third-octave wide band: where bins are fine enough to tell,
            // the neighbours read nothing either.
            if hz >= 1000.0 {
                assert!(s[band - 1] < -40.0, "{hz} Hz one below: {:.2}", s[band - 1]);
                assert!(s[band + 1] < -40.0, "{hz} Hz one above: {:.2}", s[band + 1]);
            }
        }
    }

    /// Silence, and too little audio, read the floor.
    #[test]
    fn silence_and_too_little_read_the_floor() {
        assert!(third_octave_dbfs(&vec![0.0; 48_000], 48_000)
            .iter()
            .all(|&d| d == FLOOR_DB));
        assert!(third_octave_dbfs(&sine(1000.0, 0.5, 100), 48_000)
            .iter()
            .all(|&d| d == FLOOR_DB));
    }

    /// The ring keeps the newest, mixed to mono, and forgets on clear.
    #[test]
    fn the_ring() {
        let mut r = AnalyzerRing::default();
        r.push(&[1.0, 0.0, 0.5, 0.5, 0.0, -1.0]);
        assert_eq!(r.latest(10), vec![0.5, 0.5, -0.5]);
        assert_eq!(r.latest(2), vec![0.5, -0.5]);
        let big: Vec<f32> = (0..RING * 2 + 8).map(|i| i as f32).collect();
        r.push(&big);
        let last = r.latest(2);
        assert_eq!(last.len(), 2);
        assert!(last[1] > last[0]);
        r.clear();
        assert!(r.latest(10).is_empty());
    }
}
