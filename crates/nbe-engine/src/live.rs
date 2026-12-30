//! Live inputs: a camera's frames into a layer the render loop never waits on
//! (SPEC §7.4 `camera` elements, §10.3 fallback trigger 3 "camera device
//! loss"; the sprint ruling of 2026-11-12, PR C).
//!
//! Three stages, each on its own thread, joined by two hand-offs that only
//! ever hold the *newest* thing:
//!
//! 1. **Capture** (the camera's own callback thread, or [`SyntheticCamera`]):
//!    each frame replaces the one in the source's [`FrameMailbox`]. A frame
//!    nobody uploaded before the next arrived is overwritten and counted —
//!    a camera that runs faster than the uploader loses frames, never time.
//! 2. **Upload** ([`LiveUploader`], one thread per source, started by the
//!    render loop with clones of its device and queue): takes the newest
//!    frame and writes it into one of three textures, then publishes which.
//!    The staging copy is this thread's, not the render thread's, and holds
//!    no lock the render thread takes ([`LiveStaging`]).
//! 3. **Draw** (the render loop): reads the published texture index — an
//!    atomic load — and samples it. No lock is waited on and no copy is made
//!    on the frame path. A source with nothing published yet draws nothing.
//!
//! **Loss.** A camera or a guest that fills the View and has given nothing for
//! [`LIVE_LOSS_MS`] engages the fallback slate (`FallbackSource::LiveLoss`);
//! until then its last picture stays. Fresh frames for [`LIVE_RECOVER_MS`]
//! release it. The slate is a whole-View cut, as the other fallback triggers
//! are. One in a box keeps its last picture, or draws nothing when it has
//! none, and the View stays on air ([`loss_takes_the_slate`], SPEC v0.4.45 row
//! 1, v0.4.46 row 73).
//!
//! **Which device.** The manifest names a `cameraId`; this machine maps it to
//! a device with `NBE_CAMERAS` (`main=default,wide=<device unique id>`,
//! or `main=synthetic` for the test source). An unmapped id opens the
//! system's default camera. What the operator chooses on the board comes
//! before both (v0.4.46 row 39, [`crate::devices`]).

use crate::devices::{Devices, Step, MIC};
use crate::gpu::{copy_rows_apart, copy_rows_mirrored, Block, Staging, UploadPool};
use crate::lock::LockExt;
use nbe_protocol::InputDevice;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// A live source that fills the frame and has given nothing for this long is
/// lost, and the slate goes up. Until then its last picture stays (v0.4.46 row
/// 73; 500 ms before): a cable that is touched, or a phone that dozes, is back
/// within a second or two, and must not cost the operator their show.
pub const LIVE_LOSS_MS: u64 = 3_000;
/// The most of that one look for a frame may count for: ticks are at most
/// 42 ms apart, so more than this and the render loop was not looking.
const LIVE_LOOK: Duration = Duration::from_millis(100);
/// Fresh frames for this long take it down again.
pub const LIVE_RECOVER_MS: u64 = 250;

/// One frame's pixels, BGRA8.
#[derive(Debug)]
pub enum FramePixels {
    /// The frame's own bytes, tightly packed (`width * 4` bytes a row).
    Packed(Vec<u8>),
    /// A surface shared with the process that drew it (a web page's helper,
    /// v0.4.46 row 28), read in place by the upload thread.
    Shared(Arc<nbe_decode::surface::SharedPicture>),
}

impl FramePixels {
    /// Whether these are a `width` by `height` picture.
    fn are(&self, width: u32, height: u32) -> bool {
        match self {
            Self::Packed(bytes) => bytes.len() == width as usize * height as usize * 4,
            Self::Shared(picture) => picture.dimensions() == (width, height),
        }
    }

    /// The bytes and the length of one row, for the length of `f`; `None`
    /// when they are not a `width` by `height` picture, or cannot be read.
    pub fn read<R>(&self, width: u32, height: u32, f: impl FnOnce(&[u8], u32) -> R) -> Option<R> {
        if !self.are(width, height) {
            return None;
        }
        match self {
            Self::Packed(bytes) => Some(f(bytes, width * 4)),
            Self::Shared(picture) => picture.read(f),
        }
    }
}

/// One captured frame.
#[derive(Debug)]
pub struct LiveFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: FramePixels,
    /// The source's own count of frames it has produced, from 1.
    pub seq: u64,
}

/// The newest frame from one source, and when it came.
#[derive(Debug)]
pub struct FrameMailbox {
    slot: Mutex<Slot>,
    ready: Condvar,
    epoch: Instant,
    /// Milliseconds after `epoch` the newest frame arrived; `u64::MAX` before any.
    last_at_ms: AtomicU64,
    /// Frames published by the capture side.
    pub frames_in: AtomicU64,
    /// Frames replaced before the uploader took them.
    pub frames_overwritten: AtomicU64,
    /// How long after `epoch` its first frame may take.
    patience: Duration,
    /// Its device would not start: no frame is to be waited for.
    given_up: AtomicBool,
    /// Its pictures are shown left to right, as in a mirror.
    mirrored: AtomicBool,
    /// The devices that have had a way in ([`Feed`]).
    feeds: AtomicU64,
    /// A guest's own file, while there is a take (v0.4.46 row 94).
    copies: Mutex<Option<Arc<crate::record::own::Pictures>>>,
}

#[derive(Debug, Default)]
struct Slot {
    frame: Option<LiveFrame>,
    /// The last frame's number.
    last: u64,
    /// The [`Feed`] whose frames go in; 0 for none.
    from: u64,
    /// What its own count is short of the mailbox's, from its first frame in.
    ahead: Option<u64>,
}

/// One device's way into a mailbox (v0.4.46 row 39). Its frames go in from
/// when it is let in, and until another is: so a second device can be opened,
/// and show that it gives a picture, while the first one's goes on.
#[derive(Debug)]
pub struct Feed {
    mailbox: Arc<FrameMailbox>,
    id: u64,
    given: AtomicU64,
}

impl Feed {
    pub fn new(mailbox: Arc<FrameMailbox>) -> Arc<Self> {
        let id = mailbox.feeds.fetch_add(1, Ordering::SeqCst) + 1;
        Arc::new(Self {
            mailbox,
            id,
            given: AtomicU64::new(0),
        })
    }

    pub fn let_in(&self) {
        let mut slot = self.mailbox.slot.locked();
        slot.from = self.id;
        slot.ahead = None;
    }

    /// The capture side. The mailbox's frames are numbered on, whichever
    /// device they come from: the View never steps back to an older one.
    pub fn publish(&self, mut frame: LiveFrame) {
        self.given.fetch_add(1, Ordering::SeqCst);
        let mut slot = self.mailbox.slot.locked();
        if slot.from != self.id {
            return;
        }
        let next = slot.last.wrapping_add(1);
        let ahead = *slot.ahead.get_or_insert(next.wrapping_sub(frame.seq));
        frame.seq = frame.seq.wrapping_add(ahead);
        self.mailbox.put(slot, frame);
    }

    /// How many frames its device has given, let in or not.
    fn given(&self) -> u64 {
        self.given.load(Ordering::SeqCst)
    }
}

/// How long a camera put into a scene on the View may take to give its first
/// picture: a webcam takes about a second, a phone up to three.
const CAMERA_START: Duration = Duration::from_secs(5);

impl Default for FrameMailbox {
    fn default() -> Self {
        Self {
            slot: Mutex::default(),
            ready: Condvar::new(),
            epoch: Instant::now(),
            last_at_ms: AtomicU64::new(u64::MAX),
            frames_in: AtomicU64::new(0),
            frames_overwritten: AtomicU64::new(0),
            patience: Duration::ZERO,
            given_up: AtomicBool::new(false),
            mirrored: AtomicBool::new(false),
            feeds: AtomicU64::new(0),
            copies: Mutex::default(),
        }
    }
}

impl FrameMailbox {
    /// Whether its first frame is still to come, and not late.
    pub fn is_starting(&self) -> bool {
        self.age().is_none()
            && self.epoch.elapsed() < self.patience
            && !self.given_up.load(Ordering::SeqCst)
    }

    /// It has no device now: nothing more of the one before goes in, and no
    /// frame is to be waited for.
    fn shut(&self) {
        let mut slot = self.slot.locked();
        slot.from = 0;
        slot.frame = None;
        self.given_up.store(true, Ordering::SeqCst);
    }

    /// Show its pictures as in a mirror, or as they are.
    pub fn mirror(&self, on: bool) {
        self.mirrored.store(on, Ordering::SeqCst);
    }

    /// Each picture from now on goes into this file too, or no longer.
    pub fn copy_to(&self, file: Option<Arc<crate::record::own::Pictures>>) {
        *self.copies.locked() = file;
    }

    /// The capture side: replace the newest frame.
    pub fn publish(&self, frame: LiveFrame) {
        self.put(self.slot.locked(), frame);
    }

    fn put(&self, mut slot: std::sync::MutexGuard<'_, Slot>, frame: LiveFrame) {
        if let Some(file) = &*self.copies.locked() {
            file.put(&frame);
        }
        // Counted in before the uploader can see it, so a telemetry read
        // (uploaded, then overwritten, then in) never finds a frame uploaded
        // or overwritten that is not yet counted in.
        self.frames_in.fetch_add(1, Ordering::Release);
        if slot.frame.is_some() {
            self.frames_overwritten.fetch_add(1, Ordering::Release);
        }
        slot.last = frame.seq;
        slot.frame = Some(frame);
        drop(slot);
        self.last_at_ms
            .store(self.epoch.elapsed().as_millis() as u64, Ordering::SeqCst);
        self.ready.notify_one();
    }

    /// The uploader: take the newest frame, waiting up to `timeout` for one.
    pub fn take(&self, timeout: Duration) -> Option<LiveFrame> {
        let slot = self.slot.locked();
        let (mut slot, _) = self
            .ready
            .wait_timeout_while(slot, timeout, |s| s.frame.is_none())
            .unwrap();
        slot.frame.take()
    }

    /// How long ago the newest frame arrived; `None` before the first.
    pub fn age(&self) -> Option<Duration> {
        let at = self.last_at_ms.load(Ordering::SeqCst);
        if at == u64::MAX {
            return None;
        }
        let now = self.epoch.elapsed().as_millis() as u64;
        Some(Duration::from_millis(now.saturating_sub(at)))
    }
}

/// How long a source has given nothing while the render loop was looking
/// (SPEC v0.4.46 row 43). A frame's age alone does not tell a camera that has
/// stopped from a machine that stood still: its capture stood still with it,
/// and is there again a moment after the loop is.
#[derive(Debug, Default)]
pub struct Unseen {
    frames_in: u64,
    waited: Duration,
}

impl Unseen {
    /// One look at `mailbox`, `since` the last: whether the source is lost.
    pub fn look(&mut self, mailbox: &FrameMailbox, since: Duration) -> bool {
        let looked = since.min(LIVE_LOOK);
        let frames_in = mailbox.frames_in.load(Ordering::Acquire);
        let Some(age) = mailbox.age() else {
            return !mailbox.is_starting();
        };
        if frames_in == self.frames_in {
            self.waited += looked;
        } else {
            self.frames_in = frames_in;
            self.waited = age.min(looked);
        }
        self.waited > Duration::from_millis(LIVE_LOSS_MS)
    }
}

/// Something producing frames (or samples) until dropped.
pub trait CaptureHandle: Send {}

/// The place of a camera that has no device: it is being opened, it is not
/// connected, or it would not start.
struct NoDevice;
impl CaptureHandle for NoDevice {}

// ---------------------------------------------------------------------------
// Live audio: a camera's mic into the bus its element declares (PR C).
// ---------------------------------------------------------------------------

/// The most a live input may lag before its oldest samples are dropped
/// (1.2 s), and what is kept when that happens (200 ms).
///
/// The bound is set by the graph, not the device: with the null sink the
/// graph can fall up to `MAX_CATCH_UP_BLOCKS` (about a second) behind the
/// wall clock and then catch up in a burst. A backlog trimmed during the lag
/// is samples the catch-up then finds missing — PR C's first CI run trimmed
/// at 100 ms and counted 195,360 trimmed and 199,200 underrun frames, half
/// the take, on a runner at load 14 on 3 CPUs. Past 1.2 s the graph is not
/// catching up, and the oldest samples go.
pub const LIVE_AUDIO_MAX_BACKLOG_FRAMES: u64 = 57_600;
pub const LIVE_AUDIO_KEEP_FRAMES: u64 = 9_600;

/// One live audio input: 48 kHz stereo float, pushed by the capture side,
/// read by the audio graph once a block. The graph never waits: a ring the
/// device has not filled reads as silence (counted as underrun frames), and a
/// backlog past `LIVE_AUDIO_MAX_BACKLOG_FRAMES` is trimmed (counted).
pub struct LiveAudio {
    inner: Mutex<LiveAudioBlock>,
    pub frames_in: AtomicU64,
    pub underrun_frames: AtomicU64,
    pub trimmed_frames: AtomicU64,
    /// Blocks the programme has read: one that is on the air goes on counting.
    pub blocks_read: AtomicU64,
    /// Its own level under the bus's (a web page's, v0.4.46 row 45), linear.
    level: AtomicU32,
    /// The loudest sample the programme had of it since `take_peak`, linear;
    /// not a number while it had none.
    peak: AtomicU32,
    /// This Mac plays it already, by itself (v0.4.46 row 50).
    heard_here: AtomicBool,
}

/// The most a level of its own moves in one sample: from nothing to unity in
/// 10 ms.
const LEVEL_STEP: f32 = 1.0 / 480.0;

/// The consumer end and the last block read from it, kept so every reader
/// of the same block — the program mix and each guest's mix-minus return —
/// gets the same samples instead of draining the ring once each.
struct LiveAudioBlock {
    consumer: crate::audio_ring::RingConsumer,
    scratch: Vec<f32>,
    /// The number and the length of the block in `scratch`.
    cached: Option<(u64, usize)>,
    /// How much of `scratch` holds samples (the rest of the block is silence).
    got: usize,
    /// Where its own level is, on its way to `LiveAudio::level`.
    gain: f32,
    /// Of a device that runs on a clock of its own: the ring has its frames as
    /// they came.
    retimer: Option<crate::voice::Retimer>,
    /// How the operator wants it to sound.
    desk: crate::voice_sound::Desk,
}

impl std::fmt::Debug for LiveAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveAudio")
            .field("frames_in", &self.frames_in.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl LiveAudio {
    /// A new input with a two-second ring, and its producer end.
    pub fn new() -> (Arc<Self>, crate::audio_ring::RingProducer) {
        let (producer, consumer) = crate::audio_ring::ring(96_000);
        (
            Arc::new(Self {
                // Scratch for one block, sized once: the audio thread does not allocate.
                inner: Mutex::new(LiveAudioBlock {
                    consumer,
                    scratch: vec![0.0; 48_000 * crate::audio::CHANNELS],
                    cached: None,
                    got: 0,
                    gain: 1.0,
                    retimer: None,
                    desk: Default::default(),
                }),
                frames_in: AtomicU64::new(0),
                underrun_frames: AtomicU64::new(0),
                trimmed_frames: AtomicU64::new(0),
                blocks_read: AtomicU64::new(0),
                level: AtomicU32::new(1.0f32.to_bits()),
                peak: AtomicU32::new(f32::NAN.to_bits()),
                heard_here: AtomicBool::new(false),
            }),
            producer,
        )
    }

    /// What goes into the ring is a device's, `rate` frames a second by its
    /// own clock (v0.4.46 row 41). Before the first of it.
    fn on_its_own_clock(&self, rate: f64) {
        self.is_read_by(crate::voice::Retimer::new(rate));
    }

    /// How what is in the ring is read, from the next block on.
    pub fn is_read_by(&self, retimer: crate::voice::Retimer) {
        self.inner.locked().retimer = Some(retimer);
    }

    /// How it sounds from now on (v0.4.46 row 56). Not for the audio thread:
    /// what it takes is made here, and what was before is let go of here.
    pub fn sounds(&self, sound: nbe_protocol::VoiceSound) {
        if self.inner.locked().desk.sound() == sound {
            return;
        }
        let made = crate::voice_sound::Made::new(sound);
        let mut inner = self.inner.locked();
        let heard = inner.cached.is_some();
        let spent = inner.desk.set(made, heard);
        drop(inner);
        drop(spent);
    }

    /// Its own level, linear: it moves there without a click.
    pub fn set_level(&self, level: f32) {
        self.level.store(level.to_bits(), Ordering::Relaxed);
    }

    /// An app of this Mac plays it, and goes on playing it here while the show
    /// has it: this Mac does not play the show's copy as well.
    pub fn set_heard_here(&self, on: bool) {
        self.heard_here.store(on, Ordering::Relaxed);
    }

    pub fn is_heard_here(&self) -> bool {
        self.heard_here.load(Ordering::Relaxed)
    }

    /// The loudest sample the programme had of it since this was last asked;
    /// none when it did not read it.
    pub fn take_peak(&self) -> Option<f32> {
        let none = f32::NAN.to_bits();
        let peak = f32::from_bits(self.peak.swap(none, Ordering::Relaxed));
        (!peak.is_nan()).then_some(peak)
    }

    /// Of a device on its own clock: how much of its sound waits to be heard,
    /// in milliseconds, and how much faster than its word it is read.
    pub fn pace(&self) -> Option<(f64, f64)> {
        let inner = self.inner.locked();
        let r = inner.retimer.as_ref()?;
        Some((r.waits_ms(&inner.consumer), r.bend()))
    }

    /// The audio graph's read for its block number `block`: add what arrived,
    /// at `gain`, into `out`. The first read of a block pops it from the ring;
    /// any further read of the same block (a guest's mix-minus return) gets
    /// the same samples.
    pub fn mix_into(&self, out: &mut [f32], gain: f32, block: u64) {
        let Ok(mut inner) = self.inner.try_lock() else {
            return;
        };
        let b = &mut *inner;
        let want = out.len().min(b.scratch.len());
        if b.cached != Some((block, want)) {
            self.blocks_read.fetch_add(1, Ordering::Relaxed);
            let goes_on = b.cached.is_some_and(|(last, _)| last + 1 == block);
            if let (false, Some(r)) = (goes_on, b.retimer.as_mut()) {
                // Nobody heard it until now: what was said meanwhile is not
                // said now, and a voice that had waited would stay late.
                r.begin_anew(&mut b.consumer);
            }
            let fill = b.consumer.fill_frames();
            if fill > LIVE_AUDIO_MAX_BACKLOG_FRAMES {
                let dropped = b.consumer.skip_frames(fill - LIVE_AUDIO_KEEP_FRAMES);
                self.trimmed_frames.fetch_add(dropped, Ordering::Relaxed);
            }
            let samples = &mut b.scratch[..want];
            let (runs, got) = match b.retimer.as_mut() {
                Some(r) => (r.is_running(), r.read(&mut b.consumer, samples)),
                None => (b.consumer.started(), b.consumer.pop_into(samples)),
            };
            if runs && got < want {
                self.underrun_frames.fetch_add(
                    ((want - got) / crate::audio::CHANNELS) as u64,
                    Ordering::Relaxed,
                );
            }
            b.desk.run(&mut b.scratch[..got]);
            let level = f32::from_bits(self.level.load(Ordering::Relaxed));
            if !goes_on {
                b.gain = level;
            }
            let mut loudest = f32::from_bits(self.peak.load(Ordering::Relaxed)).max(0.0);
            for frame in b.scratch[..got].chunks_mut(crate::audio::CHANNELS) {
                b.gain += (level - b.gain).clamp(-LEVEL_STEP, LEVEL_STEP);
                for v in frame {
                    *v *= b.gain;
                    loudest = loudest.max(v.abs());
                }
            }
            self.peak.store(loudest.to_bits(), Ordering::Relaxed);
            b.got = got;
            b.cached = Some((block, want));
        }
        let got = b.got;
        for (o, v) in out[..got].iter_mut().zip(&b.scratch[..got]) {
            *o += v * gain;
        }
    }
}

static LIVE_AUDIO: std::sync::OnceLock<Mutex<HashMap<String, Arc<LiveAudio>>>> =
    std::sync::OnceLock::new();

fn live_audio_registry() -> &'static Mutex<HashMap<String, Arc<LiveAudio>>> {
    LIVE_AUDIO.get_or_init(Default::default)
}

/// The id a camera's mic is resolved by at a take: `live:camera:<cameraId>`.
pub fn live_audio_id(camera_id: &str) -> String {
    format!("live:{}", camera_source_id(camera_id))
}

/// The running live audio input for a `live:` id, if any. Looked up once per
/// take by the audio thread, never per block.
pub fn live_audio(id: &str) -> Option<Arc<LiveAudio>> {
    if !id.starts_with("live:") {
        return None;
    }
    lookup_live_audio(live_audio_registry(), id)
}

/// A registry read that never panics (the second key's item 7d): the audio
/// path calls it at a take, and a lock poisoned by a panic elsewhere is
/// silence for that input, not a dead audio thread.
fn lookup_live_audio(
    registry: &Mutex<HashMap<String, Arc<LiveAudio>>>,
    id: &str,
) -> Option<Arc<LiveAudio>> {
    registry.lock().ok()?.get(id).cloned()
}

/// `NBE_MICS`, a list of `<cameraId>=<device>`: `default`, an input device's
/// name (substring), or `synthetic:<hz>`. The first is the show's microphone,
/// on whatever the scene is (v0.4.46 row 38); any other comes with its camera,
/// as the element of a scene.
fn mics_mapped() -> Vec<(String, String)> {
    std::env::var("NBE_MICS").map_or_else(|_| Vec::new(), |map| mics_in(&map))
}

fn mics_in(map: &str) -> Vec<(String, String)> {
    map.split(',')
        .filter_map(|pair| {
            let (id, device) = pair.split_once('=')?;
            Some((id.trim().to_string(), device.trim().to_string()))
        })
        .collect()
}

/// The show's microphone among the running ones: the first of `NBE_MICS`, or
/// one chosen for a show that was started without.
fn show_mic_id(mapped: &[(String, String)]) -> String {
    match mapped.first() {
        Some((camera, _)) => live_audio_id(camera),
        None => format!("live:{MIC}"),
    }
}

/// How long a microphone may take to be heard.
const MIC_START: Duration = Duration::from_secs(3);

fn open_mic(
    device: &str,
    producer: crate::audio_ring::RingProducer,
    input: Arc<LiveAudio>,
) -> Result<Box<dyn CaptureHandle>, String> {
    if let Some(hz) = device.strip_prefix("synthetic:") {
        let hz: f32 = hz
            .parse()
            .map_err(|_| format!("bad synthetic mic {device:?}"))?;
        return Ok(Box::new(SyntheticMic::start(hz, producer, input)));
    }
    open_device_mic(device, producer, input)
}

/// A test mic: a sine at -20 dBFS per channel, pushed in 10 ms chunks paced
/// against the wall clock.
pub struct SyntheticMic {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl CaptureHandle for SyntheticMic {}

impl SyntheticMic {
    fn start(
        hz: f32,
        mut producer: crate::audio_ring::RingProducer,
        input: Arc<LiveAudio>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name("nbe-synthetic-mic".into())
            .spawn(move || {
                let start = Instant::now();
                let mut n: u64 = 0;
                let mut chunk = vec![0.0f32; 480 * crate::audio::CHANNELS];
                while !stop2.load(Ordering::SeqCst) {
                    for f in 0..480 {
                        let t = (n + f as u64) as f32 / 48_000.0;
                        let v = 0.1 * (2.0 * std::f32::consts::PI * hz * t).sin();
                        chunk[f * 2] = v;
                        chunk[f * 2 + 1] = v;
                    }
                    let pushed = producer.push(&chunk);
                    input
                        .frames_in
                        .fetch_add((pushed / crate::audio::CHANNELS) as u64, Ordering::Relaxed);
                    n += 480;
                    let due = start + Duration::from_secs_f64(n as f64 / 48_000.0);
                    if let Some(wait) = due.checked_duration_since(Instant::now()) {
                        std::thread::sleep(wait);
                    }
                }
            })
            .expect("spawn the synthetic mic");
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for SyntheticMic {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A device's own words for why it did not start, after ours.
#[cfg(target_os = "macos")]
fn would_not(e: impl std::fmt::Display) -> String {
    format!("macOS would not start it: {e}")
}

/// What a microphone's device calls with each buffer it brings: `channels`
/// inputs, `rate` frames a second by its own clock.
#[cfg(any(target_os = "macos", test))]
fn takes_a_device(
    rate: f64,
    channels: usize,
    mut producer: crate::audio_ring::RingProducer,
    input: Arc<LiveAudio>,
) -> impl FnMut(&[f32]) + Send {
    input.on_its_own_clock(rate);
    let mut voice = crate::voice::OneVoice::new(rate, channels);
    let mut out: Vec<f32> = Vec::with_capacity(48_000);
    move |buf| {
        out.clear();
        voice.take(buf, &mut out);
        let pushed = producer.push(&out);
        input
            .frames_in
            .fetch_add((pushed / crate::audio::CHANNELS) as u64, Ordering::Relaxed);
    }
}

/// A device mic through cpal, on a thread that owns the stream (a cpal
/// stream is not `Send`). Captured at the device's own rate and channel
/// count; [`crate::voice`] makes the show's sound of it.
#[cfg(target_os = "macos")]
fn open_device_mic(
    device: &str,
    producer: crate::audio_ring::RingProducer,
    input: Arc<LiveAudio>,
) -> Result<Box<dyn CaptureHandle>, String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    struct DeviceMic {
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }
    impl CaptureHandle for DeviceMic {}
    impl Drop for DeviceMic {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<String, String>>();
    let device = device.to_string();
    let thread = std::thread::Builder::new()
        .name("nbe-mic".into())
        .spawn(move || {
            let host = cpal::default_host();
            // By its id, or a part of its name (`NBE_MICS`).
            let is_it = |d: &cpal::Device| {
                let id = d.id().is_ok_and(|id| id.id() == device);
                id || d
                    .description()
                    .is_ok_and(|x| x.name().contains(device.as_str()))
            };
            let dev = match device.as_str() {
                "default" | crate::devices::AUTO => host.default_input_device(),
                _ => host.input_devices().ok().and_then(|mut it| it.find(is_it)),
            };
            let Some(dev) = dev else {
                let _ = ready_tx.send(Err("It is not connected.".into()));
                return;
            };
            let config = match dev.default_input_config() {
                Ok(c) if c.sample_format() == cpal::SampleFormat::F32 => c,
                Ok(c) => {
                    let _ = ready_tx.send(Err(format!(
                        "Its sound comes as {:?}, which cannot be used here.",
                        c.sample_format()
                    )));
                    return;
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(would_not(e)));
                    return;
                }
            };
            let channels = config.channels() as usize;
            let rate = config.sample_rate() as f64;
            let mut takes = takes_a_device(rate, channels, producer, input);
            let data = move |buf: &[f32], _: &cpal::InputCallbackInfo| takes(buf);
            let stream = match dev.build_input_stream(
                config.into(),
                data,
                |e| tracing::warn!(error = %e, "mic input error"),
                None,
            ) {
                Ok(s) => s,
                Err(e) => {
                    let _ = ready_tx.send(Err(would_not(e)));
                    return;
                }
            };
            if let Err(e) = stream.play() {
                let _ = ready_tx.send(Err(would_not(e)));
                return;
            }
            let _ = ready_tx.send(Ok(format!("{rate} Hz, {channels} ch")));
            while !stop2.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(50));
            }
            drop(stream);
        })
        .map_err(|e| e.to_string())?;
    match ready_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(format)) => {
            tracing::info!(%format, "mic input started");
            Ok(Box::new(DeviceMic {
                stop,
                thread: Some(thread),
            }))
        }
        Ok(Err(e)) => Err(e),
        Err(_) => Err("It did not start within 5 s.".into()),
    }
}

#[cfg(not(target_os = "macos"))]
fn open_device_mic(
    _device: &str,
    _producer: crate::audio_ring::RingProducer,
    _input: Arc<LiveAudio>,
) -> Result<Box<dyn CaptureHandle>, String> {
    Err("mic capture is macOS-only in this build".into())
}

/// A running video source: its mailbox and what keeps it producing.
type VideoSource = (Arc<FrameMailbox>, Box<dyn CaptureHandle>);
/// A running mic: its input and what keeps it producing.
type MicSource = (Arc<LiveAudio>, Box<dyn CaptureHandle>);

/// An input to have another device than the one it runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub input: String,
    pub device: String,
}

/// The running live sources, keyed `camera:<cameraId>`.
#[derive(Default)]
pub struct LiveInputs {
    /// Which device each input of the show has (v0.4.46 row 39).
    pub devices: Devices,
    sources: Mutex<HashMap<String, VideoSource>>,
    /// Those that give no picture, as the render loop finds them each frame
    /// (v0.4.46 row 73): on their telemetry lines.
    pub lost: Mutex<std::collections::BTreeSet<String>>,
    /// Held by whoever makes the running cameras the show's, one at a time.
    pub cameras_turn: Mutex<()>,
    /// Running mics, keyed by their `live:` id.
    mics: Mutex<HashMap<String, MicSource>>,
    /// How often every source was stopped: a device opened for a show that
    /// has gone meanwhile is let go again ([`Self::stops`]).
    stops: AtomicU64,
    /// Connected guests' audio inputs, keyed by source id (`guest:<id>`),
    /// for the telemetry line (PR D).
    pub guest_audio: Mutex<HashMap<String, Arc<LiveAudio>>>,
    /// What the viewers read of each of them who sends no picture (v0.4.46
    /// row 90), keyed as their sound is.
    pub guest_names: Mutex<HashMap<String, Arc<Mutex<String>>>>,
    /// Open web pages, keyed by `browserId` (v0.4.46 row 28): what a command
    /// reaches and what the telemetry line says. The session is the source's
    /// handle in `sources`.
    pages: Mutex<std::collections::BTreeMap<String, Arc<crate::page::Page>>>,
    /// How many are open, so the render loop asks nothing when none are.
    pages_open: AtomicU64,
    /// The render loop's frame synchronisers, published once a frame for
    /// telemetry: source id → (sync, its upload ring). The ring, not a copy
    /// of its count: telemetry reads the ring's live upload count beside the
    /// mailbox's live counts, so a render frame published late cannot leave
    /// uploaded frames counted as in flight (item 3 of the user's ruling of
    /// 2026-11-16 00:25).
    pub sync: Mutex<std::collections::BTreeMap<String, (FrameSync, Arc<LiveTextureRing>)>>,
    /// Bumped whenever a video source starts or stops, so the render loop
    /// resyncs its upload threads at the next frame (a guest joins mid-show).
    pub generation: AtomicU64,
}

impl std::fmt::Debug for LiveInputs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let keys: Vec<String> = self.sources.locked().keys().cloned().collect();
        f.debug_struct("LiveInputs")
            .field("sources", &keys)
            .finish()
    }
}

/// The layer id a camera element's frames are drawn from.
pub fn camera_source_id(camera_id: &str) -> String {
    format!("camera:{camera_id}")
}

/// The layer id a web page element's pictures are drawn from.
pub fn browser_source_id(browser_id: &str) -> String {
    format!("browser:{browser_id}")
}

/// What every web page's live audio id begins with.
pub const PAGE_AUDIO: &str = "live:browser:";

/// The id a web page's sound is resolved by at a take (v0.4.46 row 45).
pub fn page_audio_id(browser_id: &str) -> String {
    format!("{PAGE_AUDIO}{browser_id}")
}

/// The layer id a guest element's frames are drawn from.
pub fn guest_source_id(guest_id: &str) -> String {
    format!("guest:{guest_id}")
}

/// The guest a layer id is of, if it is one's.
pub fn guest_of_source(source_id: &str) -> Option<&str> {
    source_id.strip_prefix("guest:")
}

/// Whether a live source on the View with no fresh frame puts the fallback
/// slate up (SPEC §11.5; v0.4.45 row 1). `rects` are the source's layers on
/// the View, as normalized (x, y, w, h).
///
/// - A camera or a guest does when one of its layers fills the frame: it is the
///   picture, and nothing else of meaning is on the View.
/// - One in a box (a two-shot, a guest beside the host) does not: its box
///   draws nothing until frames arrive, and the rest of the program — the
///   other person, the background, the overlays — stays on air. A guest who
///   has not joined yet, or a camera that drops, never takes the whole show
///   down (a camera's box since v0.4.46 row 73).
/// - A web page never does (v0.4.46 row 28): a page nothing moves on sends no
///   pictures and is as good as ever, and one whose helper has ended holds
///   its last picture while the helper starts again.
pub fn loss_takes_the_slate(source_id: &str, rects: &[[f32; 4]]) -> bool {
    !source_id.starts_with("browser:") && rects.iter().any(|r| fills_frame(*r))
}

/// A rect that covers the whole target, within a hundredth on each edge.
fn fills_frame(r: [f32; 4]) -> bool {
    r[0] <= 0.01 && r[1] <= 0.01 && r[0] + r[2] >= 0.99 && r[1] + r[3] >= 0.99
}

impl LiveInputs {
    /// The mailbox for a source, if it is running.
    pub fn mailbox(&self, source_id: &str) -> Option<Arc<FrameMailbox>> {
        self.sources.locked().get(source_id).map(|(m, _)| m.clone())
    }

    /// The take is over: no picture goes into a guest's own file any more.
    pub fn end_copies(&self) {
        for (mailbox, _) in self.sources.locked().values() {
            mailbox.copy_to(None);
        }
    }

    /// Whether these cameras run, or are being opened, and no other.
    pub fn runs_exactly(&self, camera_ids: &[String]) -> bool {
        let sources = self.sources.locked();
        let running = sources.keys().filter(|k| k.starts_with("camera:")).count();
        let wanted = |c: &String| sources.contains_key(&camera_source_id(c));
        running == camera_ids.len() && camera_ids.iter().all(wanted)
    }

    /// Make exactly these cameras run, each with its device: start the missing
    /// ones, stop the rest. Called with the show's `cameraId`s, sorted and
    /// once each, at `show.load`, when its scenes change (v0.4.46 row 37), and
    /// when a device is chosen, plugged in or unplugged (row 39). `said` is
    /// called once it is decided which device each one has, before any is
    /// opened. A camera without a device draws nothing, and its loss engages
    /// the slate when it goes on air, as a lost camera does.
    ///
    /// What comes back are the cameras to have another device than the one they
    /// run on: [`Self::change_camera`], for the caller to run aside.
    ///
    /// A device takes up to a second to open or to stop, and the render thread
    /// asks for `sources` every frame: neither is done under its lock. With
    /// `on_air` the scene on the View may have just been given one, and that
    /// it has no picture yet is no loss ([`FrameMailbox::is_starting`]).
    ///
    /// `since` is [`Self::stops`] from before the show's scenes were read.
    pub fn ensure_cameras(
        &self,
        camera_ids: &[String],
        on_air: bool,
        since: u64,
        said: &dyn Fn(),
    ) -> Vec<Change> {
        let wanted: Vec<String> = camera_ids.iter().map(|c| camera_source_id(c)).collect();
        let (mut open, mut changes, mut let_go) = (Vec::new(), Vec::new(), Vec::new());
        let news = {
            let mut sources = self.sources.locked();
            if self.stops() != since {
                return changes;
            }
            // Guests are not the package's: they come and go by command.
            let gone: Vec<String> = sources
                .keys()
                .filter(|k| k.starts_with("camera:") && !wanted.contains(k))
                .cloned()
                .collect();
            let mut news = !gone.is_empty();
            for key in gone {
                tracing::info!(source = %key, "live source stopped (not in the show)");
                let_go.extend(sources.remove(&key).map(|(_, handle)| handle));
            }
            self.devices.keep_cameras(&wanted);
            for (camera_id, key) in camera_ids.iter().zip(wanted) {
                news |= !sources.contains_key(&key);
                let (mailbox, handle) = sources.entry(key.clone()).or_insert_with(|| {
                    let mailbox = FrameMailbox {
                        patience: if on_air { CAMERA_START } else { Duration::ZERO },
                        ..FrameMailbox::default()
                    };
                    (Arc::new(mailbox), Box::new(NoDevice))
                });
                mailbox.mirror(self.devices.mirrored(&key));
                match self.devices.step(&key, &camera_device_for(camera_id)) {
                    Step::Stay => {}
                    Step::Stop => {
                        tracing::warn!(source = %key, "live source has no device");
                        mailbox.shut();
                        let_go.push(std::mem::replace(handle, Box::new(NoDevice)));
                    }
                    Step::Open(device) => open.push((device, key, mailbox.clone())),
                    Step::Change(device) => changes.push(Change { input: key, device }),
                }
            }
            news
        };
        if news {
            self.generation.fetch_add(1, Ordering::SeqCst);
        }
        said();
        drop(let_go);
        for (device, key, mailbox) in open {
            let feed = Feed::new(mailbox.clone());
            feed.let_in();
            let opened = open_camera(&device, feed);
            let mut sources = self.sources.locked();
            // Not there: every source was stopped meanwhile.
            let still = sources
                .get_mut(&key)
                .filter(|s| Arc::ptr_eq(&s.0, &mailbox));
            let Some((_, handle)) = still else {
                drop(sources);
                continue;
            };
            let outcome = opened.map(|new| *handle = new);
            drop(sources);
            if outcome.is_err() {
                mailbox.given_up.store(true, Ordering::SeqCst);
            }
            self.device_opened(&key, &device, outcome);
        }
        changes
    }

    /// Note, and log, how the opening of a device came out.
    fn device_opened(&self, input: &str, device: &str, outcome: Result<(), String>) {
        match &outcome {
            Ok(()) => tracing::info!(source = %input, %device, "live source started"),
            Err(e) => {
                tracing::warn!(source = %input, %device, error = %e, "live source failed to open")
            }
        }
        self.devices.opened(input, device, outcome);
    }

    /// Give a camera another device than the one it runs on (v0.4.46 row 39).
    /// The new one is opened beside the old one, whose picture goes on until
    /// the new one has given its first, and for good when it gives none.
    pub fn change_camera(&self, change: &Change, since: u64) {
        let Change { input, device } = change;
        let Some(mailbox) = self.mailbox(input) else {
            return;
        };
        let feed = Feed::new(mailbox.clone());
        let opened = open_camera(device, feed.clone()).and_then(|handle| {
            let given = self.wait_for(input, device, since, CAMERA_START, || feed.given() > 0);
            let none = "It gives no picture. macOS may not allow it: System Settings, Privacy & Security, Camera.";
            given.then_some(handle).ok_or(none.to_string())
        });
        let _before = {
            let _turn = self.cameras_turn.locked();
            let mut sources = self.sources.locked();
            let still = sources
                .get_mut(input)
                .filter(|s| Arc::ptr_eq(&s.0, &mailbox));
            let Some((_, handle)) = still.filter(|_| self.devices.awaits(input, device)) else {
                // Another was chosen meanwhile, or the show has gone. This one
                // is stopped with the lock let go.
                drop(sources);
                return;
            };
            let before = opened.map(|new| {
                feed.let_in();
                std::mem::replace(handle, new)
            });
            drop(sources);
            self.device_opened(
                input,
                device,
                before.as_ref().map(|_| ()).map_err(Clone::clone),
            );
            before
        };
    }

    /// Wait until a device being opened has given something; not for longer
    /// than `patience`, nor when nobody waits for it any more.
    fn wait_for(
        &self,
        input: &str,
        device: &str,
        since: u64,
        patience: Duration,
        given: impl Fn() -> bool,
    ) -> bool {
        let until = Instant::now() + patience;
        while !given() {
            let wanted = self.stops() == since && self.devices.awaits(input, device);
            if !wanted || Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    /// How often every source was stopped so far.
    pub fn stops(&self) -> u64 {
        self.stops.load(Ordering::SeqCst)
    }

    /// Make exactly the show's microphones run: its own, and per `NBE_MICS`
    /// those of these cameras. `since` as in [`Self::ensure_cameras`]; `heard`
    /// is called each time the show's own is another one than before
    /// ([`Self::show_mic`]), or none. A device takes up to a second to open or
    /// to stop, and telemetry asks for `mics` with `sources` held: neither is
    /// done under its lock.
    ///
    /// What comes back is the show's own when it is to have another device
    /// than the one it runs on: [`Self::change_mic`], for the caller to run
    /// aside.
    pub fn ensure_mics(
        &self,
        camera_ids: &[String],
        since: u64,
        heard: &dyn Fn(),
    ) -> Option<Change> {
        self.run_mics(&mics_mapped(), camera_ids, since, heard)
    }

    fn run_mics(
        &self,
        mapped: &[(String, String)],
        camera_ids: &[String],
        since: u64,
        heard: &dyn Fn(),
    ) -> Option<Change> {
        let own = show_mic_id(mapped);
        let as_started = mapped.first().map_or(crate::devices::NONE, |(_, d)| d);
        let of_cameras: Vec<(String, String)> = mapped
            .iter()
            .skip(1)
            .filter(|(camera, _)| camera_ids.contains(camera))
            .map(|(camera, device)| (live_audio_id(camera), device.clone()))
            .collect();
        let (gone, new, change) = {
            let mut mics = self.mics.locked();
            if self.stops() != since {
                return None;
            }
            if let Some((input, _)) = mics.get(&own) {
                input.sounds(self.devices.sound());
            }
            let mut new = of_cameras.clone();
            new.retain(|(key, _)| !mics.contains_key(key));
            let step = self.devices.step(MIC, as_started);
            let change = match &step {
                Step::Change(device) => Some(Change {
                    input: MIC.to_string(),
                    device: device.clone(),
                }),
                Step::Open(device) => {
                    new.insert(0, (own.clone(), device.clone()));
                    None
                }
                Step::Stay | Step::Stop => None,
            };
            let kept = |k: &String| {
                of_cameras.iter().any(|(c, _)| c == k) || (*k == own && step != Step::Stop)
            };
            let gone: Vec<String> = mics.keys().filter(|k| !kept(k)).cloned().collect();
            let gone: Vec<(String, MicSource)> =
                gone.iter().filter_map(|k| mics.remove_entry(k)).collect();
            (gone, new, change)
        };
        for (source, _) in &gone {
            live_audio_registry().locked().remove(source);
            tracing::info!(%source, "live mic stopped");
        }
        if gone.iter().any(|(source, _)| *source == own) {
            heard();
        }
        drop(gone);
        for (key, device) in new {
            let (input, producer) = LiveAudio::new();
            if key == own {
                input.sounds(self.devices.sound());
            }
            let opened = open_mic(&device, producer, input.clone());
            let mut mics = self.mics.locked();
            if self.stops() != since {
                drop(mics);
                tracing::info!(source = %key, "live mic let go: its show has gone");
                return None;
            }
            let outcome = opened.map(|handle| {
                live_audio_registry()
                    .locked()
                    .insert(key.clone(), input.clone());
                mics.insert(key.clone(), (input, handle));
            });
            drop(mics);
            if key == own {
                self.device_opened(MIC, &device, outcome);
                heard();
            } else if let Err(e) = outcome {
                tracing::warn!(source = %key, %device, error = %e, "live mic failed to open");
            } else {
                tracing::info!(source = %key, %device, "live mic started");
            }
        }
        change
    }

    /// Give the show's microphone another device than the one it runs on, as
    /// [`Self::change_camera`] does a camera: the voice goes on through the
    /// old one until the new one is heard. `heard` is called when it is, and
    /// the old one is closed after that.
    pub fn change_mic(&self, change: &Change, since: u64, heard: &dyn Fn()) {
        self.change_mic_of(&mics_mapped(), change, since, heard);
    }

    fn change_mic_of(
        &self,
        mapped: &[(String, String)],
        change: &Change,
        since: u64,
        heard: &dyn Fn(),
    ) {
        let device = &change.device;
        let (input, producer) = LiveAudio::new();
        input.sounds(self.devices.sound());
        let opened = open_mic(device, producer, input.clone()).and_then(|handle| {
            let frames = || input.frames_in.load(Ordering::Relaxed) > 0;
            let given = self.wait_for(MIC, device, since, MIC_START, frames);
            let none = "It gives no sound. macOS may not allow it: System Settings, Privacy & Security, Microphone.";
            given.then_some(handle).ok_or(none.to_string())
        });
        let _turn = self.cameras_turn.locked();
        let mut mics = self.mics.locked();
        if self.stops() != since || !self.devices.awaits(MIC, device) {
            drop(mics);
            return;
        }
        let before = opened.map(|handle| {
            let key = show_mic_id(mapped);
            live_audio_registry()
                .locked()
                .insert(key.clone(), input.clone());
            mics.insert(key, (input, handle))
        });
        drop(mics);
        self.device_opened(
            MIC,
            device,
            before.as_ref().map(|_| ()).map_err(Clone::clone),
        );
        if before.is_ok() {
            heard();
            // The graph fades from one to the other in its next blocks.
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The show's microphone, if it runs.
    pub fn show_mic(&self) -> Option<Arc<LiveAudio>> {
        self.mic_of(&mics_mapped())
    }

    fn mic_of(&self, mapped: &[(String, String)]) -> Option<Arc<LiveAudio>> {
        let mics = self.mics.locked();
        mics.get(&show_mic_id(mapped))
            .map(|(input, _)| input.clone())
    }

    /// Every running video source's id (cameras and guests).
    pub fn video_source_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.sources.locked().keys().cloned().collect();
        ids.sort();
        ids
    }

    /// Add a video source started elsewhere (a guest session).
    pub fn add_video_source(
        &self,
        id: String,
        mailbox: Arc<FrameMailbox>,
        handle: Box<dyn CaptureHandle>,
    ) {
        self.sources.locked().insert(id, (mailbox, handle));
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    /// Stop and remove one video source. Returns whether it ran.
    pub fn remove_video_source(&self, id: &str) -> bool {
        // Dropped outside the lock: a guest session joins its threads.
        let removed = self.sources.locked().remove(id);
        let ran = removed.is_some();
        drop(removed);
        if ran {
            self.generation.fetch_add(1, Ordering::SeqCst);
        }
        ran
    }

    /// Open an address in the page `browser_id`: the one that is there, or a
    /// new one in `program`, heard at `level`; with its background, or
    /// without (v0.4.46 row 88). Whether it is a new one: its sound is then
    /// new to whatever is on the View.
    pub fn open_page(
        &self,
        browser_id: &str,
        url: &str,
        program: std::path::PathBuf,
        rate: u32,
        level: crate::page::PageLevel,
        see_through: bool,
    ) -> bool {
        if let Some(page) = self.page(browser_id) {
            page.open(url, see_through);
            return false;
        }
        let mailbox = Arc::new(FrameMailbox::default());
        let (session, page) = crate::page::PageSession::start(
            browser_id,
            program,
            rate,
            url,
            see_through,
            mailbox.clone(),
        );
        page.set_level(level);
        live_audio_registry()
            .locked()
            .insert(page_audio_id(browser_id), page.sound());
        let open = {
            let mut pages = self.pages.locked();
            pages.insert(browser_id.to_string(), page);
            pages.len() as u64
        };
        self.pages_open.store(open, Ordering::SeqCst);
        self.add_video_source(browser_source_id(browser_id), mailbox, Box::new(session));
        true
    }

    /// The loudest each page has been in the programme since this was last
    /// asked, linear, by its id. For the audio thread: it waits for nobody.
    pub fn page_peaks(&self) -> Vec<(String, f32)> {
        let Ok(pages) = self.pages.try_lock() else {
            return Vec::new();
        };
        let heard = |(id, page): (&String, &Arc<crate::page::Page>)| {
            Some((id.clone(), page.sound().take_peak()?))
        };
        pages.iter().filter_map(heard).collect()
    }

    /// The open page `browser_id`, if it is open.
    pub fn page(&self, browser_id: &str) -> Option<Arc<crate::page::Page>> {
        self.pages.locked().get(browser_id).cloned()
    }

    /// Close every open page `keep` does not want.
    pub fn close_pages(&self, keep: impl Fn(&str) -> bool) {
        let gone: Vec<String> = {
            let mut pages = self.pages.locked();
            let gone: Vec<String> = pages.keys().filter(|id| !keep(id)).cloned().collect();
            for id in &gone {
                pages.remove(id);
            }
            self.pages_open.store(pages.len() as u64, Ordering::SeqCst);
            gone
        };
        for id in gone {
            live_audio_registry().locked().remove(&page_audio_id(&id));
            self.remove_video_source(&browser_source_id(&id));
        }
    }

    /// The render loop drew this source's layer, on either bus. A web page
    /// nobody draws sends its pictures slowly. One atomic load when no page
    /// is open, and never a wait.
    pub fn note_drawn(&self, source_id: &str) {
        if self.pages_open.load(Ordering::SeqCst) == 0 {
            return;
        }
        let Some(id) = source_id.strip_prefix("browser:") else {
            return;
        };
        if let Ok(pages) = self.pages.try_lock() {
            if let Some(page) = pages.get(id) {
                page.note_drawn();
            }
        }
    }

    /// The open pages' ids.
    pub fn open_pages(&self) -> Vec<String> {
        self.pages.locked().keys().cloned().collect()
    }

    /// The open pages that are a window, an app or a screen of this Mac.
    pub fn screen_shares(&self) -> Vec<String> {
        let pages = self.pages.locked();
        let shares = pages.iter().filter(|(_, page)| page.is_of_this_mac());
        shares.map(|(id, _)| id.clone()).collect()
    }

    /// The telemetry lines of the open pages, by id.
    pub fn page_lines(&self) -> Vec<nbe_protocol::BrowserLine> {
        self.pages.locked().values().map(|p| p.line()).collect()
    }

    /// Stop every source (the package was forgotten).
    pub fn stop_all(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
        self.close_pages(|_| false);
        self.generation.fetch_add(1, Ordering::SeqCst);
        // Taken out under the lock, stopped with it let go.
        let stopped = std::mem::take(&mut *self.sources.locked());
        drop(stopped);
        let stopped = {
            let mut mics = self.mics.locked();
            self.devices.let_go();
            std::mem::take(&mut *mics)
        };
        live_audio_registry()
            .locked()
            .retain(|key, _| !stopped.contains_key(key));
        drop(stopped);
        self.sync.locked().clear();
    }

    /// The telemetry line: one entry per running source.
    pub fn lines(&self) -> Vec<nbe_protocol::LiveInputLine> {
        let sync = self.sync.locked().clone();
        let mut out: Vec<nbe_protocol::LiveInputLine> = self
            .sources
            .locked()
            .iter()
            .map(|(id, (m, _))| {
                let (fs, ring) = match sync.get(id) {
                    Some((fs, ring)) => (fs.clone(), Some(ring.clone())),
                    None => (FrameSync::default(), None),
                };
                // One snapshot, in the order that keeps it honest: uploaded,
                // then overwritten, then in. Each only grows, and a frame is
                // counted in before it can be uploaded or overwritten, so
                // reading `frames_in` last never leaves it short of the other
                // two.
                let uploaded = ring
                    .as_ref()
                    .map(|r| r.uploaded.load(Ordering::SeqCst))
                    .unwrap_or(0);
                let overwritten = m.frames_overwritten.load(Ordering::SeqCst);
                let frames_in = m.frames_in.load(Ordering::SeqCst);
                let mic = self
                    .mics
                    .locked()
                    .get(&format!("live:{id}"))
                    .map(|(a, _)| a.clone())
                    .or_else(|| self.guest_audio.locked().get(id).cloned());
                let read = |f: fn(&LiveAudio) -> &AtomicU64| {
                    mic.as_ref()
                        .map(|a| f(a).load(Ordering::Relaxed))
                        .unwrap_or(0)
                };
                nbe_protocol::LiveInputLine {
                    lost: self.lost.locked().contains(id),
                    mic: mic.is_some(),
                    mic_frames_in: read(|a| &a.frames_in),
                    mic_underrun_frames: read(|a| &a.underrun_frames),
                    mic_trimmed_frames: read(|a| &a.trimmed_frames),
                    source: id.clone(),
                    frames_in,
                    frames_overwritten: overwritten,
                    frames_uploaded: uploaded,
                    drawn_seq: fs.drawn_seq,
                    repeats: fs.repeats,
                    skips: fs.skips,
                    age_ms: m.age().map(|a| a.as_secs_f64() * 1000.0).unwrap_or(-1.0),
                }
            })
            .collect();
        out.sort_by(|a, b| a.source.cmp(&b.source));
        out
    }
}

/// `NBE_CAMERAS`' mapping for one camera id; `default` when unmapped.
pub fn camera_device_for(camera_id: &str) -> String {
    std::env::var("NBE_CAMERAS")
        .ok()
        .and_then(|map| {
            map.split(',').find_map(|pair| {
                let (id, dev) = pair.split_once('=')?;
                (id.trim() == camera_id).then(|| dev.trim().to_string())
            })
        })
        .unwrap_or_else(|| "default".to_string())
}

fn open_camera(device: &str, feed: Arc<Feed>) -> Result<Box<dyn CaptureHandle>, String> {
    // `synthetic:700` is one that takes 700 ms to open, as a device does.
    let slow = device
        .strip_prefix("synthetic:")
        .and_then(|ms| ms.parse::<u16>().ok());
    if let Some(ms) = slow {
        std::thread::sleep(Duration::from_millis(ms.into()));
    }
    if device == "synthetic" || slow.is_some() {
        return Ok(Box::new(SyntheticCamera::start_into(
            move |frame| feed.publish(frame),
            SyntheticConfig::from_env(),
        )));
    }
    open_device_camera(device, feed)
}

#[cfg(target_os = "macos")]
fn open_device_camera(device: &str, feed: Arc<Feed>) -> Result<Box<dyn CaptureHandle>, String> {
    struct Device(#[allow(dead_code)] nbe_decode::capture::CameraSession);
    impl CaptureHandle for Device {}
    let device = match device {
        crate::devices::AUTO => "default",
        id => id,
    };
    let session = nbe_decode::capture::open_camera(
        device,
        Box::new(move |width, height, bgra: Vec<u8>, seq| {
            feed.publish(LiveFrame {
                width,
                height,
                pixels: FramePixels::Packed(bgra),
                seq,
            });
        }),
    )?;
    Ok(Box::new(Device(session)))
}

#[cfg(not(target_os = "macos"))]
fn open_device_camera(_device: &str, _feed: Arc<Feed>) -> Result<Box<dyn CaptureHandle>, String> {
    Err("camera capture is macOS-only in this build".into())
}

/// The cameras connected to this Mac.
#[cfg(target_os = "macos")]
pub fn connected_cameras() -> Vec<InputDevice> {
    let found = nbe_decode::capture::cameras().into_iter();
    found.map(|(id, name)| InputDevice { id, name }).collect()
}

/// The camera macOS would give.
#[cfg(target_os = "macos")]
pub fn default_camera() -> Option<String> {
    nbe_decode::capture::default_camera()
}

/// The microphones connected to this Mac: every device sound comes in from,
/// the virtual ones other programs provide among them.
#[cfg(target_os = "macos")]
pub fn connected_microphones() -> Vec<InputDevice> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let Ok(inputs) = cpal::default_host().input_devices() else {
        return Vec::new();
    };
    inputs
        .filter_map(|d| {
            let name = d.description().ok()?.name().to_string();
            let id = d.id().ok()?.id().to_string();
            // macOS makes these for itself while a program uses the default.
            (!id.starts_with("CADefaultDeviceAggregate")).then_some(InputDevice { id, name })
        })
        .collect()
}

/// The microphone macOS would give.
#[cfg(target_os = "macos")]
pub fn default_microphone() -> Option<String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let device = cpal::default_host().default_input_device()?;
    Some(device.id().ok()?.id().to_string())
}

#[cfg(not(target_os = "macos"))]
pub fn connected_cameras() -> Vec<InputDevice> {
    Vec::new()
}

#[cfg(not(target_os = "macos"))]
pub fn default_camera() -> Option<String> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn connected_microphones() -> Vec<InputDevice> {
    Vec::new()
}

#[cfg(not(target_os = "macos"))]
pub fn default_microphone() -> Option<String> {
    None
}

/// The synthetic camera's shape: what it draws and when it stalls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyntheticConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Stop producing after this many frames, for `stall_ms`, then resume.
    pub stall_after: Option<u64>,
    pub stall_ms: u64,
    /// Each frame is published up to this many milliseconds early or late
    /// (a fixed pseudo-random sequence), so its arrivals straddle the house
    /// clock's ticks as a real camera's do. 0: exactly on its period.
    pub jitter_ms: u64,
}

impl SyntheticConfig {
    /// 1280x720 at 30 fps; `NBE_SYNTHETIC_CAMERA_STALL=<frames>:<ms>` stalls
    /// it, `NBE_SYNTHETIC_CAMERA_JITTER_MS=<ms>` jitters it (capped at 15).
    pub fn from_env() -> Self {
        let jitter_ms = std::env::var("NBE_SYNTHETIC_CAMERA_JITTER_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
            .min(15);
        let (stall_after, stall_ms) = std::env::var("NBE_SYNTHETIC_CAMERA_STALL")
            .ok()
            .and_then(|v| {
                let (a, b) = v.split_once(':')?;
                Some((Some(a.parse().ok()?), b.parse().ok()?))
            })
            .unwrap_or((None, 0));
        Self {
            width: 1280,
            height: 720,
            fps: 30,
            stall_after,
            stall_ms,
            jitter_ms,
        }
    }
}

/// A test camera: each frame carries its own sequence number as sixteen
/// black-or-white blocks (most significant bit first) across the middle of
/// the picture, so a recording can be read back frame by frame.
pub struct SyntheticCamera {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl CaptureHandle for SyntheticCamera {}

/// Where the synthetic camera's code blocks sit, normalized to its frame:
/// sixteen blocks of `CODE_BLOCK` width starting at `CODE_X0`, at `CODE_Y0`.
pub const CODE_X0: f32 = 0.1;
pub const CODE_Y0: f32 = 0.45;
pub const CODE_BLOCK: f32 = 0.05;

impl SyntheticCamera {
    pub fn start(mailbox: Arc<FrameMailbox>, cfg: SyntheticConfig) -> Self {
        Self::start_into(move |frame| mailbox.publish(frame), cfg)
    }

    fn start_into(publish: impl Fn(LiveFrame) + Send + 'static, cfg: SyntheticConfig) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name("nbe-synthetic-camera".into())
            .spawn(move || {
                let period = Duration::from_secs_f64(1.0 / cfg.fps.max(1) as f64);
                let start = Instant::now();
                let mut seq = 0u64;
                let mut stalled_for = Duration::ZERO;
                let mut lcg: u64 = 0x2545_F491_4F6C_DD1D;
                while !stop2.load(Ordering::SeqCst) {
                    seq += 1;
                    if cfg.stall_after == Some(seq - 1) && cfg.stall_ms > 0 {
                        tracing::info!(
                            after = seq - 1,
                            ms = cfg.stall_ms,
                            "synthetic camera stalls"
                        );
                        let d = Duration::from_millis(cfg.stall_ms);
                        std::thread::sleep(d);
                        stalled_for += d;
                        tracing::info!("synthetic camera resumes");
                    }
                    publish(LiveFrame {
                        width: cfg.width,
                        height: cfg.height,
                        pixels: FramePixels::Packed(synthetic_frame(cfg.width, cfg.height, seq)),
                        seq,
                    });
                    // Paced against the start, so the rate does not drift; the
                    // next frame's own jitter is applied to its due time.
                    let mut due = start + stalled_for + period * seq as u32;
                    if cfg.jitter_ms > 0 {
                        lcg = lcg
                            .wrapping_mul(6_364_136_223_846_793_005)
                            .wrapping_add(1_442_695_040_888_963_407);
                        let span = 2 * cfg.jitter_ms + 1;
                        let off = (lcg >> 33) % span;
                        due += Duration::from_millis(off);
                        due = due
                            .checked_sub(Duration::from_millis(cfg.jitter_ms))
                            .unwrap_or(due);
                    }
                    if let Some(wait) = due.checked_duration_since(Instant::now()) {
                        std::thread::sleep(wait);
                    }
                }
            })
            .expect("spawn the synthetic camera");
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for SyntheticCamera {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// One synthetic frame: dark grey, the code blocks, and a bar that moves.
pub fn synthetic_frame(width: u32, height: u32, seq: u64) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let mut px = vec![0u8; w * h * 4];
    for p in px.as_chunks_mut::<4>().0 {
        *p = [64, 64, 64, 255];
    }
    let block = (CODE_BLOCK * w as f32) as usize;
    let x0 = (CODE_X0 * w as f32) as usize;
    let y0 = (CODE_Y0 * h as f32) as usize;
    for bit in 0..16usize {
        let on = (seq >> (15 - bit)) & 1 == 1;
        let v = if on { 255 } else { 0 };
        for y in y0..(y0 + block).min(h) {
            for x in (x0 + bit * block)..(x0 + (bit + 1) * block).min(w) {
                let i = (y * w + x) * 4;
                px[i..i + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
    }
    // A moving bar (blue in BGRA) along the bottom, one block a frame.
    let bar_x = (seq as usize * 8) % w.max(1);
    for y in (h * 8 / 10)..(h * 9 / 10) {
        for x in bar_x..(bar_x + w / 20).min(w) {
            let i = (y * w + x) * 4;
            px[i..i + 4].copy_from_slice(&[255, 0, 0, 255]);
        }
    }
    px
}

/// One source's three textures and the camera frame each holds, written by
/// the upload thread and read by the render loop with atomic loads.
pub struct LiveTextureRing {
    textures: Mutex<Vec<wgpu::Texture>>,
    /// The camera sequence number each slot holds; 0 while being written.
    slot_seq: [AtomicU64; 3],
    /// The newest complete upload's sequence number, 0 before the first.
    newest: AtomicU64,
    /// The frame the render loop is drawing this tick (0: none). The upload
    /// thread never rewrites the slot that holds it: a write queued before
    /// the render's submit would otherwise land first, the View would show a
    /// newer frame than it chose, and the next tick's choice would step
    /// backwards (PR C's CI run at b70376d: one backwards step).
    in_use: AtomicU64,
    stop: AtomicBool,
    /// Frames uploaded.
    pub uploaded: AtomicU64,
}

impl LiveTextureRing {
    /// The newest uploaded camera frame's sequence number (0: none yet).
    pub fn newest_seq(&self) -> u64 {
        self.newest.load(Ordering::SeqCst)
    }

    /// Claim camera frame `seq` for this tick and return its texture, if it
    /// is still in the ring. Never waits: a ring being reallocated returns
    /// `None` for that frame.
    ///
    /// The claim and the upload thread's slot choice are a two-flag
    /// handshake on sequentially consistent atomics: the render publishes
    /// `in_use` and then re-reads the slot's sequence; the uploader
    /// invalidates a slot and then reads `in_use`. One of the two always
    /// sees the other, so a claimed slot is never rewritten while it is drawn.
    pub fn claim(&self, seq: u64) -> Option<wgpu::Texture> {
        if seq == 0 {
            return None;
        }
        self.in_use.store(seq, Ordering::SeqCst);
        let slot = self
            .slot_seq
            .iter()
            .position(|s| s.load(Ordering::SeqCst) == seq)?;
        let tex = self.textures.try_lock().ok()?.get(slot).cloned()?;
        (self.slot_seq[slot].load(Ordering::SeqCst) == seq).then_some(tex)
    }
}

/// Which camera frame the View shows this tick, and the count of frames it
/// repeated or skipped to get there: a frame synchroniser between a camera's
/// clock and the house clock.
///
/// The rule is "exactly one camera frame per house frame when one is there":
/// take the frame after the last one drawn if it has been uploaded; repeat
/// the last one if it has not; jump to the one before the newest, skipping
/// the rest, only when two or more are waiting. A camera running at the house
/// rate with jitter therefore settles one frame behind its newest upload and
/// steps by one every tick — the coin flip between a repeat and a skip, at a
/// phase where uploads land on the tick boundary, does not happen. A camera
/// whose clock is slower or faster than the house clock repeats or skips one
/// frame at a time, and every one is counted.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct FrameSync {
    pub drawn_seq: u64,
    pub repeats: u64,
    pub skips: u64,
}

impl FrameSync {
    /// Choose this tick's frame given the newest uploaded one. Returns the
    /// sequence number to draw (0: nothing uploaded yet).
    pub fn advance(&mut self, newest: u64) -> u64 {
        if newest == 0 {
            return 0;
        }
        if self.drawn_seq == 0 || newest < self.drawn_seq {
            // First frame, or the source restarted its count.
            self.drawn_seq = newest;
            return newest;
        }
        let next = self.drawn_seq + 1;
        if next > newest {
            self.repeats += 1;
        } else if newest - next >= 2 {
            self.skips += newest - 1 - next;
            self.drawn_seq = newest - 1;
        } else {
            self.drawn_seq = next;
        }
        self.drawn_seq
    }
}

/// A live picture's way into its texture (v0.4.46 row 29): a staging buffer
/// that already exists, filled with nothing locked, and one short copy command.
///
/// ~~`queue.write_texture`~~: it keeps the queue's lock while it makes a new
/// staging buffer and copies the picture into it, and every queue call the
/// render thread makes waits on that lock. With pictures coming one after
/// another the render thread spent 98 % of its time there
/// (`tests/live_upload_lock.rs`, 2026-12-22, the reference Mac).
///
/// Nothing here polls the device. A buffer comes back when any thread's
/// submission finds the GPU done with it, and the render thread submits every
/// frame.
pub struct LiveStaging {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pool: UploadPool,
    /// Put the pictures left to right, as in a mirror.
    pub mirrored: bool,
}

impl LiveStaging {
    /// One being filled while the GPU still reads the two before it.
    const BUFFERS: usize = 3;

    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        Self {
            device,
            queue,
            pool: UploadPool::new(Self::BUFFERS),
            mirrored: false,
        }
    }

    /// Put `frame` in `tex`, a texture of its size: the copy is submitted when
    /// this returns, so a draw submitted later sees it. `false`, with `tex` as
    /// it was, when the picture cannot be read or `stop` was set first.
    pub fn put(&mut self, tex: &wgpu::Texture, frame: &LiveFrame, stop: &AtomicBool) -> bool {
        let (width, height) = (frame.width, frame.height);
        let Some(Staging {
            buffer,
            mut view,
            stride,
            ..
        }) = self.free_buffer(width, height, stop)
        else {
            return false;
        };
        let copy = if self.mirrored {
            copy_rows_mirrored
        } else {
            copy_rows_apart
        };
        let copied = frame.pixels.read(width, height, |bytes, row| {
            copy(&mut view, bytes, row, Block::rgba(width, height), stride)
        });
        drop(view);
        if copied.is_some() {
            let mut enc = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("live upload"),
                });
            self.pool.finish(&mut enc, buffer, tex, stride);
            self.queue.submit([enc.finish()]);
        } else {
            self.pool.recycle(buffer);
        }
        self.pool.submitted();
        copied.is_some()
    }

    /// A free buffer, waited for: the newest picture may be the last for a
    /// while (a page that stops moving), so it is not dropped.
    fn free_buffer(&mut self, width: u32, height: u32, stop: &AtomicBool) -> Option<Staging> {
        loop {
            self.pool.take_returned();
            if let Some(staging) = self.pool.begin(&self.device, Block::rgba(width, height)) {
                return Some(staging);
            }
            if stop.load(Ordering::SeqCst) {
                return None;
            }
            // All with the GPU. An empty submission takes back what it has
            // finished with, as the render thread's own would.
            self.queue.submit(std::iter::empty());
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// The upload thread for one source.
pub struct LiveUploader {
    pub ring: Arc<LiveTextureRing>,
    /// Whose pictures it puts up.
    pub mailbox: Arc<FrameMailbox>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl LiveUploader {
    pub fn start(
        source_id: String,
        mailbox: Arc<FrameMailbox>,
        device: wgpu::Device,
        queue: wgpu::Queue,
    ) -> Self {
        let ring = Arc::new(LiveTextureRing {
            textures: Mutex::new(Vec::new()),
            slot_seq: [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)],
            newest: AtomicU64::new(0),
            in_use: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            uploaded: AtomicU64::new(0),
        });
        let r = ring.clone();
        let from = mailbox.clone();
        let thread = std::thread::Builder::new()
            .name(format!("nbe-live-upload-{source_id}"))
            .spawn(move || {
                let mut dims = (0u32, 0u32);
                let mut slot = 0usize;
                let mut timing = UploadTiming::new(&source_id);
                let mut staging = LiveStaging::new(device.clone(), queue);
                while !r.stop.load(Ordering::SeqCst) {
                    let take_started = Instant::now();
                    let Some(frame) = mailbox.take(Duration::from_millis(50)) else {
                        timing.idle(take_started.elapsed());
                        continue;
                    };
                    let take_wait = take_started.elapsed();
                    let step_started = Instant::now();
                    let step_cpu = nbe_decode::thread_time::thread_cpu_time();
                    if !frame.pixels.are(frame.width, frame.height) {
                        continue;
                    }
                    if dims != (frame.width, frame.height) {
                        let made: Vec<wgpu::Texture> = (0..3)
                            .map(|_| {
                                make_live_texture(&device, frame.width, frame.height, &source_id)
                            })
                            .collect();
                        *r.textures.locked() = made;
                        for s in &r.slot_seq {
                            s.store(0, Ordering::SeqCst);
                        }
                        r.newest.store(0, Ordering::SeqCst);
                        dims = (frame.width, frame.height);
                    }
                    // The next slot that does not hold the frame the render
                    // loop is drawing: invalidate it, then check the claim
                    // (`claim`'s handshake). Of three slots at most one is
                    // claimed, so a second candidate always exists.
                    for _ in 0..3 {
                        slot = (slot + 1) % 3;
                        let old = r.slot_seq[slot].swap(0, Ordering::SeqCst);
                        if old != 0 && r.in_use.load(Ordering::SeqCst) == old {
                            r.slot_seq[slot].store(old, Ordering::SeqCst);
                            continue;
                        }
                        break;
                    }
                    let tex = r.textures.locked()[slot].clone();
                    let write_started = Instant::now();
                    staging.mirrored = mailbox.mirrored.load(Ordering::SeqCst);
                    let wrote = staging.put(&tex, &frame, &r.stop);
                    if !wrote {
                        // The slot stays empty; the frames in the others stand.
                        continue;
                    }
                    let write = write_started.elapsed();
                    let seq = frame.seq.max(1);
                    r.slot_seq[slot].store(seq, Ordering::SeqCst);
                    r.newest.store(seq, Ordering::SeqCst);
                    r.uploaded.fetch_add(1, Ordering::Release);
                    let _ = timing.uploaded(UploadStep {
                        take_wait,
                        step: step_started.elapsed(),
                        step_cpu: nbe_decode::thread_time::thread_cpu_time()
                            .saturating_sub(step_cpu),
                        write,
                        overwritten: mailbox.frames_overwritten.load(Ordering::SeqCst),
                        seq,
                        width: frame.width,
                        height: frame.height,
                    });
                }
            })
            .expect("spawn a live upload thread");
        Self {
            ring,
            mailbox: from,
            thread: Some(thread),
        }
    }
}

impl Drop for LiveUploader {
    /// Stops the upload thread without waiting for it (the second key's item
    /// 7b). The thread sees the flag within one mailbox wait (50 ms), ends by
    /// itself, and drops its ring and device handles. Joining it here made the
    /// render thread, which drops an uploader on the frame a source leaves,
    /// wait out that mailbox wait: R21's diagnostic measured 49.5 to 54.4 ms
    /// of wall time for under 0.1 ms of CPU. Dropping the handle detaches the
    /// thread.
    fn drop(&mut self) {
        self.ring.stop.store(true, Ordering::SeqCst);
        drop(self.thread.take());
    }
}

/// One upload, timed (2026-11-29, log-only).
#[derive(Debug, Clone, Copy)]
struct UploadStep {
    /// Blocked in the mailbox for this frame.
    take_wait: Duration,
    /// From the frame taken to its upload published: the slot choice, the
    /// texture lock and the write.
    step: Duration,
    step_cpu: Duration,
    /// [`LiveStaging::put`] alone: a buffer waited for, the copy, the submit.
    write: Duration,
    /// The mailbox's overwritten count after this upload.
    overwritten: u64,
    seq: u64,
    width: u32,
    height: u32,
}

/// The upload thread's own account of a stall (2026-11-29, log-only).
///
/// The guest e2e's "[D] the guest's picture is on air" failed 4 times in 161
/// CI runs (#222's probe, c880ecc, aff0eb5, main a9d342d, main 260c7ce): 0
/// pixels moved between the take's 1.0 s and 1.5 s. Every failure had 91-165
/// of the guest's frames overwritten in the mailbox and 35-62% uploaded;
/// every pass had at most 73 overwritten. The upload thread fell behind, and
/// nothing said where its time went. A gap between uploads past
/// `GAP_LINE` is logged with what the last upload spent: waiting for a
/// frame, the step's wall and CPU, and the write's own wall. CPU far
/// below wall: the thread waited (a lock in wgpu, or descheduled).
struct UploadTiming {
    source: String,
    last: Option<Instant>,
    last_overwritten: u64,
    idle: Duration,
    lines: u32,
}

impl UploadTiming {
    /// A gap between two uploads this long is a line: 6 frames at 30 fps.
    const GAP_LINE: Duration = Duration::from_millis(200);
    /// One write this long is a line on its own.
    const WRITE_LINE: Duration = Duration::from_millis(33);
    /// Lines per source, so a starved runner cannot bury the log.
    const MAX_LINES: u32 = 60;

    fn new(source: &str) -> Self {
        Self {
            source: source.to_string(),
            last: None,
            last_overwritten: 0,
            idle: Duration::ZERO,
            lines: 0,
        }
    }

    /// A mailbox wait that timed out with no frame.
    fn idle(&mut self, waited: Duration) {
        self.idle += waited;
    }

    /// Whether this upload was logged.
    fn uploaded(&mut self, u: UploadStep) -> bool {
        self.uploaded_at(u, Instant::now())
    }

    fn uploaded_at(&mut self, u: UploadStep, now: Instant) -> bool {
        let gap = self.last.map(|t| now.duration_since(t));
        let overwritten_in_gap = u.overwritten.saturating_sub(self.last_overwritten);
        let slow_gap = gap.is_some_and(|g| g >= Self::GAP_LINE);
        let logged = (slow_gap || u.write >= Self::WRITE_LINE) && self.lines < Self::MAX_LINES;
        if logged {
            self.lines += 1;
            let ms = |d: Duration| d.as_secs_f64() * 1000.0;
            tracing::warn!(
                source = %self.source,
                gap_ms = gap.map(ms).unwrap_or(-1.0),
                overwritten_in_gap,
                idle_in_gap_ms = ms(self.idle),
                take_wait_ms = ms(u.take_wait),
                step_ms = ms(u.step),
                step_cpu_ms = ms(u.step_cpu),
                write_ms = ms(u.write),
                seq = u.seq,
                width = u.width,
                height = u.height,
                "live upload: slow"
            );
        }
        self.last = Some(now);
        self.last_overwritten = u.overwritten;
        self.idle = Duration::ZERO;
        logged
    }
}

fn make_live_texture(device: &wgpu::Device, width: u32, height: u32, label: &str) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        // The camera's own byte order: no swizzle on the CPU, and the sampler
        // reads it as colour like any other texture.
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// v0.4.46 row 39: what the operator chose for a camera is on its place as
    /// soon as the show has the camera, also when it is on the air.
    #[test]
    fn a_camera_of_the_show_is_as_it_was_set() {
        let live = LiveInputs::default();
        let set = |device: &str, mirror| nbe_protocol::InputSetting {
            device: Some(device.to_string()),
            mirror,
            ..Default::default()
        };
        for (camera, mirror) in [("a", true), ("b", false)] {
            let input = camera_source_id(camera);
            live.devices.set(&input, set("none", mirror)).unwrap();
        }
        let cameras = ["a".to_string(), "b".to_string()];
        live.ensure_cameras(&cameras, true, live.stops(), &|| {});
        let place = |camera| live.mailbox(&camera_source_id(camera)).unwrap();
        let mirrored = |camera| place(camera).mirrored.load(Ordering::SeqCst);
        assert!(mirrored("a") && !mirrored("b"));
        assert!(!place("a").is_starting(), "no device: nothing to wait for");
        live.devices.set("camera:a", set("none", false)).unwrap();
        live.ensure_cameras(&cameras, true, live.stops(), &|| {});
        assert!(!mirrored("a"));
    }

    /// SPEC v0.4.46 row 43.
    #[test]
    fn a_source_is_lost_by_the_time_it_was_looked_for() {
        const TICK: Duration = Duration::from_millis(33);
        let m = FrameMailbox::default();
        let picture = || {
            m.publish(LiveFrame {
                width: 1,
                height: 1,
                pixels: FramePixels::Packed(vec![0; 4]),
                seq: 1,
            })
        };
        // How many looks, `every` apart, until it is lost.
        let looks = |every: Duration| {
            picture();
            let mut unseen = Unseen::default();
            (0..100).position(|_| unseen.look(&m, every))
        };
        assert!(Unseen::default().look(&m, TICK), "it never gave one");
        assert_eq!(looks(TICK), Some(91), "3036 ms: at the first tick past 3 s");
        // A machine that stops again and again does not keep a dead camera up.
        assert_eq!(looks(Duration::from_millis(800)), Some(31));

        let mut unseen = Unseen::default();
        for _ in 0..100 {
            picture();
            assert!(!unseen.look(&m, TICK));
            assert!(!unseen.look(&m, Duration::from_secs(3)), "all stood still");
        }
        assert!((0..100).any(|_| unseen.look(&m, TICK)));
        picture();
        assert!(!unseen.look(&m, TICK), "it is back");

        // Its last picture had been there for a while when it was seen.
        picture();
        std::thread::sleep(Duration::from_millis(60));
        let (look, mut unseen) = (Duration::from_millis(100), Unseen::default());
        assert_eq!((0..40).position(|_| unseen.look(&m, look)), Some(30));
    }

    /// v0.4.46 row 37: a camera opened for the scene on the air is awaited
    /// until it gives a picture, and not for ever.
    #[test]
    fn a_camera_that_gives_no_picture_is_awaited_for_so_long() {
        let opened = |patience| FrameMailbox {
            patience,
            ..FrameMailbox::default()
        };
        assert!(!FrameMailbox::default().is_starting(), "not awaited at all");
        let m = opened(Duration::from_millis(60));
        assert!(m.is_starting());
        std::thread::sleep(Duration::from_millis(70));
        assert!(!m.is_starting(), "it is late");
        let m = opened(Duration::from_secs(60));
        m.publish(LiveFrame {
            width: 2,
            height: 2,
            pixels: FramePixels::Packed(vec![0; 16]),
            seq: 1,
        });
        assert!(!m.is_starting(), "it is here");
    }

    /// 2026-11-29: the upload thread logs a gap of 200 ms or more between
    /// uploads, or one write of 33 ms or more, and nothing else; and no more
    /// than its line budget.
    #[test]
    fn the_upload_thread_logs_its_stalls_and_only_its_stalls() {
        let step = |write_ms: u64, overwritten: u64| UploadStep {
            take_wait: Duration::ZERO,
            step: Duration::from_millis(write_ms),
            step_cpu: Duration::from_millis(1),
            write: Duration::from_millis(write_ms),
            overwritten,
            seq: 1,
            width: 1280,
            height: 720,
        };
        let mut t = UploadTiming::new("guest:g1");
        let t0 = Instant::now();
        assert!(
            !t.uploaded_at(step(2, 0), t0),
            "the first upload has no gap"
        );
        assert!(
            !t.uploaded_at(step(2, 0), t0 + Duration::from_millis(33)),
            "a frame's gap"
        );
        assert!(
            !t.uploaded_at(step(2, 3), t0 + Duration::from_millis(232)),
            "199 ms"
        );
        assert!(
            t.uploaded_at(step(2, 9), t0 + Duration::from_millis(432)),
            "200 ms"
        );
        assert!(
            t.uploaded_at(step(40, 9), t0 + Duration::from_millis(465)),
            "a 40 ms write"
        );
        let mut at = t0 + Duration::from_secs(1);
        for _ in 0..UploadTiming::MAX_LINES {
            at += Duration::from_millis(300);
            t.uploaded_at(step(2, 0), at);
        }
        assert_eq!(t.lines, UploadTiming::MAX_LINES);
        assert!(
            !t.uploaded_at(step(2, 0), at + Duration::from_secs(1)),
            "past the budget"
        );
    }

    /// The second key's item 7d: a live input whose block lock was poisoned
    /// (a panic while it was held) is read as silence by the audio thread,
    /// never a panic. `mix_into` takes the lock with `try_lock`, so a poisoned
    /// lock and a busy one both leave the block silent.
    #[test]
    fn a_poisoned_live_audio_block_is_silence_not_a_panic() {
        let (audio, mut producer) = LiveAudio::new();
        producer.push(&vec![0.5f32; 960 * crate::audio::CHANNELS]);
        let held = audio.clone();
        let poisoner = std::thread::spawn(move || {
            let _guard = held.inner.locked();
            panic!("a panic while the block is held poisons its lock (expected in this test)");
        });
        assert!(poisoner.join().is_err());
        assert!(audio.inner.is_poisoned());

        let mut out = vec![0.0f32; 960 * crate::audio::CHANNELS];
        audio.mix_into(&mut out, 1.0, 0);
        assert!(
            out.iter().all(|s| *s == 0.0),
            "a poisoned input adds nothing to the mix"
        );
    }

    /// SPEC v0.4.46 row 41: a microphone on the first input of an interface at
    /// 44.1 kHz, a quiet hiss on the second, is heard as high and as loud as it
    /// is.
    #[test]
    fn a_microphone_on_an_interface_is_heard_as_it_is() {
        let (audio, producer) = LiveAudio::new();
        let mut takes = takes_a_device(44_100.0, 2, producer, audio.clone());
        let tone =
            |hz: f64, n: usize| (2.0 * std::f64::consts::PI * hz * n as f64 / 44_100.0).sin();
        let mut heard = Vec::new();
        let mut given = 0;
        for block in 0..30u64 {
            while given < (block as usize + 1) * 1_470 {
                let bring: Vec<f32> = (given..given + 512)
                    .flat_map(|n| {
                        [
                            0.25 * tone(1_000.0, n) as f32,
                            1e-4 * tone(7_000.0, n) as f32,
                        ]
                    })
                    .collect();
                takes(&bring);
                given += 512;
            }
            let mut out = vec![0.0f32; 1_600 * crate::audio::CHANNELS];
            audio.mix_into(&mut out, 1.0, block);
            let frames = out.as_chunks::<{ crate::audio::CHANNELS }>().0;
            heard.extend(frames.iter().map(|f| f[0]));
        }
        let last = &heard[heard.len() - 24_000..];
        let loudest = last.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((0.247..0.252).contains(&loudest), "{loudest}");
        let waves = last
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        assert!((499..=501).contains(&waves), "{waves} in half a second");
        assert_eq!(audio.underrun_frames.load(Ordering::Relaxed), 0);
        assert!(audio.pace().unwrap().0 < 30.0);
    }

    /// A camera's own microphone is read only while its scene is on the View.
    /// There again, or for the first time, it is heard as it is now: nothing
    /// of what was said meanwhile, and no later than the show's microphone.
    #[test]
    fn a_microphone_comes_back_with_what_is_said_now() {
        const N: usize = 1_600 * crate::audio::CHANNELS;
        for (was_heard, away_s) in [(true, 1), (true, 5), (false, 1), (false, 5)] {
            let (audio, producer) = LiveAudio::new();
            let mut takes = takes_a_device(48_000.0, 1, producer, audio.clone());
            // Hundredths of a second, as a device brings them.
            let mut brings = |n: usize, v: f32| (0..n).for_each(|_| takes(&[v; 480]));
            let at = std::cell::Cell::new(0u64);
            let hears = || {
                let mut out = vec![0.0f32; N];
                audio.mix_into(&mut out, 1.0, at.replace(at.get() + 1));
                out
            };
            let case = format!("heard before: {was_heard}, away {away_s} s");
            if was_heard {
                brings(20, 0.1);
                assert!((0..3).any(|_| hears().iter().any(|v| *v > 0.09)), "{case}");
            }
            // Said meanwhile, to nobody.
            at.set(at.get() + away_s * 30);
            brings(away_s as usize * 100, 0.5);
            brings(10, -0.25);

            let mut now_from = None;
            for block in 0..30 {
                let heard = hears();
                let old = heard.iter().filter(|v| **v > 0.01).count();
                assert_eq!(old, 0, "{case}, block {block}");
                if heard.iter().all(|v| (*v + 0.25).abs() < 0.01) {
                    now_from = now_from.or(Some(block));
                } else {
                    assert_eq!(now_from, None, "{case}: a hole at block {block}");
                }
                // A thirtieth of a second is 3 1/3 of the device's chunks.
                brings(3 + usize::from(block % 3 == 2), -0.25);
            }
            assert!(now_from.is_some_and(|b| b <= 3), "{case}: {now_from:?}");
            let (waits, _) = audio.pace().unwrap();
            assert!(waits < 60.0, "{case}: {waits} ms late");
        }
    }

    /// SPEC v0.4.46 row 45: a level of its own is reached without a click, in
    /// blocks of any length, and the meter has what the programme has of it.
    #[test]
    fn a_level_of_its_own_moves_without_a_click() {
        let (audio, mut producer) = LiveAudio::new();
        producer.push(&vec![0.5f32; 48_000 * crate::audio::CHANNELS]);
        assert_eq!(audio.take_peak(), None, "nobody has read it");
        let mut n = 0;
        let mut hears = |frames: usize| {
            let mut out = vec![0.0f32; frames * crate::audio::CHANNELS];
            audio.mix_into(&mut out, 1.0, n);
            n += 1;
            out
        };
        assert!(hears(1_600).iter().all(|v| *v == 0.5));
        assert_eq!(audio.take_peak(), Some(0.5));
        for (level, frames) in [(0.25, 480), (0.0, 480), (2.0, 960)] {
            audio.set_level(level);
            let mut heard = hears(96);
            heard.extend(hears(frames));
            let left = heard.iter().step_by(crate::audio::CHANNELS);
            let steps = left.clone().zip(left.skip(1)).map(|(a, b)| (a - b).abs());
            let most = steps.fold(0.0f32, f32::max);
            assert!(most < 0.6 * LEVEL_STEP, "to {level}: a step of {most}");
            let last = heard[heard.len() - 1];
            assert!((last - 0.5 * level).abs() < 1e-3, "to {level}: {last}");
        }
        assert!((audio.take_peak().unwrap() - 1.0).abs() < 1e-3);
        assert_eq!(audio.take_peak(), None, "each peak is told once");
        // Set while nobody hears it, it begins there.
        audio.set_level(0.5);
        n += 5;
        let mut out = vec![0.0f32; 96 * crate::audio::CHANNELS];
        audio.mix_into(&mut out, 1.0, n);
        assert!(out.iter().all(|v| *v == 0.25), "{:?}", &out[..4]);
    }

    /// v0.4.46 row 56: what the operator chose is in the microphone that runs,
    /// in the one that is opened, and in the one that takes its place.
    #[test]
    fn the_shows_microphone_sounds_as_it_was_chosen() {
        use nbe_protocol::{Even, InputSetting, Tone, VoiceSound};
        let live = LiveInputs {
            devices: Devices::with_test_devices(true),
            ..LiveInputs::default()
        };
        let mapped = [("main".to_string(), "synthetic:440".to_string())];
        let chosen = |device: Option<&str>, tone| {
            let sound = VoiceSound {
                hiss_off: false,
                tone,
                even: Even::Off,
            };
            let setting = InputSetting {
                device: device.map(str::to_string),
                sound,
                ..InputSetting::default()
            };
            live.devices.set(MIC, setting).unwrap();
        };
        let is = || {
            let mic = live.mic_of(&mapped).expect("it runs");
            let sound = mic.inner.locked().desk.sound();
            sound.tone
        };
        chosen(None, Tone::Warm);
        assert!(live.run_mics(&mapped, &[], live.stops(), &|| {}).is_none());
        assert_eq!(is(), Tone::Warm, "opened with it");
        chosen(None, Tone::Clear);
        assert!(live.run_mics(&mapped, &[], live.stops(), &|| {}).is_none());
        assert_eq!(is(), Tone::Clear, "changed while it runs");
        chosen(Some("synthetic:880"), Tone::Warm);
        let change = live.run_mics(&mapped, &[], live.stops(), &|| {});
        let before = live.mic_of(&mapped).unwrap();
        live.change_mic_of(
            &mapped,
            &change.expect("another device"),
            live.stops(),
            &|| {},
        );
        assert!(!Arc::ptr_eq(&before, &live.mic_of(&mapped).unwrap()));
        assert_eq!(is(), Tone::Warm, "and the one that took its place");
    }

    /// SPEC v0.4.46 row 39: a camera that is being opened beside the one that
    /// runs shows nothing until it is let in; from then on its pictures are
    /// numbered on after the other's, whose late ones are no longer taken.
    #[test]
    fn a_second_device_takes_over_when_it_is_let_in_and_counts_on() {
        let mailbox = Arc::new(FrameMailbox::default());
        let frame = |seq: u64, grey: u8| LiveFrame {
            width: 2,
            height: 2,
            pixels: FramePixels::Packed(vec![grey; 16]),
            seq,
        };
        let now = || {
            let got = mailbox.take(Duration::ZERO)?;
            let grey = got.pixels.read(2, 2, |bytes, _| bytes[0]).unwrap();
            Some((got.seq, grey))
        };
        let first = Feed::new(mailbox.clone());
        first.publish(frame(1, 10));
        assert_eq!(now(), None, "not let in yet");
        first.let_in();
        first.publish(frame(7, 10));
        assert_eq!(now(), Some((1, 10)));
        first.publish(frame(9, 10));
        assert_eq!(now(), Some((3, 10)), "one was lost on the way");

        let second = Feed::new(mailbox.clone());
        second.publish(frame(1, 20));
        assert_eq!((second.given(), now()), (1, None), "it is there, and waits");
        first.publish(frame(10, 10));
        assert_eq!(now(), Some((4, 10)), "the first goes on");
        second.let_in();
        first.publish(frame(11, 10));
        assert_eq!(now(), None, "its last ones come too late");
        for n in [2, 3] {
            second.publish(frame(n, 20));
            assert_eq!(now(), Some((n + 3, 20)));
        }
    }

    /// SPEC v0.4.46 row 38: the first microphone named is the show's and runs
    /// whatever its scenes have; any other runs with its camera; and none is
    /// left on by a show that has gone, not even one that was being opened.
    #[test]
    fn the_first_microphone_is_the_shows_and_goes_with_it() {
        let mapped = mics_in("row38a=synthetic:440, row38b = synthetic:880,nonsense");
        assert_eq!(mapped.len(), 2, "{mapped:?}");
        let live = LiveInputs {
            devices: Devices::with_test_devices(true),
            ..Default::default()
        };
        let running = |camera: &str| live_audio(&live_audio_id(camera)).is_some();

        live.run_mics(&mapped, &[], live.stops(), &|| ());
        let mic = live.mic_of(&mapped).expect("no scene has a camera");
        assert!(running("row38a") && !running("row38b"));

        live.run_mics(&mapped, &["row38b".into()], live.stops(), &|| ());
        assert!(running("row38a") && running("row38b"));
        assert!(
            Arc::ptr_eq(&mic, &live.mic_of(&mapped).unwrap()),
            "the show's goes on as it was"
        );
        live.run_mics(&mapped, &[], live.stops(), &|| ());
        assert!(!running("row38b"), "its camera has left the show");

        let since = live.stops();
        live.stop_all();
        assert!(live.mic_of(&mapped).is_none() && !running("row38a"));
        live.run_mics(&mapped, &["row38b".into()], since, &|| ());
        assert!(
            live.mics.locked().is_empty() && !running("row38a") && !running("row38b"),
            "the show it was for has gone"
        );
        assert!(live.mic_of(&[]).is_none(), "no microphone named");
    }

    /// The same for the registry the audio path looks a camera's mic up in at
    /// a take: poisoned, it answers "no such input" (silence), not a panic.
    #[test]
    fn a_poisoned_live_audio_registry_is_no_input_not_a_panic() {
        let registry: Arc<Mutex<HashMap<String, Arc<LiveAudio>>>> = Arc::default();
        let (audio, _producer) = LiveAudio::new();
        registry.locked().insert("live:camera:main".into(), audio);
        assert!(lookup_live_audio(&registry, "live:camera:main").is_some());

        let held = registry.clone();
        let poisoner = std::thread::spawn(move || {
            let _guard = held.locked();
            panic!("a panic while the registry is held poisons it (expected in this test)");
        });
        assert!(poisoner.join().is_err());
        assert!(registry.is_poisoned());
        assert!(
            lookup_live_audio(&registry, "live:camera:main").is_none(),
            "a poisoned registry is no input, not a panic"
        );
    }

    #[test]
    fn a_frame_carries_its_sequence_number_in_the_code_blocks() {
        let (w, h) = (1280u32, 720u32);
        let px = synthetic_frame(w, h, 0b1010_0000_0000_0011);
        let block = (CODE_BLOCK * w as f32) as usize;
        let x0 = (CODE_X0 * w as f32) as usize;
        let y = (CODE_Y0 * h as f32) as usize + block / 2;
        let mut read = 0u64;
        for bit in 0..16 {
            let x = x0 + bit * block + block / 2;
            let v = px[(y * w as usize + x) * 4];
            read = (read << 1) | u64::from(v > 128);
        }
        assert_eq!(read, 0b1010_0000_0000_0011);
    }

    #[test]
    fn the_mailbox_keeps_only_the_newest_frame_and_counts_the_rest() {
        let m = FrameMailbox::default();
        assert!(m.age().is_none());
        for seq in 1..=3 {
            m.publish(LiveFrame {
                width: 1,
                height: 1,
                pixels: FramePixels::Packed(vec![0; 4]),
                seq,
            });
        }
        assert_eq!(m.take(Duration::from_millis(1)).map(|f| f.seq), Some(3));
        assert_eq!(m.frames_overwritten.load(Ordering::Relaxed), 2);
        assert!(m.take(Duration::from_millis(1)).is_none());
        assert!(m.age().is_some());
    }

    #[test]
    fn frame_sync_steps_by_one_through_jitter_and_counts_what_it_cannot() {
        let mut fs = FrameSync::default();
        assert_eq!(fs.advance(0), 0);
        assert_eq!(fs.advance(5), 5); // first frame
                                      // Uploads land either side of the tick: newest is 6 or 7.
        let picks: Vec<u64> = [6, 7, 7, 8, 9, 10, 10, 11]
            .into_iter()
            .map(|n| fs.advance(n))
            .collect();
        assert_eq!(picks, vec![6, 7, 7, 8, 9, 10, 10, 11]);
        assert_eq!((fs.repeats, fs.skips), (2, 0));
        // Falling three behind jumps to one before the newest.
        assert_eq!(fs.advance(15), 14);
        assert_eq!(fs.skips, 2);
    }

    #[test]
    fn a_lost_camera_takes_the_slate_wherever_it_sits() {
        assert!(loss_takes_the_slate("camera:main", &[[0.0, 0.0, 1.0, 1.0]]));
        // In a box beside something else it keeps the program, as a guest
        // does (v0.4.46 row 73; before it, any camera on the View took it).
        assert!(!loss_takes_the_slate(
            "camera:main",
            &[[0.03, 0.2, 0.46, 0.46]]
        ));
    }

    #[test]
    fn a_lost_full_frame_guest_takes_the_slate() {
        assert!(loss_takes_the_slate("guest:g1", &[[0.0, 0.0, 1.0, 1.0]]));
        // One full-frame layer among boxed ones is enough.
        assert!(loss_takes_the_slate(
            "guest:g1",
            &[[0.51, 0.2, 0.46, 0.46], [0.0, 0.0, 1.0, 1.0]]
        ));
    }

    #[test]
    fn a_boxed_guest_with_no_frames_keeps_the_program() {
        // The live show's two-shot: the guest's box beside the host.
        assert!(!loss_takes_the_slate(
            "guest:g1",
            &[[0.51, 0.2, 0.46, 0.46]]
        ));
        // Nearly full is still a box: a 2 % inset is not the frame.
        assert!(!loss_takes_the_slate(
            "guest:g1",
            &[[0.02, 0.02, 0.96, 0.96]]
        ));
    }

    #[test]
    fn an_unmapped_camera_opens_the_default_device() {
        // Not set in the test environment for this id.
        assert_eq!(camera_device_for("an-id-nobody-maps"), "default");
    }
}
