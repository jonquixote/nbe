//! SPEC §7.9 (v0.4.43 row 1; build order C1): the wipe, §7.9's "mask tween".
//!
//! The incoming item, whole, revealed by a hard edge crossing the frame in
//! the take's direction over its duration; the outgoing item shows where the
//! edge has not reached. The edge lands on whole pixels: at progress `p` a
//! rightward wipe covers exactly the pixels whose centres lie left of `p`.
//! A wipe is timed as a mix is, and the mid-transition rule holds across
//! the two: a mix or a wipe landing while a mix or a wipe is in flight starts
//! from the displayed state (an interrupted wipe's incoming item freezes
//! over the part it had revealed). A cut mid-wipe snaps.
//!
//! Path: DirectiveHandler (view.take) → state.transition →
//! RenderLoop::scene_for → the composite's per-layer clip.

use nbe_engine::directive::DirectiveHandler;
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
use std::sync::Arc;
use std::time::{Duration, Instant};

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
/// 8-bit rounding only.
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

fn dist(a: [u8; 4], b: [u8; 4]) -> u8 {
    (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0)
}

#[track_caller]
fn assert_px(bytes: &[u8], x: u32, y: u32, want: [u8; 4], what: &str) {
    let got = px(bytes, x, y);
    assert!(
        dist(got, want) <= MAX_DIST,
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

#[tokio::test]
async fn a_wipe_reveals_the_incoming_item_behind_an_edge_that_crosses_the_frame() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, mut render) = loaded_engine(dir.path()).await;
    *state.view_item.lock().unwrap() = Some("A1".into());
    // No direction named: the edge travels right.
    take(
        &handler,
        2,
        "A2",
        serde_json::json!({ "transition": "wipe", "durationFrames": 20 }),
    )
    .await;
    let t = transition(&state);
    assert_eq!(t.kind, nbe_engine::scene::TransitionKind::Wipe);
    assert_eq!(t.direction, nbe_engine::scene::WipeDirection::Right);
    let s = t.start_frame;
    let mid = VIEW_H / 2;

    let f = frame(&mut render, s).await;
    for x in [0, 960, VIEW_W - 1] {
        assert_px(
            &f,
            x,
            mid,
            RED,
            "the wipe's first frame: nothing revealed yet",
        );
    }
    // A quarter in: the edge at x = 480, on whole pixels.
    let f = frame(&mut render, s + 5).await;
    for y in [0, mid, VIEW_H - 1] {
        assert_px(&f, 0, y, BLUE, "left of the edge");
        assert_px(&f, 479, y, BLUE, "the last pixel the edge has passed");
        assert_px(&f, 480, y, RED, "the first it has not");
        assert_px(&f, VIEW_W - 1, y, RED, "right of the edge");
    }
    // Halfway: the edge at x = 960.
    let f = frame(&mut render, s + 10).await;
    assert_px(&f, 959, mid, BLUE, "halfway, left of the edge");
    assert_px(&f, 960, mid, RED, "halfway, right of the edge");
    // The last frame of the wipe: one twentieth left.
    let f = frame(&mut render, s + 19).await;
    assert_px(&f, 1823, mid, BLUE, "nineteen twentieths revealed");
    assert_px(&f, 1824, mid, RED, "one twentieth left");
    // Complete: the incoming item, whole.
    let f = frame(&mut render, s + 20).await;
    for x in [0, 960, VIEW_W - 1] {
        assert_px(&f, x, mid, BLUE, "the wipe complete");
    }
}

/// A pixel, `(x, y)`.
type Px = (u32, u32);

#[tokio::test]
async fn each_direction_reveals_from_its_own_edge() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, mut render) = loaded_engine(dir.path()).await;
    let (cx, cy) = (VIEW_W / 2, VIEW_H / 2);
    // (direction, a pixel just inside the revealed half, just outside it,
    // and two well inside each).
    let cases: [(&str, [Px; 4]); 4] = [
        (
            "right",
            [(cx - 1, cy), (cx, cy), (100, cy), (VIEW_W - 100, cy)],
        ),
        (
            "left",
            [(cx, cy), (cx - 1, cy), (VIEW_W - 100, cy), (100, cy)],
        ),
        (
            "down",
            [(cx, cy - 1), (cx, cy), (cx, 100), (cx, VIEW_H - 100)],
        ),
        (
            "up",
            [(cx, cy), (cx, cy - 1), (cx, VIEW_H - 100), (cx, 100)],
        ),
    ];
    for (i, (direction, [edge_in, edge_out, deep_in, deep_out])) in cases.into_iter().enumerate() {
        *state.transition.lock().unwrap() = None;
        *state.view_item.lock().unwrap() = Some("A1".into());
        take(
            &handler,
            2 + i as u64,
            "A2",
            serde_json::json!({ "transition": "wipe", "durationFrames": 20, "direction": direction }),
        )
        .await;
        let s = transition(&state).start_frame;
        let f = frame(&mut render, s + 10).await;
        assert_px(
            &f,
            edge_in.0,
            edge_in.1,
            BLUE,
            &format!("{direction}: just inside the revealed half"),
        );
        assert_px(
            &f,
            edge_out.0,
            edge_out.1,
            RED,
            &format!("{direction}: just outside it"),
        );
        assert_px(
            &f,
            deep_in.0,
            deep_in.1,
            BLUE,
            &format!("{direction}: revealed"),
        );
        assert_px(
            &f,
            deep_out.0,
            deep_out.1,
            RED,
            &format!("{direction}: not yet"),
        );
    }
}

#[tokio::test]
async fn a_wipe_that_names_no_length_runs_a_mixs_fifteen_frames() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, mut render) = loaded_engine(dir.path()).await;
    *state.view_item.lock().unwrap() = Some("A1".into());
    take(
        &handler,
        2,
        "A2",
        serde_json::json!({ "transition": "wipe" }),
    )
    .await;
    let t = transition(&state);
    assert_eq!(t.duration_frames, 15);
    // A third in: the edge at x = 640.
    let f = frame(&mut render, t.start_frame + 5).await;
    assert_px(&f, 639, VIEW_H / 2, BLUE, "a third revealed");
    assert_px(&f, 640, VIEW_H / 2, RED, "two thirds not yet");
}

#[tokio::test]
async fn an_unknown_direction_is_refused_and_the_view_is_untouched() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, _render) = loaded_engine(dir.path()).await;
    *state.view_item.lock().unwrap() = Some("A1".into());
    let r = handler
        .apply(&directive(
            "view.take",
            2,
            serde_json::json!({ "itemRef": "A2" }),
            serde_json::json!({ "transition": "wipe", "direction": "sideways" }),
        ))
        .await;
    assert!(r.is_err(), "{r:?}");
    assert_eq!(state.view_item.lock().unwrap().as_deref(), Some("A1"));
    assert!(state.transition.lock().unwrap().is_none());
}

#[tokio::test]
async fn a_wipe_crossfades_the_audio_over_its_length_as_a_mix_does() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, _render) = loaded_engine(dir.path()).await;
    *state.view_item.lock().unwrap() = Some("A1".into());
    state.audio_commands.lock().unwrap().clear();
    take(
        &handler,
        2,
        "A2",
        serde_json::json!({ "transition": "wipe", "durationFrames": 24 }),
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

/// A1 → A2 through `first` (20 frames), interrupted about `offset` frames in
/// by a take to A3 through `second` (20 frames). Returns the frame the
/// audience saw last (S2 − 1, re-rendered under the first transition), the
/// new transition's first two frames, and S2. Both takes run back to back with
/// no GPU work between them (the midmix suite's discipline): the interrupted
/// frame is rendered afterwards from the snapshotted first transition.
async fn interrupt(
    first: serde_json::Value,
    second: serde_json::Value,
    offset: u64,
) -> (Vec<u8>, Vec<u8>, Vec<u8>, u64, u64) {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, mut render) = loaded_engine(dir.path()).await;
    state.clock.lock().unwrap().start();
    *state.view_item.lock().unwrap() = Some("A1".into());
    take(&handler, 2, "A2", first).await;
    let t1 = transition(&state);
    let s1 = t1.start_frame;
    let m = wait_master_at_least(&state, s1 + offset - 1);
    take(&handler, 3, "A3", second).await;
    let s2 = transition(&state).start_frame;
    assert_eq!(s2, m + 1, "a take lands on the next frame boundary");
    assert!(
        s2 > s1 && s2 - s1 < 20,
        "the interrupt lands mid-transition: S1={s1} S2={s2}"
    );
    let new0 = frame(&mut render, s2).await;
    let new_later = frame(&mut render, s2 + 10).await;
    *state.view_item.lock().unwrap() = Some("A2".into());
    *state.transition.lock().unwrap() = Some(t1);
    let seen = frame(&mut render, s2 - 1).await;
    (seen, new0, new_later, s1, s2)
}

/// Samples across the whole frame: both sides of any edge a 20-frame wipe can
/// have drawn, in both axes.
fn samples() -> Vec<(u32, u32)> {
    let mut v = Vec::new();
    for x in [10, 300, 700, 959, 960, 1300, 1700, VIEW_W - 10] {
        for y in [10, 300, 539, 540, 800, VIEW_H - 10] {
            v.push((x, y));
        }
    }
    v
}

#[track_caller]
fn assert_continuous(seen: &[u8], next: &[u8], what: &str) {
    for (x, y) in samples() {
        let (a, b) = (px(seen, x, y), px(next, x, y));
        assert!(
            dist(a, b) <= MAX_DIST,
            "{what}: ({x},{y}) was {a:?} and jumped to {b:?}"
        );
    }
}

#[tokio::test]
async fn a_mix_landing_mid_wipe_starts_from_the_displayed_wipe() {
    let (seen, new0, new_later, s1, s2) = interrupt(
        serde_json::json!({ "transition": "wipe", "durationFrames": 20, "direction": "right" }),
        serde_json::json!({ "transition": "mix", "durationFrames": 20 }),
        8,
    )
    .await;
    // Precondition: the audience saw a genuine wipe, blue left of the edge and red right.
    let edge = ((s2 - 1 - s1) as f32 / 20.0 * VIEW_W as f32) as u32;
    assert!(edge > 10 && edge < VIEW_W - 10, "edge {edge}");
    assert_px(&seen, 5, 540, BLUE, "the wipe as seen: revealed");
    assert_px(&seen, VIEW_W - 5, 540, RED, "the wipe as seen: not yet");
    assert_continuous(&seen, &new0, "a mix landing mid-wipe");
    // Halfway through the mix, green is coming up over both halves.
    let left = px(&new_later, 5, 540);
    let right = px(&new_later, VIEW_W - 5, 540);
    assert!(
        left[1] > 100 && left[2] > 100 && right[1] > 100 && right[0] > 100,
        "the mix over the frozen wipe: {left:?} {right:?}"
    );
}

#[tokio::test]
async fn a_wipe_landing_mid_wipe_starts_from_the_displayed_wipe() {
    let (seen, new0, new_later, _s1, _s2) = interrupt(
        serde_json::json!({ "transition": "wipe", "durationFrames": 20, "direction": "right" }),
        serde_json::json!({ "transition": "wipe", "durationFrames": 20, "direction": "up" }),
        10,
    )
    .await;
    assert_continuous(&seen, &new0, "a wipe landing mid-wipe");
    // Halfway through the upward wipe: the bottom half is green, and the
    // top half is still the frozen wipe (blue left, red right).
    assert_px(
        &new_later,
        5,
        VIEW_H - 5,
        GREEN,
        "the new wipe's revealed half",
    );
    assert_px(
        &new_later,
        VIEW_W - 5,
        VIEW_H - 5,
        GREEN,
        "the new wipe's revealed half",
    );
    assert_px(&new_later, 5, 5, BLUE, "the frozen wipe, revealed side");
    assert_px(
        &new_later,
        VIEW_W - 5,
        5,
        RED,
        "the frozen wipe, unrevealed side",
    );
}

#[tokio::test]
async fn a_wipe_landing_mid_mix_starts_from_the_displayed_mix() {
    let (seen, new0, new_later, _s1, _s2) = interrupt(
        serde_json::json!({ "transition": "mix", "durationFrames": 20 }),
        serde_json::json!({ "transition": "wipe", "durationFrames": 20, "direction": "left" }),
        10,
    )
    .await;
    let blend = px(&seen, 960, 540);
    assert!(
        blend[0] > 0 && blend[2] > 0,
        "precondition: a red/blue blend, got {blend:?}"
    );
    assert_continuous(&seen, &new0, "a wipe landing mid-mix");
    assert_px(
        &new_later,
        VIEW_W - 5,
        540,
        GREEN,
        "the leftward wipe reveals from the right",
    );
    let left = px(&new_later, 5, 540);
    assert!(
        dist(left, blend) <= MAX_DIST,
        "the frozen mix stays where the edge has not reached: {left:?} vs {blend:?}"
    );
}

#[tokio::test]
async fn a_cut_mid_wipe_snaps() {
    let (_seen, new0, _later, _s1, _s2) = interrupt(
        serde_json::json!({ "transition": "wipe", "durationFrames": 20 }),
        serde_json::json!({ "transition": "cut" }),
        10,
    )
    .await;
    for (x, y) in samples() {
        assert_px(&new0, x, y, GREEN, "a cut is supposed to jump");
    }
}
