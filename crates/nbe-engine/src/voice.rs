//! A microphone's sound made the show's (v0.4.46 row 41).
//!
//! A microphone's device counts its samples itself: at a rate of its own (an
//! interface is often at 44.1 kHz), and by a clock that is some millionths
//! faster or slower than this Mac's. Read as it comes, a fast one is heard
//! later and later behind the picture, and a slow one has holes. [`Retimer`]
//! reads it at the show's pace instead. And an interface has the microphone
//! on one of its inputs, with nothing on the other: [`OneVoice`].
//!
//! A web page's sound comes by the clock of whatever this Mac plays through,
//! and is read the same way, both its sides (v0.4.46 row 45).

use crate::audio::{CHANNELS, SAMPLE_RATE};
use crate::audio_ring::RingConsumer;

/// Device frames one sample is made of, for a device at 48 kHz or less.
const TAPS: usize = 64;
/// Places between two device frames the filter is worked out for; what lies
/// between two of them is interpolated.
const PLACES: usize = 256;
/// The filter's window: what it takes out is 80 dB down.
const KAISER_BETA: f64 = 8.0;

/// What is left waiting after a read, at the least, in seconds: a device
/// brings its sound every 10 ms or so.
const MARGIN_S: f64 = 0.010;
/// And of a web page's sound, which comes through another process.
const PAGE_MARGIN_S: f64 = 0.030;
/// How much faster or slower the sound may be read, at the most: 7 hundredths
/// of a semitone.
const MAX_BEND: f64 = 0.004;
/// The part of a distance from the margin that is made good each second. Two
/// clocks 100 millionths apart are held 1 ms from it.
const PULL: f64 = 0.1;
/// The fade at the edge of a hole, in samples: 5 ms.
const EDGE: usize = 240;

/// The band-limited interpolation filter from one device rate to 48 kHz.
struct Filter {
    taps: usize,
    /// `PLACES + 1` rows of `taps`.
    rows: Vec<f32>,
}

impl Filter {
    fn new(step: f64) -> Self {
        // Down from a higher rate, the filter is as much longer.
        let stretch = step.max(1.0);
        let taps = (TAPS as f64 * stretch / 2.0).ceil() as usize * 2;
        // It passes nothing from half the lower of the two rates on.
        let slope = 0.0811 * TAPS as f64 / taps as f64;
        let cutoff = 0.5 / stretch - slope / 2.0;
        let half = taps as f64 / 2.0;
        let mut rows = Vec::with_capacity((PLACES + 1) * taps);
        for place in 0..=PLACES {
            let within = place as f64 / PLACES as f64;
            let row: Vec<f64> = (0..taps)
                .map(|k| {
                    let t = k as f64 - (half - 1.0) - within;
                    let x = 2.0 * std::f64::consts::PI * cutoff * t;
                    let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
                    let edge = (1.0 - (t / half).powi(2)).max(0.0).sqrt();
                    sinc * bessel_i0(KAISER_BETA * edge)
                })
                .collect();
            let sum: f64 = row.iter().sum();
            rows.extend(row.iter().map(|v| (v / sum) as f32));
        }
        Self { taps, rows }
    }

    /// The sample at `within` (0 to 1) past the middle of `frames`.
    fn at(&self, frames: &[f32], within: f64) -> f32 {
        let place = within * PLACES as f64;
        let row = (place as usize).min(PLACES - 1);
        let between = (place - row as f64) as f32;
        let rows = &self.rows[row * self.taps..(row + 2) * self.taps];
        let (one, next) = rows.split_at(self.taps);
        let of = |row: &[f32]| row.iter().zip(frames).map(|(h, x)| h * x).sum::<f32>();
        let one = of(one);
        one + (of(next) - one) * between
    }
}

/// The modified Bessel function of the first kind, order 0.
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-12 {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

/// Reads a device's sound at the show's pace: 48 kHz, on the show's clock. It
/// keeps what is waiting at one length, so the voice stays as far behind the
/// picture as it began.
pub struct Retimer {
    filter: Filter,
    /// Device frames to one of the show's, by the device's own word.
    step: f64,
    margin: u64,
    /// Device frames in use, of one side or of both, and where in them the
    /// next sample is.
    held: Vec<Vec<f32>>,
    at: f64,
    popped: Vec<f32>,
    /// It has sound, and the margin was there when it began.
    running: bool,
    /// The least that was left waiting since it was last looked at.
    least: u64,
    since: usize,
    /// How much faster than `step` it reads.
    bend: f64,
}

impl Retimer {
    /// A microphone's: one voice, on both sides.
    pub fn new(rate: f64) -> Self {
        Self::of(1, rate, MARGIN_S)
    }

    /// A web page's: its two sides.
    pub fn of_a_page(rate: f64) -> Self {
        Self::of(CHANNELS, rate, PAGE_MARGIN_S)
    }

    fn of(sides: usize, rate: f64, margin_s: f64) -> Self {
        let step = rate / f64::from(SAMPLE_RATE);
        let filter = Filter::new(step);
        let before = filter.taps / 2 - 1;
        Self {
            step,
            margin: (margin_s * rate) as u64,
            held: vec![vec![0.0; before]; sides],
            at: before as f64,
            popped: Vec::with_capacity(16_384 * CHANNELS),
            running: false,
            least: u64::MAX,
            since: 0,
            bend: 0.0,
            filter,
        }
    }

    /// How much of what a device brought waits to be read, in milliseconds.
    pub fn waits_ms(&self, ring: &RingConsumer) -> f64 {
        ring.fill_frames() as f64 / (self.step * f64::from(SAMPLE_RATE)) * 1e3
    }

    /// Whether its sound is running: a hole from here on is one.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// How much faster than its device's own word it is read: with nothing to
    /// make good, how far the two clocks are apart.
    pub fn bend(&self) -> f64 {
        self.bend
    }

    /// Nobody has read it for a while: it begins with what the device brought
    /// last. A ring that ran full has none of that, only what came first.
    pub fn begin_anew(&mut self, ring: &mut RingConsumer) {
        if ring.is_full() {
            ring.skip_frames(u64::MAX);
        }
        let before = self.filter.taps / 2 - 1;
        for side in &mut self.held {
            side.clear();
            side.resize(before, 0.0);
        }
        self.at = before as f64;
        self.running = false;
        (self.least, self.since) = (u64::MAX, 0);
    }

    /// The next `out.len()` samples. Returns how many there were; the rest of
    /// `out` is as it was.
    pub fn read(&mut self, ring: &mut RingConsumer, out: &mut [f32]) -> usize {
        let want = out.len() / CHANNELS;
        if want == 0 {
            return 0;
        }
        let half = self.filter.taps / 2;
        let step = self.step * (1.0 + self.bend);
        let last = self.at + (want - 1) as f64 * step;
        let missing = (last as usize + half + 1).saturating_sub(self.held[0].len()) as u64;
        let begins = !self.running;
        if begins {
            let waits = ring.fill_frames();
            if waits < missing + self.margin {
                return 0;
            }
            ring.skip_frames(waits - missing - self.margin);
            self.running = true;
        }
        self.take(ring, missing);
        let holds = self.held[0].len();
        let got = if last as usize + half < holds {
            want
        } else {
            // Nothing more came: what there is, and then none until there is
            // enough again.
            self.running = false;
            let room = (holds as f64 - half as f64 - self.at) / step;
            (room.ceil().max(0.0) as usize).min(want)
        };
        for frame in out.as_chunks_mut::<CHANNELS>().0.iter_mut().take(got) {
            let i = self.at as usize;
            let from = i + 1 - half;
            let within = self.at - i as f64;
            let of = |side: &Vec<f32>| self.filter.at(&side[from..from + 2 * half], within);
            match self.held.as_slice() {
                [voice] => frame.fill(of(voice)),
                sides => frame.iter_mut().zip(sides).for_each(|(v, s)| *v = of(s)),
            }
            self.at += step;
        }
        if begins {
            let first = out.as_chunks_mut::<CHANNELS>().0.iter_mut().take(EDGE);
            for (n, frame) in first.enumerate() {
                frame.iter_mut().for_each(|v| *v *= n as f32 / EDGE as f32);
            }
        }
        if !self.running {
            let edge = EDGE.min(got);
            let faded = out[..got * CHANNELS].as_chunks_mut::<CHANNELS>().0;
            for (n, frame) in faded.iter_mut().rev().take(edge).enumerate() {
                frame.iter_mut().for_each(|v| *v *= n as f32 / edge as f32);
            }
        }
        let used = (self.at as usize + 1 - half).min(holds);
        for side in &mut self.held {
            side.drain(..used);
        }
        self.at -= used as f64;
        self.keep_pace(ring.fill_frames(), want);
        got * CHANNELS
    }

    /// Up to `frames` more from the device.
    fn take(&mut self, ring: &mut RingConsumer, frames: u64) {
        let n = frames.min(ring.fill_frames()) as usize;
        self.popped.resize(n * CHANNELS, 0.0);
        let got = ring.pop_into(&mut self.popped);
        for (n, side) in self.held.iter_mut().enumerate() {
            let frames = self.popped[..got].as_chunks::<CHANNELS>().0;
            side.extend(frames.iter().map(|f| f[n]));
        }
    }

    /// Once a second: read a little faster when more is left waiting than the
    /// margin, a little slower when it is less.
    fn keep_pace(&mut self, left: u64, frames: usize) {
        if !self.running {
            (self.least, self.since) = (u64::MAX, 0);
            return;
        }
        self.least = self.least.min(left);
        self.since += frames;
        if self.since < SAMPLE_RATE as usize {
            return;
        }
        let rate = self.step * f64::from(SAMPLE_RATE);
        let over = (self.least as f64 - self.margin as f64) / rate;
        self.bend = (PULL * over).clamp(-MAX_BEND, MAX_BEND);
        (self.least, self.since) = (u64::MAX, 0);
    }
}

/// How loud a tenth of a second is before it says how its two sides belong
/// together: -50 dBFS.
const SPOKEN: f64 = 1e-5;

/// One voice of what a device gives. An interface has the microphone on one
/// of its inputs and next to nothing on the other, and the half of both is
/// half the voice; a microphone that gives the same on both sides is twice as
/// loud as the sum. So: both together, as loud as the louder one.
pub struct OneVoice {
    channels: usize,
    window: usize,
    n: usize,
    /// The two sides' power, and what they have in common.
    sums: [f64; 3],
    /// What the sum is to be turned down to, once a voice was heard.
    level: Option<f32>,
    gain: f32,
    /// How much of the way to `level` a sample goes: 10 ms.
    glide: f32,
}

impl OneVoice {
    pub fn new(rate: f64, channels: usize) -> Self {
        Self {
            channels: channels.max(1),
            window: (rate / 10.0) as usize,
            n: 0,
            sums: [0.0; 3],
            level: None,
            gain: 1.0,
            glide: (100.0 / rate) as f32,
        }
    }

    /// Both sides of the show's sound, for each frame the device brought. Of
    /// more than two inputs the first two: the others of a large interface
    /// can be this Mac's own sound.
    pub fn take(&mut self, buf: &[f32], out: &mut Vec<f32>) {
        for frame in buf.chunks_exact(self.channels) {
            let v = match frame {
                [one] => *one,
                [a, b, ..] => {
                    self.weigh(f64::from(*a), f64::from(*b));
                    self.gain += (self.level.unwrap_or(1.0) - self.gain) * self.glide;
                    (a + b) * self.gain
                }
                [] => 0.0,
            };
            out.extend([v; CHANNELS]);
        }
    }

    fn weigh(&mut self, a: f64, b: f64) {
        let [aa, bb, ab] = &mut self.sums;
        (*aa, *bb, *ab) = (*aa + a * a, *bb + b * b, *ab + a * b);
        self.n += 1;
        if self.n < self.window {
            return;
        }
        let louder = aa.max(*bb);
        let both = *aa + *bb + 2.0 * *ab;
        if louder / self.n as f64 > SPOKEN {
            let now = (louder / both.max(louder)).sqrt() as f32;
            // Slowly, over some seconds of speech: two people at two
            // microphones are not turned up and down as they speak.
            self.level = Some(self.level.map_or(now, |was| was + (now - was) * 0.02));
        }
        (self.n, self.sums) = (0, [0.0; 3]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_ring::ring;
    use std::f64::consts::PI;

    const BLOCK: usize = 1_600;

    /// A device with a tone, `apart` faster than its word, that brings `chunk`
    /// frames at a time; read for `seconds`, one block of the show's at a
    /// time. What was heard (one side), and the least and the most, in ms,
    /// that was left waiting in each second.
    struct Heard {
        voice: Vec<f32>,
        left: Vec<(f64, f64)>,
        short: usize,
        retimer: Retimer,
    }

    fn hear(rate: f64, apart: f64, hz: f64, seconds: usize) -> Heard {
        let (mut producer, mut consumer) = ring(96_000);
        let mut retimer = Retimer::new(rate);
        let (mut voice, mut left, mut short) = (Vec::new(), Vec::new(), 0);
        let (chunk, mut given) = (512, 0u64);
        for block in 0..seconds * 30 {
            let now = (block + 1) as f64 / 30.0;
            while (given + chunk) as f64 <= now * rate * (1.0 + apart) {
                let frames: Vec<f32> = (given..given + chunk)
                    .map(|n| 0.5 * (2.0 * PI * hz * n as f64 / rate).sin() as f32)
                    .flat_map(|v| [v; CHANNELS])
                    .collect();
                producer.push(&frames);
                given += chunk;
            }
            let ran = retimer.is_running();
            let mut out = vec![0.0; BLOCK * CHANNELS];
            let got = retimer.read(&mut consumer, &mut out);
            if ran {
                short += BLOCK - got / CHANNELS;
            }
            voice.extend(out.as_chunks::<CHANNELS>().0.iter().map(|f| f[0]));
            let ms = consumer.fill_frames() as f64 / rate * 1e3;
            if block % 30 == 0 {
                left.push((ms, ms));
            }
            let l = left.last_mut().unwrap();
            *l = (l.0.min(ms), l.1.max(ms));
        }
        Heard {
            voice,
            left,
            short,
            retimer,
        }
    }

    /// A tone's level in `voice`, and everything's that is not the tone, in dB
    /// to a full tone.
    fn tone(voice: &[f32], hz: f64) -> (f64, f64) {
        let w = 2.0 * PI * hz / f64::from(SAMPLE_RATE);
        let n = voice.len() as f64;
        let part = |f: fn(f64) -> f64| {
            let of = voice.iter().enumerate();
            of.map(|(i, v)| f64::from(*v) * f(w * i as f64))
                .sum::<f64>()
                * 2.0
                / n
        };
        let (s, c) = (part(f64::sin), part(f64::cos));
        let rest = voice.iter().enumerate().map(|(i, v)| {
            let t = w * i as f64;
            (f64::from(*v) - s * t.sin() - c * t.cos()).powi(2)
        });
        let rest = (2.0 * rest.sum::<f64>() / n).sqrt();
        (20.0 * s.hypot(c).log10(), 20.0 * rest.max(1e-9).log10())
    }

    /// A voice is what it was at the device: as loud at every pitch, and with
    /// nothing added. A straight line from frame to frame puts a second tone
    /// 22 dB under an S.
    #[test]
    fn a_device_at_another_rate_sounds_as_it_is() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            for hz in [200.0, 1_000.0, 6_000.0, 10_000.0, 16_000.0] {
                let heard = hear(rate, 0.0, hz, 2);
                // A stretch with one pace: it is looked at once a second.
                let (level, rest) = tone(&heard.voice[9_600..38_400], hz);
                let expected = 20.0 * 0.5f64.log10();
                assert!((level - expected).abs() < 0.05, "{rate} {hz}: {level:.2}");
                assert!(rest < -72.0, "{rate} {hz}: {rest:.1} dB beside it");
            }
        }
    }

    /// What the show cannot have is left out, not folded back into it.
    #[test]
    fn what_is_above_the_shows_range_is_left_out() {
        let heard = hear(96_000.0, 0.0, 30_000.0, 1);
        let loudest = heard.voice[9_600..]
            .iter()
            .fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(loudest < 0.0002, "{loudest}");
    }

    /// Two clocks never agree. The voice stays as far behind as it was, and
    /// has no hole, whichever is the faster.
    #[test]
    fn the_voice_stays_in_time_however_the_clocks_differ() {
        for apart in [-3e-4, 0.0, 3e-4] {
            let heard = hear(44_100.0, apart, 440.0, 40);
            assert_eq!(heard.short, 0, "{apart}: a hole");
            for (n, (least, most)) in heard.left.iter().enumerate().skip(2) {
                assert!(*least > 1.0, "{apart}, second {n}: {least:.1} ms left");
                assert!(*most < 40.0, "{apart}, second {n}: {most:.1} ms late");
            }
            let found = heard.retimer.bend();
            assert!((found - apart).abs() < 1.5e-4, "{apart}: found {found}");
        }
    }

    /// A web page's two sides stay two, each as it was.
    #[test]
    fn a_page_is_heard_on_both_its_sides() {
        let (mut producer, mut consumer) = ring(96_000);
        let mut retimer = Retimer::of_a_page(44_100.0);
        let tone = |hz: f64, n: usize| 0.5 * (2.0 * PI * hz * n as f64 / 44_100.0).sin() as f32;
        let frames: Vec<f32> = (0..44_100)
            .flat_map(|n| [tone(300.0, n), tone(4_000.0, n)])
            .collect();
        producer.push(&frames);
        let mut out = vec![0.0; 24_000 * CHANNELS];
        assert_eq!(retimer.read(&mut consumer, &mut out), out.len());
        for (side, hz, other) in [(0, 300.0, 4_000.0), (1, 4_000.0, 300.0)] {
            // The second half: whole turns of both tones.
            let of = |hz: f64| {
                let at = |n: usize| 2.0 * PI * hz * n as f64 / 48_000.0;
                let (mut s, mut c) = (0.0, 0.0);
                for n in 12_000..24_000 {
                    let v = f64::from(out[n * CHANNELS + side]);
                    (s, c) = (s + v * at(n).sin(), c + v * at(n).cos());
                }
                (s.hypot(c)) / 6_000.0
            };
            let (own, stray) = (of(hz), of(other));
            assert!((own - 0.5).abs() < 0.01, "side {side}: {own}");
            assert!(stray < 0.001, "side {side} has the other's: {stray}");
        }
    }

    /// A wait of this Mac's leaves sound waiting. It is caught up with, a
    /// little at a time, and nothing is cut.
    #[test]
    fn what_a_wait_left_behind_is_made_good() {
        let (mut producer, mut consumer) = ring(96_000);
        let mut retimer = Retimer::new(48_000.0);
        let mut out = vec![0.0; BLOCK * CHANNELS];
        let waits = |c: &RingConsumer| c.fill_frames() as f64 / 48.0;
        producer.push(&vec![0.1; 9_600 * CHANNELS]);
        retimer.read(&mut consumer, &mut out);
        let first = waits(&consumer);
        assert!(first < 11.0, "from before it was read: {first:.0} ms");
        // 100 ms more than there should be.
        producer.push(&vec![0.1; 4_800 * CHANNELS]);
        let before = waits(&consumer);
        for _ in 0..40 * 30 {
            producer.push(&[0.1; BLOCK * CHANNELS]);
            assert_eq!(retimer.read(&mut consumer, &mut out), out.len());
            let bend = retimer.bend();
            assert!(bend.abs() < 0.0041, "heard as another pitch: {bend}");
        }
        let after = waits(&consumer);
        assert!(
            before > 100.0 && after < 30.0,
            "{before:.0} ms, then {after:.0}"
        );
    }

    /// A device that stops for a moment leaves a hole with soft edges, and
    /// one: the voice goes on once there is enough of it.
    #[test]
    fn a_device_that_stops_leaves_one_soft_hole() {
        let (mut producer, mut consumer) = ring(96_000);
        let mut retimer = Retimer::new(48_000.0);
        let mut voice = Vec::new();
        for block in 0..30 {
            if !(10..13).contains(&block) {
                producer.push(&[0.5; BLOCK * CHANNELS]);
            }
            let mut out = vec![0.0; BLOCK * CHANNELS];
            retimer.read(&mut consumer, &mut out);
            voice.extend(out.as_chunks::<CHANNELS>().0.iter().map(|f| f[0]));
        }
        let step = voice.windows(2).map(|w| (w[1] - w[0]).abs());
        assert!(step.fold(0.0, f32::max) < 0.01, "an edge that clicks");
        let sounds: Vec<bool> = voice
            .chunks(480)
            .map(|c| c.iter().any(|v| *v > 0.4))
            .collect();
        let starts = sounds.windows(2).filter(|w| !w[0] && w[1]).count();
        assert_eq!(starts, 2, "at the beginning, and after the hole");
        assert!(sounds.last().unwrap());
    }

    fn one_voice(frames: impl Iterator<Item = Vec<f32>>, channels: usize) -> Vec<f32> {
        let mut voice = OneVoice::new(44_100.0, channels);
        let mut out = Vec::new();
        voice.take(&frames.flatten().collect::<Vec<_>>(), &mut out);
        out.as_chunks::<CHANNELS>().0.iter().map(|f| f[0]).collect()
    }

    fn loudness(voice: &[f32]) -> f32 {
        let last = &voice[voice.len() - 22_050..];
        (last.iter().map(|v| v * v).sum::<f32>() / last.len() as f32).sqrt()
    }

    /// The microphone is as loud on one input of an interface as it would be
    /// alone, and no louder when the device gives it on both.
    #[test]
    fn a_microphone_on_one_input_is_as_loud_as_it_is() {
        let v = |n: usize| 0.2 * (n as f32 * 0.05).sin();
        let hiss = |n: usize| 0.0002 * (n as f32 * 1.7).sin();
        let frames = || 0..44_100 * 2;
        let alone = loudness(&one_voice(frames().map(|n| vec![v(n)]), 1));
        let of = |name: &str, frame: &dyn Fn(usize) -> Vec<f32>| {
            let channels = frame(0).len();
            let level = loudness(&one_voice(frames().map(frame), channels));
            let off = 20.0 * (level / alone).log10();
            assert!(off.abs() < 0.1, "{name}: {off:.2} dB off");
        };
        of("the first input", &|n| vec![v(n), hiss(n)]);
        of("the second input", &|n| vec![hiss(n), v(n)]);
        of("nothing at all beside it", &|n| vec![v(n), 0.0]);
        of("the same on both", &|n| vec![v(n), v(n)]);
        of("this Mac's sound on others", &|n| {
            vec![v(n), hiss(n), 0.9, 0.9]
        });
    }

    /// The second side turned over: what is left of the voice is not turned up.
    #[test]
    fn what_two_inputs_take_from_each_other_is_not_turned_up() {
        let v = |n: usize| 0.2 * (n as f32 * 0.05).sin();
        let left = one_voice((0..88_200).map(|n| vec![v(n), -0.9 * v(n)]), 2);
        assert!(loudness(&left) < 0.02, "{}", loudness(&left));
    }

    /// Two people at the two inputs of an interface, one after the other: the
    /// first word of each is as loud as the last.
    #[test]
    fn two_people_at_two_microphones_are_both_heard() {
        let v = |n: usize| 0.2 * (n as f32 * 0.05).sin();
        let second = 44_100;
        let voice = one_voice(
            (0..6 * second).map(|n| match (n / second) % 2 {
                0 => vec![v(n), 0.1 * v(n + 40)],
                _ => vec![0.1 * v(n + 40), v(n)],
            }),
            2,
        );
        let levels: Vec<f32> = voice[second..]
            .chunks_exact(second / 4)
            .map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt())
            .collect();
        let (low, high) = levels
            .iter()
            .fold((f32::MAX, 0.0f32), |(l, h), v| (l.min(*v), h.max(*v)));
        assert!(20.0 * (high / low).log10() < 1.0, "{low} to {high}");
        assert!((low / 0.1414).log10().abs() * 20.0 < 1.5, "{low}");
    }

    /// One of them falls silent: the other is not turned up for it, nor down
    /// when they speak again.
    #[test]
    fn who_speaks_alone_is_not_turned_up_for_it() {
        let first = |n: usize| 0.2 * (n as f32 * 0.05).sin();
        let second = |n: usize| 0.2 * (n as f32 * 0.071).sin();
        // Three tenths of a second both, then three the first alone.
        let turn = 13_230;
        let voice = one_voice(
            (0..20 * turn).map(|n| match (n / turn) % 2 {
                0 => vec![first(n), second(n)],
                _ => vec![first(n), 0.0],
            }),
            2,
        );
        let level = |v: &[f32]| (v.iter().map(|v| v * v).sum::<f32>() / v.len() as f32).sqrt();
        for alone in voice.chunks_exact(turn).skip(9).step_by(2) {
            // Whole waves of the first voice, at the beginning and at the end.
            let wave = 126 * 20;
            let (begins, ends) = (level(&alone[..wave]), level(&alone[turn - wave..]));
            let up = 20.0 * (ends / begins).log10();
            assert!(up.abs() < 0.5, "{up:.2} dB louder while alone");
        }
    }

    /// The hiss of two inputs says nothing of the voice to come: its first
    /// word is as loud as the rest.
    #[test]
    fn the_first_word_after_a_silence_is_as_loud_as_the_rest() {
        let hiss = |n: usize, w: f32| 0.0005 * (n as f32 * w).sin();
        let second = 44_100;
        let voice = one_voice(
            (0..3 * second).map(|n| {
                let word = if n < 2 * second {
                    0.0
                } else {
                    0.2 * (n as f32 * 0.05).sin()
                };
                vec![word + hiss(n, 1.7), hiss(n, 1.1)]
            }),
            2,
        );
        let word = &voice[2 * second..2 * second + 126 * 30];
        let level = (word.iter().map(|v| v * v).sum::<f32>() / word.len() as f32).sqrt();
        let off = 20.0 * (level / 0.1414).log10();
        assert!(off.abs() < 0.2, "{off:.2} dB");
    }
}
