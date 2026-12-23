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
                "top",
                serde_json::json!({ "visible": false, "chromaKey": { "enabled": true } }),
            ),
            "E_UNSUPPORTED_FEATURE",
        ),
        (
            set(
                3,
                "top",
                serde_json::json!({ "visible": false, "transform": { "crop": { "u": 0.1 } } }),
            ),
            "E_UNSUPPORTED_FEATURE",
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
        .map(|(k, v)| (k.clone(), *v))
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
