//! Stream session + stream thread (Prompt 10 WU4/WU5, SPEC §9.4, §16.14).
//!
//! Lifecycle owner between the directive path, the render loop and the
//! publisher: `stream.start` opens a [`StreamSession`], `stream.stop` /
//! `show.stop` quiescence closes it BEFORE `apply()` emits the ack (SPEC
//! §5.9.5: the ack is honest only after the effect is real) — the
//! `record.stop` `stop_and_finish` shape, mirrored.
//!
//! ## Shape (PR #30 repair round: the record thread's shape, for the stream)
//!
//! ```text
//! loop:    draw → hand_off_stream_surface (try_send Arc, never waits) ──╮
//!                                                                      ▼
//! thread:  Surface → (its draw done) → encode_pixel_buffer_at (VT, zero-copy) → FLV ─┐
//!          tap.drain() → AacEncoder → FLV ───────────────────────────────────┤
//!                                                                            ▼
//! task:                                          PublisherHandle (RTMP, tokio)
//! ```
//!
//! The render loop's only stream work is one bounded `try_send` of an `Arc`:
//! a full channel is a stream drop (`skipped_stream_frames`), never a wait.
//! PR #30's first version opened the encoder and encoded every frame inline
//! on the render loop — the open measured on the reference machine at
//! 35–40 ms, over the 33.3 ms budget on nearly every `stream.start` — in a
//! codebase whose record path already encoded on its own thread.
//! ~~"and 3.6 ms mean per frame"~~ — that figure is real but
//! throughput-limited (300 unpaced back-to-back encode calls, so VideoToolbox's
//! backpressure blocked each one); at the show's paced rate the call costs
//! 0.05–0.11 ms. Both methods are in `docs/09-measurements.md`, Prompt 10.
//!
//! The stream thread owns the `!Send` handles (the VideoToolbox session and
//! the AudioToolbox AAC converter) as thread-locals, opens them eagerly off
//! both the loop and the directive path, and publishes through the
//! transport's bounded channel.
//!
//! ## Timeline
//!
//! Every media timestamp is media time. Video: the frame's position on the
//! show clock (the master frame the loop drew, relative to the stream's first
//! frame) becomes the encoder's PTS
//! ([`nbe_decode::encode::EncodeSession::encode_pixel_buffer_at`]), and the
//! RTMP timestamp is that PTS in ms — a shed frame leaves a gap rather than
//! pulling the video timeline behind the audio. Audio: retained AAC packets ×
//! 1024 samples at 48 kHz, after the same priming trim the record writer
//! applies. Both timelines start at the stream's first frame / first drained
//! sample, which the audio driver attaches within one audio cycle of
//! `stream.start` — alignment is within a frame, stated rather than measured
//! finer.
//!
//! ## Audio
//!
//! The stream has its own [`AudioTap`] (the record discipline: SPSC ring,
//! lock-free push on the audio thread, drained here). `stream.start`
//! publishes it in `state.stream_tap`; the audio driver attaches it beside
//! the record tap; every stop path clears it.
//!
//! ## Defined behavior
//!
//! * [`set_force_no_chain`] forces the chain-less path exactly as a machine
//!   with no zero-copy chain behaves — the mirror of record's
//!   `set_force_no_encoder`.
//! * [`set_force_close_error`] injects a teardown failure so the
//!   stop-withholds-ack path is testable without a real transport.
//! * A second `stream.start` while `Live` is refused upstream with
//!   `E_FORBIDDEN_STATE` and preserves the live session (§9.1).
//! * An encoder that fails to open on the thread (or the forced-unavailable
//!   seam) leaves the stream audio-only, every video frame counted in
//!   `skipped_stream_frames`; an AAC converter that fails leaves it
//!   video-only. Both are logged loudly; neither ends the stream (the start
//!   probe already answered; a thread-side failure is a degraded stream, not
//!   a refused one).

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nbe_decode::encode::{EncodeSession, EncodedUnit};
use nbe_decode::zerocopy::{SharedSurface, SurfacePool};

use super::places::{Place, Places, StreamPlace, OF_THE_COMMAND};
use super::rtmp::{
    PublisherHandle, PublisherState, AUDIO_BITRATE_BPS, PREVIEW_BITRATE_BPS, VIDEO_BITRATE_BPS,
};
use crate::record::cea608::{self, Captioner};
use crate::record::delay::{DelayLine, Dumped, Kind as DelayKind};
use crate::record::tap_path::Selection;
use crate::record::{encode_after_draw, AudioTap, AwaitDraw, CountSkip, DrawDone, SkipPath};

/// Frames in flight between the loop and the stream thread (the record
/// `RECORD_CHANNEL_BOUND` shape). Beyond it the handoff sheds and counts a
/// stream drop; a deep queue would be stale airtime.
pub const STREAM_CHANNEL_BOUND: usize = 2;

/// Deadlock backstop for the stream thread's exit inside `stop_and_close` —
/// Finding R11's rebound, **by event, not wall**.
///
/// The wait hangs off the thread's exit EVENT: `done` is a oneshot the thread
/// fires as its last act, and `stop_thread` awaits it. A thread that exits at
/// any point inside the backstop passes, however slowly it exits. The wall
/// clock is only a backstop, and its one job is telling a deadlock (the exit
/// never happens) from a slow exit (it happens late). On expiry the error
/// carries the thread's phase and encoder state, so a sighting names where the
/// thread was ([`StreamThreadPhase`]).
///
/// **1005 ms, measured** (R11's exit-path measurement; the user's ruling of
/// 2026-10-11). The formula is max(max × 2, p99 + 1 s) over production's
/// configuration, a `stream.stop` on a running thread: stop → `done` had a p99
/// of ~~5.03 ms~~ 5.025 ms and a max of 6.44 ms (n = 100), so ~~max(12.88,
/// 1005.03) ms~~ max(12.88, 1005.025) ms. A stop that lands while the thread is
/// still opening its encoders waits for the open, because the thread reads
/// `Stop` only inside `run`. The worst such case observed is ~~about 547 ms:
/// cold VideoToolbox opens of 286–540 ms in R11's sightings, plus at most
/// 6.5 ms of exit~~ about 557 ms: cold VideoToolbox opens of 286–540 ms in
/// R11's sightings, about 11 ms more for the rest of the open (the AAC open),
/// and at most 6.44 ms of exit. 1005 ms covers that about 1.8×, on the
/// reference machine. (§2c, 2026-10-12: the figures, recomputed from the raw
/// measurement on PR #41's fresh two-key pass.)
/// Waited in sequence with the transport's `PublisherHandle::stop_timeout()`
/// (800 ms), the total is 1805 ms, inside §16.1's 2 s `show.stop` window with
/// 195 ms of ack-pump headroom. `the_exit_backstop_fits_the_section_16_1_window`
/// pins the value and the sum.
///
/// ~~Sized to §16.1's 2 s `show.stop` window. This plus the transport's
/// `PublisherHandle::stop_timeout()` (800 ms), waited in sequence, is
/// 1900 ms ≤ 2000 ms, beside record's parallel 1.5 s. That leaves 100 ms of
/// ack-pump headroom (record keeps 500) for the slowest *successful* stop, and
/// only a thread that takes over a second to exit ever gets near it; a healthy
/// exit takes milliseconds (measured in the R11 record). No test asserts that
/// latency — it would be the wall-clock bound this constant replaced.
/// `the_exit_backstop_fits_the_section_16_1_window` pins the arithmetic.~~
/// Superseded (§2c, 2026-10-11): that 1100 ms was sized from the window, not
/// measured. It is kept here struck, with its provenance (`bb7d4a2`, Prompt 11
/// WU0).
///
/// ~~`STREAM_THREAD_STOP_TIMEOUT` = 500 ms: "Bounded wait for the stream thread
/// to exit inside `stop_and_close`. The thread drops its encoder on the way out
/// (VideoToolbox invalidation), so this is short-but-not-instant; with the
/// transport's 800 ms it stays inside the §16.1 2 s window beside record's
/// parallel 1.5 s."~~ Superseded (§2c). That 500 ms was a latency assertion on
/// a thread's exit, polled every 5 ms. It expired twice, once at load 27.3 and
/// once at 2.59 under the quiescence ceiling, with the cause unknown both times
/// (`docs/prompt-map-07-13.md`, Finding R11).
pub const STREAM_THREAD_EXIT_BACKSTOP: Duration = Duration::from_millis(1005);

/// How often a draining stream thread looks for payloads come due (v0.4.46
/// row 15): under an audio packet's 21 ms, so the sound keeps its pace.
const DRAIN_POLL: Duration = Duration::from_millis(5);

/// Where the stream thread is in its life — R11's capture. Stored in
/// [`StreamStats::phase`] as the thread moves, read by `stop_thread` when the
/// exit backstop expires, so a sighting says where the thread was instead of
/// only that the wait ran out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum StreamThreadPhase {
    /// Spawned; not yet opening encoders.
    Spawned = 0,
    /// Opening the H.264 and AAC encoders (`StreamThread::open`) — eager, at
    /// spawn, before the thread can read `Stop`.
    OpeningEncoders = 1,
    /// In the run loop: encoding, publishing, polling for `Stop`.
    Running = 2,
    /// Left the run loop; dropping its encoders (VideoToolbox invalidation).
    Exiting = 3,
    /// Everything dropped; about to fire `done`.
    Done = 4,
}

impl StreamThreadPhase {
    /// The capture's token for a phase.
    pub fn as_str(self) -> &'static str {
        match self {
            StreamThreadPhase::Spawned => "spawned",
            StreamThreadPhase::OpeningEncoders => "openingEncoders",
            StreamThreadPhase::Running => "running",
            StreamThreadPhase::Exiting => "exiting",
            StreamThreadPhase::Done => "done",
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => StreamThreadPhase::OpeningEncoders,
            2 => StreamThreadPhase::Running,
            3 => StreamThreadPhase::Exiting,
            4 => StreamThreadPhase::Done,
            _ => StreamThreadPhase::Spawned,
        }
    }
}

/// How long past its time a delayed stream's payload waits for room in the
/// publisher's queue before it is shed, as a stream with no delay sheds at
/// once. A Mac that stalls for a moment finds everything it held come due
/// together, more than the queue takes (`PUBLISH_CHANNEL_BOUND`), all of it
/// still wanted; an uplink too slow for the stream puts the audience at most
/// this much further behind.
const CATCH_UP: Duration = Duration::from_secs(5);

/// The stream tap's ring: one second of 48 kHz stereo. The stream thread
/// drains it at least every [`AUDIO_POLL`]; the ring only fills if the thread
/// stalls, and then a live stream wants the present, not five seconds of the
/// past (record's tap keeps 5 s for a writer that must not lose content).
/// Also the directive-path cost: the ring is allocated in `stream.start`,
/// and a 5 s ring measured 12.6 ms there (debug build).
pub const STREAM_TAP_CAPACITY_SAMPLES: usize = 48_000 * 2;

/// The thread's wake quantum when no video arrives: audio drains at least
/// this often (one AAC packet is 21.3 ms).
const AUDIO_POLL: Duration = Duration::from_millis(10);

/// AAC-LC encoder priming trimmed at the head of the stream, as the record
/// writer trims it (`writer::AAC_PRIMING_TRIM_PACKETS`): the first packets
/// are codec delay, not content.
const AAC_PRIMING_TRIM_PACKETS: u64 = crate::record::writer::AAC_PRIMING_TRIM_PACKETS;

/// Forced-unavailable seam (tests only): when set, [`probe_stream_pool`]
/// reports no chain without touching the GPU.
static FORCE_NO_CHAIN: AtomicBool = AtomicBool::new(false);

/// How long the stream thread stops at its next turn, once, ms. Test seam only.
static THREAD_STALL_MS: AtomicU64 = AtomicU64::new(0);

/// Stop the stream thread once, at its next turn, as a Mac that stops for a
/// moment does. Test seam only.
pub fn set_thread_stall(stall: Duration) {
    THREAD_STALL_MS.store(stall.as_millis() as u64, Ordering::SeqCst);
}

/// Force (or release) the chain-less path. Test seam only.
pub fn set_force_no_chain(force: bool) {
    FORCE_NO_CHAIN.store(force, Ordering::SeqCst);
}

/// The seam state: true while forced chain-less.
pub fn force_no_chain() -> bool {
    FORCE_NO_CHAIN.load(Ordering::SeqCst)
}

/// Forced-teardown-failure seam (tests only): when set, [`StreamSession`]'s
/// close reports [`StreamError::Teardown`] instead of closing.
static FORCE_CLOSE_ERROR: AtomicBool = AtomicBool::new(false);

/// Force (or release) the teardown-failure path. Test seam only.
pub fn set_force_close_error(force: bool) {
    FORCE_CLOSE_ERROR.store(force, Ordering::SeqCst);
}

/// Build the stream's own surface pool, or `None` when this machine has no
/// lawful streaming chain (SPEC §0.1 assumption 24 as rescoped by v0.4.2:
/// recording alone holds the readback allowance, so no chain = no path).
///
/// The probe IS the pool: `stream.start` keeps what it built (the record
/// `record.start` shape) instead of building one to answer a yes/no, dropping
/// it, and letting the render loop build another on its first live frame —
/// which is what PR #30 first did, putting a VRAM allocation on the loop.
/// A `None` device (headless, or the loop has not run) is no chain.
pub fn probe_stream_pool(device: &Option<Arc<wgpu::Device>>) -> Option<SurfacePool> {
    if FORCE_NO_CHAIN.load(Ordering::SeqCst) {
        return None;
    }
    crate::record::stream_zerocopy_pool(device.as_ref()?).ok()
}

/// The Preview publish's pool (v0.4.42 row 6), under the same chain seam.
pub fn probe_preview_pool(device: &Option<Arc<wgpu::Device>>) -> Option<SurfacePool> {
    if FORCE_NO_CHAIN.load(Ordering::SeqCst) {
        return None;
    }
    crate::record::preview_zerocopy_pool(device.as_ref()?).ok()
}

/// Yes/no form of [`probe_stream_pool`] (tests and diagnostics).
pub fn chain_available(device: &Option<Arc<wgpu::Device>>) -> bool {
    probe_stream_pool(device).is_some()
}

/// Opening or closing a stream fails loudly, with stable tokens.
#[derive(Debug, thiserror::Error)]
pub enum StreamError {
    /// No zero-copy chain (seam-forced or genuinely absent): `E_NO_ZEROCOPY`.
    #[error("E_NO_ZEROCOPY: {0}")]
    NoChain(String),
    /// Teardown did not confirm (thread or transport): `E_NETWORK`.
    #[error("E_NETWORK: {0}")]
    Teardown(String),
}

/// What the stream encodes at: geometry, rate, and the §9.4 envelope as the
/// manifest sets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamParams {
    pub width: u32,
    pub height: u32,
    /// The show's frame rate (`show.video.frameRate`, the house rate): the
    /// encoder's timebase and keyframe interval, and the rate the stream's
    /// timestamps advance at.
    pub fps: u32,
    /// What the show asks for; [`Self::video_bps`] is what it gets.
    pub video_bitrate_bps: u32,
    /// The most the places it goes to take (v0.4.46 row 42).
    pub most_video_bps: u32,
    pub audio_bitrate_bps: u32,
    /// No audio track: the AAC converter is never opened and no audio is
    /// published. The Preview publish (v0.4.42 row 6) is a picture only.
    pub video_only: bool,
    /// How far behind the audience is, ms (spec v0.4.46 row 14; 0: live).
    /// Every payload waits this long in the stream's [`DelayLine`] before it
    /// goes to the publisher; the recording is never delayed.
    pub delay_ms: u32,
    /// It carries the show's captions, when the operator has them on (v0.4.46
    /// row 83). The Preview publish does not.
    pub captions: bool,
}

impl StreamParams {
    /// §9.4 defaults at this geometry and rate: 8 Mbps video (inside the
    /// 6–12 Mbps recommendation), 192 kbps AAC.
    pub fn new(width: u32, height: u32, fps: u32) -> Self {
        Self {
            width,
            height,
            fps: fps.max(1),
            video_bitrate_bps: VIDEO_BITRATE_BPS as u32,
            most_video_bps: u32::MAX,
            audio_bitrate_bps: AUDIO_BITRATE_BPS as u32,
            video_only: false,
            delay_ms: 0,
            captions: false,
        }
    }

    /// With the show's captions in its pictures.
    pub fn with_captions(mut self) -> Self {
        self.captions = true;
        self
    }

    /// The audience `delay_ms` behind (at most [`crate::record::delay::MAX_DELAY`]).
    pub fn with_delay_ms(mut self, delay_ms: u32) -> Self {
        self.delay_ms = delay_ms.min(crate::record::delay::MAX_DELAY.as_millis() as u32);
        self
    }

    /// Apply the manifest's `outputs.stream.videoBitrateKbps` /
    /// `audioBitrateKbps` where present (the schema bounds them).
    pub fn with_output(mut self, output: Option<&nbe_core::manifest::StreamOutput>) -> Self {
        if let Some(o) = output {
            if let Some(kbps) = o.video_bitrate_kbps {
                self.video_bitrate_bps = kbps.saturating_mul(1000);
            }
            if let Some(kbps) = o.audio_bitrate_kbps {
                self.audio_bitrate_bps = kbps.saturating_mul(1000);
            }
        }
        self
    }

    /// No more video than `kbps`, the least of what the places it goes to
    /// take (v0.4.46 row 42).
    pub fn with_most_video_kbps(mut self, kbps: Option<u32>) -> Self {
        self.most_video_bps = kbps.map_or(u32::MAX, |k| k.saturating_mul(1000));
        self
    }

    /// What the video is encoded at.
    pub fn video_bps(&self) -> u32 {
        self.video_bitrate_bps.min(self.most_video_bps)
    }

    /// The Preview publish's parameters (v0.4.42 row 6): video only, at a
    /// monitor's bitrate (2.5 Mbps: a picture to watch, not to distribute).
    pub fn preview(width: u32, height: u32, fps: u32) -> Self {
        Self {
            video_bitrate_bps: PREVIEW_BITRATE_BPS,
            audio_bitrate_bps: 0,
            video_only: true,
            ..Self::new(width, height, fps)
        }
    }

    /// Video + audio bits per second: what `streamBufferMs` divides by.
    pub fn envelope_bps(&self) -> u64 {
        self.video_bps() as u64 + self.audio_bitrate_bps as u64
    }
}

/// One unit of stream work from the loop.
#[derive(Debug)]
pub enum StreamMsg {
    /// A surface the compositor drew, loaned without a copy, with the draw
    /// to wait on before the encoder reads it (R35) and the master frame it
    /// was drawn for (the stream's video timeline).
    Surface {
        surface: Arc<SharedSurface>,
        drawn: DrawDone,
        frame: u64,
    },
}

#[derive(Debug)]
enum StreamControl {
    Stop,
    /// DUMP (spec v0.4.46 row 14): drop what the delay holds.
    Dump,
    /// END STREAM on a delayed stream (spec v0.4.46 row 15), and when it was
    /// pressed: encode what is queued, send every held payload when it comes
    /// due, then exit.
    Drain(Instant),
}

/// A boundary on the stream session's teardown path — R11's exit-path
/// measurement (the user's word of 2026-10-10). Thread-side marks are set by
/// the stream thread, the rest by the waiter in `stop_thread` and
/// `stop_and_close`. In path order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum TeardownMark {
    /// Thread: entered `OpeningEncoders`.
    OpenStart,
    /// Thread: the encoders are open (`Running`).
    OpenEnd,
    /// Waiter: `stop_thread` entered (the frame channel drops, `Stop` is
    /// sent, the backstop starts).
    StopRequested,
    /// Thread: the run loop returned (`Exiting`).
    RunReturned,
    /// Thread: the exit-delay test seam is over (equal to `RunReturned` in
    /// production, where the delay is zero).
    ExitDelayEnd,
    /// Thread: the H.264 session is dropped (VideoToolbox invalidation).
    EncoderDropped,
    /// Thread: the AAC converter is dropped (`AudioConverterDispose`).
    AacDropped,
    /// Thread: `Done`, the exit event about to fire.
    DoneSent,
    /// Waiter: the exit event arrived (the backstop did not expire).
    DoneReceived,
    /// Waiter: the thread is joined.
    Joined,
    /// Waiter: the transport confirmed its shutdown, or timed out.
    TransportClosed,
}

impl TeardownMark {
    pub const ALL: [TeardownMark; 11] = [
        TeardownMark::OpenStart,
        TeardownMark::OpenEnd,
        TeardownMark::StopRequested,
        TeardownMark::RunReturned,
        TeardownMark::ExitDelayEnd,
        TeardownMark::EncoderDropped,
        TeardownMark::AacDropped,
        TeardownMark::DoneSent,
        TeardownMark::DoneReceived,
        TeardownMark::Joined,
        TeardownMark::TransportClosed,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            TeardownMark::OpenStart => "openStart",
            TeardownMark::OpenEnd => "openEnd",
            TeardownMark::StopRequested => "stopRequested",
            TeardownMark::RunReturned => "runReturned",
            TeardownMark::ExitDelayEnd => "exitDelayEnd",
            TeardownMark::EncoderDropped => "encoderDropped",
            TeardownMark::AacDropped => "aacDropped",
            TeardownMark::DoneSent => "doneSent",
            TeardownMark::DoneReceived => "doneReceived",
            TeardownMark::Joined => "joined",
            TeardownMark::TransportClosed => "transportClosed",
        }
    }
}

/// When each [`TeardownMark`] was reached, in µs since the session opened.
///
/// Permanent rather than test-only, so that a sighting in a real show
/// carries the whole teardown, not only the phase it stopped in. The cost is
/// one `Instant::now()` and one atomic store per mark, eleven per stream
/// session, and one `info` line per stream stop. No sleeps, no locks, no
/// awaits, and the path's order is unchanged.
#[derive(Debug)]
pub struct TeardownTimeline {
    epoch: Instant,
    /// µs since `epoch`, plus one; 0 means not reached.
    marks: [AtomicU64; 11],
}

impl Default for TeardownTimeline {
    fn default() -> Self {
        Self {
            epoch: Instant::now(),
            marks: Default::default(),
        }
    }
}

impl TeardownTimeline {
    fn mark(&self, m: TeardownMark) {
        let us = self.epoch.elapsed().as_micros() as u64;
        self.marks[m as usize].store(us + 1, Ordering::SeqCst);
    }

    /// When `m` was reached, in µs since the session opened.
    pub fn at_us(&self, m: TeardownMark) -> Option<u64> {
        match self.marks[m as usize].load(Ordering::SeqCst) {
            0 => None,
            v => Some(v - 1),
        }
    }

    /// Every mark reached, relative to the stop request, as one line:
    /// `openStart=-412.3ms … transportClosed=+803.0ms` (a mark before the stop
    /// is negative). Marks not reached are left out. With no stop yet, the
    /// marks are relative to the session's open.
    pub fn summary(&self) -> String {
        let origin = self.at_us(TeardownMark::StopRequested).unwrap_or(0) as i64;
        TeardownMark::ALL
            .iter()
            .filter_map(|&m| {
                self.at_us(m).map(|us| {
                    let rel = us as i64 - origin;
                    format!("{}={:+.1}ms", m.as_str(), rel as f64 / 1000.0)
                })
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// What the stream thread has done — observable to tests and measurements,
/// never on the wire.
#[derive(Debug, Default)]
pub struct StreamStats {
    /// The thread's [`StreamThreadPhase`], as a `u8` (R11's capture).
    pub phase: AtomicU8,
    /// The encoder opened on the thread (eagerly, at spawn).
    pub encoder_ready: AtomicBool,
    /// Time the encoder open took on the thread, µs (off the loop and off
    /// the directive path by construction).
    pub encoder_open_us: AtomicU64,
    /// The AAC converter opened and the audio sequence header was queued.
    pub aac_ready: AtomicBool,
    /// The bitrate the AAC converter reports it is using (read back from
    /// AudioToolbox, not echoed from the request): proof the manifest's
    /// `audioBitrateKbps` reached the codec.
    pub aac_bit_rate: AtomicU64,
    /// What the video encoder was last told to make, bits per second.
    pub video_bps: AtomicU64,
    pub video_frames_encoded: AtomicU64,
    /// Total encode-call time on the thread, µs.
    pub encode_us_total: AtomicU64,
    pub video_units_published: AtomicU64,
    pub audio_packets_published: AtomicU64,
    /// The delay this stream runs at, ms (its params', set at open).
    pub delay_ms: AtomicU64,
    /// DUMPs taken (spec v0.4.46 row 14).
    pub dumps: AtomicU64,
    /// Video units a dump dropped, held or made before the next keyframe.
    pub dumped_video_units: AtomicU64,
    /// Audio packets a dump replaced with silence.
    pub silenced_audio_packets: AtomicU64,
    /// The stream's base frame plus one, 0 until its first video frame: the
    /// master frame its video PTS count from (PTS 0). The live caption
    /// sidecar is timed from it (SPEC §10.6, v0.4.42 row 3); see
    /// [`StreamStats::base_frame`].
    base_frame_plus_one: AtomicU64,
    /// The teardown path's boundaries (R11's exit-path measurement).
    pub teardown: TeardownTimeline,
}

impl StreamStats {
    /// The thread's current phase (R11's capture).
    pub fn phase(&self) -> StreamThreadPhase {
        StreamThreadPhase::from_u8(self.phase.load(Ordering::SeqCst))
    }

    fn set_phase(&self, phase: StreamThreadPhase) {
        self.phase.store(phase as u8, Ordering::SeqCst);
    }

    /// The master frame the stream's video PTS count from (its first video
    /// frame), once it has one.
    pub fn base_frame(&self) -> Option<u64> {
        self.base_frame_plus_one
            .load(Ordering::SeqCst)
            .checked_sub(1)
    }

    /// The capture R11's resolution condition demands, as one line: where the
    /// thread was and how far its encoders got.
    pub fn capture(&self) -> String {
        format!(
            "phase={}, encoder_ready={}, encoder_open_us={}, aac_ready={}, teardown: {}",
            self.phase().as_str(),
            self.encoder_ready.load(Ordering::SeqCst),
            self.encoder_open_us.load(Ordering::SeqCst),
            self.aac_ready.load(Ordering::SeqCst),
            self.teardown.summary(),
        )
    }
}

/// A live stream: the publish targets, the selection, the publishers, and the
/// stream thread's endpoints. Deliberately `Send` so engine state can hold
/// it; the `!Send` half lives on the stream thread.
pub struct StreamSession {
    endpoint: String,
    selection: Selection,
    params: StreamParams,
    closed: bool,
    /// The RTMP publishers, one for each place: spawned at open (background
    /// dial, never blocking the directive path). Shared with the stream
    /// thread, which feeds them. `None` when there is no runtime (sync unit
    /// tests) or no endpoint is an RTMP publish target.
    places: Option<Arc<Places>>,
    /// The first of them, as opened.
    first: Option<Arc<Place>>,
    tap: Arc<AudioTap>,
    frame_tx: Option<SyncSender<StreamMsg>>,
    control_tx: Option<Sender<StreamControl>>,
    /// Fired by the thread as its last act: the exit EVENT `stop_thread`
    /// awaits (R11's rebound). A oneshot, so the wait wakes on the event
    /// rather than polling for it.
    done_rx: Option<tokio::sync::oneshot::Receiver<()>>,
    handle: Option<std::thread::JoinHandle<()>>,
    /// The stream's own surfaces (stream-only frames). Lives and dies with
    /// the session, like the record take's pool — so no teardown path can
    /// forget it.
    surface_pool: Option<Arc<SurfacePool>>,
    stats: Arc<StreamStats>,
}

impl StreamSession {
    /// Open a session on `endpoint`: spawns the publisher (it dials in the
    /// background) and, when there is a publisher to feed, the stream thread
    /// (which opens its encoders on itself). Nothing here waits.
    pub fn open(
        endpoint: impl Into<String>,
        selection: Selection,
        params: StreamParams,
        skipped: Arc<dyn CountSkip>,
    ) -> Self {
        Self::open_inner(alone(endpoint), selection, params, skipped, Duration::ZERO)
    }

    /// [`Self::open`] on several places at once (v0.4.46 row 42).
    pub fn open_places(
        places: Vec<StreamPlace>,
        selection: Selection,
        params: StreamParams,
        skipped: Arc<dyn CountSkip>,
    ) -> Self {
        Self::open_inner(places, selection, params, skipped, Duration::ZERO)
    }

    /// [`Self::open`] with a thread that lingers `exit_delay` in its exit path
    /// (phase `Exiting`) before firing `done` — the slow-exit and hung-exit
    /// seam R11's rebound is tested with. Per session, never global, so a
    /// parallel test's stream thread is untouched.
    #[cfg(test)]
    pub(crate) fn open_with_exit_delay(
        endpoint: impl Into<String>,
        selection: Selection,
        params: StreamParams,
        skipped: Arc<dyn CountSkip>,
        exit_delay: Duration,
    ) -> Self {
        Self::open_inner(alone(endpoint), selection, params, skipped, exit_delay)
    }

    fn open_inner(
        places: Vec<StreamPlace>,
        selection: Selection,
        params: StreamParams,
        skipped: Arc<dyn CountSkip>,
        exit_delay: Duration,
    ) -> Self {
        let endpoint = places.first().map(|p| p.url.clone()).unwrap_or_default();
        let places = Places::open(&places, params.envelope_bps());
        let tap = Arc::new(AudioTap::with_capacity(STREAM_TAP_CAPACITY_SAMPLES));
        let stats = Arc::new(StreamStats::default());
        stats
            .delay_ms
            .store(params.delay_ms as u64, Ordering::SeqCst);
        let mut session = Self {
            endpoint,
            selection,
            params,
            closed: false,
            first: places.as_ref().map(|p| p.now()[0].clone()),
            places,
            tap,
            frame_tx: None,
            control_tx: None,
            done_rx: None,
            handle: None,
            surface_pool: None,
            stats,
        };
        if let Some(places) = session.places.clone() {
            let (frame_tx, frame_rx) = std::sync::mpsc::sync_channel(STREAM_CHANNEL_BOUND);
            let (control_tx, control_rx) = std::sync::mpsc::channel();
            let (done_tx, done_rx) = tokio::sync::oneshot::channel();
            let args = StreamThreadArgs {
                params,
                places,
                tap: session.tap.clone(),
                frame_rx,
                control_rx,
                done_tx,
                skipped,
                stats: session.stats.clone(),
                exit_delay,
            };
            let handle = std::thread::Builder::new()
                .name("nbe-stream".into())
                .spawn(move || run_stream_thread(args))
                .expect("the stream thread must start");
            session.frame_tx = Some(frame_tx);
            session.control_tx = Some(control_tx);
            session.done_rx = Some(done_rx);
            session.handle = Some(handle);
        }
        session
    }

    /// DUMP (spec v0.4.46 row 14): the stream thread drops what its delay
    /// holds. False with no delay (nothing is held) or no thread.
    pub fn dump(&self) -> bool {
        if self.params.delay_ms == 0 {
            return false;
        }
        self.control_tx
            .as_ref()
            .is_some_and(|c| c.send(StreamControl::Dump).is_ok())
    }

    /// The publish target this session was opened on.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// The frame-path selection probed at start.
    pub fn selection(&self) -> Selection {
        self.selection
    }

    /// What the stream encodes at.
    pub fn params(&self) -> StreamParams {
        self.params
    }

    /// True once the engine closed the session.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// True while the session owns a live publisher.
    pub fn has_publisher(&self) -> bool {
        self.places.is_some()
    }

    /// The first place's transport (tests drive it directly with synthetic
    /// payloads).
    pub fn publisher(&self) -> Option<&PublisherHandle> {
        self.first.as_deref().map(Place::publisher)
    }

    /// Every place it goes to (v0.4.46 row 42).
    pub fn places(&self) -> Arc<[Arc<Place>]> {
        self.places
            .as_ref()
            .map_or_else(|| Arc::from([]), |p| p.now())
    }

    /// The places from here on, while it runs. False for one that has none, or
    /// that was started on an address of its own.
    pub fn change_places(&self, to: &[StreamPlace], most_video_kbps: Option<u32>) -> bool {
        let Some(places) = &self.places else {
            return false;
        };
        let its_own = places.now().iter().any(|p| p.id == OF_THE_COMMAND);
        if !its_own {
            places.change(to, most_video_kbps);
        }
        !its_own
    }

    /// The stream's audio tap (published to the audio driver at start).
    pub fn tap(&self) -> Arc<AudioTap> {
        self.tap.clone()
    }

    /// The stream thread's counters.
    pub fn stats(&self) -> Arc<StreamStats> {
        self.stats.clone()
    }

    /// The loop's handoff endpoint (`try_send` only), or `None` when there is
    /// no stream thread to feed.
    pub fn frame_sender(&self) -> Option<SyncSender<StreamMsg>> {
        self.frame_tx.clone()
    }

    /// The stream's own surface pool, when it runs zero-copy.
    pub fn surface_pool(&self) -> Option<Arc<SurfacePool>> {
        self.surface_pool.clone()
    }

    /// Attach the pool `stream.start` probed with.
    pub fn set_surface_pool(&mut self, pool: Arc<SurfacePool>) {
        self.surface_pool = Some(pool);
    }

    /// Bytes the transport currently holds (accepted, unwritten).
    pub fn buffered_bytes(&self) -> usize {
        self.places.as_ref().map_or(0, |p| p.buffered_bytes())
    }

    /// `streamBufferMs`, honest: the transport's buffered bytes through this
    /// stream's envelope bitrate; 0.0 with no transport.
    pub fn stream_buffer_ms(&self) -> f64 {
        self.places.as_ref().map_or(0.0, |p| p.buffer_ms())
    }

    /// Transport liveness (`Live` / `Reconnecting` / `Closed`). The engine's
    /// `StreamState` stays `Live` while this reads `Reconnecting` — that
    /// split IS the survival guarantee (§9.5).
    /// The master frame the stream's video PTS count from, once its first
    /// frame is encoded (SPEC §10.6's live caption sidecar, v0.4.42 row 3).
    pub fn base_frame(&self) -> Option<u64> {
        self.stats.base_frame()
    }

    pub fn publisher_state(&self) -> PublisherState {
        self.places
            .as_ref()
            .map_or(PublisherState::Closed, |p| p.state())
    }

    /// Close gracefully: the stream thread has exited and the transport is
    /// gone BEFORE this returns, so the ack that follows is honest. Both
    /// waits are bounded and async (tokio sleep, never blocking the
    /// executor); either one expiring is a withheld ack.
    ///
    /// With the close-error seam armed this reports [`StreamError::Teardown`]
    /// and closes nothing (the caller still ends `Live`; dropping the session
    /// then abandons it).
    pub async fn stop_and_close(&mut self) -> Result<(), StreamError> {
        self.close_with(StreamControl::Stop, STREAM_THREAD_EXIT_BACKSTOP)
            .await
    }

    /// How far behind the audience runs (spec v0.4.46 row 14; zero: live).
    pub fn delay(&self) -> Duration {
        Duration::from_millis(self.params.delay_ms as u64)
    }

    /// END STREAM on a delayed stream (spec v0.4.46 row 15): the audience
    /// sees everything made before the stop, then the stream closes. The
    /// thread encodes the frames still queued, sends each held payload when
    /// it comes due, and exits once the delay line is empty; the transport
    /// then closes as [`Self::stop_and_close`] closes it. Bounded by the
    /// delay plus the thread's backstop. With no delay it is that close.
    pub async fn drain_and_close(&mut self) -> Result<(), StreamError> {
        let bound = self.delay() + STREAM_THREAD_EXIT_BACKSTOP;
        let first = if self.delay().is_zero() {
            StreamControl::Stop
        } else {
            StreamControl::Drain(Instant::now())
        };
        self.close_with(first, bound).await
    }

    async fn close_with(
        &mut self,
        first: StreamControl,
        bound: Duration,
    ) -> Result<(), StreamError> {
        if FORCE_CLOSE_ERROR.load(Ordering::SeqCst) {
            return Err(StreamError::Teardown(
                "stream teardown failed (injected): transport did not confirm shutdown".into(),
            ));
        }
        // Thread first, so nothing is published into a closing transport.
        let thread_exited = self.stop_thread(first, bound).await;
        self.first = None;
        let transport_closed = match self.places.take() {
            Some(p) => p.shutdown_and_wait(PublisherHandle::stop_timeout()).await,
            None => true,
        };
        self.stats.teardown.mark(TeardownMark::TransportClosed);
        // R11's exit-path measurement: every stop says where its time went.
        tracing::info!(
            thread_exited = thread_exited.is_ok(),
            transport_closed,
            teardown = %self.stats.teardown.summary(),
            "stream teardown"
        );
        self.closed = true;
        self.surface_pool = None;
        if let Err(capture) = thread_exited {
            return Err(StreamError::Teardown(format!(
                "stream thread did not exit within {} ms ({capture})",
                bound.as_millis()
            )));
        }
        if !transport_closed {
            return Err(StreamError::Teardown(
                "stream teardown timed out: transport did not confirm shutdown".into(),
            ));
        }
        Ok(())
    }

    /// Drop the session WITHOUT a graceful close (`force=true`): signal the
    /// thread and the transport, wait for neither.
    pub fn abandon(&mut self) {
        self.frame_tx.take();
        if let Some(c) = self.control_tx.take() {
            let _ = c.send(StreamControl::Stop);
        }
        self.done_rx.take();
        // Dropping the handle detaches: the thread exits on the signal.
        self.handle.take();
        self.first = None;
        if let Some(p) = self.places.take() {
            p.shutdown_signal();
        }
        self.surface_pool = None;
        self.closed = true;
    }

    /// How far the publisher has got: what it took, and what it has still to
    /// write.
    fn sent(&self) -> (u64, u64, usize) {
        (
            self.stats.video_units_published.load(Ordering::SeqCst),
            self.stats.audio_packets_published.load(Ordering::SeqCst),
            self.buffered_bytes(),
        )
    }

    /// Signal the thread and await its exit EVENT, bounded by
    /// [`STREAM_THREAD_EXIT_BACKSTOP`] (R11's rebound). `Ok` once the thread
    /// has exited, however long that took inside the backstop. `Err` carries
    /// R11's capture when the backstop expires: the thread's phase and
    /// encoder state at that moment. The thread is then detached, not joined
    /// (a join would block on the very deadlock the backstop detects).
    ///
    /// ~~Polled `try_recv` every 5 ms against a 500 ms wall cap~~ (§2c): the
    /// event was there all along; the wall clock was the assertion.
    ///
    /// `first` is what the thread is told: `Stop`, or a delayed stream's
    /// `Drain` (v0.4.46 row 15), whose bound is the delay plus the backstop.
    /// The control channel stays open while the thread works (a closed one
    /// is the thread's signal to exit) and is dropped after the wait, so a
    /// drain that outlives its bound is ended. A drain past its bound that
    /// still sends is late, not hung (the Mac stopped for a moment): it goes
    /// on for as long as each further backstop sees something go out.
    async fn stop_thread(&mut self, first: StreamControl, bound: Duration) -> Result<(), String> {
        self.stats.teardown.mark(TeardownMark::StopRequested);
        self.frame_tx.take();
        let control = self.control_tx.take();
        let Some(mut rx) = self.done_rx.take() else {
            return Ok(());
        };
        let drains = matches!(first, StreamControl::Drain(_));
        if let Some(c) = &control {
            let _ = c.send(first);
        }
        let mut waited = tokio::time::timeout(bound, &mut rx).await;
        while drains && waited.is_err() {
            let sent = self.sent();
            waited = tokio::time::timeout(STREAM_THREAD_EXIT_BACKSTOP, &mut rx).await;
            if self.sent() == sent {
                break;
            }
        }
        drop(control);
        match waited {
            // Fired, or dropped unfired (a panicked thread has exited too):
            // either way it is no longer running.
            Ok(Ok(())) | Ok(Err(_)) => {
                self.stats.teardown.mark(TeardownMark::DoneReceived);
                if let Some(h) = self.handle.take() {
                    let _ = h.join();
                }
                self.stats.teardown.mark(TeardownMark::Joined);
                Ok(())
            }
            Err(_elapsed) => {
                let capture = self.stats.capture();
                tracing::error!(
                    backstop_ms = bound.as_millis() as u64,
                    capture = %capture,
                    "stream thread did not exit within its backstop (R11 capture)"
                );
                self.handle.take();
                Err(capture)
            }
        }
    }
}

impl Drop for StreamSession {
    /// A session dropped without a close (a failed teardown the caller still
    /// ends `Live` on, or a test) is abandoned: the thread and the transport
    /// are signalled rather than left running.
    fn drop(&mut self) {
        if !self.closed {
            self.abandon();
        }
    }
}

/// The one place of a stream that was given an address of its own.
fn alone(endpoint: impl Into<String>) -> Vec<StreamPlace> {
    vec![StreamPlace {
        id: String::new(),
        url: endpoint.into(),
    }]
}

/// The loop's whole stream cost: one bounded `try_send` of the drawn
/// surface's `Arc`, with the draw the stream thread waits on. Never waits,
/// never encodes.
///
/// A full channel is a stream drop — counted on `skipped_stream_frames`,
/// never a record skip or a View drop (G1); the `Arc` is dropped here, which
/// is the frame given up. A disconnected channel after a stop was asked
/// (`stop_requested`, read only then) is the stop race (a `stream.stop`
/// landed mid-tick): the stream is over, not dropping frames, so nothing is
/// counted. Disconnected with NO stop asked, the thread died (a panic): that
/// frame is counted at [`SkipPath::ThreadGone`] (H1). Returns whether the
/// frame went.
///
/// R35: a surface with no draw to wait on (the View did not draw this frame)
/// is never handed off, so no encoder can read a surface nothing finished
/// drawing into: a stream drop, counted.
pub fn hand_off_stream_surface(
    tx: &SyncSender<StreamMsg>,
    surface: Arc<SharedSurface>,
    drawn: Option<DrawDone>,
    frame: u64,
    skipped: &dyn CountSkip,
    stop_requested: &dyn Fn() -> bool,
) -> bool {
    let Some(drawn) = drawn else {
        skipped.count(SkipPath::NoDraw, 1);
        return false;
    };
    match tx.try_send(StreamMsg::Surface {
        surface,
        drawn,
        frame,
    }) {
        Ok(()) => true,
        Err(TrySendError::Full(_)) => {
            skipped.count(SkipPath::QueueFull, 1);
            false
        }
        Err(TrySendError::Disconnected(_)) => {
            if !stop_requested() {
                skipped.count(SkipPath::ThreadGone, 1);
            }
            false
        }
    }
}

/// The stream thread's encode, only once the View's draw into the surface is
/// done (R35, on R31's mechanics): the encoder never reads a surface the GPU
/// has not finished drawing into. A draw that does not finish within
/// [`DRAW_WAIT`](crate::record::DRAW_WAIT) is a stream drop, counted, never an
/// encode. The wait is the stream thread's: the View never waits, and a late
/// GPU delays the encode only.
fn encode_when_drawn<R>(
    drawn: &dyn AwaitDraw,
    skipped: &dyn CountSkip,
    frame: u64,
    encode: impl FnOnce() -> R,
) -> Option<R> {
    let encoded = encode_after_draw(drawn, encode);
    if encoded.is_none() {
        tracing::warn!(
            frame,
            "stream thread: the View's draw did not finish in time; frame dropped"
        );
        skipped.count(SkipPath::DrawWait, 1);
    }
    encoded
}

// ---------------------------------------------------------------------------
// The stream thread.
// ---------------------------------------------------------------------------

struct StreamThreadArgs {
    params: StreamParams,
    places: Arc<Places>,
    tap: Arc<AudioTap>,
    frame_rx: Receiver<StreamMsg>,
    control_rx: Receiver<StreamControl>,
    done_tx: tokio::sync::oneshot::Sender<()>,
    /// Test seam (R11): linger this long in the exit path before firing
    /// `done`. `Duration::ZERO` in production; only
    /// `StreamSession::open_with_exit_delay` (cfg(test)) sets it.
    exit_delay: Duration,
    /// The engine-state `skipped_stream_frames`: thread-side drops (no
    /// encoder, refused encodes, publish sheds) land beside the loop's.
    skipped: Arc<dyn CountSkip>,
    stats: Arc<StreamStats>,
}

fn run_stream_thread(args: StreamThreadArgs) {
    let stats = args.stats.clone();
    stats.teardown.mark(TeardownMark::OpenStart);
    args.stats.set_phase(StreamThreadPhase::OpeningEncoders);
    {
        let mut t = StreamThread::open(&args);
        stats.teardown.mark(TeardownMark::OpenEnd);
        args.stats.set_phase(StreamThreadPhase::Running);
        t.run(&args);
        stats.teardown.mark(TeardownMark::RunReturned);
        args.stats.set_phase(StreamThreadPhase::Exiting);
        if !args.exit_delay.is_zero() {
            std::thread::sleep(args.exit_delay);
        }
        stats.teardown.mark(TeardownMark::ExitDelayEnd);
        // `t` drops here: the VideoToolbox session is invalidated, which
        // releases any buffer it still retains — before `done` says the
        // thread is finished with the pool's surfaces. The two codec drops
        // are spelled out, in the order the fields would drop (the encoder,
        // then AAC), so R11's measurement can time each.
        let StreamThread { encoder, aac, .. } = t;
        drop(encoder);
        stats.teardown.mark(TeardownMark::EncoderDropped);
        drop(aac);
        stats.teardown.mark(TeardownMark::AacDropped);
    }
    args.stats.set_phase(StreamThreadPhase::Done);
    stats.teardown.mark(TeardownMark::DoneSent);
    // `done` is the exit EVENT `stop_thread` awaits: fired last.
    let StreamThreadArgs { done_tx, .. } = args;
    let _ = done_tx.send(());
}

struct StreamThread {
    encoder: Option<EncodeSession>,
    aac: Option<nbe_decode::aac::AacEncoder>,
    /// The master frame of the stream's first video frame: PTS 0.
    base_frame: Option<u64>,
    /// The AVC sequence header went out (once per stream; the transport
    /// replays its send-time cache after every redial).
    seq_sent: bool,
    priming_to_skip: u64,
    audio_packets: u64,
    /// The places it goes to, as this thread has them, and a line for each, in
    /// their order. Every payload passes there on its way to the publisher
    /// (spec v0.4.46 row 14); with no delay it goes straight through. One for
    /// each (row 42): a place with no room holds up nobody else.
    places: Arc<[Arc<Place>]>,
    lanes: Vec<Lane>,
    /// The codecs' own headers, for a place that comes later.
    headers: Vec<(DelayKind, Arc<Vec<u8>>)>,
    last_ts: u32,
    /// The timestamp of the last picture made.
    last_picture: Option<u32>,
    /// One silent AAC frame as an FLV tag, what a dump puts in place of the
    /// held audio; built only for a delayed stream with audio.
    silent_audio: Option<Vec<u8>>,
    /// A dump asked for the next frame to be a keyframe.
    want_keyframe: bool,
}

/// What one place has yet to be sent, and the captions it has been given.
struct Lane {
    line: DelayLine,
    captions: Captions,
}

impl Lane {
    fn of(line: DelayLine) -> Self {
        Self {
            line,
            captions: Captions::default(),
        }
    }
}

/// The captions on their way to one place.
#[derive(Clone, Default)]
struct Captions {
    said: Captioner,
    on: bool,
    pictures: u32,
}

impl Captions {
    /// The picture of master frame `at` with its share of them; as it was
    /// while they are off, but for the erase that ends them.
    fn on(&mut self, tag: Arc<Vec<u8>>, at: u64, fps: u32) -> Arc<Vec<u8>> {
        let how = crate::record::captions::in_stream();
        if self.on && !how.on {
            self.said.clear();
        }
        self.on = how.on;
        let cues = match how.on {
            true => crate::record::captions::near(at, fps),
            false if self.said.is_quiet() => return tag,
            false => Vec::new(),
        };
        let first_field = self
            .pictures
            .is_multiple_of(cea608::pictures_to_a_pair(fps));
        self.pictures = self.pictures.wrapping_add(1);
        let pair = first_field.then(|| self.said.pair(at, fps, &cues, how.at));
        Arc::new(cea608::with_sei(&tag, &cea608::sei(pair, fps)))
    }
}

impl StreamThread {
    fn open(a: &StreamThreadArgs) -> Self {
        let p = &a.params;
        let encoder = if crate::record::session::force_no_encoder() {
            tracing::error!("stream thread: hardware encoder forced unavailable (test seam); video frames will be dropped");
            None
        } else {
            let started = Instant::now();
            match EncodeSession::open(p.width, p.height, p.fps, p.video_bps()) {
                Ok(mut enc) => {
                    // A stream consumes its units as they arrive: the session
                    // must not keep the whole compressed stream in memory.
                    enc.set_drain_delivered(true);
                    a.stats
                        .encoder_open_us
                        .store(started.elapsed().as_micros() as u64, Ordering::SeqCst);
                    a.stats
                        .video_bps
                        .store(p.video_bps() as u64, Ordering::SeqCst);
                    a.stats.encoder_ready.store(true, Ordering::SeqCst);
                    Some(enc)
                }
                Err(e) => {
                    tracing::error!(err = %e, "stream thread: encoder open failed; video frames will be dropped");
                    None
                }
            }
        };
        let mut headers = Vec::new();
        let aac = if p.video_only {
            None
        } else {
            Self::open_aac(a, *p).map(|(aac, header)| {
                headers.push((DelayKind::Audio, header));
                aac
            })
        };
        let places = a.places.now();
        for place in places.iter() {
            Self::introduce(place, &headers, 0);
        }
        let silent_audio = if p.delay_ms > 0 && aac.is_some() {
            silent_aac_tag(p.audio_bitrate_bps)
        } else {
            None
        };
        Self {
            encoder,
            aac,
            base_frame: None,
            seq_sent: false,
            priming_to_skip: AAC_PRIMING_TRIM_PACKETS,
            audio_packets: 0,
            lanes: places
                .iter()
                .map(|_| Lane::of(DelayLine::new(Duration::from_millis(p.delay_ms as u64))))
                .collect(),
            places,
            headers,
            last_ts: 0,
            last_picture: None,
            silent_audio,
            want_keyframe: false,
        }
    }

    /// One payload into every place's line. False: made after a dump, before
    /// its keyframe, and dropped (they were all dumped together).
    fn push(
        &mut self,
        kind: DelayKind,
        payload: impl Into<Arc<Vec<u8>>>,
        ts_ms: u32,
        made: Instant,
    ) -> bool {
        let payload: Arc<Vec<u8>> = payload.into();
        self.last_ts = self.last_ts.max(ts_ms);
        let mut taken = false;
        for lane in &mut self.lanes {
            taken |= lane.line.push(kind, payload.clone(), ts_ms, made);
        }
        taken
    }

    /// The codecs' headers, which the publisher keeps and says again after
    /// every dial.
    fn introduce(place: &Place, headers: &[(DelayKind, Arc<Vec<u8>>)], ts_ms: u32) {
        for (kind, header) in headers {
            let to = place.publisher();
            match kind {
                DelayKind::Video => to.try_publish_video(header.clone(), ts_ms),
                DelayKind::Audio => to.try_publish_audio(header.clone(), ts_ms),
            };
        }
    }

    /// The places were changed while the stream runs: each that stays keeps
    /// what it has yet to be sent, and one that comes begins with a keyframe.
    fn follow(&mut self, a: &StreamThreadArgs) {
        let now = a.places.now();
        if Arc::ptr_eq(&now, &self.places) {
            return;
        }
        let before = std::mem::replace(&mut self.places, now);
        // One encoder makes it for all of them, at what the least takes.
        let most = a.places.most_video_kbps();
        let bps = a.params.with_most_video_kbps(most).video_bps();
        match self.encoder.as_mut().map(|enc| enc.set_bitrate(bps)) {
            Some(Ok(())) => a.stats.video_bps.store(bps as u64, Ordering::SeqCst),
            Some(Err(e)) => {
                tracing::warn!(err = %e, "stream thread: the video's rate stays as it was")
            }
            None => {}
        }
        let mut lanes: Vec<_> = before.iter().zip(self.lanes.drain(..)).collect();
        for place in self.places.iter() {
            let had = lanes.iter().position(|(p, _)| Arc::ptr_eq(p, place));
            self.lanes.push(match had {
                Some(i) => lanes.swap_remove(i).1,
                None => {
                    Self::introduce(place, &self.headers, self.last_ts);
                    let delay = Duration::from_millis(a.params.delay_ms as u64);
                    Lane::of(DelayLine::from_a_keyframe(delay))
                }
            });
        }
    }

    fn flush(&mut self, a: &StreamThreadArgs) {
        let base = self.base_frame.unwrap_or(0);
        for (lane, place) in self.lanes.iter_mut().zip(self.places.iter()) {
            Self::flush_to(lane, place, a, base);
        }
    }

    /// Hand the publisher every payload whose time has come, counted as the
    /// direct publish was: a unit out, or a shed. A delayed stream's payload
    /// waits in the line while the publisher is live and has no room, until
    /// it is [`CATCH_UP`] past its time.
    ///
    /// The captions go into the pictures here, as they leave (v0.4.46 row
    /// 83): what was said while one waited is known by now.
    fn flush_to(lane: &mut Lane, place: &Place, a: &StreamThreadArgs, base: u64) {
        let Lane { line, captions } = lane;
        let publisher = place.publisher();
        let now = Instant::now();
        while let Some(due) = line.next_due(now) {
            if !line.delay().is_zero()
                && now < due + CATCH_UP
                && publisher.publisher_state() == PublisherState::Live
                && !publisher.has_room()
            {
                return;
            }
            let Some(h) = line.pop_due(now) else {
                return;
            };
            match h.kind {
                DelayKind::Video => {
                    let header =
                        h.payload.len() >= 2 && h.payload[0] == 0x17 && h.payload[1] == 0x00;
                    let was = (a.params.captions && !header).then(|| captions.clone());
                    let payload = if was.is_some() {
                        let fps = a.params.fps;
                        captions.on(h.payload, base + picture_of(h.ts_ms, fps), fps)
                    } else {
                        h.payload
                    };
                    if publisher.try_publish_video(payload, h.ts_ms) {
                        if !header {
                            a.stats.video_units_published.fetch_add(1, Ordering::SeqCst);
                        }
                    } else {
                        // What it had to say goes with the next.
                        if let Some(was) = was {
                            *captions = was;
                        }
                        if place.is_live() {
                            place.missed_one();
                        }
                        Self::drop_frame(a, SkipPath::Shed, 1);
                    }
                }
                DelayKind::Audio => {
                    if publisher.try_publish_audio(h.payload, h.ts_ms) {
                        a.stats
                            .audio_packets_published
                            .fetch_add(1, Ordering::SeqCst);
                    }
                }
            }
        }
    }

    /// DUMP: the held pictures go, the held sound becomes silence in its
    /// place, and the next picture made is a keyframe.
    fn dump(&mut self, a: &StreamThreadArgs) {
        let mut d = Dumped::default();
        let made = self.last_ts;
        let mut held_from = made;
        for Lane { line, captions } in &mut self.lanes {
            held_from = held_from.min(line.first_ts().unwrap_or(made));
            captions.said.clear();
            let of = line.dump(self.silent_audio.as_deref());
            // The same was held for each, but for what a slow one has yet to take.
            d.video_dropped = d.video_dropped.max(of.video_dropped);
            d.audio_silenced = d.audio_silenced.max(of.audio_silenced);
            d.audio_dropped = d.audio_dropped.max(of.audio_dropped);
        }
        self.want_keyframe = true;
        if let (true, Some(base)) = (a.params.captions, self.base_frame) {
            let fps = a.params.fps;
            let (from, until) = (picture_of(held_from, fps), picture_of(made, fps) + 1);
            crate::record::captions::dump(base + from, base + until, fps);
        }
        a.stats.dumps.fetch_add(1, Ordering::SeqCst);
        a.stats
            .dumped_video_units
            .fetch_add(d.video_dropped, Ordering::SeqCst);
        a.stats
            .silenced_audio_packets
            .fetch_add(d.audio_silenced, Ordering::SeqCst);
        tracing::info!(
            video_dropped = d.video_dropped,
            audio_silenced = d.audio_silenced,
            audio_dropped = d.audio_dropped,
            "stream: dump"
        );
    }

    /// The stream's AAC converter, and its AudioSpecificConfig for the head of
    /// the audio timeline; `None` leaves the stream video-only.
    fn open_aac(
        a: &StreamThreadArgs,
        p: StreamParams,
    ) -> Option<(nbe_decode::aac::AacEncoder, Arc<Vec<u8>>)> {
        match nbe_decode::aac::AacEncoder::with_bitrate(p.audio_bitrate_bps) {
            Ok(enc) => match enc.bare_audio_specific_config() {
                Some(asc) => {
                    a.stats
                        .aac_bit_rate
                        .store(enc.encode_bit_rate().unwrap_or(0) as u64, Ordering::SeqCst);
                    // The codec's own ASC, at the head of the audio timeline.
                    let mut seq = vec![0xAF, 0x00];
                    seq.extend_from_slice(&asc);
                    a.stats.aac_ready.store(true, Ordering::SeqCst);
                    Some((enc, Arc::new(seq)))
                }
                None => {
                    tracing::error!("stream thread: AAC cookie holds no AudioSpecificConfig; stream is video-only");
                    None
                }
            },
            Err(e) => {
                tracing::error!(err = %e, "stream thread: AAC unavailable; stream is video-only");
                None
            }
        }
    }

    fn run(&mut self, a: &StreamThreadArgs) {
        // No more frames: the session is ending, and its word, a moment
        // behind, says how. To leave on the frames' end alone would lose a
        // delayed stream's whole delay whenever this thread was waiting for a
        // frame at END STREAM.
        let mut frames_ended = false;
        loop {
            std::thread::sleep(Duration::from_millis(
                THREAD_STALL_MS.swap(0, Ordering::SeqCst),
            ));
            self.follow(a);
            let word = if frames_ended {
                a.control_rx.recv_timeout(AUDIO_POLL).map_err(|e| match e {
                    RecvTimeoutError::Timeout => TryRecvError::Empty,
                    RecvTimeoutError::Disconnected => TryRecvError::Disconnected,
                })
            } else {
                a.control_rx.try_recv()
            };
            match word {
                Ok(StreamControl::Stop) | Err(TryRecvError::Disconnected) => return,
                Ok(StreamControl::Dump) => self.dump(a),
                Ok(StreamControl::Drain(pressed)) => {
                    self.drain_out(a, pressed);
                    return;
                }
                Err(TryRecvError::Empty) => {}
            }
            if !frames_ended {
                match a.frame_rx.recv_timeout(AUDIO_POLL) {
                    Ok(StreamMsg::Surface {
                        surface,
                        drawn,
                        frame,
                    }) => self.encode_video(a, surface, &drawn, frame, None),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => frames_ended = true,
                }
            }
            self.drain_audio(a, None);
            self.flush(a);
        }
    }

    /// END STREAM on a delayed stream (v0.4.46 row 15): the frames already
    /// queued were made before the stop, so they are encoded, and so were
    /// those the encoder still holds, so it is flushed; the sound the tap
    /// still holds is drained; then every held payload goes out when it
    /// comes due, and the thread exits once the line is empty and the
    /// publisher has written it all (its close drops what it still queues).
    /// A `Stop`, or the session closing the control channel at its bound,
    /// ends it at once.
    ///
    /// All of it is held as of the press, however late this thread comes to
    /// it. Held as of now, what a stalled Mac left in the queues came due a
    /// delay after the stall: past the bound, behind a silence the session
    /// read as a hung thread, and the last pictures and sound were lost
    /// (2026-12-22, a CI runner that stopped at the press).
    fn drain_out(&mut self, a: &StreamThreadArgs, pressed: Instant) {
        while let Ok(StreamMsg::Surface {
            surface,
            drawn,
            frame,
        }) = a.frame_rx.try_recv()
        {
            self.encode_video(a, surface, &drawn, frame, Some(pressed));
        }
        // The encoder hands a picture back some frames after it was given
        // (four on the reference Mac), and only when asked: those it still
        // holds are the last ones made.
        if let Some(enc) = self.encoder.as_mut() {
            match enc.flush() {
                Ok(units) => self.hold(a, &units, pressed),
                Err(e) => {
                    tracing::error!(err = %e, "stream thread: the encoder did not give up its last pictures")
                }
            }
        }
        self.drain_audio(a, Some(pressed));
        // Nothing is left on the audience's last picture.
        if let (Some(base), Some(ts)) = (self.base_frame, self.last_picture) {
            let last = base + picture_of(ts, a.params.fps);
            self.lanes
                .iter_mut()
                .for_each(|l| l.captions.said.ends(last));
        }
        loop {
            self.flush(a);
            // A publisher that lost its peer drops what it queued when it
            // comes back, so there is nothing to wait for.
            let mut each = self.lanes.iter().zip(self.places.iter());
            if each.all(|(lane, place)| {
                lane.line.held() == 0
                    && (place.publisher().buffered_bytes() == 0 || !place.is_live())
            }) {
                return;
            }
            match a.control_rx.recv_timeout(DRAIN_POLL) {
                Ok(StreamControl::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(StreamControl::Dump) => self.dump(a),
                Ok(StreamControl::Drain(_)) | Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    fn drop_frame(a: &StreamThreadArgs, path: SkipPath, n: u64) {
        a.skipped.count(path, n);
    }

    /// `made`: when the picture counts as made, `None` being now.
    fn encode_video(
        &mut self,
        a: &StreamThreadArgs,
        surface: Arc<SharedSurface>,
        drawn: &dyn AwaitDraw,
        frame: u64,
        made: Option<Instant>,
    ) {
        let Some(enc) = self.encoder.as_mut() else {
            Self::drop_frame(a, SkipPath::NoEncoder, 1);
            return;
        };
        let base = *self.base_frame.get_or_insert_with(|| {
            a.stats
                .base_frame_plus_one
                .store(frame.saturating_add(1), Ordering::SeqCst);
            frame
        });
        let Some(pts_index) = frame.checked_sub(base) else {
            Self::drop_frame(a, SkipPath::BeforeFirst, 1);
            return;
        };
        if std::mem::take(&mut self.want_keyframe) {
            enc.request_keyframe();
        }
        let encoded = encode_when_drawn(drawn, &*a.skipped, frame, || {
            let started = Instant::now();
            let result = enc.encode_pixel_buffer_at(surface.pixel_buffer(), pts_index);
            a.stats
                .encode_us_total
                .fetch_add(started.elapsed().as_micros() as u64, Ordering::SeqCst);
            result
        });
        // Our hold ends here, before publishing. VideoToolbox may still hold
        // the buffer; the pool's free rule waits for that release, so this
        // drop is the Rust half of the loan's return, not the whole of it.
        drop(surface);
        let Some(result) = encoded else {
            return;
        };
        let units = match result {
            Ok(units) => units,
            Err(e) => {
                tracing::debug!(err = %e, frame, "stream thread: encode refused; frame dropped");
                Self::drop_frame(a, SkipPath::Refused, 1);
                return;
            }
        };
        a.stats.video_frames_encoded.fetch_add(1, Ordering::SeqCst);
        self.hold(a, &units, made.unwrap_or_else(Instant::now));
        self.flush(a);
    }

    /// Put the encoder's `units`, made at `made`, in the delay line, the
    /// stream's sequence header ahead of its first.
    fn hold(&mut self, a: &StreamThreadArgs, units: &[EncodedUnit], made: Instant) {
        if units.is_empty() {
            return;
        }
        if !self.seq_sent {
            // The first unit is the forced IDR, and the parameter sets are
            // captured from its format description — so they exist now. A
            // stream must never carry NALUs its peer has no avcC for.
            let seq = self
                .encoder
                .as_ref()
                .and_then(EncodeSession::parameter_sets)
                .and_then(|(sps, pps)| avc_sequence_header(&sps, &pps));
            let Some(seq) = seq else {
                Self::drop_frame(a, SkipPath::NoSequenceHeader, units.len() as u64);
                return;
            };
            // Cached at send time even if shed, so a redial re-announces it
            // (through the delay line, in order: it goes out first).
            let seq = Arc::new(seq);
            self.headers.push((DelayKind::Video, seq.clone()));
            self.push(
                DelayKind::Video,
                seq,
                media_ts_ms(units[0].pts_seconds),
                made,
            );
            self.seq_sent = true;
        }
        for u in units {
            self.last_picture = Some(media_ts_ms(u.pts_seconds));
            if !self.push(
                DelayKind::Video,
                flv_video_tag(u),
                media_ts_ms(u.pts_seconds),
                made,
            ) {
                // Made after a dump, before its keyframe: its reference is gone.
                a.stats.dumped_video_units.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    /// `made`: when the sound counts as made, `None` being now.
    fn drain_audio(&mut self, a: &StreamThreadArgs, made: Option<Instant>) {
        // Whole stereo frames, starting on a left sample, by the tap's
        // contract. ~~A carry re-paired odd drains~~ — PR #30's first version
        // held an odd trailing sample for the next drain; after an odd drain
        // (possible then, not now) that carry kept L and R swapped silently.
        let pcm = a.tap.drain();
        if pcm.is_empty() {
            return;
        }
        let Some(aac) = self.aac.as_mut() else {
            return;
        };
        match aac.encode_interleaved_f32(&pcm) {
            Ok(packets) => {
                for f in packets {
                    if self.priming_to_skip > 0 {
                        self.priming_to_skip -= 1;
                        continue;
                    }
                    let ts = audio_ts_ms(self.audio_packets);
                    self.audio_packets += 1;
                    let mut tag = Vec::with_capacity(2 + f.data.len());
                    tag.extend_from_slice(&[0xAF, 0x01]);
                    tag.extend_from_slice(&f.data);
                    let made = made.unwrap_or_else(Instant::now);
                    self.push(DelayKind::Audio, tag, ts, made);
                }
            }
            Err(e) => {
                tracing::error!(err = %e, "stream thread: AAC encode failed; stream continues video-only");
                self.aac = None;
            }
        }
    }
}

/// One silent AAC frame at the stream's bitrate as an FLV audio tag: what a
/// DUMP puts in place of each held audio packet (spec v0.4.46 row 14). Made
/// on its own converter, so the stream's own timeline is untouched; the
/// frames past the converter's priming are steady silence.
pub fn silent_aac_tag(bitrate_bps: u32) -> Option<Vec<u8>> {
    let mut enc = nbe_decode::aac::AacEncoder::with_bitrate(bitrate_bps).ok()?;
    let packets = (AAC_PRIMING_TRIM_PACKETS + 4) as usize;
    let zeros = vec![0.0f32; nbe_decode::aac::FRAMES_PER_PACKET * 2 * packets];
    let frames = enc.encode_interleaved_f32(&zeros).ok()?;
    let f = frames
        .into_iter()
        .nth(AAC_PRIMING_TRIM_PACKETS as usize + 1)?;
    let mut tag = Vec::with_capacity(2 + f.data.len());
    tag.extend_from_slice(&[0xAF, 0x01]);
    tag.extend_from_slice(&f.data);
    Some(tag)
}

/// A video unit's RTMP timestamp: its PTS in whole milliseconds.
pub fn media_ts_ms(pts_seconds: f64) -> u32 {
    (pts_seconds * 1000.0).round().max(0.0) as u32
}

/// Which picture of the stream has the timestamp: the other way round.
fn picture_of(ts_ms: u32, fps: u32) -> u64 {
    (u64::from(ts_ms) * u64::from(fps) + 500) / 1000
}

/// The `n`th retained AAC packet's RTMP timestamp: `n × 1024` samples at
/// 48 kHz, in whole milliseconds (exact in integer arithmetic).
pub fn audio_ts_ms(n: u64) -> u32 {
    (n * nbe_decode::aac::FRAMES_PER_PACKET as u64 * 1000
        / nbe_decode::aac::INPUT_SAMPLE_RATE as u64) as u32
}

/// Convert one encoder access unit (AVCC length-prefixed NALs) to an FLV
/// video tag payload: `[frame|codec, avc-type, cts×3] + NALs`. Keyframes ride
/// `0x17`, inter frames `0x27`; `avc-type` is always `0x01` (NALU — sequence
/// headers ride separately). CTS is zero because frame reordering is off
/// (`AllowFrameReordering = false`): decode order is presentation order, so
/// the RTMP timestamp (the PTS) is also the DTS.
pub fn flv_video_tag(unit: &EncodedUnit) -> Vec<u8> {
    let mut out = Vec::with_capacity(5 + unit.data.len());
    out.push(if unit.is_keyframe { 0x17 } else { 0x27 });
    out.push(0x01);
    out.extend_from_slice(&[0x00, 0x00, 0x00]);
    out.extend_from_slice(&unit.data);
    out
}

/// Build an FLV AVC sequence header (`0x17 0x00` + avcC) from REAL parameter
/// sets (the encoder's own SPS/PPS). Profile/compat/level are copied from the
/// SPS (`sps[1..4]`), never hardcoded. Refuses empty or mistyped sets loudly
/// (`None`): a sequence header with no parameters is worse than none.
pub fn avc_sequence_header(sps: &[u8], pps: &[u8]) -> Option<Vec<u8>> {
    if sps.len() < 4 || pps.is_empty() {
        return None;
    }
    // NAL validation by type, not by exact header byte: real VideoToolbox
    // SPS NALs arrive with nal_ref_idc != 3 (0x27 observed on hardware).
    if sps[0] & 0x80 != 0 || sps[0] & 0x1F != 7 {
        return None;
    }
    if pps[0] & 0x80 != 0 || pps[0] & 0x1F != 8 {
        return None;
    }
    let mut out = vec![
        0x17, 0x00, 0x00, 0x00, 0x00, // FLV video tag header: keyframe, AVC, sequence
        0x01, sps[1], sps[2], sps[3], // avcC version 1 + profile/compat/level from the SPS
        0xFF, 0xE1, // 4-byte NALU lengths, one SPS
    ];
    out.extend_from_slice(&(sps.len() as u16).to_be_bytes());
    out.extend_from_slice(sps);
    out.push(0x01); // one PPS
    out.extend_from_slice(&(pps.len() as u16).to_be_bytes());
    out.extend_from_slice(pps);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> StreamParams {
        StreamParams::new(640, 360, 30)
    }

    #[test]
    fn force_seam_reports_chain_less_without_touching_hardware() {
        set_force_no_chain(true);
        assert!(!chain_available(&None));
        set_force_no_chain(false);
    }

    /// Serializes the tests that call `stop_and_close` on a real thread.
    /// `set_force_close_error` is a process-global seam: while
    /// `close_error_seam_fails_loudly_with_the_network_token` holds it armed,
    /// any other session's `stop_and_close` in this test binary returns the
    /// injected `Teardown`. The lib harness runs tests in parallel, so without
    /// this the R11 rebound tests read the other test's injection (found
    /// writing them: "stream teardown failed (injected)").
    static STOP_SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test]
    async fn close_error_seam_fails_loudly_with_the_network_token() {
        let _serial = STOP_SERIAL.lock().await;
        let sel = crate::record::tap_path::select_stream(true).unwrap();
        let mut s = StreamSession::open(
            "rtmp://127.0.0.1:9/live/k",
            sel,
            params(),
            Arc::new(AtomicU64::new(0)),
        );
        set_force_close_error(true);
        let err = s.stop_and_close().await.expect_err("armed seam must fail");
        assert!(err.to_string().starts_with("E_NETWORK: "));
        assert!(!s.is_closed(), "a failed close closes nothing");
        set_force_close_error(false);
        s.stop_and_close().await.expect("released seam must close");
        assert!(s.is_closed());
    }

    // -----------------------------------------------------------------------
    // Finding R11's rebound: the exit wait hangs off the thread's exit EVENT;
    // the wall clock is a deadlock backstop, and its expiry names the phase.
    // Each test runs on a tokio runtime, so the publisher and the stream
    // thread both exist (no runtime -> no thread -> nothing to wait on).
    // -----------------------------------------------------------------------

    /// Wait until the stream thread has opened its encoders and is running.
    async fn until_running(s: &StreamSession) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while s.stats().phase() != StreamThreadPhase::Running {
            assert!(
                Instant::now() < deadline,
                "the stream thread never reached Running: {}",
                s.stats().capture()
            );
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    /// A thread that takes 800 ms to exit is SLOW, not dead: the rebound wait
    /// passes it. The old 500 ms cap failed it — that is the falsification.
    ///
    /// The stop lands on a RUNNING thread, its encoders open, so the 800 ms
    /// delay measures the exit, as the name says (R11's measurement; the
    /// user's ruling of 2026-10-11). ~~The test stopped straight after open.~~
    /// (§2c) Then the stop landed during the encoder open, and the open's
    /// remainder (286–540 ms cold) spent the budget before the exit began.
    /// That is every R11 sighting. `a_stop_during_the_encoder_open_…` covers
    /// that case now.
    #[tokio::test]
    async fn a_slow_exit_inside_the_backstop_is_a_clean_stop() {
        let _serial = STOP_SERIAL.lock().await;
        let sel = crate::record::tap_path::select_stream(true).unwrap();
        let slow = Duration::from_millis(800);
        let mut s = StreamSession::open_with_exit_delay(
            "rtmp://127.0.0.1:9/live/k",
            sel,
            params(),
            Arc::new(AtomicU64::new(0)),
            slow,
        );
        until_running(&s).await;
        let started = Instant::now();
        s.stop_and_close()
            .await
            .expect("a thread that exits inside the backstop is a clean stop, however slowly");
        let took = started.elapsed();
        assert!(s.is_closed());
        assert!(
            took >= slow,
            "the wait must have waited for the exit event ({took:?} < {slow:?})"
        );
        assert_eq!(s.stats().phase(), StreamThreadPhase::Done);
    }

    /// A stop that lands while the thread is still opening its encoders waits
    /// for the open, because the thread reads `Stop` only inside `run`. The
    /// exit still lands inside the backstop: production's worst observed is
    /// ~~about 547 ms~~ about 557 ms (§2c, 2026-10-12). Before R11's
    /// restructure, the slow-exit test covered this by accident (the user's
    /// ruling of 2026-10-11).
    #[tokio::test]
    async fn a_stop_during_the_encoder_open_waits_for_the_open_inside_the_backstop() {
        let _serial = STOP_SERIAL.lock().await;
        let sel = crate::record::tap_path::select_stream(true).unwrap();
        let mut s = StreamSession::open(
            "rtmp://127.0.0.1:9/live/k",
            sel,
            params(),
            Arc::new(AtomicU64::new(0)),
        );
        s.stop_and_close()
            .await
            .expect("a stop during the open is a clean stop once the open completes");
        let stats = s.stats();
        let t = &stats.teardown;
        let stop = t
            .at_us(TeardownMark::StopRequested)
            .expect("the stop was requested");
        // The load-bearing check is this `expect`: when `stop_and_close`
        // returns, the open must already have ended. A waiter that returns
        // without waiting for the thread fails here. That is the falsification
        // PR #41's fresh two-key pass ran (2026-10-12). Do not simplify it away.
        let open_end = t.at_us(TeardownMark::OpenEnd).expect("the open completed");
        let done = t
            .at_us(TeardownMark::DoneReceived)
            .expect("the exit event arrived");
        assert!(
            open_end > stop,
            "precondition: the stop landed during the encoder open ({})",
            t.summary()
        );
        // Vacuous in the current code: the thread sends `done` only after its
        // open ends, so this cannot fail on its own. It states the intent; the
        // `expect` above is what discriminates.
        assert!(
            done >= open_end,
            "the exit waited for the open ({})",
            t.summary()
        );
        assert!(s.is_closed());
        assert_eq!(stats.phase(), StreamThreadPhase::Done);
    }

    /// END STREAM drops the frames' sender and then says `Drain`: a thread
    /// caught waiting for a frame hears the first alone for a moment. It used
    /// to leave on that, and a delayed stream lost everything it held (4 of 26
    /// local runs; main 2235042's red has the same shape).
    #[tokio::test]
    async fn the_frames_end_alone_does_not_end_the_thread() {
        let _serial = STOP_SERIAL.lock().await;
        let sel = crate::record::tap_path::select_stream(true).unwrap();
        let mut s = StreamSession::open(
            "rtmp://127.0.0.1:9/live/k",
            sel,
            params().with_delay_ms(1000),
            Arc::new(AtomicU64::new(0)),
        );
        until_running(&s).await;
        s.frame_tx.take();
        tokio::time::sleep(AUDIO_POLL * 20).await;
        assert_eq!(
            s.stats().phase(),
            StreamThreadPhase::Running,
            "the thread waits for the word that says how to end"
        );
        s.drain_and_close().await.expect("and ends on it");
        assert_eq!(s.stats().phase(), StreamThreadPhase::Done);
    }

    /// A thread that never exits inside the backstop is the deadlock the
    /// backstop exists for. The error names where the thread was — R11's
    /// capture — instead of only that the wait ran out.
    #[tokio::test]
    async fn a_hung_exit_is_reported_with_the_thread_phase() {
        let _serial = STOP_SERIAL.lock().await;
        let sel = crate::record::tap_path::select_stream(true).unwrap();
        let mut s = StreamSession::open_with_exit_delay(
            "rtmp://127.0.0.1:9/live/k",
            sel,
            params(),
            Arc::new(AtomicU64::new(0)),
            STREAM_THREAD_EXIT_BACKSTOP * 3,
        );
        // Determinism item 13 (main 9ffa9a1, CI): stopped at once, a slow
        // encoder open outlasted the backstop and the thread was never in its
        // exit. The stop lands on a RUNNING thread, as the slow-exit test's
        // does, so the backstop can only find it hung in Exiting.
        until_running(&s).await;
        assert_eq!(
            s.stats().phase(),
            StreamThreadPhase::Running,
            "precondition: the stop lands on a running thread"
        );
        let err = s
            .stop_and_close()
            .await
            .expect_err("a thread that does not exit inside the backstop must fail the stop");
        let msg = err.to_string();
        assert!(
            msg.starts_with("E_NETWORK: "),
            "the teardown token, got: {msg}"
        );
        // The backstop's value, as the operator reads it (§2c, 2026-10-11:
        // it read "1100 ms" before R11's measured value).
        assert!(
            msg.contains("did not exit within 1005 ms"),
            "the backstop is named, got: {msg}"
        );
        assert!(
            msg.contains("phase=exiting"),
            "the capture names the phase the thread was in, got: {msg}"
        );
        assert!(
            msg.contains("encoder_ready=") && msg.contains("aac_ready="),
            "the capture carries the encoder state, got: {msg}"
        );
    }

    /// The backstop's arithmetic, pinned the way record's
    /// `stop_timeout_leaves_headroom_inside_spec_window` pins its own: the
    /// thread backstop and the transport's stop, waited in sequence, fit
    /// §16.1's 2 s `show.stop` window; and the backstop tolerates the slow
    /// exit the old 500 ms cap refused. The value is R11's measured one
    /// (1005 ms), so the sum is 1805 ms (§2c, 2026-10-11: it was 1100 ms
    /// and 1900 ms).
    #[test]
    fn the_exit_backstop_fits_the_section_16_1_window() {
        assert_eq!(
            STREAM_THREAD_EXIT_BACKSTOP,
            Duration::from_millis(1005),
            "R11's measured backstop: max(max × 2, p99 + 1 s) over a running stop"
        );
        let sequential = STREAM_THREAD_EXIT_BACKSTOP + PublisherHandle::stop_timeout();
        assert_eq!(
            sequential,
            Duration::from_millis(1805),
            "the backstop and the transport's stop, in sequence"
        );
        assert!(
            sequential <= Duration::from_millis(1900),
            "thread backstop + transport stop must leave ack headroom inside §16.1's 2 s, got {sequential:?}"
        );
        assert!(
            STREAM_THREAD_EXIT_BACKSTOP > Duration::from_millis(800),
            "the backstop must tolerate an 800 ms exit (R11's slow-exit case)"
        );
    }

    #[test]
    fn phase_tokens_are_stable() {
        for (p, t) in [
            (StreamThreadPhase::Spawned, "spawned"),
            (StreamThreadPhase::OpeningEncoders, "openingEncoders"),
            (StreamThreadPhase::Running, "running"),
            (StreamThreadPhase::Exiting, "exiting"),
            (StreamThreadPhase::Done, "done"),
        ] {
            assert_eq!(p.as_str(), t);
            assert_eq!(StreamThreadPhase::from_u8(p as u8), p);
        }
    }

    #[test]
    fn a_transportless_session_has_no_thread_to_feed() {
        // No runtime → no publisher → no thread: the loop's handoff finds no
        // sender and hands nothing off.
        let sel = crate::record::tap_path::select_stream(true).unwrap();
        let s = StreamSession::open(
            "rtmp://127.0.0.1:9/live/k",
            sel,
            params(),
            Arc::new(AtomicU64::new(0)),
        );
        assert!(!s.has_publisher());
        assert!(s.frame_sender().is_none());
    }

    #[test]
    fn params_take_the_manifest_bitrates() {
        let out: nbe_core::manifest::StreamOutput = serde_json::from_value(serde_json::json!({
            "url": "rtmp://h/a/k", "videoBitrateKbps": 6000, "audioBitrateKbps": 128
        }))
        .unwrap();
        let p = StreamParams::new(1920, 1080, 60).with_output(Some(&out));
        assert_eq!(p.video_bitrate_bps, 6_000_000);
        assert_eq!(p.audio_bitrate_bps, 128_000);
        assert_eq!(p.fps, 60);
        assert_eq!(p.envelope_bps(), 6_128_000);
        let d = StreamParams::new(1920, 1080, 30).with_output(None);
        assert_eq!(d.envelope_bps(), VIDEO_BITRATE_BPS + AUDIO_BITRATE_BPS);
    }

    #[test]
    fn timestamps_are_media_time() {
        // Video: PTS in ms. At 60 fps successive frames are 16–17 ms apart,
        // at 30 fps 33–34 ms: the timeline advances at the show's rate.
        let at = |fps: u32, i: u64| media_ts_ms(i as f64 / fps as f64);
        assert_eq!(
            (0..4).map(|i| at(60, i)).collect::<Vec<_>>(),
            [0, 17, 33, 50]
        );
        assert_eq!(
            (0..4).map(|i| at(30, i)).collect::<Vec<_>>(),
            [0, 33, 67, 100]
        );
        assert_eq!(at(60, 60), 1000);
        // Audio: 1024 samples at 48 kHz = 21.333 ms per packet.
        assert_eq!(audio_ts_ms(0), 0);
        assert_eq!(audio_ts_ms(3), 64);
        assert_eq!(audio_ts_ms(375), 8000);
    }

    #[test]
    fn avc_sequence_header_refuses_empty_or_mistyped_sets() {
        assert!(avc_sequence_header(&[], &[]).is_none());
        assert!(avc_sequence_header(&[0x67, 0x64], &[0x68]).is_none());
        assert!(avc_sequence_header(&[0x65, 0x64, 0x00, 0x1F], &[0x68]).is_none());
        assert!(avc_sequence_header(&[0x67, 0x64, 0x00, 0x1F], &[0x67]).is_none());
        let sps = vec![0x67, 0x64, 0x00, 0x1F, 0xAA, 0xBB];
        let pps = vec![0x68, 0xCC];
        let seq = avc_sequence_header(&sps, &pps).expect("valid sets build");
        assert!(seq.starts_with(&[0x17, 0x00, 0x00, 0x00, 0x00]));
        assert_eq!(&seq[5..10], &[0x01, 0x64, 0x00, 0x1F, 0xFF]);
        assert!(seq.windows(sps.len()).any(|w| w == sps.as_slice()));
        assert!(seq.windows(pps.len()).any(|w| w == pps.as_slice()));
    }

    #[test]
    fn avc_sequence_header_accepts_real_hardware_sps_shapes() {
        let sps = vec![0x27, 0x64, 0x00, 0x28, 0xAC, 0x13];
        let pps = vec![0x28, 0xEE, 0x1F, 0x2C];
        let seq = avc_sequence_header(&sps, &pps).expect("hardware sets build");
        assert_eq!(&seq[5..10], &[0x01, 0x64, 0x00, 0x28, 0xFF]);
    }

    #[test]
    fn flv_video_tag_marks_keyframes_and_never_sequence() {
        let key = EncodedUnit {
            data: vec![0x01, 0x02],
            is_keyframe: true,
            pts_seconds: 0.0,
        };
        let inter = EncodedUnit {
            data: vec![0x03],
            is_keyframe: false,
            pts_seconds: 1.0,
        };
        assert_eq!(&flv_video_tag(&key)[..5], &[0x17, 0x01, 0x00, 0x00, 0x00]);
        assert_eq!(&flv_video_tag(&inter)[..5], &[0x27, 0x01, 0x00, 0x00, 0x00]);
        assert_eq!(&flv_video_tag(&key)[5..], &[0x01, 0x02]);
    }

    /// R35's stand-in for the View's draw: logs each wait, and reports
    /// whether the draw finished.
    struct FakeDraw<'a> {
        done: bool,
        log: &'a std::cell::RefCell<Vec<String>>,
    }

    impl AwaitDraw for FakeDraw<'_> {
        fn wait(&self, timeout: Duration) -> bool {
            self.log.borrow_mut().push(format!("wait {timeout:?}"));
            self.done
        }
    }

    #[test]
    fn the_stream_encoder_reads_a_surface_only_after_its_draw_completes() {
        let log = std::cell::RefCell::new(Vec::new());
        let skipped = AtomicU64::new(0);
        let drawn = FakeDraw {
            done: true,
            log: &log,
        };
        let out = encode_when_drawn(&drawn, &skipped, 42, || {
            log.borrow_mut().push("encode".into());
            7
        });
        assert_eq!(out, Some(7));
        assert_eq!(
            *log.borrow(),
            vec![format!("wait {:?}", crate::record::DRAW_WAIT), "encode".to_string()],
            "R35: the stream thread waits on the View's draw first, bounded by DRAW_WAIT, then encodes"
        );
        assert_eq!(
            skipped.load(Ordering::SeqCst),
            0,
            "a finished draw is no stream drop"
        );
    }

    #[test]
    fn a_stream_draw_that_never_completes_is_a_counted_drop_never_an_encode() {
        let log = std::cell::RefCell::new(Vec::new());
        let skipped = crate::record::SkipCount::default();
        let drawn = FakeDraw {
            done: false,
            log: &log,
        };
        let out = encode_when_drawn(&drawn, &skipped, 42, || {
            log.borrow_mut().push("encode".into());
        });
        assert_eq!(out, None, "an unfinished draw is no encode");
        assert_eq!(
            *log.borrow(),
            vec![format!("wait {:?}", crate::record::DRAW_WAIT)],
            "R35: a surface the GPU has not finished drawing is never encoded"
        );
        assert_eq!(
            skipped.load(Ordering::SeqCst),
            1,
            "R35: the frame given up is a stream drop, counted"
        );
        assert_eq!(
            skipped.path(SkipPath::DrawWait),
            1,
            "under the draw it waited on (R46)"
        );
    }
}
