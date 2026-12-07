//! The program's loudness and true peak (SPEC §8.2 #3 and #4; U7's meter,
//! the first part of the operator's ruling of 2026-12-06: "measure, warn and
//! auto-level").
//!
//! [`ProgramMeter`] reads what leaves the master limiter, the program itself:
//!
//! - **Loudness per ITU-R BS.1770-4.** K-weighting (the shelf and the
//!   high-pass, at 48 kHz, the recommendation's own coefficients), the mean
//!   square of each channel summed (L and R weigh 1.0), and
//!   `−0.691 + 10·log10` of that.
//!   - **Momentary:** the last 400 ms.
//!   - **Short-term:** the last 3 s.
//!   - **Integrated:** gated per BS.1770-4. Every 400 ms block, stepped
//!     100 ms (75 % overlap), above −70 LUFS counts. The mean of those, less
//!     10 LU, is the relative gate, and the integrated loudness is the mean of
//!     the blocks above both. It runs from the last [`ProgramMeter::reset_integrated`]
//!     (`show.load`, and each `record.start`).
//! - **True peak per BS.1770-4 Annex 2:** the limiter's own 4× interpolation
//!   filter (`limiter::interpolation_phases`), the highest point since the
//!   last [`ProgramMeter::take_true_peak`].
//!
//! Blocks below the absolute gate are kept as counts in a histogram of
//! 0.01 LU bins, so the integrated gate never needs the blocks themselves.
//! The relative gate falls on a bin's edge, so a block within 0.01 LU of it
//! may be counted on the wrong side. All state is allocated in
//! [`ProgramMeter::new`]; `process` allocates nothing and locks nothing
//! (§8.9: it runs inside `AudioGraph::render`).

use crate::audio::SAMPLE_RATE;
use crate::limiter::{interpolation_phases, PHASES, TAPS};

/// A reading the meter can't give yet: the window isn't full, or no block
/// has passed the gate (`nbe_protocol::NO_MEASUREMENT`'s value).
pub const NO_MEASUREMENT: f64 = -1.0;
/// The floor a momentary or short-term reading is clamped to: BS.1770-4's
/// absolute gate. Silence reads −70, never −∞ (JSON has no −∞).
pub const LUFS_FLOOR: f64 = -70.0;
/// The floor of a true-peak reading, the bus meters' own (`linear_to_db`).
pub const TRUE_PEAK_FLOOR_DBTP: f64 = -120.0;

/// BS.1770-4's gating step: 100 ms.
const STEP_MS: usize = 100;
/// The momentary window, in steps (400 ms), which is also the gating block.
const MOMENTARY_STEPS: usize = 4;
/// The short-term window, in steps (3 s).
const SHORT_TERM_STEPS: usize = 30;
/// The relative gate, below the absolute-gated mean.
const RELATIVE_GATE_LU: f64 = 10.0;
/// The integrated histogram: 0.01 LU bins from the absolute gate up to
/// +10 LUFS (a block louder than that is counted in the top bin).
const BIN_LU: f64 = 0.01;
const BINS: usize = 8000;

/// BS.1770-4's K-weighting at 48 kHz: stage 1, the shelf (the head's
/// acoustic effect), then stage 2, the RLB high-pass. Its Table 1 and 2.
const SHELF_B: [f64; 3] = [
    1.535_124_859_586_97,
    -2.691_696_189_406_38,
    1.198_392_810_852_85,
];
const SHELF_A: [f64; 2] = [-1.690_659_293_182_41, 0.732_480_774_215_85];
const HIGHPASS_B: [f64; 3] = [1.0, -2.0, 1.0];
const HIGHPASS_A: [f64; 2] = [-1.990_047_454_833_98, 0.990_072_250_366_21];

const _: () = assert!(
    SAMPLE_RATE == 48_000,
    "the K-weighting coefficients are 48 kHz's"
);

/// One biquad, direct form I.
#[derive(Clone, Copy, Default)]
struct Biquad {
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Biquad {
    fn run(&mut self, b: &[f64; 3], a: &[f64; 2], x: f64) -> f64 {
        let y = b[0] * x + b[1] * self.x1 + b[2] * self.x2 - a[0] * self.y1 - a[1] * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// One reading of the program, for the tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoudnessReading {
    pub momentary_lufs: f64,
    pub short_term_lufs: f64,
    pub integrated_lufs: f64,
}

impl LoudnessReading {
    pub const NONE: LoudnessReading = LoudnessReading {
        momentary_lufs: NO_MEASUREMENT,
        short_term_lufs: NO_MEASUREMENT,
        integrated_lufs: NO_MEASUREMENT,
    };
}

/// `−0.691 + 10·log10(z)`, the loudness of a summed mean square.
fn lufs(z: f64) -> f64 {
    if z <= 0.0 {
        f64::NEG_INFINITY
    } else {
        -0.691 + 10.0 * z.log10()
    }
}

/// The program meter: loudness per BS.1770-4 and true peak.
pub struct ProgramMeter {
    /// Each channel's K-weighting: the shelf, then the high-pass.
    k: [[Biquad; 2]; 2],
    step_len: usize,
    /// The K-weighted squares of this step, both channels summed.
    step_sum: f64,
    step_n: usize,
    /// The last `SHORT_TERM_STEPS` steps' mean squares.
    steps: [f64; SHORT_TERM_STEPS],
    steps_pos: usize,
    steps_seen: u64,
    reading: LoudnessReading,
    /// Gating blocks above the absolute gate, by 0.01 LU bin: how many, and
    /// their mean squares summed.
    bin_count: Vec<u64>,
    bin_power: Vec<f64>,
    gated_count: u64,
    gated_power: f64,
    /// The true-peak detector: the limiter's filter, its history per channel
    /// written twice so the newest `TAPS` are contiguous.
    phases: [[f64; TAPS]; PHASES],
    hist: [[f64; 2 * TAPS]; 2],
    hist_pos: usize,
    true_peak: f64,
}

impl Default for ProgramMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl ProgramMeter {
    pub fn new() -> Self {
        Self {
            k: [[Biquad::default(); 2]; 2],
            step_len: SAMPLE_RATE as usize * STEP_MS / 1000,
            step_sum: 0.0,
            step_n: 0,
            steps: [0.0; SHORT_TERM_STEPS],
            steps_pos: 0,
            steps_seen: 0,
            reading: LoudnessReading::NONE,
            bin_count: vec![0; BINS],
            bin_power: vec![0.0; BINS],
            gated_count: 0,
            gated_power: 0.0,
            phases: interpolation_phases(),
            hist: [[0.0; 2 * TAPS]; 2],
            hist_pos: 0,
            true_peak: 0.0,
        }
    }

    /// One stereo frame of the program.
    pub fn process(&mut self, left: f32, right: f32) {
        for (ch, v) in [left, right].into_iter().enumerate() {
            let x = v as f64;
            let [shelf, highpass] = &mut self.k[ch];
            let y = highpass.run(&HIGHPASS_B, &HIGHPASS_A, shelf.run(&SHELF_B, &SHELF_A, x));
            self.step_sum += y * y;

            // True peak: the sample, and the four points the filter
            // interpolates before it.
            self.hist[ch][self.hist_pos] = x;
            self.hist[ch][self.hist_pos + TAPS] = x;
            let newest = self.hist_pos + TAPS;
            let mut peak = x.abs();
            for phase in &self.phases {
                let mut s = 0.0;
                for (j, c) in phase.iter().enumerate() {
                    s += c * self.hist[ch][newest - j];
                }
                peak = peak.max(s.abs());
            }
            if peak > self.true_peak {
                self.true_peak = peak;
            }
        }
        self.hist_pos = (self.hist_pos + 1) % TAPS;

        self.step_n += 1;
        if self.step_n == self.step_len {
            self.close_step();
        }
    }

    /// A 100 ms step is complete: the windows move, and the newest 400 ms
    /// block joins the integrated histogram if it passes the absolute gate.
    fn close_step(&mut self) {
        self.steps[self.steps_pos] = self.step_sum / self.step_len as f64;
        self.steps_pos = (self.steps_pos + 1) % SHORT_TERM_STEPS;
        self.steps_seen += 1;
        self.step_sum = 0.0;
        self.step_n = 0;

        if self.steps_seen >= MOMENTARY_STEPS as u64 {
            let z = self.mean_of_last(MOMENTARY_STEPS);
            self.reading.momentary_lufs = lufs(z).max(LUFS_FLOOR);
            let l = lufs(z);
            if l > LUFS_FLOOR {
                let bin = (((l - LUFS_FLOOR) / BIN_LU) as usize).min(BINS - 1);
                self.bin_count[bin] += 1;
                self.bin_power[bin] += z;
                self.gated_count += 1;
                self.gated_power += z;
            }
            self.reading.integrated_lufs = self.integrated();
        }
        if self.steps_seen >= SHORT_TERM_STEPS as u64 {
            self.reading.short_term_lufs =
                lufs(self.mean_of_last(SHORT_TERM_STEPS)).max(LUFS_FLOOR);
        }
    }

    fn mean_of_last(&self, n: usize) -> f64 {
        let mut sum = 0.0;
        for back in 1..=n {
            sum += self.steps[(self.steps_pos + SHORT_TERM_STEPS - back) % SHORT_TERM_STEPS];
        }
        sum / n as f64
    }

    /// The gated integrated loudness, or `NO_MEASUREMENT` with no block
    /// above the absolute gate.
    fn integrated(&self) -> f64 {
        if self.gated_count == 0 {
            return NO_MEASUREMENT;
        }
        let relative = lufs(self.gated_power / self.gated_count as f64) - RELATIVE_GATE_LU;
        let first = if relative <= LUFS_FLOOR {
            0
        } else {
            (((relative - LUFS_FLOOR) / BIN_LU).ceil() as usize).min(BINS)
        };
        let (mut count, mut power) = (0u64, 0.0f64);
        for bin in first..BINS {
            count += self.bin_count[bin];
            power += self.bin_power[bin];
        }
        if count == 0 {
            return NO_MEASUREMENT;
        }
        lufs(power / count as f64)
    }

    /// The latest momentary, short-term and integrated loudness.
    pub fn reading(&self) -> LoudnessReading {
        self.reading
    }

    /// The highest true peak since the last take, in dBTP, and the detector
    /// starts again. The floor when nothing above it was processed since.
    pub fn take_true_peak(&mut self) -> f64 {
        let peak = std::mem::take(&mut self.true_peak);
        if peak <= 1e-6 {
            TRUE_PEAK_FLOOR_DBTP
        } else {
            20.0 * peak.log10()
        }
    }

    /// The integrated measurement starts again (`show.load`, `record.start`).
    /// The momentary and short-term windows run on: they are about now.
    pub fn reset_integrated(&mut self) {
        self.bin_count.iter_mut().for_each(|c| *c = 0);
        self.bin_power.iter_mut().for_each(|p| *p = 0.0);
        self.gated_count = 0;
        self.gated_power = 0.0;
        self.reading.integrated_lufs = NO_MEASUREMENT;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(meter: &mut ProgramMeter, hz: f64, dbfs: f64, seconds: f64, phase: f64) {
        let amp = 10f64.powf(dbfs / 20.0);
        let n = (seconds * SAMPLE_RATE as f64) as usize;
        for i in 0..n {
            let v = (amp
                * (2.0 * std::f64::consts::PI * hz * i as f64 / SAMPLE_RATE as f64 + phase).sin())
                as f32;
            meter.process(v, v);
        }
    }

    /// EBU Tech 3341 test 1 and 2's signal: a 1 kHz sine at −23 dBFS on both
    /// channels reads −23.0 LUFS (±0.1) momentary, short-term and
    /// integrated.
    #[test]
    fn a_1k_sine_at_minus_23_dbfs_reads_minus_23_lufs() {
        let mut m = ProgramMeter::new();
        sine(&mut m, 1000.0, -23.0, 20.0, 0.0);
        let r = m.reading();
        for (what, v) in [
            ("momentary", r.momentary_lufs),
            ("short-term", r.short_term_lufs),
            ("integrated", r.integrated_lufs),
        ] {
            assert!((v - -23.0).abs() <= 0.1, "{what} {v}");
        }
    }

    /// EBU Tech 3341 test 3: −36 dBFS for 10 s, −23 for 60 s, −36 for 10 s.
    /// The relative gate drops the quiet parts: −23.0 ±0.1.
    #[test]
    fn the_relative_gate_drops_the_quiet_parts() {
        let mut m = ProgramMeter::new();
        sine(&mut m, 1000.0, -36.0, 10.0, 0.0);
        sine(&mut m, 1000.0, -23.0, 60.0, 0.0);
        sine(&mut m, 1000.0, -36.0, 10.0, 0.0);
        let i = m.reading().integrated_lufs;
        assert!((i - -23.0).abs() <= 0.1, "integrated {i}");
    }

    /// EBU Tech 3341 test 5: −26, −20, −26 dBFS for 20.1, 20.1 and 20.1 s.
    /// The absolute-gated mean decides the relative gate; −23.0 ±0.1.
    #[test]
    fn the_gate_keeps_blocks_within_10_lu() {
        let mut m = ProgramMeter::new();
        sine(&mut m, 1000.0, -26.0, 20.1, 0.0);
        sine(&mut m, 1000.0, -20.0, 20.1, 0.0);
        sine(&mut m, 1000.0, -26.0, 20.1, 0.0);
        let i = m.reading().integrated_lufs;
        assert!((i - -23.0).abs() <= 0.1, "integrated {i}");
    }

    /// Silence reads the floor, not −∞, and has no integrated loudness.
    #[test]
    fn silence_reads_the_floor_and_no_integrated() {
        let mut m = ProgramMeter::new();
        for _ in 0..(SAMPLE_RATE as usize * 4) {
            m.process(0.0, 0.0);
        }
        let r = m.reading();
        assert_eq!(r.momentary_lufs, LUFS_FLOOR);
        assert_eq!(r.short_term_lufs, LUFS_FLOOR);
        assert_eq!(r.integrated_lufs, NO_MEASUREMENT);
        assert_eq!(m.take_true_peak(), TRUE_PEAK_FLOOR_DBTP);
    }

    /// Before a window is full there is no reading: the momentary needs
    /// 400 ms, the short-term 3 s.
    #[test]
    fn no_reading_before_its_window_is_full() {
        let mut m = ProgramMeter::new();
        sine(&mut m, 1000.0, -23.0, 0.35, 0.0);
        assert_eq!(m.reading(), LoudnessReading::NONE);
        sine(&mut m, 1000.0, -23.0, 0.1, 0.0);
        let r = m.reading();
        assert!((r.momentary_lufs - -23.0).abs() <= 0.1, "{r:?}");
        assert_eq!(r.short_term_lufs, NO_MEASUREMENT);
    }

    /// K-weighting is in the path: a 100 Hz sine at the same level reads
    /// lower than the 1 kHz one, a 4 kHz one higher (the shelf's +4 dB).
    #[test]
    fn k_weighting_shapes_the_reading() {
        let read = |hz: f64| {
            let mut m = ProgramMeter::new();
            sine(&mut m, hz, -23.0, 5.0, 0.0);
            m.reading().short_term_lufs
        };
        let (low, mid, high) = (read(100.0), read(1000.0), read(4000.0));
        assert!(low < mid - 0.5, "100 Hz {low} vs 1 kHz {mid}");
        assert!(high > mid + 2.5, "4 kHz {high} vs 1 kHz {mid}");
    }

    /// The reset starts the integrated measurement again; the momentary runs on.
    #[test]
    fn reset_starts_the_integrated_again() {
        let mut m = ProgramMeter::new();
        // 40 s before the reset: about 400 blocks, enough that keeping their
        // count would move the relative gate below −35 (below).
        sine(&mut m, 1000.0, -30.0, 40.0, 0.0);
        m.reset_integrated();
        assert_eq!(m.reading().integrated_lufs, NO_MEASUREMENT);
        assert!((m.reading().momentary_lufs - -30.0).abs() <= 0.1);
        sine(&mut m, 1000.0, -20.0, 10.0, 0.0);
        let i = m.reading().integrated_lufs;
        assert!((i - -20.0).abs() <= 0.2, "integrated after the reset {i}");
        // The relative gate counts only blocks since the reset: −35 sits
        // under it (about −33 here), so it changes nothing. Blocks kept from
        // before the reset would lower the gate below −35 and let it in.
        sine(&mut m, 1000.0, -35.0, 10.0, 0.0);
        let i = m.reading().integrated_lufs;
        assert!(
            (i - -20.0).abs() <= 0.2,
            "a block under the relative gate changed it: {i}"
        );
    }

    /// True peak: a sine at fs/4 sampled at 45° phase has every sample at
    /// 0.707 of its peak; the detector finds the peak between them (within
    /// the filter's 0.27 dB, the limiter's measured bound), and the sample
    /// peak alone would read 3 dB low.
    #[test]
    fn true_peak_finds_the_peak_between_samples() {
        let mut m = ProgramMeter::new();
        sine(&mut m, 12_000.0, -6.0, 0.5, std::f64::consts::FRAC_PI_4);
        let tp = m.take_true_peak();
        assert!(
            (tp - -6.0).abs() <= 0.3,
            "true peak {tp} dBTP for a −6 dBFS sine"
        );
        // Taken: the next read starts from nothing.
        assert_eq!(m.take_true_peak(), TRUE_PEAK_FLOOR_DBTP);
    }
}
