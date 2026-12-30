//! SPEC v0.4.46 row 20 (sheet 1 C3, "slide/swipe" and "fade-to-colour"):
//! the slide, the swipe and the dip.
//!
//! A slide brings the incoming scene in from the edge behind the take's
//! direction and pushes the outgoing scene out ahead of it, the two joined
//! at the edge. A swipe brings the incoming scene in the same way over the
//! outgoing scene, which stays where it is. Both travel on the take's easing
//! (easeInOut when it names none). A dip takes the outgoing scene to the
//! take's colour (black when it names none) over the first half and brings
//! the incoming scene up from it over the second. Each is timed as a mix is:
//! the T-bar's hand holds it, its audio crossfades over its length, and a
//! take landing on it snaps it done.
//!
//! Path: DirectiveHandler (view.take) → state.transition →
//! RenderLoop::scene_for (`scene::slide_offsets`, `scene::dip_alphas`) →
//! the composite.

use nbe_engine::directive::DirectiveHandler;
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::scene::{Hand, TransitionKind, WipeDirection};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
use std::sync::Arc;
use std::time::{Duration, Instant};

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const YELLOW: [u8; 4] = [255, 255, 0, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
/// 8-bit rounding, and a blend's rounding.
const MAX_DIST: u8 = 4;
/// The middle row, through both marks.
const MID: u32 = VIEW_H / 2;
/// A row clear of both marks.
const TOP: u32 = 100;
/// A column clear of both marks.
const LEFT: u32 = 200;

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

/// A1: red, a white mark at x 0.5..0.6. A2: blue, a yellow mark at x
/// 0.8..0.9. A3: red alone. Each mark spans y 0.4..0.6, so the middle row
/// crosses both and the row `TOP` neither.
fn make_package(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    png(dir, "slate.png", [10, 20, 30, 255]);
    png(dir, "white.png", WHITE);
    png(dir, "yellow.png", YELLOW);
    let scene = |id: &str, color: &str, mark: Option<(&str, &str, f32)>| {
        let mut elements = vec![serde_json::json!(
            { "id": "bg", "kind": "graphic", "z": 1, "templateId": "t", "fields": { "color": color } }
        )];
        if let Some((mid, asset, x)) = mark {
            elements.push(serde_json::json!(
                { "id": mid, "kind": "clip", "z": 2, "assetId": asset,
                  "transform": { "x": x, "y": 0.4, "w": 0.1, "h": 0.2 } }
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
                { "id": "white", "kind": "image", "source": "media/white.png" },
                { "id": "yellow", "kind": "image", "source": "media/yellow.png" }
            ],
            "scenes": [
                scene("SCN_1", "#ff0000", Some(("mark1", "white", 0.5))),
                scene("SCN_2", "#0000ff", Some(("mark2", "yellow", 0.8))),
                scene("SCN_3", "#ff0000", None)
            ],
            "rundown": { "id": "R", "items": [
                { "id": "A1", "kind": "sceneRef", "sceneRef": "SCN_1" },
                { "id": "A2", "kind": "sceneRef", "sceneRef": "SCN_2" },
                { "id": "A3", "kind": "sceneRef", "sceneRef": "SCN_3" }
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

/// From A1 on the View, a take of A2.
async fn from_a1(
    state: &Arc<EngineState>,
    handler: &DirectiveHandler,
    sv: u64,
    payload: serde_json::Value,
) -> u64 {
    *state.transition.lock().unwrap() = None;
    *state.view_item.lock().unwrap() = Some("A1".into());
    take(handler, sv, "A2", payload).await;
    transition(state).start_frame
}

#[tokio::test]
async fn a_slide_brings_the_incoming_scene_in_and_pushes_the_outgoing_out_joined_at_the_edge() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, mut render) = loaded_engine(dir.path()).await;
    let s = from_a1(
        &state,
        &handler,
        2,
        serde_json::json!({ "transition": "slide", "durationFrames": 20, "easing": "linear" }),
    )
    .await;
    let t = transition(&state);
    assert_eq!(t.kind, TransitionKind::Slide);
    assert_eq!(
        t.direction,
        WipeDirection::Right,
        "no direction named: rightward"
    );

    let f = frame(&mut render, s).await;
    assert_px(
        &f,
        0,
        MID,
        RED,
        "the slide's first frame: the outgoing scene, where it stood",
    );
    assert_px(&f, 960, MID, WHITE, "its mark where it stood");

    // A quarter in (linear): the edge at x = 480. The incoming scene has a
    // quarter of the frame, its mark (0.8..0.9) three quarters back at
    // 0.05..0.15; the outgoing scene has gone a quarter right, its mark
    // (0.5..0.6) now at 0.75..0.85.
    let f = frame(&mut render, s + 5).await;
    assert_px(&f, 95, MID, BLUE, "the incoming scene, left of its mark");
    assert_px(&f, 96, MID, YELLOW, "the incoming mark, carried in");
    assert_px(&f, 287, MID, YELLOW, "the incoming mark's last column");
    assert_px(&f, 288, MID, BLUE, "past it");
    assert_px(&f, 479, MID, BLUE, "the last column the edge has passed");
    assert_px(
        &f,
        480,
        MID,
        RED,
        "the first it has not: the outgoing scene, pushed",
    );
    assert_px(
        &f,
        960,
        MID,
        RED,
        "the outgoing mark is no longer where it stood",
    );
    assert_px(&f, 1439, MID, RED, "left of the outgoing mark");
    assert_px(&f, 1440, MID, WHITE, "the outgoing mark, a quarter on");
    assert_px(&f, 1631, MID, WHITE, "its last column");
    assert_px(&f, 1632, MID, RED, "past it");

    // Complete: the incoming scene, where it stands.
    let f = frame(&mut render, s + 20).await;
    assert_px(&f, 100, MID, BLUE, "the slide complete");
    assert_px(&f, 1600, MID, YELLOW, "the incoming mark where it stands");
    assert_px(&f, 960, MID, BLUE, "nothing of the outgoing scene");
}

#[tokio::test]
async fn a_swipe_brings_the_incoming_scene_in_over_the_outgoing_which_stays_still() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, mut render) = loaded_engine(dir.path()).await;
    let s = from_a1(
        &state,
        &handler,
        2,
        serde_json::json!({ "transition": "swipe", "durationFrames": 20, "easing": "linear" }),
    )
    .await;
    assert_eq!(transition(&state).kind, TransitionKind::Swipe);
    let f = frame(&mut render, s + 5).await;
    assert_px(
        &f,
        96,
        MID,
        YELLOW,
        "the incoming mark, carried in as a slide's is",
    );
    assert_px(&f, 479, MID, BLUE, "the incoming scene up to the edge");
    assert_px(&f, 480, MID, RED, "the outgoing scene past it");
    assert_px(&f, 960, MID, WHITE, "the outgoing mark has not moved");
    assert_px(&f, 1151, MID, WHITE, "its last column, where it stood");
    assert_px(&f, 1440, MID, RED, "nothing pushed");
    // Past the outgoing mark's place: the incoming scene covers it.
    let f = frame(&mut render, s + 15).await;
    assert_px(
        &f,
        960,
        MID,
        BLUE,
        "three quarters in: the still mark covered",
    );
    assert_px(&f, 1439, MID, BLUE, "up to the edge at 1440");
    assert_px(&f, 1440, MID, RED, "the outgoing scene beyond it, unmoved");
}

/// A pixel, `(x, y)`.
type Px = (u32, u32);

#[tokio::test]
async fn each_direction_slides_from_its_own_edge_on_the_default_easing() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, mut render) = loaded_engine(dir.path()).await;
    // Halfway in time is halfway on easeInOut: (just inside, just outside).
    let cases: [(&str, Px, Px); 4] = [
        ("right", (959, TOP), (960, TOP)),
        ("left", (960, TOP), (959, TOP)),
        ("down", (LEFT, 539), (LEFT, 540)),
        ("up", (LEFT, 540), (LEFT, 539)),
    ];
    for (i, (direction, inside, outside)) in cases.into_iter().enumerate() {
        let s = from_a1(
            &state,
            &handler,
            2 + i as u64,
            serde_json::json!({ "transition": "slide", "durationFrames": 20, "direction": direction }),
        )
        .await;
        let f = frame(&mut render, s + 10).await;
        assert_px(
            &f,
            inside.0,
            inside.1,
            BLUE,
            &format!("{direction}: the incoming half"),
        );
        assert_px(
            &f,
            outside.0,
            outside.1,
            RED,
            &format!("{direction}: the outgoing half"),
        );
    }
    // A quarter of the time on easeInOut is 5/32 of the way: the edge at
    // x = 300, behind linear's 480.
    let s = from_a1(
        &state,
        &handler,
        10,
        serde_json::json!({ "transition": "slide", "durationFrames": 20 }),
    )
    .await;
    assert_eq!(
        transition(&state).easing,
        nbe_engine::scene::MoveEasing::EaseInOut
    );
    let f = frame(&mut render, s + 5).await;
    assert_px(&f, 299, TOP, BLUE, "eased: the edge at 300");
    assert_px(&f, 300, TOP, RED, "not yet at linear's 480");
}

#[tokio::test]
async fn a_dip_takes_the_outgoing_scene_to_black_then_brings_the_incoming_up_from_it() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, mut render) = loaded_engine(dir.path()).await;
    let s = from_a1(
        &state,
        &handler,
        2,
        serde_json::json!({ "transition": "dip", "durationFrames": 20 }),
    )
    .await;
    let t = transition(&state);
    assert_eq!(
        (t.kind, t.color),
        (TransitionKind::Dip, nbe_engine::scene::DIP_BLACK)
    );
    let f = frame(&mut render, s).await;
    assert_px(
        &f,
        TOP,
        TOP,
        RED,
        "the dip's first frame: the outgoing scene",
    );
    let f = frame(&mut render, s + 5).await;
    assert_px(
        &f,
        TOP,
        TOP,
        [127, 0, 0, 255],
        "a quarter in: half way to black",
    );
    let f = frame(&mut render, s + 10).await;
    assert_px(&f, TOP, TOP, BLACK, "the middle: the colour alone");
    assert_px(&f, 960, MID, BLACK, "nothing of the outgoing mark");
    assert_px(&f, 1600, MID, BLACK, "nothing of the incoming mark");
    let f = frame(&mut render, s + 15).await;
    assert_px(
        &f,
        TOP,
        TOP,
        [0, 0, 127, 255],
        "three quarters: the incoming half up",
    );
    assert_px(
        &f,
        960,
        MID,
        [0, 0, 127, 255],
        "the outgoing mark stays gone",
    );
    let f = frame(&mut render, s + 20).await;
    assert_px(&f, TOP, TOP, BLUE, "complete: the incoming scene");
    assert_px(&f, 1600, MID, YELLOW, "with its mark");
}

#[tokio::test]
async fn a_dip_goes_through_the_colour_it_names_and_a_colour_it_cannot_read_is_refused_with_the_view_untouched(
) {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, mut render) = loaded_engine(dir.path()).await;
    let s = from_a1(
        &state,
        &handler,
        2,
        serde_json::json!({ "transition": "dip", "durationFrames": 20, "color": "#ffffff" }),
    )
    .await;
    let f = frame(&mut render, s + 10).await;
    assert_px(&f, TOP, TOP, WHITE, "the middle: white");

    *state.view_item.lock().unwrap() = Some("A1".into());
    *state.transition.lock().unwrap() = None;
    let refused = handler
        .apply(&directive(
            "view.take",
            3,
            serde_json::json!({ "itemRef": "A3" }),
            serde_json::json!({ "transition": "dip", "color": "white" }),
        ))
        .await;
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(
        state.view_item.lock().unwrap().as_deref(),
        Some("A1"),
        "the View is untouched"
    );
    assert!(state.transition.lock().unwrap().is_none());
}

#[tokio::test]
async fn the_hand_holds_a_slide_a_swipe_or_a_dip_where_it_is() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, mut render) = loaded_engine(dir.path()).await;
    for (i, kind) in ["slide", "swipe", "dip"].into_iter().enumerate() {
        let s = from_a1(
            &state,
            &handler,
            2 + i as u64,
            serde_json::json!({ "transition": kind, "durationFrames": 20, "handPosition": 0.5 }),
        )
        .await;
        assert_eq!(transition(&state).hand, Some(Hand::At(0.5)), "{kind}");
        // Far past its length: where the hand is.
        let f = frame(&mut render, s + 200).await;
        match kind {
            "dip" => assert_px(&f, TOP, TOP, BLACK, "a dip held halfway: the colour"),
            _ => {
                assert_px(
                    &f,
                    959,
                    TOP,
                    BLUE,
                    &format!("{kind} held halfway: the incoming half"),
                );
                assert_px(
                    &f,
                    960,
                    TOP,
                    RED,
                    &format!("{kind} held halfway: the outgoing half"),
                );
            }
        }
    }
}

#[tokio::test]
async fn a_slide_a_swipe_and_a_dip_crossfade_the_audio_over_their_length_as_a_mix_does() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, _render) = loaded_engine(dir.path()).await;
    for (i, kind) in ["slide", "swipe", "dip"].into_iter().enumerate() {
        *state.view_item.lock().unwrap() = Some("A1".into());
        state.audio_commands.lock().unwrap().clear();
        take(
            &handler,
            2 + i as u64,
            "A2",
            serde_json::json!({ "transition": kind, "durationFrames": 24 }),
        )
        .await;
        let cmds = state.audio_commands.lock().unwrap();
        let crossfade = cmds.iter().find_map(|c| match c {
            nbe_engine::audio_control::AudioCommand::TakeItem {
                crossfade_frames, ..
            } => Some(*crossfade_frames),
            _ => None,
        });
        assert_eq!(crossfade, Some(24), "{kind}: {cmds:?}");
    }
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
async fn a_take_landing_on_a_slide_a_swipe_or_a_dip_snaps_it_done_and_one_landing_on_a_mix_snaps_the_mix(
) {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, _render) = loaded_engine(dir.path()).await;
    state.clock.lock().unwrap().start();
    let mut sv = 2;
    for kind in ["slide", "swipe", "dip"] {
        *state.transition.lock().unwrap() = None;
        *state.view_item.lock().unwrap() = Some("A1".into());
        take(
            &handler,
            sv,
            "A2",
            serde_json::json!({ "transition": kind, "durationFrames": 600 }),
        )
        .await;
        sv += 1;
        let s1 = transition(&state).start_frame;
        wait_master_at_least(&state, s1 + 3);
        take(
            &handler,
            sv,
            "A3",
            serde_json::json!({ "transition": "mix", "durationFrames": 20 }),
        )
        .await;
        sv += 1;
        let t = transition(&state);
        assert_eq!(t.kind, TransitionKind::Mix);
        assert_eq!(
            t.from_item.as_deref(),
            Some("A2"),
            "{kind}: the mix from its scene, whole"
        );
        assert!(t.underlay.is_none(), "{kind}: snapped done, not frozen");
    }
    // The other way: a slide landing mid-mix snaps the mix.
    *state.transition.lock().unwrap() = None;
    *state.view_item.lock().unwrap() = Some("A1".into());
    take(
        &handler,
        sv,
        "A2",
        serde_json::json!({ "transition": "mix", "durationFrames": 600 }),
    )
    .await;
    let s1 = transition(&state).start_frame;
    wait_master_at_least(&state, s1 + 3);
    take(
        &handler,
        sv + 1,
        "A3",
        serde_json::json!({ "transition": "slide", "durationFrames": 20 }),
    )
    .await;
    let t = transition(&state);
    assert_eq!(t.kind, TransitionKind::Slide);
    assert_eq!(t.from_item.as_deref(), Some("A2"));
    assert!(
        t.underlay.is_none(),
        "a slide does not carry a mix's frozen layers"
    );
}
