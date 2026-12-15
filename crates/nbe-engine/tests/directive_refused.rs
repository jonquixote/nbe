//! The engine's refusal goes back over the wire (2026-12-02): through the
//! real channel loop, a directive the engine refuses is answered with a
//! `directiveRefused` frame carrying its stateVersion, command, token and
//! reason, and no `appliedStateVersion` for it. A loopback control plane
//! drives the engine through the §5.9.4 resync first, as the integration
//! test does.

use futures_util::{SinkExt, StreamExt};
use nbe_engine::channel::{self, EngineConfig};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{DirectiveFrame, EngineFrame, PROTOCOL_VERSION};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;

fn directive(seq: u64, sv: u64, command: &str, payload: serde_json::Value) -> Message {
    let d: DirectiveFrame = serde_json::from_value(serde_json::json!({
        "v": PROTOCOL_VERSION, "kind": "directive", "seq": seq, "stateVersion": sv,
        "command": command, "target": {}, "payload": payload
    }))
    .unwrap();
    Message::Text(serde_json::to_string(&d).unwrap().into())
}

/// Drives a real channel loop through its resync (stateVersion 3), then sends
/// `command` at stateVersion 4 and returns the first `directiveRefused`, every
/// acknowledgement seen, and the engine's state.
async fn refused_through_the_channel(
    command: &'static str,
    payload: serde_json::Value,
) -> (EngineFrame, Vec<u64>, Arc<EngineState>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let cp = tokio::spawn(async move {
        let (sock, _) = listener.accept().await.unwrap();
        let mut ws = accept_async(sock).await.unwrap();
        ws.send(directive(
            0,
            3,
            "show.resync",
            serde_json::json!({
                "showState": "RUNNING", "viewItem": null, "previewItem": null, "itemStates": {},
                "sceneStates": {}, "visibleOverlays": [], "automationHold": false,
                "fallbackActive": false, "stateVersion": 3
            }),
        ))
        .await
        .unwrap();
        let mut acks = Vec::new();
        let mut sent = false;
        while let Some(Ok(msg)) = ws.next().await {
            if !msg.is_text() {
                continue;
            }
            let Ok(frame) = serde_json::from_str::<EngineFrame>(msg.to_text().unwrap()) else {
                continue;
            };
            match frame {
                EngineFrame::AppliedStateVersion { state_version, .. } => {
                    acks.push(state_version);
                    if state_version == 3 && !sent {
                        sent = true;
                        ws.send(directive(1, 4, command, payload.clone()))
                            .await
                            .unwrap();
                    }
                }
                EngineFrame::DirectiveRefused { .. } => return (frame, acks),
                _ => {}
            }
        }
        panic!("the connection ended without a directiveRefused (acks {acks:?})");
    });
    let state = Arc::new(EngineState::new(30));
    let cfg = EngineConfig {
        control_plane_url: format!("ws://{addr}/nbe/v0.3"),
        token: "render-token".into(),
        house_rate: 30,
        telemetry_interval_ms: 250,
    };
    let engine = tokio::spawn(channel::run_forever(
        cfg,
        state.clone(),
        Arc::new(OutgoingQueue::default()),
    ));
    let (frame, acks) = tokio::time::timeout(Duration::from_secs(10), cp)
        .await
        .expect("a directiveRefused within 10 s")
        .unwrap();
    engine.abort();
    (frame, acks, state)
}

#[tokio::test]
async fn a_refused_directive_comes_back_as_directive_refused_through_the_channel() {
    // A running show with no record directory: refused.
    let (frame, acks, state) =
        refused_through_the_channel("record.start", serde_json::json!({})).await;
    let EngineFrame::DirectiveRefused {
        state_version,
        command,
        code,
        reason,
        ..
    } = frame
    else {
        unreachable!()
    };
    assert_eq!((state_version, command.as_str()), (4, "record.start"));
    assert!(code.starts_with("E_"), "a token: {code}");
    assert!(
        reason.contains("no record directory"),
        "the engine's words: {reason}"
    );
    assert!(
        !reason.starts_with(&code),
        "the token is not repeated in the reason: {reason}"
    );
    assert!(
        !acks.contains(&4),
        "no ack for a refused directive: {acks:?}"
    );
    assert_eq!(state.last_applied(), 3);
}

/// SPEC v0.4.44 row 1: a directive the engine has no route for is refused
/// with `E_UNSUPPORTED` and never acknowledged. It was logged at debug and
/// acknowledged as applied, so the control plane believed it had aired.
#[tokio::test]
async fn a_directive_with_no_engine_route_is_refused_and_never_acknowledged() {
    for command in ["element.toggle", "show.unload", "no.such"] {
        let (frame, acks, state) =
            refused_through_the_channel(command, serde_json::json!({ "elementId": "E1" })).await;
        let EngineFrame::DirectiveRefused {
            state_version,
            command: refused,
            code,
            reason,
            ..
        } = frame
        else {
            unreachable!()
        };
        assert_eq!((state_version, refused.as_str()), (4, command));
        assert_eq!(code, "E_UNSUPPORTED", "{command}");
        assert_eq!(
            reason,
            format!("no engine route for {command}: nothing was applied")
        );
        assert!(!acks.contains(&4), "{command}: no ack: {acks:?}");
        assert_eq!(state.last_applied(), 3, "{command}");
    }
}
