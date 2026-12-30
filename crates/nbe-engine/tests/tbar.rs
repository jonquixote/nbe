//! SPEC v0.4.46 row 9: the T-bar. A take the operator's hand holds is a mix
//! or a wipe whose progress is the hand's position, not the clock's; it moves
//! as the hand does, and 1 completes it. Row 80: let go, it goes on by itself,
//! back or to the end, and what it took off the View is there again as it was.
//! Path: `view.take {handPosition}` -> `apply_take` -> `Transition.hand`;
//! `view.tbar` -> `on_tbar`; `Transition::progress`. The CPU tests drive the
//! directive handler alone; the pixel tests render a wipe, whose edge lands
//! on whole pixels.

use nbe_engine::audio_control::AudioCommand;
use nbe_engine::directive::DirectiveHandler;
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::scene::{Hand, Transition, TransitionKind};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{DirectiveFrame, DirectiveKind, EngineFrame, ItemEvent, PROTOCOL_VERSION};
use std::sync::Arc;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const MAX_DIST: u8 = 3;

fn directive(
    command: &str,
    sv: u64,
    target: serde_json::Value,
    payload: serde_json::Value,
) -> DirectiveFrame {
    DirectiveFrame {
        v: PROTOCOL_VERSION.into(),
        kind: DirectiveKind::Directive,
        seq: sv,
        state_version: sv,
        command: command.into(),
        target,
        payload,
    }
}

/// Three solid scenes: red (A1), blue (A2), green (A3).
fn make_package(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        64,
        32,
        image::Rgba([10, 20, 30, 255]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
    .unwrap();
    std::fs::write(dir.join("media/slate.png"), &png).unwrap();
    let scene = |id: &str, color: &str| {
        serde_json::json!({ "id": id, "elements": [
            { "id": "fill", "kind": "graphic", "z": 1, "templateId": "t", "fields": { "color": color } }
        ]})
    };
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::json!({
            "manifestVersion": "0.4",
            "network": { "id": "nbe", "name": "T" },
            "show": {
                "id": "s", "title": "T",
                "video": {"width":1920,"height":1080,"frameRate":30,"colorSpace":"rec709"},
                "audio": {"sampleRate":48000,"loudnessTargetLufs":-16,"truePeakDbtp":-1.5},
                "fallbackAssetId": "slate"
            },
            "qualityProfile": "potato",
            "assets": [{ "id": "slate", "kind": "image", "source": "media/slate.png" }],
            "scenes": [scene("SCN_RED", "#ff0000"), scene("SCN_BLUE", "#0000ff"), scene("SCN_GREEN", "#00ff00")],
            "rundown": { "id": "R", "items": [
                { "id": "A1", "kind": "sceneRef", "sceneRef": "SCN_RED" },
                { "id": "A2", "kind": "sceneRef", "sceneRef": "SCN_BLUE" },
                { "id": "A3", "kind": "sceneRef", "sceneRef": "SCN_GREEN" }
            ]},
            "control": { "bindings": [] }
        })
        .to_string(),
    )
    .unwrap();
}

async fn loaded_handler(dir: &std::path::Path) -> (Arc<EngineState>, DirectiveHandler) {
    let state = Arc::new(EngineState::new(30));
    let handler = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
    handler
        .apply(&directive(
            "show.load",
            1,
            serde_json::json!({}),
            serde_json::json!({ "packagePath": dir.to_string_lossy() }),
        ))
        .await
        .unwrap();
    *state.view_item.lock().unwrap() = Some("A1".into());
    (state, handler)
}

async fn take(
    handler: &DirectiveHandler,
    sv: u64,
    item: &str,
    payload: serde_json::Value,
) -> Result<(), String> {
    handler
        .apply(&directive(
            "view.take",
            sv,
            serde_json::json!({ "itemRef": item }),
            payload,
        ))
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

async fn tbar(handler: &DirectiveHandler, sv: u64, position: f64) -> Result<(), String> {
    let_go(handler, sv, serde_json::json!({ "position": position })).await
}

async fn let_go(
    handler: &DirectiveHandler,
    sv: u64,
    payload: serde_json::Value,
) -> Result<(), String> {
    handler
        .apply(&directive("view.tbar", sv, serde_json::json!({}), payload))
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn transition(state: &Arc<EngineState>) -> Transition {
    state
        .transition
        .lock()
        .unwrap()
        .clone()
        .expect("the take arms a transition")
}

#[tokio::test]
async fn a_take_in_the_hand_holds_where_the_hand_is_whatever_the_clock() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler) = loaded_handler(dir.path()).await;
    take(
        &handler,
        2,
        "A2",
        serde_json::json!({ "transition": "mix", "durationFrames": 15, "handPosition": 0.25 }),
    )
    .await
    .unwrap();
    let t = transition(&state);
    assert_eq!(t.kind, TransitionKind::Mix);
    assert_eq!(t.hand, Some(Hand::At(0.25)));
    let s = t.start_frame;
    // Before its boundary nothing shows, held or not (no master clock runs
    // here, so the take's boundary is frame 0: read one placed later).
    let later = Transition {
        start_frame: 10,
        ..t.clone()
    };
    assert_eq!(later.progress(9), 0.0, "nothing before its boundary");
    assert_eq!(later.progress(10), 0.25);
    for f in [s, s + 15, s + 1000] {
        assert_eq!(
            t.progress(f),
            0.25,
            "frame {f}: the hand's position, not the clock's"
        );
        assert!(!t.is_complete(f));
    }
    assert_eq!(
        state.view_item.lock().unwrap().as_deref(),
        Some("A2"),
        "the incoming item is the View's item from the first move"
    );
}

#[tokio::test]
async fn the_bar_moves_the_take_as_the_hand_does_and_the_end_completes_it() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler) = loaded_handler(dir.path()).await;
    take(
        &handler,
        2,
        "A2",
        serde_json::json!({ "transition": "wipe", "durationFrames": 20, "handPosition": 0.1 }),
    )
    .await
    .unwrap();
    let s = transition(&state).start_frame;
    tbar(&handler, 3, 0.6).await.unwrap();
    assert_eq!(transition(&state).progress(s + 1), 0.6);
    tbar(&handler, 4, 0.4).await.unwrap();
    assert_eq!(
        transition(&state).progress(s + 1),
        0.4,
        "pulled back, it goes back"
    );
    tbar(&handler, 5, 1.0).await.unwrap();
    assert!(
        transition(&state).is_complete(s + 1),
        "the end of the bar completes it"
    );
}

#[tokio::test]
async fn a_take_or_cut_replaces_the_take_in_the_hand_and_the_bar_then_moves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler) = loaded_handler(dir.path()).await;
    take(
        &handler,
        2,
        "A2",
        serde_json::json!({ "transition": "mix", "durationFrames": 15, "handPosition": 0.5 }),
    )
    .await
    .unwrap();
    // A timed mix interrupting it starts from what is shown: the held take's
    // incoming item, frozen at the hand's position.
    take(
        &handler,
        3,
        "A3",
        serde_json::json!({ "transition": "mix", "durationFrames": 15 }),
    )
    .await
    .unwrap();
    let t = transition(&state);
    assert_eq!(t.hand, None, "a timed take is the clock's");
    let layers = &t
        .underlay
        .as_ref()
        .expect("the held blend is frozen beneath")
        .layers;
    let top = layers.last().unwrap();
    assert_eq!((top.item.as_str(), top.alpha), ("A2", 0.5));
    tbar(&handler, 4, 0.9).await.unwrap();
    assert_eq!(
        transition(&state).hand,
        None,
        "the bar moves nothing it does not hold"
    );
    assert_eq!(transition(&state).to_item, "A3");
}

#[tokio::test]
async fn only_a_mix_or_a_wipe_is_held_and_positions_run_0_to_1() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler) = loaded_handler(dir.path()).await;
    for payload in [
        serde_json::json!({ "transition": "cut", "handPosition": 0.5 }),
        serde_json::json!({ "handPosition": 0.5 }),
        serde_json::json!({ "transition": "mix", "durationFrames": 15, "handPosition": 1.5 }),
        serde_json::json!({ "transition": "mix", "durationFrames": 15, "handPosition": -0.1 }),
    ] {
        let err = take(&handler, 2, "A2", payload.clone()).await.unwrap_err();
        assert!(
            err.contains("hand"),
            "{payload}: refused, naming the hand: {err}"
        );
        assert_eq!(
            state.view_item.lock().unwrap().as_deref(),
            Some("A1"),
            "{payload}: nothing changed"
        );
    }
    take(
        &handler,
        3,
        "A2",
        serde_json::json!({ "transition": "mix", "durationFrames": 15, "handPosition": 0.2 }),
    )
    .await
    .unwrap();
    for bad in [1.5, -0.5] {
        let err = tbar(&handler, 4, bad).await.unwrap_err();
        assert!(err.contains("position"), "{bad}: {err}");
    }
    for (bad, word) in [
        (
            serde_json::json!({ "position": 0.0, "overFrames": -1 }),
            "overFrames",
        ),
        (
            serde_json::json!({ "position": 0.0, "overFrames": 6, "back": { "item": "A1" } }),
            "back",
        ),
    ] {
        let err = let_go(&handler, 4, bad.clone()).await.unwrap_err();
        assert!(err.contains(word), "{bad}: {err}");
    }
    assert_eq!(state.view_item.lock().unwrap().as_deref(), Some("A2"));
    assert_eq!(
        transition(&state).hand,
        Some(Hand::At(0.2)),
        "a refused move moves nothing"
    );
}

fn px(bytes: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * VIEW_W + x) * 4) as usize;
    [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]
}

#[track_caller]
fn assert_px(bytes: &[u8], x: u32, y: u32, want: [u8; 4], what: &str) {
    let got = px(bytes, x, y);
    let dist = (0..3).map(|i| got[i].abs_diff(want[i])).max().unwrap_or(0);
    assert!(
        dist <= MAX_DIST,
        "{what}: pixel ({x},{y}) is {got:?}, want {want:?}"
    );
}

/// The picture: a wipe in the hand shows its edge where the hand holds it,
/// on every frame, and moves when the bar does.
#[tokio::test]
async fn a_wipe_in_the_hand_shows_its_edge_where_the_hand_holds_it() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler) = loaded_handler(dir.path()).await;
    let mut render = RenderLoop::new(state.clone()).await.unwrap();
    take(
        &handler,
        2,
        "A2",
        serde_json::json!({ "transition": "wipe", "durationFrames": 20, "handPosition": 0.25 }),
    )
    .await
    .unwrap();
    let s = transition(&state).start_frame;
    let mid = VIEW_H / 2;
    for f in [s, s + 10, s + 40] {
        render.render_frame(f, None);
        let px = render.readback_view().await;
        assert_px(
            &px,
            479,
            mid,
            BLUE,
            "a quarter held: the last pixel the edge has passed",
        );
        assert_px(&px, 480, mid, RED, "a quarter held: the first it has not");
    }
    tbar(&handler, 3, 0.5).await.unwrap();
    render.render_frame(s + 41, None);
    let px = render.readback_view().await;
    assert_px(&px, 959, mid, BLUE, "half: left of the edge");
    assert_px(&px, 960, mid, RED, "half: right of the edge");
    tbar(&handler, 4, 1.0).await.unwrap();
    render.render_frame(s + 42, None);
    let px = render.readback_view().await;
    for x in [0, 960, VIEW_W - 1] {
        assert_px(
            &px,
            x,
            mid,
            BLUE,
            "the end of the bar: the incoming item, whole",
        );
    }
}

/// Row 80: let go early, the picture goes back by itself, from where the hand
/// was, and what was on the View is there again, from the frame it went on:
/// its picture, its sound and its end. What was coming waits in the Preview.
#[tokio::test]
async fn let_go_early_the_take_goes_back_as_if_it_had_not_been() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler) = loaded_handler(dir.path()).await;
    let mut render = RenderLoop::new(state.clone()).await.unwrap();
    let start = || {
        state
            .view_item_start_frame
            .load(std::sync::atomic::Ordering::SeqCst)
    };
    // On the air since frame 7; no master clock runs here, so a take's own
    // first frame is 0.
    state
        .view_item_start_frame
        .store(7, std::sync::atomic::Ordering::SeqCst);
    *state.preview_item.lock().unwrap() = Some("A2".into());
    let payload = serde_json::json!({ "transition": "wipe", "durationFrames": 20, "handPosition": 0.25, "thenPreview": "A3" });
    take(&handler, 2, "A2", payload).await.unwrap();
    assert_eq!(start(), 0, "what comes begins with the hand's first move");
    state.audio_commands.lock().unwrap().clear();

    let back = serde_json::json!({ "position": 0.0, "overFrames": 8, "back": { "itemRef": "A1" }, "thenPreview": "A2" });
    let_go(&handler, 3, back).await.unwrap();
    assert_eq!(state.view_item.lock().unwrap().as_deref(), Some("A1"));
    assert_eq!(start(), 7, "where it was, not begun anew");
    assert_eq!(state.preview_item.lock().unwrap().as_deref(), Some("A2"));
    let heard = state.audio_commands.lock().unwrap().clone();
    assert!(
        matches!(&heard[..], [AudioCommand::TakeItem { item_ref, t0: 7, crossfade_frames: 8, .. }] if item_ref == "A1"),
        "its sound with it, in the same time: {heard:?}"
    );

    let mid = VIEW_H / 2;
    for (frame, edge) in [(0, 480), (4, 240)] {
        render.render_frame(frame, None);
        let px = render.readback_view().await;
        assert_px(&px, edge - 1, mid, BLUE, "on its way back");
        assert_px(&px, edge, mid, RED, "on its way back");
        assert!(!transition(&state).is_complete(frame));
    }
    render.render_frame(8, None);
    let px = render.readback_view().await;
    for x in [0, 240, VIEW_W - 1] {
        assert_px(&px, x, mid, RED, "back, whole");
    }
    assert!(transition(&state).is_complete(8));
    // The bar is free: a move without a take moves nothing.
    tbar(&handler, 4, 0.5).await.unwrap();
    assert!(transition(&state).is_complete(8));
}

/// Row 80: a stopped scene that comes back is as stopped as it was, picture
/// and sound, and one whose clip failed as silent.
#[tokio::test]
async fn a_stopped_scene_comes_back_stopped_and_a_failed_one_silent() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler) = loaded_handler(dir.path()).await;
    let stop = serde_json::json!({ "itemId": "A1" });
    let held =
        serde_json::json!({ "transition": "mix", "durationFrames": 20, "handPosition": 0.3 });
    let back = serde_json::json!({ "position": 0.0, "overFrames": 6, "back": { "itemRef": "A1" } });
    let heard = || {
        let sent = std::mem::take(&mut *state.audio_commands.lock().unwrap());
        match &sent[..] {
            [.., AudioCommand::TakeItem {
                item_ref, sources, ..
            }] => (item_ref.clone(), sources.len()),
            other => panic!("the View's sound: {other:?}"),
        }
    };
    // It has a sound of its own.
    let bed = nbe_engine::scene::ElementAudio {
        element_id: "bed".into(),
        asset_id: "bed".into(),
        bus: "clip".into(),
        gain_db: 0.0,
        looping: true,
        ..Default::default()
    };
    state
        .item_audio
        .lock()
        .unwrap()
        .insert("A1".into(), vec![bed]);

    handler
        .apply(&directive("item.stop", 2, serde_json::json!({}), stop))
        .await
        .unwrap();
    let stopped = state.view_hold.lock().unwrap().clone();
    assert_eq!(stopped, Some(("A1".into(), 0)));
    take(&handler, 3, "A2", held.clone()).await.unwrap();
    assert_eq!(*state.view_hold.lock().unwrap(), None, "A2 is not stopped");
    assert_eq!(
        transition(&state).from_hold,
        Some(0),
        "it goes out as it stands"
    );
    let_go(&handler, 4, back.clone()).await.unwrap();
    assert_eq!(*state.view_hold.lock().unwrap(), stopped);
    assert_eq!(heard(), ("A1".into(), 0), "stopped, it is not heard");

    // Its clip given up on while the hand held the next scene over it.
    *state.view_hold.lock().unwrap() = None;
    take(&handler, 5, "A2", held.clone()).await.unwrap();
    state.failed_items.lock().unwrap().insert("A1".into());
    let_go(&handler, 6, back.clone()).await.unwrap();
    assert_eq!(heard(), ("A1".into(), 0), "a dead clip is not heard");

    // One that was running is.
    state.failed_items.lock().unwrap().clear();
    take(&handler, 7, "A2", held).await.unwrap();
    let_go(&handler, 8, back).await.unwrap();
    assert_eq!(heard(), ("A1".into(), 1));
}

/// Row 80: let go past half, it is finished by itself; and pulled up to the
/// top by the hand, it is back at once.
#[tokio::test]
async fn let_go_late_the_take_is_finished_and_at_the_top_it_is_back_at_once() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler) = loaded_handler(dir.path()).await;
    let held =
        serde_json::json!({ "transition": "mix", "durationFrames": 20, "handPosition": 0.6 });
    take(&handler, 2, "A2", held.clone()).await.unwrap();
    let_go(
        &handler,
        3,
        serde_json::json!({ "position": 1.0, "overFrames": 8 }),
    )
    .await
    .unwrap();
    let t = transition(&state);
    assert_eq!((t.progress(0), t.progress(4)), (0.6, 0.8));
    assert!(!t.is_complete(7) && t.is_complete(8));
    assert_eq!(state.view_item.lock().unwrap().as_deref(), Some("A2"));

    // Nothing was on the View before it: nothing is again.
    *state.view_item.lock().unwrap() = None;
    take(&handler, 4, "A3", held).await.unwrap();
    let_go(
        &handler,
        5,
        serde_json::json!({ "position": 0.0, "overFrames": 0, "back": { "itemRef": null } }),
    )
    .await
    .unwrap();
    assert!(transition(&state).is_complete(0));
    assert_eq!(*state.view_item.lock().unwrap(), None);
    assert_eq!(*state.preview_item.lock().unwrap(), None);
}

/// Row 80: a scene with a length of its own that comes back ends when it would
/// have; the one that went back does not end at all.
#[tokio::test]
async fn a_scene_that_comes_back_ends_when_it_would_have() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let state = Arc::new(EngineState::new(30));
    let out = Arc::new(OutgoingQueue::default());
    let handler = DirectiveHandler::new(state.clone(), out.clone());
    let load = serde_json::json!({ "packagePath": dir.path().to_string_lossy() });
    handler
        .apply(&directive("show.load", 1, serde_json::json!({}), load))
        .await
        .unwrap();
    state.clock.lock().unwrap().start();
    let first = serde_json::json!({ "transition": "cut", "itemDurationFrames": 9000 });
    take(&handler, 2, "A1", first).await.unwrap();
    let held = serde_json::json!({ "transition": "mix", "durationFrames": 20, "handPosition": 0.2, "itemDurationFrames": 3 });
    take(&handler, 3, "A2", held).await.unwrap();
    let back = serde_json::json!({ "position": 0.0, "overFrames": 4, "back": { "itemRef": "A1", "remainingFrames": 6 }, "thenPreview": "A2" });
    let_go(&handler, 4, back).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    let ended: Vec<String> = out
        .drain()
        .into_iter()
        .filter_map(|f| match f {
            EngineFrame::ItemEvent {
                item_ref,
                event: ItemEvent::End,
                ..
            } => Some(item_ref),
            _ => None,
        })
        .collect();
    assert_eq!(ended, ["A1"]);
}

/// v0.4.46 row 75: a take has the scene that comes after it, which is in the
/// Preview in the same moment, a clip of it waiting on its first frame.
#[tokio::test]
async fn a_take_puts_the_next_scene_in_the_preview() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler) = loaded_handler(dir.path()).await;
    let monitors = || {
        (
            state.view_item.lock().unwrap().clone(),
            state.preview_item.lock().unwrap().clone(),
        )
    };
    let are = |view: &str, preview: Option<&str>| (Some(view.into()), preview.map(String::from));
    *state.preview_item.lock().unwrap() = Some("A2".into());
    let payload = serde_json::json!({ "transition": "cut", "thenPreview": "A3" });
    take(&handler, 2, "A2", payload).await.unwrap();
    assert_eq!(monitors(), are("A2", Some("A3")));
    let waits = state.preview_cue.lock().unwrap().paused_at.is_some();
    assert!(waits, "a clip there waits on its first frame");
    // The one that left, after the last; and without it, nothing.
    let payload =
        serde_json::json!({ "transition": "mix", "durationFrames": 5, "thenPreview": "A2" });
    take(&handler, 3, "A3", payload).await.unwrap();
    assert_eq!(monitors(), are("A3", Some("A2")));
    take(
        &handler,
        4,
        "A2",
        serde_json::json!({ "transition": "cut" }),
    )
    .await
    .unwrap();
    assert_eq!(monitors(), are("A2", None));
}
