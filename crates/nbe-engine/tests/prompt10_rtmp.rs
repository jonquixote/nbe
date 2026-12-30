//! Prompt 10 WU5 (SPEC §9.4, §9.5): RTMP transport, stream thread, survival.
//!
//! Two layers, split by what they need (PR #30 repair round):
//!
//! **Transport + stream thread — runner-independent, exercised on CI.** The
//! handshake, the AMF0 dialog, chunking, the extended timestamp, pings,
//! reconnect, buffer accounting, non-blocking publishes and the bounded stop
//! are properties of the transport, not of an H.264 encoder. PR #30 first
//! gated all thirteen of this suite's tests on the hardware encoder by
//! entering through `stream.start`, so CI (no encoder) exercised one of
//! them. Here they drive the real `PublisherHandle` (and, for audio and the
//! stop path, the real `StreamSession` and its thread) with synthetic
//! payloads, and run everywhere.
//!
//! **Live feed — hardware-gated, skips loudly.** Encoded video needs the
//! encoder and a zero-copy chain. These enter through the REAL directive path
//! (`show.load` → `show.start` → `stream.start`) and drive the REAL render
//! loop (`nbe_engine::tick::run_loop` — the function `main` calls), never a
//! harness imitating it (rule 7). PR #30's first live-feed tests called a
//! helper beside the loop; the loop's own stream leg was never entered.
//!
//! The double speaks REAL RTMP and behaves like a conforming server: it
//! reads the client's chunks at the size the CLIENT announced (never its
//! own), honours the extended timestamp on Type 3 continuations (RTMP
//! §5.3.1.3), announces its own outbound chunk size the way nginx-rtmp
//! (4096) and MediaMTX (65536) do, and can send a PingRequest. PR #30's first
//! double did none of these, which is how three transport bugs passed it.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nbe_engine::directive::DirectiveHandler;
use nbe_engine::record::rtmp::{
    audio_sequence_header, parse_rtmp_url, spawn_publisher, spawn_publisher_with_envelope,
    spawn_publisher_with_tls, video_sequence_header, PublisherHandle, PublisherState,
    ENVELOPE_BITRATE_BPS,
};
use nbe_engine::record::stream::{audio_ts_ms, StreamParams, StreamSession, TeardownMark};
use nbe_engine::render::RenderLoop;
use nbe_engine::state::{EngineState, OutgoingQueue, RecordState, StreamState};
use nbe_protocol::{DirectiveFrame, DirectiveKind, EngineFrame, PROTOCOL_VERSION};

static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

// ---------------------------------------------------------------------------
// Harness.
// ---------------------------------------------------------------------------

fn directive(command: &str, sv: u64, payload: serde_json::Value) -> DirectiveFrame {
    DirectiveFrame {
        v: PROTOCOL_VERSION.into(),
        kind: DirectiveKind::Directive,
        seq: sv,
        state_version: sv,
        command: command.into(),
        target: serde_json::json!({}),
        payload,
    }
}

fn harness_at(rate: u32) -> (Arc<EngineState>, DirectiveHandler, Arc<OutgoingQueue>) {
    let state = Arc::new(EngineState::new(rate));
    let outgoing = Arc::new(OutgoingQueue::default());
    let handler = DirectiveHandler::new(state.clone(), outgoing.clone());
    (state, handler, outgoing)
}

fn harness() -> (Arc<EngineState>, DirectiveHandler, Arc<OutgoingQueue>) {
    harness_at(30)
}

fn acked(outgoing: &OutgoingQueue, sv: u64) -> bool {
    outgoing.drain().into_iter().any(|f| match f {
        EngineFrame::AppliedStateVersion { state_version, .. } => state_version == sv,
        _ => false,
    })
}

/// The render loop for a hardware test, or a loud skip: the live feed needs
/// the encoder AND a zero-copy chain. The returned loop is the one the test
/// ticks — `RenderLoop::new` also publishes the device the chain probe uses.
async fn live_rig_or_skip(state: &Arc<EngineState>) -> Option<RenderLoop> {
    if !nbe_engine::record::encoder_available() {
        eprintln!("SKIP: no hardware H.264 encoder on this machine (SPEC §9.2)");
        return None;
    }
    let render = RenderLoop::new(state.clone()).await.ok()?;
    if !nbe_engine::record::stream::chain_available(&state.render_device()) {
        eprintln!("SKIP: no zero-copy chain on this machine (§0.1 assumption 24)");
        return None;
    }
    Some(render)
}

/// A minimal package whose `outputs.stream` is `stream` (merged over
/// `{ "url": url }`) at `rate` fps.
fn write_package_with(
    url: &str,
    rate: u32,
    stream: serde_json::Value,
) -> (tempfile::TempDir, std::path::PathBuf) {
    let pkg = tempfile::tempdir().expect("package tempdir must succeed");
    std::fs::create_dir_all(pkg.path().join("media")).unwrap();
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        8,
        8,
        image::Rgba([9, 9, 9, 255]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
    .unwrap();
    std::fs::write(pkg.path().join("media/slate.png"), &png).unwrap();
    let mut output = serde_json::json!({ "url": url });
    if let serde_json::Value::Object(extra) = stream {
        for (k, v) in extra {
            output[k] = v;
        }
    }
    std::fs::write(
        pkg.path().join("manifest.json"),
        serde_json::json!({
            "manifestVersion": "0.4",
            "network": { "id": "nbe", "name": "T" },
            "show": {
                "id": "s", "title": "T",
                "video": { "width": 1920, "height": 1080, "frameRate": rate, "colorSpace": "rec709" },
                "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16.0, "truePeakDbtp": -1.5 },
                "fallbackAssetId": "slate",
                "outputs": { "stream": output }
            },
            "assets": [
                { "id": "slate", "kind": "image", "source": "media/slate.png", "format": "png" }
            ],
            "scenes": [{ "id": "SCN_FIXTURE", "elements": [] }],
            "rundown": { "id": "R", "items": [{ "id": "FIXTURE", "kind": "sceneRef", "sceneRef": "SCN_FIXTURE" }] },
            "control": { "bindings": [] }
        })
        .to_string(),
    )
    .unwrap();
    let pkg_path = pkg.path().to_path_buf();
    (pkg, pkg_path)
}

fn write_package(url: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    write_package_with(url, 30, serde_json::json!({}))
}

/// Package variant with a record target: `record` is merged into
/// `outputs.record` beside the tempdir `directory`.
fn write_record_package(
    url: &str,
    record: serde_json::Value,
) -> (tempfile::TempDir, std::path::PathBuf, tempfile::TempDir) {
    let rec = tempfile::tempdir().expect("record tempdir must succeed");
    let (pkg, pkg_path) = write_package(url);
    let manifest_path = pkg_path.join("manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
    let mut out = serde_json::json!({ "directory": rec.path().to_string_lossy() });
    if let serde_json::Value::Object(extra) = record {
        for (k, v) in extra {
            out[k] = v;
        }
    }
    manifest["show"]["outputs"]["record"] = out;
    std::fs::write(&manifest_path, manifest.to_string()).unwrap();
    (pkg, pkg_path, rec)
}

async fn load_and_start(handler: &DirectiveHandler, pkg_path: &std::path::Path) {
    handler
        .apply(&directive(
            "show.load",
            1,
            serde_json::json!({ "packagePath": pkg_path.to_string_lossy() }),
        ))
        .await
        .expect("show.load of the test package must succeed");
    handler
        .apply(&directive("show.start", 2, serde_json::json!({})))
        .await
        .unwrap();
}

fn dropped(state: &Arc<EngineState>) -> u64 {
    state.dropped_frames_total.load(Ordering::SeqCst)
}

fn tick_stream_buffer_ms(state: &Arc<EngineState>) -> f64 {
    match nbe_engine::telemetry::build_tick_for_dir(state, None) {
        EngineFrame::EngineTelemetry { fields, .. } => fields.stream_buffer_ms,
        _ => panic!("build_tick_for_dir must emit engineTelemetry"),
    }
}

/// `streamBaseFrame` as the §10.1 tick carries it (SPEC §10.6, v0.4.42 row 3).
fn tick_stream_base_frame(state: &Arc<EngineState>) -> Option<u64> {
    match nbe_engine::telemetry::build_tick_for_dir(state, None) {
        EngineFrame::EngineTelemetry { fields, .. } => fields.stream_base_frame,
        _ => panic!("build_tick_for_dir must emit engineTelemetry"),
    }
}

/// `streamTransportState` as the §10.1 tick carries it (SPEC v0.4.6).
fn tick_transport_state(state: &Arc<EngineState>) -> String {
    match nbe_engine::telemetry::build_tick_for_dir(state, None) {
        EngineFrame::EngineTelemetry { fields, .. } => fields.stream_transport_state,
        _ => panic!("build_tick_for_dir must emit engineTelemetry"),
    }
}

fn publisher_state_of(state: &Arc<EngineState>) -> PublisherState {
    state
        .stream_session
        .lock()
        .unwrap()
        .as_ref()
        .expect("stream session must be present")
        .publisher_state()
}

async fn poll_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if cond() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    cond()
}

/// Run the production render loop for `frames` ticks, returning the ticks'
/// reports (the loop's timed region per frame).
async fn run_frames(
    render: &mut RenderLoop,
    state: &Arc<EngineState>,
    rate: u32,
    frames: usize,
) -> Vec<nbe_engine::tick::TickReport> {
    let mut reports = Vec::with_capacity(frames);
    nbe_engine::tick::run_loop(render, state, rate, |r| {
        reports.push(*r);
        reports.len() < frames
    })
    .await;
    reports
}

/// Strict unless a GitHub Actions runner (`GITHUB_ACTIONS=true`): the one
/// helper, shared (#84; ruled 2026-11-04, night).
#[path = "common/cea608_receiver.rs"]
mod cea608_receiver;
#[path = "common/machine.rs"]
mod machine;
use machine::on_the_normative_machine;

fn zero_copy_selection() -> nbe_engine::record::tap_path::Selection {
    nbe_engine::record::tap_path::select_stream(true).expect("a chain selects zero-copy")
}

/// A synthetic publisher at `url` (no encoder, no engine): the transport
/// under test on its own.
fn publisher(url: &str) -> PublisherHandle {
    spawn_publisher(parse_rtmp_url(url).expect("test url must parse"))
}

async fn wait_publisher_live(p: &PublisherHandle) -> bool {
    poll_until(Duration::from_secs(5), || {
        p.publisher_state() == PublisherState::Live
    })
    .await
}

/// How many times a refused payload is offered before the test fails (R48's
/// form, `prompt09_session.rs`'s `feed_take`): a count, not a deadline (R39).
const ADMIT_ATTEMPTS: u32 = 5_000;
/// The pause between two offers of a refused payload.
const ADMIT_RETRY_PAUSE: Duration = Duration::from_millis(2);

/// Admit one payload, offering it again while the publisher's queue is full:
/// `try_send` is instant by design and a synchronous test burst can outrun
/// the drain. The NON-blocking property itself is pinned by
/// `publishes_never_block_under_backpressure`. It used to give up after 2 s
/// of wall clock, a limit a stalled runner could reach with the publisher
/// healthy (R39's class, R48's pattern); now a publisher that never drains
/// fails by name after `ADMIT_ATTEMPTS` refusals, and a slow one only
/// lengthens the test.
async fn admit(p: &PublisherHandle, video: bool, payload: Vec<u8>, ts: u32) {
    let mut attempts = 1;
    loop {
        let ok = if video {
            p.try_publish_video(payload.clone(), ts)
        } else {
            p.try_publish_audio(payload.clone(), ts)
        };
        if ok {
            return;
        }
        assert!(
            attempts < ADMIT_ATTEMPTS,
            "payload at ts {ts} was never admitted while Live: refused {ADMIT_ATTEMPTS} times (R48)"
        );
        attempts += 1;
        tokio::time::sleep(ADMIT_RETRY_PAUSE).await;
    }
}

/// A recognisable payload: the FLV tag header then `len` bytes of a pattern
/// seeded by `seed`, so any misalignment in reassembly shows as a mismatch.
fn patterned(header: &[u8], len: usize, seed: u32) -> Vec<u8> {
    let mut out = header.to_vec();
    out.extend((0..len).map(|i| ((i as u32).wrapping_mul(31).wrapping_add(seed) % 251) as u8));
    out
}

// ---------------------------------------------------------------------------
// Minimal AMF0 encode/decode for the double (mirrors the client wire).
// ---------------------------------------------------------------------------

fn dbl_string(s: &str) -> Vec<u8> {
    let mut out = vec![0x02];
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
    out
}

fn dbl_number(n: f64) -> Vec<u8> {
    let mut out = vec![0x00];
    out.extend_from_slice(&n.to_be_bytes());
    out
}

fn dbl_null() -> Vec<u8> {
    vec![0x05]
}

fn dbl_object(props: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0x03];
    for (k, v) in props {
        out.extend_from_slice(&(k.len() as u16).to_be_bytes());
        out.extend_from_slice(k.as_bytes());
        out.extend_from_slice(v);
    }
    out.extend_from_slice(&[0x00, 0x00, 0x09]);
    out
}

#[derive(Debug)]
enum DAmf {
    Number(f64),
    String(String),
    Object(Vec<(String, DAmf)>),
    Null,
}

fn damf_decode(buf: &[u8], mut pos: usize) -> Result<(DAmf, usize), String> {
    let t = *buf.get(pos).ok_or("truncated type")?;
    pos += 1;
    match t {
        0x00 => {
            let b: [u8; 8] = buf
                .get(pos..pos + 8)
                .ok_or("truncated number")?
                .try_into()
                .map_err(|_| "number slice")?;
            Ok((DAmf::Number(f64::from_be_bytes(b)), pos + 8))
        }
        0x01 => {
            let b = *buf.get(pos).ok_or("truncated bool")?;
            Ok((DAmf::Number(if b != 0 { 1.0 } else { 0.0 }), pos + 1))
        }
        0x02 => {
            let n = u16::from_be_bytes(
                buf.get(pos..pos + 2)
                    .ok_or("truncated str len")?
                    .try_into()
                    .map_err(|_| "str len")?,
            ) as usize;
            pos += 2;
            let s = std::str::from_utf8(buf.get(pos..pos + n).ok_or("truncated str")?)
                .map_err(|_| "str utf8")?
                .to_string();
            Ok((DAmf::String(s), pos + n))
        }
        0x03 => {
            let mut props = Vec::new();
            loop {
                let n = u16::from_be_bytes(
                    buf.get(pos..pos + 2)
                        .ok_or("truncated obj key len")?
                        .try_into()
                        .map_err(|_| "obj key len")?,
                ) as usize;
                pos += 2;
                if n == 0 {
                    let end = *buf.get(pos).ok_or("truncated obj end")?;
                    pos += 1;
                    if end == 0x09 {
                        break;
                    }
                    return Err("bad object end".into());
                }
                let k = std::str::from_utf8(buf.get(pos..pos + n).ok_or("truncated key")?)
                    .map_err(|_| "key utf8")?
                    .to_string();
                pos += n;
                let (v, np) = damf_decode(buf, pos)?;
                pos = np;
                props.push((k, v));
            }
            Ok((DAmf::Object(props), pos))
        }
        0x05 | 0x06 => Ok((DAmf::Null, pos)),
        0x08 => {
            pos += 4;
            let mut props = Vec::new();
            loop {
                let n = u16::from_be_bytes(
                    buf.get(pos..pos + 2)
                        .ok_or("truncated ecma key len")?
                        .try_into()
                        .map_err(|_| "ecma key len")?,
                ) as usize;
                pos += 2;
                if n == 0 {
                    let end = *buf.get(pos).ok_or("truncated ecma end")?;
                    pos += 1;
                    if end == 0x09 {
                        break;
                    }
                    return Err("bad ecma end".into());
                }
                let k = std::str::from_utf8(buf.get(pos..pos + n).ok_or("truncated key")?)
                    .map_err(|_| "key utf8")?
                    .to_string();
                pos += n;
                let (v, np) = damf_decode(buf, pos)?;
                pos = np;
                props.push((k, v));
            }
            Ok((DAmf::Object(props), pos))
        }
        0x0C => {
            let n = u32::from_be_bytes(
                buf.get(pos..pos + 4)
                    .ok_or("truncated longstr len")?
                    .try_into()
                    .map_err(|_| "longstr len")?,
            ) as usize;
            pos += 4;
            let s = std::str::from_utf8(buf.get(pos..pos + n).ok_or("truncated longstr")?)
                .map_err(|_| "longstr utf8")?
                .to_string();
            Ok((DAmf::String(s), pos + n))
        }
        other => Err(format!("unsupported amf0 type {other:#x}")),
    }
}

fn damf_command(payload: &[u8]) -> Option<(String, f64, Vec<DAmf>)> {
    let (name, mut pos) = damf_decode(payload, 0).ok()?;
    let name = match name {
        DAmf::String(s) => s,
        _ => return None,
    };
    let (trans, p2) = damf_decode(payload, pos).ok()?;
    let trans = match trans {
        DAmf::Number(n) => n,
        _ => return None,
    };
    pos = p2;
    let mut rest = Vec::new();
    while pos < payload.len() {
        let (v, np) = damf_decode(payload, pos).ok()?;
        pos = np;
        rest.push(v);
    }
    Some((name, trans, rest))
}

// ---------------------------------------------------------------------------
// In-process RTMP test double (pure std TCP, loopback only), conforming.
// ---------------------------------------------------------------------------

/// How the double behaves as a server.
#[derive(Debug, Clone, Copy)]
struct DoubleOpts {
    /// The double's own outbound chunk size, announced with Set Chunk Size
    /// when `connect` arrives (nginx-rtmp announces 4096, MediaMTX 65536).
    /// A client that adopts this for ITS sends breaks a conforming reader.
    announce_chunk: Option<u32>,
    /// Send a User Control PingRequest carrying this timestamp once publish
    /// starts (nginx-rtmp pings every 3 min and drops a silent publisher).
    ping_after_publish: Option<u32>,
    /// Answer the publish as a platform does a key it does not know.
    refuse_key: bool,
    /// Take the publish, and hang up at once: the other answer platforms
    /// give to a key they do not know.
    hang_up: bool,
}

impl Default for DoubleOpts {
    fn default() -> Self {
        Self {
            announce_chunk: Some(4096),
            ping_after_publish: None,
            refuse_key: false,
            hang_up: false,
        }
    }
}

#[derive(Debug, Default)]
struct Received {
    app: String,
    /// The connect command's `tcUrl` (scheme, host, port, app; never the key).
    tc_url: String,
    key: String,
    handshake_ok: bool,
    connect_ok: bool,
    publish_ok: bool,
    /// Accepted connections (a redial is a second one).
    connections: u32,
    /// The chunk size the CLIENT announced for its sends, if any.
    client_chunk_size: Option<usize>,
    /// Every media message: (connection #, RTMP timestamp, payload).
    video: Vec<(u32, u32, Vec<u8>)>,
    audio: Vec<(u32, u32, Vec<u8>)>,
    /// The timestamp echoed in the client's PingResponse.
    pong: Option<u32>,
    /// The first reassembly failure: a conforming reader could not parse
    /// what the client sent.
    parse_error: Option<String>,
}

impl Received {
    fn is_video_seq(p: &[u8]) -> bool {
        p.starts_with(&[0x17, 0x00])
    }
    fn is_audio_seq(p: &[u8]) -> bool {
        p.starts_with(&[0xAF, 0x00])
    }
    fn audio_seq_payload(&self) -> Option<&[u8]> {
        self.audio
            .iter()
            .find(|(_, _, p)| Self::is_audio_seq(p))
            .map(|(_, _, p)| p.as_slice())
    }
    /// Media (non-sequence) video messages.
    fn video_media(&self) -> Vec<&(u32, u32, Vec<u8>)> {
        self.video
            .iter()
            .filter(|(_, _, p)| !Self::is_video_seq(p))
            .collect()
    }
    fn audio_media(&self) -> Vec<&(u32, u32, Vec<u8>)> {
        self.audio
            .iter()
            .filter(|(_, _, p)| !Self::is_audio_seq(p))
            .collect()
    }
    /// The first video payload a connection carried.
    fn first_video_on(&self, conn: u32) -> Option<&[u8]> {
        self.video
            .iter()
            .find(|(c, _, _)| *c == conn)
            .map(|(_, _, p)| p.as_slice())
    }
}

fn dbl_basic_header(fmt: u8, csid: u32) -> Vec<u8> {
    if csid < 64 {
        vec![(fmt << 6) | (csid as u8)]
    } else if csid < 320 {
        vec![(fmt << 6), (csid - 64) as u8]
    } else {
        let v = csid - 64;
        vec![(fmt << 6) | 1, (v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8]
    }
}

/// Write one message chunked at `chunk` (the double's announced size).
fn dbl_write_msg(
    s: &mut TcpStream,
    chunk: usize,
    csid: u32,
    msg_type: u8,
    stream_id: u32,
    payload: &[u8],
) -> std::io::Result<()> {
    let mut offset = 0usize;
    let mut first = true;
    while offset < payload.len() || (payload.is_empty() && first) {
        let take = (payload.len() - offset).min(chunk);
        if first {
            let mut hdr = dbl_basic_header(0, csid);
            hdr.extend_from_slice(&[0x00, 0x00, 0x00]);
            let len = payload.len() as u32;
            hdr.extend_from_slice(&len.to_be_bytes()[1..4]);
            hdr.push(msg_type);
            hdr.extend_from_slice(&stream_id.to_le_bytes());
            s.write_all(&hdr)?;
            first = false;
        } else {
            s.write_all(&dbl_basic_header(3, csid))?;
        }
        if take > 0 {
            s.write_all(&payload[offset..offset + take])?;
            offset += take;
        } else {
            break;
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct DblHeader {
    timestamp: u32,
    msg_len: usize,
    msg_type: u8,
    stream_id: u32,
    /// The header used the 0xFFFFFF escape: every Type 3 chunk of this chunk
    /// stream repeats the 4-byte extended timestamp (RTMP §5.3.1.3).
    ext: bool,
}

/// A conforming chunk reader: reads at the size the CLIENT announced, and
/// reads the extended timestamp wherever the spec puts it.
struct DblConn {
    in_chunk: usize,
    /// What the client announced with Set Chunk Size, if it did.
    announced: Option<usize>,
    last: std::collections::HashMap<u32, DblHeader>,
    partial: std::collections::HashMap<u32, (DblHeader, Vec<u8>)>,
}

struct DblMsg {
    msg_type: u8,
    timestamp: u32,
    payload: Vec<u8>,
}

fn invalid(msg: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg.to_string())
}

impl DblConn {
    fn new() -> Self {
        Self {
            in_chunk: 128,
            announced: None,
            last: Default::default(),
            partial: Default::default(),
        }
    }

    fn read_n<const N: usize>(s: &mut TcpStream) -> std::io::Result<[u8; N]> {
        let mut b = [0u8; N];
        s.read_exact(&mut b)?;
        Ok(b)
    }

    fn read_u24(s: &mut TcpStream) -> std::io::Result<u32> {
        let b = Self::read_n::<3>(s)?;
        Ok(((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32)
    }

    /// Read chunks until one message completes. Set Chunk Size from the
    /// client is applied (it governs every later read) and not returned.
    fn next_message(&mut self, s: &mut TcpStream) -> std::io::Result<DblMsg> {
        loop {
            let fb = Self::read_n::<1>(s)?[0];
            let fmt = fb >> 6;
            let mut csid = (fb & 0x3F) as u32;
            if csid == 0 {
                csid = Self::read_n::<1>(s)?[0] as u32 + 64;
            } else if csid == 1 {
                let b = Self::read_n::<2>(s)?;
                csid = b[0] as u32 + b[1] as u32 * 256 + 64;
            }
            let prev = self.last.get(&csid).cloned();
            let hdr = match fmt {
                0 => {
                    let ts = Self::read_u24(s)?;
                    let len = Self::read_u24(s)? as usize;
                    let typ = Self::read_n::<1>(s)?[0];
                    let sid = u32::from_le_bytes(Self::read_n::<4>(s)?);
                    let ext = ts == 0xFF_FF_FF;
                    let ts = if ext {
                        u32::from_be_bytes(Self::read_n::<4>(s)?)
                    } else {
                        ts
                    };
                    DblHeader {
                        timestamp: ts,
                        msg_len: len,
                        msg_type: typ,
                        stream_id: sid,
                        ext,
                    }
                }
                1 | 2 => {
                    let delta = Self::read_u24(s)?;
                    let p = prev.ok_or_else(|| invalid("fmt=1/2 with no history"))?;
                    let (len, typ) = if fmt == 1 {
                        let len = Self::read_u24(s)? as usize;
                        (len, Self::read_n::<1>(s)?[0])
                    } else {
                        (p.msg_len, p.msg_type)
                    };
                    let ext = delta == 0xFF_FF_FF;
                    let ts = if ext {
                        u32::from_be_bytes(Self::read_n::<4>(s)?)
                    } else {
                        p.timestamp.wrapping_add(delta)
                    };
                    DblHeader {
                        timestamp: ts,
                        msg_len: len,
                        msg_type: typ,
                        stream_id: p.stream_id,
                        ext,
                    }
                }
                _ => {
                    let p = prev.ok_or_else(|| invalid("fmt=3 with no history"))?;
                    if p.ext {
                        // §5.3.1.3: the continuation repeats the extended
                        // timestamp. A writer that omits it hands us four
                        // payload bytes here instead.
                        let ext_ts = u32::from_be_bytes(Self::read_n::<4>(s)?);
                        if ext_ts != p.timestamp {
                            return Err(invalid(&format!(
                                "fmt=3 extended timestamp {ext_ts:#x} != header's {:#x}",
                                p.timestamp
                            )));
                        }
                    }
                    p
                }
            };
            self.last.insert(csid, hdr.clone());
            let (base, mut buf) = self
                .partial
                .remove(&csid)
                .unwrap_or((hdr.clone(), Vec::new()));
            let remaining = base.msg_len.saturating_sub(buf.len());
            let take = remaining.min(self.in_chunk);
            if take > 0 {
                let mut chunk = vec![0u8; take];
                s.read_exact(&mut chunk)?;
                buf.extend_from_slice(&chunk);
            }
            if buf.len() < base.msg_len {
                self.partial.insert(csid, (base, buf));
                continue;
            }
            if base.msg_type == 0x01 && buf.len() >= 4 {
                let size = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
                if !(1..=0x7FFF_FFFF).contains(&size) {
                    return Err(invalid("absurd Set Chunk Size"));
                }
                self.in_chunk = size;
                self.announced = Some(size);
                continue;
            }
            return Ok(DblMsg {
                msg_type: base.msg_type,
                timestamp: base.timestamp,
                payload: buf,
            });
        }
    }
}

struct TestDouble {
    addr: SocketAddr,
    received: Arc<Mutex<Received>>,
    /// When set, the server stops reading (backpressure) without closing.
    stall: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
    conns: Arc<Mutex<Vec<TcpStream>>>,
    listener_thread: Option<std::thread::JoinHandle<()>>,
}

impl TestDouble {
    fn start() -> Self {
        Self::start_with(0, DoubleOpts::default())
    }

    /// Bind an explicit port (loopback only). The reconnect test restarts on
    /// the SAME port the publisher redials.
    fn start_on(port: u16) -> Self {
        Self::start_with(port, DoubleOpts::default())
    }

    fn start_with(port: u16, opts: DoubleOpts) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", port)).expect("loopback bind must succeed");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener must succeed");
        let addr = listener.local_addr().unwrap();
        let received = Arc::new(Mutex::new(Received::default()));
        let stall = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(AtomicBool::new(false));
        let conns: Arc<Mutex<Vec<TcpStream>>> = Arc::new(Mutex::new(Vec::new()));
        let (received_c, stall_c, shutdown_c, conns_c) = (
            received.clone(),
            stall.clone(),
            shutdown.clone(),
            conns.clone(),
        );
        let thread = std::thread::spawn(move || {
            while !shutdown_c.load(Ordering::SeqCst) {
                let (stream, _) = match listener.accept() {
                    Ok(v) => v,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(_) => break,
                };
                if let Ok(track) = stream.try_clone() {
                    conns_c.lock().unwrap().push(track);
                }
                let conn_no = {
                    let mut r = received_c.lock().unwrap();
                    r.connections += 1;
                    r.connections
                };
                let (rc, sc, dc) = (received_c.clone(), stall_c.clone(), shutdown_c.clone());
                std::thread::spawn(move || {
                    Self::serve(stream, conn_no, opts, &rc, &sc, &dc);
                });
            }
        });
        Self {
            addr,
            received,
            stall,
            shutdown,
            conns,
            listener_thread: Some(thread),
        }
    }

    fn port(&self) -> u16 {
        self.addr.port()
    }

    /// Serve one connection: handshake, AMF0 dialog, chunked media.
    #[allow(clippy::too_many_lines)]
    fn serve(
        mut s: TcpStream,
        conn_no: u32,
        opts: DoubleOpts,
        received: &Arc<Mutex<Received>>,
        stall: &Arc<AtomicBool>,
        shutdown: &Arc<AtomicBool>,
    ) {
        s.set_nonblocking(false).ok();
        let mut c0 = [0u8; 1];
        let mut c1 = [0u8; 1536];
        if s.read_exact(&mut c0).is_err() || s.read_exact(&mut c1).is_err() || c0[0] != 3 {
            return;
        }
        let mut s1 = [0u8; 1536];
        s1[0] = 0x53;
        if s.write_all(&[3]).is_err() || s.write_all(&s1).is_err() || s.write_all(&c1).is_err() {
            return;
        }
        let mut c2 = [0u8; 1536];
        if s.read_exact(&mut c2).is_err() || c2 != s1 {
            return;
        }
        received.lock().unwrap().handshake_ok = true;

        let mut conn = DblConn::new();
        let mut out_chunk = 128usize;
        loop {
            if shutdown.load(Ordering::SeqCst) {
                return;
            }
            if stall.load(Ordering::SeqCst) {
                // Backpressure without closing: hold the connection, read
                // nothing — the client's socket buffers fill and its bounded
                // channel sheds by design.
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            let msg = match conn.next_message(&mut s) {
                Ok(m) => m,
                Err(e) => {
                    if e.kind() == std::io::ErrorKind::InvalidData {
                        received
                            .lock()
                            .unwrap()
                            .parse_error
                            .get_or_insert(e.to_string());
                    }
                    return;
                }
            };
            if conn.announced.is_some() {
                received.lock().unwrap().client_chunk_size = conn.announced;
            }
            match msg.msg_type {
                0x14 => {
                    let Some((name, trans, rest)) = damf_command(&msg.payload) else {
                        continue;
                    };
                    match name.as_str() {
                        "connect" => {
                            for v in &rest {
                                if let DAmf::Object(props) = v {
                                    for (k, val) in props {
                                        if let (true, DAmf::String(a)) = (k == "app", val) {
                                            received.lock().unwrap().app = a.clone();
                                        }
                                        if let (true, DAmf::String(t)) = (k == "tcUrl", val) {
                                            received.lock().unwrap().tc_url = t.clone();
                                        }
                                    }
                                }
                            }
                            // Announce OUR outbound chunk size, as servers do.
                            if let Some(size) = opts.announce_chunk {
                                if dbl_write_msg(&mut s, out_chunk, 2, 0x01, 0, &size.to_be_bytes())
                                    .is_err()
                                {
                                    return;
                                }
                                out_chunk = size as usize;
                            }
                            let mut full = dbl_string("_result");
                            full.extend_from_slice(&dbl_number(trans));
                            full.extend_from_slice(&dbl_object(&[
                                ("fmsVer", dbl_string("FMS/3,0,1,123")),
                                ("capabilities", dbl_number(31.0)),
                            ]));
                            full.extend_from_slice(&dbl_object(&[
                                ("level", dbl_string("status")),
                                ("code", dbl_string("NetConnection.Connect.Success")),
                            ]));
                            if dbl_write_msg(&mut s, out_chunk, 3, 0x14, 0, &full).is_err() {
                                return;
                            }
                            received.lock().unwrap().connect_ok = true;
                        }
                        "createStream" => {
                            let mut payload = dbl_string("_result");
                            payload.extend_from_slice(&dbl_number(trans));
                            payload.extend_from_slice(&dbl_null());
                            payload.extend_from_slice(&dbl_number(1.0));
                            if dbl_write_msg(&mut s, out_chunk, 3, 0x14, 0, &payload).is_err() {
                                return;
                            }
                        }
                        "publish" => {
                            if let Some(DAmf::String(k)) =
                                rest.iter().find(|v| matches!(v, DAmf::String(_)))
                            {
                                received.lock().unwrap().key = k.clone();
                            }
                            let (level, code) = if opts.refuse_key {
                                ("error", "NetStream.Publish.BadName")
                            } else {
                                ("status", "NetStream.Publish.Start")
                            };
                            let mut payload = dbl_string("onStatus");
                            payload.extend_from_slice(&dbl_number(0.0));
                            payload.extend_from_slice(&dbl_null());
                            payload.extend_from_slice(&dbl_object(&[
                                ("level", dbl_string(level)),
                                ("code", dbl_string(code)),
                            ]));
                            if dbl_write_msg(&mut s, out_chunk, 3, 0x14, 1, &payload).is_err() {
                                return;
                            }
                            if opts.refuse_key {
                                return;
                            }
                            received.lock().unwrap().publish_ok = true;
                            if opts.hang_up {
                                let _ = s.shutdown(std::net::Shutdown::Both);
                                return;
                            }
                            if let Some(ts) = opts.ping_after_publish {
                                let mut ping = 6u16.to_be_bytes().to_vec();
                                ping.extend_from_slice(&ts.to_be_bytes());
                                if dbl_write_msg(&mut s, out_chunk, 2, 0x04, 0, &ping).is_err() {
                                    return;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                0x04 if msg.payload.len() >= 6 && msg.payload[..2] == [0, 7] => {
                    let ts = u32::from_be_bytes([
                        msg.payload[2],
                        msg.payload[3],
                        msg.payload[4],
                        msg.payload[5],
                    ]);
                    received.lock().unwrap().pong = Some(ts);
                }
                0x09 => {
                    received
                        .lock()
                        .unwrap()
                        .video
                        .push((conn_no, msg.timestamp, msg.payload));
                }
                0x08 => {
                    received
                        .lock()
                        .unwrap()
                        .audio
                        .push((conn_no, msg.timestamp, msg.payload));
                }
                _ => {}
            }
        }
    }

    fn url(&self, app: &str, key: &str) -> String {
        format!("rtmp://{}/{app}/{key}", self.addr)
    }

    fn with<R>(&self, f: impl FnOnce(&Received) -> R) -> R {
        f(&self.received.lock().unwrap())
    }

    /// Kill the double mid-stream: force-close live connections (readers see
    /// EOF) and stop the listener. No FIN grace, no operator call.
    fn kill(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        for c in self.conns.lock().unwrap().iter() {
            let _ = c.shutdown(std::net::Shutdown::Both);
        }
        if let Some(t) = self.listener_thread.take() {
            let _ = t.join();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

impl Drop for TestDouble {
    fn drop(&mut self) {
        self.kill();
    }
}

// ===========================================================================
// Runner-independent: the transport and the stream thread, synthetic
// payloads, no encoder. Exercised on CI.
// ===========================================================================

/// Publish session against a conforming server, at each chunk size a real
/// server announces: the dialog lands (app, key), the client announces ITS
/// outbound chunk size and sends at it, and every media message — 6 KB
/// video, far over any single chunk — reassembles byte-exact at its media
/// timestamp.
///
/// Falsifies the chunk-size fix: PR #30's client adopted the server's
/// announced size for its own sends without announcing anything, so a
/// conforming server still reading at 128 misparsed every message over 128
/// bytes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn publisher_dialog_and_media_reach_a_conforming_server() {
    let _serial = SERIAL.lock().await;
    for announce in [Some(4096u32), Some(65536), None] {
        let dbl = TestDouble::start_with(
            0,
            DoubleOpts {
                announce_chunk: announce,
                ..Default::default()
            },
        );
        let p = publisher(&dbl.url("live", "key-one"));
        assert!(
            wait_publisher_live(&p).await,
            "publisher must go Live (server announces {announce:?})"
        );
        admit(&p, true, video_sequence_header(), 0).await;
        admit(&p, false, audio_sequence_header(), 0).await;
        let mut sent_video = Vec::new();
        let mut sent_audio = Vec::new();
        for i in 0..30u32 {
            let v = patterned(&[0x27, 0x01, 0, 0, 0], 6000, i);
            let a = patterned(&[0xAF, 0x01], 300, 1000 + i);
            admit(&p, true, v.clone(), i * 33).await;
            admit(&p, false, a.clone(), i * 21).await;
            sent_video.push((i * 33, v));
            sent_audio.push((i * 21, a));
        }
        let arrived = poll_until(Duration::from_secs(5), || {
            dbl.with(|r| {
                r.parse_error.is_some()
                    || (r.video_media().len() >= 30 && r.audio_media().len() >= 30)
            })
        })
        .await;
        dbl.with(|r| {
            assert_eq!(
                r.parse_error, None,
                "a conforming server could not parse the client (server announces {announce:?})"
            );
            assert!(
                arrived,
                "all media must arrive (server announces {announce:?})"
            );
            assert!(r.handshake_ok && r.connect_ok && r.publish_ok);
            assert_eq!(r.app, "live");
            assert_eq!(r.key, "key-one");
            assert_eq!(
                r.tc_url,
                format!("rtmp://127.0.0.1:{}/live", dbl.addr.port())
            );
            assert_eq!(
                r.client_chunk_size,
                Some(4096),
                "the client announces its own outbound chunk size, whatever the server says"
            );
            let got_v: Vec<_> = r
                .video_media()
                .iter()
                .map(|(_, t, p)| (*t, p.clone()))
                .collect();
            let got_a: Vec<_> = r
                .audio_media()
                .iter()
                .map(|(_, t, p)| (*t, p.clone()))
                .collect();
            assert!(
                got_v == sent_video,
                "video reassembled byte-exact at its media ts"
            );
            assert!(
                got_a == sent_audio,
                "audio reassembled byte-exact at its media ts"
            );
        });
        assert!(p.shutdown_and_wait(Duration::from_secs(2)).await);
    }
}

/// RTMP §5.3.1.3: once a message header carries the 0xFFFFFF escape, every
/// Type 3 continuation of that message repeats the 4-byte extended
/// timestamp. The double reads it where the spec puts it; a payload far over
/// the chunk size makes the continuations happen.
///
/// Falsifies the ext-ts fix: PR #30's writer omitted the repeat, so past
/// 0xFFFFFF ms (4 h 39 m 37 s on one connection) a conforming reader took
/// four payload bytes as the timestamp and desynchronised.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn extended_timestamp_repeats_on_every_type3_chunk() {
    let _serial = SERIAL.lock().await;
    let dbl = TestDouble::start();
    let p = publisher(&dbl.url("live", "ext"));
    assert!(wait_publisher_live(&p).await);
    let base = 0x0100_0000u32; // past the 24-bit field: every header escapes
    admit(&p, true, video_sequence_header(), base).await;
    let sent: Vec<(u32, Vec<u8>)> = (0..4u32)
        .map(|i| {
            (
                base + 7 + i * 33,
                patterned(&[0x27, 0x01, 0, 0, 0], 10_000, i),
            )
        })
        .collect();
    for (ts, payload) in &sent {
        admit(&p, true, payload.clone(), *ts).await;
    }
    let arrived = poll_until(Duration::from_secs(5), || {
        dbl.with(|r| r.parse_error.is_some() || r.video_media().len() >= sent.len())
    })
    .await;
    dbl.with(|r| {
        assert_eq!(r.parse_error, None, "extended-timestamp chunks must parse");
        assert!(arrived, "every extended-timestamp message must arrive");
        let got: Vec<_> = r
            .video_media()
            .iter()
            .map(|(_, t, p)| (*t, p.clone()))
            .collect();
        assert!(
            got == sent,
            "payloads byte-exact at their extended timestamps"
        );
    });
    assert!(p.shutdown_and_wait(Duration::from_secs(2)).await);
}

/// The RTMP timestamp is the feeder's media time, not the socket's clock:
/// frames queued behind a stalled peer go out later but carry the timestamps
/// they were published with.
///
/// Falsifies the media-time fix: PR #30's transport stamped `t0.elapsed()`
/// at write time, so a stalled-then-drained backlog went out with
/// near-identical timestamps and every queueing hiccup became jitter.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn media_timestamps_are_the_feeders_not_the_sockets() {
    let _serial = SERIAL.lock().await;
    let dbl = TestDouble::start();
    let p = publisher(&dbl.url("live", "ts"));
    assert!(wait_publisher_live(&p).await);
    admit(&p, true, video_sequence_header(), 0).await;
    dbl.stall.store(true, Ordering::SeqCst);
    let sent: Vec<u32> = (0..20u32).map(|i| 5_000 + i * 33).collect();
    for ts in &sent {
        admit(&p, true, patterned(&[0x27, 0x01, 0, 0, 0], 500, *ts), *ts).await;
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    dbl.stall.store(false, Ordering::SeqCst);
    assert!(
        poll_until(Duration::from_secs(5), || dbl
            .with(|r| r.video_media().len() >= 20))
        .await,
        "the backlog must drain after the stall"
    );
    let got: Vec<u32> = dbl.with(|r| r.video_media().iter().map(|(_, t, _)| *t).collect());
    assert_eq!(
        got, sent,
        "timestamps are media time, unchanged by the stall"
    );
    assert!(p.shutdown_and_wait(Duration::from_secs(2)).await);
}

/// nginx-rtmp pings a publisher (every 3 min by default) and drops one that
/// has not answered within `ping_timeout`. The live loop parses the server's
/// messages as messages and answers.
///
/// Falsifies the pong: PR #30's loop discarded whatever one raw read
/// returned and answered nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ping_requests_are_answered() {
    let _serial = SERIAL.lock().await;
    let dbl = TestDouble::start_with(
        0,
        DoubleOpts {
            ping_after_publish: Some(0x00C0_FFEE),
            ..Default::default()
        },
    );
    let p = publisher(&dbl.url("live", "ping"));
    assert!(wait_publisher_live(&p).await);
    assert!(
        poll_until(Duration::from_secs(3), || dbl.with(|r| r.pong.is_some())).await,
        "a PingRequest must be answered"
    );
    assert_eq!(
        dbl.with(|r| r.pong),
        Some(0x00C0_FFEE),
        "the pong echoes the ping's timestamp"
    );
    assert!(p.shutdown_and_wait(Duration::from_secs(2)).await);
}

/// Kill the server mid-stream: the publisher goes `Reconnecting`, redials on
/// its own when the server returns, and re-announces the codecs on the new
/// connection — at the stream's current media time, so the timeline
/// continues rather than restarting at zero. No operator action.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reconnect_kill_midstream_then_live_again_without_operator_action() {
    let _serial = SERIAL.lock().await;
    let mut dbl = TestDouble::start();
    let port = dbl.port();
    let p = publisher(&dbl.url("live", "re"));
    assert!(wait_publisher_live(&p).await);
    admit(&p, true, video_sequence_header(), 0).await;
    admit(&p, false, audio_sequence_header(), 0).await;
    for i in 0..10u32 {
        admit(&p, true, patterned(&[0x27, 0x01, 0, 0, 0], 800, i), i * 33).await;
    }
    assert!(
        poll_until(Duration::from_secs(3), || dbl
            .with(|r| r.video_media().len() >= 10))
        .await
    );

    let killed = Instant::now();
    dbl.kill();
    assert!(
        poll_until(Duration::from_secs(3), || {
            p.publisher_state() == PublisherState::Reconnecting
        })
        .await,
        "transport loss must read Reconnecting"
    );
    let noticed = killed.elapsed();
    // Publishing while the peer is gone never blocks and never errors out
    // of the stream: it sheds, counted.
    for i in 10..20u32 {
        let _ = p.try_publish_video(patterned(&[0x27, 0x01, 0, 0, 0], 800, i), i * 33);
    }

    let returned = Instant::now();
    let dbl2 = TestDouble::start_on(port);
    assert!(
        wait_publisher_live(&p).await,
        "the publisher must redial and go Live again on its own"
    );
    let redialed = returned.elapsed();
    for i in 20..25u32 {
        admit(&p, true, patterned(&[0x27, 0x01, 0, 0, 0], 800, i), i * 33).await;
    }
    assert!(
        poll_until(Duration::from_secs(3), || dbl2
            .with(|r| r.video_media().len() >= 5))
        .await
    );
    dbl2.with(|r| {
        assert_eq!(r.parse_error, None);
        let (_, seq_ts, first) = &r.video[0];
        assert!(
            Received::is_video_seq(first),
            "the redial re-announces the AVC sequence header first"
        );
        assert!(r.audio_seq_payload().is_some(), "and the AAC one");
        assert!(
            *seq_ts >= 19 * 33,
            "the replayed header continues the media timeline (ts {seq_ts}), never restarts it"
        );
        eprintln!(
            "RECONNECT: kill noticed (Reconnecting) in {noticed:?}; Live again {redialed:?} after \
             the ingest returned, no operator action; codecs re-announced first at media ts {seq_ts}"
        );
    });
    assert!(p.shutdown_and_wait(Duration::from_secs(2)).await);
}

/// Publishing never blocks the caller, whatever the peer does: behind a
/// stalled server every `try_publish` returns at once, and what does not fit
/// is shed and counted. (The stream thread is the caller in production; the
/// render loop never publishes at all.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn publishes_never_block_under_backpressure() {
    let _serial = SERIAL.lock().await;
    let dbl = TestDouble::start();
    let p = publisher(&dbl.url("live", "bp"));
    assert!(wait_publisher_live(&p).await);
    dbl.stall.store(true, Ordering::SeqCst);
    let mut worst = Duration::ZERO;
    for i in 0..2000u32 {
        let payload = patterned(&[0x27, 0x01, 0, 0, 0], 50_000, i);
        let t = Instant::now();
        let _ = p.try_publish_video(payload, i * 33);
        worst = worst.max(t.elapsed());
    }
    eprintln!(
        "BACKPRESSURE: 2000 publishes behind a stalled peer, worst call {:?}, shed {}",
        worst,
        p.shed_frames()
    );
    // A publish that waited on the stalled peer would block indefinitely,
    // so any finite bound discriminates; 50 ms leaves room for scheduler
    // preemption on a shared 3-core CI runner.
    assert!(
        worst < Duration::from_millis(50),
        "a publish must never wait on the socket (worst {worst:?})"
    );
    assert!(p.shed_frames() > 0, "a full channel sheds, counted");
    assert_eq!(
        p.publisher_state(),
        PublisherState::Live,
        "backpressure is not a disconnect"
    );
    dbl.stall.store(false, Ordering::SeqCst);
    assert!(p.shutdown_and_wait(Duration::from_secs(2)).await);
}

/// `streamBufferMs` is the transport's actual buffered bytes through the
/// stream's own envelope bitrate: it grows while the peer stalls, drains to
/// zero when the peer reads, and divides by the envelope the stream was
/// opened at (the manifest's bitrates), not a constant.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_buffer_ms_moves_with_load_not_a_constant() {
    let _serial = SERIAL.lock().await;
    let dbl = TestDouble::start();
    let envelope = 6_128_000u64; // 6000k video + 128k audio
    let p =
        spawn_publisher_with_envelope(parse_rtmp_url(&dbl.url("live", "buf")).unwrap(), envelope);
    assert!(wait_publisher_live(&p).await);
    assert_eq!(p.buffer_ms(), 0.0, "an idle live transport buffers nothing");
    dbl.stall.store(true, Ordering::SeqCst);
    for i in 0..64u32 {
        let _ = p.try_publish_video(patterned(&[0x27, 0x01, 0, 0, 0], 60_000, i), i * 33);
    }
    assert!(
        poll_until(Duration::from_secs(2), || p.buffer_ms() > 0.0).await,
        "a stalled peer must show buffered ms"
    );
    let (bytes, ms) = (p.buffered_bytes(), p.buffer_ms());
    assert!(
        (ms - bytes as f64 * 8000.0 / envelope as f64).abs() < 1e-6,
        "buffer_ms must be bytes through THIS stream's envelope ({bytes} B → {ms} ms)"
    );
    assert_ne!(
        envelope, ENVELOPE_BITRATE_BPS,
        "the test must not pass on the default"
    );
    dbl.stall.store(false, Ordering::SeqCst);
    assert!(
        poll_until(Duration::from_secs(5), || p.buffer_ms() == 0.0).await,
        "a drained transport reads 0 (read {} ms)",
        p.buffer_ms()
    );
    assert!(p.shutdown_and_wait(Duration::from_secs(2)).await);
}

/// The stream thread publishes the ENGINE's audio: the real audio driver
/// renders the master mix, pushes it into the stream's tap (the one
/// `stream.start` publishes in `state.stream_tap`), and the stream thread
/// drains it through AudioToolbox AAC onto the wire — sequence header from
/// the codec's own AudioSpecificConfig (48 kHz: `0x11 0x90`), packets at
/// sample-derived media time. No encoder needed: this runs on CI.
///
/// PR #30 shipped `publish_audio` with no production caller; the MediaMTX
/// "2 tracks" proof fed synthetic audio from inside the test.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_thread_publishes_engine_audio() {
    let _serial = SERIAL.lock().await;
    if !nbe_engine::record::aac::is_available() {
        eprintln!("SKIP: no AudioToolbox AAC encoder on this machine");
        return;
    }
    let dbl = TestDouble::start();
    let (state, _handler, _) = harness();
    let audio = nbe_engine::audio_driver::spawn(state.clone(), 30);
    let session = StreamSession::open(
        dbl.url("live", "audio"),
        zero_copy_selection(),
        StreamParams::new(1920, 1080, 30),
        state.skipped_stream_frames.clone(),
    );
    // The one line of `stream.start` this test stands in for (it needs an
    // encoder CI does not have): publish the session's tap for the driver.
    *state.stream_tap.lock().unwrap() = Some(session.tap());
    let stats = session.stats();
    let got_audio = poll_until(Duration::from_secs(5), || {
        dbl.with(|r| r.audio_media().len() >= 40)
    })
    .await;
    *state.stream_tap.lock().unwrap() = None;
    audio.stop();
    let mut session = session;
    session.stop_and_close().await.expect("stream closes");
    assert!(
        stats.aac_ready.load(Ordering::SeqCst),
        "the thread opened AAC"
    );
    dbl.with(|r| {
        assert_eq!(r.parse_error, None);
        assert!(
            got_audio,
            "engine audio must reach the wire (got {})",
            r.audio_media().len()
        );
        assert_eq!(
            r.audio_seq_payload(),
            Some(&[0xAF, 0x00, 0x11, 0x90][..]),
            "the AAC sequence header is the codec's own ASC: LC, 48 kHz, stereo"
        );
        let ts: Vec<u32> = r.audio_media().iter().map(|(_, t, _)| *t).collect();
        let expected: Vec<u32> = (0..ts.len() as u64).map(audio_ts_ms).collect();
        assert_eq!(
            ts, expected,
            "audio timestamps are retained packets × 1024 samples at 48 kHz"
        );
        assert!(
            r.audio_media()
                .iter()
                .all(|(_, _, p)| p.starts_with(&[0xAF, 0x01]) && p.len() > 2),
            "every packet is a raw AAC FLV tag with a body"
        );
    });
}

/// The manifest's `audioBitrateKbps` reaches the codec: the stream thread
/// opens AAC at the stream's rate and AudioToolbox reports using it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn manifest_audio_bitrate_reaches_the_aac_codec() {
    let _serial = SERIAL.lock().await;
    if !nbe_engine::record::aac::is_available() {
        eprintln!("SKIP: no AudioToolbox AAC encoder on this machine");
        return;
    }
    let dbl = TestDouble::start();
    let output: nbe_core::manifest::StreamOutput = serde_json::from_value(serde_json::json!({
        "url": dbl.url("live", "br"), "videoBitrateKbps": 6000, "audioBitrateKbps": 128
    }))
    .unwrap();
    let params = StreamParams::new(1920, 1080, 30).with_output(Some(&output));
    let mut session = StreamSession::open(
        dbl.url("live", "br"),
        zero_copy_selection(),
        params,
        Arc::new(AtomicU64::new(0)),
    );
    let stats = session.stats();
    assert!(
        poll_until(Duration::from_secs(3), || stats
            .aac_ready
            .load(Ordering::SeqCst))
        .await
    );
    assert_eq!(
        stats.aac_bit_rate.load(Ordering::SeqCst),
        128_000,
        "AudioToolbox must report the manifest's 128 kbps, not the 192 kbps default"
    );
    assert_eq!(session.params().envelope_bps(), 6_128_000);
    session.stop_and_close().await.expect("stream closes");
}

/// `stream.stop` against a transport that never came up (nothing listening)
/// still acks inside a hard bound: the stream thread exits, the mid-dial
/// publisher answers the stop, and the executor is never blocked. The stop
/// enters through the real directive; the session is opened directly
/// because `stream.start` needs an encoder CI does not have.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_stop_against_a_dead_transport_acks_inside_the_bound() {
    let _serial = SERIAL.lock().await;
    let dead_port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let url = format!("rtmp://127.0.0.1:{dead_port}/live/dead");
    let (state, handler, outgoing) = harness();
    let (_pkg, pkg_path) = write_package(&url);
    load_and_start(&handler, &pkg_path).await;
    let session = StreamSession::open(
        &url,
        zero_copy_selection(),
        StreamParams::new(1920, 1080, 30),
        state.skipped_stream_frames.clone(),
    );
    assert!(
        session.frame_sender().is_some(),
        "a publisher means a stream thread"
    );
    *state.stream_tap.lock().unwrap() = Some(session.tap());
    *state.stream_session.lock().unwrap() = Some(session);
    *state.stream_state.lock().unwrap() = StreamState::Live;
    tokio::time::sleep(Duration::from_millis(300)).await; // mid-redial

    let started = Instant::now();
    handler
        .apply(&directive("stream.stop", 3, serde_json::json!({})))
        .await
        .expect("stop against a dead transport must still succeed");
    let took = started.elapsed();
    eprintln!("BOUNDED STOP: stream.stop against a dead transport acked in {took:?}");
    assert!(
        took < Duration::from_millis(1500),
        "stop must be bounded (took {took:?})"
    );
    assert!(acked(&outgoing, 3), "a successful stop acks");
    assert_eq!(*state.stream_state.lock().unwrap(), StreamState::Idle);
    assert!(state.stream_session.lock().unwrap().is_none());
    assert!(
        state.stream_tap.lock().unwrap().is_none(),
        "every stop clears the stream tap"
    );
}

/// The §10.1 tick's `streamBufferMs` IS the live session's transport counter:
/// nonzero while the peer stalls, zero once drained, and equal to what the
/// session reports at each read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telemetry_tick_wires_the_live_session_counter() {
    let _serial = SERIAL.lock().await;
    let dbl = TestDouble::start();
    let (state, _handler, _) = harness();
    let session = StreamSession::open(
        dbl.url("live", "tick"),
        zero_copy_selection(),
        StreamParams::new(1920, 1080, 30),
        state.skipped_stream_frames.clone(),
    );
    *state.stream_session.lock().unwrap() = Some(session);
    *state.stream_state.lock().unwrap() = StreamState::Live;
    assert!(
        poll_until(Duration::from_secs(5), || publisher_state_of(&state)
            == PublisherState::Live)
        .await
    );
    dbl.stall.store(true, Ordering::SeqCst);
    {
        let guard = state.stream_session.lock().unwrap();
        let p = guard
            .as_ref()
            .unwrap()
            .publisher()
            .expect("live session has a publisher");
        for i in 0..64u32 {
            let _ = p.try_publish_video(patterned(&[0x27, 0x01, 0, 0, 0], 60_000, i), 1000 + i);
        }
    }
    assert!(
        poll_until(Duration::from_secs(2), || tick_stream_buffer_ms(&state)
            > 0.0)
        .await
    );
    let session_ms = state
        .stream_session
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .stream_buffer_ms();
    let tick_ms = tick_stream_buffer_ms(&state);
    assert!(tick_ms > 0.0, "a stalled peer shows on the tick");
    assert!(
        (tick_ms - session_ms).abs() < 1e-9 || tick_ms <= session_ms,
        "the tick reads the session counter (tick {tick_ms}, session {session_ms})"
    );
    dbl.stall.store(false, Ordering::SeqCst);
    assert!(
        poll_until(Duration::from_secs(5), || tick_stream_buffer_ms(&state)
            == 0.0)
        .await,
        "drained reads 0 on the tick"
    );
    let mut s = state.stream_session.lock().unwrap().take().unwrap();
    s.stop_and_close().await.expect("stream closes");
}

#[tokio::test]
async fn error_kinds_carry_stable_tokens() {
    // RTMP transport failures are operator-facing E_NETWORK …
    let io = nbe_engine::record::rtmp::RtmpError::Io("dial refused".into());
    assert!(
        io.to_string().contains("E_NETWORK"),
        "RtmpError::Io must carry E_NETWORK, got: {io}"
    );
    let proto = nbe_engine::record::rtmp::RtmpError::Protocol("bad echo".into());
    assert!(
        proto.to_string().contains("E_NETWORK"),
        "RtmpError::Protocol must carry E_NETWORK, got: {proto}"
    );
    // … malformed endpoints refuse as E_BAD_PAYLOAD (never silent) …
    let parse =
        nbe_engine::record::rtmp::parse_rtmp_url("rtmp://host-only").expect_err("must refuse");
    assert!(
        parse.to_string().contains("E_BAD_PAYLOAD"),
        "parse refusal must carry E_BAD_PAYLOAD, got: {parse}"
    );
    // … the scheme matches case-insensitively, and anything else refuses …
    let upper = nbe_engine::record::rtmp::parse_rtmp_url("RTMP://127.0.0.1:1935/live/key")
        .expect("uppercase RTMP:// must parse");
    assert_eq!(upper.host, "127.0.0.1");
    assert_eq!(upper.port, 1935);
    assert_eq!(upper.app, "live");
    assert_eq!(upper.key, "key");
    let scheme = nbe_engine::record::rtmp::parse_rtmp_url("http://host/live/key")
        .expect_err("non-rtmp scheme must refuse");
    assert!(
        scheme.to_string().contains("E_BAD_PAYLOAD"),
        "scheme refusal must carry E_BAD_PAYLOAD, got: {scheme}"
    );
    let srt = nbe_engine::record::rtmp::parse_rtmp_url("srt://host/live")
        .expect_err("srt:// must refuse (SRT deferred by v0.4.5's narrowing)");
    assert!(
        srt.to_string().contains("E_BAD_PAYLOAD"),
        "srt refusal must carry E_BAD_PAYLOAD, got: {srt}"
    );
    // … and teardown failures are E_NETWORK (withheld-ack path).
    nbe_engine::record::stream::set_force_close_error(true);
    let mut s = StreamSession::open(
        "rtmp://example/live",
        zero_copy_selection(),
        StreamParams::new(1920, 1080, 30),
        Arc::new(AtomicU64::new(0)),
    );
    let err = s.stop_and_close().await.expect_err("armed seam must fail");
    assert!(
        err.to_string().contains("E_NETWORK"),
        "StreamError::Teardown must carry E_NETWORK, got: {err}"
    );
    nbe_engine::record::stream::set_force_close_error(false);
}

/// The static AAC header (synthetic transports only) is 48 kHz, like the
/// codec's own: PR #30's said 48 kHz in its comment and 44.1 kHz in its bits.
#[test]
fn static_audio_sequence_header_is_48k() {
    assert_eq!(audio_sequence_header(), vec![0xAF, 0x00, 0x11, 0x90]);
}

// ===========================================================================
// Hardware-gated: the live feed through the REAL loop. Skips loudly without
// an encoder or a zero-copy chain (rule 8: ran − skipped = exercised).
// ===========================================================================

/// Assert a video timeline advances at `rate`: strictly increasing, every
/// step a whole number of frame periods (a shed frame leaves a gap, never a
/// compressed step).
fn assert_timeline_at(ts: &[u32], rate: u32) {
    assert!(ts.len() >= 2, "need a timeline, got {ts:?}");
    let period = 1000.0 / rate as f64;
    for w in ts.windows(2) {
        let delta = w[1] as f64 - w[0] as f64;
        let k = (delta / period).round();
        assert!(
            k >= 1.0 && (delta - k * period).abs() <= 1.0,
            "timestamps {} → {} are not a whole number of {rate} fps periods ({period:.2} ms)",
            w[0],
            w[1]
        );
    }
}

/// The whole pipeline on the production loop: `stream.start` → the loop's
/// tick hands surfaces to the stream thread → VideoToolbox → FLV → RTMP, and
/// the audio driver's master mix → the stream tap → AAC → RTMP. The double
/// receives the encoder's own sequence header first, a keyframe, frames at
/// the show's rate, and the engine's audio; the loop's stream work stays
/// send-shaped (the encoder never runs on it).
///
/// R51's pattern (the user's ruling of 2026-11-07): this test held the same
/// every-machine bound R51 removed from `transport_death`, the loop's stream
/// share under 5 ms each tick, and a `macos-15` runner read 1.77 ms (run
/// 42363193570; earlier highest 0.53 ms), within 3x of the limit. Every
/// machine now asserts the structure: each tick's stream work ends in a
/// handoff or in a skip counted on one of the loop's own paths. The 5 ms
/// share is printed on every machine and asserted on the normative machine
/// only.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_loop_publishes_encoded_video_and_engine_audio() {
    let _serial = SERIAL.lock().await;
    let (state, handler, _) = harness();
    let Some(mut render) = live_rig_or_skip(&state).await else {
        return;
    };
    let audio = nbe_engine::audio_driver::spawn(state.clone(), 30);
    let dbl = TestDouble::start();
    let (_pkg, pkg_path) = write_package(&dbl.url("live", "loop"));
    load_and_start(&handler, &pkg_path).await;
    assert_eq!(
        tick_stream_base_frame(&state),
        None,
        "no stream session: no base frame"
    );
    handler
        .apply(&directive("stream.start", 3, serde_json::json!({})))
        .await
        .expect("stream.start must open on a machine with encoder + chain");
    let loop_skips_before = loop_stream_skips(&state);
    let reports = run_frames(&mut render, &state, 30, 75).await;
    let loop_skips = loop_stream_skips(&state) - loop_skips_before;
    let arrived = poll_until(Duration::from_secs(5), || {
        dbl.with(|r| r.video_media().len() >= 45 && r.audio_media().len() >= 60)
    })
    .await;
    // SPEC §10.6, v0.4.42 row 3: the tick names the master frame the stream's
    // PTS count from: the first surface the loop handed the stream.
    let first_sent = reports
        .iter()
        .find(|r| r.stream_sent)
        .and_then(|r| r.master_frame);
    assert!(
        first_sent.is_some(),
        "a surface was handed off with its frame"
    );
    assert_eq!(
        tick_stream_base_frame(&state),
        first_sent,
        "streamBaseFrame is the stream's first frame"
    );
    handler
        .apply(&directive("stream.stop", 4, serde_json::json!({})))
        .await
        .expect("stream.stop must succeed");
    assert_eq!(
        tick_stream_base_frame(&state),
        None,
        "stopped: no base frame"
    );
    audio.stop();

    let worst_stream = reports.iter().map(|r| r.stream).max().unwrap();
    let sent = reports.iter().filter(|r| r.stream_sent).count() as u64;
    eprintln!(
        "LIVE LOOP: {} ticks, {sent} surfaces handed off, {loop_skips} skipped on the loop's paths (stream skips {}), worst stream share of a tick {worst_stream:?}, skipped_stream_frames {}",
        reports.len(),
        state.skipped_stream_frames.by_path(),
        state.skipped_stream_frames.load(Ordering::SeqCst)
    );
    // R51's pattern: the structure, on every machine.
    assert_eq!(
        sent + loop_skips,
        reports.len() as u64,
        "every tick's stream work ends in a handoff or in a skip counted on the loop's own paths"
    );
    dbl.with(|r| {
        assert_eq!(r.parse_error, None);
        assert!(
            arrived,
            "video {} / audio {} must arrive",
            r.video_media().len(),
            r.audio_media().len()
        );
        let first = r.first_video_on(1).expect("video arrived");
        assert!(
            Received::is_video_seq(first),
            "the encoder's sequence header goes first"
        );
        assert!(
            r.video_media()
                .iter()
                .any(|(_, _, p)| p.starts_with(&[0x17, 0x01])),
            "a keyframe NALU arrives"
        );
        let ts: Vec<u32> = r.video_media().iter().map(|(_, t, _)| *t).collect();
        assert_timeline_at(&ts, 30);
        assert_eq!(r.audio_seq_payload(), Some(&[0xAF, 0x00, 0x11, 0x90][..]));
    });
    // The share measures the machine (R51's pattern, R39's class).
    if on_the_normative_machine() {
        assert!(
            worst_stream < Duration::from_millis(5),
            "the loop's stream work is a surface loan and a try_send, never an encode ({worst_stream:?})"
        );
    } else {
        eprintln!(
            "SKIP normative: the loop's stream share under 5 ms each tick (at most {worst_stream:?}) — a GitHub Actions runner (GITHUB_ACTIONS=true), not the reference machine (SPEC §0.3)"
        );
    }
}

/// The show's frame rate is the stream's: a 60 fps show streams at 60 fps
/// (timestamps step 16–17 ms), and the manifest's bitrates are the stream's.
/// PR #30 opened the encoder at a hardcoded 30 fps / 8 Mbps.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sixty_fps_show_streams_at_sixty_with_its_bitrates() {
    let _serial = SERIAL.lock().await;
    let (state, handler, _) = harness_at(60);
    let Some(mut render) = live_rig_or_skip(&state).await else {
        return;
    };
    let dbl = TestDouble::start();
    let (_pkg, pkg_path) = write_package_with(
        &dbl.url("live", "sixty"),
        60,
        serde_json::json!({ "videoBitrateKbps": 6000, "audioBitrateKbps": 128 }),
    );
    load_and_start(&handler, &pkg_path).await;
    handler
        .apply(&directive("stream.start", 3, serde_json::json!({})))
        .await
        .expect("stream.start must open");
    let params = state
        .stream_session
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .params();
    assert_eq!(params.fps, 60, "the stream runs at the show's rate");
    assert_eq!(
        params.video_bitrate_bps, 6_000_000,
        "videoBitrateKbps reaches the encoder"
    );
    assert_eq!(
        params.audio_bitrate_bps, 128_000,
        "audioBitrateKbps reaches the codec"
    );
    let _ = run_frames(&mut render, &state, 60, 120).await;
    let arrived = poll_until(Duration::from_secs(5), || {
        dbl.with(|r| r.video_media().len() >= 60)
    })
    .await;
    handler
        .apply(&directive("stream.stop", 4, serde_json::json!({})))
        .await
        .expect("stream.stop must succeed");
    dbl.with(|r| {
        assert!(
            arrived,
            "60 fps frames must arrive (got {})",
            r.video_media().len()
        );
        let ts: Vec<u32> = r.video_media().iter().map(|(_, t, _)| *t).collect();
        assert_timeline_at(&ts, 60);
        let one_step = ts.windows(2).filter(|w| w[1] - w[0] <= 17).count();
        assert!(
            one_step * 2 > ts.len(),
            "most steps are one 60 fps period (16–17 ms): {one_step} of {}",
            ts.len() - 1
        );
    });
}

/// Two streams in a row: the second opens with its own sequence header —
/// per-stream state lives and dies with the stream thread, by construction.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn second_stream_emits_seq_header_first() {
    let _serial = SERIAL.lock().await;
    let (state, handler, _) = harness();
    let Some(mut render) = live_rig_or_skip(&state).await else {
        return;
    };
    let dbl1 = TestDouble::start();
    let dbl2 = TestDouble::start();
    let (_pkg, pkg_path) = write_package(&dbl1.url("live", "one"));
    load_and_start(&handler, &pkg_path).await;
    for (sv, dbl) in [(3u64, &dbl1), (5u64, &dbl2)] {
        handler
            .apply(&directive(
                "stream.start",
                sv,
                serde_json::json!({ "url": dbl.url("live", "k") }),
            ))
            .await
            .expect("stream.start must open");
        let _ = run_frames(&mut render, &state, 30, 30).await;
        assert!(
            poll_until(Duration::from_secs(5), || dbl
                .with(|r| r.video_media().len() >= 10))
            .await
        );
        handler
            .apply(&directive("stream.stop", sv + 1, serde_json::json!({})))
            .await
            .expect("stream.stop must succeed");
        dbl.with(|r| {
            let first = r.first_video_on(1).expect("video arrived");
            assert!(
                Received::is_video_seq(first),
                "stream {sv}: the first video payload is the AVC sequence header"
            );
        });
    }
}

/// Both outputs live on the zero-copy path: one composite, two holders. The
/// stream takes the record loan's surface (its own pool is never touched),
/// and a stream never costs record a frame (G1).
///
/// R46 (the user's ruling of 2026-11-04): on `macos-15` the strict count
/// failed 9 of 10 runs alone and 8 of 20 in the workspace (the census, #83),
/// on #80's head and #81's alike. Its first re-scope asserted that every
/// record skip was an over-budget draw, and CI disproved it (#84's run
/// `41893860656`: record skips 7, over-budget draws 0, stream skips 7, the
/// stream's own pool untouched). The two counters total skips from several
/// paths, the loop's and the outputs' threads', so each skip is now counted
/// under its path (`record::SkipPath`, the user's ruling of the same day,
/// item 1), and every machine asserts the accounting: the paths sum to each
/// total, and the over-budget path is exactly the reports' over-budget draws
/// (the same value decided both). The strict bound, no record skip at all,
/// is asserted on the normative machine and in the soak.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn both_live_stream_shares_the_record_composite() {
    let _serial = SERIAL.lock().await;
    let (state, handler, _) = harness();
    let Some(mut render) = live_rig_or_skip(&state).await else {
        return;
    };
    let dbl = TestDouble::start();
    let (_pkg, pkg_path, _rec) =
        write_record_package(&dbl.url("live", "both"), serde_json::json!({}));
    load_and_start(&handler, &pkg_path).await;
    handler
        .apply(&directive("record.start", 3, serde_json::json!({})))
        .await
        .expect("record.start must open");
    handler
        .apply(&directive("stream.start", 4, serde_json::json!({})))
        .await
        .expect("stream.start must open");
    assert_eq!(*state.record_state.lock().unwrap(), RecordState::Recording);
    let own_pool = state
        .stream_session
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .surface_pool()
        .expect("the stream owns a pool");
    let master_skips0 = state.skipped_master_frames.load(Ordering::SeqCst);
    let dropped0 = dropped(&state);
    let reports = run_frames(&mut render, &state, 30, 60).await;
    let master_skips = state.skipped_master_frames.load(Ordering::SeqCst) - master_skips0;
    let drops = dropped(&state) - dropped0;
    let arrived = poll_until(Duration::from_secs(5), || {
        dbl.with(|r| r.video_media().len() >= 30)
    })
    .await;
    let own_taken = own_pool.acquisitions();
    handler
        .apply(&directive("stream.stop", 5, serde_json::json!({})))
        .await
        .expect("stream.stop must succeed");
    handler
        .apply(&directive("record.stop", 6, serde_json::json!({})))
        .await
        .expect("record.stop must succeed");
    // Read once both outputs' threads have stopped: their own skips are in,
    // and nothing counts while the totals and paths are read.
    let record = &state.skipped_record_frames;
    let stream = &state.skipped_stream_frames;
    let record_skips = record.load(Ordering::SeqCst);
    let stream_skips = stream.load(Ordering::SeqCst);
    // Every tick here records and the loop runs the clock, so each running
    // tick's draw was checked against one frame's budget.
    let budget = Duration::from_secs_f64(1.0 / 30.0);
    let over_budget = reports
        .iter()
        .filter(|r| r.master_frame.is_some() && r.render >= budget)
        .count() as u64;
    eprintln!(
        "BOTH LIVE: {} ticks, record skips {record_skips} ({}), over-budget draws {over_budget}, stream skips {stream_skips} ({}), video {}, master frames never drawn {master_skips}, View drops {drops}",
        reports.len(),
        record.by_path(),
        stream.by_path(),
        dbl.with(|r| r.video_media().len())
    );
    assert!(
        arrived,
        "the stream receives frames from the shared composite"
    );
    // G1: while the take holds a surface, the stream shares it. Its own pool
    // lends only on a tick whose take skipped before the draw (record's "no
    // surface"; tick.rs: "a take that skipped pre-draw: the stream's own
    // pool"). A loaded runner exhausts the take's pool now and then: main
    // d74ebfc's rust run 46824419341 had record "no surface 1" and one
    // own-pool loan, against the old `own_taken == 0` ([CI-read] 2026-12-02).
    // A stream that stopped sharing would loan on every tick.
    let record_no_surface = record.path(nbe_engine::record::SkipPath::NoSurface);
    assert!(
        own_taken <= record_no_surface,
        "the stream shares the take's composite: its own pool lends only when the take had no surface \
         (own-pool loans {own_taken}, record no-surface skips {record_no_surface})"
    );
    // R46's accounting: each skip under exactly one path, the paths summing
    // to the total.
    assert_eq!(
        record.paths_total(),
        record_skips,
        "every record skip is counted under one path"
    );
    assert_eq!(
        stream.paths_total(),
        stream_skips,
        "every stream skip is counted under one path"
    );
    assert_eq!(
        record.path(nbe_engine::record::SkipPath::OverBudget),
        over_budget,
        "the over-budget path is exactly the loop's over-budget draws"
    );
    // The bound measures the machine (R46, R9's class).
    if on_the_normative_machine() {
        assert_eq!(record_skips, 0, "a live stream never costs record a frame");
    } else {
        eprintln!(
            "SKIP normative: no record skip beside a live stream (record skips {record_skips}: {}) — a GitHub Actions runner (GITHUB_ACTIONS=true), not the reference machine (SPEC §0.3)",
            record.by_path()
        );
    }
}

/// A CPU-readback take beside a live stream: the take draws to the built-in
/// target and reads back; the stream draws into its own pool's surface. Both
/// progress.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cpu_record_beside_live_stream_still_feeds() {
    let _serial = SERIAL.lock().await;
    let (state, handler, _) = harness();
    let Some(mut render) = live_rig_or_skip(&state).await else {
        return;
    };
    let dbl = TestDouble::start();
    let (_pkg, pkg_path, _rec) = write_record_package(
        &dbl.url("live", "cpu"),
        serde_json::json!({ "tapPath": "cpuReadback" }),
    );
    load_and_start(&handler, &pkg_path).await;
    handler
        .apply(&directive("record.start", 3, serde_json::json!({})))
        .await
        .expect("record.start must open");
    handler
        .apply(&directive("stream.start", 4, serde_json::json!({})))
        .await
        .expect("stream.start must open");
    let reports = run_frames(&mut render, &state, 30, 45).await;
    let arrived = poll_until(Duration::from_secs(5), || {
        dbl.with(|r| r.video_media().len() >= 20)
    })
    .await;
    handler
        .apply(&directive("stream.stop", 5, serde_json::json!({})))
        .await
        .expect("stream.stop must succeed");
    handler
        .apply(&directive("record.stop", 6, serde_json::json!({})))
        .await
        .expect("record.stop must succeed");
    assert!(
        arrived,
        "the stream feeds from its own pool beside a CPU take"
    );
    assert!(
        reports.iter().filter(|r| r.stream_sent).count() >= 20,
        "surfaces were handed off"
    );
}

/// Past this a wait is a hang, and its test fails: it turns a hang into a red
/// and measures nothing (R36's guards, R39). A loop that holds never waits
/// this long.
const HANG: Duration = Duration::from_secs(30);

/// The loop's own stream paths (`tick`): its pool busy before the draw, no
/// draw after it, its queue full at the handoff. The stream thread counts on
/// the others.
const LOOP_STREAM_PATHS: [nbe_engine::record::SkipPath; 3] = [
    nbe_engine::record::SkipPath::NoSurface,
    nbe_engine::record::SkipPath::NoDraw,
    nbe_engine::record::SkipPath::QueueFull,
];

fn loop_stream_skips(state: &Arc<EngineState>) -> u64 {
    LOOP_STREAM_PATHS
        .iter()
        .map(|&p| state.skipped_stream_frames.path(p))
        .sum()
}

/// The ingest, held dead on its port until the test releases it or [`HANG`]
/// passes. At `HANG` it returns on its own, so a loop that waits on the
/// transport is let go, and its test reads red, not a hang (R51).
struct HeldIngest {
    done: std::sync::mpsc::Sender<()>,
    waiter: std::thread::JoinHandle<Option<TestDouble>>,
}

impl HeldIngest {
    fn hold(port: u16) -> Self {
        let (done, released) = std::sync::mpsc::channel();
        let waiter = std::thread::spawn(move || match released.recv_timeout(HANG) {
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Some(TestDouble::start_on(port)),
            _ => None,
        });
        Self { done, waiter }
    }

    /// `None` when the ingest was still held; the returned ingest when
    /// `HANG` brought it back.
    fn release(self) -> Option<TestDouble> {
        let _ = self.done.send(());
        self.waiter.join().expect("the held ingest's thread")
    }
}

/// Survival (§9.5): kill the ingest mid-stream while the real loop runs. The
/// View never notices (no dropped frames), the loop's stream work stays a
/// send, the transport reads Reconnecting, and when the ingest returns the
/// stream resumes on its own — re-announcing its codecs first.
///
/// Since v0.4.6 the redial is also ON THE WIRE: the tick's
/// `streamTransportState` reads `live` → `reconnecting` → `live` → `closed`
/// across the kill, the return and the stop, while the engine's `streamState`
/// stays Live throughout the redial.
///
/// The census (#83, the user's ruling of 2026-11-04): on `macos-15` the View
/// dropped a frame across the kill in 5 of 20 runs alone and 1 of 20 in the
/// workspace, while the loop's stream share stayed at most 160 µs. What a
/// dead transport could cost the View is the loop waiting on it, and every
/// machine asserts that it never does. A dropped frame with the loop not
/// waiting is the machine's own wake or draw, so the strict count, no drop
/// at all, is asserted on the normative machine and in the soak.
///
/// R51 (filed 2026-11-06): #84 asserted "never waits" as the loop's stream
/// share under 5 ms each tick, on every machine, and a `macos-15` runner read
/// 10.77 ms (run 42222931837), a wall-clock limit of R39's class. Every
/// machine now asserts the structure: the ingest stays dead until the loop
/// has drawn its ticks beside it, so a loop that waits on the transport never
/// gets there (at [`HANG`] the ingest returns, the wait ends, and the test
/// reads red, not a hang); and each tick's stream work ends in a handoff or
/// in a skip counted on one of the loop's own paths. The 5 ms share is
/// asserted on the normative machine only, beside the strict count.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn transport_death_leaves_the_loop_untouched() {
    let _serial = SERIAL.lock().await;
    let (state, handler, _) = harness();
    let Some(mut render) = live_rig_or_skip(&state).await else {
        return;
    };
    let mut dbl = TestDouble::start();
    let port = dbl.port();
    let (_pkg, pkg_path) = write_package(&dbl.url("live", "survive"));
    load_and_start(&handler, &pkg_path).await;
    handler
        .apply(&directive("stream.start", 3, serde_json::json!({})))
        .await
        .expect("stream.start must open");
    let _ = run_frames(&mut render, &state, 30, 30).await;
    assert!(
        poll_until(Duration::from_secs(5), || dbl
            .with(|r| r.video_media().len() >= 10))
        .await
    );
    assert_eq!(
        tick_transport_state(&state),
        "live",
        "media is flowing: the tick reads live"
    );

    let before = dropped(&state);
    let loop_skips_before = loop_stream_skips(&state);
    dbl.kill();
    let held = HeldIngest::hold(port);
    let during = run_frames(&mut render, &state, 30, 60).await;
    let returned = held.release();
    let after = dropped(&state);
    let loop_skips = loop_stream_skips(&state) - loop_skips_before;
    let sent = during.iter().filter(|r| r.stream_sent).count() as u64;
    assert!(
        returned.is_none(),
        "the loop waited on the transport: it drew its {} ticks only after the ingest returned at {HANG:?}",
        during.len()
    );
    assert_eq!(
        publisher_state_of(&state),
        PublisherState::Reconnecting,
        "the transport reads Reconnecting"
    );
    assert_eq!(
        tick_transport_state(&state),
        "reconnecting",
        "the redial is visible on the wire (v0.4.6), not only inside the engine"
    );
    assert_eq!(
        *state.stream_state.lock().unwrap(),
        StreamState::Live,
        "the stream stays Live"
    );
    let worst = during.iter().map(|r| r.stream).max().unwrap();
    eprintln!(
        "SURVIVAL: dropped {before} → {after} across the kill; {} ticks, {sent} handed off, {loop_skips} skipped on the loop's paths (stream skips {}); worst stream share {worst:?}",
        during.len(),
        state.skipped_stream_frames.by_path()
    );
    // R51: the structure, on every machine.
    assert_eq!(
        sent + loop_skips,
        during.len() as u64,
        "every tick's stream work ends in a handoff or in a skip counted on the loop's own paths"
    );
    // The share and the count measure the machine (R51; the census, R9's class).
    if on_the_normative_machine() {
        assert!(
            worst < Duration::from_millis(5),
            "the loop never waits on the transport ({worst:?})"
        );
        assert_eq!(
            after - before,
            0,
            "a dead transport never drops a View frame"
        );
    } else {
        eprintln!(
            "SKIP normative: the loop's stream share under 5 ms each tick (at most {worst:?}) and no View frame dropped across the kill (dropped {before} → {after}) — a GitHub Actions runner (GITHUB_ACTIONS=true), not the reference machine (SPEC §0.3)"
        );
    }

    let dbl2 = TestDouble::start_on(port);
    let _ = run_frames(&mut render, &state, 30, 60).await;
    assert!(
        poll_until(Duration::from_secs(5), || dbl2
            .with(|r| r.video_media().len() >= 10))
        .await,
        "the stream resumes on the returned ingest without operator action"
    );
    assert_eq!(
        tick_transport_state(&state),
        "live",
        "the resumed transport reads live again"
    );
    handler
        .apply(&directive("stream.stop", 4, serde_json::json!({})))
        .await
        .expect("stream.stop must succeed");
    assert_eq!(
        tick_transport_state(&state),
        "closed",
        "a stopped stream's transport reads closed"
    );
    dbl2.with(|r| {
        let first = r.first_video_on(1).expect("video arrived");
        assert!(
            Received::is_video_seq(first),
            "the redial re-announces the codec first"
        );
    });
}

// ---------------------------------------------------------------------------
// REAL RTMP interop against MediaMTX, with the ENGINE's pipeline.
//
// Downloads nothing (the binary arrives out of band in /tmp only — never
// committed): probes `/tmp/mediamtx-test/mediamtx` then `/tmp/mediamtx` and
// skips loudly when absent. The server's own log is the proof.
// ---------------------------------------------------------------------------

fn mediamtx_binary() -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    ["/tmp/mediamtx-test/mediamtx", "/tmp/mediamtx"]
        .iter()
        .map(std::path::PathBuf::from)
        .find(|p| {
            std::fs::metadata(p)
                .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
        })
}

fn tcp_open(addr: &str) -> bool {
    std::net::TcpStream::connect(addr).is_ok()
}

/// The engine publishes to a REAL MediaMTX: `stream.start`, the production
/// loop, the stream thread's VideoToolbox H.264 and AudioToolbox AAC of the
/// audio driver's master mix. MediaMTX's own log line
/// `2 tracks (H264, MPEG-4 Audio)` must come from that pipeline — PR #30's
/// version fed hand-written audio from inside the test.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mediamtx_proof_engine_pipeline_publishes_h264_and_aac() {
    let _serial = SERIAL.lock().await;
    let Some(bin) = mediamtx_binary() else {
        eprintln!(
            "SKIP: MediaMTX proof needs the out-of-band binary at /tmp/mediamtx-test/mediamtx \
             (or /tmp/mediamtx), never committed. The in-process double is the CI path."
        );
        return;
    };
    let (state, handler, _) = harness();
    let Some(mut render) = live_rig_or_skip(&state).await else {
        return;
    };
    let workdir = tempfile::Builder::new()
        .prefix("nbe-mediamtx-proof")
        .tempdir_in("/tmp")
        .expect("proof workdir in /tmp must succeed");
    let cfg = workdir.path().join("mediamtx.yml");
    std::fs::write(
        &cfg,
        "logLevel: debug\napi: true\napiAddress: 127.0.0.1:19998\nrtmpAddress: 127.0.0.1:1935\n\
         paths:\n  live/nbe-proof:\n",
    )
    .unwrap();
    let log_path = workdir.path().join("server.log");
    let log_file = std::fs::File::create(&log_path).unwrap();
    let mut child = std::process::Command::new(&bin)
        .arg(&cfg)
        .current_dir(workdir.path())
        .stdout(std::process::Stdio::from(log_file.try_clone().unwrap()))
        .stderr(std::process::Stdio::from(log_file))
        .spawn()
        .expect("mediamtx must spawn");
    let kill = |child: &mut std::process::Child| {
        let _ = child.kill();
        let _ = child.wait();
    };
    let mut ready = false;
    for _ in 0..100 {
        if tcp_open("127.0.0.1:1935") && tcp_open("127.0.0.1:19998") {
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    if !ready {
        let log = std::fs::read_to_string(&log_path).unwrap_or_default();
        kill(&mut child);
        panic!("MediaMTX did not open RTMP/API listeners; server log:\n{log}");
    }

    let audio = nbe_engine::audio_driver::spawn(state.clone(), 30);
    let (_pkg, pkg_path) = write_package("rtmp://127.0.0.1:1935/live/nbe-proof");
    load_and_start(&handler, &pkg_path).await;
    handler
        .apply(&directive("stream.start", 3, serde_json::json!({})))
        .await
        .expect("stream.start at MediaMTX must open");
    // ~4 s of show: gortmplib settles tracks after a ~2 s timestamp span.
    let _ = run_frames(&mut render, &state, 30, 120).await;

    let mut tracks_line = None;
    let mut publishing_line = None;
    for _ in 0..50 {
        let log = std::fs::read_to_string(&log_path).unwrap_or_default();
        for line in log.lines() {
            if line.contains("2 tracks (H264, MPEG-4 Audio)") {
                tracks_line = Some(line.to_string());
            }
            if line.contains("is publishing to path 'live/nbe-proof'") {
                publishing_line = Some(line.to_string());
            }
        }
        if tracks_line.is_some() && publishing_line.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let _ = handler
        .apply(&directive("stream.stop", 4, serde_json::json!({})))
        .await;
    audio.stop();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let log = std::fs::read_to_string(&log_path).unwrap_or_default();
    kill(&mut child);
    // Complaints about OUR connection or path (MediaMTX also warns at
    // startup about unrelated listeners, e.g. generating a MoQ certificate).
    let problems: Vec<&str> = log
        .lines()
        .filter(|l| l.contains(" ERR ") || l.contains(" WAR "))
        .filter(|l| l.contains("[RTMP]") || l.contains("nbe-proof"))
        .collect();
    match (tracks_line, publishing_line) {
        (Some(t), Some(p)) => {
            eprintln!("MEDIAMTX-PROOF {t}");
            eprintln!("MEDIAMTX-PROOF {p}");
            for l in &problems {
                eprintln!("MEDIAMTX-PROOF server complaint: {l}");
            }
        }
        _ => panic!("MediaMTX shows no incoming H.264+AAC stream; server log:\n{log}"),
    }
    assert!(
        problems.is_empty(),
        "MediaMTX must not complain about the engine's stream:\n{}",
        problems.join("\n")
    );
}

// ---------------------------------------------------------------------------
// MEASUREMENT, not a gate (`--ignored`): the loop's timed region with and
// without live outputs, and `stream.start` / `stream.stop` on the directive
// path. Thresholds belong to the soak (quiescent reference machine); this
// prints the numbers docs/09-measurements.md records, with the load.
// ---------------------------------------------------------------------------

fn load_1m() -> String {
    let out = std::process::Command::new("sysctl")
        .args(["-n", "vm.loadavg"])
        .output()
        .expect("sysctl must run");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// This process's cumulative CPU time (user + system), from `ps`.
fn cpu_seconds() -> f64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "time=", "-p", &std::process::id().to_string()])
        .output()
        .expect("ps must run");
    let t = String::from_utf8_lossy(&out.stdout).trim().to_string();
    // [[hh:]mm:]ss.xx
    t.split(':').fold(0.0, |acc, part| {
        acc * 60.0 + part.parse::<f64>().unwrap_or(0.0)
    })
}

fn summarize(label: &str, xs: &[Duration], budget: Duration) -> String {
    let mut ms: Vec<f64> = xs.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = ms.len();
    let mean = ms.iter().sum::<f64>() / n as f64;
    let pct = |p: f64| ms[((n as f64 * p).ceil() as usize).clamp(1, n) - 1];
    let over = xs.iter().filter(|d| **d > budget).count();
    format!(
        "{label}: n={n} mean={mean:.3} p50={:.3} p95={:.3} max={:.3} over_budget={over}",
        pct(0.50),
        pct(0.95),
        ms[n - 1]
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement: run with --ignored --nocapture on a quiescent machine"]
async fn measure_loop_timed_region_by_output() {
    let _serial = SERIAL.lock().await;
    let (state, handler, _) = harness();
    let Some(mut render) = live_rig_or_skip(&state).await else {
        return;
    };
    let audio = nbe_engine::audio_driver::spawn(state.clone(), 30);
    let dbl = TestDouble::start();
    let (_pkg, pkg_path, _rec) =
        write_record_package(&dbl.url("live", "measure"), serde_json::json!({}));
    load_and_start(&handler, &pkg_path).await;
    let budget = Duration::from_secs_f64(1.0 / 30.0);
    let mut sv = 10u64;
    let mut apply = |cmd: &'static str| {
        sv += 1;
        (directive(cmd, sv, serde_json::json!({})), cmd)
    };
    // Warm the loop (first-frame shader/pipeline costs are not the outputs').
    let _ = run_frames(&mut render, &state, 30, 60).await;
    for config in ["none", "record", "stream", "both"] {
        if matches!(config, "record" | "both") {
            let (d, _) = apply("record.start");
            handler.apply(&d).await.expect("record.start");
        }
        if matches!(config, "stream" | "both") {
            let (d, _) = apply("stream.start");
            let t = Instant::now();
            handler.apply(&d).await.expect("stream.start");
            println!(
                "MEASURE [{config}] stream.start directive: {:?}",
                t.elapsed()
            );
        }
        let skipped_r0 = state.skipped_record_frames.load(Ordering::SeqCst);
        let skipped_s0 = state.skipped_stream_frames.load(Ordering::SeqCst);
        let dropped0 = dropped(&state);
        let load_before = load_1m();
        let cpu0 = cpu_seconds();
        let wall0 = Instant::now();
        let reports = run_frames(&mut render, &state, 30, 300).await;
        let wall = wall0.elapsed().as_secs_f64();
        let cpu = cpu_seconds() - cpu0;
        let load_after = load_1m();
        let totals: Vec<Duration> = reports.iter().map(|r| r.total).collect();
        let streams: Vec<Duration> = reports.iter().map(|r| r.stream).collect();
        let records: Vec<Duration> = reports.iter().map(|r| r.record).collect();
        println!("MEASURE [{config}] load before {load_before} after {load_after}");
        println!(
            "MEASURE [{config}] {}",
            summarize("tick total ms", &totals, budget)
        );
        println!(
            "MEASURE [{config}] {}",
            summarize("stream share ms", &streams, budget)
        );
        println!(
            "MEASURE [{config}] {}",
            summarize("record share ms", &records, budget)
        );
        println!(
            "MEASURE [{config}] process CPU {:.1}% of one core over {wall:.1} s; record skips {}; stream skips {}; View drops {}",
            cpu / wall * 100.0,
            state.skipped_record_frames.load(Ordering::SeqCst) - skipped_r0,
            state.skipped_stream_frames.load(Ordering::SeqCst) - skipped_s0,
            dropped(&state) - dropped0
        );
        if let Some(s) = state.stream_session.lock().unwrap().as_ref() {
            let st = s.stats();
            let frames = st.video_frames_encoded.load(Ordering::SeqCst).max(1);
            println!(
                "MEASURE [{config}] stream thread: encoder open {} µs (on the thread), {} frames encoded, mean encode call {:.3} ms (on the thread)",
                st.encoder_open_us.load(Ordering::SeqCst),
                frames,
                st.encode_us_total.load(Ordering::SeqCst) as f64 / frames as f64 / 1000.0
            );
        }
        if matches!(config, "stream" | "both") {
            let (d, _) = apply("stream.stop");
            let t = Instant::now();
            handler.apply(&d).await.expect("stream.stop");
            println!(
                "MEASURE [{config}] stream.stop directive: {:?}",
                t.elapsed()
            );
        }
        if matches!(config, "record" | "both") {
            let (d, _) = apply("record.stop");
            let _ = handler.apply(&d).await;
        }
    }
    // stream.start on the directive path, ten cycles.
    let mut starts = Vec::new();
    for _ in 0..10 {
        let (d, _) = apply("stream.start");
        let t = Instant::now();
        handler.apply(&d).await.expect("stream.start");
        starts.push(t.elapsed());
        let (d, _) = apply("stream.stop");
        handler.apply(&d).await.expect("stream.stop");
    }
    println!(
        "MEASURE {}",
        summarize("stream.start directive ms (10 cycles)", &starts, budget)
    );
    audio.stop();
}

/// SPEC v0.4.40 row 5 (the operator's ruling of 2026-12-08: START on FAILED
/// is a fresh start). §9.1's ceiling holds for a stream that is publishing: a
/// second `stream.start` is refused and the live session is untouched. A
/// stream that is Live by its state but whose publisher is not (its server
/// went away, so it redials) is replaced: the old session closes and the new
/// one publishes to the new endpoint. Still exactly one session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_on_a_publishing_stream_is_refused_and_one_not_publishing_is_replaced() {
    let _serial = SERIAL.lock().await;
    let (state, handler, _) = harness();
    let Some(_render) = live_rig_or_skip(&state).await else {
        return;
    };
    let first = TestDouble::start();
    let (_pkg, pkg_path) = write_package(&first.url("live", "first"));
    load_and_start(&handler, &pkg_path).await;
    handler
        .apply(&directive("stream.start", 3, serde_json::json!({})))
        .await
        .expect("stream.start must open on a machine with encoder + chain");
    assert!(
        poll_until(Duration::from_secs(5), || publisher_state_of(&state)
            == PublisherState::Live)
        .await,
        "the first publisher goes live"
    );
    let endpoint = |s: &Arc<EngineState>| {
        s.stream_session
            .lock()
            .unwrap()
            .as_ref()
            .expect("one session")
            .endpoint()
            .to_string()
    };
    let first_endpoint = endpoint(&state);

    let second = TestDouble::start();
    let err = handler
        .apply(&directive(
            "stream.start",
            4,
            serde_json::json!({ "url": second.url("live", "second") }),
        ))
        .await
        .expect_err("a start on a publishing stream is refused");
    assert!(err.to_string().contains("E_FORBIDDEN_STATE"), "got: {err}");
    assert_eq!(
        endpoint(&state),
        first_endpoint,
        "the live session is untouched"
    );
    assert_eq!(publisher_state_of(&state), PublisherState::Live);

    // The first server goes away: the publisher redials, not publishing.
    drop(first);
    assert!(
        poll_until(Duration::from_secs(5), || publisher_state_of(&state)
            != PublisherState::Live)
        .await,
        "the publisher leaves Live when its server is gone"
    );
    handler
        .apply(&directive(
            "stream.start",
            5,
            serde_json::json!({ "url": second.url("live", "second") }),
        ))
        .await
        .expect("a start on a stream that is not publishing replaces it");
    assert_ne!(
        endpoint(&state),
        first_endpoint,
        "the new session holds the new endpoint"
    );
    assert!(
        poll_until(Duration::from_secs(5), || publisher_state_of(&state)
            == PublisherState::Live)
        .await,
        "the replacement publishes"
    );
    assert_eq!(
        *state.stream_state.lock().unwrap(),
        nbe_engine::state::StreamState::Live
    );
    handler
        .apply(&directive("stream.stop", 6, serde_json::json!({})))
        .await
        .expect("stream.stop must succeed");
}

// ---------------------------------------------------------------------------
// RTMPS (build order B1): the publisher's RTMP session inside TLS.
//
// The TLS end is a front for the plain double above: it terminates TLS with a
// certificate the test's own CA signed and pipes the plaintext to the double,
// so every check the double makes of an RTMP session (dialog, chunking,
// byte-exact media) holds for the session that crossed TLS. The CA and leaves
// come from the openssl CLI (macOS ships LibreSSL as /usr/bin/openssl), RSA
// and SHA-256.
// ---------------------------------------------------------------------------

struct TestPki {
    dir: tempfile::TempDir,
}

impl TestPki {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        openssl(
            dir.path(),
            &[
                // RSA: LibreSSL writes an EC key with explicit curve
                // parameters, which webpki (rightly) does not accept.
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-sha256",
                "-days",
                "2",
                "-subj",
                "/CN=nbe-test-ca",
                "-keyout",
                "ca.key",
                "-out",
                "ca.pem",
            ],
        );
        Self { dir }
    }

    fn ca(&self) -> std::path::PathBuf {
        self.dir.path().join("ca.pem")
    }

    /// A server certificate the CA signs, naming `san` (an openssl
    /// subjectAltName list): (certificate PEM, key PEM).
    fn leaf(&self, name: &str, san: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let d = self.dir.path();
        let (key, csr, cert, ext) = (
            format!("{name}.key"),
            format!("{name}.csr"),
            format!("{name}.pem"),
            format!("{name}.ext"),
        );
        std::fs::write(
            d.join(&ext),
            format!("subjectAltName={san}\nbasicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\n"),
        )
        .expect("ext file");
        openssl(
            d,
            &[
                "req",
                "-new",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-subj",
                "/CN=nbe-test-server",
                "-keyout",
                &key,
                "-out",
                &csr,
            ],
        );
        openssl(
            d,
            &[
                // -sha256: LibreSSL signs with SHA-1 by default, which
                // rustls refuses (as it should).
                "x509",
                "-req",
                "-sha256",
                "-in",
                &csr,
                "-CA",
                "ca.pem",
                "-CAkey",
                "ca.key",
                "-CAcreateserial",
                "-days",
                "2",
                "-extfile",
                &ext,
                "-out",
                &cert,
            ],
        );
        (d.join(cert), d.join(key))
    }
}

fn openssl(dir: &std::path::Path, args: &[&str]) {
    let bin = if std::path::Path::new("/usr/bin/openssl").exists() {
        "/usr/bin/openssl"
    } else {
        "openssl"
    };
    let out = std::process::Command::new(bin)
        .current_dir(dir)
        .args(args)
        .output()
        .expect("the openssl CLI runs");
    assert!(
        out.status.success(),
        "openssl {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn tls_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// A TLS client that trusts the test CA and nothing else.
fn client_trusting(ca: &std::path::Path) -> Arc<rustls::ClientConfig> {
    use rustls::pki_types::pem::PemObject;
    let mut roots = rustls::RootCertStore::empty();
    for cert in rustls::pki_types::CertificateDer::pem_file_iter(ca).expect("CA PEM") {
        roots
            .add(cert.expect("CA cert"))
            .expect("CA into the root store");
    }
    Arc::new(
        rustls::ClientConfig::builder_with_provider(tls_provider())
            .with_safe_default_protocol_versions()
            .expect("TLS versions")
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
}

/// A TLS front for `backend`: each accepted handshake pipes to the backend.
struct TlsFront {
    addr: SocketAddr,
    handshakes: Arc<AtomicU64>,
    refused: Arc<AtomicU64>,
    task: tokio::task::JoinHandle<()>,
}

impl TlsFront {
    async fn start(cert: &std::path::Path, key: &std::path::Path, backend: SocketAddr) -> Self {
        use rustls::pki_types::pem::PemObject;
        let certs = rustls::pki_types::CertificateDer::pem_file_iter(cert)
            .expect("leaf PEM")
            .map(|c| c.expect("leaf cert"))
            .collect::<Vec<_>>();
        let key = rustls::pki_types::PrivateKeyDer::from_pem_file(key).expect("leaf key");
        let config = rustls::ServerConfig::builder_with_provider(tls_provider())
            .with_safe_default_protocol_versions()
            .expect("TLS versions")
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .expect("server cert");
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handshakes = Arc::new(AtomicU64::new(0));
        let refused = Arc::new(AtomicU64::new(0));
        let (h, r) = (handshakes.clone(), refused.clone());
        let task = tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else {
                    return;
                };
                let (acceptor, h, r) = (acceptor.clone(), h.clone(), r.clone());
                tokio::spawn(async move {
                    match acceptor.accept(tcp).await {
                        Ok(mut tls) => {
                            h.fetch_add(1, Ordering::SeqCst);
                            if let Ok(mut plain) = tokio::net::TcpStream::connect(backend).await {
                                let _ = tokio::io::copy_bidirectional(&mut tls, &mut plain).await;
                            }
                        }
                        Err(_) => {
                            r.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                });
            }
        });
        Self {
            addr,
            handshakes,
            refused,
            task,
        }
    }
}

impl Drop for TlsFront {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[test]
fn rtmps_urls_parse_with_tls_and_port_443_by_default() {
    let u = parse_rtmp_url("rtmps://live.example/app/k").expect("rtmps parses");
    assert!(u.tls);
    assert_eq!(
        (u.host.as_str(), u.port, u.app.as_str(), u.key.as_str()),
        ("live.example", 443, "app", "k")
    );
    let u =
        parse_rtmp_url("RTMPS://live.example:4443/app/a/b").expect("scheme is case-insensitive");
    assert!(u.tls);
    assert_eq!((u.port, u.key.as_str()), (4443, "a/b"));
    let u = parse_rtmp_url("rtmp://live.example/app/k").expect("rtmp parses");
    assert!(!u.tls, "rtmp:// stays plain");
    assert_eq!(u.port, 1935);
    for bad in [
        "rtmpx://h/app/k",
        "rtmps:/h/app/k",
        "https://h/app/k",
        "rtmps://h/app",
        "rtmps:///app/k",
    ] {
        assert!(parse_rtmp_url(bad).is_err(), "{bad} is refused");
    }
}

/// The whole session crosses TLS: the dialog lands, and media reassembles
/// byte-exact on the far side of the TLS front.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rtmps_publisher_dialog_and_media_cross_tls() {
    let _serial = SERIAL.lock().await;
    let pki = TestPki::new();
    let (cert, key) = pki.leaf("server", "DNS:localhost,IP:127.0.0.1");
    let dbl = TestDouble::start();
    let front = TlsFront::start(&cert, &key, dbl.addr).await;
    let url = parse_rtmp_url(&format!(
        "rtmps://127.0.0.1:{}/live/key-tls",
        front.addr.port()
    ))
    .expect("url");
    let p = spawn_publisher_with_tls(url, ENVELOPE_BITRATE_BPS, client_trusting(&pki.ca()));
    assert!(
        wait_publisher_live(&p).await,
        "the publisher goes Live through TLS"
    );
    admit(&p, true, video_sequence_header(), 0).await;
    admit(&p, false, audio_sequence_header(), 0).await;
    let mut sent_video = Vec::new();
    for i in 0..30u32 {
        let v = patterned(&[0x27, 0x01, 0, 0, 0], 6000, i);
        admit(&p, true, v.clone(), i * 33).await;
        sent_video.push((i * 33, v));
    }
    let arrived = poll_until(Duration::from_secs(5), || {
        dbl.with(|r| r.parse_error.is_some() || r.video_media().len() >= 30)
    })
    .await;
    dbl.with(|r| {
        assert_eq!(r.parse_error, None);
        assert!(arrived, "all media crosses TLS");
        assert!(r.handshake_ok && r.connect_ok && r.publish_ok);
        assert_eq!((r.app.as_str(), r.key.as_str()), ("live", "key-tls"));
        assert_eq!(
            r.tc_url,
            format!("rtmps://127.0.0.1:{}/live", front.addr.port()),
            "the session names its own scheme in tcUrl"
        );
        let got: Vec<_> = r
            .video_media()
            .iter()
            .map(|(_, t, p)| (*t, p.clone()))
            .collect();
        assert!(
            got == sent_video,
            "video byte-exact at its media ts after TLS"
        );
    });
    assert_eq!(
        front.handshakes.load(Ordering::SeqCst),
        1,
        "one TLS session carried it"
    );
    assert!(p.shutdown_and_wait(Duration::from_secs(2)).await);
}

/// A certificate the client may not trust is a failed dial: the TLS
/// handshake is refused, no RTMP byte reaches the server, the publisher is
/// never Live and keeps redialling. Two ways: the engine's own client (the
/// system trust store) meets the test CA it has never seen; a client that
/// trusts the CA meets a certificate naming another host.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rtmps_refuses_an_untrusted_or_misnamed_certificate() {
    let _serial = SERIAL.lock().await;
    let pki = TestPki::new();
    let (good_cert, good_key) = pki.leaf("server", "DNS:localhost,IP:127.0.0.1");
    let (other_cert, other_key) = pki.leaf("other", "DNS:other.invalid");
    let cases: [(
        &str,
        std::path::PathBuf,
        std::path::PathBuf,
        Option<Arc<rustls::ClientConfig>>,
    ); 2] = [
        (
            "the system trust store does not hold the test CA",
            good_cert,
            good_key,
            None,
        ),
        (
            "the certificate names another host",
            other_cert,
            other_key,
            Some(client_trusting(&pki.ca())),
        ),
    ];
    for (why, cert, key, client) in cases {
        let dbl = TestDouble::start();
        let front = TlsFront::start(&cert, &key, dbl.addr).await;
        let url = parse_rtmp_url(&format!("rtmps://127.0.0.1:{}/live/k", front.addr.port()))
            .expect("url");
        let p = match client {
            Some(c) => spawn_publisher_with_tls(url, ENVELOPE_BITRATE_BPS, c),
            None => spawn_publisher_with_envelope(url, ENVELOPE_BITRATE_BPS),
        };
        let redialled = poll_until(Duration::from_secs(5), || {
            front.refused.load(Ordering::SeqCst) >= 2
        })
        .await;
        assert!(redialled, "{why}: refused, and dialled again");
        assert_ne!(
            p.publisher_state(),
            PublisherState::Live,
            "{why}: never Live"
        );
        assert_eq!(
            front.handshakes.load(Ordering::SeqCst),
            0,
            "{why}: no TLS session"
        );
        dbl.with(|r| assert!(!r.handshake_ok, "{why}: no RTMP byte reached the server"));
        assert!(p.shutdown_and_wait(Duration::from_secs(2)).await);
    }
}

/// A server that takes the TCP connection and never answers the TLS hello
/// holds the dial in its handshake: the handshake times out and the
/// publisher dials again, and a stop lands inside the publisher's stop bound,
/// not after the handshake's timeout.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rtmps_stop_lands_while_the_tls_handshake_hangs() {
    let _serial = SERIAL.lock().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let accepted = Arc::new(AtomicU64::new(0));
    let a = accepted.clone();
    let mute = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((tcp, _)) = listener.accept().await {
            a.fetch_add(1, Ordering::SeqCst);
            held.push(tcp); // never read, never written
        }
    });
    let url = parse_rtmp_url(&format!("rtmps://127.0.0.1:{port}/live/k")).expect("url");
    let pki = TestPki::new();
    let p = spawn_publisher_with_tls(url, ENVELOPE_BITRATE_BPS, client_trusting(&pki.ca()));
    assert!(
        poll_until(Duration::from_secs(5), || accepted.load(Ordering::SeqCst)
            >= 1)
        .await,
        "the dial reached the handshake"
    );
    // The handshake has its own timeout (3 s): a hung one is given up and
    // dialled again, not waited on for ever.
    assert!(
        poll_until(Duration::from_secs(8), || accepted.load(Ordering::SeqCst)
            >= 2)
        .await,
        "a hung handshake times out and the publisher dials again"
    );
    assert_ne!(p.publisher_state(), PublisherState::Live);
    let t0 = Instant::now();
    assert!(
        p.shutdown_and_wait(PublisherHandle::stop_timeout()).await,
        "the publisher stops inside its bound mid-handshake"
    );
    assert!(t0.elapsed() < PublisherHandle::stop_timeout() + Duration::from_millis(200));
    mute.abort();
}

/// SPEC §9.6.4, AC-20 (v0.4.42 row 6; build order B3b): the Preview publish.
/// With no stream running, the engine's Preview reaches an RTMP target as
/// video only, at the Preview's size and a monitor's bitrate: the encoder's
/// sequence header first, a keyframe, frames on the show's timeline, and no
/// audio at all. Every tick ends in a handoff or a skip counted on the
/// publish's own paths; a tick whose Preview did not draw hands nothing on
/// (counted `NoDraw`), so an earlier frame's draw is never encoded again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_preview_publish_sends_the_preview_video_only_at_its_size() {
    let _serial = SERIAL.lock().await;
    let (state, handler, _) = harness();
    let Some(mut render) = live_rig_or_skip(&state).await else {
        return;
    };
    let dbl = TestDouble::start();
    let (_pkg, pkg_path) = write_package(&dbl.url("live", "unused"));
    load_and_start(&handler, &pkg_path).await;
    nbe_engine::record::preview_publish::open(&state, &dbl.url("nbe", "preview"), 30)
        .expect("the Preview publish opens on a machine with encoder + chain");
    let params = state
        .preview_publish
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .params();
    assert_eq!((params.width, params.height, params.fps), (960, 540, 30));
    assert!(params.video_only);
    assert_eq!(params.video_bitrate_bps, 2_500_000);

    let paths = [
        nbe_engine::record::SkipPath::NoSurface,
        nbe_engine::record::SkipPath::NoDraw,
        nbe_engine::record::SkipPath::QueueFull,
    ];
    let skips = |state: &Arc<EngineState>| -> u64 {
        paths
            .iter()
            .map(|&p| state.skipped_preview_frames.path(p))
            .sum()
    };
    let before = skips(&state);
    let reports = run_frames(&mut render, &state, 30, 75).await;
    // Between frames the Preview is back on its own target: a frame that
    // gets no publish surface draws there, never into a surface the encoder
    // may still hold.
    assert!(
        std::ptr::eq(render.preview_target(), &render.targets.preview),
        "the loop hands the Preview back to its own target after each draw"
    );
    let sent = reports.iter().filter(|r| r.preview_sent).count() as u64;
    assert_eq!(
        sent + skips(&state) - before,
        reports.len() as u64,
        "every tick's Preview publish work ends in a handoff or a counted skip ({})",
        state.skipped_preview_frames.by_path()
    );
    assert!(
        reports.iter().all(|r| !r.stream_sent),
        "no stream: the View is handed to nothing"
    );
    let arrived = poll_until(Duration::from_secs(5), || {
        dbl.with(|r| r.video_media().len() >= 45)
    })
    .await;
    dbl.with(|r| {
        assert_eq!(r.parse_error, None);
        assert!(arrived, "video {} must arrive", r.video_media().len());
        let first = r.first_video_on(1).expect("video arrived");
        assert!(
            Received::is_video_seq(first),
            "the encoder's sequence header goes first"
        );
        assert!(
            r.video_media()
                .iter()
                .any(|(_, _, p)| p.starts_with(&[0x17, 0x01])),
            "a keyframe NALU arrives"
        );
        let ts: Vec<u32> = r.video_media().iter().map(|(_, t, _)| *t).collect();
        assert_timeline_at(&ts, 30);
        assert!(r.audio_media().is_empty(), "video only: no audio media");
        assert_eq!(
            r.audio_seq_payload(),
            None,
            "video only: no audio sequence header"
        );
    });

    // A Preview that does not draw hands nothing on.
    let no_draw = state
        .skipped_preview_frames
        .path(nbe_engine::record::SkipPath::NoDraw);
    render.fail_preview = true;
    let failed = run_frames(&mut render, &state, 30, 10).await;
    render.fail_preview = false;
    assert!(
        failed.iter().all(|r| !r.preview_sent),
        "an undrawn Preview is never handed on"
    );
    assert_eq!(
        state
            .skipped_preview_frames
            .path(nbe_engine::record::SkipPath::NoDraw)
            - no_draw,
        10,
        "each undrawn Preview is counted NoDraw"
    );
    eprintln!(
        "PREVIEW PUBLISH: {} ticks, {sent} handed off, skips {}",
        reports.len(),
        state.skipped_preview_frames.by_path()
    );
}

/// `streamDelayMs` and `streamDumps` as the §10.1 tick carries them (spec
/// v0.4.46 row 14).
fn tick_stream_delay(state: &Arc<EngineState>) -> (Option<u64>, Option<u64>) {
    match nbe_engine::telemetry::build_tick_for_dir(state, None) {
        EngineFrame::EngineTelemetry { fields, .. } => {
            (fields.stream_delay_ms, fields.stream_dumps)
        }
        _ => panic!("build_tick_for_dir must emit engineTelemetry"),
    }
}

/// Spec v0.4.46 row 14, end to end on the production loop: a stream started
/// 2 s behind sends the server nothing of the show for its first second;
/// DUMP then drops every picture held, sends the held sound as silence at
/// its own timestamps (the audio timeline has no hole), and the next picture
/// the server sees is a keyframe. The stream stays up and stays behind.
/// Falsified by: the stream thread ignoring `Dump` (held pictures arrive);
/// `DelayLine::dump` dropping the audio (the timeline has a hole); the dump
/// not asking for a keyframe (the first picture after it is an inter frame).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delayed_stream_holds_the_show_and_a_dump_drops_what_it_held() {
    let _serial = SERIAL.lock().await;
    let (state, handler, _) = harness();
    let Some(mut render) = live_rig_or_skip(&state).await else {
        return;
    };
    let audio = nbe_engine::audio_driver::spawn(state.clone(), 30);
    let dbl = TestDouble::start();
    let (_pkg, pkg_path) = write_package(&dbl.url("live", "delay"));
    load_and_start(&handler, &pkg_path).await;
    handler
        .apply(&directive(
            "stream.start",
            3,
            serde_json::json!({ "delaySeconds": 2 }),
        ))
        .await
        .expect("a delayed stream.start opens");
    assert_eq!(
        tick_stream_delay(&state),
        (Some(2000), Some(0)),
        "the tick says how far behind"
    );

    // A second and a half of show, so the dump falls mid-GOP (the encoder's
    // own keyframe comes every second): all of it is still held.
    let before = run_frames(&mut render, &state, 30, 45).await;
    let sent_before = before.iter().filter(|r| r.stream_sent).count() as u32;
    assert!(
        sent_before > 30,
        "the loop handed the stream its frames ({sent_before})"
    );
    let base = tick_stream_base_frame(&state).expect("the stream has its first frame");
    let last = before
        .iter()
        .rev()
        .find_map(|r| r.master_frame)
        .expect("a master frame");
    dbl.with(|r| {
        assert!(
            r.publish_ok,
            "the publish is up: the delay holds the show, not the connection"
        );
        assert_eq!(
            r.video_media().len(),
            0,
            "no picture of the show before its delay"
        );
        assert_eq!(
            r.audio_media().len(),
            0,
            "no sound of the show before its delay"
        );
    });

    handler
        .apply(&directive("stream.dump", 4, serde_json::json!({})))
        .await
        .expect("DUMP is taken on a delayed stream");
    // The held second comes due as silence; then the show after the dump.
    let _after = run_frames(&mut render, &state, 30, 120).await;
    let arrived = poll_until(Duration::from_secs(5), || {
        dbl.with(|r| r.video_media().len() >= 30)
    })
    .await;
    let after_tick = tick_stream_delay(&state);
    handler
        .apply(&directive("stream.stop", 5, serde_json::json!({})))
        .await
        .expect("stream.stop");
    audio.stop();

    // What was made before the dump, in the stream's own time. Frames still
    // queued to the encoder when the dump landed may come after it (the
    // channel's bound): allow them.
    let dump_ts = ((last - base) * 1000 / 30) as u32;
    let slack = 400;
    dbl.with(|r| {
        assert_eq!(r.parse_error, None);
        assert!(
            arrived,
            "the show after the dump arrives ({} pictures)",
            r.video_media().len()
        );
        let video = r.video_media();
        let first = video.first().expect("a picture");
        assert!(
            first.2.starts_with(&[0x17, 0x01]),
            "the first picture the audience gets is a keyframe (ts {})",
            first.1
        );
        // The encoder was asked for it: it is the picture made at the dump,
        // not the GOP's next one half a second on.
        assert!(
            first.1 < dump_ts + 300,
            "the keyframe is the dump's, not the GOP's (first picture {} ms, dump at {dump_ts} ms)",
            first.1
        );
        let held: Vec<u32> = video
            .iter()
            .map(|v| v.1)
            .filter(|t| *t + slack < dump_ts)
            .collect();
        assert!(
            held.is_empty(),
            "no held picture airs: {held:?} (dump at {dump_ts} ms)"
        );
        let audio = r.audio_media();
        let silent: Vec<&(u32, u32, Vec<u8>)> = audio
            .iter()
            .copied()
            .filter(|a| a.1 + slack < dump_ts)
            .collect();
        assert!(
            silent.len() >= 20,
            "the held second airs, as sound packets ({})",
            silent.len()
        );
        let first_silent = &silent[0].2;
        assert!(
            silent.iter().all(|a| &a.2 == first_silent),
            "every held packet airs as the one silent frame"
        );
        let ts: Vec<u32> = audio.iter().map(|a| a.1).collect();
        let worst_gap = ts
            .windows(2)
            .map(|w| w[1].saturating_sub(w[0]))
            .max()
            .unwrap_or(0);
        assert!(
            worst_gap <= 22,
            "the sound's timeline has no hole (worst step {worst_gap} ms)"
        );
        assert_eq!(r.connections, 1, "the stream stayed up through the dump");
    });
    assert_eq!(
        after_tick,
        (Some(2000), Some(1)),
        "one dump, the delay unchanged"
    );
}

/// `streamDrainLeftMs` as the §10.1 tick carries it (spec v0.4.46 row 15).
fn tick_drain_left(state: &Arc<EngineState>) -> Option<u64> {
    match nbe_engine::telemetry::build_tick_for_dir(state, None) {
        EngineFrame::EngineTelemetry { fields, .. } => fields.stream_drain_left_ms,
        _ => panic!("build_tick_for_dir must emit engineTelemetry"),
    }
}

/// Spec v0.4.46 row 15, end to end on the production loop: END STREAM on a
/// stream running 2 s behind is acknowledged at once, and the audience is
/// still sent everything made before the press (the pictures up to it, the
/// sound with no hole), over the one connection, before it closes. While it
/// does, the tick says how long is left and a new start is refused by name;
/// after it, a start is taken.
/// Falsified by: the stop closing the session as before (the last seconds
/// never arrive); the encoder not flushed (the last few pictures never do); the drain on the directive path (the stop takes the delay);
/// the start not waiting (a second publisher to the same destination).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn end_stream_on_a_delayed_stream_sends_the_audience_the_end_first() {
    end_stream_sends_the_end(Duration::ZERO).await;
}

/// The same, on a Mac that stops for longer than the delay as END STREAM is
/// pressed (main's push run at 2235042: 12 pictures seen at the press, 13 at
/// the end). Everything held comes due together, more than the publisher's
/// queue takes, and past the drain's bound. It still goes out whole.
/// Falsified by: a held payload shed when the queue is full; the stream
/// closed with the queue unsent; the drain ended at its bound while it sends;
/// what waited in the thread's queues held as of the stall's end, not the press.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stall_at_the_end_stream_press_costs_the_audience_nothing() {
    end_stream_sends_the_end(Duration::from_millis(3500)).await;
}

/// END STREAM on a delayed stream whose last pictures are out of the delay
/// line but not yet written: a slow uplink is still taking them. The
/// transport closes once they are. No encoder in it: the payloads go straight
/// to the live session's publisher.
/// Falsified by: the drain over once the delay line is empty.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn end_stream_writes_what_the_publisher_still_queues() {
    let _serial = SERIAL.lock().await;
    let dbl = TestDouble::start();
    let (state, _handler, _) = harness();
    let mut session = StreamSession::open(
        dbl.url("live", "queued"),
        zero_copy_selection(),
        StreamParams::new(1920, 1080, 30).with_delay_ms(1000),
        state.skipped_stream_frames.clone(),
    );
    let live = || session.publisher().map(PublisherHandle::publisher_state);
    assert!(
        poll_until(Duration::from_secs(5), || live()
            == Some(PublisherState::Live))
        .await
    );
    // The peer reads nothing: its socket fills, and the rest waits here.
    dbl.stall.store(true, Ordering::SeqCst);
    const PICTURES: u32 = 60;
    for i in 0..PICTURES {
        let p = session.publisher().expect("a live publisher");
        admit(
            p,
            true,
            patterned(&[0x27, 0x01, 0, 0, 0], 60_000, i),
            1000 + i,
        )
        .await;
    }
    let queued = session.publisher().map_or(0, |p| p.buffered_bytes());
    assert!(
        queued > 1_000_000,
        "the pictures wait in the queue ({queued} bytes)"
    );
    let peer = dbl.stall.clone();
    let reads_again = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(400)).await;
        peer.store(false, Ordering::SeqCst);
    });
    session.drain_and_close().await.expect("the drain ends");
    reads_again.await.unwrap();
    let all = || dbl.with(|r| r.video_media().len()) == PICTURES as usize;
    assert!(
        poll_until(Duration::from_secs(2), all).await,
        "every queued picture is written before the close ({} of {PICTURES})",
        dbl.with(|r| r.video_media().len())
    );
}

/// Releases the stall however the test ends.
struct ThreadStall;
impl Drop for ThreadStall {
    fn drop(&mut self) {
        nbe_engine::record::stream::set_thread_stall(Duration::ZERO);
    }
}

/// As many as the stream thread's queue takes.
const LAST_PICTURES: usize = nbe_engine::record::stream::STREAM_CHANNEL_BOUND;

async fn end_stream_sends_the_end(stall: Duration) {
    let _serial = SERIAL.lock().await;
    let _stall = ThreadStall;
    let (state, handler, _) = harness();
    let Some(mut render) = live_rig_or_skip(&state).await else {
        return;
    };
    let audio = nbe_engine::audio_driver::spawn(state.clone(), 30);
    let dbl = TestDouble::start();
    let (_pkg, pkg_path) = write_package(&dbl.url("live", "drain"));
    load_and_start(&handler, &pkg_path).await;
    handler
        .apply(&directive(
            "stream.start",
            3,
            serde_json::json!({ "delaySeconds": 2 }),
        ))
        .await
        .expect("a delayed stream.start opens");
    // The stall takes the thread just before the last pictures: they, and the
    // sound beside them, wait in its queues when END STREAM is pressed.
    let mut before = run_frames(&mut render, &state, 30, 75 - LAST_PICTURES).await;
    nbe_engine::record::stream::set_thread_stall(stall);
    before.extend(run_frames(&mut render, &state, 30, LAST_PICTURES).await);
    let base = tick_stream_base_frame(&state).expect("the stream has its first frame");
    let last = before
        .iter()
        .rev()
        .find_map(|r| r.master_frame)
        .expect("a master frame");
    let stop_ts = ((last - base) * 1000 / 30) as u32;
    let seen_at_press = dbl.with(|r| r.video_media().len());
    let stats = state
        .stream_session
        .lock()
        .unwrap()
        .as_ref()
        .expect("the session is live")
        .stats();

    let pressed = Instant::now();
    handler
        .apply(&directive("stream.stop", 4, serde_json::json!({})))
        .await
        .expect("END STREAM is taken");
    let took = pressed.elapsed();
    assert!(
        took < Duration::from_millis(300),
        "the stop is not held for the delay ({took:?})"
    );
    assert_eq!(
        *state.stream_state.lock().unwrap(),
        StreamState::Idle,
        "the stream is stopped at once"
    );
    let left = tick_drain_left(&state).expect("the tick says the end is still going out");
    assert!(
        left > 1000 && left <= 2000,
        "about the delay is left ({left} ms)"
    );
    let refused = handler
        .apply(&directive("stream.start", 5, serde_json::json!({})))
        .await
        .expect_err("a start waits for the last stream's end");
    assert!(
        refused
            .to_string()
            .contains("still sending its audience the end"),
        "refused by name: {refused}"
    );

    // The loop runs on, its frames going nowhere; the end goes out on its own.
    let _after = run_frames(&mut render, &state, 30, 90).await;
    let done = poll_until(Duration::from_secs(10), || {
        tick_drain_left(&state).is_none()
    })
    .await;
    assert!(
        done,
        "the drain ends ({:?} ms left)",
        tick_drain_left(&state)
    );
    audio.stop();
    dbl.with(|r| {
        assert_eq!(r.parse_error, None);
        let video = r.video_media();
        let last_seen = video.last().map(|v| v.1).unwrap_or(0);
        // Every picture the encoder took reaches the audience: those held for
        // the delay, and the last few, still inside the encoder at the press
        // (four on the reference Mac). One the publisher shed is counted.
        let taken = stats.video_frames_encoded.load(Ordering::SeqCst);
        let shed = state
            .skipped_stream_frames
            .path(nbe_engine::record::SkipPath::Shed);
        let account = format!(
            "{seen_at_press} seen at the press, {} at the end, {taken} taken by the encoder, \
             last picture {last_seen} ms, press at {stop_ts} ms, skips {}; {}",
            video.len(),
            state.skipped_stream_frames.by_path(),
            stats.capture()
        );
        eprintln!("END STREAM: {account}");
        assert_eq!(
            video.len() as u64 + shed,
            taken,
            "every picture made before the press goes out: {account}"
        );
        assert!(
            video.len() > seen_at_press + 30,
            "the held pictures went out after the press: {account}"
        );
        assert!(
            last_seen + 200 >= stop_ts,
            "the audience saw up to the press (last picture {last_seen} ms, press at {stop_ts} ms)"
        );
        let ts: Vec<u32> = r.audio_media().iter().map(|a| a.1).collect();
        let worst_gap = ts
            .windows(2)
            .map(|w| w[1].saturating_sub(w[0]))
            .max()
            .unwrap_or(0);
        assert!(
            worst_gap <= 22,
            "the sound went out whole (worst step {worst_gap} ms)"
        );
        assert_eq!(r.connections, 1, "over the one connection");
    });
    // The sound too: a drain cut off at its bound loses the last of it.
    assert!(
        stats.teardown.at_us(TeardownMark::DoneReceived).is_some(),
        "the drain ended by itself, everything sent: {}",
        stats.capture()
    );
    handler
        .apply(&directive("stream.start", 6, serde_json::json!({})))
        .await
        .expect("once the end is out, a start is taken");
    handler
        .apply(&directive("stream.stop", 7, serde_json::json!({})))
        .await
        .expect("and stopped");
}

// ===========================================================================
// Spec v0.4.46 row 42: one stream, several places at once.
// ===========================================================================

/// The tick's `streamPlaces`: (id, state, trouble, pictures missed).
type Line = (String, String, Option<String>, u64);
fn tick_places(state: &Arc<EngineState>) -> Vec<Line> {
    match nbe_engine::telemetry::build_tick_for_dir(state, None) {
        EngineFrame::EngineTelemetry { fields, .. } => fields
            .stream_places
            .into_iter()
            .map(|p| (p.id, p.state, p.trouble, p.dropped))
            .collect(),
        _ => panic!("build_tick_for_dir must emit engineTelemetry"),
    }
}

fn line(id: &str, state: &str, trouble: Option<&str>) -> Line {
    (id.into(), state.into(), trouble.map(str::to_string), 0)
}

fn to(places: &[(&str, &TestDouble)]) -> serde_json::Value {
    places
        .iter()
        .map(|(id, dbl)| serde_json::json!({ "id": id, "url": dbl.url("live", id) }))
        .collect()
}

/// A 30 fps show with this Mac's own server (`here`), on the production loop.
struct Show {
    state: Arc<EngineState>,
    handler: DirectiveHandler,
    render: RenderLoop,
    audio: nbe_engine::audio_driver::AudioThread,
    here: TestDouble,
    next: u64,
    _pkg: tempfile::TempDir,
}

impl Show {
    async fn or_skip() -> Option<Self> {
        let (state, handler, _) = harness();
        let render = live_rig_or_skip(&state).await?;
        let audio = nbe_engine::audio_driver::spawn(state.clone(), 30);
        let here = TestDouble::start();
        let (_pkg, pkg_path) = write_package(&here.url("live", "here"));
        load_and_start(&handler, &pkg_path).await;
        Some(Self {
            state,
            handler,
            render,
            audio,
            here,
            next: 3,
            _pkg,
        })
    }

    async fn send(&mut self, command: &str, payload: serde_json::Value) {
        self.next += 1;
        let sent = directive(command, self.next, payload);
        self.handler.apply(&sent).await.expect(command);
    }

    async fn run(&mut self, frames: usize) -> usize {
        let reports = run_frames(&mut self.render, &self.state, 30, frames).await;
        reports.iter().filter(|r| r.stream_sent).count()
    }

    async fn live_at(&self, id: &str) -> bool {
        poll_until(Duration::from_secs(5), || {
            tick_places(&self.state)
                .iter()
                .any(|p| p.0 == id && p.1 == "live")
        })
        .await
    }

    async fn end(mut self) {
        self.send("stream.stop", serde_json::json!({})).await;
        self.audio.stop();
    }
}

fn video_ts(dbl: &TestDouble) -> Vec<u32> {
    dbl.with(|r| r.video_media().iter().map(|v| v.1).collect())
}

/// Every place has every picture and sound, the same ones, from one encoder;
/// one that refuses the key is in trouble by name, and costs the others
/// nothing; and this Mac's own server has the show beside them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_stream_goes_to_every_place_and_a_refused_key_is_that_places_trouble() {
    let _serial = SERIAL.lock().await;
    let Some(mut show) = Show::or_skip().await else {
        return;
    };
    let (yt, own) = (TestDouble::start(), TestDouble::start());
    let refuses = DoubleOpts {
        refuse_key: true,
        ..DoubleOpts::default()
    };
    let tw = TestDouble::start_with(0, refuses);
    let places = to(&[("youtube", &yt), ("twitch", &tw), ("custom", &own)]);
    show.send("stream.start", serde_json::json!({ "places": places }))
        .await;
    assert!(show.live_at("youtube").await && show.live_at("custom").await);
    assert!(show.live_at("show").await, "this Mac's own server too");
    let sent = show.run(60).await;
    let lines = tick_places(&show.state);
    assert_eq!(
        lines,
        [
            line("youtube", "live", None),
            line("twitch", "reconnecting", Some("refused")),
            line("custom", "live", None),
            line("show", "live", None),
        ]
    );
    assert_eq!(tick_transport_state(&show.state), "live");
    let all = [&yt, &own, &show.here];
    let arrived = poll_until(Duration::from_secs(5), || {
        all.iter().all(|d| video_ts(d).len() + 3 >= sent)
    })
    .await;
    assert!(arrived, "{sent} sent, {:?} there", all.map(video_ts));
    for dbl in all {
        dbl.with(|r| {
            assert_eq!(r.parse_error, None);
            assert_eq!(r.connections, 1);
            assert!(r.audio_media().len() >= 60, "{}", r.audio_media().len());
        });
        assert_eq!(video_ts(dbl)[..40], video_ts(&yt)[..40], "the same show");
        assert_timeline_at(&video_ts(dbl), 30);
    }
    assert!(tw.with(|r| r.video.is_empty() && r.key == "twitch"));
    // With only the refused one on, the stream is not live: that this Mac's
    // own server has it is no comfort to the operator.
    let refused = to(&[("twitch", &tw)]);
    show.send("stream.place.set", serde_json::json!({ "places": refused }))
        .await;
    assert!(show.live_at("show").await);
    assert_eq!(tick_transport_state(&show.state), "reconnecting");
    show.end().await;
}

/// A place that takes the key and then hangs up has refused it all the same:
/// the operator is sent to the key, and not to the network.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_place_that_hangs_up_on_the_key_has_refused_it() {
    let _serial = SERIAL.lock().await;
    let Some(mut show) = Show::or_skip().await else {
        return;
    };
    let hangs_up = DoubleOpts {
        hang_up: true,
        ..DoubleOpts::default()
    };
    let yt = TestDouble::start_with(0, hangs_up);
    let places = to(&[("youtube", &yt)]);
    show.send("stream.start", serde_json::json!({ "places": places }))
        .await;
    let mut said = Vec::new();
    let again = poll_until(Duration::from_secs(20), || {
        said.extend(tick_places(&show.state).swap_remove(0).2);
        yt.with(|r| r.connections) >= 3
    })
    .await;
    assert!(again, "it is tried again");
    said.dedup();
    assert_eq!(said, ["refused"], "all that was said of it");
    show.end().await;
}

/// A place whose connection takes nothing in misses its own pictures, is said
/// to, and holds up nobody else.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_place_with_no_room_holds_up_nobody_else() {
    let _serial = SERIAL.lock().await;
    let Some(mut show) = Show::or_skip().await else {
        return;
    };
    let (yt, tw) = (TestDouble::start(), TestDouble::start());
    let places = to(&[("twitch", &tw), ("youtube", &yt)]);
    show.send("stream.start", serde_json::json!({ "places": places }))
        .await;
    assert!(show.live_at("youtube").await && show.live_at("twitch").await);
    // Its uplink is full to the last slot.
    tw.stall.store(true, Ordering::SeqCst);
    let slow = {
        let session = show.state.stream_session.lock().unwrap();
        session.as_ref().unwrap().places()[0].clone()
    };
    let full = poll_until(Duration::from_secs(5), || {
        let junk = patterned(&[0x27, 0x01, 0, 0, 0], 50_000, 1);
        while slow.publisher().try_publish_video(junk.clone(), 0) {}
        std::thread::sleep(Duration::from_millis(50));
        !slow.publisher().has_room()
    })
    .await;
    assert!(full, "the slow place's queue is full");
    let before = video_ts(&yt).len();
    let sent = show.run(60).await;
    // An encoder holds a few pictures until more come: how many depends on
    // how fast the Mac is. These push out every one of the 60.
    show.run(15).await;
    let all = poll_until(Duration::from_secs(5), || {
        video_ts(&yt).len() >= before + sent
    })
    .await;
    assert!(all, "{sent} sent, {} there", video_ts(&yt).len() - before);
    assert_timeline_at(&video_ts(&yt), 30);
    let lines = tick_places(&show.state);
    assert!(lines[0].0 == "twitch" && lines[0].1 == "live");
    assert!(lines[0].3 >= 40, "it missed most of {sent}: {}", lines[0].3);
    assert_eq!(lines[1], line("youtube", "live", None));
    tw.stall.store(false, Ordering::SeqCst);
    show.end().await;
}

/// Switched on while the show is live, a place begins with the codecs' own
/// headers and a keyframe, at the stream's own time; switched off, it is let
/// go. The place that stays has the same connection and every picture. The
/// video comes down to what the new one takes, and goes back up after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_place_comes_and_goes_while_the_stream_runs_and_the_others_notice_nothing() {
    let _serial = SERIAL.lock().await;
    let Some(mut show) = Show::or_skip().await else {
        return;
    };
    let bps = |show: &Show| {
        let session = show.state.stream_session.lock().unwrap();
        let stats = session.as_ref().unwrap().stats();
        stats.video_bps.load(Ordering::SeqCst)
    };
    // With no place on it goes to this Mac's own server, and one that is
    // switched on later joins it.
    let (yt, tw) = (TestDouble::start(), TestDouble::start());
    show.send("stream.start", serde_json::json!({})).await;
    assert!(show.live_at("show").await);
    show.run(20).await;
    assert_eq!(bps(&show), 8_000_000);
    let only_yt = to(&[("youtube", &yt)]);
    show.send(
        "stream.place.set",
        serde_json::json!({ "places": only_yt, "maxVideoKbps": 51_000 }),
    )
    .await;
    assert!(show.live_at("youtube").await);
    show.run(45).await;
    assert_eq!(bps(&show), 8_000_000, "no more than the show asks for");
    let both = to(&[("youtube", &yt), ("twitch", &tw)]);
    show.send(
        "stream.place.set",
        serde_json::json!({ "places": both, "maxVideoKbps": 6_000 }),
    )
    .await;
    assert!(show.live_at("twitch").await);
    show.run(60).await;
    assert_eq!(bps(&show), 6_000_000, "at what the least of them takes");
    assert!(
        poll_until(Duration::from_secs(5), || video_ts(&tw).len() >= 20).await,
        "the new place has the show ({})",
        video_ts(&tw).len()
    );
    tw.with(|r| {
        assert_eq!(r.parse_error, None);
        assert!(Received::is_video_seq(r.first_video_on(1).unwrap()));
        let first = r.video_media()[0];
        assert!(first.2.starts_with(&[0x17, 0x01]), "a keyframe first");
        assert!(first.1 > 1_500, "at the stream's own time ({})", first.1);
        assert!(r.audio_seq_payload().is_some() && !r.audio_media().is_empty());
    });

    show.send(
        "stream.place.set",
        serde_json::json!({ "places": only_yt, "maxVideoKbps": 51_000 }),
    )
    .await;
    show.run(30).await;
    let ids: Vec<_> = tick_places(&show.state).into_iter().map(|p| p.0).collect();
    assert_eq!(ids, ["youtube", "show"]);
    assert_eq!(bps(&show), 8_000_000);
    let left_at = video_ts(&tw).len();
    show.run(15).await;
    assert_eq!(
        video_ts(&tw).len(),
        left_at,
        "switched off, nothing goes there"
    );
    for (dbl, who) in [(&show.here, "this Mac"), (&yt, "youtube")] {
        dbl.with(|r| assert_eq!(r.connections, 1, "{who} was never dialled again"));
        assert_timeline_at(&video_ts(dbl), 30);
    }
    show.end().await;
}

/// A stream started on an address the command gave stays there: a place set
/// after is for the next one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stream_on_an_address_of_its_own_stays_there() {
    let _serial = SERIAL.lock().await;
    let Some(mut show) = Show::or_skip().await else {
        return;
    };
    let (own, yt) = (TestDouble::start(), TestDouble::start());
    show.send(
        "stream.start",
        serde_json::json!({ "url": own.url("live", "own"), "places": to(&[("youtube", &yt)]) }),
    )
    .await;
    let live = poll_until(Duration::from_secs(5), || {
        tick_transport_state(&show.state) == "live"
    })
    .await;
    assert!(live);
    show.send(
        "stream.place.set",
        serde_json::json!({ "places": to(&[("youtube", &yt)]) }),
    )
    .await;
    show.run(20).await;
    assert_eq!(tick_places(&show.state), [], "it is at none of the places");
    assert!(poll_until(Duration::from_secs(5), || !video_ts(&own).is_empty()).await);
    let nobody = |d: &TestDouble| d.with(|r| r.connections) == 0;
    assert!(nobody(&yt) && nobody(&show.here));
    show.end().await;
    // With nothing live there is nothing to change, and it is no error.
    let (state, handler, _) = harness();
    let set = serde_json::json!({ "places": to(&[("youtube", &yt)]) });
    let sent = directive("stream.place.set", 1, set);
    handler.apply(&sent).await.expect("for the next stream");
    assert!(state.stream_session.lock().unwrap().is_none());
    let none = directive("stream.place.set", 2, serde_json::json!({ "places": [] }));
    assert!(handler.apply(&none).await.is_err());
    // What cannot be read is refused by its name: its address has a key in
    // it, and a refusal is shown and logged.
    for bad in [
        "http://a.example/live/the-key",
        "rtmp://a.example:port/live/the-key",
    ] {
        let wrong = serde_json::json!({ "places": [{ "id": "custom", "url": bad }] });
        let sent = directive("stream.place.set", 3, wrong);
        let why = handler.apply(&sent).await.expect_err("no such address");
        let why = format!("{why} {why:?}");
        assert!(why.contains("custom") && !why.contains("the-key"), "{why}");
    }
}

/// Behind by a second: DUMP keeps what it held from every place, and END
/// STREAM sends every place the end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dump_and_the_end_are_for_every_place() {
    let _serial = SERIAL.lock().await;
    let Some(mut show) = Show::or_skip().await else {
        return;
    };
    let (yt, tw) = (TestDouble::start(), TestDouble::start());
    let places = to(&[("youtube", &yt), ("twitch", &tw)]);
    show.send(
        "stream.start",
        serde_json::json!({ "places": places, "delaySeconds": 1 }),
    )
    .await;
    assert!(show.live_at("youtube").await && show.live_at("twitch").await);
    show.run(24).await;
    let all = |show: &Show| [video_ts(&yt), video_ts(&tw), video_ts(&show.here)];
    assert!(all(&show).iter().all(|ts| ts.is_empty()), "still held");
    let (base, dumped) = (
        tick_stream_base_frame(&show.state).expect("the stream has its first frame"),
        show.state.master_frame().expect("a master frame"),
    );
    show.send("stream.dump", serde_json::json!({})).await;
    show.run(45).await;
    let last = show.state.master_frame().expect("a master frame");
    let ms = |frame: u64| ((frame - base) * 1000 / 30) as u32;
    show.send("stream.stop", serde_json::json!({})).await;
    let ended = poll_until(Duration::from_secs(6), || {
        tick_drain_left(&show.state).is_none()
    })
    .await;
    assert!(ended, "the audience has had the end");
    for ts in all(&show) {
        let (first, end) = (ts[0], *ts.last().unwrap());
        assert!(
            first + 400 >= ms(dumped),
            "a held picture aired: {first} ms, dumped at {}",
            ms(dumped)
        );
        assert!(
            end + 200 >= ms(last),
            "the end is missing: {end} ms of {}",
            ms(last)
        );
    }
    show.audio.stop();
}

/// The caption data of an FLV video tag: how many entries, and the pair of
/// the first field, if this picture has its turn. `None`: it has none.
fn caption_data(tag: &[u8]) -> Option<(usize, Option<[u8; 2]>)> {
    let mut at = 5;
    while at + 5 <= tag.len() {
        let len = u32::from_be_bytes(tag[at..at + 4].try_into().unwrap()) as usize;
        let unit = &tag[at + 4..at + 4 + len];
        match unit[0] & 0x1F {
            // Its own, whatever else the encoder says beside the picture.
            6 if unit[1] == 4 => {
                let mut bytes = Vec::new();
                for (i, b) in unit.iter().enumerate() {
                    if !(*b == 3 && i >= 2 && unit[i - 2..i] == [0, 0]) {
                        bytes.push(*b);
                    }
                }
                assert_eq!(&bytes[3..11], b"\xB5\x00\x31GA94\x03");
                let count = (bytes[11] & 0x1F) as usize;
                assert_eq!(bytes[11] & 0x40, 0x40, "marked as caption data");
                let entries: Vec<_> = bytes[13..13 + 3 * count].chunks(3).collect();
                let first = entries.iter().find(|e| e[0] == 0xFC);
                return Some((count, first.map(|e| [e[1], e[2]])));
            }
            1..=5 => return None,
            _ => at += 4 + len,
        }
    }
    None
}

/// v0.4.46 row 83, as the viewers of every place have it: caption data with
/// every picture; a caption that was heard of late is on the picture its first
/// word was said on, for the stream runs behind; what a DUMP dropped is in no
/// caption, not in one that comes after it either; and nothing is left on the
/// last picture. Falsified by: the captions put in as a picture is made (late
/// by as long as they were heard late); `Captions` not told of the dump.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_captions_are_on_their_pictures_at_every_place_and_a_dump_takes_them_too() {
    let _serial = SERIAL.lock().await;
    let Some(mut show) = Show::or_skip().await else {
        return;
    };
    let yt = TestDouble::start();
    show.send("captions.set", serde_json::json!({ "on": true }))
        .await;
    let places = to(&[("youtube", &yt)]);
    show.send(
        "stream.start",
        serde_json::json!({ "places": places, "delaySeconds": 2 }),
    )
    .await;
    assert!(show.live_at("youtube").await);
    // Long enough before the first word for its caption to be sent ahead.
    show.run(50).await;
    let now = |show: &Show| show.state.master_frame().expect("a master frame");
    let said = |text: &str, from: u64, ms: u64| {
        let words: Vec<_> = text
            .split(' ')
            .zip(0..)
            .map(|(w, i)| serde_json::json!({ "word": w, "frame": from + 4 * i, "frames": 4 }))
            .collect();
        serde_json::json!({ "text": text, "durationMs": ms, "words": words })
    };
    let good = now(&show) - 12;
    show.send("caption.cue", said("Good evening.", good, 800))
        .await;
    show.run(75).await;
    let pressed = now(&show);
    show.send("caption.cue", said("A bad word", pressed - 9, 3000))
        .await;
    show.send("stream.dump", serde_json::json!({})).await;
    show.send(
        "caption.cue",
        said("The same, heard late", pressed - 25, 3000),
    )
    .await;
    show.run(30).await;
    let after = now(&show);
    show.send("caption.cue", said("After it", after, 15_000))
        .await;
    show.run(60).await;
    let base = tick_stream_base_frame(&show.state).expect("the stream has its first frame");
    show.send("stream.stop", serde_json::json!({})).await;
    let ended = poll_until(Duration::from_secs(8), || {
        tick_drain_left(&show.state).is_none()
    })
    .await;
    show.send("captions.set", serde_json::json!({ "on": false }))
        .await;
    show.audio.stop();
    assert!(ended, "the audience has had the end");

    for (place, dbl) in [("youtube", &yt), ("here", &show.here)] {
        let mut screen = cea608_receiver::Screen::default();
        let mut seen: Vec<(u64, String)> = Vec::new();
        let last = dbl.with(|r| {
            assert_eq!(r.parse_error, None);
            let mut last = 0;
            for (_, ts, tag) in r.video_media() {
                last = base + (u64::from(*ts) * 30 + 500) / 1000;
                let (entries, pair) = caption_data(tag).expect("caption data with every picture");
                assert_eq!(entries, 20, "the standard's share at 30 a second");
                let was = screen.words();
                screen.hear(pair.expect("a pair of the first field, 30 times a second"));
                if screen.words() != was {
                    seen.push((last, screen.words()));
                }
            }
            last
        });
        let words: Vec<_> = seen.iter().map(|(_, w)| w.as_str()).collect();
        assert_eq!(words, ["Good evening.", "", "After it", ""], "{place}");
        // A picture the test's own Mac was late for takes its pair with it.
        for (at, of) in [(seen[0].0, good), (seen[2].0, after)] {
            assert!(
                (of..=of + 4).contains(&at),
                "{place}: at {at}, said at {of}"
            );
        }
        assert!(seen[3].0 <= last, "{place}: nothing on the last picture");
    }
}

/// The control plane reads the same list (`stream-url.test.ts`): what the board
/// says of an address is what is dialled.
#[test]
fn an_address_is_read_as_the_control_plane_reads_it() {
    let list = include_str!("../../nbe-protocol/tests/fixtures/stream_targets.json");
    let list: serde_json::Value = serde_json::from_str(list).unwrap();
    let targets = list["targets"].as_array().unwrap();
    assert!(targets.len() > 40);
    for t in targets {
        let url = t["url"].as_str().unwrap();
        let read = parse_rtmp_url(url).ok();
        assert_eq!(
            read.as_ref().map(|u| u.host.as_str()),
            t["host"].as_str(),
            "{url:?}"
        );
        let here = read.is_some_and(|u| nbe_engine::record::places::is_this_mac(&u.host));
        assert_eq!(Some(here), t["thisMac"].as_bool(), "{url:?}");
    }
}
