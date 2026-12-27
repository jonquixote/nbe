//! How the show's microphone sounds (SPEC §8.3a, v0.4.46 row 56): the hiss
//! taken out of it, its tone, and how even it is. The operator's choice for
//! the microphone, not the show's; a microphone nobody chose anything for is
//! heard bit for bit as it comes.
//!
//! In this order: what is under a voice is cut (rumble, a bumped desk); the
//! hiss goes, before anything makes it louder; the tone; and last the loud and
//! the quiet are brought together. The numbers are starting points: chosen
//! from the usual shape of such settings, not tuned on a voice.
//!
//! A change is heard without a click: what it sounds like from now on runs
//! unheard until it has found its feet, and then takes over in 20 ms. All of
//! it is made before the audio thread has it, which takes no memory for it
//! (§8.9).

use nbe_protocol::{Even, Tone, VoiceSound};
use nnnoiseless::DenoiseState;

use crate::audio::{db_to_linear, CHANNELS, SAMPLE_RATE};
use crate::compressor::{gain_reduction_db, CompressorSettings, MasterCompressor};

/// Below it there is no voice.
const LOW_HZ: f64 = 80.0;
/// The hiss is taken out a hundredth of a second at a time.
const STEP: usize = DenoiseState::FRAME_SIZE;
/// Frames a new sound runs unheard, and those in which it takes over.
const UNHEARD: usize = SAMPLE_RATE as usize / 20;
const FADE: usize = SAMPLE_RATE as usize / 50;
/// An ordinary voice, in dBFS: evened out it is as loud as it was.
const USUAL_DB: f64 = -18.0;

/// A filter of two poles and two zeros, after the Audio EQ Cookbook (R.
/// Bristow-Johnson).
struct Filter {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

enum Shape {
    LowCut,
    /// Around the frequency, this wide.
    Bell(f64),
    LowShelf,
    HighShelf,
}

impl Filter {
    fn new(shape: Shape, hz: f64, db: f64) -> Self {
        let w = 2.0 * std::f64::consts::PI * hz / f64::from(SAMPLE_RATE);
        let (sin, cos) = w.sin_cos();
        let g = 10f64.powf(db / 40.0);
        let alpha = |q: f64| sin / (2.0 * q);
        let flat = alpha(std::f64::consts::FRAC_1_SQRT_2);
        let (b, a) = match shape {
            Shape::LowCut => {
                let all = 1.0 + cos;
                (
                    [all / 2.0, -all, all / 2.0],
                    [1.0 + flat, -2.0 * cos, 1.0 - flat],
                )
            }
            Shape::Bell(q) => {
                let k = alpha(q);
                (
                    [1.0 + k * g, -2.0 * cos, 1.0 - k * g],
                    [1.0 + k / g, -2.0 * cos, 1.0 - k / g],
                )
            }
            Shape::LowShelf | Shape::HighShelf => {
                // One is the other with the frequencies turned round.
                let s = if matches!(shape, Shape::LowShelf) {
                    1.0
                } else {
                    -1.0
                };
                let (up, down, k) = (g + 1.0, (g - 1.0) * s, 2.0 * g.sqrt() * flat);
                (
                    [
                        g * (up - down * cos + k),
                        2.0 * g * (down - up * cos),
                        g * (up - down * cos - k),
                    ],
                    [
                        up + down * cos + k,
                        -2.0 * (down + up * cos),
                        up + down * cos - k,
                    ],
                )
            }
        };
        Self {
            b: b.map(|v| v / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
            z: [0.0; 2],
        }
    }

    fn next(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The hiss taken out by a small trained network (RNNoise): it is 20 ms late,
/// and has learned what the hiss is after a second.
struct NoHiss {
    net: Box<DenoiseState<'static>>,
    given: [f32; STEP],
    made: [f32; STEP],
    at: usize,
}

impl NoHiss {
    fn new() -> Self {
        Self {
            net: DenoiseState::new(),
            given: [0.0; STEP],
            made: [0.0; STEP],
            at: 0,
        }
    }

    fn next(&mut self, x: f64) -> f64 {
        /// Its samples are those of 16 bits, and it is given a 32nd of them:
        /// an even hiss of -40 to -60 dBFS it left as it was for 5 to 10
        /// seconds, and takes out of a quieter microphone in one. To a voice
        /// it does the same.
        const FULL: f32 = 1_024.0;
        let y = self.made[self.at] / FULL;
        self.given[self.at] = x as f32 * FULL;
        self.at += 1;
        if self.at == STEP {
            self.at = 0;
            self.net.process_frame(&mut self.made, &self.given);
        }
        f64::from(y)
    }
}

/// One choice of how it sounds, and where its sound is now.
struct Treatment {
    low_cut: Filter,
    no_hiss: Option<NoHiss>,
    tone: Vec<Filter>,
    /// And what makes up for it.
    even: Option<(MasterCompressor, f32)>,
}

impl Treatment {
    /// None for a microphone as it comes.
    fn new(sound: VoiceSound) -> Option<Box<Self>> {
        if sound == VoiceSound::default() {
            return None;
        }
        let tone = match sound.tone {
            Tone::Natural => vec![],
            // Less of the box it is in, more of the words.
            Tone::Clear => vec![
                Filter::new(Shape::Bell(1.0), 300.0, -3.0),
                Filter::new(Shape::Bell(0.8), 4_000.0, 4.0),
                Filter::new(Shape::HighShelf, 9_000.0, 3.0),
            ],
            // A voice close by.
            Tone::Warm => vec![
                Filter::new(Shape::LowShelf, 150.0, 3.0),
                Filter::new(Shape::Bell(1.0), 400.0, -2.0),
                Filter::new(Shape::Bell(0.8), 3_500.0, 2.0),
            ],
        };
        let even = match sound.even {
            Even::Off => None,
            Even::Gentle => Some((-28.0, 2.0, 8.0, 8.0, 150.0)),
            Even::Firm => Some((-32.0, 4.0, 6.0, 5.0, 120.0)),
        };
        let even = even.map(|(threshold_dbfs, ratio, knee_db, attack_ms, release_ms)| {
            let settings = CompressorSettings {
                preset: "voice".into(),
                threshold_dbfs,
                ratio,
                knee_db,
                attack_ms,
                release_ms,
            };
            let makes_up = db_to_linear(gain_reduction_db(USUAL_DB, &settings) as f32);
            (MasterCompressor::new(settings), makes_up)
        });
        Some(Box::new(Self {
            low_cut: Filter::new(Shape::LowCut, LOW_HZ, 0.0),
            no_hiss: sound.hiss_off.then(NoHiss::new),
            tone,
            even,
        }))
    }

    fn next(&mut self, x: f64) -> f32 {
        let mut y = self.low_cut.next(x);
        if let Some(n) = &mut self.no_hiss {
            y = n.next(y);
        }
        for f in &mut self.tone {
            y = f.next(y);
        }
        let y = y as f32;
        match &mut self.even {
            Some((c, makes_up)) => c.process(y, y).0 * *makes_up,
            None => y,
        }
    }
}

/// What a microphone is heard through.
#[derive(Default)]
pub struct Desk {
    sound: VoiceSound,
    heard: Option<Box<Treatment>>,
    coming: Option<Coming>,
    /// What is no longer heard: whoever makes the next one has it back, so
    /// that the audio thread gives no memory back either.
    spent: Option<Box<Treatment>>,
}

/// What it sounds like from now on, and for how many frames it has run.
struct Coming {
    treatment: Option<Box<Treatment>>,
    ran: usize,
}

/// A sound that is made, to be put on a [`Desk`].
pub struct Made(VoiceSound, Option<Box<Treatment>>);

impl Made {
    pub fn new(sound: VoiceSound) -> Self {
        Self(sound, Treatment::new(sound))
    }
}

/// What a [`Desk`] has no more use for: let go of it off the audio thread, and
/// out of the desk's lock.
#[must_use]
pub struct Spent(#[allow(dead_code)] [Option<Box<Treatment>>; 3]);

impl Desk {
    pub fn sound(&self) -> VoiceSound {
        self.sound
    }

    /// It sounds like this from now on: at once while nobody hears it, or it
    /// comes in.
    pub fn set(&mut self, made: Made, heard: bool) -> Spent {
        let Made(sound, treatment) = made;
        self.sound = sound;
        let spent = self.spent.take();
        let unheard = self.coming.take().and_then(|c| c.treatment);
        let before = if heard {
            self.coming = Some(Coming { treatment, ran: 0 });
            None
        } else {
            std::mem::replace(&mut self.heard, treatment)
        };
        Spent([spent, unheard, before])
    }

    /// A block of the microphone, both sides the same or not. A voice that is
    /// treated is in the middle.
    pub fn run(&mut self, samples: &mut [f32]) {
        if self.heard.is_none() && self.coming.is_none() {
            return;
        }
        for frame in samples.as_chunks_mut::<CHANNELS>().0 {
            let as_it_comes = [frame[0], frame[1]];
            let middle = (f64::from(frame[0]) + f64::from(frame[1])) / 2.0;
            let through = |t: &mut Option<Box<Treatment>>| match t {
                Some(t) => [t.next(middle); CHANNELS],
                None => as_it_comes,
            };
            let mut out = through(&mut self.heard);
            if let Some(c) = &mut self.coming {
                let next = through(&mut c.treatment);
                c.ran += 1;
                let part = c.ran.saturating_sub(UNHEARD) as f32 / FADE as f32;
                for (o, n) in out.iter_mut().zip(next) {
                    *o += (n - *o) * part;
                }
                if c.ran == UNHEARD + FADE {
                    let done = self.coming.take().and_then(|c| c.treatment);
                    self.spent = std::mem::replace(&mut self.heard, done);
                }
            }
            frame.copy_from_slice(&out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = SAMPLE_RATE as usize;

    fn sound(hiss_off: bool, tone: Tone, even: Even) -> VoiceSound {
        VoiceSound {
            hiss_off,
            tone,
            even,
        }
    }

    fn sine(hz: f32, db: f32, frames: usize) -> Vec<f32> {
        let peak = db_to_linear(db) * std::f32::consts::SQRT_2;
        (0..frames)
            .flat_map(|i| {
                let v = (2.0 * std::f32::consts::PI * hz * i as f32 / RATE as f32).sin() * peak;
                [v; CHANNELS]
            })
            .collect()
    }

    fn hiss(db: f32, frames: usize) -> Vec<f32> {
        let mut s = 1u32;
        // A flat spread between -1 and 1 is 4.8 dB under full scale.
        // Not `db_to_linear`, a fader's: at -60 dB it is down, and nothing is heard.
        let peak = 10f32.powf(db / 20.0) * 3f32.sqrt();
        (0..frames)
            .flat_map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                [(s as f32 / u32::MAX as f32 * 2.0 - 1.0) * peak; CHANNELS]
            })
            .collect()
    }

    fn level(samples: &[f32]) -> f32 {
        let sum: f64 = samples.iter().map(|v| f64::from(*v).powi(2)).sum();
        crate::audio::linear_to_db((sum / samples.len() as f64).sqrt() as f32)
    }

    /// All of it through `s`, and how much louder its second half is.
    fn makes(s: VoiceSound, mut samples: Vec<f32>) -> f32 {
        let mut desk = Desk::default();
        drop(desk.set(Made::new(s), false));
        let second = samples.len() / 2;
        let before = level(&samples[second..]);
        for block in samples.chunks_mut(512 * CHANNELS) {
            desk.run(block);
        }
        level(&samples[second..]) - before
    }

    #[test]
    fn a_microphone_nobody_chose_anything_for_is_heard_as_it_comes() {
        let mut desk = Desk::default();
        let mut samples = hiss(-20.0, 4_800);
        // Not the same on both sides.
        samples.iter_mut().step_by(CHANNELS).for_each(|v| *v = -*v);
        let was = samples.clone();
        desk.run(&mut samples);
        assert_eq!(samples, was);
        drop(desk.set(Made::new(VoiceSound::default()), true));
        for block in samples.chunks_mut(960) {
            desk.run(block);
        }
        assert_eq!(samples, was);
    }

    #[test]
    fn the_hiss_goes_and_the_rumble_with_it_and_what_is_said_stays() {
        let off = sound(true, Tone::Natural, Even::Off);
        // Of a microphone turned up as high as it goes, and of a better one:
        // the network learns what it is in the first second.
        for db in [-40.0, -50.0, -60.0] {
            let left = db + makes(off, hiss(db, 2 * RATE));
            assert!(left < -65.0, "hiss at {db} dB: {left:.1} dB of it are left");
        }
        // It takes a hum for a voice, and there is no simpler one.
        let voice = makes(off, sine(440.0, -20.0, 2 * RATE));
        assert!(voice.abs() < 1.5, "a voice: {voice:.1} dB");
        let rumble = makes(
            sound(false, Tone::Clear, Even::Off),
            sine(20.0, -20.0, 2 * RATE),
        );
        assert!(rumble < -20.0, "rumble: {rumble:.1} dB");
    }

    /// The numbers of the filters themselves, at the frequencies they are for.
    #[test]
    fn each_tone_is_what_it_says() {
        let at = |tone, hz| makes(sound(false, tone, Even::Off), sine(hz, -20.0, 2 * RATE));
        for (tone, hz, db) in [
            (Tone::Clear, 1_000.0, 0.4),
            (Tone::Clear, 300.0, -2.9),
            (Tone::Clear, 4_000.0, 4.0),
            (Tone::Clear, 12_000.0, 3.0),
            (Tone::Warm, 150.0, 1.0),
            (Tone::Warm, 400.0, -1.9),
            (Tone::Warm, 3_500.0, 2.0),
            (Tone::Warm, 12_000.0, 0.2),
        ] {
            let is = at(tone, hz);
            assert!(
                (is - db).abs() < 0.7,
                "{tone:?} at {hz} Hz: {is:.2}, not {db}"
            );
        }
    }

    #[test]
    fn evened_out_an_ordinary_voice_is_as_loud_and_the_rest_comes_nearer() {
        for (even, quiet, loud) in [(Even::Gentle, 5.0, -5.0), (Even::Firm, 10.5, -7.5)] {
            let at = |db| {
                makes(
                    sound(false, Tone::Natural, even),
                    sine(1_000.0, db, 2 * RATE),
                )
            };
            assert!(at(-18.0).abs() < 0.5, "{even:?}: {:.2}", at(-18.0));
            for (db, by) in [(-40.0, quiet), (-8.0, loud)] {
                let is = at(db);
                assert!((is - by).abs() < 0.7, "{even:?} at {db}: {is:.2}, not {by}");
            }
        }
    }

    /// Chosen on the air: nothing is heard but the difference.
    #[test]
    fn a_change_is_heard_without_a_click_or_a_hole() {
        let all = sound(true, Tone::Warm, Even::Firm);
        let mut desk = Desk::default();
        let mut samples = sine(440.0, -18.0, 3 * RATE);
        let steepest = |s: &[f32]| {
            let left = s.iter().step_by(CHANNELS);
            let next = left.clone().skip(1);
            left.zip(next).fold(0f32, |m, (a, b)| m.max((a - b).abs()))
        };
        let own = steepest(&samples);
        for (n, block) in samples.chunks_mut(480 * CHANNELS).enumerate() {
            match n {
                50 => drop(desk.set(Made::new(sound(false, Tone::Clear, Even::Gentle)), true)),
                100 => drop(desk.set(Made::new(all), true)),
                // Twice in a hurry, and back to none.
                150 => drop(desk.set(Made::new(sound(false, Tone::Clear, Even::Off)), true)),
                152 => drop(desk.set(Made::new(all), true)),
                200 => drop(desk.set(Made::new(VoiceSound::default()), true)),
                _ => {}
            }
            desk.run(block);
        }
        let is = steepest(&samples);
        assert!(is < 1.6 * own, "a step of {is:.4}, its own is {own:.4}");
        for (n, part) in samples.chunks(480 * CHANNELS).enumerate() {
            let db = level(part);
            assert!((-24.0..-12.0).contains(&db), "{n}0 ms: {db:.1} dBFS");
        }
        assert_eq!(desk.sound(), VoiceSound::default());
        assert!(desk.heard.is_none() && desk.coming.is_none());
    }
}
