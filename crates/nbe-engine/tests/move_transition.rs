//! SPEC v0.4.46 row 18 (sheet 1 A9, the visual half): the Move.
//!
//! What is in both scenes moves from where it was to where it goes; what is
//! in one only fades (the incoming over the first half, the outgoing over
//! the second, so two backgrounds never dip to black between them). A move
//! is timed as a mix is: the T-bar's hand holds it, and its audio crossfades
//! over its length. A take landing mid-move snaps the move done.
//!
//! Path: DirectiveHandler (view.take) → state.transition →
//! RenderLoop::scene_for (`scene::move_between`) → the composite.

use nbe_engine::directive::DirectiveHandler;
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::scene::{Hand, TransitionKind};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
use std::sync::Arc;
use std::time::{Duration, Instant};

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
/// 8-bit rounding, and a blend's rounding.
const MAX_DIST: u8 = 4;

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

fn png(dir: &std::path::Path, name: &str, rgba: [u8; 4]) {
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(16, 16, image::Rgba(rgba)))
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
    std::fs::write(dir.join("media").join(name), &bytes).unwrap();
}

/// M1: red, the blue box in the top-left quarter. M2: green, the same box in
/// the bottom-right quarter. M3: red, no box. Each background is the one
/// element `bg`, so a move tweens its colour.
fn make_package(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    png(dir, "slate.png", [10, 20, 30, 255]);
    png(dir, "box.png", BLUE);
    let scene = |id: &str, color: &str, box_at: Option<(f32, f32)>| {
        let mut elements = vec![serde_json::json!(
            { "id": "bg", "kind": "graphic", "z": 1, "templateId": "t", "fields": { "color": color } }
        )];
        if let Some((x, y)) = box_at {
            elements.push(serde_json::json!(
                { "id": "box", "kind": "clip", "z": 2, "assetId": "box",
                  "transform": { "x": x, "y": y, "w": 0.25, "h": 0.25 } }
            ));
        }
        serde_json::json!({ "id": id, "elements": elements })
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
            "assets": [
                { "id": "slate", "kind": "image", "source": "media/slate.png" },
                { "id": "box", "kind": "image", "source": "media/box.png" }
            ],
            "scenes": [
                scene("SCN_M1", "#ff0000", Some((0.0, 0.0))),
                scene("SCN_M2", "#00ff00", Some((0.75, 0.75))),
                scene("SCN_M3", "#ff0000", None)
            ],
            "rundown": { "id": "R", "items": [
                { "id": "M1", "kind": "sceneRef", "sceneRef": "SCN_M1" },
                { "id": "M2", "kind": "sceneRef", "sceneRef": "SCN_M2" },
                { "id": "M3", "kind": "sceneRef", "sceneRef": "SCN_M3" }
            ]},
            "control": { "bindings": [] }
        })
        .to_string(),
    )
    .unwrap();
}

async fn loaded_engine(dir: &std::path::Path) -> (Arc<EngineState>, DirectiveHandler, RenderLoop) {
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
    let render = RenderLoop::new(state.clone()).await.unwrap();
    (state, handler, render)
}

fn px(bytes: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * VIEW_W + x) * 4) as usize;
    [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]
}

#[track_caller]
fn assert_px(bytes: &[u8], x: u32, y: u32, want: [u8; 4], what: &str) {
    let got = px(bytes, x, y);
    let d = (0..3).map(|i| got[i].abs_diff(want[i])).max().unwrap_or(0);
    assert!(
        d <= MAX_DIST,
        "{what}: pixel ({x},{y}) is {got:?}, want {want:?}"
    );
}

async fn take(handler: &DirectiveHandler, sv: u64, item: &str, payload: serde_json::Value) {
    handler
        .apply(&directive(
            "view.take",
            sv,
            serde_json::json!({ "itemRef": item }),
            payload,
        ))
        .await
        .unwrap();
}

fn transition(state: &Arc<EngineState>) -> nbe_engine::scene::Transition {
    state
        .transition
        .lock()
        .unwrap()
        .clone()
        .expect("the take arms a transition")
}

async fn frame(render: &mut RenderLoop, f: u64) -> Vec<u8> {
    render.render_frame(f, None);
    render.readback_view().await
}

/// The box's centre at eased progress `e`: from (0.125, 0.125) to
/// (0.875, 0.875) of the frame.
fn box_centre(e: f32) -> (u32, u32) {
    let c = 0.125 + 0.75 * e;
    ((c * VIEW_W as f32) as u32, (c * VIEW_H as f32) as u32)
}

#[tokio::test]
async fn the_box_in_both_scenes_moves_across_and_the_background_tweens_its_colour() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, mut render) = loaded_engine(dir.path()).await;
    *state.view_item.lock().unwrap() = Some("M1".into());
    take(
        &handler,
        2,
        "M2",
        serde_json::json!({ "transition": "move", "durationFrames": 20 }),
    )
    .await;
    let t = transition(&state);
    assert_eq!(t.kind, TransitionKind::Move);
    let s = t.start_frame;

    let f = frame(&mut render, s).await;
    let (x, y) = box_centre(0.0);
    assert_px(&f, x, y, BLUE, "the first frame: the box where it was");
    assert_px(
        &f,
        VIEW_W - 60,
        VIEW_H - 60,
        RED,
        "the first frame: M1's background, nothing of M2's yet",
    );

    // A quarter of the time: the box under a sixth of the way (slow out), and
    // the background as far from red to green.
    let f = frame(&mut render, s + 5).await;
    let e = nbe_engine::scene::move_ease(0.25);
    let (x, y) = box_centre(e);
    assert_px(&f, x, y, BLUE, "a quarter of the time: the box on its way");
    assert!(
        px(&f, 8, 8)[2] < 40,
        "the box has left the corner it was in: {:?}",
        px(&f, 8, 8)
    );
    let blend = |e: f32| {
        [
            (255.0 * (1.0 - e)).round() as u8,
            (255.0 * e).round() as u8,
            0,
            255,
        ]
    };
    assert_px(
        &f,
        VIEW_W / 2,
        40,
        blend(e),
        "the one background (one id, `bg`) on its way from red to green",
    );

    // Halfway: the box in the middle; the green whole.
    let f = frame(&mut render, s + 10).await;
    assert_px(
        &f,
        VIEW_W / 2,
        VIEW_H / 2,
        BLUE,
        "halfway: the box in the middle",
    );
    assert_px(
        &f,
        40,
        VIEW_H - 40,
        blend(0.5),
        "halfway: the background halfway from red to green",
    );

    // Done: M2 as it is.
    let f = frame(&mut render, s + 20).await;
    let (x, y) = box_centre(1.0);
    assert_px(&f, x, y, BLUE, "done: the box where it goes");
    assert_px(&f, 60, 60, GREEN, "done: nothing left of M1");
}

#[tokio::test]
async fn the_hand_holds_a_move_where_it_is() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, mut render) = loaded_engine(dir.path()).await;
    *state.view_item.lock().unwrap() = Some("M1".into());
    take(
        &handler,
        2,
        "M2",
        serde_json::json!({ "transition": "move", "durationFrames": 20, "handPosition": 0.5 }),
    )
    .await;
    let t = transition(&state);
    assert_eq!(
        (t.kind, t.hand),
        (TransitionKind::Move, Some(Hand::At(0.5)))
    );
    // Far past the move's length: still where the hand is.
    let f = frame(&mut render, t.start_frame + 200).await;
    assert_px(
        &f,
        VIEW_W / 2,
        VIEW_H / 2,
        BLUE,
        "held halfway: the box in the middle",
    );
}

#[tokio::test]
async fn what_is_in_one_scene_only_fades_out_over_the_second_half() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, mut render) = loaded_engine(dir.path()).await;
    *state.view_item.lock().unwrap() = Some("M1".into());
    take(
        &handler,
        2,
        "M3",
        serde_json::json!({ "transition": "move", "durationFrames": 20 }),
    )
    .await;
    let s = transition(&state).start_frame;
    let (x, y) = box_centre(0.0);
    let f = frame(&mut render, s + 5).await;
    assert_px(
        &f,
        x,
        y,
        BLUE,
        "a quarter in: the box, in M1 only, still whole",
    );
    let f = frame(&mut render, s + 15).await;
    assert_px(
        &f,
        x,
        y,
        [128, 0, 128, 255],
        "three quarters in: half gone over M3's red",
    );
    let f = frame(&mut render, s + 20).await;
    assert_px(&f, x, y, RED, "done: gone");
}

#[tokio::test]
async fn a_move_crossfades_the_audio_over_its_length_as_a_mix_does() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, _render) = loaded_engine(dir.path()).await;
    *state.view_item.lock().unwrap() = Some("M1".into());
    state.audio_commands.lock().unwrap().clear();
    take(
        &handler,
        2,
        "M2",
        serde_json::json!({ "transition": "move", "durationFrames": 24 }),
    )
    .await;
    let cmds = state.audio_commands.lock().unwrap();
    let crossfade = cmds.iter().find_map(|c| match c {
        nbe_engine::audio_control::AudioCommand::TakeItem {
            crossfade_frames, ..
        } => Some(*crossfade_frames),
        _ => None,
    });
    assert_eq!(crossfade, Some(24), "{cmds:?}");
}

#[tokio::test]
async fn a_mix_landing_mid_move_snaps_the_move_done_and_mixes_from_its_scene() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, _render) = loaded_engine(dir.path()).await;
    state.clock.lock().unwrap().start();
    *state.view_item.lock().unwrap() = Some("M1".into());
    take(
        &handler,
        2,
        "M2",
        serde_json::json!({ "transition": "move", "durationFrames": 600 }),
    )
    .await;
    let s1 = transition(&state).start_frame;
    wait_master_at_least(&state, s1 + 3);
    take(
        &handler,
        3,
        "M3",
        serde_json::json!({ "transition": "mix", "durationFrames": 20 }),
    )
    .await;
    let t = transition(&state);
    assert_eq!(t.kind, TransitionKind::Mix);
    assert_eq!(
        t.from_item.as_deref(),
        Some("M2"),
        "from the move's scene, whole"
    );
    assert!(
        t.underlay.is_none(),
        "an interrupted move is not frozen: it snaps done"
    );
}

/// Block until the master clock reaches at least `target`.
fn wait_master_at_least(state: &Arc<EngineState>, target: u64) -> u64 {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(m) = state.master_frame() {
            if m >= target {
                return m;
            }
        }
        assert!(
            Instant::now() < deadline,
            "master clock never reached {target}"
        );
        std::thread::sleep(Duration::from_micros(500));
    }
}

#[tokio::test]
async fn a_move_carries_its_easing_and_an_unknown_one_is_refused_with_the_view_untouched() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, mut render) = loaded_engine(dir.path()).await;
    *state.view_item.lock().unwrap() = Some("M1".into());
    take(
        &handler,
        2,
        "M2",
        serde_json::json!({ "transition": "move", "durationFrames": 20, "easing": "linear" }),
    )
    .await;
    let t = transition(&state);
    assert_eq!(t.easing, nbe_engine::scene::MoveEasing::Linear);
    // Linear: a quarter of the time is a quarter of the way.
    let f = frame(&mut render, t.start_frame + 5).await;
    let (x, y) = box_centre(0.25);
    assert_px(
        &f,
        x,
        y,
        BLUE,
        "linear: a quarter of the way at a quarter of the time",
    );

    *state.view_item.lock().unwrap() = Some("M1".into());
    *state.transition.lock().unwrap() = None;
    let refused = handler
        .apply(&directive(
            "view.take",
            3,
            serde_json::json!({ "itemRef": "M3" }),
            serde_json::json!({ "transition": "move", "easing": "spring" }),
        ))
        .await;
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(
        state.view_item.lock().unwrap().as_deref(),
        Some("M1"),
        "the View is untouched"
    );
    assert!(state.transition.lock().unwrap().is_none());
}
