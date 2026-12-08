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
            { "id": "SCN_GUEST", "elements": [
                { "id": "g", "kind": "guest", "z": 0, "guestId": "G" } ] },
            { "id": "SCN_GUEST_MUTED", "elements": [
                { "id": "g", "kind": "guest", "z": 0, "guestId": "G", "audio": { "muted": true } } ] },
            { "id": "SCN_GUEST_HIDDEN", "elements": [
                { "id": "g", "kind": "guest", "z": 0, "guestId": "G", "visible": false } ] }
        ],
        "rundown": { "id": "R", "items": [
            { "id": "STILL", "kind": "sceneRef", "sceneRef": "SCN_STILL" },
            { "id": "CLIP", "kind": "sceneRef", "sceneRef": "SCN_CLIP" },
            { "id": "CAM", "kind": "sceneRef", "sceneRef": "SCN_CAM" },
            { "id": "GUEST", "kind": "sceneRef", "sceneRef": "SCN_GUEST" },
            { "id": "GUEST_MUTED", "kind": "sceneRef", "sceneRef": "SCN_GUEST_MUTED" },
            { "id": "GUEST_HIDDEN", "kind": "sceneRef", "sceneRef": "SCN_GUEST_HIDDEN" },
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

#[test]
fn the_tick_says_whether_the_view_item_has_audio_of_its_own() {
    let idx = index();
    let state = Arc::new(EngineState::new(48_000));
    *state.items_with_own_audio.lock().unwrap() = idx.items_with_own_audio(&idx.item_audio_map());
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
        *state.view_item.lock().unwrap() = Some(item.to_string());
        assert_eq!(tick(&state)["viewItemHasAudio"], has, "{item}");
    }
}
