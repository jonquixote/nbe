//! WebSocket channel to the control plane (Step 2/2a): connect with the
//! render-role handshake, reconnect with backoff, gate directive application
//! behind show.resync, pump outbound engine frames from a shared queue, and
//! never let channel I/O sit on the same task as the master clock or telemetry.

use crate::directive::DirectiveHandler;
use crate::lock::LockExt;
use crate::state::{EngineState, SharedEngineState, SharedOutgoing};
use crate::telemetry::build_tick_for_dir;
use futures_util::{SinkExt, StreamExt};
use nbe_protocol::DirectiveFrame;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::sync::mpsc;

use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tracing::{error, info, warn};

pub struct EngineConfig {
    pub control_plane_url: String,
    pub token: String,
    pub house_rate: u32,
    /// outbound pump cadence in ms (1 Hz telemetry target).
    pub telemetry_interval_ms: u64,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            control_plane_url: "ws://127.0.0.1:8462/nbe/v0.3".to_string(),
            token: String::new(),
            house_rate: 30,
            telemetry_interval_ms: 1000,
        }
    }
}

/// How often `audioLevels` leaves (v0.4.46 row 26): fast enough that a light
/// moves with a voice, slow enough to cost nothing.
const LEVELS_INTERVAL: Duration = Duration::from_millis(100);

/// The next `audioLevels` frame: every bus's peak since the last one, and
/// the spectrum while the analyzer is on. `None` when no block has been
/// rendered since.
pub fn levels_frame(state: &EngineState) -> Option<nbe_protocol::EngineFrame> {
    let tenth = |db: f64| (db * 10.0).round() / 10.0;
    let peaks = std::mem::take(&mut *state.levels_unread.locked());
    (!peaks.is_empty()).then(|| nbe_protocol::EngineFrame::AudioLevels {
        v: nbe_protocol::PROTOCOL_VERSION.to_string(),
        bus_peak_dbfs: peaks.into_iter().map(|(b, db)| (b, tenth(db))).collect(),
        master_spectrum_db: crate::telemetry::master_spectrum_for_levels(state)
            .map(|bands| bands.into_iter().map(tenth).collect()),
    })
}

/// Where every slideshow is, when that changed since the last one and after a
/// resync (v0.4.46 row 62).
pub fn slides_frame(state: &EngineState) -> Option<nbe_protocol::EngineFrame> {
    let now = state.slides.locked().news()?;
    Some(nbe_protocol::EngineFrame::Slides {
        v: nbe_protocol::PROTOCOL_VERSION.to_string(),
        slides: now.into_iter().map(|at| at.report()).collect(),
    })
}

/// Every clip that is on the View, in the same way (v0.4.46 row 84).
pub fn clips_frame(state: &EngineState) -> Option<nbe_protocol::EngineFrame> {
    let now = state.clips.locked().news()?;
    Some(nbe_protocol::EngineFrame::Clips {
        v: nbe_protocol::PROTOCOL_VERSION.to_string(),
        clips: now.into_iter().map(|at| at.report()).collect(),
    })
}

/// What was said since the last time, and how it is with what writes it down
/// (v0.4.46 row 85).
pub fn heard_frame(state: &EngineState) -> Option<nbe_protocol::EngineFrame> {
    let news = state.hearing.locked().news.clone();
    let (hears, words, pause) = news.locked().take()?;
    Some(nbe_protocol::EngineFrame::Heard {
        v: nbe_protocol::PROTOCOL_VERSION.to_string(),
        hears: hears.word().to_string(),
        words,
        pause,
    })
}

/// Aborts the given tasks when this guard drops. Any exit from `run()` —
/// clean close, error return, or early return — kills them (Step 1,
/// Prompt 03c).
struct AbortOnDrop(Vec<tokio::task::JoinHandle<()>>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        for h in &self.0 {
            h.abort();
        }
    }
}

/// Per-connection state. The gate: directives are dropped until `show.resync`
/// arrives (Step 2a). The `expected_seq` is per-connection — the control
/// plane resets its `seq` on each reconnect (§5.9.2), so a connection-local
/// expectation is the only meaningful one. A prior connection's seq must
/// never reach into the next one, or the second connection spends its life
/// in spurious gaps.
pub(crate) struct ConnectionGate {
    resynced: bool,
    expected_seq: Option<u64>,
}

/// What the gate decided about a frame. Testable in isolation (Step 4 covers
/// all four outcomes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GateDecision {
    Accept,
    WaitForResync,
    StaleStateVersion,
    SeqGap,
}

impl ConnectionGate {
    fn new() -> Self {
        Self {
            resynced: false,
            expected_seq: None,
        }
    }

    fn on_resync(&mut self, frame: &DirectiveFrame) {
        self.resynced = true;
        self.expected_seq = Some(frame.seq + 1);
    }

    fn classify(&mut self, frame: &DirectiveFrame, applied_state_version: u64) -> GateDecision {
        if !self.resynced {
            return GateDecision::WaitForResync;
        }
        if frame.state_version <= applied_state_version {
            return GateDecision::StaleStateVersion;
        }
        if let Some(expect) = self.expected_seq {
            if frame.seq != expect {
                return GateDecision::SeqGap;
            }
            self.expected_seq = Some(expect + 1);
        }
        GateDecision::Accept
    }
}

/// Telemetry tick for the outbound pump: wires the loaded package's record
/// directory (engine state, set at `show.load` from `show.outputs.record`)
/// into [`build_tick_for_dir`] — `None` only when no package (or no record
/// target) is loaded. Render path/deadline untouched: this runs on the
/// channel task's cadence, never on the frame path.
/// Review4 step 7a: what this engine holds, sent first on every connection
/// (`nbe_protocol::EngineHello`). Read under short, separate locks: a
/// snapshot for the control plane to compare, not a transaction.
pub fn hello(state: &EngineState) -> nbe_protocol::EngineFrame {
    let view_item = state.view_item.locked().clone();
    let view_item_start_frame = view_item
        .as_ref()
        .map(|_| state.view_item_start_frame.load(Ordering::SeqCst));
    let package = state
        .loaded_package
        .locked()
        .as_ref()
        .map(|p| nbe_protocol::HelloPackage {
            path: p.path.clone(),
            load_state_version: p.load_state_version,
        });
    let mut visible_overlays: Vec<String> = state
        .overlays
        .locked()
        .iter()
        .filter(|(_, o)| o.on_air)
        .map(|(id, _)| id.clone())
        .collect();
    visible_overlays.sort();
    let transport = state
        .stream_session
        .locked()
        .as_ref()
        .map(|s| s.publisher_state());
    nbe_protocol::EngineFrame::EngineHello {
        v: nbe_protocol::PROTOCOL_VERSION.to_string(),
        fields: Box::new(nbe_protocol::EngineHello {
            engine_instance_id: state.instance_id.clone(),
            started_at_ms: state.started_at_unix_ms,
            show_running: state.is_running(),
            master_frame: state.master_frame(),
            last_applied_state_version: state.last_applied(),
            package,
            view_item,
            view_item_start_frame,
            preview_item: state.preview_item.locked().clone(),
            visible_overlays,
            fallback_active: state.fallback_active(),
            recording: *state.record_state.locked() == crate::state::RecordState::Recording,
            stream_transport_state: crate::telemetry::transport_token(state, transport),
        }),
    }
}

/// The `directiveRefused` frame for a directive `apply` refused (2026-12-02):
/// its stateVersion and command, the error's token and the engine's words.
pub fn refusal_frame(
    frame: &DirectiveFrame,
    e: &crate::directive::DirectiveError,
) -> nbe_protocol::EngineFrame {
    nbe_protocol::EngineFrame::DirectiveRefused {
        v: nbe_protocol::PROTOCOL_VERSION.to_string(),
        state_version: frame.state_version,
        command: frame.command.clone(),
        code: e.code(),
        reason: e.reason(),
    }
}

pub fn pump_tick(state: &EngineState) -> nbe_protocol::EngineFrame {
    let dir = state.record_dir.locked().clone();
    build_tick_for_dir(state, dir.as_deref())
}

/// The engine-side channel master. Owns the connection and the four tasks
/// that share it.
pub struct RenderChannel {
    cfg: EngineConfig,
    state: SharedEngineState,
    outgoing: SharedOutgoing,
}

impl RenderChannel {
    pub fn new(cfg: EngineConfig, state: SharedEngineState, outgoing: SharedOutgoing) -> Self {
        Self {
            state,
            outgoing,
            cfg,
        }
    }

    /// Connect and process until the socket dies.
    pub async fn run(self) -> anyhow::Result<()> {
        info!(url = %self.cfg.control_plane_url, "connecting to control plane");
        let mut req = self.cfg.control_plane_url.as_str().into_client_request()?;
        req.headers_mut().insert(
            "authorization",
            format!("Bearer {}", self.cfg.token).parse()?,
        );
        req.headers_mut().insert("x-nbe-role", "render".parse()?);
        let (ws, _resp) = connect_async(req).await?;
        // B1: crossings queued while no control plane was listening are stale
        // by the time one is (`OutgoingQueue::discard_stale_crossings`).
        let stale = self.outgoing.discard_stale_crossings();
        if stale > 0 {
            warn!(
                stale,
                "dropped audioLevelCrossing frames queued during the outage (not replayed)"
            );
        }
        // Levels heard while no one listened are not the first thing to show.
        self.state.levels_unread.locked().clear();
        let (wss, wsr) = ws.split();

        // Each connection: pump engine frames out; read directives in; keep
        // telemetry separate from both via the queue.
        let (tx, mut rx) = mpsc::channel::<String>(256);
        let state = self.state.clone();
        // Review4 step 7a: the hello goes first, queued before the pump that
        // sends every other frame exists. The channel is empty, so this never
        // waits.
        if let Ok(s) = serde_json::to_string(&hello(&state)) {
            let _ = tx.send(s).await;
        }
        let outgoing = self.outgoing.clone();
        let interval = Duration::from_millis(self.cfg.telemetry_interval_ms);

        // Task 1: outbound engine frames + telemetry tick. Bound to the
        // connection's lifetime — pump_tasks.abort() on drop-out (Step 2).
        let out_tx = tx.clone();
        let pump_state = state.clone();
        let pump_outgoing = outgoing.clone();
        // Engine frames leave as soon as they are queued; the telemetry tick
        // keeps its own cadence. These were one loop, so an
        // `appliedStateVersion` acknowledgement waited for the next telemetry
        // interval — up to a second — and §5.9.5's quiescence handshake was
        // racing a snapshot taken at command-accept time. The acks were never
        // missing (`DirectiveHandler::apply` emits one per applied directive);
        // they were late, which reads identically from outside.
        let pump = tokio::spawn(async move {
            let mut next_tick = tokio::time::Instant::now();
            let mut next_levels = next_tick + LEVELS_INTERVAL;
            let mut slate = None;
            loop {
                // Item events the render loop observed (a clip given up on,
                // review4 step 8): onto the wire with the queued frames, at
                // the latest one telemetry interval after they happened.
                let observed: Vec<_> = std::mem::take(&mut *pump_state.item_events.locked());
                for (item_ref, event, detail) in observed {
                    pump_outgoing.push(nbe_protocol::EngineFrame::ItemEvent {
                        v: nbe_protocol::PROTOCOL_VERSION.to_string(),
                        item_ref,
                        event,
                        detail,
                    });
                }
                for frame in pump_outgoing.drain() {
                    if let Ok(s) = serde_json::to_string(&frame) {
                        let _ = out_tx.send(s).await;
                    }
                }
                // v0.4.46 row 73: the slate goes up, or off: the operator's
                // board says so now, not at the next second.
                let held = Some(pump_state.fallback_sources.load(Ordering::SeqCst));
                if held != slate {
                    slate = held;
                    next_tick = next_tick.min(tokio::time::Instant::now());
                }
                if tokio::time::Instant::now() >= next_tick {
                    let tick = pump_tick(&pump_state);
                    if let Ok(s) = serde_json::to_string(&tick) {
                        let _ = out_tx.send(s).await;
                    }
                    next_tick += interval;
                }
                let now = tokio::time::Instant::now();
                if now >= next_levels {
                    if let Some(s) =
                        levels_frame(&pump_state).and_then(|f| serde_json::to_string(&f).ok())
                    {
                        let _ = out_tx.send(s).await;
                    }
                    if let Some(s) =
                        slides_frame(&pump_state).and_then(|f| serde_json::to_string(&f).ok())
                    {
                        let _ = out_tx.send(s).await;
                    }
                    if let Some(s) =
                        clips_frame(&pump_state).and_then(|f| serde_json::to_string(&f).ok())
                    {
                        let _ = out_tx.send(s).await;
                    }
                    if let Some(s) =
                        heard_frame(&pump_state).and_then(|f| serde_json::to_string(&f).ok())
                    {
                        let _ = out_tx.send(s).await;
                    }
                    // From now, not from when it was due: a pump held up
                    // sends the next in its own time, never a burst.
                    next_levels = now + LEVELS_INTERVAL;
                }
                tokio::select! {
                    _ = pump_outgoing.ready() => {}
                    _ = tokio::time::sleep_until(next_tick.min(next_levels)) => {}
                }
            }
        });

        // Task 2: send loop onto the WS.
        let mut wss = wss;
        let sender = tokio::spawn(async move {
            while let Some(msg) = rx.recv().await {
                if wss.send(Message::Text(msg.into())).await.is_err() {
                    error!("ws send failed");
                    break;
                }
            }
        });

        // The guard is established before any resyncable await; every exit
        // path from run() drops it and aborts both tasks (Step 1).
        let _abort_guard = AbortOnDrop(vec![pump, sender]);

        // Task 3 (this task): inbound directive processing. Never do anything
        // synchronized from here — only hand work to the handler.
        let handler = DirectiveHandler::new(state.clone(), self.outgoing.clone());
        let mut reader = wsr;
        let mut gate = ConnectionGate::new();

        while let Some(item) = reader.next().await {
            let msg = match item {
                Ok(m) => m,
                Err(e) => {
                    warn!(err = %e, "control plane read failed");
                    break;
                }
            };
            if !msg.is_text() {
                continue;
            }
            let text = match msg.to_text() {
                Ok(t) => t,
                Err(_) => continue,
            };
            let frame: DirectiveFrame = match serde_json::from_str(text) {
                Ok(f) => f,
                Err(e) => {
                    warn!(err = %e, "unparseable frame from control plane");
                    continue;
                }
            };
            if frame.command == nbe_protocol::command::RESYNC {
                // Apply first, gate update second: a failed resync must never
                // leave the connection in a "snapshot applied" state (Step 1).
                handler.apply(&frame).await?;
                gate.on_resync(&frame);
                continue;
            }
            let decision = gate.classify(&frame, state.last_applied());
            match decision {
                GateDecision::WaitForResync => {
                    warn!(command = %frame.command, "directive before resync; dropping");
                    continue;
                }
                GateDecision::StaleStateVersion => {
                    warn!(sv = frame.state_version, "stale stateVersion; skipping");
                    continue;
                }
                GateDecision::SeqGap => {
                    warn!(
                        seq = frame.seq,
                        "seq gap; requesting resync (never infer from a drop)"
                    );
                    self.outgoing
                        .push(nbe_protocol::EngineFrame::ResyncRequest {
                            v: nbe_protocol::PROTOCOL_VERSION.to_string(),
                            reason: nbe_protocol::ResyncReason::SeqGap,
                        });
                    continue;
                }
                GateDecision::Accept => {
                    if let Err(e) = handler.apply(&frame).await {
                        warn!(err = %e, command = %frame.command, "directive failed");
                        // The refusal's reason goes back (2026-12-02): the
                        // control plane logs it and the shell shows it.
                        self.outgoing.push(refusal_frame(&frame, &e));
                    }
                }
            }
        }
        Err(anyhow::anyhow!("control plane closed"))
    }
}

/// Entry point with reconnect/backoff. A control-plane outage MUST NOT stop
/// the engine (SPEC 9.5-style survivability).
pub async fn run_forever(cfg: EngineConfig, state: SharedEngineState, outgoing: SharedOutgoing) {
    let mut delay_ms = 100u64;
    loop {
        let ch = RenderChannel::new(cfg_clone(&cfg), state.clone(), outgoing.clone());
        let connect_started = std::time::Instant::now();
        match ch.run().await {
            Ok(()) => {
                warn!("control plane connection ended cleanly; reconnecting");
                delay_ms = 100;
            }
            Err(e) => {
                // A connection that survived at least one full backoff window
                // before failing is "a successful connect" — reset the backoff.
                let connected_ms = connect_started.elapsed().as_millis() as u64;
                if connected_ms >= delay_ms {
                    delay_ms = 100;
                }
                warn!(err = %e, delay_ms, "control plane connection dropped; reconnecting");
            }
        }
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        delay_ms = (delay_ms * 2).min(10_000);
    }
}

fn cfg_clone(c: &EngineConfig) -> EngineConfig {
    EngineConfig {
        control_plane_url: c.control_plane_url.clone(),
        token: c.token.clone(),
        house_rate: c.house_rate,
        telemetry_interval_ms: c.telemetry_interval_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nbe_protocol::{command, DirectiveKind, PROTOCOL_VERSION};

    fn mk(command: &str, seq: u64, sv: u64) -> DirectiveFrame {
        DirectiveFrame {
            v: PROTOCOL_VERSION.into(),
            kind: DirectiveKind::Directive,
            seq,
            state_version: sv,
            command: command.into(),
            target: serde_json::json!({}),
            payload: serde_json::json!({}),
        }
    }

    #[test]
    fn a_refused_directive_sends_its_token_and_reason() {
        use crate::directive::DirectiveError;
        let f = mk("record.start", 5, 42);
        let e = DirectiveError::Disk(
            "record directory's parent /Volumes/X does not exist: create it, or mount its volume"
                .into(),
        );
        let wire = serde_json::to_value(refusal_frame(&f, &e)).unwrap();
        assert_eq!(
            wire,
            serde_json::json!({
                "v": nbe_protocol::PROTOCOL_VERSION, "kind": "directiveRefused", "stateVersion": 42,
                "command": "record.start", "code": "E_DISK",
                "reason": "record directory's parent /Volumes/X does not exist: create it, or mount its volume"
            })
        );
        // A message that carries its own token keeps it, without repeating it.
        let bad =
            DirectiveError::Invalid("E_BAD_PAYLOAD: stream.start url must be a string".into());
        assert_eq!(
            (bad.code(), bad.reason()),
            (
                "E_BAD_PAYLOAD".into(),
                "stream.start url must be a string".into()
            )
        );
        let plain = DirectiveError::Invalid("record.start requires a running show".into());
        assert_eq!(
            (plain.code(), plain.reason()),
            (
                "E_BAD_PAYLOAD".into(),
                "record.start requires a running show".into()
            )
        );
        let state = DirectiveError::ForbiddenState("already recording".into());
        assert_eq!(
            (state.code(), state.reason()),
            ("E_FORBIDDEN_STATE".into(), "already recording".into())
        );
    }

    #[test]
    fn gate_blocks_all_until_resync() {
        let mut g = ConnectionGate::new();
        assert_eq!(
            g.classify(&mk("view.take", 0, 1), 0),
            GateDecision::WaitForResync
        );
    }

    #[test]
    fn gate_accepts_after_resync_and_tracks_seq() {
        let mut g = ConnectionGate::new();
        g.on_resync(&mk(command::RESYNC, 0, 10));
        assert_eq!(
            g.classify(&mk("show.start", 1, 11), 10),
            GateDecision::Accept
        );
        assert_eq!(
            g.classify(&mk("show.stop", 2, 12), 11),
            GateDecision::Accept
        );
    }

    #[test]
    fn gate_rejects_stale_stateversion() {
        let mut g = ConnectionGate::new();
        g.on_resync(&mk(command::RESYNC, 0, 10));
        assert_eq!(
            g.classify(&mk("view.take", 1, 5), 10),
            GateDecision::StaleStateVersion
        );
    }

    #[test]
    fn gate_detects_seq_gap_and_never_guesses() {
        let mut g = ConnectionGate::new();
        g.on_resync(&mk(command::RESYNC, 0, 10));
        // expected seq 1; got 3
        assert_eq!(
            g.classify(&mk("show.stop", 3, 11), 10),
            GateDecision::SeqGap
        );
    }

    fn tick_space(frame: &nbe_protocol::EngineFrame) -> f64 {
        match frame {
            nbe_protocol::EngineFrame::EngineTelemetry { fields, .. } => fields.record_space_mib,
            other => panic!("expected engineTelemetry, got {other:?}"),
        }
    }

    /// v0.4.46 row 26: each frame carries what was heard since the last, to a
    /// tenth of a dB, and there is none where nothing was rendered.
    #[test]
    fn a_levels_frame_carries_what_was_heard_since_the_last() {
        let state = EngineState::new(30);
        assert_eq!(levels_frame(&state), None);
        *state.levels_unread.locked() = [("mic".to_string(), -18.4567)].into();
        assert_eq!(
            serde_json::to_value(levels_frame(&state).expect("a frame")).unwrap(),
            serde_json::json!({"v": nbe_protocol::PROTOCOL_VERSION, "kind": "audioLevels", "busPeakDbfs": {"mic": -18.5}})
        );
        assert_eq!(levels_frame(&state), None, "taken: said once");
    }

    #[test]
    fn pump_tick_wires_the_loaded_record_dir() {
        let state = EngineState::new(30);
        // No package loaded: no record target, field present and zero.
        assert_eq!(tick_space(&pump_tick(&state)), 0.0);
        // A loaded package's record target: the pump measures the real volume.
        let dir = tempfile::tempdir().expect("tempdir must succeed");
        *state.record_dir.locked() = Some(dir.path().to_path_buf());
        // Measured off the runtime (R36): within moments, never on the tick.
        let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut space = tick_space(&pump_tick(&state));
        while space == 0.0 && std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(10));
            space = tick_space(&pump_tick(&state));
        }
        assert!(space > 0.0, "wired pump state must report measured space");
    }
}
