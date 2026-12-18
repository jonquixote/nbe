//! SPEC §7.9 (v0.4.43 row 2; build order C2): the sting, §7.9's "alpha
//! overlay + audio with a defined cut point".
//!
//! A sting's clip plays full frame over the View from the take's boundary
//! `S`, above the transition and below the overlays; the View cuts to the
//! incoming item at the sting's cut point `S + cut` (half the sting's length
//! when the take names none), which is where that item goes on air. The
//! sting's audio starts on its first frame; the incoming item's on the cut.
//! A sting is a one-shot: a later take leaves it playing.
//!
//! The fixture `sting_alpha.mov` is ProRes 4444, 64x36, 30 frames at 30 fps:
//! its left half transparent, its right half opaque, magenta for its first 15
//! frames and yellow for its last 15, with an 880 Hz tone. Scaled to the View,
//! x < 960 shows what is under it; the colour at x >= 960 says which of the
//! clip's own frames is drawn.

use nbe_engine::directive::DirectiveHandler;
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{DirectiveFrame, DirectiveKind, EngineFrame, ItemEvent, PROTOCOL_VERSION};
use std::sync::Arc;
use std::time::Duration;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const MAGENTA: [u8; 4] = [255, 0, 255, 255];
const YELLOW: [u8; 4] = [255, 255, 0, 255];
/// 8-bit rounding, and the clip's trip through 4:4:4 YUV.
const MAX_DIST: u8 = 8;
/// Well inside the sting's transparent half, and its opaque half.
const UNDER: (u32, u32) = (400, VIEW_H / 2);
const OVER: (u32, u32) = (1500, VIEW_H / 2);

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

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/media")
        .join(name)
}

/// Three solid scenes, red (A1), blue (A2), green (A3); a timed item (T1,
/// red); the sting clip; a looping clip and an image, which are not stings.
fn make_package(dir: &std::path::Path) {
    make_package_at(dir, 30)
}

/// `make_package` at house rate `rate`.
fn make_package_at(dir: &std::path::Path, rate: u32) {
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
    std::fs::copy(fixture("sting_alpha.mov"), dir.join("media/sting.mov")).unwrap();
    std::fs::copy(fixture("loop_10.mp4"), dir.join("media/loop.mp4")).unwrap();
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
                "video": {"width":1920,"height":1080,"frameRate":rate,"colorSpace":"rec709"},
                "audio": {"sampleRate":48000,"loudnessTargetLufs":-16,"truePeakDbtp":-1.5},
                "fallbackAssetId": "slate"
            },
            "qualityProfile": "potato",
            "assets": [
                { "id": "slate", "kind": "image", "source": "media/slate.png" },
                { "id": "STING", "kind": "alphaVideo", "source": "media/sting.mov" },
                { "id": "LOOP", "kind": "video", "source": "media/loop.mp4",
                  "loop": { "periodFrames": 10, "seamless": true } }
            ],
            "scenes": [scene("SCN_RED", "#ff0000"), scene("SCN_BLUE", "#0000ff"), scene("SCN_GREEN", "#00ff00")],
            "rundown": { "id": "R", "items": [
                { "id": "A1", "kind": "sceneRef", "sceneRef": "SCN_RED" },
                { "id": "A2", "kind": "sceneRef", "sceneRef": "SCN_BLUE" },
                { "id": "A3", "kind": "sceneRef", "sceneRef": "SCN_GREEN" },
                { "id": "T1", "kind": "sceneRef", "sceneRef": "SCN_RED" }
            ]},
            "control": { "bindings": [] }
        })
        .to_string(),
    )
    .unwrap();
}

async fn loaded(dir: &std::path::Path) -> (Arc<EngineState>, DirectiveHandler, Arc<OutgoingQueue>) {
    loaded_at(dir, 30).await
}

/// `loaded` at house rate `rate`.
async fn loaded_at(
    dir: &std::path::Path,
    rate: u32,
) -> (Arc<EngineState>, DirectiveHandler, Arc<OutgoingQueue>) {
    let state = Arc::new(EngineState::new(rate));
    let outgoing = Arc::new(OutgoingQueue::default());
    let handler = DirectiveHandler::new(state.clone(), outgoing.clone());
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
    (state, handler, outgoing)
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
        .map_err(|e| e.to_string())
}

fn transition(state: &Arc<EngineState>) -> nbe_engine::scene::Transition {
    state
        .transition
        .lock()
        .unwrap()
        .clone()
        .expect("the take arms a transition")
}

fn px(bytes: &[u8], (x, y): (u32, u32)) -> [u8; 4] {
    let i = ((y * VIEW_W + x) * 4) as usize;
    [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]
}

#[track_caller]
fn assert_px(bytes: &[u8], at: (u32, u32), want: [u8; 4], what: &str) {
    let got = px(bytes, at);
    let dist = (0..3).map(|i| got[i].abs_diff(want[i])).max().unwrap_or(0);
    assert!(
        dist <= MAX_DIST,
        "{what}: pixel {at:?} is {got:?}, want {want:?}"
    );
}

async fn frame(render: &mut RenderLoop, f: u64) -> Vec<u8> {
    render.render_frame(f, None);
    render.readback_view().await
}

#[tokio::test]
async fn a_sting_plays_over_the_view_and_cuts_under_itself_at_its_cut_point() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, _) = loaded(dir.path()).await;
    let mut render = RenderLoop::new(state.clone()).await.unwrap();
    // A show well under way: the sting's first frame is far from the clock's
    // zero, so a clip drawn on the show's clock rather than its own shows.
    state
        .clock
        .lock()
        .unwrap()
        .start_at(100, std::time::Instant::now());
    take(
        &handler,
        2,
        "A2",
        serde_json::json!({ "transition": "sting", "stingAssetId": "STING", "cutPointFrame": 10 }),
    )
    .await
    .unwrap();
    let sting = state
        .sting
        .lock()
        .unwrap()
        .clone()
        .expect("the sting plays");
    let s = sting.start_frame;
    assert!(
        s >= 100,
        "precondition: the take lands at the show's frame, {s}"
    );
    let t = transition(&state);
    assert_eq!(t.kind, nbe_engine::scene::TransitionKind::Sting);
    assert_eq!(t.start_frame, s + 10, "the View cuts at the cut point");
    assert_eq!(
        state
            .view_item_start_frame
            .load(std::sync::atomic::Ordering::SeqCst),
        s + 10,
        "the incoming item goes on air at the cut point"
    );

    let f = frame(&mut render, s).await;
    assert_px(
        &f,
        UNDER,
        RED,
        "the sting's first frame: the outgoing item under its clear half",
    );
    assert_px(
        &f,
        OVER,
        MAGENTA,
        "the sting's first frame: its opaque half",
    );
    let f = frame(&mut render, s + 9).await;
    assert_px(&f, UNDER, RED, "the frame before the cut");
    assert_px(&f, OVER, MAGENTA, "the sting over it");
    let f = frame(&mut render, s + 10).await;
    assert_px(
        &f,
        UNDER,
        BLUE,
        "the cut: the incoming item under the sting",
    );
    assert_px(
        &f,
        OVER,
        MAGENTA,
        "the sting still over it, its own frame 10",
    );
    let f = frame(&mut render, s + 15).await;
    assert_px(
        &f,
        OVER,
        YELLOW,
        "the sting's own frame 15: on its own clock",
    );
    let f = frame(&mut render, s + 29).await;
    assert_px(&f, UNDER, BLUE, "the sting's last frame");
    assert_px(&f, OVER, YELLOW, "the sting's last frame, opaque");
    let f = frame(&mut render, s + 30).await;
    assert_px(&f, UNDER, BLUE, "the sting over: the incoming item");
    assert_px(&f, OVER, BLUE, "the sting over: it holds no last frame");
}

#[tokio::test]
async fn a_cut_point_past_the_stings_end_cuts_on_its_last_frame() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, _) = loaded(dir.path()).await;
    take(
        &handler,
        3,
        "A3",
        serde_json::json!({ "transition": "sting", "stingAssetId": "STING", "cutPointFrame": 99 }),
    )
    .await
    .unwrap();
    let s = state.sting.lock().unwrap().clone().unwrap().start_frame;
    assert_eq!(
        transition(&state).start_frame,
        s + 29,
        "past its end: on its last frame"
    );
}

#[tokio::test]
async fn a_sting_with_no_clip_a_clip_that_is_not_plain_or_no_cut_point_is_refused_and_nothing_changes(
) {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, _) = loaded(dir.path()).await;
    state.audio_commands.lock().unwrap().clear();
    for (sv, payload) in [
        (
            2,
            serde_json::json!({ "transition": "sting", "cutPointFrame": 10 }),
        ),
        (
            6,
            serde_json::json!({ "transition": "sting", "stingAssetId": "STING" }),
        ),
        (
            3,
            serde_json::json!({ "transition": "sting", "stingAssetId": "slate", "cutPointFrame": 10 }),
        ),
        (
            4,
            serde_json::json!({ "transition": "sting", "stingAssetId": "LOOP", "cutPointFrame": 10 }),
        ),
        (
            5,
            serde_json::json!({ "transition": "sting", "stingAssetId": "NOPE", "cutPointFrame": 10 }),
        ),
    ] {
        let r = take(&handler, sv, "A2", payload.clone()).await;
        assert!(r.is_err(), "{payload}: {r:?}");
        assert_eq!(
            state.view_item.lock().unwrap().as_deref(),
            Some("A1"),
            "{payload}"
        );
        assert!(state.transition.lock().unwrap().is_none(), "{payload}");
        assert!(state.sting.lock().unwrap().is_none(), "{payload}");
    }
    assert!(state.audio_commands.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_stings_audio_starts_on_its_first_frame_and_the_items_on_the_cut() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, _) = loaded(dir.path()).await;
    state.audio_commands.lock().unwrap().clear();
    take(
        &handler,
        2,
        "A2",
        serde_json::json!({ "transition": "sting", "stingAssetId": "STING", "cutPointFrame": 10 }),
    )
    .await
    .unwrap();
    let s = state.sting.lock().unwrap().clone().unwrap().start_frame;
    assert!(
        state.audio_assets.lock().unwrap().contains_key("STING"),
        "the sting's audio is resident from load (SPEC §8.4)"
    );
    let cmds = state.audio_commands.lock().unwrap().clone();
    use nbe_engine::audio_control::AudioCommand;
    assert!(
        cmds.contains(&AudioCommand::StingAudio {
            asset_id: "STING".into(),
            t0: s
        }),
        "{cmds:?}"
    );
    let item_t0 = cmds.iter().find_map(|c| match c {
        AudioCommand::TakeItem { item_ref, t0, .. } if item_ref == "A2" => Some(*t0),
        _ => None,
    });
    assert_eq!(item_t0, Some(s + 10), "{cmds:?}");
}

#[tokio::test]
async fn a_take_before_the_cut_starts_from_the_displayed_item_and_leaves_the_sting_playing() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, _) = loaded(dir.path()).await;
    let mut render = RenderLoop::new(state.clone()).await.unwrap();
    take(
        &handler,
        2,
        "A2",
        serde_json::json!({ "transition": "sting", "stingAssetId": "STING", "cutPointFrame": 10 }),
    )
    .await
    .unwrap();
    let sting = state.sting.lock().unwrap().clone().unwrap();
    // A mix to A3 lands before the sting's cut: A2 never aired.
    take(
        &handler,
        3,
        "A3",
        serde_json::json!({ "transition": "mix", "durationFrames": 20 }),
    )
    .await
    .unwrap();
    let t = transition(&state);
    assert!(
        t.start_frame < sting.start_frame + 10,
        "precondition: the take lands before the cut"
    );
    assert_eq!(
        t.from_item.as_deref(),
        Some("A1"),
        "from what is displayed, not from A2"
    );
    assert_eq!(
        state.sting.lock().unwrap().clone(),
        Some(sting.clone()),
        "the sting plays on"
    );
    let f = frame(&mut render, t.start_frame).await;
    assert_px(&f, UNDER, RED, "the mix's first frame: A1, as displayed");
    assert_px(&f, OVER, MAGENTA, "the sting over it");
    let f = frame(&mut render, t.start_frame + 20).await;
    // The sting's own frame 20 or so: yellow.
    assert_px(&f, UNDER, GREEN, "the mix complete");
    assert_px(&f, OVER, YELLOW, "the sting still over it");
}

#[tokio::test]
async fn a_timed_items_duration_counts_from_the_cut() {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let (state, handler, outgoing) = loaded(dir.path()).await;
    state.clock.lock().unwrap().start();
    outgoing.drain();
    // A 3-frame item behind a 15-frame cut point: its end at 18 frames, 600 ms.
    take(
        &handler,
        2,
        "T1",
        serde_json::json!({ "transition": "sting", "stingAssetId": "STING", "cutPointFrame": 15, "itemDurationFrames": 3 }),
    )
    .await
    .unwrap();
    let ends = |frames: &[EngineFrame]| {
        frames
            .iter()
            .filter(|f| matches!(f, EngineFrame::ItemEvent { event: ItemEvent::End, item_ref, .. } if item_ref == "T1"))
            .count()
    };
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert_eq!(
        ends(&outgoing.drain()),
        0,
        "not at its 3 frames from the take (100 ms)"
    );
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert_eq!(
        ends(&outgoing.drain()),
        1,
        "at its 3 frames from the cut (600 ms)"
    );
}

/// The sting's voice (`AudioGraph::trigger_at`): silent until its first
/// frame and sounding from that sample on; asked late, it starts where it
/// would be by now, in step with its picture.
#[test]
fn a_voice_asked_to_start_at_a_frame_starts_on_it_and_late_keeps_step() {
    use nbe_engine::audio::{AudioGraph, CHANNELS};
    const N: usize = 48_000;
    // A rising buffer: its value says where in it a sample came from.
    let value = |n: usize| 0.1 + 0.4 * n as f32 / N as f32;
    let buf: Arc<Vec<f32>> = Arc::new(
        (0..N)
            .flat_map(|n| std::iter::repeat_n(value(n), CHANNELS))
            .collect(),
    );

    // On time: frame 1 at 30 fps is master sample 1600.
    let mut g = AudioGraph::new(30);
    let lat = g.latency_frames();
    g.trigger_at("sting", buf.clone(), 0.0, Some(1));
    let mut out = vec![0.0f32; 4800 * CHANNELS];
    g.render_at(&mut out, 0);
    let first = out
        .chunks(CHANNELS)
        .position(|f| f[0] != 0.0)
        .expect("the voice sounds");
    assert_eq!(
        first,
        1600 + lat,
        "its first sample on frame 1's first sample (after the limiter's {lat})"
    );

    // On time, rendered in 400-sample blocks as a device renders it: the
    // blocks before its start are silent for it, and from its start it is
    // the very voice a trigger at sample 1600 itself plays, sample for sample.
    let mut a = AudioGraph::new(30);
    a.trigger_at("sting", buf.clone(), 0.0, Some(1));
    let mut b = AudioGraph::new(30);
    let (mut out_a, mut out_b) = (Vec::new(), Vec::new());
    let mut block = vec![0.0f32; 400 * CHANNELS];
    for i in 0..12i64 {
        if i == 4 {
            b.trigger("sting", buf.clone(), 0.0);
        }
        a.render_at(&mut block, i * 400);
        out_a.extend_from_slice(&block);
        b.render_at(&mut block, i * 400);
        out_b.extend_from_slice(&block);
    }
    assert!(
        out_b.iter().any(|x| *x != 0.0),
        "the reference voice sounds"
    );
    assert_eq!(
        out_a, out_b,
        "block by block, the voice asked for frame 1 is the voice started at sample 1600"
    );

    // Late: asked for frame 0, rendered from sample 3200 on. Against a voice
    // started there, it reads 3200 samples further into the buffer.
    let mut late = AudioGraph::new(30);
    late.trigger_at("sting", buf.clone(), 0.0, Some(0));
    let mut now = AudioGraph::new(30);
    now.trigger("sting", buf.clone(), 0.0);
    let (mut a, mut b) = (vec![0.0f32; 4800 * CHANNELS], vec![0.0f32; 4800 * CHANNELS]);
    late.render_at(&mut a, 3200);
    now.render_at(&mut b, 3200);
    let k = lat + 2000; // past the 5 ms ramp-in
    let want = value(3200 + k - lat) / value(k - lat);
    let got = a[k * CHANNELS] / b[k * CHANNELS];
    assert!(
        (got - want).abs() < 0.01,
        "late by 3200 samples, it is {got} of the fresh voice, want {want}"
    );
}

/// The sting's length counts in house frames: a 30-frame clip at 30 fps runs
/// 60 frames of a 60 fps show, so a cut point past its end cuts on frame 59.
#[tokio::test]
async fn at_a_house_rate_of_60_a_30_frame_sting_runs_60_frames() {
    let dir = tempfile::tempdir().unwrap();
    make_package_at(dir.path(), 60);
    let (state, handler, _) = loaded_at(dir.path(), 60).await;
    let mut render = RenderLoop::new(state.clone()).await.unwrap();
    take(
        &handler,
        2,
        "A2",
        serde_json::json!({ "transition": "sting", "stingAssetId": "STING", "cutPointFrame": 99 }),
    )
    .await
    .unwrap();
    let s = state.sting.lock().unwrap().clone().unwrap().start_frame;
    assert_eq!(
        transition(&state).start_frame,
        s + 59,
        "60 house frames: past its end, on frame 59"
    );
    let f = frame(&mut render, s + 59).await;
    assert_px(&f, OVER, YELLOW, "the sting's last house frame");
    let f = frame(&mut render, s + 60).await;
    assert_px(&f, OVER, BLUE, "the sting over after 60 house frames");
}

/// A load, a stop and a resync each end a sting: each replaces the View
/// wholesale, and a sting is part of it.
#[tokio::test]
async fn a_load_a_stop_and_a_resync_each_end_the_sting() {
    for (command, payload) in [
        ("show.load", serde_json::Value::Null),
        ("show.stop", serde_json::json!({})),
        (
            nbe_protocol::command::RESYNC,
            serde_json::json!({
                "showState": "RUNNING", "viewItem": "A2", "viewItemStartFrame": 0,
                "previewItem": null, "visibleOverlays": [], "fallbackActive": false
            }),
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        make_package(dir.path());
        let (state, handler, _) = loaded(dir.path()).await;
        take(&handler, 2, "A2", serde_json::json!({ "transition": "sting", "stingAssetId": "STING", "cutPointFrame": 10 }))
            .await
            .unwrap();
        assert!(
            state.sting.lock().unwrap().is_some(),
            "{command}: precondition, the sting plays"
        );
        let payload = if payload.is_null() {
            serde_json::json!({ "packagePath": dir.path().to_string_lossy() })
        } else {
            payload
        };
        handler
            .apply(&directive(command, 3, serde_json::json!({}), payload))
            .await
            .unwrap_or_else(|e| panic!("{command}: {e}"));
        assert!(
            state.sting.lock().unwrap().is_none(),
            "{command} ends the sting"
        );
    }
}

/// `StingAudio` reaches the graph with its start frame (`audio_control::apply`):
/// the voice is silent until the sting's first frame, not from the moment the
/// command lands.
#[test]
fn the_sting_audio_command_starts_its_voice_on_the_stings_first_frame() {
    use nbe_engine::audio::{AudioGraph, CHANNELS};
    use nbe_engine::audio_control::{apply, AudioCommand};
    let buf: Arc<Vec<f32>> = Arc::new(vec![0.25; 48_000 * CHANNELS]);
    let library = std::collections::BTreeMap::from([("STING".to_string(), buf)]);
    let mut g = AudioGraph::new(30);
    let lat = g.latency_frames();
    apply(
        &mut g,
        vec![AudioCommand::StingAudio {
            asset_id: "STING".into(),
            t0: 2,
        }],
        &library,
    );
    let mut out = vec![0.0f32; 4800 * CHANNELS];
    g.render_at(&mut out, 0);
    let first = out
        .chunks(CHANNELS)
        .position(|f| f[0] != 0.0)
        .expect("the sting sounds");
    assert_eq!(
        first,
        3200 + lat,
        "on frame 2's first sample (after the limiter's {lat})"
    );
}
