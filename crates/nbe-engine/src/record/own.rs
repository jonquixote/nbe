//! Every guest in a file of their own, beside the show's recording (SPEC
//! v0.4.46 row 94, §9.3): their picture without the show's graphics around it,
//! and their voice as it came in, before its fader, its mute and the door
//! that keeps them backstage (row 92).
//!
//! A file of theirs begins and ends with the take, whenever they come and go:
//! an editor lays the files under each other and they fit. Where they are not
//! there it is black and silent.
//!
//! The show's own recording comes first. These have a writer of their own each,
//! are not begun and do not go on where the disk grows short, and one that
//! fails is said in the log and in telemetry and fails nothing else.

use crate::guest::{GUEST_H, GUEST_W};
use crate::live::LiveFrame;
use crate::lock::LockExt;
use crate::record::align::TakeAudio;
use crate::record::writer::RecordingWriter;
use crate::record::{AudioTap, RecordError, RecordParams};
use nbe_decode::encode::{EncodeSession, EncodedUnit};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Enough for a face at 720p; about 1.8 GB an hour.
const BITRATE: u32 = 4_000_000;
/// A guest's file is not begun with less than this free: the show's own
/// recording needs it.
pub const START_FREE_MIB: f64 = 4096.0;
/// And ends itself below this, well before the show's own warns
/// ([`crate::record::thread::RECORD_WARN_FREE_MIB`]).
pub const STOP_FREE_MIB: f64 = 2048.0;
/// Pictures waiting for the encoder, 3.7 MB each. A full queue sheds.
const QUEUE: usize = 4;
const POLL: Duration = Duration::from_millis(50);
/// Seconds a black picture stands before the next, so that an hour without
/// them is 900 pictures; the writer holds back no more than six of sound.
const DARK: u64 = 4;
/// How long the files get to end once the take has.
const STOP_TIMEOUT: Duration = Duration::from_millis(1500);
/// How long an end waits for the last of the voice.
const TAIL_WAIT: Duration = Duration::from_millis(300);

/// Where a guest's pictures and their voice go.
pub type Way = (Arc<Pictures>, Arc<AudioTap>);

/// The master frame it is now, or none while the clock stands.
pub type Clock = Arc<dyn Fn() -> Option<u64> + Send + Sync>;

/// A picture, and the master frame it came at.
type Seen = (u64, Vec<u8>);

/// The master frames the take's first and last picture were drawn at, as its
/// thread knows them.
#[derive(Debug, Default)]
pub struct Span {
    pub first: OnceLock<u64>,
    pub last: OnceLock<u64>,
}

/// The way of a guest's pictures into their file, from wherever they are
/// received.
pub struct Pictures {
    to: SyncSender<Seen>,
    clock: Clock,
    /// The master frame of the last, and one more; 0 before any.
    last: AtomicU64,
}

impl std::fmt::Debug for Pictures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pictures")
    }
}

impl Pictures {
    /// Never waits: a picture that finds the queue full is not in the file,
    /// and the one before it stands a frame longer.
    pub fn put(&self, frame: &LiveFrame) {
        let Some(now) = (self.clock)() else { return };
        if (frame.width, frame.height) != (GUEST_W, GUEST_H)
            || self.last.swap(now + 1, Ordering::SeqCst) == now + 1
        {
            return;
        }
        let bytes = frame.pixels.read(GUEST_W, GUEST_H, |b, _| b.to_vec());
        if let Some(bytes) = bytes {
            let _ = self.to.try_send((now, bytes));
        }
    }
}

struct One {
    pictures: Arc<Pictures>,
    tap: Arc<AudioTap>,
    file_name: String,
    stop: Arc<AtomicBool>,
    /// Why it ended before the take did.
    ended: Arc<Mutex<Option<String>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// The guests' files of one take.
pub struct OwnFiles {
    params: RecordParams,
    span: Arc<Span>,
    guests: BTreeMap<String, One>,
    /// Who has none, and why.
    refused: BTreeMap<String, String>,
}

impl OwnFiles {
    /// `take` is what the show's own file is made with.
    pub fn new(take: &RecordParams, span: Arc<Span>) -> Self {
        let params = RecordParams {
            width: GUEST_W,
            height: GUEST_H,
            ..take.clone()
        };
        Self {
            params,
            span,
            guests: BTreeMap::new(),
            refused: BTreeMap::new(),
        }
    }

    /// Where a guest's pictures and voice go from now on. One who was here
    /// before in this take goes on in the same file.
    pub fn of(&mut self, guest_id: &str, name: &str, clock: Clock) -> Result<Way, RecordError> {
        let way = self.begin(guest_id, name, clock);
        match &way {
            Ok(_) => self.refused.remove(guest_id),
            Err(e) => self.refused.insert(guest_id.into(), e.to_string()),
        };
        way
    }

    fn begin(&mut self, guest_id: &str, name: &str, clock: Clock) -> Result<Way, RecordError> {
        if let Some(one) = self.guests.get(guest_id) {
            return Ok((one.pictures.clone(), one.tap.clone()));
        }
        let free = crate::record::thread::take_free_mib(&self.params.directory);
        if let Some(mib) = free.ok().filter(|mib| *mib < START_FREE_MIB) {
            return Err(RecordError::Disk(format!(
                "{mib:.0} MiB free; under {START_FREE_MIB:.0} the show's own recording has it all"
            )));
        }
        let mut params = self.params.clone();
        let named = self.free_name(name);
        params.start_timestamp = format!("{}_{named}", params.start_timestamp);
        let (to, pictures) = std::sync::mpsc::sync_channel(QUEUE);
        let tap = Arc::new(AudioTap::new());
        let stop = Arc::new(AtomicBool::new(false));
        let ended = Arc::new(Mutex::new(None));
        let title = if name.is_empty() { &named } else { name };
        let me = Writing {
            title: title.to_string(),
            params,
            span: self.span.clone(),
            clock: clock.clone(),
            pictures,
            tap: tap.clone(),
            stop: stop.clone(),
        };
        let (note, who) = (ended.clone(), guest_id.to_string());
        let thread = std::thread::Builder::new()
            .name(format!("nbe-own-{guest_id}"))
            .spawn(move || match me.run() {
                Ok(End::WithTheTake(path)) => {
                    tracing::info!(guest = %who, file = %path.display(), "record: a guest's own file is whole");
                }
                Ok(End::Nothing) => {}
                Ok(End::NoRoom(why)) => {
                    tracing::warn!(guest = %who, %why, "record: a guest's own file ended early");
                    *note.locked() = Some(why);
                }
                Err(e) => {
                    tracing::error!(guest = %who, err = %e, "record: a guest's own file failed");
                    *note.locked() = Some(e.to_string());
                }
            })
            .map_err(|e| RecordError::Input(format!("a guest's file has no thread: {e}")))?;
        let one = One {
            pictures: Arc::new(Pictures {
                to,
                clock,
                last: AtomicU64::new(0),
            }),
            tap,
            file_name: named,
            stop,
            ended,
            thread: Some(thread),
        };
        let way = (one.pictures.clone(), one.tap.clone());
        self.guests.insert(guest_id.to_string(), one);
        Ok(way)
    }

    /// What tells this guest's file from the others': their name, and a number
    /// where two have the same. This Mac's disk does not tell "Ana" from "ANA".
    fn free_name(&self, name: &str) -> String {
        let own = if name.contains(|c: char| c.is_ascii_alphanumeric()) {
            crate::record::sanitize_component(name)
        } else {
            "Guest".into()
        };
        let taken = |n: &String| {
            let mut all = self.guests.values();
            all.any(|g| g.file_name.eq_ignore_ascii_case(n))
        };
        let numbered = (2..).map(|n| format!("{own}-{n}"));
        std::iter::once(own.clone())
            .chain(numbered)
            .find(|n| !taken(n))
            .expect("the numbers do not end")
    }

    /// Whose files are being written, and whose ended before the take, with why.
    pub fn lines(&self) -> Vec<nbe_protocol::RecordGuestLine> {
        let line = |(id, one): (&String, &One)| nbe_protocol::RecordGuestLine {
            guest_id: id.clone(),
            ended: one.ended.locked().clone(),
        };
        let none = |(id, why): (&String, &String)| nbe_protocol::RecordGuestLine {
            guest_id: id.clone(),
            ended: Some(why.clone()),
        };
        let theirs = self.guests.iter().map(line);
        theirs.chain(self.refused.iter().map(none)).collect()
    }

    /// What tells each one's file from the others', by guest.
    pub fn names(&self) -> Vec<&str> {
        self.guests.values().map(|g| &*g.file_name).collect()
    }

    /// The take ends: no picture later than now goes in.
    pub fn hold(&self) {
        for one in self.guests.values() {
            one.stop.store(true, Ordering::SeqCst);
        }
    }

    /// Waits until they are whole, the take being over. One that needs longer
    /// goes on by itself.
    pub fn finish(&mut self) {
        self.hold();
        let until = Instant::now() + STOP_TIMEOUT;
        for (id, one) in &mut self.guests {
            let Some(thread) = one.thread.take() else {
                continue;
            };
            while !thread.is_finished() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(2));
            }
            if thread.is_finished() {
                let _ = thread.join();
            } else {
                tracing::warn!(guest = %id, "record: a guest's own file is still being ended");
            }
        }
    }
}

impl Drop for OwnFiles {
    /// However the take went, no thread is left behind.
    fn drop(&mut self) {
        self.hold();
    }
}

enum End {
    WithTheTake(PathBuf),
    /// The take had no picture.
    Nothing,
    NoRoom(String),
}

struct Writing {
    title: String,
    params: RecordParams,
    span: Arc<Span>,
    clock: Clock,
    pictures: Receiver<Seen>,
    tap: Arc<AudioTap>,
    stop: Arc<AtomicBool>,
}

fn sound_at(frame: u64, fps: u32) -> i64 {
    frame as i64 * i64::from(crate::audio::SAMPLE_RATE) / i64::from(fps.max(1))
}

/// Whether a picture that came at `at` is on as the take begins at `first`:
/// not one from long before, and not one of a guest who comes later.
fn still_on(at: u64, first: u64, fps: u32) -> bool {
    at <= first && first - at < u64::from(fps)
}

impl Writing {
    fn run(self) -> Result<End, RecordError> {
        let Some((first, seen)) = self.first() else {
            return Ok(End::Nothing);
        };
        let fps = self.params.fps;
        let mut file = File::open(&self, first)?;
        match seen {
            // Who is here already is seen from the first picture on.
            Some((at, bgra)) if still_on(at, first, fps) => {
                file.theirs(first, bgra)?;
            }
            seen => {
                file.dark(first)?;
                if let Some((at, bgra)) = seen {
                    file.picture(at, bgra)?;
                }
            }
        }
        let mut looked = Instant::now();
        let mut no_room = None;
        while !self.stop.load(Ordering::SeqCst) && no_room.is_none() {
            // What was drawn and rendered half a second ago has all arrived,
            // as of now: the clock is read before what waits is taken.
            let settled = (self.clock)().map(|now| now.saturating_sub(u64::from(fps) / 2));
            let mut picture = self.pictures.recv_timeout(POLL).ok();
            file.came.extend(self.tap.drain_segments());
            if let Some(settled) = settled {
                file.settled = sound_at(settled, fps);
            }
            for _ in 0..=QUEUE {
                let Some((at, bgra)) = picture else { break };
                file.picture(at, bgra)?;
                picture = self.pictures.try_recv().ok();
            }
            if let Some(settled) = settled {
                file.dark_until(settled)?;
            }
            if looked.elapsed() > Duration::from_secs(1) {
                looked = Instant::now();
                let free = crate::record::thread::take_free_mib(&self.params.directory);
                no_room = free.ok().filter(|mib| *mib < STOP_FREE_MIB);
            }
        }
        let last = match no_room {
            Some(_) => file.shown,
            None => self.last().unwrap_or(file.shown).max(file.shown),
        };
        while let Ok((at, picture)) = self.pictures.try_recv() {
            if at <= last {
                file.picture(at, picture)?;
            }
        }
        file.dark_until(last)?;
        file.hold_until(last)?;
        let end = sound_at(last + 1, fps);
        self.wait_for_voice(end);
        file.came.extend(self.tap.drain_segments());
        let path = file.close(end)?;
        Ok(match no_room {
            Some(mib) => End::NoRoom(format!(
                "ended to leave the disk to the show's own recording: {mib:.0} MiB free"
            )),
            None => End::WithTheTake(path),
        })
    }

    /// The take's first picture, and the guest's last until then; none if the
    /// take ends without one.
    fn first(&self) -> Option<(u64, Option<Seen>)> {
        let mut seen = None;
        loop {
            let first = self.span.first.get();
            seen = self.pictures.try_iter().last().or(seen);
            if let Some(first) = first {
                return Some((*first, seen));
            }
            if self.stop.load(Ordering::SeqCst) {
                return None;
            }
            seen = self.pictures.recv_timeout(POLL).ok().or(seen);
        }
    }

    /// The take's last picture, once its thread has said it.
    fn last(&self) -> Option<u64> {
        let from = Instant::now();
        while self.span.last.get().is_none() && from.elapsed() < STOP_TIMEOUT {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.span.last.get().copied()
    }

    /// For the last of it, of one who is still here.
    fn wait_for_voice(&self, end: i64) {
        let near = end - i64::from(crate::audio::SAMPLE_RATE);
        let from = Instant::now();
        while from.elapsed() < TAIL_WAIT {
            match self.tap.end_position() {
                Some(at) if (near..end).contains(&at) => {
                    std::thread::sleep(Duration::from_millis(2));
                }
                _ => return,
            }
        }
    }
}

struct File {
    encoder: EncodeSession,
    writer: Option<RecordingWriter>,
    params: RecordParams,
    title: String,
    first: u64,
    /// The master frame of the last picture given to the encoder.
    shown: u64,
    /// The last picture of theirs, while it is on.
    picture: Option<Vec<u8>>,
    black: Arc<Vec<u8>>,
    /// Their voice as the graph gave it, with where; not yet taken in.
    came: VecDeque<(Option<i64>, Vec<f32>)>,
    sound: TakeAudio,
    /// The master audio frame up to which all of it has come.
    settled: i64,
}

impl File {
    fn open(of: &Writing, first: u64) -> Result<Self, RecordError> {
        let p = &of.params;
        let mut encoder = EncodeSession::open(p.width, p.height, p.fps, BITRATE)
            .map_err(|e| RecordError::Input(e.to_string()))?;
        encoder.set_drain_delivered(true);
        Ok(Self {
            encoder,
            writer: None,
            params: p.clone(),
            title: of.title.clone(),
            first,
            shown: first,
            picture: None,
            black: Arc::new([0, 0, 0, 255].repeat((GUEST_W * GUEST_H) as usize)),
            came: VecDeque::new(),
            sound: TakeAudio::new(sound_at(first, p.fps)),
            settled: sound_at(first, p.fps),
        })
    }

    fn show(&mut self, bgra: &[u8], at: u64) -> Result<(), RecordError> {
        let units = self
            .encoder
            .encode_bgra_at(bgra, at - self.first)
            .map_err(|e| RecordError::Input(e.to_string()))?;
        self.shown = at;
        self.push(&units)
    }

    /// The voice goes in beside the pictures that came back from the encoder,
    /// never ahead of them: the writer keeps a few seconds of either.
    fn push(&mut self, units: &[EncodedUnit]) -> Result<(), RecordError> {
        for unit in units {
            if self.writer.is_none() {
                let sets = self.encoder.parameter_sets();
                (self.params.sps, self.params.pps) = sets.unwrap_or_default();
                self.writer = Some(RecordingWriter::create_titled(&self.params, &self.title)?);
            }
            let writer = self.writer.as_mut().expect("made above");
            writer.push_video(unit)?;
            let frame = (unit.pts_seconds * f64::from(self.params.fps)).round() as u64;
            self.pour(
                self.settled
                    .min(sound_at(self.first + frame, self.params.fps)),
            )?;
        }
        Ok(())
    }

    /// A picture of theirs; not one from before the last.
    fn picture(&mut self, at: u64, bgra: Vec<u8>) -> Result<(), RecordError> {
        if at <= self.shown {
            return Ok(());
        }
        self.dark_until(at - 1)?;
        self.theirs(at, bgra)
    }

    fn theirs(&mut self, at: u64, bgra: Vec<u8>) -> Result<(), RecordError> {
        self.show(&bgra, at)?;
        self.picture = Some(bgra);
        Ok(())
    }

    fn dark(&mut self, at: u64) -> Result<(), RecordError> {
        self.picture = None;
        let black = self.black.clone();
        self.show(&black, at)
    }

    /// Black from a second after the last picture of theirs, while none comes.
    fn dark_until(&mut self, at: u64) -> Result<(), RecordError> {
        let second = u64::from(self.params.fps.max(1));
        loop {
            let stands = if self.picture.is_some() { 1 } else { DARK };
            let next = self.shown + stands * second;
            if next > at {
                return Ok(());
            }
            self.dark(next)?;
        }
    }

    /// The last picture stands until the end.
    fn hold_until(&mut self, at: u64) -> Result<(), RecordError> {
        match self.picture.take() {
            _ if self.shown >= at => Ok(()),
            Some(still) => self.show(&still, at),
            None => self.dark(at),
        }
    }

    /// Their voice up to master audio frame `to`, silence where none came: no
    /// more than a second at a time, for one who comes an hour into the take.
    fn pour(&mut self, to: i64) -> Result<(), RecordError> {
        let Some(writer) = self.writer.as_mut() else {
            return Ok(());
        };
        while self.sound.cursor() < to {
            let until = to.min(self.sound.cursor() + i64::from(crate::audio::SAMPLE_RATE));
            while let Some((pos, samples)) = self
                .came
                .pop_front_if(|(pos, _)| pos.is_none_or(|p| p < until))
            {
                if let Some(pos) = pos {
                    self.sound.accept(pos, &samples);
                }
            }
            writer.push_audio(&self.sound.take_exactly(until))?;
        }
        Ok(())
    }

    fn close(mut self, end: i64) -> Result<PathBuf, RecordError> {
        self.settled = end;
        let tail = self.encoder.flush();
        self.push(&tail.map_err(|e| RecordError::Input(e.to_string()))?)?;
        self.pour(end)?;
        match self.writer {
            Some(writer) => writer.finish_alone(),
            None => Err(RecordError::Input("no picture came back".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::still_on;

    #[test]
    fn only_a_picture_of_just_before_is_on_as_the_take_begins() {
        assert!(still_on(100, 100, 30) && still_on(71, 100, 30));
        assert!(!still_on(70, 100, 30), "they had gone a second before");
        assert!(!still_on(101, 100, 30), "they came after it had begun");
    }
}
