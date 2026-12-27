//! Music goes under a voice by itself (SPEC §8.3, v0.4.46 row 55).
//!
//! Whoever is on the air with a voice, the operator or a guest, is listened
//! to on their own bus. While one of them speaks, what is music goes down: the
//! music bus, and a long sound of the library. A sting or a hit is heard in
//! full, and so are the voices.
//!
//! What tells speech from hiss, a fan or a keyboard is a small trained network
//! (RNNoise, in the crate `nnnoiseless`). It takes music for a voice, though,
//! and a microphone in a room with loudspeakers hears the show's own music. So
//! it is also learnt how loud each microphone hears what the show plays, and
//! only what is well above that is somebody speaking. Without it the music
//! would go down for itself, come back, and go down again.

use nnnoiseless::DenoiseState;

use crate::audio::{linear_to_db, Ramp, CHANNELS, SAMPLE_RATE};

/// How far down the music goes unless the operator chooses otherwise.
pub const DEPTH_DB: f32 = -14.0;
/// Shorter, a library sound is a sting or a hit; from here on it is a bed.
pub const BED_SECONDS: usize = 15;

/// It is down before the second word, and stays through a breath.
const DOWN_MS: f32 = 150.0;
const HOLD_FRAMES: usize = SAMPLE_RATE as usize * 6 / 5;
const BACK_MS: f32 = 1_000.0;

/// The network's step: a hundredth of a second.
const HOP: usize = DenoiseState::FRAME_SIZE;
/// How sure of a voice it is to be, and for how many steps in a row: hiss
/// makes it sure for three at the most.
const SURE: f32 = 0.6;
const STEPS: u32 = 5;
/// Nobody speaks more quietly than this into an open microphone, in dBFS; and
/// what the show plays below it is not heard in a room.
const FAINT_DB: f32 = -50.0;
/// How far above what the microphone has of the show itself a voice is.
const ABOVE_DB: f32 = 12.0;

/// A tenth of a second, in frames: what a room is learnt in.
const TENTH: usize = SAMPLE_RATE as usize / 10;
/// It takes the sound this many tenths to go round the room, or to a guest
/// and back.
const ROUND: usize = 10;
/// In that time the music was about as loud throughout, or nothing is learnt.
const STEADY_DB: f32 = 9.0;
/// How many tenths with the show's sound in them are remembered, and how many
/// it takes to say anything.
const LEARNT: usize = 100;
const ENOUGH: usize = 3;

fn power_db(sum: f64, n: usize) -> f32 {
    linear_to_db((sum / n.max(1) as f64).sqrt() as f32)
}

/// How loud a microphone hears what the show plays in the room it is in.
struct Room {
    /// The tenth of a second under way: its length and both sounds' power.
    n: usize,
    mic: f64,
    played: f64,
    /// How loud the show was in the last tenths, in dBFS.
    recent: [f32; ROUND],
    /// How much of it the microphone had, in dB, while it played.
    had: [f32; LEARNT],
    len: usize,
    at: usize,
}

impl Room {
    fn new() -> Self {
        Self {
            n: 0,
            mic: 0.0,
            played: 0.0,
            recent: [-120.0; ROUND],
            had: [0.0; LEARNT],
            len: 0,
            at: 0,
        }
    }

    /// `frames` of the microphone, and of what the show played beside it: the
    /// sums of their squares.
    fn add(&mut self, mic: f64, played: f64, frames: usize) {
        self.n += frames;
        self.mic += mic;
        self.played += played;
        if self.n < TENTH {
            return;
        }
        let (mic, played) = (power_db(self.mic, self.n), power_db(self.played, self.n));
        self.recent.rotate_left(1);
        self.recent[ROUND - 1] = played;
        let quietest = self.recent.iter().copied().fold(f32::MAX, f32::min);
        if quietest > FAINT_DB && self.loudest() - quietest < STEADY_DB {
            self.had[self.at] = mic - played;
            self.at = (self.at + 1) % LEARNT;
            self.len = (self.len + 1).min(LEARNT);
        }
        (self.n, self.mic, self.played) = (0, 0.0, 0.0);
    }

    fn loudest(&self) -> f32 {
        self.recent.iter().copied().fold(-120.0, f32::max)
    }

    /// The loudest the microphone can have the show's own sound now, in dBFS;
    /// `None` when that is not known yet. Between two words it has nothing
    /// else, so it is the least it ever had.
    fn has(&self) -> Option<f32> {
        let playing = self.loudest().max(power_db(self.played, self.n));
        if playing < FAINT_DB {
            return Some(-120.0);
        }
        let least = self.had[..self.len]
            .iter()
            .copied()
            .fold(f32::MAX, f32::min);
        (self.len >= ENOUGH).then_some(playing + least)
    }
}

/// One who may speak: the operator's microphone, or a guest.
pub struct Talker {
    net: Box<DenoiseState<'static>>,
    hop: [f32; HOP],
    cleaned: [f32; HOP],
    n: usize,
    /// For how many steps in a row it was a voice.
    steps: u32,
    /// The loudest step of speech in this block, in dBFS.
    speech: Option<f32>,
    /// The block's power before the fader, and its length: 0 when nothing was
    /// heard of them.
    power: f64,
    frames: usize,
    room: Room,
}

impl std::fmt::Debug for Talker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Talker").finish_non_exhaustive()
    }
}

impl Default for Talker {
    fn default() -> Self {
        Self {
            net: DenoiseState::new(),
            hop: [0.0; HOP],
            cleaned: [0.0; HOP],
            n: 0,
            steps: 0,
            speech: None,
            power: 0.0,
            frames: 0,
            room: Room::new(),
        }
    }
}

impl Talker {
    /// A block of their bus, before its fader.
    pub fn hear(&mut self, block: &[f32]) {
        self.speech = None;
        self.power = 0.0;
        self.frames = block.len() / CHANNELS;
        for frame in block.as_chunks::<CHANNELS>().0 {
            let v = frame.iter().sum::<f32>() / CHANNELS as f32;
            self.power += f64::from(v * v);
            // The network's samples are as large as 16-bit ones.
            self.hop[self.n] = v * 32_767.0;
            self.n += 1;
            if self.n < HOP {
                continue;
            }
            self.n = 0;
            let sure = self.net.process_frame(&mut self.cleaned, &self.hop) > SURE;
            self.steps = if sure { self.steps + 1 } else { 0 };
            if self.steps >= STEPS {
                let sum: f64 = self.hop.iter().map(|v| f64::from(v * v)).sum();
                let db = power_db(sum, HOP) - linear_to_db(32_767.0);
                self.speech = Some(self.speech.map_or(db, |s| s.max(db)));
            }
        }
    }

    /// Whether they spoke in the block just heard, with `played` the power of
    /// everything else in the programme and `gain` their own fader's: `None`
    /// when the show plays and it is not known how loud they have that.
    fn spoke(&mut self, played: f64, gain: f32) -> Option<bool> {
        let frames = std::mem::take(&mut self.frames);
        if frames == 0 {
            return Some(false);
        }
        self.room.add(self.power, played, frames);
        let Some(speech) = self.speech.filter(|s| s + linear_to_db(gain) > FAINT_DB) else {
            return Some(false);
        };
        Some(speech > self.room.has()? + ABOVE_DB)
    }
}

/// How far down the music is, and why.
#[derive(Debug)]
pub struct UnderVoice {
    /// 0 is off.
    depth_db: f32,
    gain: Ramp,
    down: bool,
    /// For how many frames nobody has spoken.
    quiet: usize,
}

impl Default for UnderVoice {
    fn default() -> Self {
        Self {
            depth_db: 0.0,
            gain: Ramp::new(1.0),
            down: false,
            quiet: usize::MAX,
        }
    }
}

impl UnderVoice {
    pub fn is_on(&self) -> bool {
        self.depth_db < 0.0
    }

    pub fn depth_db(&self) -> f32 {
        self.depth_db
    }

    /// How far down the music is now, in dB.
    pub fn now_db(&self) -> f32 {
        linear_to_db(self.gain.value())
    }

    /// While somebody speaks, the music is this much quieter; 0 never.
    pub fn set(&mut self, depth_db: f32) {
        self.depth_db = depth_db.clamp(-60.0, 0.0);
        self.go(self.down && self.is_on());
    }

    #[inline]
    pub fn advance(&mut self) -> f32 {
        self.gain.advance()
    }

    fn go(&mut self, down: bool) {
        self.down = down;
        if down {
            self.gain
                .fade(crate::audio::db_to_linear(self.depth_db), DOWN_MS);
        } else {
            self.gain.fade(1.0, BACK_MS);
        }
    }

    /// After a block of `frames`: everyone who was heard in it, each with
    /// their part of the programme's power and their own gain, and the power
    /// of the whole.
    pub fn after<'a>(
        &mut self,
        talkers: impl Iterator<Item = (&'a mut Talker, f64, f32)>,
        whole: f64,
        frames: usize,
    ) {
        if !self.is_on() {
            return;
        }
        // Not known yet: it stays as it is.
        let spoke = talkers.fold(false, |any, (t, own, gain)| {
            t.spoke((whole - own).max(0.0), gain).unwrap_or(self.down) || any
        });
        self.quiet = if spoke {
            0
        } else {
            self.quiet.saturating_add(frames)
        };
        let down = self.quiet < HOLD_FRAMES;
        if down != self.down {
            self.go(down);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: usize = 480;

    /// The power of a block as loud as `db`.
    fn power(db: f32) -> f64 {
        10f64.powf(f64::from(db) / 10.0) * BLOCK as f64
    }

    /// A room that hears, for `seconds`, the microphone at `mic` dBFS and the
    /// show at `played`.
    fn hears(room: &mut Room, seconds: f32, mic: f32, played: f32) {
        for _ in 0..(seconds * 100.0) as usize {
            room.add(power(mic), power(played), BLOCK);
        }
    }

    fn near(is: Option<f32>, db: f32) {
        assert!(is.is_some_and(|v| (v - db).abs() < 0.2), "{is:?}, not {db}");
    }

    #[test]
    fn a_room_is_known_after_a_second_of_music_and_by_its_quietest() {
        let mut room = Room::new();
        assert_eq!(room.has(), Some(-120.0), "nothing plays");
        hears(&mut room, 1.0, -50.0, -20.0);
        assert_eq!(
            room.has(),
            None,
            "music, and it is not known how loud it comes back"
        );
        hears(&mut room, 0.3, -50.0, -20.0);
        near(room.has(), -50.0);
        // Somebody speaks over it: the microphone has more, and not of the show.
        hears(&mut room, 3.0, -15.0, -20.0);
        near(room.has(), -50.0);
        // Louder music comes back louder, at once.
        hears(&mut room, 0.1, -44.0, -14.0);
        near(room.has(), -44.0);
        // It goes round the room for a second after it has stopped.
        hears(&mut room, 0.8, -60.0, -90.0);
        near(room.has(), -44.0);
        hears(&mut room, 0.3, -60.0, -90.0);
        assert_eq!(room.has(), Some(-120.0));
    }

    #[test]
    fn a_show_that_leaps_about_teaches_nothing() {
        let mut room = Room::new();
        for _ in 0..20 {
            hears(&mut room, 0.2, -50.0, -10.0);
            hears(&mut room, 0.2, -50.0, -30.0);
        }
        assert_eq!(room.len, 0, "which of the two came back is not known");
        assert_eq!(room.has(), None);
    }

    /// One who has just been heard to speak at `speech` dBFS, or not to.
    fn heard(t: &mut Talker, speech: Option<f32>) {
        t.speech = speech;
        t.power = power(speech.unwrap_or(-70.0));
        t.frames = BLOCK;
    }

    /// `seconds` of them, the show playing at `played`; the music's gain then.
    fn go(
        u: &mut UnderVoice,
        t: &mut Talker,
        seconds: f32,
        speech: Option<f32>,
        played: f32,
    ) -> f32 {
        for _ in 0..(seconds * 100.0) as usize {
            heard(t, speech);
            u.after([(&mut *t, 0.0, 1.0)].into_iter(), power(played), BLOCK);
            for _ in 0..BLOCK {
                u.advance();
            }
        }
        u.now_db()
    }

    #[test]
    fn music_goes_down_for_a_word_stays_for_a_breath_and_comes_back() {
        let (mut u, mut t) = (UnderVoice::default(), Talker::default());
        assert!(!u.is_on());
        assert_eq!(
            go(&mut u, &mut t, 1.0, Some(-20.0), -90.0),
            0.0,
            "off, it stays"
        );
        u.set(DEPTH_DB);
        assert!((go(&mut u, &mut t, 0.2, Some(-20.0), -90.0) - DEPTH_DB).abs() < 0.1);
        assert!(
            (go(&mut u, &mut t, 1.1, None, -90.0) - DEPTH_DB).abs() < 0.1,
            "a breath"
        );
        assert_eq!(go(&mut u, &mut t, 1.3, None, -90.0), 0.0, "and back");
        go(&mut u, &mut t, 0.2, Some(-20.0), -90.0);
        u.set(-8.0);
        assert!(
            (go(&mut u, &mut t, 0.2, Some(-20.0), -90.0) + 8.0).abs() < 0.1,
            "less, while it is down"
        );
        u.set(0.0);
        assert_eq!(
            go(&mut u, &mut t, 1.1, Some(-20.0), -90.0),
            0.0,
            "switched off, it comes back"
        );
    }

    #[test]
    fn a_voice_is_well_above_what_the_microphone_has_of_the_show() {
        let (mut u, mut t) = (UnderVoice::default(), Talker::default());
        u.set(DEPTH_DB);
        // The show plays and the room is not known: it stays as it is, up...
        assert_eq!(go(&mut u, &mut t, 0.5, Some(-30.0), -20.0), 0.0);
        // ...and known to come back at -30, that is no voice. 14 dB more is.
        assert_eq!(go(&mut u, &mut t, 2.0, Some(-30.0), -20.0), 0.0);
        assert_eq!(go(&mut u, &mut t, 0.3, Some(-20.0), -20.0), 0.0);
        assert!((go(&mut u, &mut t, 0.3, Some(-16.0), -20.0) - DEPTH_DB).abs() < 0.1);

        // Down already when music begins that is not known yet: it stays down.
        let (mut u, mut t) = (UnderVoice::default(), Talker::default());
        u.set(DEPTH_DB);
        go(&mut u, &mut t, 0.3, Some(-20.0), -90.0);
        assert!((go(&mut u, &mut t, 0.9, Some(-20.0), -20.0) - DEPTH_DB).abs() < 0.1);
    }

    #[test]
    fn one_whose_fader_is_shut_or_who_is_faint_moves_nothing() {
        let (mut u, mut t) = (UnderVoice::default(), Talker::default());
        u.set(DEPTH_DB);
        assert_eq!(go(&mut u, &mut t, 0.5, Some(FAINT_DB - 1.0), -90.0), 0.0);
        for _ in 0..50 {
            heard(&mut t, Some(-20.0));
            u.after([(&mut t, 0.0, 0.0)].into_iter(), 0.0, BLOCK);
            u.advance();
        }
        assert_eq!(u.now_db(), 0.0);
        // Nor does one nothing was heard of, whatever they said last.
        t.speech = Some(-20.0);
        t.frames = 0;
        u.after([(&mut t, 0.0, 1.0)].into_iter(), 0.0, BLOCK);
        assert!(!u.down);
        // Of two, one is enough, and both are asked: each learns its room.
        let mut other = Talker::default();
        heard(&mut other, None);
        heard(&mut t, Some(-20.0));
        let n = other.room.n;
        u.after(
            [(&mut t, 0.0, 1.0), (&mut other, 0.0, 1.0)].into_iter(),
            0.0,
            BLOCK,
        );
        assert!(u.down);
        assert_eq!(other.room.n, n + BLOCK);
    }
}
