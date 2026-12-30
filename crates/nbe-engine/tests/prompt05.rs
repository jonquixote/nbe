//! Prompt 05 — video decode in the render node.
//!
//! Each test names the production path it covers, and fails when that path is
//! removed (Standards §2a). No-hardware policy: if VideoToolbox or a wgpu
//! adapter is unavailable these tests FAIL, naming what was missing — they
//! never skip.

use nbe_engine::decode::{cadence_holds, cadence_pattern, clip_source_index, loop_source_index};
use nbe_engine::directive::DirectiveHandler;
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_engine::video::{load_video_asset, SessionPool};
use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn media(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/media")
        .join(name)
}

/// The budget the engine actually plans against (SPEC §12.4's table).
///
/// This helper held its own 1024/4096 — the same Prompt 05 placeholder the
/// load site held — so these tests were exercising a budget no package would
/// ever get. They now run against what production uses.
fn budget() -> nbe_engine::loop_cache::CacheBudget {
    nbe_engine::loop_cache::CacheBudget::from_manifest(None)
}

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

/// A package with one video-backed scene, built around a generated fixture.
fn write_video_package(dir: &Path, clip: &str, loop_period: Option<u32>) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    std::fs::copy(media(clip), dir.join("media/clip.mp4")).unwrap();
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        8,
        8,
        image::Rgba([9, 9, 9, 255]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
    .unwrap();
    std::fs::write(dir.join("media/slate.png"), &png).unwrap();

    let mut clip_asset = serde_json::json!({
        "id": "clip", "kind": "video", "source": "media/clip.mp4", "format": "h264"
    });
    if let Some(p) = loop_period {
        clip_asset["loop"] = serde_json::json!({ "periodFrames": p, "seamless": true });
    }
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::json!({
            "manifestVersion": "0.3",
            "network": { "id": "nbe", "name": "T" },
            "show": {
                "id": "s", "title": "T",
                "video": { "width": 640, "height": 360, "frameRate": 30, "colorSpace": "rec709" },
                "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16.0, "truePeakDbtp": -1.5 },
                "fallbackAssetId": "slate"
            },
            "assets": [
                { "id": "slate", "kind": "image", "source": "media/slate.png", "format": "png" },
                clip_asset
            ],
            "scenes": [{ "id": "SCN", "elements": [
                // A declared loop period makes this a looping element; without
                // one it is a clip that plays once.
                { "id": "main",
                  "kind": if loop_period.is_some() { "videoLoop" } else { "clip" },
                  "z": 1, "assetId": "clip" }
            ]}],
            "rundown": { "id": "R", "items": [
                { "id": "A1", "kind": "sceneRef", "sceneRef": "SCN" }
            ]},
            "control": { "bindings": [] }
        })
        .to_string(),
    )
    .unwrap();
}

async fn load(dir: &Path) -> (Arc<EngineState>, Arc<OutgoingQueue>) {
    let state = Arc::new(EngineState::new(30));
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
    (state, outgoing)
}

fn centre_px(bytes: &[u8]) -> [u8; 4] {
    let idx = (((VIEW_H / 2) * VIEW_W + VIEW_W / 2) * 4) as usize;
    [bytes[idx], bytes[idx + 1], bytes[idx + 2], bytes[idx + 3]]
}

// ---------------------------------------------------------------------------
// Step 2 — decode. Path: nbe_decode::DecodeSession + video::load_video_asset.
// ---------------------------------------------------------------------------

#[test]
fn decode_is_frame_exact_against_the_reference_clip() {
    let pool = SessionPool::new();
    let asset = load_video_asset("clip", &media("cfr_30.mp4"), &pool, budget(), None, 30)
        .expect("VideoToolbox must decode the reference clip; no skipping");
    assert_eq!(asset.frames.len(), 30, "the reference clip has 30 frames");
    assert_eq!((asset.width, asset.height), (640, 360));

    // The generator paints frames 0-9 red, 10-19 green, 20-29 blue, so a
    // frame identifies itself by its pixels.
    let sample = |i: usize| {
        let f = &asset.frames[i];
        let c = (((f.height / 2) * f.width + f.width / 2) * 4) as usize;
        [f.pixels[c], f.pixels[c + 1], f.pixels[c + 2]]
    };
    assert!(
        sample(0)[0] > 200 && sample(0)[1] < 60,
        "frame 0 is red: {:?}",
        sample(0)
    );
    assert!(
        sample(12)[1] > 200 && sample(12)[0] < 60,
        "frame 12 is green: {:?}",
        sample(12)
    );
    assert!(
        sample(25)[2] > 200 && sample(25)[0] < 60,
        "frame 25 is blue: {:?}",
        sample(25)
    );
}

#[test]
fn a_corrupt_asset_fails_loudly_rather_than_decoding_nothing() {
    let pool = SessionPool::new();
    let err = load_video_asset("clip", &media("corrupt.mp4"), &pool, budget(), None, 30)
        .expect_err("a truncated file must not decode");
    assert!(
        err.to_string().contains("no video track") || err.to_string().contains("decode"),
        "unhelpful error: {err}"
    );
}

// ---------------------------------------------------------------------------
// Step 3 — master-clock frame selection (SPEC §12.1).
// ---------------------------------------------------------------------------

#[test]
fn clip_and_loop_indices_are_pure_functions_of_the_master_clock() {
    // A clip plays once from its start frame and then runs out.
    assert_eq!(clip_source_index(100, 100, 30, 30, 30), Some(0));
    assert_eq!(clip_source_index(115, 100, 30, 30, 30), Some(15));
    assert_eq!(
        clip_source_index(130, 100, 30, 30, 30),
        None,
        "past the end"
    );
    assert_eq!(
        clip_source_index(99, 100, 30, 30, 30),
        None,
        "before the start"
    );

    // A loop wraps by modulo, with no restart and no special case at the
    // boundary (SPEC §12.1, AC-9).
    for f in 0..100u64 {
        assert_eq!(loop_source_index(f, 0, 10, 30, 30), Some(f % 10));
    }
}

#[test]
fn ten_consecutive_loop_wraps_are_frame_exact_with_no_restart() {
    let pool = SessionPool::new();
    let asset = load_video_asset("loop", &media("loop_10.mp4"), &pool, budget(), Some(10), 5)
        .expect("the loop fixture must decode");
    assert_eq!(asset.period_frames, 10);
    assert_eq!(
        asset.plan.cache_policy_selected,
        nbe_engine::loop_cache::CachePolicy::Vram,
        "a 10-frame loop is resident, not streamed"
    );

    // AC-9: ten wraps, each frame identical to the first pass.
    let first_pass: Vec<[u8; 4]> = (0..10)
        .map(|i| {
            let f = asset.frame_for(i).expect("resident frame");
            let c = (((f.height / 2) * f.width + f.width / 2) * 4) as usize;
            [
                f.pixels[c],
                f.pixels[c + 1],
                f.pixels[c + 2],
                f.pixels[c + 3],
            ]
        })
        .collect();
    for wrap in 1..10u64 {
        for i in 0..10u64 {
            let f = asset.frame_for(wrap * 10 + i).expect("wrapped frame");
            let c = (((f.height / 2) * f.width + f.width / 2) * 4) as usize;
            let px = [
                f.pixels[c],
                f.pixels[c + 1],
                f.pixels[c + 2],
                f.pixels[c + 3],
            ];
            assert_eq!(
                px, first_pass[i as usize],
                "wrap {wrap} frame {i} differs from the first pass"
            );
        }
    }
    // Distinct frames, so the comparison above is not vacuously true.
    assert!(
        first_pass
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len()
            > 5,
        "the loop fixture must have distinguishable frames: {first_pass:?}"
    );
}

// ---------------------------------------------------------------------------
// Step 3 — cadence (SPEC §18, AC-4).
// ---------------------------------------------------------------------------

#[test]
fn a_12_fps_source_holds_2_3_2_3_at_30() {
    let pattern = cadence_pattern(12, 30, 30);
    let holds = cadence_holds(&pattern);
    assert_eq!(
        holds,
        vec![3, 2, 3, 2, 3, 2, 3, 2, 3, 2, 3, 2],
        "12 fps into 30 fps must alternate 3,2 holds across one second"
    );
    assert_eq!(holds.iter().sum::<u64>(), 30, "one second of house frames");
    assert_eq!(pattern.last(), Some(&11), "12 source frames consumed");
}

#[test]
fn the_cadence_fixture_decodes_at_its_declared_rate() {
    let pool = SessionPool::new();
    let asset = load_video_asset("cad", &media("cadence_12.mp4"), &pool, budget(), None, 30)
        .expect("the cadence fixture must decode");
    assert_eq!(asset.frames.len(), 12);
    assert!(
        (asset.source_frame_rate - 12.0).abs() < 0.01,
        "source rate was {}",
        asset.source_frame_rate
    );
}

// ---------------------------------------------------------------------------
// Step 6 — the decode-session cap (SPEC §24).
// ---------------------------------------------------------------------------

#[test]
fn the_session_cap_refuses_rather_than_letting_the_platform_fail() {
    let pool = SessionPool::with_cap(1);
    let held = pool.acquire().expect("first session");
    let err = load_video_asset("clip", &media("cfr_30.mp4"), &pool, budget(), None, 30)
        .expect_err("the cap must refuse a second session");
    assert!(err.to_string().contains("cap reached"), "got: {err}");
    assert_eq!(pool.refused(), 1);
    drop(held);
    // With the slot returned, the same load succeeds.
    load_video_asset("clip", &media("cfr_30.mp4"), &pool, budget(), None, 30)
        .expect("a freed slot is reusable");
}

#[tokio::test]
async fn telemetry_reports_the_decode_session_peak() {
    let dir = tempfile::tempdir().unwrap();
    write_video_package(dir.path(), "cfr_30.mp4", None);
    let (state, _out) = load(dir.path()).await;

    let nbe_protocol::EngineFrame::EngineTelemetry { fields, .. } =
        nbe_engine::telemetry::build_tick(&state)
    else {
        panic!("expected EngineTelemetry");
    };
    assert!(
        fields.decode_sessions >= 1,
        "loading a video package must show in decodeSessions, got {}",
        fields.decode_sessions
    );
}

// ---------------------------------------------------------------------------
// The scope boundary Prompt 04 drew, now erased: video renders, and a decode
// failure is a fault rather than a silent skip.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_video_element_renders_its_frame_not_black() {
    let dir = tempfile::tempdir().unwrap();
    write_video_package(dir.path(), "cfr_30.mp4", None);
    let (state, _out) = load(dir.path()).await;
    *state.view_item.lock().unwrap() = Some("A1".into());

    let mut render = RenderLoop::new(state.clone()).await.unwrap();
    // Frame 0 of the reference clip is red.
    render.render_frame(0, None);
    let px = centre_px(&render.readback_view().await);
    assert!(
        px[0] > 200 && px[1] < 60,
        "a video element must render its decoded frame, got {px:?}"
    );

    // Frame 12 is green: the picture is a function of the master clock.
    render.render_frame(12, None);
    let px = centre_px(&render.readback_view().await);
    assert!(
        px[1] > 200 && px[0] < 60,
        "the frame shown must follow the clock, got {px:?}"
    );
}

#[tokio::test]
async fn a_12_fps_source_spans_30_house_frames_in_the_rendered_picture() {
    // AC-4, end to end, measured in PIXELS — the only signal that actually
    // depends on the cadence mapping.
    //
    // The first end-to-end attempt asserted that no `itemEvent: end` arrives
    // for a 12 fps take. It could not fail: `ItemEvent::End` is emitted only
    // from `schedule_done`, which is spawned only when the take payload
    // carries `durationFrames`, and that take carried none. Nothing on the
    // wire moves when a clip is exhausted — `viewItem` does not clear and no
    // event fires — so the picture is the observable.
    //
    // `cadence_12.mp4` is 12 frames at 12 fps; frame N is red = N*20. At a
    // 30 fps house rate it must span 30 house frames, so house frame 20 shows
    // source frame 8 (red 160). A 1:1 mapping asks for source frame 20, which
    // does not exist, drops the layer, and renders black.
    let dir = tempfile::tempdir().unwrap();
    write_video_package(dir.path(), "cadence_12.mp4", None);
    let (state, _out) = load(dir.path()).await;
    *state.view_item.lock().unwrap() = Some("A1".into());
    let mut render = RenderLoop::new(state.clone()).await.unwrap();

    render.render_frame(5, None);
    let early = centre_px(&render.readback_view().await);
    assert!(
        early[0] > 20 && early[0] < 80,
        "house frame 5 must show source frame 2 (red ~40), got {early:?}"
    );

    render.render_frame(20, None);
    let mid = centre_px(&render.readback_view().await);
    assert!(
        mid[0] > 120,
        "house frame 20 must show source frame 8 (red ~160) — a 1:1 mapping \
         would have exhausted this 12-frame clip by house frame 12 and \
         rendered black; got {mid:?}"
    );

    render.render_frame(29, None);
    let last = centre_px(&render.readback_view().await);
    assert!(
        last[0] > 180,
        "house frame 29 must still be on air, showing source frame 11 \
         (red ~220), got {last:?}"
    );
}

#[test]
fn an_items_audio_resolves_to_the_asset_its_scene_actually_shows() {
    // The P0's gate, which the P0 commit did not have: `item_audio_asset` and
    // `item_audio_map` had exactly one caller (`directive.rs`) and ZERO test
    // callers, so making the function return `None` -- reverting the fix
    // entirely -- left the whole suite green.
    //
    // Also the backplate case. The first version of the rule was "the lowest-z
    // element with an asset", which returns the BACKGROUND IMAGE for the most
    // ordinary scene shape there is, misses in the audio library, and leaves
    // the item silent: the P0 re-opened for any scene with a backdrop. Every
    // fixture in the repo was single-element, so nothing caught it.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    std::fs::copy(media("cfr_30.mp4"), dir.path().join("media/clip.mp4")).unwrap();
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        8,
        8,
        image::Rgba([9, 9, 9, 255]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
    .unwrap();
    std::fs::write(dir.path().join("media/bg.png"), &png).unwrap();

    std::fs::write(
        dir.path().join("manifest.json"),
        serde_json::json!({
            "manifestVersion": "0.3",
            "network": { "id": "nbe", "name": "T" },
            "show": {
                "id": "s", "title": "T",
                "video": { "width": 640, "height": 360, "frameRate": 30, "colorSpace": "rec709" },
                "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16.0, "truePeakDbtp": -1.5 },
                "fallbackAssetId": "bg"
            },
            "control": { "bindings": [] },
            "assets": [
                { "id": "bg", "kind": "image", "source": "media/bg.png", "format": "png" },
                { "id": "A1_clip", "kind": "video", "source": "media/clip.mp4", "format": "h264" }
            ],
            "scenes": [{
                "id": "SCN_A1",
                "elements": [
                    // The backplate sits BELOW the clip, which is the whole point.
                    { "id": "backdrop", "kind": "graphic", "z": 0, "assetId": "bg",
                      "templateId": "TPL" },
                    { "id": "main", "kind": "clip", "z": 1, "assetId": "A1_clip" }
                ]
            }],
            "templates": [{ "id": "TPL", "kind": "generic" }],
            "rundown": { "id": "R", "items": [
                { "id": "A1", "kind": "sceneRef", "sceneRef": "SCN_A1" }
            ]}
        })
        .to_string(),
    )
    .unwrap();

    let idx = nbe_engine::scene::PackageIndex::build(
        &serde_json::from_str::<serde_json::Value>(
            &std::fs::read_to_string(dir.path().join("manifest.json")).unwrap(),
        )
        .unwrap(),
        dir.path(),
    );

    let assets = |v: &[nbe_engine::scene::ElementAudio]| {
        v.iter().map(|e| e.asset_id.clone()).collect::<Vec<_>>()
    };
    assert_eq!(
        assets(&idx.item_audio("A1")),
        ["A1_clip"],
        "the item's audio is the clip its scene shows, not the image beneath it"
    );
    assert_eq!(
        idx.item_audio_map().get("A1").map(|v| assets(v)),
        Some(vec!["A1_clip".to_string()]),
        "and the map built at show.load must agree"
    );
}

/// Build a package with one scene of arbitrary elements, and index it.
fn index_with_scene(
    dir: &Path,
    elements: serde_json::Value,
    assets: serde_json::Value,
    item_extra: serde_json::Value,
) -> nbe_engine::scene::PackageIndex {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    std::fs::copy(media("cfr_30.mp4"), dir.join("media/clip.mp4")).unwrap();
    std::fs::copy(media("av_tone.mp4"), dir.join("media/other.mp4")).unwrap();
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        8,
        8,
        image::Rgba([9, 9, 9, 255]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
    .unwrap();
    std::fs::write(dir.join("media/bg.png"), &png).unwrap();
    std::fs::copy(media("av_tone.mp4"), dir.join("media/bed.m4a")).unwrap();

    let mut item = serde_json::json!({ "id": "A1", "kind": "sceneRef", "sceneRef": "SCN" });
    if let Some(extra) = item_extra.as_object() {
        for (k, v) in extra {
            item[k] = v.clone();
        }
    }
    let manifest = serde_json::json!({
        "manifestVersion": "0.3",
        "network": { "id": "nbe", "name": "T" },
        "show": {
            "id": "s", "title": "T",
            "video": { "width": 640, "height": 360, "frameRate": 30, "colorSpace": "rec709" },
            "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16.0, "truePeakDbtp": -1.5 },
            "fallbackAssetId": "bg"
        },
        "control": { "bindings": [] },
        "assets": assets,
        "templates": [{ "id": "TPL", "kind": "generic" }],
        "scenes": [{ "id": "SCN", "elements": elements }],
        "rundown": { "id": "R", "items": [item] }
    });
    std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    nbe_engine::scene::PackageIndex::build(&manifest, dir)
}

fn base_assets() -> serde_json::Value {
    serde_json::json!([
        { "id": "bg", "kind": "image", "source": "media/bg.png", "format": "png" },
        { "id": "A1_clip", "kind": "video", "source": "media/clip.mp4", "format": "h264" },
        { "id": "other", "kind": "video", "source": "media/other.mp4", "format": "h264" },
        { "id": "bed", "kind": "audio", "source": "media/bed.m4a" }
    ])
}

/// One scene, one item, resolved. Every audio-rule test below is this plus a
/// scene shape, so each rule gets its own `#[test]` and a regression names the
/// rule that broke. They used to be assertions inside one function, which
/// aborts at the first failure: breaking two rules reported one, and the test
/// name never said which.
///
/// Since D4 (the device-audio design record, 2026-10-21) an item plays every
/// audible element of its scene, so a rule's answer is the list: each source's
/// asset, its bus, its gain and whether it loops, in z then manifest order.
fn audio_of(
    dir: &Path,
    elements: serde_json::Value,
    item: serde_json::Value,
) -> Vec<(String, String, f32, bool)> {
    index_with_scene(dir, elements, base_assets(), item)
        .item_audio("A1")
        .into_iter()
        .map(|e| (e.asset_id, e.bus, e.gain_db, e.looping))
        .collect()
}

/// One source: `asset` on `bus` at 0 dB, not looping.
fn src(asset: &str, bus: &str) -> (String, String, f32, bool) {
    (asset.to_string(), bus.to_string(), 0.0, false)
}

#[test]
fn a_bed_below_the_clip_plays_beside_it_never_instead_of_it() {
    // §2c, D4: this was "a bed below the clip does not become the take's
    // audio". The rule it guarded stands: the bed must never REPLACE the clip
    // (the single-source rule once picked the lowest element and silenced the
    // clip). Under D4 both play, each on its declared bus, and sum.
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        audio_of(
            dir.path(),
            serde_json::json!([
                { "id": "bed_el", "kind": "clip", "z": 1, "assetId": "bed" },
                { "id": "main", "kind": "clip", "z": 2, "assetId": "A1_clip" }
            ]),
            serde_json::json!({}),
        ),
        [src("bed", "clip"), src("A1_clip", "clip")]
    );
}

#[test]
fn audio_comes_from_an_element_the_renderer_draws() {
    // A `guest` element is not picture; an earlier rule took its asset anyway.
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        audio_of(
            dir.path(),
            serde_json::json!([
                { "id": "g", "kind": "guest", "z": 0, "assetId": "other", "guestId": "G" },
                { "id": "main", "kind": "clip", "z": 1, "assetId": "A1_clip" }
            ]),
            serde_json::json!({}),
        ),
        [src("A1_clip", "clip")]
    );
}

#[test]
fn each_element_plays_on_the_bus_it_declares_whatever_its_z() {
    // §2c, D4: this was "an element declaring bus clip is the programme audio
    // whatever its z". Its point stands, the bus is what the manifest states
    // and never the position; under D4 the guest-declaring element plays too,
    // on the guest bus.
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        audio_of(
            dir.path(),
            serde_json::json!([
                { "id": "pip", "kind": "clip", "z": 0, "assetId": "other",
                  "audio": { "bus": "guest" } },
                { "id": "main", "kind": "clip", "z": 1, "assetId": "A1_clip",
                  "audio": { "bus": "clip" } }
            ]),
            serde_json::json!({}),
        ),
        [src("other", "guest"), src("A1_clip", "clip")]
    );
}

#[test]
fn an_element_declaring_a_non_clip_bus_plays_there_never_on_clip() {
    // Declaring `guest` says "this is not the clip bus's". An earlier rule
    // overrode that with "but it was first" and put a guest on the clip bus.
    // §2c, D4: it was "… is not programme audio", which read the declaration
    // as silence; under D4 it plays, on the bus it declares.
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        audio_of(
            dir.path(),
            serde_json::json!([
                { "id": "g", "kind": "clip", "z": 0, "assetId": "other",
                  "audio": { "bus": "guest" } }
            ]),
            serde_json::json!({}),
        ),
        [src("other", "guest")]
    );
}

#[test]
fn an_elements_gain_db_is_its_level_on_its_bus() {
    // U2: `audio.gainDb` was in the schema, parsed by nbe-core, and ignored.
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        audio_of(
            dir.path(),
            serde_json::json!([
                { "id": "bed_el", "kind": "clip", "z": 0, "assetId": "bed",
                  "audio": { "bus": "music", "gainDb": -9.5 } }
            ]),
            serde_json::json!({}),
        ),
        [("bed".to_string(), "music".to_string(), -9.5, false)]
    );
}

#[test]
fn a_muted_element_does_not_supply_the_takes_audio() {
    // `LayerAudio.muted` is in the schema and was never read.
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        audio_of(
            dir.path(),
            serde_json::json!([
                { "id": "quiet", "kind": "clip", "z": 0, "assetId": "other",
                  "audio": { "bus": "clip", "muted": true } },
                { "id": "main", "kind": "clip", "z": 1, "assetId": "A1_clip" }
            ]),
            serde_json::json!({}),
        ),
        [src("A1_clip", "clip")]
    );
}

#[test]
fn a_muted_item_installs_no_audio_source() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        audio_of(
            dir.path(),
            serde_json::json!([
                { "id": "main", "kind": "clip", "z": 0, "assetId": "A1_clip" }
            ]),
            serde_json::json!({ "audioPolicy": "mute" }),
        ),
        []
    );
}

#[test]
fn an_invisible_element_does_not_supply_the_takes_audio() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        audio_of(
            dir.path(),
            serde_json::json!([
                { "id": "main", "kind": "clip", "z": 0, "assetId": "A1_clip", "visible": false }
            ]),
            serde_json::json!({}),
        ),
        []
    );
}

#[test]
fn a_transparent_element_does_not_supply_the_takes_audio() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        audio_of(
            dir.path(),
            serde_json::json!([
                { "id": "ghost", "kind": "clip", "z": 0, "assetId": "other", "opacity": 0.0 },
                { "id": "main", "kind": "clip", "z": 1, "assetId": "A1_clip" }
            ]),
            serde_json::json!({}),
        ),
        [src("A1_clip", "clip")]
    );
}

#[test]
fn a_videoloop_plays_its_audio_looped() {
    // §2c, D4 ("loops included"; U3): this was "a videoLoop overlay does not
    // supply the take's audio". A loop's audio was decoded, held, charged in
    // `audioDemandMib` and checked for gaps by §12.10 #5, and never heard.
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        audio_of(
            dir.path(),
            serde_json::json!([
                { "id": "bug", "kind": "videoLoop", "z": 0, "assetId": "other",
                  "loop": { "periodFrames": 10 } },
                { "id": "main", "kind": "clip", "z": 1, "assetId": "A1_clip" }
            ]),
            serde_json::json!({}),
        ),
        [
            ("other".to_string(), "clip".to_string(), 0.0, true),
            src("A1_clip", "clip")
        ]
    );
}

#[test]
fn an_image_on_a_clip_element_is_not_audio_bearing_picture() {
    // The backdrop case that actually reaches the asset-kind branch. Putting
    // the backdrop on a `graphic` element instead let the KIND filter exclude
    // it, so re-accepting `image` passed the whole workspace.
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        audio_of(
            dir.path(),
            serde_json::json!([
                { "id": "still", "kind": "clip", "z": 0, "assetId": "bg" },
                { "id": "main", "kind": "clip", "z": 1, "assetId": "A1_clip" }
            ]),
            serde_json::json!({}),
        ),
        [src("A1_clip", "clip")]
    );
}

#[test]
fn a_backdrop_does_not_become_the_items_audio() {
    // Defence in depth, deliberately, and labelled as such: this backdrop is a
    // `graphic` carrying an `image`, so it is excluded twice — by the element
    // kind filter AND by the asset kind filter. It survives any SINGLE
    // mutation of either, which means it pins no individual behaviour.
    //
    // That is not an accident to be fixed by weakening it. The single-filter
    // cases are gated separately and precisely:
    //   - element kind: `a_videoloop_overlay_does_not_supply_the_takes_audio`
    //   - asset kind:   `an_image_on_a_clip_element_is_not_audio_bearing_picture`
    // This one asserts the composite shape an author actually writes — a
    // backdrop under a clip — and would catch a regression that removed both.
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        audio_of(
            dir.path(),
            serde_json::json!([
                { "id": "back", "kind": "graphic", "z": 0, "assetId": "bg", "templateId": "TPL" },
                { "id": "main", "kind": "clip", "z": 1, "assetId": "A1_clip" }
            ]),
            serde_json::json!({}),
        ),
        [src("A1_clip", "clip")]
    );
}

#[test]
fn a_slate_shows_no_scene_element_so_it_installs_no_audio() {
    let dir = tempfile::tempdir().unwrap();
    let idx = index_with_scene(
        dir.path(),
        serde_json::json!([
            { "id": "main", "kind": "clip", "z": 0, "assetId": "A1_clip" }
        ]),
        base_assets(),
        serde_json::json!({ "kind": "slate" }),
    );
    assert!(idx.item_audio("A1").is_empty());
    assert!(
        idx.resolve(Some("A1"))
            .layers
            .iter()
            .all(|l| !matches!(l.source, nbe_engine::scene::LayerSource::Video { .. })),
        "and the slate draws no video either — the two must agree"
    );
}

#[test]
fn the_takes_audio_is_always_an_asset_the_renderer_draws() {
    // The structural invariant, asserted directly. This is the class that
    // survived four rewrites, and it is the one worth a standing check.
    // (§2c, D4: an `audio`-kind asset on a scene element now plays and is
    // never drawn; this fixture holds none, so every source here is picture
    // on screen.)
    let dir = tempfile::tempdir().unwrap();
    for item in [
        serde_json::json!({}),
        serde_json::json!({ "kind": "slate" }),
    ] {
        let idx = index_with_scene(
            dir.path(),
            serde_json::json!([
                { "id": "back", "kind": "graphic", "z": 0, "assetId": "bg", "templateId": "TPL" },
                { "id": "main", "kind": "clip", "z": 1, "assetId": "A1_clip" }
            ]),
            base_assets(),
            item,
        );
        for audio in idx.item_audio("A1").into_iter().map(|e| e.asset_id) {
            let drawn: Vec<String> = idx
                .resolve(Some("A1"))
                .layers
                .iter()
                .filter_map(|l| match &l.source {
                    nbe_engine::scene::LayerSource::Video { asset_id, .. } => {
                        Some(asset_id.clone())
                    }
                    _ => None,
                })
                .collect();
            assert!(
                drawn.contains(&audio),
                "the take's audio must come from an asset on screen; audio={audio}, drawn={drawn:?}"
            );
        }
    }
}

#[test]
fn a_fault_only_blames_items_that_would_actually_show_the_asset() {
    // `items_using_asset` drives decode-fault attribution: server.ts turns an
    // itemEvent into markError(itemRef), and §17.3 makes ERROR recoverable
    // only via item.reset. Naming the wrong item takes a healthy one off air.
    //
    // It was a THIRD parallel walk — scenes -> item_scene directly, with none
    // of drawn_elements' filters. Two walks were unified to kill this defect
    // on the audio path; it survived on the one nobody looked at.
    let dir = tempfile::tempdir().unwrap();

    let idx = index_with_scene(
        dir.path(),
        serde_json::json!([
            { "id": "hidden", "kind": "clip", "z": 0, "assetId": "other", "visible": false },
            { "id": "main", "kind": "clip", "z": 1, "assetId": "A1_clip" }
        ]),
        base_assets(),
        serde_json::json!({}),
    );
    assert!(
        idx.items_using_asset("other").is_empty(),
        "an invisible element's asset must not fault the item that contains it"
    );
    assert_eq!(
        idx.items_using_asset("A1_clip"),
        vec!["A1".to_string()],
        "and the asset that IS drawn must still be attributed"
    );

    let idx = index_with_scene(
        dir.path(),
        serde_json::json!([
            { "id": "ghost", "kind": "clip", "z": 0, "assetId": "other", "opacity": 0.0 }
        ]),
        base_assets(),
        serde_json::json!({}),
    );
    assert!(
        idx.items_using_asset("other").is_empty(),
        "an opacity-0 element's asset must not fault its item"
    );

    let idx = index_with_scene(
        dir.path(),
        serde_json::json!([
            { "id": "g", "kind": "guest", "z": 0, "assetId": "other", "guestId": "G" }
        ]),
        base_assets(),
        serde_json::json!({}),
    );
    assert!(
        idx.items_using_asset("other").is_empty(),
        "an element the renderer never draws must not fault its item"
    );

    let idx = index_with_scene(
        dir.path(),
        serde_json::json!([
            { "id": "main", "kind": "clip", "z": 0, "assetId": "A1_clip" }
        ]),
        base_assets(),
        serde_json::json!({ "kind": "slate" }),
    );
    assert!(
        idx.items_using_asset("A1_clip").is_empty(),
        "a slated item shows no scene asset, so a decode fault must not blame it"
    );

    // A `graphic` element carrying an assetId. This is the case the four above
    // could not reach: they all sit on the `layer_for -> None` side, so they
    // gate the ELEMENT predicate. Here `layer_for` returns `Some(Solid)` —
    // the element IS drawn — but the layer shows no asset. The schema permits
    // `assetId` on every element kind, so this is a schema-valid manifest that
    // took a healthy item off air.
    let idx = index_with_scene(
        dir.path(),
        serde_json::json!([
            { "id": "card", "kind": "graphic", "z": 0, "assetId": "other",
              "templateId": "TPL", "fields": { "color": "#101010" } },
            { "id": "main", "kind": "clip", "z": 1, "assetId": "A1_clip" }
        ]),
        base_assets(),
        serde_json::json!({}),
    );
    assert!(
        idx.items_using_asset("other").is_empty(),
        "a graphic draws a solid and shows no asset, so it must not be blamed \
         for one it merely names"
    );
    assert_eq!(
        idx.items_using_asset("A1_clip"),
        vec!["A1".to_string()],
        "while the clip in the same scene is still attributed"
    );

    // And the standing invariant behind all of it: an item may only be blamed
    // for an asset one of its own drawn LAYERS names.
    for asset in ["other", "A1_clip", "bg", "bed"] {
        let blamed = idx.items_using_asset(asset);
        if blamed.contains(&"A1".to_string()) {
            let shown: Vec<String> = idx
                .resolve(Some("A1"))
                .layers
                .iter()
                .filter_map(|l| match &l.source {
                    nbe_engine::scene::LayerSource::Video { asset_id, .. } => {
                        Some(asset_id.clone())
                    }
                    nbe_engine::scene::LayerSource::Image(a) => Some(a.clone()),
                    nbe_engine::scene::LayerSource::Chart { asset_id, .. } => {
                        Some(asset_id.clone())
                    }
                    nbe_engine::scene::LayerSource::Solid(_) => None,
                    // Text names no media asset (07b).
                    nbe_engine::scene::LayerSource::Text(_) => None,
                    // Neither does a live camera (PR C).
                    nbe_engine::scene::LayerSource::Live { .. } => None,
                    // Nor pictures drawn together, nor a slideshow: this show has none.
                    nbe_engine::scene::LayerSource::Together { .. }
                    | nbe_engine::scene::LayerSource::Slides { .. } => None,
                })
                .collect();
            assert!(
                shown.contains(&asset.to_string()),
                "blamed A1 for {asset}, but its layers show {shown:?}"
            );
        }
    }
}

#[test]
fn resolve_drops_a_fully_transparent_layer() {
    // The `opacity > 0` filter is shared by the picture and audio paths, but
    // only the audio half was asserted. Visually a no-op — ALPHA_BLENDING
    // means an opacity-0 layer contributed nothing either way — so this pins
    // the behaviour rather than claiming a rendering change.
    let dir = tempfile::tempdir().unwrap();
    let idx = index_with_scene(
        dir.path(),
        serde_json::json!([
            { "id": "ghost", "kind": "clip", "z": 0, "assetId": "other", "opacity": 0.0 },
            { "id": "main", "kind": "clip", "z": 1, "assetId": "A1_clip" }
        ]),
        base_assets(),
        serde_json::json!({}),
    );
    let drawn: Vec<String> = idx
        .resolve(Some("A1"))
        .layers
        .iter()
        .filter_map(|l| match &l.source {
            nbe_engine::scene::LayerSource::Video { asset_id, .. } => Some(asset_id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        drawn,
        vec!["A1_clip".to_string()],
        "a fully transparent layer is not drawn"
    );
}

#[test]
fn the_manifests_declared_house_rate_is_carried_into_the_index() {
    // `declared_house_rate` and the mismatch error it feeds were ungated.
    // In-schema the reachable mismatch is 60 declared against a 30 fps engine
    // (`VideoSpec.frameRate` is an enum of [30, 60]).
    let dir = tempfile::tempdir().unwrap();
    let idx = index_with_scene(
        dir.path(),
        serde_json::json!([
            { "id": "main", "kind": "clip", "z": 0, "assetId": "A1_clip" }
        ]),
        base_assets(),
        serde_json::json!({}),
    );
    assert_eq!(
        idx.declared_house_rate,
        Some(30),
        "the index must carry the manifest's declared house rate"
    );

    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("manifest.json")).unwrap())
            .unwrap();
    let mut sixty = manifest.clone();
    sixty["show"]["video"]["frameRate"] = serde_json::json!(60);
    let idx = nbe_engine::scene::PackageIndex::build(&sixty, dir.path());
    assert_eq!(
        idx.declared_house_rate,
        Some(60),
        "a 60 fps package must be distinguishable from a 30 fps one; without \
         this the engine cannot detect that it is running the wrong rate"
    );
}

#[tokio::test]
async fn a_take_installs_the_audio_of_the_asset_its_item_shows() {
    // The other half of the P0's gate: the resolution must reach the engine's
    // state, where the take path reads it. Dropping the `state.item_audio`
    // write at show.load also left the suite green.
    let dir = tempfile::tempdir().unwrap();
    write_video_package(dir.path(), "av_tone.mp4", None);
    let (state, _out) = load(dir.path()).await;

    let resolved = state.item_audio.lock().unwrap().clone();
    assert_eq!(
        resolved
            .get("A1")
            .map(|v| v.iter().map(|e| e.asset_id.as_str()).collect::<Vec<_>>()),
        Some(vec!["clip"]),
        "show.load must publish item -> audio resolution; got {resolved:?}"
    );
}

#[tokio::test]
async fn a_decode_failure_is_reported_as_an_item_event() {
    let dir = tempfile::tempdir().unwrap();
    write_video_package(dir.path(), "corrupt.mp4", None);
    let (_state, outgoing) = load(dir.path()).await;

    let frames = outgoing.drain();
    assert!(
        frames.iter().any(|f| matches!(
            f,
            nbe_protocol::EngineFrame::ItemEvent {
                event: nbe_protocol::ItemEvent::DecodeError,
                ..
            }
        )),
        "a genuine decode failure is a fault, not a scope boundary: {frames:?}"
    );

    // The frame must not carry the render node's filesystem layout. The full
    // reason stays in the engine's log; the wire gets a stable token.
    let detail = frames
        .iter()
        .find_map(|f| match f {
            nbe_protocol::EngineFrame::ItemEvent {
                event: nbe_protocol::ItemEvent::DecodeError,
                detail,
                ..
            } => detail.clone(),
            _ => None,
        })
        .expect("the fault frame carries a detail");
    assert!(
        !detail.contains('/') && !detail.contains(".mp4"),
        "decodeError detail must not leak a path: {detail:?}"
    );
    assert!(
        ["noVideoTrack", "openFailed", "decodeFailed"].contains(&detail.as_str()),
        "expected a stable token, got {detail:?}"
    );

    // The frame must name a rundown Item — that is what the control plane's
    // §17.3 machine tracks. An asset id is unresolvable to it.
    let item_ref = frames
        .iter()
        .find_map(|f| match f {
            nbe_protocol::EngineFrame::ItemEvent {
                event: nbe_protocol::ItemEvent::DecodeError,
                item_ref,
                ..
            } => Some(item_ref.clone()),
            _ => None,
        })
        .expect("the fault frame names something");
    assert_eq!(
        item_ref, "A1",
        "decodeError must be attributed to the rundown item that shows the \
         asset, not to the asset id"
    );
}

#[tokio::test]
async fn an_undecodable_video_leaves_the_view_black_rather_than_crashing() {
    let dir = tempfile::tempdir().unwrap();
    write_video_package(dir.path(), "corrupt.mp4", None);
    let (state, _out) = load(dir.path()).await;
    *state.view_item.lock().unwrap() = Some("A1".into());

    let mut render = RenderLoop::new(state.clone()).await.unwrap();
    render.render_frame(0, None);
    assert_eq!(
        centre_px(&render.readback_view().await),
        [0, 0, 0, 255],
        "a failed asset renders nothing; the engine keeps running"
    );
}

// ---------------------------------------------------------------------------
// SPEC §12.1 — `t0`: a clip taken at master frame N starts at ITS frame 0.
// Path: DirectiveHandler::on_take -> view_item_start_frame -> scene_for ->
// draw_for -> clip_source_index.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_take_at_a_nonzero_master_frame_starts_the_clip_at_its_own_frame_zero() {
    let dir = tempfile::tempdir().unwrap();
    write_video_package(dir.path(), "cfr_30.mp4", None);
    let (state, _out) = load(dir.path()).await;
    let mut render = RenderLoop::new(state.clone()).await.unwrap();

    // The show has been running a while: the take lands at master frame 500,
    // far past the clip's own length.
    let handler = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
    state.clock.lock().unwrap().start();
    state
        .view_item_start_frame
        .store(0, std::sync::atomic::Ordering::SeqCst);
    handler
        .apply(&directive(
            "view.take",
            2,
            serde_json::json!({ "itemRef": "A1" }),
            serde_json::json!({ "transition": "cut" }),
        ))
        .await
        .unwrap();
    // Rewrite the transition's start to a large frame: the take's own arrival
    // frame is wall-clock dependent, and this test is about the arithmetic.
    let start: u64 = 500;
    {
        let mut t = state.transition.lock().unwrap();
        let t = t.as_mut().unwrap();
        t.start_frame = start;
    }
    state
        .view_item_start_frame
        .store(start, std::sync::atomic::Ordering::SeqCst);

    // On its first on-air frame the clip shows ITS frame 0, which is red.
    render.render_frame(start, None);
    let px = centre_px(&render.readback_view().await);
    assert!(
        px[0] > 200 && px[1] < 60,
        "a clip taken at master frame {start} must start at its own frame 0 \
         (red), got {px:?} — t0 is being ignored"
    );

    // Fifteen frames later it shows source frame 15, which is green.
    render.render_frame(start + 15, None);
    let px = centre_px(&render.readback_view().await);
    assert!(
        px[1] > 200 && px[0] < 60,
        "15 frames after the take the clip must show its frame 15 (green), \
         got {px:?}"
    );

    // And past its length it has run out rather than wrapping: on the View
    // it holds its last frame, 29, blue (SPEC §12.8.1 rule 5 as amended on
    // 2026-11-15). A wrapped clip would show frame 10, green; a dropped
    // layer, black.
    render.render_frame(start + 40, None);
    let px = centre_px(&render.readback_view().await);
    assert!(
        px[2] > 200 && px[0] < 60 && px[1] < 60,
        "a clip past its last frame holds that frame (blue), not a wrapped frame (green) \
         and not black, got {px:?}"
    );
}

#[tokio::test]
async fn a_loop_taken_late_wraps_from_its_own_start() {
    let dir = tempfile::tempdir().unwrap();
    write_video_package(dir.path(), "loop_10.mp4", Some(10));
    let (state, _out) = load(dir.path()).await;
    let mut render = RenderLoop::new(state.clone()).await.unwrap();

    let start: u64 = 1000;
    *state.view_item.lock().unwrap() = Some("A1".into());
    state
        .view_item_start_frame
        .store(start, std::sync::atomic::Ordering::SeqCst);

    // The frame at t0 and one full period later must be identical, and the
    // frame one period earlier too: §12.1 holds over the whole timeline.
    render.render_frame(start, None);
    let at_t0 = centre_px(&render.readback_view().await);
    render.render_frame(start + 10, None);
    let one_period_later = centre_px(&render.readback_view().await);
    render.render_frame(start - 10, None);
    let one_period_earlier = centre_px(&render.readback_view().await);

    assert_eq!(at_t0, one_period_later, "a loop repeats every period");
    assert_eq!(
        at_t0, one_period_earlier,
        "pre-roll uses mathematical modulo, not a saturating subtraction"
    );

    // A mid-cycle frame differs, so the equality above is not vacuous.
    render.render_frame(start + 5, None);
    assert_ne!(
        at_t0,
        centre_px(&render.readback_view().await),
        "the loop fixture must have distinguishable frames"
    );
}

// ---------------------------------------------------------------------------
// Prompt 06 Step 0 defects, carried from the P5 review.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_resync_naming_no_item_clears_the_old_one() {
    // The state after show.stop: the snapshot says nothing is on air. Reading
    // only the naming case left the previous item rendering.
    let dir = tempfile::tempdir().unwrap();
    write_video_package(dir.path(), "cfr_30.mp4", None);
    let (state, out) = load(dir.path()).await;
    let handler = DirectiveHandler::new(state.clone(), out.clone());

    *state.view_item.lock().unwrap() = Some("A1".into());
    handler
        .apply(&directive(
            nbe_protocol::command::RESYNC,
            9,
            serde_json::json!({}),
            serde_json::json!({
                "showState": "STOPPED",
                "viewItem": serde_json::Value::Null,
                "previewItem": serde_json::Value::Null,
                "itemStates": {},
                "sceneStates": {},
                "visibleOverlays": [],
                "automationHold": false,
                "fallbackActive": false,
                "stateVersion": 9
            }),
        ))
        .await
        .unwrap();

    assert_eq!(
        *state.view_item.lock().unwrap(),
        None,
        "a snapshot saying nothing is on air must clear the View"
    );
    assert!(
        state.transition.lock().unwrap().is_none(),
        "a resync supersedes any in-flight transition"
    );

    // And the View renders black rather than the stale item.
    let mut render = RenderLoop::new(state.clone()).await.unwrap();
    render.render_frame(0, None);
    assert_eq!(centre_px(&render.readback_view().await), [0, 0, 0, 255]);
}

#[tokio::test]
async fn an_armed_preview_clip_survives_a_late_master_clock() {
    // Preview used t0 = 0, so an armed clip previewed as black once the master
    // clock passed the clip's own length.
    let dir = tempfile::tempdir().unwrap();
    write_video_package(dir.path(), "cfr_30.mp4", None);
    let (state, _out) = load(dir.path()).await;
    let mut render = RenderLoop::new(state.clone()).await.unwrap();

    let armed_at: u64 = 500; // far past the clip's 30 frames
    *state.preview_item.lock().unwrap() = Some("A1".into());
    state
        .preview_item_start_frame
        .store(armed_at, std::sync::atomic::Ordering::SeqCst);

    render.render_frame(armed_at, None);
    let bytes = render.readback_preview().await;
    let w = nbe_engine::render::PREVIEW_W;
    let h = nbe_engine::render::PREVIEW_H;
    let idx = (((h / 2) * w + w / 2) * 4) as usize;
    let px = [bytes[idx], bytes[idx + 1], bytes[idx + 2], bytes[idx + 3]];
    assert!(
        px[0] > 200 && px[1] < 60,
        "an armed clip must preview its first frame regardless of the master \
         clock's position, got {px:?}"
    );
}
