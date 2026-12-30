//! The audio driver (Prompt 06b Step 2).
//!
//! A graph nothing drives is a mechanism test. This is what makes the engine
//! audible: it owns the `AudioGraph`, drains the intents the directive path
//! publishes, renders blocks on the master-clock cadence, and publishes the
//! SPEC v0.3.3 telemetry fields into `EngineState` — so
//! `audioUnderrunsTotal`, `audioDriftMs`, and `busPeakDbfs` are measurements
//! written by production code rather than stubs a test filled in.
//!
//! The sink is deliberately abstract. A `NullSink` consumes blocks on cadence,
//! which is what CI runs. The device sink (`audio_device`, macOS, the
//! device-audio design record D1–D2) pushes into a lock-free ring the device's
//! callback copies out of: the driver renders from its own cursor whenever the
//! ring's fill falls below target, aligned to the master clock through the
//! callback's presentation marks (`audio_clock`). Everything above the sink —
//! the graph, the drain, the counters — is the same either way; the drift a
//! device sink publishes is the device's (SPEC §8.9, R27).

use crate::audio::{AudioGraph, CHANNELS, SAMPLE_RATE};
use crate::audio_clock::{DeviceMarks, Feeder};
use crate::audio_control::{self, AudioCommand};
use crate::audio_ring::RingProducer;
use crate::lock::LockExt;
use crate::state::{SharedEngineState, SharedOutgoing};
use nbe_core::automation::{AudioLevelWatch, CrossingDirection, LEVEL_FLOOR_DBFS};
use nbe_protocol::EngineFrame;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// The meter window, in milliseconds (SPEC §10.1's telemetry cadence).
///
/// Peaks are held across this span and published on its boundary, so a tick
/// reports the loudest moment of the interval it covers.
const DEFAULT_METER_WINDOW_MS: u64 = 1000;

/// Intents applied per cycle.
///
/// Bounded because the drain runs on the audio cadence: an unbounded drain
/// turns a flood of commands into a missed block, which is an underrun the
/// operator hears.
pub const MAX_COMMANDS_PER_CYCLE: usize = 64;

/// Where rendered audio goes.
pub trait AudioSink: Send {
    /// Consume one block. Returning `false` means the sink could not take it,
    /// which the driver counts as an underrun (SPEC §8.10).
    fn write(&mut self, block: &[f32]) -> bool;
    /// Block size in sample frames.
    fn block_frames(&self) -> usize;
    /// The device side, when this sink is a device (D2): the ring the driver
    /// pushes into and the marks the callback publishes. `None` for a sink the
    /// driver feeds on its own cadence.
    fn device(&mut self) -> Option<&mut DeviceIo> {
        None
    }
}

/// What a device sink hands the driver.
pub struct DeviceIo {
    pub producer: RingProducer,
    pub marks: Arc<DeviceMarks>,
    pub info: DeviceInfo,
}

/// What was opened.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceInfo {
    pub name: String,
    pub rate_hz: u32,
    /// The device's rate before the sink switched it to 48 kHz, restored at
    /// close; `None` when it already ran at 48 kHz (D1 a).
    pub prior_rate_hz: Option<f64>,
    /// The HAL's full output latency in frames: the device's own, its safety
    /// offset, and its stream's (D1 b).
    pub latency_frames: u32,
}

/// The ring's fill the driver holds, in frames: two house-rate blocks. Below
/// it the driver renders another block. The fill is latency the cursor
/// compensates, and margin the audio thread spends when it is late.
pub const TARGET_FILL_BLOCKS: u64 = 2;

/// The ring's capacity, in blocks.
pub const RING_BLOCKS: usize = 8;

/// How often a device-mode driver checks the ring.
pub const DEVICE_POLL: Duration = Duration::from_millis(4);

/// A device that has stopped calling back for this long is lost (SPEC
/// §8.10's device loss), even if it never said so.
pub const DEVICE_SILENT_LIMIT: Duration = Duration::from_millis(1000);

/// The first wait before reopening a lost device (U5, SPEC §8.10: "attempt
/// reopen with backoff"). Each failed attempt doubles it, up to
/// [`REOPEN_MAX_DELAY`].
pub const REOPEN_FIRST_DELAY: Duration = Duration::from_millis(250);

/// The longest wait between two reopen attempts: a device that comes back
/// (the lid opened, the interface plugged in) is on air within this.
pub const REOPEN_MAX_DELAY: Duration = Duration::from_secs(4);

/// The wait before reopen attempt `attempt` (1-based): 250 ms, 500 ms, 1 s,
/// 2 s, then 4 s each.
pub fn reopen_delay(attempt: u32) -> Duration {
    let doublings = attempt.saturating_sub(1).min(8);
    (REOPEN_FIRST_DELAY * 2u32.pow(doublings)).min(REOPEN_MAX_DELAY)
}

/// Opens an output device for the reopen (U5): a device sink, or why not.
/// The engine's opens the default device ([`try_open_device`]); a test hands
/// in a fake. It runs on the reopen thread, never the audio thread, since an
/// open can wait on the device's rate switch (D1 a).
pub type DeviceOpener = Box<dyn FnMut(usize) -> Result<Box<dyn AudioSink>, String> + Send>;

/// A device the reopen thread opened, on its way to the driver.
struct Reopened {
    sink: Box<dyn AudioSink>,
    attempts: u32,
}

/// The reopen in flight after a loss: the thread's mailbox and its stop flag.
struct Reopen {
    rx: mpsc::Receiver<Reopened>,
    stop: Arc<AtomicBool>,
    lost_at: Instant,
}

impl Drop for Reopen {
    fn drop(&mut self) {
        // The driver went away, or adopted a device: the thread stops at its
        // next wait (an open in progress finishes first and is dropped).
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Underruns closer together than this are one episode; only an episode's
/// first is logged (SPEC §8.10).
pub const EPISODE_GAP: Duration = Duration::from_millis(1000);

/// The cap on catch-up: the most overdue blocks one late null-sink wake
/// renders after the block it woke for. A block is one house frame, so this is
/// one second at 30 fps, inside the record and stream taps' 5 s rings.
///
/// Past the cap, the rest of the gap is silence, never shortened: the record
/// and stream taps get a block of zeros for each block left, nothing is mixed
/// for them, and the warn line names the length. The late wake counts one
/// underrun, past the cap or not (SPEC §8.10). So the render work a wake can
/// owe is bounded by the cap, and the outputs keep the master clock's length.
/// One bound remains: the taps hold 5 s, so silence past what a tap's ring
/// holds at once evicts its oldest samples, and the tap counts each one it
/// evicts as dropped. Only a wake about 5 s late or more can do that.
pub const MAX_CATCH_UP_BLOCKS: u32 = 30;

/// The rate guard's decision (D1 a): the rate is the engine's explicit act,
/// never cpal's side effect.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RatePlan {
    /// Already 48 kHz: open, change nothing.
    Keep,
    /// Switch to 48 kHz now, restore `prior_hz` at close.
    Switch { prior_hz: f64 },
    /// The device cannot run at 48 kHz: refuse it (`E_AUDIO`), and the
    /// engine falls back to silence.
    Refuse,
}

/// Decide what the rate guard does with a device at `nominal_hz`.
pub fn rate_plan(nominal_hz: f64, supports_48k: bool) -> RatePlan {
    if nominal_hz == SAMPLE_RATE as f64 {
        RatePlan::Keep
    } else if supports_48k {
        RatePlan::Switch {
            prior_hz: nominal_hz,
        }
    } else {
        RatePlan::Refuse
    }
}

/// Which sink the engine runs (D7): `NBE_AUDIO_SINK=device|null`, `device`
/// by default. CI and every test harness set `null`, so their audio stays
/// deterministic whether or not a runner has a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SinkChoice {
    Device,
    Null,
    /// A value neither word: the engine runs silent and says why.
    Unknown(String),
}

pub fn sink_choice(var: Option<&str>) -> SinkChoice {
    match var.map(str::trim) {
        None | Some("") | Some("device") => SinkChoice::Device,
        Some("null") => SinkChoice::Null,
        Some(other) => SinkChoice::Unknown(other.to_string()),
    }
}

/// A sink that consumes blocks and keeps the count. What CI runs, and what a
/// soak test measures drift against.
#[derive(Debug, Default)]
pub struct NullSink {
    pub blocks: u64,
    pub frames: u64,
    block_frames: usize,
    /// Set to fail the next write, so the underrun path is reachable in tests.
    pub fail_next: bool,
}

impl NullSink {
    pub fn new(block_frames: usize) -> Self {
        Self {
            block_frames,
            ..Default::default()
        }
    }
}

impl AudioSink for NullSink {
    fn write(&mut self, block: &[f32]) -> bool {
        if self.fail_next {
            self.fail_next = false;
            return false;
        }
        self.blocks += 1;
        self.frames += (block.len() / CHANNELS) as u64;
        true
    }

    fn block_frames(&self) -> usize {
        self.block_frames
    }
}

/// The driver: graph + sink + the state it publishes into.
pub struct AudioDriver {
    pub graph: AudioGraph,
    /// The compressor's reduction from blocks whose publish found the tick
    /// holding the lock: carried to the next block's publish (merged by max).
    unpublished_gr_db: Option<f64>,
    /// Blocks whose reduction publish was carried because the lock was held.
    pub gr_publish_skips: u64,
    sink: Box<dyn AudioSink>,
    state: SharedEngineState,
    block: Vec<f32>,
    /// Soundboard samples, resident from `show.load` (SPEC §8.4).
    library: BTreeMap<String, Arc<Vec<f32>>>,
    /// The package and the count of sounds changed since that `library` holds.
    library_generation: (u64, u64),
    /// The record tap currently attached to the graph (WU-pipe). The
    /// directive path publishes the take's shared tap into engine state;
    /// this driver owns the graph, so it attaches/detaches here, once per
    /// cycle, by pointer — no audio-thread cost beyond one `Arc` clone and
    /// comparison.
    attached_tap: Option<Arc<crate::record::AudioTap>>,
    /// The stream tap currently attached to the graph.
    attached_stream_tap: Option<Arc<crate::record::AudioTap>>,
    /// And where the microphone goes to be written down.
    attached_voice_tap: Option<Arc<crate::record::AudioTap>>,
    /// Peaks accumulating inside the current meter window.
    window_peaks: BTreeMap<String, f64>,
    /// Peaks not yet handed to the `audioLevels` frame: empty except where
    /// the channel held its slot as a block ended.
    unhanded_levels: BTreeMap<String, f64>,
    /// Blocks elapsed in the current window, and how many make one.
    window_blocks: u32,
    blocks_per_window: u32,
    /// Where crossings go: the render channel's outbound queue (B1). `None`
    /// for a driver nobody listens to — crossings are still detected and
    /// counted, just not sent.
    events: Option<SharedOutgoing>,
    /// The `audioLevel` watches in force, swapped in by pointer from
    /// `EngineState::audio_level_watches` (set at `show.load`).
    watches: Arc<Vec<AudioLevelWatch>>,
    /// Per watch: was the bus at-or-above the threshold on the last block.
    /// Starts below (a fresh show is silent), so a rule never fires on a
    /// level that was already present when it was installed.
    above: Vec<bool>,
    /// Crossings detected since this driver started — observable to tests
    /// whether or not anyone is listening.
    crossings: u64,
    /// Device mode: the cursor, the slip, the push log (D2).
    pub feeder: Feeder,
    /// Device events already counted: short callbacks and overloads.
    seen_short: u64,
    seen_xruns: u64,
    /// The last underrun, for §8.10's one log line per episode.
    last_underrun: Option<Instant>,
    /// When the device was last seen calling back, and its count then.
    seen_callbacks: u64,
    last_callback_seen: Instant,
    /// The skew the device last presented, ms (§8.9's drift, device-referenced).
    device_skew_ms: Option<f64>,
    /// Blocks the ring could not take whole (the device stopped consuming).
    pub overruns: u64,
    /// Underrun episodes begun on the device (§8.10: each one's first is
    /// logged).
    pub episodes: u64,
    /// How to open a device again after a loss (U5); `None`, no reopen.
    opener: Option<Arc<Mutex<DeviceOpener>>>,
    /// The reopen in flight, while the device is lost.
    reopen: Option<Reopen>,
    /// Devices reopened since this driver started (U5).
    pub reopens: u64,
}

/// Whether the wanted tap differs from the attached one (by pointer).
fn tap_changed(
    attached: &Option<Arc<crate::record::AudioTap>>,
    wanted: &Option<Arc<crate::record::AudioTap>>,
) -> bool {
    match (attached, wanted) {
        (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
        (None, None) => false,
        _ => true,
    }
}

impl AudioDriver {
    pub fn new(state: SharedEngineState, sink: Box<dyn AudioSink>, house_rate: u32) -> Self {
        let block_frames = sink.block_frames();
        let mut graph = AudioGraph::new(house_rate);
        // Size the scratch buffers once, here, so `render` never grows them on
        // the cadence path (SPEC §8.9).
        graph.reserve(block_frames * CHANNELS);
        Self {
            graph,
            sink,
            state,
            block: vec![0.0; block_frames * CHANNELS],
            library: BTreeMap::new(),
            library_generation: (u64::MAX, 0),
            attached_tap: None,
            attached_stream_tap: None,
            attached_voice_tap: None,
            window_peaks: BTreeMap::new(),
            unhanded_levels: BTreeMap::new(),
            window_blocks: 0,
            // One telemetry interval's worth of blocks, so a published meter
            // covers exactly the interval a tick reports.
            blocks_per_window: Self::blocks_per(
                block_frames,
                Duration::from_millis(DEFAULT_METER_WINDOW_MS),
            ),
            events: None,
            watches: Arc::new(Vec::new()),
            above: Vec::new(),
            crossings: 0,
            feeder: Feeder::new(block_frames),
            seen_short: 0,
            seen_xruns: 0,
            last_underrun: None,
            seen_callbacks: 0,
            last_callback_seen: Instant::now(),
            device_skew_ms: None,
            overruns: 0,
            episodes: 0,
            opener: None,
            reopen: None,
            reopens: 0,
            unpublished_gr_db: None,
            gr_publish_skips: 0,
        }
    }

    /// Reopen a lost device with `opener` (U5, SPEC §8.10). Without this, a
    /// lost device stays lost and the engine runs silent until it restarts.
    pub fn with_reopen(mut self, opener: DeviceOpener) -> Self {
        self.opener = Some(Arc::new(Mutex::new(opener)));
        self
    }

    /// Whether a reopen is in flight (the device is lost and the reopen
    /// thread is trying).
    pub fn reopening(&self) -> bool {
        self.reopen.is_some()
    }

    /// Take a device the reopen thread opened, if one is waiting: program
    /// audio goes back to it, the tick reads `open` again, and one line says
    /// so. Called between cycles, never inside one. Returns whether it did.
    pub fn poll_reopen(&mut self) -> bool {
        let Some(reopen) = &self.reopen else {
            return false;
        };
        let got = match reopen.rx.try_recv() {
            Ok(got) => got,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                // The thread ended without a device (it could not start, or
                // its opener panicked): the loss stands, and says so once.
                tracing::error!(
                    "audio device reopen stopped (E_AUDIO): program audio stays silent"
                );
                self.reopen = None;
                return false;
            }
        };
        let lost_for = reopen.lost_at.elapsed();
        self.reopen = None;
        let mut sink = got.sink;
        let Some(dev) = sink.device() else {
            tracing::error!("audio device reopen returned no device; program audio stays silent");
            return false;
        };
        let (name, rate_hz) = (dev.info.name.clone(), dev.info.rate_hz);
        let block = self.block_frames();
        self.sink = sink;
        // A new device: a new clock, new marks and fresh counters.
        self.feeder = Feeder::new(block);
        self.seen_short = 0;
        self.seen_xruns = 0;
        self.seen_callbacks = 0;
        self.last_callback_seen = Instant::now();
        self.last_underrun = None;
        self.device_skew_ms = None;
        self.reopens += 1;
        *self.state.audio_device.locked() = nbe_protocol::AudioDeviceLine::open(&name, rate_hz);
        tracing::info!(
            device = %name,
            rate_hz,
            attempts = got.attempts,
            lost_for_ms = lost_for.as_millis() as u64,
            "audio device reopened (U5): program audio on air again"
        );
        true
    }

    /// Start the reopen thread after a loss: wait, try, double the wait,
    /// until a device opens or the driver stops it. It never touches the
    /// audio thread; the device it opens waits in a channel for
    /// [`poll_reopen`](Self::poll_reopen).
    fn start_reopen(&mut self) {
        let Some(opener) = self.opener.clone() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let block = self.block_frames();
        let spawned = std::thread::Builder::new()
            .name("nbe-audio-reopen".into())
            .spawn(move || {
                let mut attempt = 0u32;
                loop {
                    attempt += 1;
                    let mut wait = reopen_delay(attempt);
                    while !wait.is_zero() {
                        if flag.load(Ordering::SeqCst) {
                            return;
                        }
                        let step = wait.min(Duration::from_millis(50));
                        std::thread::sleep(step);
                        wait -= step;
                    }
                    if flag.load(Ordering::SeqCst) {
                        return;
                    }
                    let opened = (opener.locked())(block);
                    match opened {
                        Ok(sink) => {
                            let _ = tx.send(Reopened {
                                sink,
                                attempts: attempt,
                            });
                            return;
                        }
                        Err(e) => {
                            // The first failure, then one line a minute or so.
                            if attempt == 1 || attempt.is_multiple_of(15) {
                                tracing::warn!(
                                    attempt,
                                    next_in_ms = reopen_delay(attempt + 1).as_millis() as u64,
                                    error = %e,
                                    "audio device reopen failed; trying again"
                                );
                            }
                        }
                    }
                }
            });
        match spawned {
            Ok(_) => {
                self.reopen = Some(Reopen {
                    rx,
                    stop,
                    lost_at: Instant::now(),
                })
            }
            Err(e) => tracing::error!(error = %e, "audio device reopen could not start"),
        }
    }

    /// Send `audioLevelCrossing` frames to `outgoing` (B1). The production
    /// driver always has this ([`spawn_with_events`]); a test that only
    /// meters can go without.
    pub fn with_events(mut self, outgoing: SharedOutgoing) -> Self {
        self.events = Some(outgoing);
        self
    }

    /// Crossings detected so far.
    pub fn crossings(&self) -> u64 {
        self.crossings
    }

    /// Pick up soundboard assets when a new package loads (SPEC §8.4), and the
    /// sounds of the files put into the show since (v0.4.46 row 36).
    fn sync_library(&mut self) {
        let generation = (
            self.state.package_generation.load(Ordering::SeqCst),
            self.state.media.sounds.load(Ordering::SeqCst),
        );
        if generation == self.library_generation {
            return;
        }
        self.library_generation = generation;
        self.library.clear();
        let audio = self.state.audio_assets.locked();
        for (id, samples) in audio.iter() {
            self.library.insert(id.clone(), samples.clone());
        }
        tracing::info!(assets = self.library.len(), "soundboard library resident");
    }

    /// Attach/detach the take's shared record tap (WU-pipe).
    ///
    /// The directive path (`record.start` / stops) publishes into
    /// `state.record_tap`; the graph lives here, so the attach happens here.
    /// Pointer-compared once per cycle: steady state is one `Arc` clone, no
    /// lock held across the render, no deadline change (the tap's `push` is
    /// lock-free by contract — atomic publish, no contention shed).
    fn sync_record_tap(&mut self) {
        let wanted = self.state.record_tap.locked().clone();
        if tap_changed(&self.attached_tap, &wanted) {
            match &wanted {
                Some(tap) => self.graph.set_record_tap(tap.clone()),
                None => self.graph.clear_record_tap(),
            }
            self.attached_tap = wanted;
        }
    }

    /// Attach/detach the live stream's tap (`state.stream_tap`) and the
    /// microphone's (`state.voice_tap`), the record tap's discipline:
    /// pointer-compared once per cycle.
    fn sync_stream_tap(&mut self) {
        let wanted = self.state.stream_tap.locked().clone();
        if tap_changed(&self.attached_stream_tap, &wanted) {
            match &wanted {
                Some(tap) => self.graph.set_stream_tap(tap.clone()),
                None => self.graph.clear_stream_tap(),
            }
            self.attached_stream_tap = wanted;
        }
        let wanted = self.state.voice_tap.locked().clone();
        if tap_changed(&self.attached_voice_tap, &wanted) {
            self.graph.set_voice_tap(wanted.clone());
            self.attached_voice_tap = wanted;
        }
    }

    /// One cycle: drain intents, render a block, publish measurements.
    ///
    /// Returns the number of frames rendered.
    /// The master block, for the spectrum analyzer (v0.4.35), after the
    /// render: one atomic read while it is off.
    fn feed_analyzer(&mut self) {
        if self.state.analyzer_on.load(Ordering::Relaxed) {
            self.state.analyzer_ring.locked().push(&self.block);
        }
    }

    pub fn cycle(&mut self, master_frame: u64) -> usize {
        self.cycle_signed(master_frame as i64)
    }

    /// [`cycle`](Self::cycle) for a block due at master frame `master_frame`,
    /// which is negative for a block due before the clock started: rendered
    /// there, before the show, so the blocks a late driver renders across a
    /// `show.start` stay contiguous (`render_due`).
    pub fn cycle_signed(&mut self, master_frame: i64) -> usize {
        self.state
            .audio_cycles_total
            .fetch_add(1, Ordering::Relaxed);
        self.sync_library();
        self.sync_record_tap();
        self.sync_stream_tap();
        self.drain_commands();

        // Render the master limiter's lookahead ahead (SPEC §8.2's note,
        // v0.4.8 row 14: "5 ms in recordings until the device-audio build
        // compensates it"): the block that leaves the limiter is then the one
        // due at `master_frame`, for program out, the record tap and the
        // stream tap alike.
        let base =
            self.graph.sample_for_signed_frame(master_frame) + self.graph.latency_frames() as i64;
        self.graph.render_at(&mut self.block, base);
        self.graph.render_returns(base, self.block.len());
        self.feed_analyzer();
        if !self.sink.write(&self.block) {
            // SPEC §8.10: a block the sink could not take is an underrun. It
            // is counted and never touches the video watchdog.
            self.graph.note_underrun();
        }

        self.publish(master_frame.max(0) as u64);
        self.block.len() / CHANNELS
    }

    /// One block of silence for the record and stream taps, in place of a
    /// block past the catch-up cap ([`render_due`]). The sink is not written:
    /// a slow sink would make the gap's silence cost what rendering it does.
    fn silence(&mut self) {
        self.graph.render_silence(&mut self.block);
    }

    /// Drain a bounded batch of intents. The lock is held only long enough to
    /// move them out — the directive thread is never blocked behind a render.
    fn drain_commands(&mut self) {
        let batch: Vec<AudioCommand> = {
            let mut pending = self.state.audio_commands.locked();
            let take = pending.len().min(MAX_COMMANDS_PER_CYCLE);
            pending.drain(..take).collect()
        };
        if batch.is_empty() {
            return;
        }
        // The ceiling in force reaches the tick (D5's amendment of
        // 2026-10-23): its value and source, read-only, beside the log line
        // `apply` writes.
        for cmd in &batch {
            if let AudioCommand::SetAutoLevel {
                source,
                profile,
                target_source,
                ..
            } = cmd
            {
                let mut line = self.state.audio_auto_level.locked();
                line.source = (*source).to_string();
                line.profile = profile.map(str::to_string);
                line.target_source = (*target_source).to_string();
            }
            // The operator's switch (v0.4.32): the compressor's line says it
            // is bypassed; the auto-level's says the operator set it.
            if let AudioCommand::SetDynamicsActive { processor, active } = cmd {
                match processor {
                    audio_control::DynamicsProcessor::Compressor => {
                        self.state.audio_compressor.locked().bypassed = !*active;
                    }
                    audio_control::DynamicsProcessor::AutoLevel => {
                        self.state.audio_auto_level.locked().source = "operator".to_string();
                    }
                }
            }
            // The analyzer (v0.4.35): switched on, it starts from an empty
            // ring, so the first spectra read nothing from before.
            if let AudioCommand::SetAnalyzer { active } = cmd {
                if *active && !self.state.analyzer_on.load(Ordering::Relaxed) {
                    self.state.analyzer_ring.locked().clear();
                }
                self.state.analyzer_on.store(*active, Ordering::Relaxed);
            }
            if let AudioCommand::SetCompressor { settings, source } = cmd {
                *self.state.audio_compressor.locked() = nbe_protocol::CompressorLine {
                    preset: settings.preset.clone(),
                    source: (*source).to_string(),
                    threshold_dbfs: settings.threshold_dbfs,
                    ratio: settings.ratio,
                    knee_db: settings.knee_db,
                    attack_ms: settings.attack_ms,
                    release_ms: settings.release_ms,
                    bypassed: false,
                };
            }
            if let AudioCommand::SetLimiterCeiling { dbtp, source } = cmd {
                *self.state.audio_limiter_ceiling.locked() = nbe_protocol::LimiterCeilingLine {
                    dbtp: *dbtp,
                    source: (*source).to_string(),
                };
            }
        }
        let adjusted = batch
            .iter()
            .any(|c| matches!(c, AudioCommand::AdjustCompressor(_)));
        audio_control::apply(&mut self.graph, batch, &self.library);
        // The operator's change (v0.4.34): the line carries the settings now
        // in force, read from the graph, with source `operator`.
        if adjusted {
            let s = self.graph.compressor_settings();
            let mut line = self.state.audio_compressor.locked();
            line.preset = s.preset.clone();
            line.source = "operator".to_string();
            line.threshold_dbfs = s.threshold_dbfs;
            line.ratio = s.ratio;
            line.knee_db = s.knee_db;
            line.attack_ms = s.attack_ms;
            line.release_ms = s.release_ms;
        }
    }

    /// One device-mode cycle (D2): count what the device reported, then render
    /// while the ring's fill is under target, each block planned against the
    /// device's latest presentation mark. Returns blocks rendered.
    pub fn cycle_device(&mut self) -> usize {
        self.state
            .audio_cycles_total
            .fetch_add(1, Ordering::Relaxed);
        self.sync_library();
        self.sync_record_tap();
        self.sync_stream_tap();
        self.drain_commands();
        // v0.4.46 row 38: this Mac does not play the operator's own voice
        // back to them; nor, row 50, an app of its own a second time. The
        // record, the stream and the guests have it.
        self.graph.set_ifb(self.graph.leaves_out_here());
        self.collect_device_events();

        let epoch = self.state.clock.locked().epoch();
        let block = self.block_frames() as u64;
        let mut rendered = 0;
        while let Some(dev) = self.sink.device() {
            let fill = dev.producer.fill_frames();
            if fill >= TARGET_FILL_BLOCKS * block {
                break;
            }
            let marks = dev.marks.clone();
            let next = dev.producer.written_frames();
            let lead = fill + dev.info.latency_frames as u64;
            let plan = self.feeder.plan(
                epoch.map(|e| marks.signed_ns_of(e)),
                next,
                marks.latest(),
                marks.ns_of(Instant::now()),
                lead,
            );
            // The limiter's lookahead rendered ahead, as in `cycle`: the frames
            // that leave the graph are the master samples the plan maps them to.
            let lead = self.graph.latency_frames() as i64;
            self.graph
                .render_at(&mut self.block, plan.base_sample + lead);
            self.graph
                .render_returns(plan.base_sample + lead, self.block.len());
            self.feed_analyzer();
            let mix = self.graph.ifb_mix(self.block.len());
            let out = self.feeder.emit(mix.unwrap_or(&self.block), &plan, next);
            let dev = self.sink.device().expect("checked above");
            if dev.producer.push(out) < out.len() {
                // Cannot happen while the device consumes: the fill was under
                // target. Counted, never blocked on.
                self.overruns += 1;
                break;
            }
            rendered += 1;
            self.publish(plan.base_sample.max(0) as u64 / block);
        }
        rendered
    }

    /// Count what the device reported since the last cycle: underruns (short
    /// callbacks and overloads, §8.10), the presented skew (§8.9), and loss.
    fn collect_device_events(&mut self) {
        let Some(dev) = self.sink.device() else {
            return;
        };
        let marks = dev.marks.clone();
        let name = dev.info.name.clone();
        let short = marks.short_callbacks.load(Ordering::Relaxed);
        let xruns = marks.xruns.load(Ordering::Relaxed);
        let new_short = short - self.seen_short;
        let new_xruns = xruns - self.seen_xruns;
        self.seen_short = short;
        self.seen_xruns = xruns;
        let now = Instant::now();
        if new_short + new_xruns > 0 {
            for _ in 0..new_short + new_xruns {
                self.graph.note_underrun();
            }
            let episode = self
                .last_underrun
                .is_none_or(|t| now.duration_since(t) > EPISODE_GAP);
            if episode {
                self.episodes += 1;
                tracing::warn!(
                    device = %name,
                    short_callbacks = new_short,
                    overloads = new_xruns,
                    total = self.graph.underruns(),
                    "audio underrun episode begins (SPEC §8.10)"
                );
            }
            self.last_underrun = Some(now);
        }
        self.device_skew_ms = marks
            .latest()
            .and_then(|m| self.feeder.presented_skew_ms(m));
        // Straight to the tick: a cycle that renders nothing (the ring at
        // target) still reports what the device did.
        self.state
            .audio_underruns_total
            .store(self.graph.underruns(), Ordering::SeqCst);
        if let Some(ms) = self.device_skew_ms {
            self.state
                .audio_drift_ms_bits
                .store(ms.to_bits(), Ordering::SeqCst);
        }
        let callbacks = marks.callbacks.load(Ordering::Relaxed);
        if callbacks != self.seen_callbacks {
            self.seen_callbacks = callbacks;
            self.last_callback_seen = now;
        }
        let silent = now.duration_since(self.last_callback_seen) > DEVICE_SILENT_LIMIT;
        if marks.lost.load(Ordering::Relaxed) || silent {
            let reason = if silent {
                format!("the device stopped calling back for over {DEVICE_SILENT_LIMIT:?}")
            } else {
                "the device reported itself lost".to_string()
            };
            self.fall_back(nbe_protocol::AudioDeviceLine::lost(&name, &reason));
        }
    }

    /// Lose the device: silence from here on, on the null sink's cadence, so
    /// the graph, the taps and the meters keep running (SPEC §8.10: never
    /// block the render loop), and start reopening it with backoff (U5).
    fn fall_back(&mut self, line: nbe_protocol::AudioDeviceLine) {
        tracing::error!(
            reason = line.reason.as_deref().unwrap_or(""),
            reopening = self.opener.is_some(),
            "audio device lost (E_AUDIO): program audio continues silent"
        );
        *self.state.audio_device.locked() = line;
        let block = self.block_frames();
        self.sink = Box::new(NullSink::new(block));
        self.device_skew_ms = None;
        self.start_reopen();
    }

    /// Whether this driver is feeding a device.
    pub fn is_device(&mut self) -> bool {
        self.sink.device().is_some()
    }

    /// Publish the v0.3.3 telemetry fields (SPEC §10.1).
    ///
    /// Peaks are **windowed to the telemetry interval, not to the audio
    /// block**. This wrote the block's peaks and reset, every ~33 ms, while
    /// telemetry sampled once per second: each tick therefore reported one
    /// block — about 3% of the interval it claimed to cover — and a 0.4 s
    /// soundboard stab was a coin toss (rehearsal step 6, red in 4 of 6 runs).
    /// An operator saw a strobe, not a level.
    ///
    /// The decision, written down: **peak-hold across the telemetry interval.**
    /// Each block max-merges into the published map; the tick builder takes the
    /// accumulated peak and clears it, so every tick reports the loudest moment
    /// of the interval it covers. Not a decay envelope — a decay needs a time
    /// constant nobody has specified, and hold-and-clear needs none while
    /// answering the question an operator actually asks ("did it peak?").
    fn publish(&mut self, master_frame: u64) {
        self.state
            .audio_underruns_total
            .store(self.graph.underruns(), Ordering::SeqCst);
        // §8.9's drift: the device's presented skew when a device is open
        // (R27); with the null sink, the render cadence's slip, as before.
        let drift = match self.device_skew_ms {
            Some(ms) => ms,
            None if self.sink.device().is_some() => 0.0,
            None => self.graph.drift_ms(master_frame),
        };
        self.state
            .audio_drift_ms_bits
            .store(drift.to_bits(), Ordering::SeqCst);
        // The block's own peaks, read once: the crossing check wants THIS
        // block (render cadence, B1), the telemetry window wants them merged.
        let mut block_peaks = self.graph.bus_peaks();
        // v0.4.46 row 45: and each page's, as loud as viewers have it from it.
        for (id, peak) in self.state.live.page_peaks() {
            let level = f64::from(crate::audio::linear_to_db(peak));
            block_peaks.insert(crate::live::browser_source_id(&id), level);
        }
        self.detect_crossings(&block_peaks, master_frame);
        // U7's meter: the program's loudness now, and its true peak merged
        // by max until the tick takes it.
        *self.state.program_loudness.locked() = self.graph.program_loudness();
        {
            let tp = self.graph.take_program_true_peak_dbtp();
            let mut slot = self.state.program_true_peak.locked();
            slot.0 = Some(slot.0.map_or(tp, |p| p.max(tp)));
        }
        {
            let al = self.graph.auto_level();
            let mut line = self.state.audio_auto_level.locked();
            line.enabled = al.enabled();
            line.target_lufs = al.target_lufs();
            line.gain_db = al.gain_db();
        }
        {
            let (depth, now) = self.graph.under_voice_db();
            *self.state.audio_under_voice.locked() = nbe_protocol::UnderVoiceLine {
                depth_db: f64::from(depth),
                now_db: f64::from(now),
            };
        }
        {
            // The audio thread never waits for this lock (the operator's
            // order of 2026-12-07): when the tick holds it, the block's
            // reduction is carried, merged by max, and published with the
            // next block that gets the lock. Nothing is lost.
            let gr = self.graph.take_compressor_reduction_db();
            let carried = self.unpublished_gr_db.map_or(gr, |p| p.max(gr));
            match self.state.compressor_reduction.try_lock() {
                Ok(mut slot) => {
                    slot.0 = Some(slot.0.map_or(carried, |p| p.max(carried)));
                    self.unpublished_gr_db = None;
                }
                Err(std::sync::TryLockError::WouldBlock) => {
                    self.unpublished_gr_db = Some(carried);
                    self.gr_publish_skips += 1;
                }
                Err(std::sync::TryLockError::Poisoned(p)) => {
                    let mut slot = p.into_inner();
                    slot.0 = Some(slot.0.map_or(carried, |p| p.max(carried)));
                    self.unpublished_gr_db = None;
                }
            }
        }
        // Step 6's voice line (a draft, the user's ruling of 2026-11-20
        // 19:55): one line per soundboard voice that ended in this block,
        // written here, after the render, never inside it.
        let unrecorded = self.graph.take_ended_voices(|v| {
            tracing::info!(
                playback_id = v.playback_id,
                asset = %v.asset_id,
                frames_rendered = v.frames_rendered,
                frames_total = v.frames_total,
                peak_dbfs = v.peak_dbfs,
                peak_sample = v.peak_sample,
                sfx_bus_at_peak_dbfs = v.bus_at_peak_dbfs,
                reason = v.reason.as_str(),
                "soundboard voice ended"
            );
        });
        if unrecorded > 0 {
            tracing::warn!(
                unrecorded,
                "soundboard voices ended past the voice line's room; not logged"
            );
        }
        // The board's "sound playing" state (2026-12-04): republished at once
        // when a voice starts or ends, and on the meter window's boundary for
        // the elapsed time.
        let window_ends = self.window_blocks + 1 >= self.blocks_per_window;
        {
            let mut voices = self.state.soundboard_voices.locked();
            if window_ends || !self.graph.voices_match(&voices) {
                *voices = self.graph.voice_lines();
            }
        }
        self.hand_levels(&block_peaks);
        for (bus, peak) in block_peaks {
            let slot = self.window_peaks.entry(bus).or_insert(f64::NEG_INFINITY);
            if peak > *slot {
                *slot = peak;
            }
        }
        self.graph.reset_meters();

        // Roll the window over on its own boundary. The published map stays a
        // plain snapshot — no reader has to clear it to make the next one
        // correct, so `bus_peaks` can have more than one consumer.
        self.window_blocks += 1;
        if self.window_blocks >= self.blocks_per_window {
            let window = std::mem::take(&mut self.window_peaks);
            // Held for the tick until it reads it, merged with any other
            // window that closes first (`EngineState::bus_peaks_unread`).
            {
                let mut unread = self.state.bus_peaks_unread.locked();
                for (bus, peak) in &window {
                    let slot = unread.entry(bus.clone()).or_insert(f64::NEG_INFINITY);
                    if *peak > *slot {
                        *slot = *peak;
                    }
                }
            }
            *self.state.bus_peaks.locked() = window;
            self.window_blocks = 0;
        }
    }

    /// B1 (SPEC v0.4.7 candidate): compare this block's peak on each watched
    /// bus with its threshold, and report a crossing the moment it happens —
    /// on the block, which is one house frame, so the control plane hears of
    /// it within the frame AC-25 #1 allows rather than on the next 1 Hz tick.
    ///
    /// `rising` fires on below → at-or-above; `falling` on at-or-above →
    /// below. No hysteresis: a level hovering on a threshold crosses on every
    /// block it changes side, and the evaluator's once-per-frame limiter
    /// (§13.3 #3) is what bounds the firing, not a band invented here.
    fn detect_crossings(&mut self, block_peaks: &BTreeMap<String, f64>, master_frame: u64) {
        let current = self.state.audio_level_watches.locked().clone();
        if !Arc::ptr_eq(&current, &self.watches) {
            self.above = vec![false; current.len()];
            self.watches = current;
        }
        // One stamp per block: every crossing on it was computed now.
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64() * 1000.0)
            .unwrap_or(0.0);
        for (i, w) in self.watches.iter().enumerate() {
            let level = block_peaks
                .get(&w.bus)
                .copied()
                .unwrap_or(LEVEL_FLOOR_DBFS)
                .max(LEVEL_FLOOR_DBFS);
            let now_above = level >= w.threshold_dbfs;
            let was_above = std::mem::replace(&mut self.above[i], now_above);
            let crossed = match w.direction {
                CrossingDirection::Rising => !was_above && now_above,
                CrossingDirection::Falling => was_above && !now_above,
            };
            if !crossed {
                continue;
            }
            self.crossings += 1;
            if let Some(q) = &self.events {
                q.push(EngineFrame::AudioLevelCrossing {
                    v: nbe_protocol::PROTOCOL_VERSION.to_string(),
                    ts,
                    bus: w.bus.clone(),
                    threshold_dbfs: w.threshold_dbfs,
                    direction: match w.direction {
                        CrossingDirection::Rising => nbe_protocol::CrossingDirection::Rising,
                        CrossingDirection::Falling => nbe_protocol::CrossingDirection::Falling,
                    },
                    level_dbfs: level,
                    master_frame,
                });
            }
        }
    }

    /// This block's peaks, merged by max into what the next `audioLevels`
    /// frame carries (v0.4.46 row 26). The audio thread never waits for the
    /// slot (the operator's order of 2026-12-07): while the channel holds it
    /// the peaks are carried to the next block, and none is lost.
    fn hand_levels(&mut self, block: &BTreeMap<String, f64>) {
        fn merge(into: &mut BTreeMap<String, f64>, from: &BTreeMap<String, f64>) {
            for (bus, peak) in from {
                match into.get_mut(bus) {
                    Some(slot) => *slot = slot.max(*peak),
                    None => {
                        into.insert(bus.clone(), *peak);
                    }
                }
            }
        }
        match self.state.levels_unread.try_lock() {
            Ok(mut slot) => {
                merge(&mut slot, block);
                merge(&mut slot, &self.unhanded_levels);
                self.unhanded_levels.clear();
            }
            Err(_) => merge(&mut self.unhanded_levels, block),
        }
    }

    /// How many blocks of `block_frames` samples span `window`.
    fn blocks_per(block_frames: usize, window: Duration) -> u32 {
        let block = block_frames as f64 / SAMPLE_RATE as f64;
        ((window.as_secs_f64() / block).round() as u32).max(1)
    }

    /// Test seam: shorten the meter window so a boundary is reachable in a
    /// handful of blocks instead of a second of them.
    pub fn set_meter_window(&mut self, window: Duration) {
        self.blocks_per_window = Self::blocks_per(self.block.len() / CHANNELS, window);
        self.window_blocks = 0;
        self.window_peaks.clear();
    }

    /// The wall-clock duration one block represents.
    pub fn block_duration(&self) -> Duration {
        Duration::from_secs_f64((self.block.len() / CHANNELS) as f64 / SAMPLE_RATE as f64)
    }

    pub fn block_frames(&self) -> usize {
        self.block.len() / CHANNELS
    }
}

/// Build the driver the engine runs and spawn it on its own task.
///
/// This exists so the production wiring is one named call rather than eight
/// lines inside `main`: deleting the spawn from `main` used to leave the whole
/// suite green, because nothing can observe `main()`. `spawn` is covered by a
/// test that watches it drain and publish, and `main`'s call to it by a source
/// assertion in `tests/prompt06.rs`.
///
/// The sink is the null sink: device glue is the recorded deferral in
/// `agents/prompts/06-audio-graph.md`. Everything above the sink is real.
/// A running audio thread, and the means to stop it.
///
/// A handle that could not stop the thread would leak one per caller — fine for
/// the engine binary, which runs until the process ends, and not fine for
/// anything else.
pub struct AudioThread {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    handle: std::thread::JoinHandle<()>,
}

impl AudioThread {
    /// Signal the loop to finish its block and return, then join it.
    pub fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.handle.join();
    }
}

pub fn spawn(state: SharedEngineState, house_rate: u32) -> AudioThread {
    spawn_driver(state, house_rate, None, SinkChoice::Null)
}

/// [`spawn`], with `audioLevelCrossing` frames going to the render channel's
/// outbound queue (B1), on the sink `choice` names. What the engine binary
/// runs, with `NBE_AUDIO_SINK`'s choice (D7).
pub fn spawn_with_events(
    state: SharedEngineState,
    house_rate: u32,
    outgoing: SharedOutgoing,
    choice: SinkChoice,
) -> AudioThread {
    spawn_driver(state, house_rate, Some(outgoing), choice)
}

/// Open the sink `choice` names and publish the tick's device line. A device
/// that does not open falls back to silence with its reason on the line: the
/// control plane alerts on it, and nothing refuses (D6).
pub fn open_sink(
    choice: &SinkChoice,
    block_frames: usize,
    state: &crate::state::EngineState,
) -> Box<dyn AudioSink> {
    let null = || -> Box<dyn AudioSink> { Box::new(NullSink::new(block_frames)) };
    let (sink, line) = match choice {
        SinkChoice::Null => (
            null(),
            nbe_protocol::AudioDeviceLine::null("NBE_AUDIO_SINK=null"),
        ),
        SinkChoice::Unknown(v) => (
            null(),
            nbe_protocol::AudioDeviceLine::absent(&format!(
                "NBE_AUDIO_SINK={v:?} is neither \"device\" nor \"null\""
            )),
        ),
        SinkChoice::Device => open_device(block_frames),
    };
    if line.state != "open" {
        tracing::warn!(
            state = %line.state,
            reason = line.reason.as_deref().unwrap_or(""),
            "audio runs silent: no output device carries program audio"
        );
    }
    *state.audio_device.locked() = line;
    sink
}

#[cfg(target_os = "macos")]
fn open_device(block_frames: usize) -> (Box<dyn AudioSink>, nbe_protocol::AudioDeviceLine) {
    use crate::audio_device::{DeviceChoice, DeviceSink};
    match DeviceSink::open(&DeviceChoice::Default, block_frames) {
        Ok(sink) => {
            let line = nbe_protocol::AudioDeviceLine::open(&sink.info().name, sink.info().rate_hz);
            (Box::new(sink), line)
        }
        Err(e) => {
            tracing::error!(error = %e, "audio device did not open (E_AUDIO)");
            (
                Box::new(NullSink::new(block_frames)),
                nbe_protocol::AudioDeviceLine::absent(&e.to_string()),
            )
        }
    }
}

/// The engine's reopen (U5): the default output device, as at start, without
/// the start's error line (the reopen thread logs its own).
#[cfg(target_os = "macos")]
pub fn try_open_device(block_frames: usize) -> Result<Box<dyn AudioSink>, String> {
    use crate::audio_device::{DeviceChoice, DeviceSink};
    DeviceSink::open(&DeviceChoice::Default, block_frames)
        .map(|sink| Box::new(sink) as Box<dyn AudioSink>)
        .map_err(|e| e.to_string())
}

#[cfg(not(target_os = "macos"))]
pub fn try_open_device(_block_frames: usize) -> Result<Box<dyn AudioSink>, String> {
    Err("no device sink on this platform (D7)".into())
}

#[cfg(not(target_os = "macos"))]
fn open_device(block_frames: usize) -> (Box<dyn AudioSink>, nbe_protocol::AudioDeviceLine) {
    (
        Box::new(NullSink::new(block_frames)),
        nbe_protocol::AudioDeviceLine::absent("no device sink on this platform (D7)"),
    )
}

fn spawn_driver(
    state: SharedEngineState,
    house_rate: u32,
    outgoing: Option<SharedOutgoing>,
    choice: SinkChoice,
) -> AudioThread {
    let block_frames = SAMPLE_RATE as usize / house_rate.max(1) as usize;
    // A DEDICATED OS THREAD, not a task on the shared runtime.
    //
    // This was `tokio::spawn`, which put the audio cadence on the same worker
    // pool as the wgpu render loop and the directive handler. A block is 33 ms;
    // when the render loop spun up at `show.start` the audio task's wakeup
    // slipped past its deadline and §8.10 counted it — finding R4, an underrun
    // on the happy path, reproduced at exactly the moment the clock started and
    // never before it. Measured on the reference machine: underruns 0 through
    // the entire load, then 2 in the tick the first video frames appeared.
    //
    // §8.10's table is explicit that a missed callback deadline IS an underrun,
    // so the counter was right and the scheduling was wrong. Audio cadence is
    // not cooperative work: it cannot yield to a frame and must not wait behind
    // one. `cycle` is synchronous, so this loop needs no executor at all.
    //
    // The sink opens ON this thread: a device's stream is created where it is
    // driven, and closed where it is dropped, so the rate restore (D1 a) runs
    // on this thread when the loop returns.
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = stop.clone();
    let handle = std::thread::Builder::new()
        .name("nbe-audio".into())
        .spawn(move || {
            let sink = open_sink(&choice, block_frames, &state);
            let mut driver = AudioDriver::new(state.clone(), sink, house_rate);
            // A device engine reopens a lost device (U5); a null or unknown
            // sink was chosen, so there is nothing to reopen.
            if choice == SinkChoice::Device {
                driver = driver.with_reopen(Box::new(try_open_device));
            }
            if let Some(q) = outgoing {
                driver = driver.with_events(q);
            }
            run_blocking(driver, state, &flag)
        })
        .expect("the audio thread must start");
    AudioThread { stop, handle }
}

/// The clock the cadence loop reads and the waits it takes: the wall clock in
/// the engine ([`WallPace`]), a scripted one in the guard
/// (tests/null_sink_catch_up.rs), which injects a late wake without a timer.
pub trait Pace {
    fn now(&mut self) -> std::time::Instant;
    fn sleep(&mut self, d: Duration);
}

/// The wall clock and the thread's own sleep.
pub struct WallPace;

impl Pace for WallPace {
    fn now(&mut self) -> std::time::Instant {
        std::time::Instant::now()
    }

    fn sleep(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// The cadence loop, on its own thread.
///
/// Identical timing to [`run`], which the tests drive; the only difference is
/// which scheduler decides when it wakes.
pub fn run_blocking(
    driver: AudioDriver,
    state: SharedEngineState,
    stop: &std::sync::atomic::AtomicBool,
) {
    run_blocking_paced(driver, state, stop, &mut WallPace);
}

/// [`run_blocking`] on a given [`Pace`].
pub fn run_blocking_paced(
    mut driver: AudioDriver,
    state: SharedEngineState,
    stop: &std::sync::atomic::AtomicBool,
    pace: &mut impl Pace,
) {
    let block = driver.block_duration();
    let mut next = pace.now();
    let mut logged_first = false;
    while !stop.load(Ordering::SeqCst) {
        if driver.is_device() {
            // Device mode (D2): the ring sets the pace, so production follows
            // the device's clock and the slip holds it to the master's. A late
            // wake-up here is absorbed by the ring's fill; only the callback
            // finding the ring short is an underrun.
            driver.cycle_device();
            if !logged_first {
                logged_first = true;
                tracing::info!(
                    rendered_samples = driver.graph.rendered_samples(),
                    "audio driver cycling (device)"
                );
            }
            pace.sleep(DEVICE_POLL);
            // If the device is lost, the null cadence resumes from now.
            next = pace.now();
            continue;
        }
        // A lost device reopened (U5): back to device mode on the next turn.
        if driver.poll_reopen() {
            continue;
        }
        let now = pace.now();
        if next > now {
            pace.sleep(next - now);
        }
        render_due(&mut driver, &state, &mut next, block, pace.now());
        if !logged_first {
            logged_first = true;
            tracing::info!(
                rendered_samples = driver.graph.rendered_samples(),
                "audio driver cycling"
            );
        }
    }
}

/// Render every block due at `now`, oldest first, each at the master frame
/// due at its own deadline, and advance `next` past them.
///
/// The cadence used to resynchronize on a late wake (`next = now + block`):
/// the blocks it missed were never rendered, so the record and stream taps,
/// which carry what renders, lost that much audio time with no line. CI's
/// dress telemetry read the null sink rendering 27-47% of wall time on every
/// run (the user's rulings of 2026-11-02, late, and 2026-11-03). A late wake
/// still counts one underrun (SPEC §8.10: a missed deadline is one), as
/// before. Past [`MAX_CATCH_UP_BLOCKS`] the rest of the gap is silence for
/// the taps, logged, and the schedule keeps its phase (the user's ruling of
/// 2026-11-04, item 4).
///
/// `now` is the caller's reading, so what renders is a function of the two
/// instants alone: the guard injects a late wake without a timer.
pub fn render_due(
    driver: &mut AudioDriver,
    state: &crate::state::EngineState,
    next: &mut std::time::Instant,
    block: Duration,
    now: std::time::Instant,
) {
    let due = blocks_due(*next, now, block);
    let rendered = due.min(MAX_CATCH_UP_BLOCKS + 1);
    for _ in 0..rendered {
        // Signed: a block due before the clock started (the driver behind the
        // wall clock at a `show.start`) is rendered before the show, at its
        // own negative frame. Read with a saturating subtraction it was frame
        // 0, every such block: frame 0's audio repeated, and every record
        // take started then placed late by the repeats (#187's CI run,
        // step 12b: 194 of 194 blocks).
        driver.cycle_signed(state.master_frame_signed_at(*next).unwrap_or(0));
        *next += block;
    }
    if due > 1 {
        driver.graph.note_underrun();
    }
    if due > rendered {
        let silent = due - rendered;
        for _ in 0..silent {
            driver.silence();
        }
        *next += block * silent;
        tracing::warn!(
            silence_ms = (block * silent).as_secs_f64() * 1e3,
            caught_up = rendered - 1,
            "null sink woke past its catch-up cap: the rest of the gap is silence"
        );
    }
}

/// The blocks due at `now` on a schedule whose next deadline is `next`: the
/// one at `next`, and every later deadline already behind `now`. A wake on a
/// deadline exactly leaves that deadline to the next pass, as the loop always
/// has.
fn blocks_due(next: std::time::Instant, now: std::time::Instant, block: Duration) -> u32 {
    let late = now.saturating_duration_since(next).as_nanos();
    let due = late.div_ceil(block.as_nanos().max(1)).max(1);
    u32::try_from(due).unwrap_or(u32::MAX)
}

/// Run the driver until the process ends.
///
/// Cadence comes from the master clock: each cycle covers one block, and the
/// loop sleeps until that block's worth of wall time has passed. While the
/// clock is STOPPED the graph still renders — silence has to be produced too,
/// and a sink that stops being fed is a sink that underruns.
pub async fn run(mut driver: AudioDriver, state: SharedEngineState) {
    let block = driver.block_duration();
    // tokio's clock: the wall clock, unless a test pauses it (the guard drives
    // this loop on a paused runtime and injects a late wake with `advance`).
    let mut next = tokio::time::Instant::now().into_std();
    let mut logged_first = false;
    loop {
        let now = tokio::time::Instant::now().into_std();
        if next > now {
            tokio::time::sleep(next - now).await;
        } else {
            // Behind, so no sleep, but still give the runtime back: with a
            // sink slower than real time the loop never catches up, and on a
            // current-thread runtime nothing else would ever run again.
            tokio::task::yield_now().await;
        }
        // Fell behind: render the missed blocks rather than skip them, and
        // count the gap.
        render_due(
            &mut driver,
            &state,
            &mut next,
            block,
            tokio::time::Instant::now().into_std(),
        );

        // An operational breadcrumb, not a gate. Three test gates were built
        // on log lines like this one and all three were defeated by writing
        // the line by hand — see the note in tests/prompt06.rs. The wiring is
        // gated by [RI-1]'s dress rehearsal, which observes telemetry.
        if !logged_first {
            logged_first = true;
            tracing::info!(
                rendered_samples = driver.graph.rendered_samples(),
                "audio driver cycling"
            );
        }
    }
}
