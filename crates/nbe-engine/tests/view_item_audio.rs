//! v0.4.39 row 4: the tick's `viewItemHasAudio`, which keeps `audio.silent`
//! quiet on a still and lets it fire for a dead mic. The operator's ruling of
//! 2026-12-07: live inputs (a camera's mic, a guest) count as the item's audio.

use std::sync::Arc;

use nbe_engine::state::EngineState;

fn index() -> nbe_engine::scene::PackageIndex {
    let dir = tempfile::tempdir().unwrap();
    let manifest = serde_json::json!({
        "manifestVersion": "0.3",
        "network": { "id": "nbe", "name": "T" },
        "show": {
            "id": "s", "title": "T",
            "video": { "width": 640, "height": 360, "frameRate": 30, "colorSpace": "rec709" },
            "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16.0, "truePeakDbtp": -1.5 },
            "fallbackAssetId": "still"
        },
        "control": { "bindings": [] },
        "assets": [
            { "id": "still", "kind": "image", "source": "media/still.png", "format": "png" },
            { "id": "clip", "kind": "video", "source": "media/clip.mp4", "format": "h264" }
        ],
        "scenes": [
            { "id": "SCN_STILL", "elements": [
                { "id": "s", "kind": "clip", "z": 0, "assetId": "still" } ] },
            { "id": "SCN_CLIP", "elements": [
                { "id": "c", "kind": "clip", "z": 0, "assetId": "clip" } ] },
            { "id": "SCN_CAM", "elements": [
                { "id": "cam", "kind": "camera", "z": 0, "cameraId": "cam1" } ] },
            { "id": "SCN_CAM_MUTED", "elements": [
                { "id": "c", "kind": "camera", "z": 0, "cameraId": "cam1", "audio": { "muted": true } } ] },
            { "id": "SCN_GUEST", "elements": [
                { "id": "g", "kind": "guest", "z": 0, "guestId": "G" } ] },
            { "id": "SCN_GUEST_MUTED", "elements": [
                { "id": "g", "kind": "guest", "z": 0, "guestId": "G", "audio": { "muted": true } } ] },
            { "id": "SCN_GUEST_HIDDEN", "elements": [
                { "id": "g", "kind": "guest", "z": 0, "guestId": "G", "visible": false } ] },
            { "id": "SCN_PAGE", "elements": [
                { "id": "p", "kind": "browser", "z": 0, "browserId": "WEB", "audio": { "gainDb": -6 } },
                { "id": "q", "kind": "browser", "z": 1, "browserId": "CHAT", "audio": { "muted": true } } ] }
        ],
        "rundown": { "id": "R", "items": [
            { "id": "STILL", "kind": "sceneRef", "sceneRef": "SCN_STILL" },
            { "id": "CLIP", "kind": "sceneRef", "sceneRef": "SCN_CLIP" },
            { "id": "CAM", "kind": "sceneRef", "sceneRef": "SCN_CAM" },
            { "id": "CAM_MUTED", "kind": "sceneRef", "sceneRef": "SCN_CAM_MUTED" },
            { "id": "GUEST", "kind": "sceneRef", "sceneRef": "SCN_GUEST" },
            { "id": "GUEST_MUTED", "kind": "sceneRef", "sceneRef": "SCN_GUEST_MUTED" },
            { "id": "GUEST_HIDDEN", "kind": "sceneRef", "sceneRef": "SCN_GUEST_HIDDEN" },
            { "id": "PAGE", "kind": "sceneRef", "sceneRef": "SCN_PAGE" },
            { "id": "GUEST_POLICY_MUTE", "kind": "sceneRef", "sceneRef": "SCN_GUEST",
              "audioPolicy": "mute" },
            { "id": "CLIP_POLICY_MUTE", "kind": "sceneRef", "sceneRef": "SCN_CLIP",
              "audioPolicy": "mute" }
        ]}
    });
    nbe_engine::scene::PackageIndex::build(&manifest, dir.path())
}

#[test]
fn live_inputs_and_tracks_are_an_items_own_audio_and_a_still_is_not() {
    let idx = index();
    let own: Vec<String> = idx
        .items_with_own_audio(&idx.item_audio_map())
        .into_iter()
        .collect();
    assert_eq!(
        own,
        ["CAM", "CLIP", "GUEST"],
        "a camera's mic and a guest are live inputs and count, so a dead mic still \
         fires audio.silent; a still, a muted or hidden guest, and an item whose \
         audioPolicy is mute have no audio of their own"
    );
}

/// SPEC v0.4.46 row 45: a web page is heard with the clips, at its element's
/// own level. Most pages have nothing to play, so it is not audio the item is
/// expected to have: a story on the air does not raise `audio.silent`.
#[test]
fn a_web_page_is_heard_with_the_clips_and_is_not_missed_when_it_is_silent() {
    let idx = index();
    let heard: Vec<_> = idx
        .item_audio("PAGE")
        .into_iter()
        .map(|e| (e.asset_id, e.bus, e.gain_db))
        .collect();
    let web = ("live:browser:WEB".to_string(), "clip".to_string(), -6.0);
    assert_eq!(heard, [web], "and not the one its element mutes");
    let own = idx.items_with_own_audio(&idx.item_audio_map());
    assert!(!own.contains("PAGE"));
}

#[test]
fn the_tick_says_whether_the_view_item_has_audio_of_its_own() {
    let idx = index();
    let state = Arc::new(EngineState::new(48_000));
    state.set_items_with_own_audio(idx.items_with_own_audio(&idx.item_audio_map()));
    let tick = |state: &EngineState| {
        serde_json::to_value(nbe_engine::telemetry::build_tick(state)).unwrap()
    };

    let t = tick(&state);
    assert!(
        t.get("viewItemHasAudio").is_none(),
        "nothing on the View: the field is absent"
    );
    for (item, has) in [
        ("CAM", true),
        ("GUEST", true),
        ("CLIP", true),
        ("STILL", false),
    ] {
        state.set_view_item(Some(item.to_string()));
        assert_eq!(tick(&state)["viewItemHasAudio"], has, "{item}");
    }
}

// ---------------------------------------------------------------------------
// The atomic the tick reads, kept equal to the locked state on every path.
//
// The tick takes no lock for `viewItemHasAudio`: the render loop takes
// `view_item` on every frame (`frame_snapshot`), so the tick reads
// `EngineState::view_item_has_audio`, an atomic published by every change of
// the View's item. Each step below is a different kind of change, ordered so
// that each one moves the answer: a path that wrote `view_item` (or the set)
// without publishing would leave the previous step's answer, and fail here.
// ---------------------------------------------------------------------------

use nbe_engine::directive::DirectiveHandler;
use nbe_engine::state::OutgoingQueue;
use nbe_protocol::{command::RESYNC, DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};

fn write_package(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        64,
        32,
        image::Rgba([10, 20, 30, 255]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
    .unwrap();
    std::fs::write(dir.join("media/still.png"), &png).unwrap();
    let manifest = serde_json::json!({
        "manifestVersion": "0.4",
        "network": { "id": "nbe", "name": "T" },
        "show": {
            "id": "s", "title": "T",
            "video": { "width": 1920, "height": 1080, "frameRate": 30, "colorSpace": "rec709" },
            "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16, "truePeakDbtp": -1.5 },
            "fallbackAssetId": "still"
        },
        "control": { "bindings": [] },
        "assets": [ { "id": "still", "kind": "image", "source": "media/still.png" } ],
        "scenes": [
            { "id": "SCN_STILL", "elements": [
                { "id": "s", "kind": "clip", "z": 0, "assetId": "still" } ] },
            { "id": "SCN_GUEST", "elements": [
                { "id": "g", "kind": "guest", "z": 0, "guestId": "G" } ] }
        ],
        "rundown": { "id": "R", "items": [
            { "id": "STILL", "kind": "sceneRef", "sceneRef": "SCN_STILL" },
            { "id": "GUEST", "kind": "sceneRef", "sceneRef": "SCN_GUEST" }
        ]}
    });
    std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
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

/// The atomic, the locked state's own answer, and the tick's field all agree,
/// and they say `expect`.
fn agrees(state: &EngineState, expect: Option<bool>, step: &str) {
    let locked = state
        .view_item
        .lock()
        .unwrap()
        .clone()
        .map(|item| state.items_with_own_audio.lock().unwrap().contains(&item));
    assert_eq!(
        state.view_item_has_audio(),
        locked,
        "{step}: the atomic the tick reads must equal what the locked state gives"
    );
    assert_eq!(locked, expect, "{step}: the View's answer");
    let tick = serde_json::to_value(nbe_engine::telemetry::build_tick(state)).unwrap();
    assert_eq!(
        tick.get("viewItemHasAudio").and_then(|v| v.as_bool()),
        expect,
        "{step}: the tick's field"
    );
}

#[test]
fn every_change_of_the_view_item_republishes_whether_it_has_audio() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    let path = dir.path().to_string_lossy().to_string();
    let state = Arc::new(EngineState::new(30));
    let handler = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let apply = |d: DirectiveFrame| {
        let command = d.command.clone();
        rt.block_on(handler.apply(&d))
            .unwrap_or_else(|e| panic!("{command}: {e:?}"));
    };
    let load = |sv: u64| {
        directive(
            "show.load",
            sv,
            serde_json::json!({}),
            serde_json::json!({ "packagePath": path }),
        )
    };
    let take = |command: &str, sv: u64, item: &str| {
        directive(
            command,
            sv,
            serde_json::json!({ "itemRef": item }),
            serde_json::json!({ "transition": "cut" }),
        )
    };
    let recall = |sv: u64, item: Option<&str>| {
        directive(
            "snapshot.recall",
            sv,
            serde_json::json!({ "itemRef": item }),
            serde_json::json!({ "transition": "cut", "audio": { "transition": "follow" },
                                "visibleOverlays": [] }),
        )
    };

    agrees(&state, None, "a new engine");
    apply(load(1));
    agrees(&state, None, "show.load");
    apply(directive(
        "show.start",
        2,
        serde_json::json!({}),
        serde_json::json!({}),
    ));
    apply(take("view.take", 3, "GUEST"));
    agrees(&state, Some(true), "view.take of a guest (a live input)");
    apply(load(4));
    agrees(&state, None, "show.load again clears the View");
    apply(directive(
        "show.start",
        5,
        serde_json::json!({}),
        serde_json::json!({}),
    ));
    apply(take("view.cut", 6, "STILL"));
    agrees(&state, Some(false), "view.cut to a still");
    apply(take("view.take", 7, "GUEST"));
    agrees(&state, Some(true), "view.take back to the guest");
    apply(directive(
        "view.fallback",
        8,
        serde_json::json!({}),
        serde_json::json!({}),
    ));
    agrees(
        &state,
        Some(true),
        "view.fallback: the slate, over the guest that stays the View's item",
    );
    apply(recall(9, Some("STILL")));
    agrees(&state, Some(false), "snapshot.recall of a still");
    apply(recall(10, Some("GUEST")));
    agrees(&state, Some(true), "snapshot.recall of the guest");
    apply(recall(11, None));
    agrees(&state, None, "snapshot.recall of an empty View");
    // A resync at the loaded package's own identity: no reload, the View is
    // the snapshot's.
    apply(directive(
        RESYNC,
        12,
        serde_json::json!({}),
        serde_json::json!({
            "showState": "RUNNING",
            "packagePath": path,
            "packageLoadStateVersion": 4,
            "viewItem": "STILL",
            "viewItemStartFrame": 0,
            "previewItem": null,
            "visibleOverlays": [],
            "fallbackActive": false,
        }),
    ));
    agrees(&state, Some(false), "show.resync naming a still");
    apply(take("view.take", 13, "GUEST"));
    agrees(
        &state,
        Some(true),
        "view.take of the guest before a failed resync",
    );
    // A resync whose package does not load: the engine forgets the package
    // (the set of items with audio empties) and, with no `viewItem` in the
    // snapshot, the View's item stays: it no longer has audio of its own.
    let missing = dir
        .path()
        .join("no-such-package")
        .to_string_lossy()
        .to_string();
    apply(directive(
        RESYNC,
        14,
        serde_json::json!({}),
        serde_json::json!({
            "showState": "RUNNING",
            "packagePath": missing,
            "packageLoadStateVersion": 14,
            "previewItem": null,
            "visibleOverlays": [],
            "fallbackActive": false,
        }),
    ));
    assert!(
        state.items_with_own_audio.lock().unwrap().is_empty(),
        "the failed reload forgot the package"
    );
    agrees(&state, Some(false), "a failed resync forgets the package");
    apply(load(15));
    agrees(&state, None, "show.load after the forget");
    apply(directive(
        "show.start",
        16,
        serde_json::json!({}),
        serde_json::json!({}),
    ));
    apply(take("view.take", 17, "GUEST"));
    agrees(
        &state,
        Some(true),
        "view.take after the reload: the set is the new package's",
    );
}

/// v0.4.46 row 67: the sound a scene is given for an element is a video's. A
/// camera, a guest and a page of that name are heard as they are declared: no
/// change to a clip opens a microphone.
#[test]
fn a_change_to_a_videos_sound_opens_no_microphone_of_its_name() {
    let mut idx = index();
    let on = serde_json::json!({ "audio": { "muted": false, "gainDb": -6 } });
    let on = nbe_engine::scene::ElementPatch::read(&on).unwrap();
    let before = [idx.item_audio("CAM_MUTED"), idx.item_audio("PAGE")];
    assert!(before[0].is_empty() && before[1].len() == 1);
    for id in ["c", "g", "q"] {
        idx.patch_element(id, None, &on);
    }
    assert_eq!(
        [idx.item_audio("CAM_MUTED"), idx.item_audio("PAGE")],
        before
    );
    assert_eq!(idx.item_audio("CLIP")[0].gain_db, -6.0);
    let own = idx.items_with_own_audio(&idx.item_audio_map());
    assert!(!own.contains("GUEST_MUTED") && !own.contains("CAM_MUTED"));
}
