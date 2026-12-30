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
        until_frame: None,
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

    captions::set_package(None);
    let path = take(
        "20261209T000000Z",
        &[
            Cue {
                text: "before the take".into(),
                frame: 200,
                duration_ms: 4000,
                until_frame: None,
            },
            Cue {
                text: "first".into(),
                frame: 330,
                duration_ms: 4000,
                until_frame: None,
            },
            Cue {
                text: "second\nline <b>".into(),
                frame: 360,
                duration_ms: 500,
                until_frame: None,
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

    // v0.4.42 row 4: the package's cues for what aired in the take. Item a
    // on air from 310, then timed item b (20 frames) from 350: a's cue at +5
    // (315) is cut at 350 when b goes up; a's cue at +100 (410) would be after
    // the take's last frame (389); b's cue at +0 (350) is cut at b's end
    // (370) and its cue at +30 (380) is past it.
    let mut package = std::collections::HashMap::new();
    package.insert(
        "a".to_string(),
        captions::ItemCaptions {
            cues: vec![
                captions::PackageCue {
                    at_frame: 5,
                    text: "a5".into(),
                    duration_frames: None,
                },
                captions::PackageCue {
                    at_frame: 100,
                    text: "a100".into(),
                    duration_frames: None,
                },
            ],
            item_duration_frames: None,
        },
    );
    package.insert(
        "b".to_string(),
        captions::ItemCaptions {
            cues: vec![
                captions::PackageCue {
                    at_frame: 0,
                    text: "b0".into(),
                    duration_frames: None,
                },
                captions::PackageCue {
                    at_frame: 30,
                    text: "b30".into(),
                    duration_frames: None,
                },
            ],
            item_duration_frames: Some(20),
        },
    );
    captions::set_package(Some(package));
    captions::note_airing(Some("a"), 310, 310);
    captions::note_airing(Some("b"), 350, 350);
    let packaged = take("20261209T000050Z", &[]);
    let vtt = std::fs::read_to_string(packaged.with_extension("vtt"))
        .expect("the package's cues are written beside the take");
    assert_eq!(
        vtt,
        "WEBVTT\n\n1\n00:00:00.500 --> 00:00:01.666\na5\n\n2\n00:00:01.666 --> 00:00:02.333\nb0\n"
    );
    captions::set_package(None);

    let plain = take("20261209T000100Z", &[]);
    assert!(plain.exists());
    assert!(
        !plain.with_extension("vtt").exists(),
        "a take with no cue writes no .vtt"
    );
}

fn directive_to(
    command: &str,
    sv: u64,
    payload: serde_json::Value,
    target: serde_json::Value,
) -> DirectiveFrame {
    DirectiveFrame {
        target,
        ..directive(command, sv, payload)
    }
}

/// SPEC v0.4.42 row 4: every change of what is on the View is noted for the
/// package's captions — a take, the operator's fallback, `item.stop`, a
/// resync — and a load starts the log over.
#[tokio::test]
async fn the_views_changes_are_noted_as_airings_and_a_load_starts_the_log_over() {
    let _guard = SERIAL.lock().await;
    let (state, handler) = harness();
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
            "rundown":{"id":"R","items":[
                {"id":"A1","kind":"sceneRef","sceneRef":"SCN_A1","durationFrames":300,
                 "captions":[{"atFrame":0,"text":"one"},{"atFrame":45,"text":"two","durationFrames":20}]},
                {"id":"A2","kind":"sceneRef","sceneRef":"SCN_A1"}
            ]},
            "control":{"bindings":[]}
        })
        .to_string(),
    )
    .unwrap();
    let load = |sv| {
        directive(
            "show.load",
            sv,
            serde_json::json!({ "packagePath": dir.path().to_string_lossy() }),
        )
    };
    handler.apply(&load(1)).await.expect("show.load");
    handler
        .apply(&directive("show.start", 2, serde_json::json!({})))
        .await
        .unwrap();
    assert!(
        captions::airings().is_empty(),
        "a load starts with no airing"
    );
    {
        let package = state.package.lock().unwrap();
        let index = package.as_ref().expect("loaded");
        assert_eq!(
            index.item_captions.get("A1"),
            Some(&captions::ItemCaptions {
                cues: vec![
                    captions::PackageCue {
                        at_frame: 0,
                        text: "one".into(),
                        duration_frames: None,
                    },
                    captions::PackageCue {
                        at_frame: 45,
                        text: "two".into(),
                        duration_frames: Some(20),
                    },
                ],
                item_duration_frames: Some(300),
            }),
            "the load indexes the item's captions and its length"
        );
        assert!(
            !index.item_captions.contains_key("A2"),
            "an item without captions"
        );
    }

    let take = |sv, item: &str| {
        directive_to(
            "view.take",
            sv,
            serde_json::json!({ "transition": "cut" }),
            serde_json::json!({ "itemRef": item }),
        )
    };
    handler.apply(&take(3, "A1")).await.unwrap();
    let first = captions::airings();
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(first[0].item.as_deref(), Some("A1"));
    assert_eq!(
        first[0].start, first[0].from,
        "a take starts the item's timeline where it goes on air"
    );
    let taken_at = first[0].from;
    assert!(
        taken_at >= 1,
        "on the next frame boundary of a running show"
    );

    handler
        .apply(&directive("view.fallback", 4, serde_json::json!({})))
        .await
        .unwrap();
    handler.apply(&take(5, "A1")).await.unwrap();
    handler
        .apply(&directive(
            "item.stop",
            6,
            serde_json::json!({ "itemId": "A1" }),
        ))
        .await
        .unwrap();
    let log = captions::airings();
    let items: Vec<Option<&str>> = log.iter().map(|a| a.item.as_deref()).collect();
    assert_eq!(items, vec![Some("A1"), None, Some("A1"), None], "{log:?}");
    assert!(
        log.windows(2).all(|w| w[0].from <= w[1].from),
        "in master-frame order: {log:?}"
    );

    // A resync that leaves the stopped item held adds nothing; one that puts
    // another item up notes it on the timeline the snapshot names.
    let resync = |sv, item: &str| {
        directive(
            "show.resync",
            sv,
            serde_json::json!({
                "showState": "RUNNING",
                "viewItem": item,
                "viewItemStartFrame": 7,
                "previewItem": null,
                "itemStates": {},
                "sceneStates": {},
                "visibleOverlays": [],
                "automationHold": false,
                "stateVersion": sv
            }),
        )
    };
    handler.apply(&resync(7, "A1")).await.unwrap();
    assert_eq!(captions::airings().len(), 4, "the held item stays silent");
    handler.apply(&resync(8, "A2")).await.unwrap();
    let last = captions::airings().last().cloned().expect("an airing");
    assert_eq!(last.item.as_deref(), Some("A2"));
    assert_eq!(last.start, 7, "the snapshot's start frame");
    assert!(last.from >= taken_at, "noted where the resync applied");

    // v0.4.46 row 80: a take the hand gives back. The scene that comes back
    // goes on with its captions, but not under the operator's slate, until
    // that goes, and not if it was stopped.
    let held = |sv, item: &str| {
        directive_to(
            "view.take",
            sv,
            serde_json::json!({ "transition": "mix", "durationFrames": 20, "handPosition": 0.2 }),
            serde_json::json!({ "itemRef": item }),
        )
    };
    let back = |sv, item: &str| {
        directive(
            "view.tbar",
            sv,
            serde_json::json!({ "position": 0, "overFrames": 4, "back": { "itemRef": item } }),
        )
    };
    let aired = || captions::airings().last().map(|a| a.item.clone());
    handler.apply(&held(9, "A1")).await.unwrap();
    assert_eq!(aired(), Some(Some("A1".into())));
    handler.apply(&back(10, "A2")).await.unwrap();
    assert_eq!(aired(), Some(Some("A2".into())), "as if it had never left");
    assert_eq!(captions::airings().last().unwrap().start, 7);
    handler.apply(&held(11, "A1")).await.unwrap();
    handler
        .apply(&directive("view.fallback", 12, serde_json::json!({})))
        .await
        .unwrap();
    handler.apply(&back(13, "A2")).await.unwrap();
    assert_eq!(aired(), Some(None), "nobody sees it under the slate");
    handler
        .apply(&directive(
            "view.fallback",
            14,
            serde_json::json!({ "on": false }),
        ))
        .await
        .unwrap();
    assert_eq!(aired(), Some(Some("A2".into())), "the slate is gone");
    handler
        .apply(&directive(
            "item.stop",
            15,
            serde_json::json!({ "itemId": "A2" }),
        ))
        .await
        .unwrap();
    handler.apply(&held(16, "A1")).await.unwrap();
    handler.apply(&back(17, "A2")).await.unwrap();
    assert_eq!(aired(), Some(None), "stopped, it says nothing");

    // A recall of a snapshot whose View was empty ends the item's captions.
    handler
        .apply(&directive_to(
            "snapshot.recall",
            18,
            serde_json::json!({
                "transition": "cut",
                "audio": { "transition": "follow" },
                "visibleOverlays": []
            }),
            serde_json::json!({ "itemRef": null }),
        ))
        .await
        .unwrap();
    assert_eq!(
        captions::airings().last().map(|a| a.item.clone()),
        Some(None),
        "an empty View"
    );

    // A resync whose package fails to load forgets the show's captions and
    // its log; the View it names is noted afresh.
    handler
        .apply(&directive(
            "show.resync",
            10,
            serde_json::json!({
                "showState": "RUNNING",
                "packagePath": dir.path().join("gone").to_string_lossy(),
                "packageLoadStateVersion": 99,
                "viewItem": "A1",
                "viewItemStartFrame": 7,
                "previewItem": null,
                "visibleOverlays": [],
                "fallbackActive": false
            }),
        ))
        .await
        .unwrap();
    assert_eq!(captions::airings().len(), 1, "{:?}", captions::airings());
    assert!(
        captions::aired_package_cues(30, u64::MAX).is_empty(),
        "no package, no package cue"
    );

    handler.apply(&load(11)).await.expect("show.load again");
    assert!(captions::airings().is_empty(), "a load starts the log over");
}
