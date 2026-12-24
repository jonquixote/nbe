//! RTMP publish transport (Prompt 10 WU5, SPEC §9.4/§9.5).
//!
//! **Transport-crate decision, stated explicitly:** no third-party RTMP crate.
//! `cargo add --dry-run` resolves both candidates (`rml_rtmp 0.8.0`,
//! `oxideav-rtmp 0.0.6`), and their dependency metadata shows no native link
//! (`lib_links: null`; `rml_rtmp` → byteorder/bytes/hmac/rand/rml_amf0/sha2,
//! `oxideav-rtmp` → `oxideav-core` → thiserror only — pure Rust, zero FFI).
//! They are rejected anyway: `rml_rtmp` is a state-machine kit that still
//! leaves TCP/chunking/AMF0 dial/FLV muxing/reconnect/buffer-accounting to us,
//! and `oxideav-rtmp 0.0.6` is weeks old with 82 downloads — unreviewed
//! provenance on the on-air path. What follows is a **minimal real RTMP
//! publish client**: the Adobe handshake (C0/C1/S0/S1/S2/C2, simple — no
//! digest), then `connect <app>` / `createStream` / `publish <key>` as AMF0
//! invokes over chunk stream 3, then FLV-typed media (0x09 video/H.264, 0x08
//! audio/AAC) chunked at the negotiated size (default 128, split with fmt=3
//! continuations). Proven against MediaMTX (see `tests/prompt10_rtmp.rs`
//! `mediamtx_proof_*`, loud skip when the binary is absent) and against the
//! in-process double, which speaks the same wire.
//!
//! ## Shape (§9.4)
//!
//! H.264 High 1080p30, AAC 48 kHz, envelope 8 Mbps video + 192 kbps audio
//! (inside the 6–12 Mbps video recommendation), 1 s keyframes (a codec
//! sequence header opens every connect, media keyframes are the feeder's).
//! Reconnect is automatic with capped backoff; a dead transport never blocks
//! the caller (bounded `try_send`, shed counted); `stream_buffer_ms` is the
//! actual queued bytes through the envelope bitrate — never a constant.
//!
//! ## Buffer accounting
//!
//! `buffered` is admitted-but-unwritten, EXACT: the feeder-side `send()`
//! credits BEFORE `try_send` and refunds a frame the channel refuses (so bytes
//! sitting in the mpsc channel count, and the task can never debit a frame
//! before its credit lands: [`admit`]), the publisher task debits on socket
//! write (or on stale-drain drop) through [`debit`]. The
//! channel backlog is therefore INCLUDED, not hidden — telemetry's
//! `streamBufferMs` divides this counter, so a stalled peer shows growth even
//! before the task's `recv` fires. Kernel/socket buffers are invisible by
//! construction (documented, not hidden): what we count is what we hold.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Video bitrate of the §9.4 envelope (midpoint of the 6–12 Mbps band).
pub const VIDEO_BITRATE_BPS: u64 = 8_000_000;
/// Audio bitrate of the §9.4 envelope (AAC 192 kbps).
pub const AUDIO_BITRATE_BPS: u64 = 192_000;
/// The Preview publish's video bitrate (v0.4.42 row 6): a monitor's picture.
pub const PREVIEW_BITRATE_BPS: u32 = 2_500_000;
/// Envelope the bytes→ms conversion divides by (video + audio).
pub const ENVELOPE_BITRATE_BPS: u64 = VIDEO_BITRATE_BPS + AUDIO_BITRATE_BPS;

/// Frames in flight between the feeder (render loop) and the publisher task.
/// Small on purpose: the task writes concurrently, and a deep queue is stale
/// airtime masquerading as throughput (the record `RECORD_CHANNEL_BOUND`
/// shape — the View never waits).
pub const PUBLISH_CHANNEL_BOUND: usize = 64;

/// Deepest AMF0 object nesting the dialog parser descends. AMF0 decoding
/// recurses once per nesting level of peer-controlled bytes, so an
/// unbounded peer stacks the parse (a 16 MiB message of nested objects
/// would recurse ~10^6 deep and abort the engine). Real connect/createStream/
/// publish dialogs nest a handful deep.
const MAX_AMF0_DEPTH: usize = 16;
/// Chunk streams one inbound connection may hold headers for. The dialog
/// reader keeps a `last` header per csid for the connection's life, so an
/// unbounded peer grows that map by opening csids (there are ~65k). A
/// publish client hears a server on a handful of chunk streams.
const MAX_INBOUND_CSIDS: usize = 256;
/// Aggregate bytes held in incomplete inbound messages (`partial`), across
/// all chunk streams. One maximal RTMP message is just under 16 MiB
/// (msg_len is u24); a peer opening many chunk streams must not multiply
/// that by the csid count.
const MAX_INBOUND_PARTIAL_BYTES: usize = 16 * 1024 * 1024;
/// Peer-control messages queued for the live loop. Pings coalesce to one
/// pending (see `offer_ping`); this bound is the backstop so a peer flooding
/// user-control messages while the writer is busy cannot grow the queue
/// without limit.
const PEER_CONTROL_BOUND: usize = 64;

/// First reconnect pause; doubles to [`MAX_RECONNECT_PAUSE`].
const INITIAL_RECONNECT_PAUSE: Duration = Duration::from_millis(100);
/// Reconnect backoff ceiling: redial at worst once a second.
const MAX_RECONNECT_PAUSE: Duration = Duration::from_secs(1);
/// Per-dial TCP connect timeout.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// Graceful publisher shutdown wait inside `stop_and_close` (record's
/// `RECORD_STOP_TIMEOUT` shape, smaller: no file to finish, just a socket).
const PUBLISH_STOP_TIMEOUT: Duration = Duration::from_millis(800);

/// Transport failure. thiserror, `E_`-tokened where operator-facing.
#[derive(Debug, thiserror::Error)]
pub enum RtmpError {
    /// The endpoint is not an `rtmp://host[:port]/app/key` publish target.
    #[error("E_BAD_PAYLOAD: {0}")]
    Parse(String),
    /// TCP / handshake / dialog I/O refused.
    #[error("E_NETWORK: {0}")]
    Io(String),
    /// The peer answered out of shape (bad version, bad echo, refused line).
    #[error("E_NETWORK: {0}")]
    Protocol(String),
}

/// An `rtmp://host[:port]/app/key` or `rtmps://host[:port]/app/key` publish
/// target. The key is everything past the first path segment, slashes
/// included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RtmpUrl {
    /// TCP host (loopback in tests, platform host on air). For `rtmps://`
    /// also the name the server's certificate must carry (and the SNI).
    pub host: String,
    /// TCP port (1935 when absent; 443 for `rtmps://`).
    pub port: u16,
    /// `rtmps://`: the RTMP session runs inside TLS (1.2 or 1.3), the
    /// server's certificate verified against the system's trust store.
    pub tls: bool,
    /// First path segment (the RTMP app).
    pub app: String,
    /// The remainder (the stream key, a credential — never logged).
    pub key: String,
}

/// Parse an RTMP publish URL. Empty segments refuse loudly, never silently,
/// and never with the URL: its last part is a stream key, and a refusal is
/// logged and shown (v0.4.46 row 42).
/// The scheme matches case-insensitively (`RTMP://` is the same target);
/// `rtmps://` is RTMP over TLS (build order B1).
pub fn parse_rtmp_url(url: &str) -> Result<RtmpUrl, RtmpError> {
    let scheme = |name: &str| {
        url.get(..name.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(name))
    };
    let (rest, tls) = if scheme("rtmps://") {
        (&url[8..], true)
    } else if scheme("rtmp://") {
        (&url[7..], false)
    } else {
        return Err(RtmpError::Parse("not an rtmp:// or rtmps:// URL".into()));
    };
    // What the control plane reads otherwise it would name wrongly on the
    // board (`stream-url.ts`; the same list proves both).
    if !url.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(RtmpError::Parse(
            "rtmp URL has a space or a character no address has".into(),
        ));
    }
    let (host_port, path) = rest
        .split_once('/')
        .ok_or_else(|| RtmpError::Parse("rtmp URL has no app/key path".into()))?;
    if host_port.is_empty() {
        return Err(RtmpError::Parse("rtmp URL has no host".into()));
    }
    if host_port.contains(['@', '?', '#']) {
        return Err(RtmpError::Parse(
            "rtmp URL has something other than a server's name before its path".into(),
        ));
    }
    let (host, port) = match host_port.split_once(':') {
        Some((h, p)) => {
            let digits = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
            let port = p.parse::<u16>().ok().filter(|_| digits);
            let port = port.ok_or_else(|| RtmpError::Parse("rtmp URL has a bad port".into()))?;
            (h.to_string(), port)
        }
        None => (host_port.to_string(), if tls { 443 } else { 1935 }),
    };
    if host.is_empty() {
        return Err(RtmpError::Parse("rtmp URL has no host".into()));
    }
    let path = path.trim_matches('/');
    let (app, key) = path
        .split_once('/')
        .ok_or_else(|| RtmpError::Parse("rtmp URL has no stream key".into()))?;
    if app.is_empty() || key.is_empty() {
        return Err(RtmpError::Parse(
            "rtmp URL needs a non-empty app and key".into(),
        ));
    }
    Ok(RtmpUrl {
        host,
        port,
        tls,
        app: app.to_string(),
        key: key.to_string(),
    })
}

/// FLV-typed AVC sequence header: keyframe + AVC sequence (0x17 0x00) with a
/// decoder-configuration record carrying REAL H.264 parameter sets — High
/// profile, level 4.0, 1080p (the §9.4 envelope shape). The bytes are a
/// genuine x264 header pair (extracted from an ultrafast/zerolatency 1080p30
/// encode; SPS `67 f4 00 28 ...`, PPS `68 ce 0f 19 20`), not length-shaped
/// filler: a real ingest parses avcC to establish the video track, and
/// placeholder lengths fail that parse (proven against MediaMTX, see
/// `tests/prompt10_rtmp.rs` `mediamtx_proof_*`). The live feed replaces these
/// with the encoder's own sets when available (see
/// `super::stream::avc_sequence_header`); these stand in for transports fed
/// synthetically, and the double asserts only the keyframe + sequence shape.
pub fn video_sequence_header() -> Vec<u8> {
    // [frame-type|codec-id, avc-packet-type, cts×3] + avcC: version 1, then
    // profile/compat/level COPIED from the SPS below (0x64/0x00/0x28), then
    // length-size-minus-one (4-byte NALUs), one SPS, one PPS.
    let sps: &[u8] = &[
        0x67, 0xF4, 0x00, 0x28, 0x91, 0x96, 0x80, 0x78, 0x02, 0x27, 0xE2, 0x70, 0x11, 0x00, 0x00,
        0x03, 0x00, 0x01, 0x00, 0x00, 0x03, 0x00, 0x3C, 0x8F, 0x18, 0x32, 0xA0,
    ];
    let pps: &[u8] = &[0x68, 0xCE, 0x0F, 0x19, 0x20];
    let mut out = vec![
        0x17, 0x00, 0x00, 0x00, 0x00, // FLV video tag header: keyframe, AVC, sequence
        0x01, 0x64, 0x00, 0x28, // avcC version 1, High profile, compat, level 4.0
        0xFF, 0xE1, // 4-byte NALU lengths, one SPS
    ];
    out.extend_from_slice(&(sps.len() as u16).to_be_bytes());
    out.extend_from_slice(sps);
    out.push(0x01); // one PPS
    out.extend_from_slice(&(pps.len() as u16).to_be_bytes());
    out.extend_from_slice(pps);
    out
}

/// FLV-typed AAC sequence header: 0xAF 0x00 + AudioSpecificConfig for AAC-LC
/// 48 kHz stereo. For synthetically fed transports only; the live stream
/// sends the codec's own ASC (`AacEncoder::bare_audio_specific_config`).
///
/// ASC bits: objectType 2 (5 bits) · frequency index 3 = 48 kHz (4 bits) ·
/// channels 2 (4 bits) · 3 zero bits = `0x11 0x90`. PR #30 shipped `0x12 0x10`
/// (frequency index 4 = 44.1 kHz) under a comment saying 48 kHz; the codec's
/// own cookie says `0x11 0x90` (pinned in `nbe-decode` `aac::tests`).
pub fn audio_sequence_header() -> Vec<u8> {
    vec![
        0xAF,
        0x00, // FLV audio tag header: AAC, 44 kHz flag (FLV's max), 16-bit, stereo, sequence
        0x11, 0x90, // AudioSpecificConfig: AAC-LC, 48 kHz, stereo
    ]
}

/// Publisher liveness as the operator sees it. Distinct from the engine's
/// `StreamState` (which stays `Live` while the transport redials — local
/// playout never follows the socket).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublisherState {
    /// Handshake + dialog done, media flowing.
    Live,
    /// Dial/redial in progress (backoff-capped). Media sheds, View continues.
    Reconnecting,
    /// Shut down: the socket is gone, the task exited.
    Closed,
}

impl PublisherState {
    /// The §10.1 `streamTransportState` token (SPEC v0.4.6). These are wire
    /// values: an explicit map, so renaming a variant cannot change the wire,
    /// and `transport_tokens_are_stable` pins every one of them.
    pub fn as_str(self) -> &'static str {
        match self {
            PublisherState::Live => "live",
            PublisherState::Reconnecting => "reconnecting",
            PublisherState::Closed => "closed",
        }
    }
}

/// What is wrong with a place that is not taking the stream (v0.4.46 row 42).
/// A word and never the error's own text, which can have the address in it,
/// and so the stream key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// No connection: the name, the network, or the certificate.
    Unreachable,
    /// It answered, and did not take the stream, or let go of it at once: as
    /// a platform does with a key it does not know.
    Refused,
    /// It had the stream for a while, and the connection went.
    Lost,
}

impl Trouble {
    pub fn as_str(self) -> &'static str {
        match self {
            Trouble::Unreachable => "unreachable",
            Trouble::Refused => "refused",
            Trouble::Lost => "lost",
        }
    }
}

/// How long a place has had the stream before it counts as having taken it.
const TAKEN_AFTER: Duration = Duration::from_secs(5);

/// A publisher's trouble, and since when it is live.
#[derive(Debug, Default)]
struct Standing {
    trouble: Option<Trouble>,
    live_since: Option<Instant>,
}

/// First media payload of a kind + its wire type, shared between the
/// feeder-side handle (caches at send time) and the publisher task (replays
/// after every dialog).
type SeqCache = Arc<Mutex<Option<(u8, Arc<Vec<u8>>)>>>;
/// One media message for the publisher task, stamped with its MEDIA time.
///
/// `ts_ms` is the frame's position on the stream's own timeline — the video
/// unit's PTS, the audio packet's sample offset — never the wall clock at the
/// moment the socket write happened. PR #30's first transport stamped
/// `t0.elapsed()` at write time, so a stalled-then-drained backlog went out
/// with near-identical timestamps and played back fast, and every queueing
/// hiccup became timestamp jitter. The timeline belongs to the media.
#[derive(Debug)]
struct PublishFrame {
    kind: u8,
    payload: Arc<Vec<u8>>,
    ts_ms: u32,
}

fn video_frame(payload: Arc<Vec<u8>>, ts_ms: u32) -> PublishFrame {
    PublishFrame {
        kind: MSG_VIDEO,
        payload,
        ts_ms,
    }
}

fn audio_frame(payload: Arc<Vec<u8>>, ts_ms: u32) -> PublishFrame {
    PublishFrame {
        kind: MSG_AUDIO,
        payload,
        ts_ms,
    }
}

/// The feeder-side handle: `try_send` only, so the render loop can never wait
/// on the socket. `Send + Sync` so engine state can hold it.
pub struct PublisherHandle {
    tx: tokio::sync::mpsc::Sender<PublishFrame>,
    /// Bytes accepted but not yet written to the socket — the ONLY input to
    /// [`PublisherHandle::buffer_ms`]. Kernel/socket buffers are invisible by
    /// construction (documented, not hidden): what we count is what we hold.
    buffered: Arc<AtomicUsize>,
    /// Frames shed while the channel was full (live edge: drop-new, counted).
    shed: Arc<AtomicU64>,
    state: Arc<Mutex<PublisherState>>,
    standing: Arc<Mutex<Standing>>,
    shutdown: Arc<tokio::sync::Notify>,
    /// Level-triggered shutdown, set BEFORE every notify: `Notify` only wakes
    /// waiters registered at that instant, so a stop landing between the
    /// task's awaits would otherwise be lost and the task would redial on.
    closed: Arc<AtomicBool>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// First media payload of each kind, cached at SEND time (not in the
    /// task): frames fed while the transport redials shed, but the codecs
    /// must still be re-announced on every (re)connect without feeder
    /// cooperation. The task replays these after each dialog.
    cached_video_seq: SeqCache,
    cached_audio_seq: SeqCache,
    /// The media timestamp of the most recently admitted frame. Replayed
    /// sequence headers are stamped here so a redial continues the stream's
    /// timeline instead of restarting it at zero.
    last_ts: Arc<AtomicU32>,
    /// The bitrate this stream was opened at (video + audio, bits/s): what
    /// [`Self::buffer_ms`] divides by. Per stream, because the manifest's
    /// `videoBitrateKbps` / `audioBitrateKbps` set it.
    envelope_bps: u64,
}

impl PublisherHandle {
    /// Queue one FLV video payload stamped at `ts_ms` on the stream's media
    /// timeline. Never blocks; false = shed (channel full) or shut.
    pub fn try_publish_video(&self, payload: impl Into<Arc<Vec<u8>>>, ts_ms: u32) -> bool {
        self.send(video_frame(payload.into(), ts_ms))
    }

    /// Queue one FLV audio payload stamped at `ts_ms`. Never blocks; false =
    /// shed (channel full) or shut.
    pub fn try_publish_audio(&self, payload: impl Into<Arc<Vec<u8>>>, ts_ms: u32) -> bool {
        self.send(audio_frame(payload.into(), ts_ms))
    }

    fn send(&self, frame: PublishFrame) -> bool {
        // Byte accounting: credit HERE on admission (so the mpsc backlog
        // counts — channel-backlog INCLUDED, see module docs); the task
        // debits on write / stale-drain. Codec caching also lives HERE
        // (send time): the feeder's first payload of each kind is the
        // sequence header, and it must survive shedding during a redial so
        // the task can replay it after the next dialog.
        if frame.kind == MSG_VIDEO {
            // Cache ONLY a real sequence header (`0x17 0x00` = AVC keyframe
            // config): a bare NALU cached here would be replayed as if it
            // were one on every redial for the stream's whole life.
            let is_seq =
                frame.payload.len() >= 2 && frame.payload[0] == 0x17 && frame.payload[1] == 0x00;
            if is_seq {
                let mut guard = self
                    .cached_video_seq
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if guard.is_none() {
                    *guard = Some((frame.kind, frame.payload.clone()));
                }
            }
        }
        if frame.kind == MSG_AUDIO {
            // Same staleness rule as video: cache only a real AAC sequence
            // header (`0xAF 0x00`), never a bare frame — or the replayed
            // "header" on every redial is junk the peer cannot decode.
            let is_seq =
                frame.payload.len() >= 2 && frame.payload[0] == 0xAF && frame.payload[1] == 0x00;
            if is_seq {
                let mut guard = self
                    .cached_audio_seq
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if guard.is_none() {
                    *guard = Some((frame.kind, frame.payload.clone()));
                }
            }
        }
        let len = frame.payload.len();
        self.last_ts.fetch_max(frame.ts_ms, Ordering::SeqCst);
        match admit(&self.buffered, len, || self.tx.try_send(frame)) {
            Ok(()) => true,
            Err(tokio::sync::mpsc::error::TrySendError::Full(frame)) => {
                self.shed.fetch_add(1, Ordering::SeqCst);
                let _ = frame;
                false
            }
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => false,
        }
    }

    /// Whether the queue takes another payload. With one feeder (the stream
    /// thread) a payload sent on a yes is not shed.
    pub fn has_room(&self) -> bool {
        self.tx.capacity() > 0
    }

    /// Bytes currently held (accepted, unwritten). Honest, not estimated.
    pub fn buffered_bytes(&self) -> usize {
        self.buffered.load(Ordering::SeqCst)
    }

    /// Frames shed while the channel was full.
    pub fn shed_frames(&self) -> u64 {
        self.shed.load(Ordering::SeqCst)
    }

    /// `buffered_bytes` through the §9.4 envelope bitrate. Moves with load by
    /// construction: it divides the live counter, it is not stored.
    pub fn buffer_ms(&self) -> f64 {
        self.buffered.load(Ordering::SeqCst) as f64 * 8000.0 / self.envelope_bps.max(1) as f64
    }

    /// Current transport liveness.
    pub fn publisher_state(&self) -> PublisherState {
        *self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What was last wrong here, until it has had the stream for a while.
    pub fn trouble(&self) -> Option<Trouble> {
        let s = self.standing.lock().unwrap_or_else(|e| e.into_inner());
        let taken = s.live_since.is_some_and(|t| t.elapsed() >= TAKEN_AFTER);
        s.trouble.filter(|_| !taken)
    }

    /// Signal shutdown and wait (bounded) for the task to exit and the socket
    /// to close. True = the transport is confirmed gone.
    ///
    /// Async by construction: `tokio::time::sleep`, never `std::thread::sleep`
    /// — calling this from the directive path must not block the executor
    /// (the old blocking spin stalled `stream.stop`'s ack window).
    pub async fn shutdown_and_wait(&self, timeout: Duration) -> bool {
        self.shutdown_signal();
        let start = std::time::Instant::now();
        loop {
            let done = self
                .task
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .map(|h| h.is_finished())
                .unwrap_or(true);
            if done {
                return true;
            }
            if start.elapsed() >= timeout {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Sync fire-and-forget for paths that cannot await (force-abandon):
    /// signals shutdown without waiting. The task exits on its own.
    pub fn shutdown_signal(&self) {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = PublisherState::Closed;
        self.closed.store(true, Ordering::SeqCst);
        self.shutdown.notify_waiters();
    }

    /// Stop timeout for [`PublisherHandle::shutdown_and_wait`].
    pub fn stop_timeout() -> Duration {
        PUBLISH_STOP_TIMEOUT
    }
}

impl Drop for PublisherHandle {
    /// The last handle gone means nobody can feed or stop the task: signal
    /// it, or a task mid-redial would dial a dead endpoint forever.
    fn drop(&mut self) {
        self.shutdown_signal();
    }
}

/// Spawn the publisher task for `url` and return its handle. Returns
/// immediately: the task dials in the background (state starts
/// `Reconnecting`, flips `Live` on dialog completion), so the directive path
/// never waits on the network. Requires a tokio runtime (the directive path
/// always has one; the caller checks).
pub fn spawn_publisher(url: RtmpUrl) -> PublisherHandle {
    spawn_publisher_with_envelope(url, ENVELOPE_BITRATE_BPS)
}

/// [`spawn_publisher`] for a stream opened at `envelope_bps` (video + audio
/// bits/s) — the bitrate `streamBufferMs` converts buffered bytes through.
pub fn spawn_publisher_with_envelope(url: RtmpUrl, envelope_bps: u64) -> PublisherHandle {
    spawn_publisher_inner(url, envelope_bps, None)
}

/// [`spawn_publisher_with_envelope`] whose `rtmps://` dial trusts `tls`'s
/// roots instead of the system's: a test's own CA. The engine never calls it.
pub fn spawn_publisher_with_tls(
    url: RtmpUrl,
    envelope_bps: u64,
    tls: Arc<rustls::ClientConfig>,
) -> PublisherHandle {
    spawn_publisher_inner(url, envelope_bps, Some(tls))
}

fn spawn_publisher_inner(
    url: RtmpUrl,
    envelope_bps: u64,
    tls: Option<Arc<rustls::ClientConfig>>,
) -> PublisherHandle {
    let (tx, rx) = tokio::sync::mpsc::channel::<PublishFrame>(PUBLISH_CHANNEL_BOUND);
    let buffered = Arc::new(AtomicUsize::new(0));
    let shed = Arc::new(AtomicU64::new(0));
    let state = Arc::new(Mutex::new(PublisherState::Reconnecting));
    let standing = Arc::new(Mutex::new(Standing::default()));
    let shutdown = Arc::new(tokio::sync::Notify::new());
    let closed = Arc::new(AtomicBool::new(false));
    let cached_video_seq: SeqCache = Arc::new(Mutex::new(None));
    let cached_audio_seq: SeqCache = Arc::new(Mutex::new(None));
    let last_ts = Arc::new(AtomicU32::new(0));
    let args = PublisherTaskArgs {
        url,
        tls,
        rx,
        buffered: buffered.clone(),
        shed: shed.clone(),
        state: state.clone(),
        standing: standing.clone(),
        shutdown: shutdown.clone(),
        closed: closed.clone(),
        cached_video_seq: cached_video_seq.clone(),
        cached_audio_seq: cached_audio_seq.clone(),
        last_ts: last_ts.clone(),
    };
    let handle = tokio::spawn(async move { publisher_task(args).await });
    PublisherHandle {
        tx,
        buffered,
        shed,
        state,
        standing,
        shutdown,
        closed,
        task: Mutex::new(Some(handle)),
        cached_video_seq,
        cached_audio_seq,
        last_ts,
        envelope_bps,
    }
}

/// `buffered` is admitted-but-unwritten (channel backlog INCLUDED): the
/// handle credits on `try_send` success, this task debits on socket write or
/// stale-drain drop — exact by construction.
struct PublisherTaskArgs {
    url: RtmpUrl,
    /// `rtmps://`'s TLS client; `None` is the system trust store's.
    tls: Option<Arc<rustls::ClientConfig>>,
    rx: tokio::sync::mpsc::Receiver<PublishFrame>,
    buffered: Arc<AtomicUsize>,
    shed: Arc<AtomicU64>,
    state: Arc<Mutex<PublisherState>>,
    standing: Arc<Mutex<Standing>>,
    shutdown: Arc<tokio::sync::Notify>,
    closed: Arc<AtomicBool>,
    cached_video_seq: SeqCache,
    cached_audio_seq: SeqCache,
    last_ts: Arc<AtomicU32>,
}

/// RTMP default chunk payload size (§5.4.1): what each side assumes of the
/// other until told otherwise by a `Set Chunk Size` (0x01).
const DEFAULT_CHUNK_SIZE: usize = 128;
/// The chunk size this client sends at, announced with our own `Set Chunk
/// Size` before anything is chunked at it.
///
/// Chunk size is per direction (RTMP §5.4.1: the message tells the *peer*
/// the sender's new maximum). PR #30's first client adopted the SERVER's
/// announced size for its own sends without announcing anything, so after a
/// server said 4096 (nginx-rtmp's default) or 65536 (MediaMTX) the client
/// sent large chunks the server was still reading at 128 — every media
/// message over 128 bytes misparsed. 4096 is what OBS and FFmpeg announce.
const OUT_CHUNK_SIZE: usize = 4096;
/// Protocol-control chunk stream id (Set Chunk Size, User Control).
const CSID_PROTOCOL: u32 = 2;
/// Command chunk stream id (connect / createStream / publish).
const CSID_COMMAND: u32 = 3;
/// Media chunk streams (video / audio). Small (<64) so the basic header stays
/// one byte.
const CSID_VIDEO: u32 = 4;
const CSID_AUDIO: u32 = 5;
/// RTMP message types we send / expect.
const MSG_SET_CHUNK_SIZE: u8 = 0x01;
const MSG_USER_CONTROL: u8 = 0x04;
const MSG_COMMAND: u8 = 0x14;
/// User Control events (RTMP §7.1.7): the server's PingRequest carries a
/// timestamp the client must echo in a PingResponse. nginx-rtmp drops a
/// publisher that has not answered within `ping_timeout` (30 s by default,
/// after a 3 min `ping`).
const UC_PING_REQUEST: u16 = 6;
const UC_PING_RESPONSE: u16 = 7;
/// Audio / video message types (coincide with the FLV tag kinds the feeder
/// publishes: 0x08 AAC, 0x09 H.264 — one numbering on both layers).
const MSG_AUDIO: u8 = 0x08;
const MSG_VIDEO: u8 = 0x09;

async fn publisher_task(
    PublisherTaskArgs {
        url,
        tls,
        mut rx,
        buffered,
        shed,
        state,
        standing,
        shutdown,
        closed,
        cached_video_seq,
        cached_audio_seq,
        last_ts,
    }: PublisherTaskArgs,
) {
    // Never overwrite a Closed the handle already published: a stop that
    // lands mid-redial must read Closed, not flicker back to Reconnecting.
    let set_state = |s: PublisherState| {
        if !closed.load(Ordering::SeqCst) {
            *state.lock().unwrap_or_else(|e| e.into_inner()) = s;
        }
    };
    let stands = |s: Standing| *standing.lock().unwrap_or_else(|e| e.into_inner()) = s;
    let in_trouble = |what: Trouble| {
        stands(Standing {
            trouble: Some(what),
            live_since: None,
        })
    };
    let mut pause = INITIAL_RECONNECT_PAUSE;
    loop {
        if closed.load(Ordering::SeqCst) {
            break;
        }
        set_state(PublisherState::Reconnecting);
        let stream = match tokio::select! {
            res = dial(&url, tls.as_ref()) => res,
            // A task mid-dial on a listenerless port must still answer a stop:
            // stop empties the bunker, and the teardown window (800 ms) sits
            // inside CONNECT_TIMEOUT, so without this arm the wait times the
            // dial out — never the shutdown.
            _ = until_closed(&shutdown, &closed) => Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "shutdown during dial",
            )),
        } {
            Ok(s) => s,
            _ => {
                in_trouble(Trouble::Unreachable);
                sleep_or_shutdown(&shutdown, &closed, pause).await;
                if closed.load(Ordering::SeqCst) {
                    break;
                }
                pause = (pause * 2).min(MAX_RECONNECT_PAUSE);
                continue;
            }
        };
        // The dialog's reads answer the notify edge; this answers the level
        // flag too, so a stop mid-dialog never waits out the dialog timeout.
        let dialogued = tokio::select! {
            r = dialog(stream, &url, &shutdown) => r,
            _ = until_closed(&shutdown, &closed) => Err(RtmpError::Io("shutting down".into())),
        };
        match dialogued {
            Ok(mut live) => {
                pause = INITIAL_RECONNECT_PAUSE;
                // Fresh live edge: stale frames queued during the outage are
                // ancient airtime — shed them (counted + debited, they were
                // credited at send), then re-announce the codecs so the peer
                // rejoins mid-stream cleanly.
                drain_stale(&mut rx, &buffered, &shed);
                // Replay the send-time cached sequence headers (cloned under
                // one lock each): the peer re-identifies the codecs on every
                // redial, even for frames the feeder sent during the outage.
                let video_seq = cached_video_seq
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let audio_seq = cached_audio_seq
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let mut ok = true;
                // Stamped at the stream's current media position: a redial
                // continues the timeline rather than restarting it.
                let replay_ts = last_ts.load(Ordering::SeqCst);
                if let Some((kind, payload)) = &video_seq {
                    let ts = replay_ts;
                    if write_media(
                        &mut live.stream,
                        if *kind == 0x09 {
                            CSID_VIDEO
                        } else {
                            CSID_AUDIO
                        },
                        ts,
                        *kind,
                        live.stream_id,
                        payload,
                        live.out_chunk_size,
                    )
                    .await
                    .is_err()
                    {
                        ok = false;
                    }
                }
                if ok {
                    if let Some((kind, payload)) = &audio_seq {
                        let ts = replay_ts;
                        if write_media(
                            &mut live.stream,
                            if *kind == 0x09 {
                                CSID_VIDEO
                            } else {
                                CSID_AUDIO
                            },
                            ts,
                            *kind,
                            live.stream_id,
                            payload,
                            live.out_chunk_size,
                        )
                        .await
                        .is_err()
                        {
                            ok = false;
                        }
                    }
                }
                let mut taken = false;
                if ok {
                    set_state(PublisherState::Live);
                    let since = Instant::now();
                    let trouble = standing.lock().unwrap_or_else(|e| e.into_inner()).trouble;
                    stands(Standing {
                        trouble,
                        live_since: Some(since),
                    });
                    let outcome =
                        live_loop(&mut live, &mut rx, &buffered, &shutdown, &closed).await;
                    if outcome == LoopEnd::Shutdown {
                        break;
                    }
                    taken = since.elapsed() >= TAKEN_AFTER;
                }
                in_trouble(if taken {
                    Trouble::Lost
                } else {
                    Trouble::Refused
                });
                // Write failure or EOF: redial (backoff continues below).
                sleep_or_shutdown(&shutdown, &closed, pause).await;
                if closed.load(Ordering::SeqCst) {
                    break;
                }
                pause = (pause * 2).min(MAX_RECONNECT_PAUSE);
            }
            Err(_) => {
                in_trouble(Trouble::Refused);
                sleep_or_shutdown(&shutdown, &closed, pause).await;
                if closed.load(Ordering::SeqCst) {
                    break;
                }
                pause = (pause * 2).min(MAX_RECONNECT_PAUSE);
            }
        }
    }
    *state.lock().unwrap_or_else(|e| e.into_inner()) = PublisherState::Closed;
}

/// The publisher's connection: TCP for `rtmp://`, TLS over TCP for
/// `rtmps://`. The dialog and the live loop speak RTMP over either alike.
trait RtmpIo: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> RtmpIo for T {}
type RtmpStream = Box<dyn RtmpIo>;

/// Dial the publish target: TCP within [`CONNECT_TIMEOUT`], then for
/// `rtmps://` a TLS handshake within another. A certificate the trust store
/// does not vouch for (or that does not name `url.host`) fails the dial like
/// a refused connection: the task redials with its backoff and the stream is
/// never shown live.
async fn dial(
    url: &RtmpUrl,
    tls: Option<&Arc<rustls::ClientConfig>>,
) -> std::io::Result<RtmpStream> {
    let timed_out =
        |what: &str| std::io::Error::new(std::io::ErrorKind::TimedOut, what.to_string());
    let tcp = tokio::time::timeout(
        CONNECT_TIMEOUT,
        tokio::net::TcpStream::connect((url.host.as_str(), url.port)),
    )
    .await
    .map_err(|_| timed_out("TCP connect timed out"))??;
    if !url.tls {
        return Ok(Box::new(tcp));
    }
    let config = match tls {
        Some(c) => c.clone(),
        None => system_tls().map_err(std::io::Error::other)?,
    };
    let name = rustls::pki_types::ServerName::try_from(url.host.clone())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    let stream = tokio::time::timeout(
        CONNECT_TIMEOUT,
        tokio_rustls::TlsConnector::from(config).connect(name, tcp),
    )
    .await
    .map_err(|_| timed_out("TLS handshake timed out"))??;
    Ok(Box::new(stream))
}

/// The TLS client every `rtmps://` dial uses: TLS 1.2 or 1.3 on aws-lc-rs,
/// the server verified by the platform's verifier (on macOS, the system trust
/// store and its revocation checks). Built once.
fn system_tls() -> Result<Arc<rustls::ClientConfig>, String> {
    use rustls_platform_verifier::BuilderVerifierExt;
    static CONFIG: std::sync::OnceLock<Result<Arc<rustls::ClientConfig>, String>> =
        std::sync::OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
            rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| format!("TLS: {e}"))?
                .with_platform_verifier()
                .map_err(|e| format!("TLS: the system trust store: {e}"))
                .map(|b| Arc::new(b.with_no_client_auth()))
        })
        .clone()
}

async fn sleep_or_shutdown(
    shutdown: &Arc<tokio::sync::Notify>,
    closed: &Arc<AtomicBool>,
    pause: Duration,
) {
    tokio::select! {
        _ = tokio::time::sleep(pause) => {}
        _ = until_closed(shutdown, closed) => {}
    }
}

/// Resolves once shutdown is signalled: on the notify edge, or — if that
/// edge landed while nobody was waiting — on the level flag within 50 ms.
async fn until_closed(shutdown: &Arc<tokio::sync::Notify>, closed: &Arc<AtomicBool>) {
    loop {
        if closed.load(Ordering::SeqCst) {
            return;
        }
        tokio::select! {
            _ = shutdown.notified() => return,
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
        }
    }
}

/// Drop everything queued during an outage (counted as shed AND debited —
/// the bytes were credited at send, so dropping without debiting would leak
/// the counter and lie `streamBufferMs` upward): the peer gets the live edge,
/// not ancient airtime.
fn drain_stale(
    rx: &mut tokio::sync::mpsc::Receiver<PublishFrame>,
    buffered: &Arc<AtomicUsize>,
    shed: &Arc<AtomicU64>,
) {
    let mut n = 0u64;
    let mut bytes = 0usize;
    while let Ok(frame) = rx.try_recv() {
        n += 1;
        bytes += frame.payload.len();
    }
    if n > 0 {
        shed.fetch_add(n, Ordering::SeqCst);
        debit(buffered, bytes);
    }
}

/// Admit `len` bytes into the publisher's accounting around `send`, the
/// channel hand-off: the credit lands BEFORE the frame can reach the task, and
/// a frame the channel refuses is refunded.
///
/// The order is the point (determinism item 11). Credited after a successful
/// `try_send`, a frame the task received, wrote and debited first was debited
/// against a counter that did not yet hold it: [`debit`]'s clamp took off
/// nothing, the late credit then stayed, and `streamBufferMs` read that frame
/// high for the life of the publisher (CI run 44282172045: 60,005 bytes,
/// 78.3355 ms, left after the peer had drained).
fn admit<E>(
    buffered: &AtomicUsize,
    len: usize,
    send: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    buffered.fetch_add(len, Ordering::SeqCst);
    let sent = send();
    if sent.is_err() {
        // Never in the channel, so never debited: this credit is still whole.
        buffered.fetch_sub(len, Ordering::SeqCst);
    }
    sent
}

/// The task's side of [`admit`]: `len` bytes left our hands (written, failed,
/// abandoned or drained stale). Clamped so the counter can never wrap below
/// zero; with the credit admitted first the clamp never has to act.
fn debit(buffered: &AtomicUsize, len: usize) {
    buffered.fetch_sub(len.min(buffered.load(Ordering::SeqCst)), Ordering::SeqCst);
}

#[derive(Debug, PartialEq, Eq)]
enum LoopEnd {
    Transport,
    Shutdown,
}

/// A dialog-established live transport: the socket, the outbound chunk size
/// (default 128, raised by the server's Set Chunk Size), and the stream id
/// `createStream` returned (media + publish ride on it).
struct LiveTransport {
    stream: RtmpStream,
    /// The dialog's reader, carried into the live loop: the server's chunk
    /// streams continue (fmt 1–3 headers lean on this history, and its
    /// announced chunk size stays in force).
    reader: ChunkReader,
    out_chunk_size: usize,
    stream_id: u32,
}

/// What the live loop must act on from the server's side of the socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PeerControl {
    /// User Control PingRequest: echo the timestamp in a PingResponse.
    Ping(u32),
}

/// Offer a ping to the live loop without ever blocking the read side.
/// Pings coalesce: while one is already pending, further PingRequests are
/// dropped (a later one is queued once the live loop takes the pending
/// ping and clears `pending`) — the peer only needs a timely Pong, and a
/// flooding peer must not grow the queue. Returns false only when the
/// receiver is gone (the connection is ending anyway).
fn offer_ping(tx: &tokio::sync::mpsc::Sender<PeerControl>, pending: &AtomicBool, ts: u32) -> bool {
    if pending.swap(true, Ordering::SeqCst) {
        return true;
    }
    match tx.try_send(PeerControl::Ping(ts)) {
        Ok(()) => true,
        Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
            pending.store(false, Ordering::SeqCst);
            true
        }
        Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => false,
    }
}

/// Classify one complete inbound message. Everything the live loop need not
/// act on — acknowledgements, window sizes, onStatus — is `None`. (Set Chunk
/// Size is applied inside [`ChunkReader`], where it governs parsing.)
fn peer_control(msg: &InMessage) -> Option<PeerControl> {
    if msg.msg_type == MSG_USER_CONTROL && msg.payload.len() >= 6 {
        let event = u16::from_be_bytes([msg.payload[0], msg.payload[1]]);
        if event == UC_PING_REQUEST {
            let ts = u32::from_be_bytes([
                msg.payload[2],
                msg.payload[3],
                msg.payload[4],
                msg.payload[5],
            ]);
            return Some(PeerControl::Ping(ts));
        }
    }
    None
}

/// Pump queued frames onto the socket until the peer goes away or shutdown
/// fires. Debits `buffered` on every write (credited at send) so the counter
/// is admitted-but-unwritten, exact.
///
/// The socket is split: the read half runs the dialog's [`ChunkReader`] for
/// the connection's whole life, so the server's messages are parsed as
/// messages — chunk history, chunk size and all — rather than guessed at from
/// raw reads. Pings are answered (nginx-rtmp drops a publisher that does
/// not); EOF or a parse failure ends the connection and the task redials.
/// PR #30's first loop discarded whatever one `try_read` returned, answered
/// nothing, and adopted any 16-byte read that looked like Set Chunk Size as
/// its own OUTBOUND size.
async fn live_loop(
    live: &mut LiveTransport,
    rx: &mut tokio::sync::mpsc::Receiver<PublishFrame>,
    buffered: &Arc<AtomicUsize>,
    shutdown: &Arc<tokio::sync::Notify>,
    closed: &Arc<AtomicBool>,
) -> LoopEnd {
    let LiveTransport {
        stream,
        reader,
        out_chunk_size,
        stream_id,
    } = live;
    let (out_chunk_size, stream_id) = (*out_chunk_size, *stream_id);
    // Either transport splits alike: the read side keeps parsing the server's
    // messages while frames go out (a TLS stream's halves share its session).
    let (mut rd, mut wr) = tokio::io::split(&mut **stream);
    let (ctl_tx, mut ctl_rx) = tokio::sync::mpsc::channel::<PeerControl>(PEER_CONTROL_BOUND);
    let ping_pending = Arc::new(AtomicBool::new(false));
    // The read side: one future for the connection's life (never recreated
    // per select iteration, so no partially read chunk is ever dropped).
    let read_side = async {
        loop {
            match reader.next_message(&mut rd, shutdown).await {
                Ok(msg) => {
                    if let Some(PeerControl::Ping(ts)) = peer_control(&msg) {
                        if !offer_ping(&ctl_tx, &ping_pending, ts) {
                            return;
                        }
                    }
                }
                Err(_) => return,
            }
        }
    };
    tokio::pin!(read_side);
    // Level-triggered shutdown: `Notify` is edge-triggered (a notify that
    // lands between select iterations is lost), while the `closed` flag set
    // by the shutdown watcher is level state. The sleep branch re-checks it
    // every 50 ms so a lost notify still exits well inside the stop timeout;
    // the write below is likewise shutdown-cancellable so a stalled peer's
    // backlog cannot hold the task past the bound.
    loop {
        if closed.load(Ordering::SeqCst) {
            return LoopEnd::Shutdown;
        }
        tokio::select! {
            _ = shutdown.notified() => return LoopEnd::Shutdown,
            // The read side ends only on EOF, a read error or a parse
            // failure: the connection is over either way.
            _ = &mut read_side => {
                return if closed.load(Ordering::SeqCst) {
                    LoopEnd::Shutdown
                } else {
                    LoopEnd::Transport
                };
            }
            Some(PeerControl::Ping(ts)) = ctl_rx.recv() => {
                // Taking the ping reopens the coalescing slot before the
                // (possibly slow) Pong write.
                ping_pending.store(false, Ordering::SeqCst);
                let mut pong = UC_PING_RESPONSE.to_be_bytes().to_vec();
                pong.extend_from_slice(&ts.to_be_bytes());
                let write = tokio::select! {
                    res = write_chunked(
                        &mut wr,
                        CSID_PROTOCOL,
                        0,
                        MSG_USER_CONTROL,
                        0,
                        &pong,
                        out_chunk_size,
                    ) => Some(res),
                    _ = shutdown.notified() => None,
                };
                match write {
                    None => return LoopEnd::Shutdown,
                    Some(Err(_)) => return LoopEnd::Transport,
                    Some(Ok(())) => {}
                }
            }
            res = rx.recv() => {
                let Some(frame) = res else {
                    return LoopEnd::Shutdown;
                };
                let len = frame.payload.len();
                let csid = if frame.kind == MSG_VIDEO { CSID_VIDEO } else { CSID_AUDIO };
                let write = tokio::select! {
                    res = write_media(
                        &mut wr,
                        csid,
                        frame.ts_ms,
                        frame.kind,
                        stream_id,
                        &frame.payload,
                        out_chunk_size,
                    ) => Some(res),
                    _ = shutdown.notified() => None,
                };
                // Debit on write, on failure, OR on shutdown-abandon: the
                // bytes left our hands either way (failure redials and
                // re-announces from the seq cache; abandon closes the
                // socket). Never leak the counter upward.
                debit(buffered, len);
                match write {
                    None => return LoopEnd::Shutdown,
                    Some(Err(_)) => return LoopEnd::Transport,
                    Some(Ok(())) => {}
                }
            }
            // Level-triggered backstop: if the edge notify above was lost
            // between iterations, this re-checks the flag the shutdown
            // watcher sets — bounded 50 ms granularity, far inside the stop
            // timeout.
            _ = tokio::time::sleep(Duration::from_millis(50)) => {
                if closed.load(Ordering::SeqCst) {
                    return LoopEnd::Shutdown;
                }
            }
        }
    }
}

/// Write one RTMP message, chunked at `chunk_size`: first chunk fmt=0 with
/// the full message header, continuations fmt=3 (basic header only).
///
/// The message is built whole and written with one `write_all`, then flushed
/// (build order B1). Over TLS every write is its own record, so writing each
/// chunk header apart (the earlier form) sent a 1-byte record per 4096-byte
/// chunk; and a TLS stream may hold bytes until flushed. Over TCP the flush
/// is a no-op.
async fn write_chunked<W: tokio::io::AsyncWrite + Unpin>(
    stream: &mut W,
    csid: u32,
    timestamp: u32,
    msg_type: u8,
    stream_id: u32,
    payload: &[u8],
    chunk_size: usize,
) -> std::io::Result<()> {
    let out = chunk_message(csid, timestamp, msg_type, stream_id, payload, chunk_size);
    stream.write_all(&out).await?;
    stream.flush().await
}

/// One RTMP message as chunks: the bytes [`write_chunked`] writes.
fn chunk_message(
    csid: u32,
    timestamp: u32,
    msg_type: u8,
    stream_id: u32,
    payload: &[u8],
    chunk_size: usize,
) -> Vec<u8> {
    let chunk_size = chunk_size.max(1);
    let extended = timestamp >= 0xFF_FF_FF;
    let chunks = payload.len().div_ceil(chunk_size).max(1);
    let mut out = Vec::with_capacity(payload.len() + 15 + chunks * 8);
    let mut offset = 0usize;
    let mut first = true;
    while offset < payload.len() || (payload.is_empty() && first) {
        let take = (payload.len() - offset).min(chunk_size);
        if first {
            out.extend_from_slice(&encode_basic_header(0, csid));
            let ts_field = if extended { 0xFF_FF_FF } else { timestamp };
            let len = payload.len() as u32;
            out.extend_from_slice(&ts_field.to_be_bytes()[1..4]);
            out.extend_from_slice(&len.to_be_bytes()[1..4]);
            out.push(msg_type);
            out.extend_from_slice(&stream_id.to_le_bytes());
            if extended {
                out.extend_from_slice(&timestamp.to_be_bytes());
            }
            first = false;
        } else {
            // RTMP §5.3.1.3: when the message header carried the 0xFFFFFF
            // escape, EVERY Type 3 continuation of that message repeats the
            // 4-byte extended timestamp. PR #30's first writer omitted it, so
            // past 0xFFFFFF ms (4 h 39 m 37 s on one connection) every
            // chunked frame was malformed: a conforming reader took the next
            // four payload bytes as the timestamp and desynchronised.
            out.extend_from_slice(&encode_basic_header(3, csid));
            if extended {
                out.extend_from_slice(&timestamp.to_be_bytes());
            }
        }
        if take > 0 {
            out.extend_from_slice(&payload[offset..offset + take]);
            offset += take;
        } else {
            break;
        }
    }
    out
}

fn encode_basic_header(fmt: u8, csid: u32) -> Vec<u8> {
    if csid < 64 {
        vec![(fmt << 6) | (csid as u8)]
    } else if csid < 320 {
        vec![(fmt << 6), (csid - 64) as u8]
    } else {
        let v = csid - 64;
        vec![(fmt << 6) | 1, (v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8]
    }
}

async fn write_media<W: tokio::io::AsyncWrite + Unpin>(
    stream: &mut W,
    csid: u32,
    timestamp: u32,
    kind: u8,
    stream_id: u32,
    payload: &[u8],
    chunk_size: usize,
) -> std::io::Result<()> {
    write_chunked(
        stream, csid, timestamp, kind, stream_id, payload, chunk_size,
    )
    .await
}

// ---------------------------------------------------------------------------
// AMF0 (minimal: encode String/Number/Bool/Null/Object for invokes; decode
// String/Number/Bool/Null/Object/ECMA for _result/onStatus).
// ---------------------------------------------------------------------------

fn amf0_string(s: &str) -> Vec<u8> {
    let mut out = vec![0x02];
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
    out
}

fn amf0_number(n: f64) -> Vec<u8> {
    let mut out = vec![0x00];
    out.extend_from_slice(&n.to_be_bytes());
    out
}

fn amf0_bool(b: bool) -> Vec<u8> {
    vec![0x01, u8::from(b)]
}

fn amf0_null() -> Vec<u8> {
    vec![0x05]
}

fn amf0_object(props: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0x03];
    for (k, v) in props {
        out.extend_from_slice(&(k.len() as u16).to_be_bytes());
        out.extend_from_slice(k.as_bytes());
        out.extend_from_slice(v);
    }
    out.extend_from_slice(&[0x00, 0x00, 0x09]);
    out
}

fn amf0_invoke(name: &str, trans: f64, props: Vec<u8>, args: Vec<u8>) -> Vec<u8> {
    let mut out = amf0_string(name);
    out.extend_from_slice(&amf0_number(trans));
    out.extend_from_slice(&props);
    out.extend_from_slice(&args);
    out
}

#[derive(Debug)]
#[allow(dead_code)]
enum Amf0 {
    Number(f64),
    Bool(bool),
    String(String),
    Object(Vec<(String, Amf0)>),
    Null,
    Undefined,
}

fn amf0_decode(buf: &[u8], pos: usize) -> Result<(Amf0, usize), String> {
    amf0_decode_at(buf, pos, 0)
}

fn amf0_decode_at(buf: &[u8], mut pos: usize, depth: usize) -> Result<(Amf0, usize), String> {
    if depth > MAX_AMF0_DEPTH {
        return Err(format!("amf0: nesting deeper than {MAX_AMF0_DEPTH}"));
    }
    let t = *buf.get(pos).ok_or("amf0: truncated type")?;
    pos += 1;
    match t {
        0x00 => {
            let b: [u8; 8] = buf
                .get(pos..pos + 8)
                .ok_or("amf0: truncated number")?
                .try_into()
                .map_err(|_| "amf0: number slice")?;
            Ok((Amf0::Number(f64::from_be_bytes(b)), pos + 8))
        }
        0x01 => {
            let b = *buf.get(pos).ok_or("amf0: truncated bool")?;
            Ok((Amf0::Bool(b != 0), pos + 1))
        }
        0x02 => {
            let n = u16::from_be_bytes(
                buf.get(pos..pos + 2)
                    .ok_or("amf0: truncated str len")?
                    .try_into()
                    .map_err(|_| "amf0: str len")?,
            ) as usize;
            pos += 2;
            let s = std::str::from_utf8(buf.get(pos..pos + n).ok_or("amf0: truncated str")?)
                .map_err(|_| "amf0: str utf8")?
                .to_string();
            Ok((Amf0::String(s), pos + n))
        }
        0x03 => {
            let mut props = Vec::new();
            loop {
                let n = u16::from_be_bytes(
                    buf.get(pos..pos + 2)
                        .ok_or("amf0: truncated obj key len")?
                        .try_into()
                        .map_err(|_| "amf0: obj key len")?,
                ) as usize;
                pos += 2;
                if n == 0 {
                    let end = *buf.get(pos).ok_or("amf0: truncated obj end")?;
                    pos += 1;
                    if end == 0x09 {
                        break;
                    }
                    return Err("amf0: bad object end".into());
                }
                let k = std::str::from_utf8(buf.get(pos..pos + n).ok_or("amf0: truncated key")?)
                    .map_err(|_| "amf0: key utf8")?
                    .to_string();
                pos += n;
                let (v, np) = amf0_decode_at(buf, pos, depth + 1)?;
                pos = np;
                props.push((k, v));
            }
            Ok((Amf0::Object(props), pos))
        }
        0x05 | 0x06 => Ok((Amf0::Null, pos)),
        0x08 => {
            let _count = u32::from_be_bytes(
                buf.get(pos..pos + 4)
                    .ok_or("amf0: truncated ecma count")?
                    .try_into()
                    .map_err(|_| "amf0: ecma count")?,
            );
            pos += 4;
            let mut props = Vec::new();
            loop {
                let n = u16::from_be_bytes(
                    buf.get(pos..pos + 2)
                        .ok_or("amf0: truncated ecma key len")?
                        .try_into()
                        .map_err(|_| "amf0: ecma key len")?,
                ) as usize;
                pos += 2;
                if n == 0 {
                    let end = *buf.get(pos).ok_or("amf0: truncated ecma end")?;
                    pos += 1;
                    if end == 0x09 {
                        break;
                    }
                    return Err("amf0: bad ecma end".into());
                }
                let k = std::str::from_utf8(buf.get(pos..pos + n).ok_or("amf0: truncated key")?)
                    .map_err(|_| "amf0: key utf8")?
                    .to_string();
                pos += n;
                let (v, np) = amf0_decode_at(buf, pos, depth + 1)?;
                pos = np;
                props.push((k, v));
            }
            Ok((Amf0::Object(props), pos))
        }
        0x0C => {
            let n = u32::from_be_bytes(
                buf.get(pos..pos + 4)
                    .ok_or("amf0: truncated longstr len")?
                    .try_into()
                    .map_err(|_| "amf0: longstr len")?,
            ) as usize;
            pos += 4;
            let s = std::str::from_utf8(buf.get(pos..pos + n).ok_or("amf0: truncated longstr")?)
                .map_err(|_| "amf0: longstr utf8")?
                .to_string();
            Ok((Amf0::String(s), pos + n))
        }
        other => Err(format!("amf0: unsupported type {other:#x}")),
    }
}

// ---------------------------------------------------------------------------
// Chunk reader (dialog path): reassembles messages split at the negotiated
// inbound chunk size (default 128), fmt 0/1/2/3 + extended timestamps.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct LastHeader {
    timestamp: u32,
    msg_len: usize,
    msg_type: u8,
    stream_id: u32,
    /// The header used the 0xFFFFFF escape, so Type 3 chunks on this chunk
    /// stream carry the 4-byte extended timestamp (RTMP §5.3.1.3).
    ext: bool,
}

struct ChunkReader {
    in_chunk_size: usize,
    last: std::collections::HashMap<u32, LastHeader>,
    partial: std::collections::HashMap<u32, (LastHeader, Vec<u8>)>,
    /// Sum of `partial` buffer lengths, kept exact at stash/take so the
    /// aggregate inbound cap ([`MAX_INBOUND_PARTIAL_BYTES`]) is one compare.
    partial_bytes: usize,
}

#[derive(Debug)]
#[allow(dead_code)]
struct InMessage {
    #[allow(dead_code)]
    csid: u32,
    timestamp: u32,
    msg_type: u8,
    stream_id: u32,
    payload: Vec<u8>,
}

impl ChunkReader {
    fn new() -> Self {
        Self {
            in_chunk_size: DEFAULT_CHUNK_SIZE,
            last: std::collections::HashMap::new(),
            partial: std::collections::HashMap::new(),
            partial_bytes: 0,
        }
    }

    /// Park an incomplete message, unless doing so would breach the
    /// aggregate inbound cap. A refusal ends the connection (the caller
    /// redials with a fresh reader); nothing is stashed.
    fn stash_partial(&mut self, csid: u32, hdr: LastHeader, buf: Vec<u8>) -> Result<(), RtmpError> {
        // Debit any entry this stash replaces, so the counter stays the
        // exact sum of parked buffers even if a caller stashes one csid
        // twice without an intervening take.
        let replacing = self.partial.get(&csid).map(|(_, b)| b.len()).unwrap_or(0);
        if self.partial_bytes - replacing + buf.len() > MAX_INBOUND_PARTIAL_BYTES {
            return Err(RtmpError::Protocol(format!(
                "inbound partial messages exceed {MAX_INBOUND_PARTIAL_BYTES} bytes in aggregate"
            )));
        }
        self.partial_bytes = self.partial_bytes - replacing + buf.len();
        self.partial.insert(csid, (hdr, buf));
        Ok(())
    }

    /// Resume an incomplete message, debiting its bytes from the aggregate.
    fn take_partial(&mut self, csid: u32) -> Option<(LastHeader, Vec<u8>)> {
        let taken = self.partial.remove(&csid);
        if let Some((_, buf)) = &taken {
            self.partial_bytes -= buf.len();
        }
        taken
    }

    async fn next_message<R: tokio::io::AsyncRead + Unpin>(
        &mut self,
        stream: &mut R,
        shutdown: &Arc<tokio::sync::Notify>,
    ) -> Result<InMessage, RtmpError> {
        loop {
            let fmt_csid = read_byte(stream, shutdown).await?;
            let fmt = fmt_csid >> 6;
            let mut csid = (fmt_csid & 0x3F) as u32;
            if csid == 0 {
                csid = read_byte(stream, shutdown).await? as u32 + 64;
            } else if csid == 1 {
                let a = read_byte(stream, shutdown).await? as u32;
                let b = read_byte(stream, shutdown).await? as u32;
                csid = a + b * 256 + 64;
            }
            let prev = self.last.get(&csid).cloned();
            let (timestamp, msg_len, msg_type, stream_id) = match fmt {
                0 => {
                    let ts = read_u24(stream, shutdown).await?;
                    let len = read_u24(stream, shutdown).await? as usize;
                    let typ = read_byte(stream, shutdown).await?;
                    let sid = read_u32_le(stream, shutdown).await?;
                    let ext = ts == 0xFF_FF_FF;
                    let ts = if ext {
                        read_u32_be(stream, shutdown).await?
                    } else {
                        ts
                    };
                    self.last.insert(
                        csid,
                        LastHeader {
                            timestamp: ts,
                            msg_len: len,
                            msg_type: typ,
                            stream_id: sid,
                            ext,
                        },
                    );
                    (ts, len, typ, sid)
                }
                1 => {
                    let delta = read_u24(stream, shutdown).await?;
                    let len = read_u24(stream, shutdown).await? as usize;
                    let typ = read_byte(stream, shutdown).await?;
                    let p =
                        prev.ok_or_else(|| RtmpError::Protocol("fmt=1 with no history".into()))?;
                    let ext = delta == 0xFF_FF_FF;
                    let ts = if ext {
                        read_u32_be(stream, shutdown).await?
                    } else {
                        p.timestamp.wrapping_add(delta)
                    };
                    self.last.insert(
                        csid,
                        LastHeader {
                            timestamp: ts,
                            msg_len: len,
                            msg_type: typ,
                            stream_id: p.stream_id,
                            ext,
                        },
                    );
                    (ts, len, typ, p.stream_id)
                }
                2 => {
                    let delta = read_u24(stream, shutdown).await?;
                    let p =
                        prev.ok_or_else(|| RtmpError::Protocol("fmt=2 with no history".into()))?;
                    let ext = delta == 0xFF_FF_FF;
                    let ts = if ext {
                        read_u32_be(stream, shutdown).await?
                    } else {
                        p.timestamp.wrapping_add(delta)
                    };
                    self.last.insert(
                        csid,
                        LastHeader {
                            timestamp: ts,
                            msg_len: p.msg_len,
                            msg_type: p.msg_type,
                            stream_id: p.stream_id,
                            ext,
                        },
                    );
                    (ts, p.msg_len, p.msg_type, p.stream_id)
                }
                3 => {
                    let p =
                        prev.ok_or_else(|| RtmpError::Protocol("fmt=3 with no history".into()))?;
                    if p.ext {
                        // The repeated extended timestamp (RTMP §5.3.1.3).
                        let _ = read_u32_be(stream, shutdown).await?;
                    }
                    (p.timestamp, p.msg_len, p.msg_type, p.stream_id)
                }
                _ => return Err(RtmpError::Protocol("bad fmt".into())),
            };
            if self.last.len() > MAX_INBOUND_CSIDS {
                return Err(RtmpError::Protocol(format!(
                    "too many chunk streams (>{MAX_INBOUND_CSIDS})"
                )));
            }
            // One chunk's worth for this csid.
            let (base, mut buf) = match self.take_partial(csid) {
                Some((h, b)) => (Some(h), b),
                None => (None, Vec::new()),
            };
            let want_total = if let Some(b) = &base {
                b.msg_len
            } else {
                msg_len
            };
            let have = buf.len();
            let remaining = want_total.saturating_sub(have);
            let take = remaining.min(self.in_chunk_size);
            if take > 0 {
                let mut chunk = vec![0u8; take];
                read_exact(stream, shutdown, &mut chunk).await?;
                buf.extend_from_slice(&chunk);
            }
            if buf.len() < want_total {
                let hdr = base.unwrap_or(LastHeader {
                    timestamp,
                    msg_len,
                    msg_type,
                    stream_id,
                    ext: false,
                });
                self.stash_partial(csid, hdr, buf)?;
                continue;
            }
            // Complete message.
            if msg_type == MSG_SET_CHUNK_SIZE && buf.len() >= 4 {
                let size = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
                if (1..=65536).contains(&size) {
                    self.in_chunk_size = size;
                }
                continue;
            }
            return Ok(InMessage {
                csid,
                timestamp,
                msg_type,
                stream_id,
                payload: buf,
            });
        }
    }
}

async fn read_byte<R: tokio::io::AsyncRead + Unpin>(
    stream: &mut R,
    shutdown: &Arc<tokio::sync::Notify>,
) -> Result<u8, RtmpError> {
    let mut b = [0u8; 1];
    read_exact(stream, shutdown, &mut b).await?;
    Ok(b[0])
}

async fn read_u24<R: tokio::io::AsyncRead + Unpin>(
    stream: &mut R,
    shutdown: &Arc<tokio::sync::Notify>,
) -> Result<u32, RtmpError> {
    let mut b = [0u8; 3];
    read_exact(stream, shutdown, &mut b).await?;
    Ok(((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32)
}

async fn read_u32_be<R: tokio::io::AsyncRead + Unpin>(
    stream: &mut R,
    shutdown: &Arc<tokio::sync::Notify>,
) -> Result<u32, RtmpError> {
    let mut b = [0u8; 4];
    read_exact(stream, shutdown, &mut b).await?;
    Ok(u32::from_be_bytes(b))
}

async fn read_u32_le<R: tokio::io::AsyncRead + Unpin>(
    stream: &mut R,
    shutdown: &Arc<tokio::sync::Notify>,
) -> Result<u32, RtmpError> {
    let mut b = [0u8; 4];
    read_exact(stream, shutdown, &mut b).await?;
    Ok(u32::from_le_bytes(b))
}

/// TCP connect is done by the caller; this runs the handshake + dialog and
/// returns the live transport ready for media.
async fn dialog(
    mut stream: RtmpStream,
    url: &RtmpUrl,
    shutdown: &Arc<tokio::sync::Notify>,
) -> Result<LiveTransport, RtmpError> {
    // C0 + C1: version 3, timestamp + zero + 1528 arbitrary bytes.
    let mut c1 = [0u8; 1536];
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u32)
        .unwrap_or(0);
    c1[0..4].copy_from_slice(&now.to_be_bytes());
    for (i, b) in c1[8..].iter_mut().enumerate() {
        // Deterministic filler (no `rand` dep): the handshake needs 1528
        // arbitrary bytes, not entropy.
        *b = (i.wrapping_mul(0x9E) ^ 0x37) as u8;
    }
    write_or_shutdown(&mut stream, shutdown, &[3]).await?;
    write_or_shutdown(&mut stream, shutdown, &c1).await?;
    // S0 + S1 + S2.
    let mut s0 = [0u8; 1];
    let mut s1 = [0u8; 1536];
    let mut s2 = [0u8; 1536];
    read_or_shutdown(&mut stream, shutdown, &mut s0).await?;
    read_or_shutdown(&mut stream, shutdown, &mut s1).await?;
    read_or_shutdown(&mut stream, shutdown, &mut s2).await?;
    if s0[0] != 3 {
        return Err(RtmpError::Protocol("peer is not RTMP (bad version)".into()));
    }
    // S2 SHOULD echo C1 (Adobe simple handshake), but real servers vary —
    // MediaMTX sends zeros — and the echo authenticates nothing (C1 is our
    // own bytes parroted back), so any S2 is accepted. C2 still echoes S1
    // per spec (proven against MediaMTX v1.21.1, see tests/prompt10_rtmp.rs
    // `mediamtx_proof_*`). Both halves are still consumed off the wire.
    let _ = (&c1, &s2);
    // C2: echo S1.
    write_or_shutdown(&mut stream, shutdown, &s1).await?;

    let mut reader = ChunkReader::new();
    // Announce our outbound chunk size before anything is chunked at it
    // (see `OUT_CHUNK_SIZE`): the one place it changes, never from the peer.
    write_chunked(
        &mut stream,
        CSID_PROTOCOL,
        0,
        MSG_SET_CHUNK_SIZE,
        0,
        &(OUT_CHUNK_SIZE as u32).to_be_bytes(),
        DEFAULT_CHUNK_SIZE,
    )
    .await
    .map_err(|e| RtmpError::Io(e.to_string()))?;
    let out_chunk_size = OUT_CHUNK_SIZE;

    // connect(app): tcUrl carries host+port+app; the key is a credential —
    // written inside publish args, never logged.
    let scheme = if url.tls { "rtmps" } else { "rtmp" };
    let tc_url = format!("{scheme}://{}:{}/{}", url.host, url.port, url.app);
    let connect_obj = amf0_object(&[
        ("app", amf0_string(&url.app)),
        ("flashVer", amf0_string("FMLE/3.0 (compatible; NBE)")),
        ("tcUrl", amf0_string(&tc_url)),
        ("fpad", amf0_bool(false)),
        ("capabilities", amf0_number(15.0)),
        ("audioCodecs", amf0_number(10.0)),
        ("videoCodecs", amf0_number(7.0)),
        ("videoFunction", amf0_number(1.0)),
        ("objectEncoding", amf0_number(0.0)),
    ]);
    let connect = amf0_invoke("connect", 1.0, connect_obj, Vec::new());
    write_chunked(
        &mut stream,
        CSID_COMMAND,
        0,
        MSG_COMMAND,
        0,
        &connect,
        out_chunk_size,
    )
    .await
    .map_err(|e| RtmpError::Io(e.to_string()))?;

    // createStream: sent after connect's _result (trans 1). Loop reading
    // control + command until it arrives (MediaMTX interleaves Window Ack,
    // Peer Bandwidth, Set Chunk Size, onBWDone).
    let mut connected = false;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !connected {
        if std::time::Instant::now() > deadline {
            return Err(RtmpError::Protocol("connect: no _result".into()));
        }
        let msg = tokio::select! {
            r = reader.next_message(&mut stream, shutdown) => r?,
            _ = shutdown.notified() => return Err(RtmpError::Io("shutting down".into())),
        };
        if msg.msg_type != MSG_COMMAND {
            continue;
        }
        let (name, trans) = amf0_command_name_trans(&msg.payload)?;
        if name == "_result" && (trans - 1.0).abs() < 1e-6 {
            connected = true;
        } else if name == "_error" {
            return Err(RtmpError::Protocol("CONNECT refused".into()));
        }
    }

    // releaseStream + FCPublish (OBS/ffmpeg shape, trans 0.0 fire-and-forget):
    // real servers bind the stream name here, before any stream exists. The
    // key rides inside, never in logs. Replies (if any) are not waited on —
    // the createStream loop below skips every non-matching command.
    for cmd in ["releaseStream", "FCPublish"] {
        let mut args = amf0_null();
        args.extend_from_slice(&amf0_string(&url.key));
        let invoke = amf0_invoke(cmd, 0.0, args, Vec::new());
        write_chunked(
            &mut stream,
            CSID_COMMAND,
            0,
            MSG_COMMAND,
            0,
            &invoke,
            out_chunk_size,
        )
        .await
        .map_err(|e| RtmpError::Io(e.to_string()))?;
    }

    let create = amf0_invoke("createStream", 2.0, amf0_null(), vec![]);
    write_chunked(
        &mut stream,
        CSID_COMMAND,
        0,
        MSG_COMMAND,
        0,
        &create,
        out_chunk_size,
    )
    .await
    .map_err(|e| RtmpError::Io(e.to_string()))?;

    let mut stream_id: Option<u32> = None;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while stream_id.is_none() {
        if std::time::Instant::now() > deadline {
            return Err(RtmpError::Protocol("createStream: no _result".into()));
        }
        let msg = tokio::select! {
            r = reader.next_message(&mut stream, shutdown) => r?,
            _ = shutdown.notified() => return Err(RtmpError::Io("shutting down".into())),
        };
        if msg.msg_type != MSG_COMMAND {
            continue;
        }
        let (name, trans) = amf0_command_name_trans(&msg.payload)?;
        if name == "_result" && (trans - 2.0).abs() < 1e-6 {
            stream_id = amf0_create_stream_id(&msg.payload);
            if stream_id.is_none() {
                return Err(RtmpError::Protocol("createStream: no stream id".into()));
            }
        } else if name == "_error" {
            return Err(RtmpError::Protocol("createStream refused".into()));
        }
    }
    let stream_id = stream_id.unwrap_or(1);

    // publish(key, live) on the new stream. The key is written, never logged.
    let mut pub_args = amf0_null();
    pub_args.extend_from_slice(&amf0_string(&url.key));
    pub_args.extend_from_slice(&amf0_string("live"));
    let publish = amf0_invoke("publish", 0.0, pub_args, vec![]);
    write_chunked(
        &mut stream,
        CSID_COMMAND,
        0,
        MSG_COMMAND,
        stream_id,
        &publish,
        out_chunk_size,
    )
    .await
    .map_err(|e| RtmpError::Io(e.to_string()))?;

    // Wait briefly for NetStream.Publish.Start (proves the server accepted
    // the key); proceed anyway on timeout — MediaMTX answers within ms, and
    // a slow answer must not fail a publish the server will accept.
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        if std::time::Instant::now() > deadline {
            break;
        }
        let msg = tokio::select! {
            r = reader.next_message(&mut stream, shutdown) => match r {
                Ok(m) => m,
                Err(_) => break,
            },
            _ = shutdown.notified() => return Err(RtmpError::Io("shutting down".into())),
            _ = tokio::time::sleep(Duration::from_millis(50)) => break,
        };
        if msg.msg_type != MSG_COMMAND {
            continue;
        }
        if let Ok((name, _)) = amf0_command_name_trans(&msg.payload) {
            if name == "onStatus" {
                if amf0_payload_contains(&msg.payload, "NetStream.Publish.Start") {
                    break;
                }
                if amf0_payload_contains(&msg.payload, "NetStream.Publish.BadName")
                    || amf0_payload_contains(&msg.payload, "NetStream.Publish.Denied")
                {
                    return Err(RtmpError::Protocol("PUBLISH refused".into()));
                }
            } else if name == "_error" {
                return Err(RtmpError::Protocol("PUBLISH refused".into()));
            }
        }
    }

    Ok(LiveTransport {
        stream,
        reader,
        out_chunk_size,
        stream_id,
    })
}

fn amf0_command_name_trans(payload: &[u8]) -> Result<(String, f64), RtmpError> {
    let (name, pos) =
        amf0_decode(payload, 0).map_err(|e| RtmpError::Protocol(format!("amf0 name: {e}")))?;
    let name = match name {
        Amf0::String(s) => s,
        _ => {
            return Err(RtmpError::Protocol(
                "amf0: command name not a string".into(),
            ))
        }
    };
    let (trans, _) =
        amf0_decode(payload, pos).map_err(|e| RtmpError::Protocol(format!("amf0 trans: {e}")))?;
    let trans = match trans {
        Amf0::Number(n) => n,
        _ => return Err(RtmpError::Protocol("amf0: trans not a number".into())),
    };
    let _ = pos;
    Ok((name, trans))
}

fn amf0_create_stream_id(payload: &[u8]) -> Option<u32> {
    let mut pos = 0;
    let _ = amf0_decode(payload, pos).ok()?;
    let (name, p1) = amf0_decode(payload, 0).ok()?;
    let _ = name;
    pos = p1;
    let (_, p2) = amf0_decode(payload, pos).ok()?;
    pos = p2;
    let _ = amf0_decode(payload, pos).ok().map(|(_, p)| pos = p);
    // _result layout: [name, trans, props, info]. info (4th value) is the
    // stream id number for createStream.
    let mut idx = 0;
    let mut at = 0;
    while idx < 4 {
        let (v, np) = amf0_decode(payload, at).ok()?;
        if idx == 3 {
            if let Amf0::Number(n) = v {
                return Some(n as u32);
            }
            return None;
        }
        at = np;
        idx += 1;
    }
    None
}

fn amf0_payload_contains(payload: &[u8], needle: &str) -> bool {
    // AMF0 strings ride length-prefixed, so a raw substring search is exact
    // enough for status codes (they appear verbatim as string values).
    if payload.len() < needle.len() {
        return false;
    }
    payload
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

async fn write_or_shutdown<W: tokio::io::AsyncWrite + Unpin>(
    stream: &mut W,
    shutdown: &Arc<tokio::sync::Notify>,
    bytes: &[u8],
) -> Result<(), RtmpError> {
    // Flushed: a TLS stream may hold written bytes in its session until
    // flushed, and the dialog then waits on the server's answer to them.
    let write = async {
        stream.write_all(bytes).await?;
        stream.flush().await
    };
    tokio::select! {
        res = write => res.map_err(|e| RtmpError::Io(e.to_string())),
        _ = shutdown.notified() => Err(RtmpError::Io("shutting down".into())),
    }
}

async fn read_or_shutdown<R: tokio::io::AsyncRead + Unpin>(
    stream: &mut R,
    shutdown: &Arc<tokio::sync::Notify>,
    buf: &mut [u8],
) -> Result<(), RtmpError> {
    tokio::select! {
        res = stream.read_exact(buf) => {
            res.map_err(|e| RtmpError::Io(e.to_string()))?;
            Ok(())
        }
        _ = shutdown.notified() => Err(RtmpError::Io("shutting down".into())),
    }
}

async fn read_exact<R: tokio::io::AsyncRead + Unpin>(
    stream: &mut R,
    shutdown: &Arc<tokio::sync::Notify>,
    buf: &mut [u8],
) -> Result<(), RtmpError> {
    read_or_shutdown(stream, shutdown, buf).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_loopback_publish_targets() {
        let u = parse_rtmp_url("rtmp://127.0.0.1:19350/live/key-one").unwrap();
        assert_eq!(u.host, "127.0.0.1");
        assert_eq!(u.port, 19350);
        assert_eq!(u.app, "live");
        assert_eq!(u.key, "key-one");
    }

    /// The §10.1 `streamTransportState` tokens (SPEC v0.4.6) — the sibling of
    /// `tap_path::path_tokens_are_stable` / `reason_tokens_are_stable`.
    ///
    /// `"live"`, `"reconnecting"` and `"closed"` are normative wire tokens as
    /// of v0.4.6. They come from [`PublisherState::as_str`], an explicit map,
    /// so a variant rename is a compile error in the map rather than a silent
    /// wire change; what this pins is the spelling, and a respelled token
    /// fails here. The session-less arms are checked through a real tick: the
    /// stub before any stream has opened, `"closed"` after one has.
    #[test]
    fn transport_tokens_are_stable() {
        assert_eq!(PublisherState::Live.as_str(), "live");
        assert_eq!(PublisherState::Reconnecting.as_str(), "reconnecting");
        assert_eq!(PublisherState::Closed.as_str(), "closed");
        // §10.1.1: the stub must not be a legal value, or "never streamed"
        // would read as a transport state.
        for s in [
            PublisherState::Live,
            PublisherState::Reconnecting,
            PublisherState::Closed,
        ] {
            assert_ne!(s.as_str(), nbe_protocol::tap_none());
        }

        let tick = |state: &crate::state::EngineState| {
            let nbe_protocol::EngineFrame::EngineTelemetry { fields, .. } =
                crate::telemetry::build_tick(state)
            else {
                panic!("telemetry");
            };
            fields.stream_transport_state
        };
        let state = crate::state::EngineState::new(30);
        assert_eq!(tick(&state), "none", "no stream has started: the stub");
        state
            .stream_transport_opened
            .store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(
            tick(&state),
            "closed",
            "a stream has opened and its session is gone: the socket is closed"
        );
    }

    #[test]
    fn default_port_is_1935() {
        let u = parse_rtmp_url("rtmp://example/live/key").unwrap();
        assert_eq!(u.port, 1935);
    }

    #[test]
    fn refuses_non_rtmp_and_keyless_targets() {
        assert!(parse_rtmp_url("http://x/live/k").is_err());
        assert!(parse_rtmp_url("rtmp://hostonly").is_err());
        assert!(parse_rtmp_url("rtmp://h/app").is_err());
        assert!(parse_rtmp_url("rtmp://h//key").is_err());
    }

    #[test]
    fn sequence_headers_identify_h264_and_aac() {
        assert!(video_sequence_header().starts_with(&[0x17, 0x00]));
        assert!(audio_sequence_header().starts_with(&[0xAF, 0x00]));
    }

    #[test]
    fn buffer_ms_divides_bytes_by_the_envelope() {
        assert_eq!(ENVELOPE_BITRATE_BPS, 8_192_000);
        let bytes = 1_024_000usize;
        let ms = bytes as f64 * 8000.0 / ENVELOPE_BITRATE_BPS as f64;
        assert!(
            (ms - 1000.0).abs() < 1e-6,
            "1_024_000 bytes at 8.192 Mbps is 1 s"
        );
    }

    /// One test frame of CI run 44282172045: a 5-byte FLV video header and
    /// 60,000 bytes of picture, the 78.3355 ms that stayed counted.
    const FRAME: usize = 60_005;

    /// Determinism item 11. The publisher task wins the race: it receives the
    /// frame, writes it and debits it before the sender's hand-off returns.
    /// The counter must still read zero once the frame is written.
    #[test]
    fn a_frame_written_before_its_send_returns_is_not_left_counted() {
        let buffered = AtomicUsize::new(0);
        let sent = admit(&buffered, FRAME, || {
            // The task's whole turn, inside the hand-off: received, written,
            // debited exactly as the live loop debits.
            debit(&buffered, FRAME);
            Ok::<(), ()>(())
        });
        assert_eq!(sent, Ok(()));
        assert_eq!(
            buffered.load(Ordering::SeqCst),
            0,
            "a frame the task wrote before the send returned is left counted"
        );
    }

    /// A frame the channel refuses (full or closed) was never queued, so its
    /// credit is taken back: the counter reads what it read before.
    #[test]
    fn a_frame_the_channel_refuses_is_refunded() {
        let buffered = AtomicUsize::new(FRAME);
        let sent = admit(&buffered, FRAME, || Err::<(), &str>("full"));
        assert_eq!(sent, Err("full"));
        assert_eq!(buffered.load(Ordering::SeqCst), FRAME);
    }

    /// A frame still in the channel counts: admitted, not yet written.
    #[test]
    fn a_frame_still_queued_counts() {
        let buffered = AtomicUsize::new(0);
        assert_eq!(admit(&buffered, FRAME, || Ok::<(), ()>(())), Ok(()));
        assert_eq!(buffered.load(Ordering::SeqCst), FRAME);
        debit(&buffered, FRAME);
        assert_eq!(buffered.load(Ordering::SeqCst), 0);
    }

    /// `depth` nested AMF0 objects `{a: {a: ... null}}`, well-formed.
    fn nested_amf0(depth: usize) -> Vec<u8> {
        let mut b = Vec::new();
        for _ in 0..depth {
            b.push(0x03);
            b.extend([0, 1]);
            b.push(b'a');
        }
        b.push(0x05); // null: the innermost value
        for _ in 0..depth {
            b.extend([0, 0, 9]);
        }
        b
    }

    #[test]
    fn amf0_nesting_beyond_the_cap_is_refused() {
        let err = amf0_decode(&nested_amf0(100), 0).unwrap_err();
        assert!(
            err.contains("nesting"),
            "expected a nesting refusal, got: {err}"
        );
        // The boundary itself: one level past the cap is already refused,
        // so raising the constant cannot pass silently.
        assert!(amf0_decode(&nested_amf0(17), 0).is_err());
    }

    #[test]
    fn amf0_nesting_at_the_cap_parses() {
        assert!(amf0_decode(&nested_amf0(16), 0).is_ok());
    }

    /// A peer opening chunk streams without bound grows `last` (and, with
    /// payloads, `partial`) without bound. 257 distinct csids with 1-byte
    /// messages: the first 256 are ordinary traffic, the 257th refused.
    #[tokio::test]
    async fn chunk_reader_refuses_too_many_chunk_streams() {
        let (mut tx, mut rx) = tokio::io::duplex(65536);
        let mut bytes = Vec::new();
        for i in 0..257u32 {
            let csid = i + 64;
            if csid < 320 {
                bytes.push(0x00);
                bytes.push((csid - 64) as u8);
            } else {
                bytes.push(0x01);
                bytes.push((csid - 64) as u8);
                bytes.push(((csid - 64) / 256) as u8);
            }
            bytes.extend([0, 0, 0]); // timestamp
            bytes.extend([0, 0, 1]); // msg_len 1
            bytes.push(8); // audio
            bytes.extend([0, 0, 0, 0]); // stream id
            bytes.push(0xAB); // payload
        }
        use tokio::io::AsyncWriteExt as _;
        tx.write_all(&bytes).await.unwrap();
        let shutdown = Arc::new(tokio::sync::Notify::new());
        let mut reader = ChunkReader::new();
        for _ in 0..256 {
            reader.next_message(&mut rx, &shutdown).await.unwrap();
        }
        let err = reader.next_message(&mut rx, &shutdown).await.unwrap_err();
        assert!(
            matches!(&err, RtmpError::Protocol(m) if m.contains("chunk streams")),
            "expected a chunk-stream refusal, got: {err:?}"
        );
    }

    fn partial_hdr() -> LastHeader {
        LastHeader {
            timestamp: 0,
            msg_len: MAX_INBOUND_PARTIAL_BYTES,
            msg_type: 8,
            stream_id: 0,
            ext: false,
        }
    }

    #[test]
    fn chunk_reader_caps_aggregate_partial_bytes_until_a_slot_is_taken() {
        let nine_mib = 9 * 1024 * 1024;
        let mut reader = ChunkReader::new();
        reader
            .stash_partial(64, partial_hdr(), vec![0u8; nine_mib])
            .unwrap();
        let err = reader
            .stash_partial(65, partial_hdr(), vec![0u8; nine_mib])
            .unwrap_err();
        assert!(
            matches!(&err, RtmpError::Protocol(m) if m.contains("partial")),
            "expected an aggregate-partial refusal, got: {err:?}"
        );
        assert_eq!(
            reader.partial_bytes, nine_mib,
            "the refused stash parked nothing"
        );
        // Re-stashing the same csid replaces its parked bytes; the counter
        // must not double-count the overwritten entry.
        reader
            .stash_partial(64, partial_hdr(), vec![0u8; nine_mib])
            .unwrap();
        assert_eq!(
            reader.partial_bytes, nine_mib,
            "a replaced stash double-counted"
        );
        // Resuming (taking) the first partial frees its share of the cap.
        assert!(reader.take_partial(64).is_some());
        reader
            .stash_partial(65, partial_hdr(), vec![0u8; nine_mib])
            .unwrap();
        assert_eq!(reader.partial_bytes, nine_mib);
    }

    #[test]
    fn offer_ping_keeps_at_most_one_ping_pending() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(PEER_CONTROL_BOUND);
        let pending = AtomicBool::new(false);
        assert!(offer_ping(&tx, &pending, 1));
        assert!(
            offer_ping(&tx, &pending, 2),
            "a second ping coalesces, not queues"
        );
        assert_eq!(rx.try_recv(), Ok(PeerControl::Ping(1)));
        assert!(matches!(
            rx.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
        // The live loop taking a ping clears the slot (as its handler does
        // before writing the Pong); the next offer queues again.
        pending.store(false, Ordering::SeqCst);
        assert!(offer_ping(&tx, &pending, 2));
        assert_eq!(rx.try_recv(), Ok(PeerControl::Ping(2)));
    }
}
