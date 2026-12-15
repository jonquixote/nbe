//! Captions (SPEC §16.11 `caption.cue`, §10.6; v0.4.42 row 2): a cue is
//! stamped on the master clock while a take records, and the take's cues are
//! written as WebVTT to `<take>.vtt` beside `<take>.mp4` when it finishes,
//! timed from the take's first frame.
//!
//! The cue store is process-wide (as the marker store is), so the tests that
//! touch it serialize on `SERIAL`.

use std::sync::Arc;
use std::time::Duration;

use nbe_engine::directive::{DirectiveError, DirectiveHandler};
use nbe_engine::record::captions::{self, Cue};
use nbe_engine::record::{AudioTap, RecordMsg, RecordSession};
use nbe_engine::state::{EngineState, OutgoingQueue, RecordState, StreamState};
use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};

static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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

fn harness() -> (Arc<EngineState>, DirectiveHandler) {
    let state = Arc::new(EngineState::new(30));
    let handler = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
    (state, handler)
}

#[tokio::test]
async fn a_cue_is_kept_only_while_a_take_records_on_the_next_frame_boundary() {
    let _guard = SERIAL.lock().await;
    captions::clear();
    let (state, handler) = harness();
    handler
        .apply(&directive("show.start", 1, serde_json::json!({})))
        .await
        .unwrap();

    // Idle: refused by name, nothing kept.
    let err = handler
        .apply(&directive(
            "caption.cue",
            2,
            serde_json::json!({ "text": "hi" }),
        ))
        .await
        .expect_err("no take records");
    assert!(
        matches!(err, DirectiveError::ForbiddenState(_))
            && err.to_string().contains("E_FORBIDDEN_STATE"),
        "{err}"
    );
    assert!(captions::list().is_empty());

    *state.record_state.lock().unwrap() = RecordState::Recording;
    let before = state.master_frame().expect("the show runs");
    handler
        .apply(&directive(
            "caption.cue",
            3,
            serde_json::json!({ "text": "Good evening\nfrom the newsroom", "durationMs": 2500 }),
        ))
        .await
        .unwrap();
    handler
        .apply(&directive(
            "caption.cue",
            4,
            serde_json::json!({ "text": "defaulted" }),
        ))
        .await
        .unwrap();
    let after = state.master_frame().expect("the show runs");
    let kept = captions::list();
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].text, "Good evening\nfrom the newsroom");
    assert_eq!(kept[0].duration_ms, 2500);
    assert_eq!(
        kept[1].duration_ms, 4000,
        "4 s when the directive carries none"
    );
    for c in &kept {
        assert!(
            c.frame > before && c.frame <= after + 1,
            "a cue lands on master_frame() + 1: {} not in ({before}, {}]",
            c.frame,
            after + 1
        );
    }

    // v0.4.42 row 3: a stream alone is a reason to accept (the control plane
    // keeps the live sidecar), but the take's store keeps nothing.
    *state.record_state.lock().unwrap() = RecordState::Idle;
    *state.stream_state.lock().unwrap() = StreamState::Live;
    handler
        .apply(&directive(
            "caption.cue",
            5,
            serde_json::json!({ "text": "streamed" }),
        ))
        .await
        .expect("a live stream accepts a cue");
    assert_eq!(
        captions::list().len(),
        2,
        "no take: the take's store is unchanged"
    );
    *state.stream_state.lock().unwrap() = StreamState::Idle;
    *state.record_state.lock().unwrap() = RecordState::Recording;

    // No text: refused, nothing added.
    let err = handler
        .apply(&directive(
            "caption.cue",
            6,
            serde_json::json!({ "text": "  " }),
        ))
        .await
        .expect_err("blank text");
    assert!(matches!(err, DirectiveError::Invalid(_)), "{err}");
    assert_eq!(captions::list().len(), 2);
}

#[tokio::test]
async fn a_new_take_and_a_load_start_with_no_cues() {
    let _guard = SERIAL.lock().await;
    captions::clear();
    let (state, handler) = harness();
    handler
        .apply(&directive("show.start", 1, serde_json::json!({})))
        .await
        .unwrap();
    *state.record_state.lock().unwrap() = RecordState::Recording;
    handler
        .apply(&directive(
            "caption.cue",
            2,
            serde_json::json!({ "text": "stale" }),
        ))
        .await
        .unwrap();
    assert_eq!(captions::list().len(), 1);
    // record.start clears the cues before it opens anything (here it is
    // refused or fails to open; the list is fresh either way).
    let _ = handler
        .apply(&directive("record.start", 3, serde_json::json!({})))
        .await;
    assert!(
        captions::list().is_empty(),
        "record.start starts the take with no cues"
    );

    captions::add(Cue {
        text: "old show".into(),
        frame: 1,
        duration_ms: 1000,
    });
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    std::fs::write(dir.path().join("media/fallback.png"), b"not-a-png").unwrap();
    std::fs::write(
        dir.path().join("manifest.json"),
        serde_json::json!({
            "manifestVersion": "0.3",
            "network": { "id": "nbe", "name": "T" },
            "show": {
                "id":"s","title":"T",
                "video":{"width":1920,"height":1080,"frameRate":30,"colorSpace":"rec709"},
                "audio":{"sampleRate":48000,"loudnessTargetLufs":-16,"truePeakDbtp":-1.5},
                "fallbackAssetId":"fallback"
            },
            "assets":[{"id":"fallback","kind":"image","source":"media/fallback.png"}],
            "scenes":[{"id":"SCN_A1","elements":[]}],
            "rundown":{"id":"R","items":[{"id":"A1","kind":"sceneRef","sceneRef":"SCN_A1"}]},
            "control":{"bindings":[]}
        })
        .to_string(),
    )
    .unwrap();
    handler
        .apply(&directive(
            "show.load",
            4,
            serde_json::json!({ "packagePath": dir.path().to_string_lossy() }),
        ))
        .await
        .expect("show.load");
    assert!(
        captions::list().is_empty(),
        "a load carries no cue from the last show"
    );
}

const W: u32 = 640;
const H: u32 = 360;
const FPS: u32 = 30;

fn frame_rgba(i: u64) -> Vec<u8> {
    let i = i as u32;
    let mut rgba = vec![0u8; (W * H * 4) as usize];
    for (p, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = (p as u32) % W;
        let y = (p as u32) / W;
        px[0] = ((x + i * 7) % 256) as u8;
        px[1] = ((y + i * 3) % 256) as u8;
        px[2] = ((x ^ y ^ i) % 256) as u8;
        px[3] = 255;
    }
    rgba
}

/// A real take of master frames 300..390 (3 s at 30 fps), with cues at
/// frames 330 and 360 and one from before the take: `<take>.vtt` beside the
/// file, timed from the take's first frame (300), the first cue cut at the
/// second's start, the early cue left out. A second take with no cue writes
/// no `.vtt`.
#[tokio::test]
async fn a_take_writes_its_cues_beside_it_timed_from_its_first_frame() {
    if !nbe_engine::encode::is_available() || !nbe_engine::record::aac::is_available() {
        eprintln!("SKIP: no hardware H.264 encoder or AudioToolbox AAC on this machine");
        return;
    }
    let _guard = SERIAL.lock().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let take = |ts: &str, cues: &[Cue]| {
        captions::clear();
        for c in cues {
            captions::add(c.clone());
        }
        let mut session = RecordSession::open(
            dir.path(),
            "capshow",
            "ep01",
            ts,
            W,
            H,
            FPS,
            Arc::new(AudioTap::new()),
            Arc::new(std::sync::atomic::AtomicU64::new(0)),
        )
        .expect("the take opens");
        let tx = session.frame_sender();
        for f in 300..390u64 {
            tx.send(RecordMsg::Frame {
                rgba: frame_rgba(f),
                frame: Some(f),
            })
            .expect("the record thread takes the frame");
        }
        drop(tx);
        session
            .stop_and_finish(Duration::from_secs(20))
            .expect("the take finishes")
    };

    let path = take(
        "20261209T000000Z",
        &[
            Cue {
                text: "before the take".into(),
                frame: 200,
                duration_ms: 4000,
            },
            Cue {
                text: "first".into(),
                frame: 330,
                duration_ms: 4000,
            },
            Cue {
                text: "second\nline <b>".into(),
                frame: 360,
                duration_ms: 500,
            },
        ],
    );
    let vtt_path = path.with_extension("vtt");
    let vtt = std::fs::read_to_string(&vtt_path)
        .unwrap_or_else(|e| panic!("{} beside the take: {e}", vtt_path.display()));
    assert_eq!(
        vtt,
        "WEBVTT\n\n1\n00:00:01.000 --> 00:00:02.000\nfirst\n\n2\n00:00:02.000 --> 00:00:02.500\nsecond\nline &lt;b&gt;\n"
    );
    assert!(
        captions::list().is_empty(),
        "the finish clears the take's cues"
    );

    let plain = take("20261209T000100Z", &[]);
    assert!(plain.exists());
    assert!(
        !plain.with_extension("vtt").exists(),
        "a take with no cue writes no .vtt"
    );
}
