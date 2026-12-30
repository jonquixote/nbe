//! What is said into the microphone, in words (SPEC v0.4.46 row 85, §10.6).
//!
//! A program of its own writes it down, so a slow or a broken one costs the
//! show nothing. It gets the microphone's bus as the audience has it, after
//! its fader, its mute and talkback: what is said to a guest alone, or into a
//! muted microphone, is never in it, and neither is anything the show plays.
//! It says each word once, when it is sure of it, with the count of samples
//! it began at, and that count is a master frame here: no clock but the
//! show's own is asked.
//!
//! The program (`NBE_SCRIBE_BIN`) reads 16-bit samples, one channel, 16 kHz,
//! on its input, until that closes. It writes one JSON line for each thing:
//!
//! - `{"on":"ready"}`: it has its model and listens;
//! - `{"on":"word","word":"Good","at":16000,"len":3200}`: in samples since
//!   the first it was given;
//! - `{"on":"pause"}`: whoever spoke has stopped for a moment;
//! - `{"on":"heard","at":32000}`: how far it is, once a second or more often.

use crate::audio::{CHANNELS, SAMPLE_RATE};
use crate::lock::LockExt;
use crate::record::AudioTap;
use nbe_protocol::HeardWord;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The rate the program is given the voice at: what speech models are made for.
const RATE: u32 = 16_000;
/// Samples of the show for one of those.
const THIN: usize = (SAMPLE_RATE / RATE) as usize;
/// How often the voice is handed over.
const EVERY: Duration = Duration::from_millis(50);
/// A model is read from the disk before the first word: this long at the most.
const SLOW_START: Duration = Duration::from_secs(60);
/// One that says nothing of how far it is for so long is stuck.
const SILENT_IS_STUCK: Duration = Duration::from_secs(10);
/// Until a program that ended is started again: at first, and at the most.
const RESTART_WAIT: (Duration, Duration) = (Duration::from_secs(1), Duration::from_secs(60));
/// One that ran this long had started well.
const RAN_WELL: Duration = Duration::from_secs(60);
/// Places the voice jumped to that are remembered.
const MARKS: usize = 64;
/// The most of a word that travels, in letters: a line of a caption.
const WORD_MAX: usize = 32;
/// And in frames: more than anybody takes for one.
const WORD_FRAMES_MAX: u64 = 3600;
/// The most words that wait to be told.
const WAITING_MAX: usize = 256;

/// The program, if there is one.
pub fn scribe_program() -> Option<PathBuf> {
    std::env::var_os("NBE_SCRIBE_BIN")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
}

/// Whether it is wanted, and what comes of it.
#[derive(Debug, Default)]
pub struct Desk {
    pub wanted: bool,
    on: Option<Hearing>,
    pub news: Arc<Mutex<News>>,
}

impl Desk {
    /// As it is wanted, while the show runs and at no other time. What the
    /// microphone's bus is to go into from now on.
    pub fn sync(
        &mut self,
        runs: bool,
        house_rate: u32,
        program: impl FnOnce() -> Option<PathBuf>,
    ) -> Option<Arc<AudioTap>> {
        if !(self.wanted && runs) {
            self.on = None;
            self.news.locked().is(Hears::Off);
            return None;
        }
        if self.on.is_none() {
            let Some(program) = program() else {
                self.news.locked().is(Hears::Missing);
                return None;
            };
            // Its news are its own: one that is still ending says no more.
            let news = Arc::new(Mutex::new(News {
                hears: Hears::Starting,
                ..News::default()
            }));
            match Hearing::start(&program, house_rate, news.clone()) {
                Ok(on) => (self.on, self.news) = (Some(on), news),
                Err(e) => tracing::error!(error = %e, "no thread to hear the microphone with"),
            }
        }
        self.on.as_ref().map(Hearing::tap)
    }
}

/// How it is with the program that writes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Hears {
    /// Nobody asked for it, or the show does not run.
    #[default]
    Off,
    /// It is not on this Mac.
    Missing,
    Starting,
    On,
    /// It ended, and is started again.
    Stopped,
}

impl Hears {
    pub fn word(self) -> &'static str {
        match self {
            Hears::Off => "off",
            Hears::Missing => "missing",
            Hears::Starting => "starting",
            Hears::On => "on",
            Hears::Stopped => "stopped",
        }
    }
}

/// What there is to tell the control plane.
#[derive(Debug, Default)]
pub struct News {
    hears: Hears,
    words: Vec<HeardWord>,
    pause: bool,
    told: Option<Hears>,
}

impl News {
    fn is(&mut self, hears: Hears) {
        self.hears = hears;
    }

    fn word(&mut self, w: HeardWord) {
        if self.words.len() < WAITING_MAX {
            self.words.push(w);
        }
    }

    /// Whoever listens has begun anew, and knows nothing.
    pub fn tell_again(&mut self) {
        self.told = None;
    }

    /// What is new since the last time: how it is, the words, and whether a
    /// pause came after them.
    pub fn take(&mut self) -> Option<(Hears, Vec<HeardWord>, bool)> {
        if self.words.is_empty() && !self.pause && self.told == Some(self.hears) {
            return None;
        }
        self.told = Some(self.hears);
        let pause = std::mem::take(&mut self.pause);
        Some((self.hears, std::mem::take(&mut self.words), pause))
    }
}

/// From 48 kHz, both sides, to 16 kHz and one.
struct Thinner {
    filter: Vec<f32>,
    /// The last samples, for the filter to begin on.
    before: Vec<f32>,
    /// How many more to pass over until the next one is due.
    skip: usize,
}

impl Thinner {
    fn new() -> Self {
        // A windowed sinc: what is above 8 kHz would come back as a whistle.
        const TAPS: usize = 72;
        let cutoff = 7_000.0 / f64::from(SAMPLE_RATE);
        let mut filter: Vec<f64> = (0..TAPS)
            .map(|n| {
                let t = n as f64 - (TAPS - 1) as f64 / 2.0;
                let x = 2.0 * std::f64::consts::PI * cutoff * t;
                let turn = 2.0 * std::f64::consts::PI * (n as f64 + 0.5) / TAPS as f64;
                x.sin() / x * (0.5 - 0.5 * turn.cos())
            })
            .collect();
        let sum: f64 = filter.iter().sum();
        filter.iter_mut().for_each(|h| *h /= sum);
        Self {
            before: vec![0.0; TAPS - 1],
            filter: filter.into_iter().map(|h| h as f32).collect(),
            skip: 0,
        }
    }

    fn take(&mut self, block: &[f32], out: &mut Vec<u8>) {
        self.before.extend(
            block
                .as_chunks::<CHANNELS>()
                .0
                .iter()
                .map(|f| f.iter().sum::<f32>() / CHANNELS as f32),
        );
        let taps = self.filter.len();
        let ends = self.before.len() + 1 - taps;
        let mut at = self.skip;
        while at < ends {
            let from = &self.before[at..at + taps];
            let v: f32 = self.filter.iter().zip(from).map(|(h, x)| h * x).sum();
            out.extend(((v.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
            at += THIN;
        }
        self.skip = at - ends;
        self.before.drain(..ends);
    }
}

/// Which of the show's samples the program's are.
#[derive(Debug, Default)]
struct Places {
    /// So many given, and the show's sample the next one is.
    marks: VecDeque<(u64, i64)>,
}

impl Places {
    /// The next one given, the `given`th, is the show's `pos`.
    fn note(&mut self, given: u64, pos: i64) {
        if self.of(given) == Some(pos) {
            return;
        }
        if self.marks.len() == MARKS {
            self.marks.pop_front();
        }
        self.marks.push_back((given, pos));
    }

    fn of(&self, given: u64) -> Option<i64> {
        let (from, pos) = self.marks.iter().rev().find(|(from, _)| *from <= given)?;
        Some(pos + (given - from) as i64 * THIN as i64)
    }

    /// The master frame the program's sample `given` is in.
    fn frame(&self, given: u64, house_rate: u32) -> Option<u64> {
        let pos = u64::try_from(self.of(given)?).ok()?;
        Some(pos * u64::from(house_rate) / u64::from(SAMPLE_RATE))
    }
}

struct Ear {
    program: PathBuf,
    house_rate: u32,
    tap: Arc<AudioTap>,
    news: Arc<Mutex<News>>,
    stop: AtomicBool,
}

/// One run of the program.
#[derive(Default)]
struct Run {
    places: Mutex<Places>,
    given: AtomicU64,
    over: AtomicBool,
}

impl Ear {
    fn is_over(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// The thread: a program, what it says until it ends, and the next.
    fn run(&self) {
        let mut wait = RESTART_WAIT.0;
        while !self.is_over() {
            self.news.locked().is(Hears::Starting);
            let began = Instant::now();
            match self.start() {
                Ok(child) => self.listen(child),
                Err(e) => tracing::warn!(error = %e, "what writes the captions did not start"),
            }
            if self.is_over() {
                break;
            }
            self.news.locked().is(Hears::Stopped);
            if began.elapsed() >= RAN_WELL {
                wait = RESTART_WAIT.0;
            }
            tracing::warn!(
                ran_ms = began.elapsed().as_millis() as u64,
                wait_ms = wait.as_millis() as u64,
                "what writes the captions ended; starting it again"
            );
            let until = Instant::now() + wait;
            while Instant::now() < until && !self.is_over() {
                std::thread::sleep(EVERY);
            }
            wait = (wait * 2).min(RESTART_WAIT.1);
        }
        self.news.locked().is(Hears::Off);
    }

    fn start(&self) -> std::io::Result<Child> {
        // Behind everything the show does, whatever it needs.
        Command::new("/usr/bin/nice")
            .args(["-n", "10"])
            .arg(&self.program)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
    }

    fn listen(&self, mut child: Child) {
        let (Some(into), Some(out)) = (child.stdin.take(), child.stdout.take()) else {
            return;
        };
        let run = Run::default();
        // What was said before it was there is not written down late.
        drop(self.tap.drain_segments());
        std::thread::scope(|s| {
            let (say, said) = std::sync::mpsc::channel();
            s.spawn(|| self.feed(into, &run));
            s.spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if say.send(line).is_err() {
                        break;
                    }
                }
            });
            let mut patience = (Instant::now(), SLOW_START);
            loop {
                match said.recv_timeout(EVERY) {
                    Ok(line) => {
                        if self.hear(&line, &run) {
                            patience = (Instant::now(), SILENT_IS_STUCK);
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                if self.is_over() {
                    break;
                }
                if patience.0.elapsed() > patience.1 {
                    tracing::warn!("what writes the captions stopped answering; ending it");
                    break;
                }
            }
            run.over.store(true, Ordering::SeqCst);
            // Also what a write waits for.
            let _ = child.kill();
            let _ = child.wait();
        });
    }

    /// The voice, to the program. A slow one is waited for here and nowhere
    /// else: the tap loses the oldest meanwhile, and the places say so.
    fn feed(&self, mut into: ChildStdin, run: &Run) {
        let mut thin = Thinner::new();
        let mut bytes = Vec::new();
        while !run.over.load(Ordering::SeqCst) {
            for (pos, block) in self.tap.drain_segments() {
                let given = run.given.load(Ordering::SeqCst);
                if let Some(pos) = pos {
                    run.places.locked().note(given, pos + thin.skip as i64);
                }
                bytes.clear();
                thin.take(&block, &mut bytes);
                run.given
                    .store(given + bytes.len() as u64 / 2, Ordering::SeqCst);
                if into.write_all(&bytes).is_err() {
                    return;
                }
            }
            std::thread::sleep(EVERY);
        }
    }

    /// One line; whether it was one. A library may print others.
    fn hear(&self, line: &str, run: &Run) -> bool {
        let Ok(said) = serde_json::from_str::<serde_json::Value>(line) else {
            return false;
        };
        let given = run.given.load(Ordering::SeqCst);
        let count = |k: &str| said.get(k).and_then(|v| v.as_u64()).filter(|n| *n <= given);
        match said.get("on").and_then(|v| v.as_str()) {
            Some("ready") => self.news.locked().is(Hears::On),
            Some("word") => {
                let word: String = said
                    .get("word")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .chars()
                    .filter(|c| !c.is_control() && !c.is_whitespace())
                    .take(WORD_MAX)
                    .collect();
                let Some(at) = count("at").filter(|_| !word.is_empty()) else {
                    return true;
                };
                let until = (at + count("len").unwrap_or(0)).min(given);
                let places = run.places.locked();
                let Some(frame) = places.frame(at, self.house_rate) else {
                    return true;
                };
                let end = places.frame(until, self.house_rate).unwrap_or(frame);
                self.news.locked().word(HeardWord {
                    word,
                    frame,
                    frames: end.saturating_sub(frame).clamp(1, WORD_FRAMES_MAX),
                });
            }
            Some("pause") => self.news.locked().pause = true,
            Some("heard") => {}
            _ => return false,
        }
        true
    }
}

/// The program while it runs. Dropping it ends it, without waiting for that.
pub struct Hearing {
    ear: Arc<Ear>,
}

impl std::fmt::Debug for Hearing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hearing").finish_non_exhaustive()
    }
}

impl Drop for Hearing {
    fn drop(&mut self) {
        self.ear.stop.store(true, Ordering::SeqCst);
    }
}

impl Hearing {
    /// Start `program` on what comes into [`Self::tap`].
    pub fn start(program: &Path, house_rate: u32, news: Arc<Mutex<News>>) -> std::io::Result<Self> {
        let ear = Arc::new(Ear {
            program: program.to_path_buf(),
            house_rate,
            tap: Arc::new(AudioTap::new()),
            news,
            stop: AtomicBool::new(false),
        });
        let runs = ear.clone();
        std::thread::Builder::new()
            .name("hear".into())
            .spawn(move || runs.run())?;
        Ok(Self { ear })
    }

    /// Where the microphone goes to be heard.
    pub fn tap(&self) -> Arc<AudioTap> {
        self.ear.tap.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|n| {
                let t = n as f64 / f64::from(SAMPLE_RATE);
                let v = (2.0 * std::f64::consts::PI * hz * t).sin() as f32 * 0.5;
                [v, v]
            })
            .collect()
    }

    fn thinned(input: &[f32], step: usize) -> Vec<f32> {
        let (mut thin, mut out) = (Thinner::new(), Vec::new());
        for block in input.chunks(step * CHANNELS) {
            thin.take(block, &mut out);
        }
        out.as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from(i16::from_le_bytes(*b)) / 32_767.0)
            .collect()
    }

    fn power(v: &[f32]) -> f32 {
        v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32
    }

    #[test]
    fn a_voice_is_thinned_whole_whatever_the_blocks_and_nothing_folds_back() {
        let speech = tone(1_000.0, 48_000);
        let once = thinned(&speech, 48_000);
        assert_eq!(once.len(), 16_000);
        for step in [1_600, 512, 7, 1] {
            assert_eq!(thinned(&speech, step), once, "in blocks of {step}");
        }
        assert!((power(&once[100..]) - 0.125).abs() < 0.002);
        // 11 kHz would be heard at 5.
        assert!(power(&thinned(&tone(11_000.0, 48_000), 800)[100..]) < 1e-6);
    }

    #[test]
    fn a_count_of_samples_is_a_frame_of_the_show() {
        let mut p = Places::default();
        assert_eq!(p.frame(0, 30), None);
        p.note(0, 480_000);
        p.note(800, 482_400); // it goes on: nothing new
        assert_eq!(p.marks.len(), 1);
        assert_eq!(p.frame(0, 30), Some(300));
        assert_eq!(p.frame(16_000, 30), Some(330));
        // Two seconds of it were lost.
        p.note(16_000, 480_000 + 3 * 48_000);
        assert_eq!(p.frame(15_999, 30), Some(329));
        assert_eq!(p.frame(16_000, 30), Some(390));
        assert_eq!(p.frame(16_000, 60), Some(780));
        // Before the show's clock began there is no frame.
        let mut early = Places::default();
        early.note(0, -4_800);
        assert_eq!(early.frame(0, 30), None);
        assert_eq!(early.frame(1_600, 30), Some(0));
    }

    #[test]
    fn it_is_told_once_and_to_one_who_begins_anew_again() {
        let mut n = News::default();
        assert_eq!(n.take(), Some((Hears::Off, vec![], false)));
        assert_eq!(n.take(), None);
        n.is(Hears::On);
        n.pause = true;
        assert_eq!(n.take(), Some((Hears::On, vec![], true)));
        assert_eq!(n.take(), None);
        n.tell_again();
        assert_eq!(n.take(), Some((Hears::On, vec![], false)));
    }
}
