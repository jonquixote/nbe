//! SPEC v0.4.44 row 5 — `element.toggle` and `element.set` change what airs.
//!
//! Both were refused unbuilt (v0.4.44 row 1): the render node had no route
//! for either, and before that it acknowledged each and drew nothing new. The
//! route patches the loaded package's index, so the picture, the overlays,
//! the audio and the blame for a missing asset all read one changed element
//! (`drawn_elements`, `layer_for`). A resync carries the patches whole; a load
//! starts from the manifest. A change scoped to a scene (v0.4.46 row 22)
//! lands on that scene's element only; one to every element with the id is
//! the last word on what it changes (e8).
//!
//! Pixels, through the real render loop, the package_reconcile shape. GPU
//! required; no adapter fails loudly.

use nbe_engine::audio_control::AudioCommand;
use nbe_engine::directive::DirectiveHandler;
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{command::RESYNC, DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
use std::sync::Arc;
use std::time::Duration;

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const ON_TIME: Duration = Duration::from_secs(5);
/// A frame well past any take the real clock reaches in a test.
const F: u64 = 100;

fn png(dir: &std::path::Path, name: &str, rgba: [u8; 4]) {
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(64, 32, image::Rgba(rgba)))
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
    std::fs::write(dir.join("media").join(name), &bytes).unwrap();
}

/// Item A1: a RED fill (`base`, a graphic) under a GREEN picture (`top`, a
/// clip of an image), full frame, with `voice`, a clip of an audio asset, in
/// the same scene. Overlay `o1`: a BLUE fill (`bug`) over the middle, and a
/// WHITE fill (`ghost`) over everything, declared `visible: false`.
fn write_package(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    png(dir, "slate.png", [12, 200, 90, 255]);
    png(dir, "green.png", GREEN);
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::json!({
            "manifestVersion": "0.3",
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
                { "id": "g", "kind": "image", "source": "media/green.png" },
                { "id": "bed", "kind": "audio", "source": "media/bed.m4a" }
            ],
            "scenes": [
                { "id": "SCN_A1", "elements": [
                    { "id": "base", "kind": "graphic", "z": 1, "templateId": "t",
                      "fields": { "color": "#ff0000" } },
                    { "id": "top", "kind": "clip", "z": 2, "assetId": "g" },
                    { "id": "voice", "kind": "clip", "z": 3, "assetId": "bed" }
                ]}
            ],
            "overlays": [
                { "id": "o1", "elements": [
                    { "id": "bug", "kind": "graphic", "z": 10, "templateId": "t",
                      "fields": { "color": "#0000ff" },
                      "transform": { "x": 0.25, "y": 0.25, "w": 0.5, "h": 0.5 } },
                    { "id": "ghost", "kind": "graphic", "z": 20, "templateId": "t",
                      "visible": false, "fields": { "color": "#ffffff" } }
                ]}
            ],
            "rundown": { "id": "R", "items": [
                { "id": "A1", "kind": "sceneRef", "sceneRef": "SCN_A1" }
            ]},
            "control": { "bindings": [] }
        })
        .to_string(),
    )
    .unwrap();
}

fn directive(command: &str, sv: u64, payload: serde_json::Value) -> DirectiveFrame {
    let target = if command == "view.take" {
        serde_json::json!({ "itemRef": "A1" })
    } else {
        serde_json::json!({})
    };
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

fn show_load(sv: u64, path: &std::path::Path) -> DirectiveFrame {
    directive(
        "show.load",
        sv,
        serde_json::json!({ "packagePath": path.to_string_lossy() }),
    )
}

fn toggle(sv: u64, element: &str, visible: bool) -> DirectiveFrame {
    directive(
        "element.toggle",
        sv,
        serde_json::json!({ "elementId": element, "visible": visible }),
    )
}

fn set(sv: u64, element: &str, patch: serde_json::Value) -> DirectiveFrame {
    directive(
        "element.set",
        sv,
        serde_json::json!({ "elementId": element, "patch": patch }),
    )
}

/// A `show.resync` as the control plane sends one (`state.ts`
/// `resyncSnapshot`), A1 on air, with `elementPatches` when given.
fn resync(
    sv: u64,
    path: &std::path::Path,
    load_sv: u64,
    patches: Option<serde_json::Value>,
) -> DirectiveFrame {
    let mut snapshot = serde_json::json!({
        "showState": "RUNNING",
        "packagePath": path.to_string_lossy(),
        "packageLoadStateVersion": load_sv,
        "viewItem": "A1",
        "viewItemStartFrame": 0,
        "previewItem": null,
        "visibleOverlays": [],
        "fallbackActive": false,
    });
    if let Some(p) = patches {
        snapshot["elementPatches"] = p;
    }
    directive(RESYNC, sv, snapshot)
}

struct Engine {
    state: Arc<EngineState>,
    handler: DirectiveHandler,
    render: RenderLoop,
}

async fn fresh_engine() -> Engine {
    let state = Arc::new(EngineState::new(30));
    let outgoing = Arc::new(OutgoingQueue::default());
    let handler = DirectiveHandler::new(state.clone(), outgoing);
    let render = match RenderLoop::new(state.clone()).await {
        Ok(r) => r,
        Err(e) => panic!("wgpu adapter unavailable; tests must FAIL loudly, not skip: {e}"),
    };
    Engine {
        state,
        handler,
        render,
    }
}

/// An engine that loaded `path` at stateVersion 1 and took A1 at 2.
async fn loaded_engine(path: &std::path::Path) -> Engine {
    let e = fresh_engine().await;
    e.handler.apply(&show_load(1, path)).await.unwrap();
    e.state.clock.lock().unwrap().start();
    e.handler
        .apply(&directive(
            "view.take",
            2,
            serde_json::json!({ "transition": "cut" }),
        ))
        .await
        .unwrap();
    e
}

fn px(bytes: &[u8], x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * VIEW_W + x) * 4) as usize;
    [bytes[idx], bytes[idx + 1], bytes[idx + 2], bytes[idx + 3]]
}

async fn frame(e: &mut Engine) -> Vec<u8> {
    e.render.injected_view_delay = None;
    assert!(e
        .render
        .render_frame(F, Some(ON_TIME))
        .view_late_by
        .is_none());
    e.render.readback_view().await
}

async fn centre(e: &mut Engine) -> [u8; 4] {
    let f = frame(e).await;
    px(&f, VIEW_W / 2, VIEW_H / 2)
}

fn refused_with(result: Result<(), nbe_engine::directive::DirectiveError>, code: &str) {
    match result {
        Err(e) => assert_eq!(e.code(), code, "refused with the wrong code: {e}"),
        Ok(()) => panic!("applied; expected a refusal with {code}"),
    }
}

#[tokio::test]
async fn e1_a_toggle_hides_an_element_on_air_and_shows_it_again() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    let mut e = loaded_engine(dir.path()).await;
    assert_eq!(centre(&mut e).await, GREEN, "precondition: top is on air");

    e.handler.apply(&toggle(3, "top", false)).await.unwrap();
    assert_eq!(
        centre(&mut e).await,
        RED,
        "top hidden: the fill under it airs"
    );
    assert_eq!(
        e.state.last_applied(),
        3,
        "applied, and acknowledged as such"
    );

    e.handler.apply(&toggle(4, "top", true)).await.unwrap();
    assert_eq!(centre(&mut e).await, GREEN, "top shown again");
}

#[tokio::test]
async fn e2_opacity_and_a_pictures_box_change_on_air() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    let mut e = loaded_engine(dir.path()).await;

    e.handler
        .apply(&set(3, "top", serde_json::json!({ "opacity": 0.0 })))
        .await
        .unwrap();
    assert_eq!(
        centre(&mut e).await,
        RED,
        "fully transparent is not on screen"
    );

    e.handler
        .apply(&set(4, "top", serde_json::json!({ "opacity": 0.5 })))
        .await
        .unwrap();
    let [r, g, b, _] = centre(&mut e).await;
    assert!(
        (40..=215).contains(&r) && (40..=215).contains(&g) && b < 10,
        "half-transparent GREEN over RED blends; got {:?}",
        [r, g, b]
    );

    // A patch lays over the last: opacity back to 1, and the box to the
    // right half. The visible patch from nothing stays unset.
    e.handler
        .apply(&set(
            5,
            "top",
            serde_json::json!({ "opacity": 1.0, "transform": { "x": 0.5, "w": 0.5 } }),
        ))
        .await
        .unwrap();
    let f = frame(&mut e).await;
    assert_eq!(
        px(&f, VIEW_W / 4, VIEW_H / 2),
        RED,
        "the left half is the fill"
    );
    assert_eq!(
        px(&f, VIEW_W * 3 / 4, VIEW_H / 2),
        GREEN,
        "the picture moved right"
    );

    // Hidden, then a patch that names only opacity: it stays hidden.
    e.handler.apply(&toggle(6, "top", false)).await.unwrap();
    e.handler
        .apply(&set(7, "top", serde_json::json!({ "opacity": 1.0 })))
        .await
        .unwrap();
    let f = frame(&mut e).await;
    assert_eq!(
        px(&f, VIEW_W * 3 / 4, VIEW_H / 2),
        RED,
        "a patch lays over the last, never replaces it"
    );
}

#[tokio::test]
async fn e3_what_cannot_apply_is_refused_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());

    let fresh = fresh_engine().await;
    refused_with(
        fresh.handler.apply(&toggle(1, "top", false)).await,
        "E_FORBIDDEN_STATE",
    );

    let mut e = loaded_engine(dir.path()).await;
    let cases: Vec<(DirectiveFrame, &str)> = vec![
        (toggle(3, "nope", false), "E_NOT_FOUND"),
        (
            directive(
                "element.toggle",
                3,
                serde_json::json!({ "elementId": "top" }),
            ),
            "E_BAD_PAYLOAD",
        ),
        // A scope names a scene (v0.4.46 row 22): an item's id is none, an
        // overlay's element is in no scene, and a scope is a string.
        (
            directive(
                "element.toggle",
                3,
                serde_json::json!({ "elementId": "top", "visible": false, "scope": "A1" }),
            ),
            "E_NOT_FOUND",
        ),
        (
            directive(
                "element.toggle",
                3,
                serde_json::json!({ "elementId": "bug", "visible": false, "scope": "SCN_A1" }),
            ),
            "E_NOT_FOUND",
        ),
        (
            directive(
                "element.toggle",
                3,
                serde_json::json!({ "elementId": "top", "visible": false, "scope": 7 }),
            ),
            "E_BAD_PAYLOAD",
        ),
        (
            directive(
                "element.set",
                3,
                serde_json::json!({ "elementId": "base", "scope": "SCN_A1", "patch": { "transform": { "x": 0.5 } } }),
            ),
            "E_UNSUPPORTED_FEATURE",
        ),
        (
            set(
                3,
                "base",
                serde_json::json!({ "visible": false, "chromaKey": { "enabled": true } }),
            ),
            "E_UNSUPPORTED_FEATURE",
        ),
        (
            set(3, "base", serde_json::json!({ "crop": { "u": 0.1 } })),
            "E_UNSUPPORTED_FEATURE",
        ),
        (
            set(
                3,
                "top",
                serde_json::json!({ "visible": false, "chromaKey": { "color": "custom" } }),
            ),
            "E_BAD_PAYLOAD",
        ),
        (
            set(3, "top", serde_json::json!({ "crop": { "w": 0.0 } })),
            "E_BAD_PAYLOAD",
        ),
        (
            set(
                3,
                "top",
                serde_json::json!({ "visible": false, "transform": { "crop": { "u": 0.1 } } }),
            ),
            "E_BAD_PAYLOAD",
        ),
        (
            set(3, "base", serde_json::json!({ "transform": { "x": 0.5 } })),
            "E_UNSUPPORTED_FEATURE",
        ),
        (
            set(3, "top", serde_json::json!({ "opacity": 2.0 })),
            "E_BAD_PAYLOAD",
        ),
        (
            set(3, "top", serde_json::json!({ "transform": { "w": -1 } })),
            "E_BAD_PAYLOAD",
        ),
        (
            set(3, "top", serde_json::json!({ "visible": "no" })),
            "E_BAD_PAYLOAD",
        ),
        (
            set(3, "top", serde_json::json!({ "colour": "red" })),
            "E_BAD_PAYLOAD",
        ),
    ];
    for (d, code) in cases {
        refused_with(e.handler.apply(&d).await, code);
        assert_eq!(
            e.state.last_applied(),
            2,
            "a refusal is never acknowledged: {d:?}"
        );
    }
    assert!(
        e.state
            .package
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .element_patches
            .is_empty(),
        "no refused patch landed in part"
    );
    assert_eq!(centre(&mut e).await, GREEN, "nothing changed on air");
}

#[tokio::test]
async fn e4_a_resync_carries_the_patches_whole() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    let mut e = loaded_engine(dir.path()).await;

    e.handler.apply(&toggle(3, "top", false)).await.unwrap();
    assert_eq!(centre(&mut e).await, RED);

    // Absent: the engine's are left alone.
    e.handler
        .apply(&resync(4, dir.path(), 1, None))
        .await
        .unwrap();
    assert_eq!(
        centre(&mut e).await,
        RED,
        "an absent key leaves the patches"
    );

    // Present and empty: none (the toggle back that this engine missed).
    e.handler
        .apply(&resync(5, dir.path(), 1, Some(serde_json::json!({}))))
        .await
        .unwrap();
    assert_eq!(centre(&mut e).await, GREEN, "an empty set replaces them");

    // Present: the set, and an id this package does not declare is skipped.
    e.handler
        .apply(&resync(
            6,
            dir.path(),
            1,
            Some(serde_json::json!({ "top": { "visible": false }, "gone": { "visible": true } })),
        ))
        .await
        .unwrap();
    assert_eq!(centre(&mut e).await, RED, "the snapshot's patch is applied");

    // A patch that does not read refuses the resync before anything moves.
    refused_with(
        e.handler
            .apply(&resync(
                7,
                dir.path(),
                1,
                Some(serde_json::json!({ "top": { "opacity": 9 } })),
            ))
            .await,
        "E_BAD_PAYLOAD",
    );
    assert_eq!(
        centre(&mut e).await,
        RED,
        "the refused resync changed nothing"
    );

    // A restarted engine: the resync reloads the package, then patches it.
    let mut restarted = fresh_engine().await;
    restarted
        .handler
        .apply(&resync(
            8,
            dir.path(),
            1,
            Some(serde_json::json!({ "top": { "visible": false } })),
        ))
        .await
        .unwrap();
    assert_eq!(
        centre(&mut restarted).await,
        RED,
        "the reloaded package airs as the control plane left it"
    );
}

#[tokio::test]
async fn e5_a_load_starts_from_the_manifest() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    let mut e = loaded_engine(dir.path()).await;
    e.handler.apply(&toggle(3, "top", false)).await.unwrap();
    assert_eq!(centre(&mut e).await, RED);

    e.handler.apply(&show_load(4, dir.path())).await.unwrap();
    e.handler
        .apply(&directive(
            "view.take",
            5,
            serde_json::json!({ "transition": "cut" }),
        ))
        .await
        .unwrap();
    assert_eq!(centre(&mut e).await, GREEN, "the new load carries no patch");
}

#[tokio::test]
async fn e6_an_overlay_element_hides_and_one_declared_hidden_is_never_drawn() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    let mut e = loaded_engine(dir.path()).await;
    e.handler
        .apply(&directive(
            "overlay.show",
            3,
            serde_json::json!({ "overlayId": "o1" }),
        ))
        .await
        .unwrap();
    // `ghost` is declared `visible: false` over the whole frame. The overlay
    // walk never read `visible`, so it drew WHITE here.
    let f = frame(&mut e).await;
    assert_eq!(
        px(&f, VIEW_W / 2, VIEW_H / 2),
        BLUE,
        "the bug, and no ghost"
    );
    assert_eq!(
        px(&f, VIEW_W / 8, VIEW_H / 2),
        GREEN,
        "outside the bug, the item"
    );

    e.handler.apply(&toggle(4, "bug", false)).await.unwrap();
    assert_eq!(centre(&mut e).await, GREEN, "the bug hidden");

    e.handler.apply(&toggle(5, "ghost", true)).await.unwrap();
    assert_eq!(
        centre(&mut e).await,
        WHITE,
        "the declared-hidden element shown"
    );
}

#[tokio::test]
async fn e7_what_an_item_plays_follows_what_it_shows() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    let e = loaded_engine(dir.path()).await;
    let sources = |e: &Engine| -> Vec<String> {
        e.state
            .item_audio
            .lock()
            .unwrap()
            .get("A1")
            .map(|v| v.iter().map(|s| s.asset_id.clone()).collect())
            .unwrap_or_default()
    };
    assert_eq!(
        sources(&e),
        vec!["bed".to_string()],
        "precondition: A1 plays the bed"
    );
    e.state.audio_commands.lock().unwrap().clear();

    e.handler.apply(&toggle(3, "voice", false)).await.unwrap();
    assert!(sources(&e).is_empty(), "a hidden clip is not heard");
    let audio: Vec<AudioCommand> = std::mem::take(&mut *e.state.audio_commands.lock().unwrap());
    assert!(
        matches!(
            audio.as_slice(),
            [AudioCommand::TakeItem { item_ref, sources, t0, crossfade_frames: 0, .. }]
                if item_ref == "A1" && sources.is_empty()
                    && *t0 == e.state.view_item_start_frame.load(std::sync::atomic::Ordering::SeqCst)
        ),
        "the View item's audio is re-issued, silent, at its own start; got {audio:?}"
    );

    // A change that leaves what A1 plays alone re-issues nothing.
    e.handler.apply(&toggle(4, "top", false)).await.unwrap();
    assert!(
        e.state.audio_commands.lock().unwrap().is_empty(),
        "unchanged audio is left alone"
    );

    e.handler.apply(&toggle(5, "voice", true)).await.unwrap();
    assert_eq!(
        sources(&e),
        vec!["bed".to_string()],
        "shown again, heard again"
    );
    let audio: Vec<AudioCommand> = std::mem::take(&mut *e.state.audio_commands.lock().unwrap());
    assert!(
        matches!(
            audio.as_slice(),
            [AudioCommand::TakeItem { item_ref, sources, .. }]
                if item_ref == "A1" && sources.len() == 1 && sources[0].asset_id == "bed"
        ),
        "the bed comes back; got {audio:?}"
    );

    // A held item (`item.stop`) stays silent: its audio is not re-issued.
    e.handler
        .apply(&directive(
            "item.stop",
            6,
            serde_json::json!({ "itemId": "A1" }),
        ))
        .await
        .unwrap();
    e.state.audio_commands.lock().unwrap().clear();
    e.handler.apply(&toggle(7, "voice", false)).await.unwrap();
    e.handler.apply(&toggle(8, "voice", true)).await.unwrap();
    assert!(
        e.state.audio_commands.lock().unwrap().is_empty(),
        "a held item's audio is not brought back by an element change"
    );
}

/// v0.4.46 row 67: a video's own sound is set for a scene, or for every one:
/// how loud, and whether it is on, each by itself.
#[tokio::test]
async fn e14_how_loud_a_video_is_in_a_scene_is_set() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    let e = loaded_engine(dir.path()).await;
    let heard = |e: &Engine| -> Vec<f32> {
        let map = e.state.item_audio.lock().unwrap();
        let of = map.get("A1").into_iter().flatten();
        of.map(|s| s.gain_db).collect()
    };
    let written = heard(&e);
    assert_eq!(written.len(), 1, "precondition: A1 plays the bed");
    let sound = |audio: serde_json::Value| serde_json::json!({ "audio": audio });
    let here = |sv: u64, audio: serde_json::Value| {
        let patch = serde_json::json!({ "patch": sound(audio) });
        scoped(sv, "element.set", "SCN_A1", "voice", patch)
    };
    e.state.audio_commands.lock().unwrap().clear();
    let quiet = here(3, serde_json::json!({ "gainDb": -18 }));
    e.handler.apply(&quiet).await.unwrap();
    assert_eq!(heard(&e), [-18.0]);
    let audio = std::mem::take(&mut *e.state.audio_commands.lock().unwrap());
    assert!(
        matches!(audio.as_slice(), [AudioCommand::TakeItem { item_ref, sources, .. }]
            if item_ref == "A1" && sources[0].gain_db == -18.0),
        "heard now; got {audio:?}"
    );
    // Off for every scene, it is off here, and as loud as it was when it is on.
    let off = set(4, "voice", sound(serde_json::json!({ "muted": true })));
    e.handler.apply(&off).await.unwrap();
    assert!(heard(&e).is_empty());
    let on = here(5, serde_json::json!({ "muted": false }));
    e.handler.apply(&on).await.unwrap();
    assert_eq!(heard(&e), [-18.0]);
    // A level for every scene takes this one's place, and leaves it on.
    let all = set(6, "voice", sound(serde_json::json!({ "gainDb": -6 })));
    e.handler.apply(&all).await.unwrap();
    assert_eq!(heard(&e), [-6.0]);
    for bad in [
        serde_json::json!({ "gainDb": 13 }),
        serde_json::json!({ "muted": 1 }),
        serde_json::json!({ "bus": "sfx" }),
        serde_json::json!(false),
    ] {
        assert!(e.handler.apply(&here(7, bad)).await.is_err());
    }
    assert_eq!(heard(&e), [-6.0]);
}

/// Two scenes declaring the same ids: SCN_A1 and SCN_B1 each a RED fill
/// (`base`) under a GREEN picture (`top`), items A1 and B1.
fn write_two_scene_package(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    png(dir, "slate.png", [12, 200, 90, 255]);
    png(dir, "green.png", GREEN);
    let scene = |id: &str| {
        serde_json::json!({ "id": id, "elements": [
            { "id": "base", "kind": "graphic", "z": 1, "templateId": "t",
              "fields": { "color": "#ff0000" } },
            { "id": "top", "kind": "clip", "z": 2, "assetId": "g" }
        ]})
    };
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::json!({
            "manifestVersion": "0.3",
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
                { "id": "g", "kind": "image", "source": "media/green.png" }
            ],
            "scenes": [scene("SCN_A1"), scene("SCN_B1")],
            "rundown": { "id": "R", "items": [
                { "id": "A1", "kind": "sceneRef", "sceneRef": "SCN_A1" },
                { "id": "B1", "kind": "sceneRef", "sceneRef": "SCN_B1" }
            ]},
            "control": { "bindings": [] }
        })
        .to_string(),
    )
    .unwrap();
}

fn scoped(
    sv: u64,
    command: &str,
    scene: &str,
    element: &str,
    rest: serde_json::Value,
) -> DirectiveFrame {
    let mut payload = serde_json::json!({ "elementId": element, "scope": scene });
    for (k, v) in rest.as_object().unwrap() {
        payload[k] = v.clone();
    }
    directive(command, sv, payload)
}

fn take(sv: u64, item: &str) -> DirectiveFrame {
    let mut d = directive("view.take", sv, serde_json::json!({ "transition": "cut" }));
    d.target = serde_json::json!({ "itemRef": item });
    d
}

fn patches(e: &Engine) -> std::collections::BTreeMap<String, nbe_engine::scene::ElementPatch> {
    e.state
        .package
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .element_patches
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

#[tokio::test]
async fn e8_a_change_scoped_to_a_scene_lands_in_that_scene_only() {
    let dir = tempfile::tempdir().unwrap();
    write_two_scene_package(dir.path());
    let mut e = loaded_engine(dir.path()).await;
    assert_eq!(
        centre(&mut e).await,
        GREEN,
        "precondition: A1's top is on air"
    );

    // B1's own: hidden. A1, on air, keeps its picture.
    e.handler
        .apply(&scoped(
            3,
            "element.toggle",
            "SCN_B1",
            "top",
            serde_json::json!({ "visible": false }),
        ))
        .await
        .unwrap();
    assert_eq!(centre(&mut e).await, GREEN, "A1's top is not B1's");
    e.handler.apply(&take(4, "B1")).await.unwrap();
    assert_eq!(centre(&mut e).await, RED, "B1's top is hidden in B1");

    // A change to every `top` that says nothing of visibility leaves B1's own
    // visibility; one that does is the last word.
    e.handler
        .apply(&set(5, "top", serde_json::json!({ "opacity": 1.0 })))
        .await
        .unwrap();
    assert_eq!(centre(&mut e).await, RED, "B1's own visibility stands");
    assert_eq!(
        patches(&e).get("SCN_B1/top").and_then(|p| p.visible),
        Some(false)
    );
    e.handler.apply(&toggle(6, "top", true)).await.unwrap();
    assert_eq!(centre(&mut e).await, GREEN, "every top shown: B1's too");
    assert!(
        !patches(&e).contains_key("SCN_B1/top"),
        "B1's own change gave way whole: {:?}",
        patches(&e)
    );

    // A scene's own opacity, over every scene's.
    e.handler
        .apply(&scoped(
            7,
            "element.set",
            "SCN_B1",
            "top",
            serde_json::json!({ "patch": { "opacity": 0.0 } }),
        ))
        .await
        .unwrap();
    assert_eq!(centre(&mut e).await, RED, "B1's top transparent in B1");
    e.handler.apply(&take(8, "A1")).await.unwrap();
    assert_eq!(centre(&mut e).await, GREEN, "A1's top as it was");

    // A scene's own box: A1's top moves to the right half, in A1 only.
    e.handler
        .apply(&scoped(
            9,
            "element.set",
            "SCN_A1",
            "top",
            serde_json::json!({ "patch": { "transform": { "x": 0.5, "w": 0.5 } } }),
        ))
        .await
        .unwrap();
    let f = frame(&mut e).await;
    assert_eq!(
        px(&f, VIEW_W / 4, VIEW_H / 2),
        RED,
        "A1's top left the left half"
    );
    assert_eq!(
        px(&f, 3 * VIEW_W / 4, VIEW_H / 2),
        GREEN,
        "A1's top is on the right"
    );

    // A resync carries a scene's own change; one naming a scene that does
    // not declare the element changes nothing on the air, and waits for one
    // that does (v0.4.46 row 37; until then it was skipped).
    e.handler
        .apply(&resync(
            10,
            dir.path(),
            1,
            Some(serde_json::json!({
                "SCN_A1/top": { "visible": false },
                "SCN_Z/top": { "visible": false },
                "SCN_A1/bug": { "visible": false }
            })),
        ))
        .await
        .unwrap();
    assert_eq!(
        centre(&mut e).await,
        RED,
        "A1's own change, from the resync"
    );
    assert_eq!(
        patches(&e).into_keys().collect::<Vec<_>>(),
        ["SCN_A1/bug", "SCN_A1/top", "SCN_Z/top"],
        "each waits"
    );
}

/// v0.4.46 row 33: `element.patches`, what an undo sends, is the whole set. A
/// scene's own change that it leaves out is gone, so the picture is the show's
/// own again; a set that does not read changes nothing.
#[tokio::test]
async fn e9_an_undo_leaves_the_patches_it_names_and_no_other() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    let mut e = loaded_engine(dir.path()).await;
    e.handler.apply(&toggle(3, "top", false)).await.unwrap();
    e.handler
        .apply(&scoped(
            4,
            "element.set",
            "SCN_A1",
            "base",
            serde_json::json!({ "patch": { "opacity": 1.0 } }),
        ))
        .await
        .unwrap();
    assert_eq!(centre(&mut e).await, RED, "the picture on top is hidden");

    let whole = |sv: u64, set: serde_json::Value| {
        directive(
            nbe_protocol::command::ELEMENT_PATCHES,
            sv,
            serde_json::json!({ "patches": set }),
        )
    };
    refused_with(
        e.handler
            .apply(&whole(5, serde_json::json!({ "top": { "opacity": 7 } })))
            .await,
        "E_BAD_PAYLOAD",
    );
    refused_with(
        e.handler.apply(&whole(6, serde_json::json!(null))).await,
        "E_BAD_PAYLOAD",
    );
    assert_eq!(centre(&mut e).await, RED, "refused: nothing changed");

    e.handler
        .apply(&whole(
            7,
            serde_json::json!({ "SCN_A1/base": { "opacity": 1.0 } }),
        ))
        .await
        .unwrap();
    assert_eq!(centre(&mut e).await, GREEN, "the hide is taken back");
    assert_eq!(patches(&e).len(), 1, "and the change it names stands");
    e.handler
        .apply(&whole(8, serde_json::json!({})))
        .await
        .unwrap();
    assert!(patches(&e).is_empty(), "the show as written");
}

/// The picture of `top` as five upright bands of these colours, and a GREEN
/// and a RED one are not among them.
const BANDS: [[u8; 4]; 5] = [
    [60, 160, 70, 255],   // a green wall in the light
    [30, 90, 40, 255],    // and in the shade
    [241, 201, 165, 255], // a face
    [0, 0, 0, 255],
    [140, 165, 140, 255], // grey hair with the wall's light on it
];

fn bands(dir: &std::path::Path) {
    let picture = image::RgbaImage::from_fn(100, 32, |x, _| image::Rgba(BANDS[x as usize / 20]));
    picture.save(dir.join("media/green.png")).unwrap();
}

/// What airs in the middle of each band.
async fn across(e: &mut Engine) -> [[u8; 4]; 5] {
    let f = frame(e).await;
    std::array::from_fn(|i| px(&f, VIEW_W * (2 * i as u32 + 1) / 10, VIEW_H / 2))
}

fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3)
}

/// v0.4.46 row 57, §7.11: the wall goes, in its light and its shade, whoever
/// is before it stays as they are, and its light on them is taken back.
#[tokio::test]
async fn e9_a_wall_is_taken_out_of_a_picture() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    bands(dir.path());
    let mut e = loaded_engine(dir.path()).await;
    let shown = across(&mut e).await;
    assert!(
        shown.iter().zip(BANDS).all(|(s, b)| near(*s, b)),
        "precondition: {shown:?}"
    );

    let key = |sv, key: serde_json::Value| set(sv, "top", serde_json::json!({ "chromaKey": key }));
    e.handler
        .apply(&key(
            3,
            serde_json::json!({ "enabled": true, "color": "green" }),
        ))
        .await
        .unwrap();
    let shown = across(&mut e).await;
    assert_eq!(
        shown[..2],
        [RED, RED],
        "the fill under it airs where the wall was"
    );
    assert!(
        near(shown[2], BANDS[2]) && near(shown[3], BANDS[3]),
        "{shown:?}"
    );
    let [r, g, b, _] = shown[4].map(i32::from);
    assert!(
        g - (r + b) / 2 <= 14 && g > 120,
        "25 more green than the rest of it before: {:?}",
        shown[4]
    );

    // The black behind a logo goes, and nothing else does.
    let black =
        serde_json::json!({ "enabled": true, "color": "custom", "customColorHex": "#000000" });
    e.handler.apply(&key(4, black)).await.unwrap();
    let shown = across(&mut e).await;
    assert_eq!(shown[3], RED);
    assert!(
        [0, 1, 2, 4].iter().all(|&i| near(shown[i], BANDS[i])),
        "{shown:?}"
    );

    // What is outside the part that is kept goes, whatever its colour.
    let part = serde_json::json!({ "enabled": true, "color": "blue", "garbageMatte": { "x": 0.4, "w": 0.4 } });
    e.handler.apply(&key(5, part)).await.unwrap();
    let shown = across(&mut e).await;
    assert_eq!([shown[0], shown[1], shown[4]], [RED; 3]);
    assert!(
        near(shown[2], BANDS[2]) && near(shown[3], BANDS[3]),
        "{shown:?}"
    );

    e.handler
        .apply(&key(6, serde_json::json!({ "enabled": false })))
        .await
        .unwrap();
    let shown = across(&mut e).await;
    assert!(
        shown.iter().zip(BANDS).all(|(s, b)| near(*s, b)),
        "as it was: {shown:?}"
    );
}

/// v0.4.46 row 58: a part of a picture fills its box; a move leaves the part,
/// and a part the box. As the show declares both, too.
#[tokio::test]
async fn e10_a_part_of_a_picture_is_shown_in_its_box() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    bands(dir.path());
    let mut e = loaded_engine(dir.path()).await;
    let face = serde_json::json!({ "u": 0.4, "w": 0.2 });
    e.handler
        .apply(&set(3, "top", serde_json::json!({ "crop": face })))
        .await
        .unwrap();
    assert!(across(&mut e).await.iter().all(|c| near(*c, BANDS[2])));
    e.handler
        .apply(&set(
            4,
            "top",
            serde_json::json!({ "transform": { "x": 0.5, "w": 0.5 } }),
        ))
        .await
        .unwrap();
    let shown = across(&mut e).await;
    assert_eq!(shown[..2], [RED, RED]);
    assert!(
        near(shown[3], BANDS[2]) && near(shown[4], BANDS[2]),
        "{shown:?}"
    );
    e.handler
        .apply(&set(
            5,
            "top",
            serde_json::json!({ "crop": { "u": 0.6, "w": 0.2 } }),
        ))
        .await
        .unwrap();
    let shown = across(&mut e).await;
    assert_eq!(shown[..2], [RED, RED], "the box stays");
    assert!(near(shown[4], BANDS[3]), "{shown:?}");

    // A resync has the whole of it.
    let patches = serde_json::json!({ "SCN_A1/top": { "crop": face, "chromaKey": { "enabled": true, "color": "custom", "customColorHex": "#f1c9a5" } } });
    e.handler
        .apply(&resync(6, dir.path(), 1, Some(patches)))
        .await
        .unwrap();
    assert_eq!(across(&mut e).await, [RED; 5]);

    let path = dir.path().join("manifest.json");
    let mut m: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let top = &mut m["scenes"][0]["elements"][1];
    top["transform"] = serde_json::json!({ "crop": { "u": 0.0, "w": 0.6 } });
    top["chromaKey"] = serde_json::json!({ "enabled": true });
    std::fs::write(&path, m.to_string()).unwrap();
    let mut e = loaded_engine(dir.path()).await;
    let shown = across(&mut e).await;
    assert_eq!([shown[0], shown[2]], [RED, RED], "{shown:?}");
    assert!(near(shown[4], BANDS[2]), "{shown:?}");
}

/// v0.4.46 row 66, §7.18: its colours are what the sum in `effects.rs` says,
/// nothing beside it changes, and the wall of row 57 is taken out of the
/// picture as the camera has it.
#[tokio::test]
async fn e11_the_colours_of_a_picture_are_set() {
    use nbe_engine::effects::Effects;
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    bands(dir.path());
    let mut e = loaded_engine(dir.path()).await;
    let ways = [
        serde_json::json!({ "brightness": 0.5 }),
        serde_json::json!({ "contrast": -0.4 }),
        serde_json::json!({ "saturation": -1.0 }),
        serde_json::json!({ "warmth": -0.6 }),
        serde_json::json!({ "brightness": -0.3, "contrast": 0.3, "saturation": 0.4, "warmth": 0.5 }),
    ];
    // One that a change does not name stays as it is.
    let none = serde_json::json!({ "brightness": 0, "contrast": 0, "saturation": 0, "warmth": 0 });
    for (sv, way) in (3..).zip(ways) {
        let sum = Effects::read(&way).unwrap();
        let mut look = none.clone();
        for (name, much) in way.as_object().unwrap() {
            look[name] = much.clone();
        }
        e.handler
            .apply(&set(sv, "top", serde_json::json!({ "effects": look })))
            .await
            .unwrap();
        let shown = across(&mut e).await;
        for (shown, band) in shown.iter().zip(BANDS) {
            let of = sum.of(std::array::from_fn(|i| f32::from(band[i]) / 255.0));
            let [r, g, b] = of.map(|c| (c * 255.0).round() as u8);
            assert!(near(*shown, [r, g, b, 255]), "{way}: {shown:?} of {band:?}");
        }
    }

    let mut grey = none.clone();
    grey["saturation"] = serde_json::json!(-1.0);
    let patch = serde_json::json!({ "effects": grey, "chromaKey": { "enabled": true } });
    e.handler.apply(&set(8, "top", patch)).await.unwrap();
    let shown = across(&mut e).await;
    assert_eq!(
        shown[..2],
        [RED, RED],
        "the green is told before it is grey"
    );
    let [r, g, b, _] = shown[2];
    assert!(r == g && g == b, "{shown:?}");

    // As it came again.
    let patch = serde_json::json!({ "effects": none, "chromaKey": { "enabled": false } });
    e.handler.apply(&set(9, "top", patch)).await.unwrap();
    let shown = across(&mut e).await;
    assert!(shown.iter().zip(BANDS).all(|(s, b)| near(*s, b)));

    // A resync has the whole of it; so has the show itself.
    let grey = serde_json::json!({ "saturation": -1.0 });
    let patches = serde_json::json!({ "SCN_A1/top": { "effects": grey } });
    e.handler
        .apply(&resync(10, dir.path(), 1, Some(patches)))
        .await
        .unwrap();
    let after = across(&mut e).await;
    assert!(after.iter().all(|c| c[0] == c[1] && c[1] == c[2]));
    let path = dir.path().join("manifest.json");
    let mut m: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    m["scenes"][0]["elements"][1]["effects"] = grey;
    std::fs::write(&path, m.to_string()).unwrap();
    let mut e = loaded_engine(dir.path()).await;
    assert_eq!(across(&mut e).await, after);
}

/// Round corners are see-through, as round on the frame whatever the shape of
/// the box; and what does not read changes nothing.
#[tokio::test]
async fn e12_the_corners_of_a_picture_are_round() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    let mut e = loaded_engine(dir.path()).await;
    // Left of the middle, as high as the frame and half as wide: 960 to 1080.
    let patch = serde_json::json!({ "transform": { "x": 0.0, "y": 0.0, "w": 0.5, "h": 1.0 }, "effects": { "corners": 1.0 } });
    e.handler.apply(&set(3, "top", patch)).await.unwrap();
    let f = frame(&mut e).await;
    // Its round is of 480: the middle of the one at the top left is (480, 480).
    let at = |far: f32| (480.0 - far * std::f32::consts::FRAC_1_SQRT_2) as u32;
    let of = |far| px(&f, at(far), at(far));
    assert_eq!([of(470.0), of(490.0)], [GREEN, RED]);
    assert_eq!(
        [px(&f, 2, 540), px(&f, 480, 2), px(&f, 957, 540)],
        [GREEN; 3]
    );
    assert_eq!(
        [px(&f, 957, 2), px(&f, 2, 1077), px(&f, 962, 540)],
        [RED; 3]
    );

    let half = serde_json::json!({ "effects": { "corners": 0.5 } });
    e.handler.apply(&set(4, "top", half)).await.unwrap();
    let f = frame(&mut e).await;
    let at = |far: f32| (240.0 - far * std::f32::consts::FRAC_1_SQRT_2) as u32;
    assert_eq!(px(&f, at(230.0), at(230.0)), GREEN);
    assert_eq!(px(&f, at(250.0), at(250.0)), RED);

    for bad in [
        serde_json::json!({ "corners": 1.5 }),
        serde_json::json!({ "glow": 1 }),
        serde_json::json!(1),
    ] {
        let patch = serde_json::json!({ "visible": false, "effects": bad });
        refused_with(
            e.handler.apply(&set(5, "top", patch)).await,
            "E_BAD_PAYLOAD",
        );
    }
    let f = frame(&mut e).await;
    assert_eq!(px(&f, at(230.0), at(230.0)), GREEN);
}

/// A blur runs the colours of a picture into each other and never out of its
/// box, nor what is behind it into it; a sharper one parts them.
#[tokio::test]
async fn e13_a_picture_is_blurred_in_its_box_and_sharpened() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    bands(dir.path());
    let mut e = loaded_engine(dir.path()).await;
    let patch = |v: serde_json::Value| serde_json::json!({ "transform": { "x": 0.25, "y": 0.25, "w": 0.5, "h": 0.5 }, "effects": v });
    // A band is 192 wide there, and the most of a blur 135 each way.
    let (left, top, band) = (480, 270, 192);
    let whole = serde_json::json!({ "blur": 1.0 });
    e.handler.apply(&set(3, "top", patch(whole))).await.unwrap();
    let f = frame(&mut e).await;
    let half_way = |a: [u8; 4], b: [u8; 4]| std::array::from_fn(|i| a[i].midpoint(b[i]));
    let between = px(&f, left + 3 * band, 540);
    assert!(near(between, half_way(BANDS[2], BANDS[3])), "{between:?}");
    let steps: Vec<u8> = (0..=4)
        .map(|i| px(&f, left + 3 * band - 60 + 30 * i, 540)[0])
        .collect();
    assert!(steps.is_sorted_by(|a, b| a > b), "{steps:?}");
    for y in [top - 3, 540] {
        assert_eq!(px(&f, left - 3, y), RED, "outside it nothing changes");
    }
    for (x, y) in [(left + 3, 540), (left + 3, top + 3), (left + 10, 809 - 3)] {
        assert!(near(px(&f, x, y), BANDS[0]), "{:?}", px(&f, x, y));
    }

    // With round corners those are as sharp as on any other.
    let both = serde_json::json!({ "blur": 1.0, "corners": 1.0 });
    e.handler.apply(&set(4, "top", patch(both))).await.unwrap();
    let f = frame(&mut e).await;
    assert_eq!(
        [px(&f, left + 3, top + 3), px(&f, left + 75, top + 75)],
        [RED; 2]
    );
    assert!(near(px(&f, left + 84, top + 84), BANDS[0]));

    // A change to every scene is of what it names: this one's blur stays.
    let sharp = serde_json::json!({ "effects": { "blur": 0, "corners": 0 } });
    e.handler.apply(&set(5, "top", sharp)).await.unwrap();
    let own = serde_json::json!({ "patch": { "effects": { "blur": 1, "saturation": -1 } } });
    e.handler
        .apply(&scoped(6, "element.set", "SCN_A1", "top", own))
        .await
        .unwrap();
    let full = serde_json::json!({ "effects": { "saturation": 0 } });
    e.handler.apply(&set(7, "top", full)).await.unwrap();
    let f = frame(&mut e).await;
    let still = px(&f, left + 3 * band, 540);
    assert!(near(still, half_way(BANDS[2], BANDS[3])), "{still:?}");

    // One point of the picture on each side of an edge stands out more; the
    // middle of a band has nothing to stand out from.
    let sharp = serde_json::json!({ "sharpness": 1.0, "blur": 0.0 });
    e.handler.apply(&set(8, "top", patch(sharp))).await.unwrap();
    let f = frame(&mut e).await;
    let (light, dark) = (left + band - 5, left + band + 5);
    let [light, dark] = [light, dark].map(|x| px(&f, x, 540));
    assert!(
        light[1] > BANDS[0][1] + 8 && dark[1] < BANDS[1][1] - 8,
        "{light:?} {dark:?}"
    );
    let shown: [[u8; 4]; 5] =
        std::array::from_fn(|i| px(&f, left + band * (2 * i as u32 + 1) / 2, 540));
    assert!(
        shown.iter().zip(BANDS).all(|(s, b)| near(*s, b)),
        "{shown:?}"
    );
}
