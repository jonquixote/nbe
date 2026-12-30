//! SPEC v0.4.46 row 30 — the items the operator adds to a running show.
//!
//! The engine resolves an item by its id and knows no order, so `rundown.items`
//! tells it only of the added ones, the whole set; a load and a resync carry
//! the same. An added item airs as what it is a copy of: its scene, its kind,
//! its sound, its captions. The control plane's half is
//! `packages/control-plane/src/rundown.test.ts`.
//!
//! Pixels, through the real render loop, the element_route shape. GPU
//! required; no adapter fails loudly.

use nbe_engine::directive::DirectiveHandler;
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::scene::{AddedItem, PackageIndex};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{command, DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
use std::sync::Arc;
use std::time::Duration;

const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

fn png(dir: &std::path::Path, name: &str, rgba: [u8; 4]) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    image::RgbaImage::from_pixel(64, 32, image::Rgba(rgba))
        .save(dir.join("media").join(name))
        .unwrap();
}

/// A: the green picture with a clip that carries sound, and a caption. B: the
/// blue picture, muted. S: a slate. The scene SPARE (green) has no item.
fn manifest() -> serde_json::Value {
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
            { "id": "green", "kind": "image", "source": "media/green.png" },
            { "id": "blue", "kind": "image", "source": "media/blue.png" },
            { "id": "bed", "kind": "audio", "source": "media/bed.m4a" }
        ],
        "scenes": [
            { "id": "SCN_A", "elements": [
                { "id": "picA", "kind": "clip", "z": 1, "assetId": "green" },
                { "id": "voice", "kind": "clip", "z": 2, "assetId": "bed" }
            ]},
            { "id": "SCN_B", "elements": [
                { "id": "picB", "kind": "clip", "z": 1, "assetId": "blue" },
                { "id": "voiceB", "kind": "clip", "z": 2, "assetId": "bed" }
            ]},
            { "id": "SPARE", "elements": [ { "id": "picC", "kind": "clip", "z": 1, "assetId": "green" } ] }
        ],
        "rundown": { "id": "R", "items": [
            { "id": "A", "kind": "sceneRef", "sceneRef": "SCN_A", "captions": [ { "atFrame": 0, "text": "Hello" } ] },
            { "id": "B", "kind": "sceneRef", "sceneRef": "SCN_B", "audioPolicy": "mute" },
            { "id": "S", "kind": "slate" }
        ]},
        "control": { "bindings": [] }
    })
}

fn package() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    png(dir.path(), "slate.png", [12, 200, 90, 255]);
    png(dir.path(), "green.png", GREEN);
    png(dir.path(), "blue.png", BLUE);
    std::fs::write(dir.path().join("manifest.json"), manifest().to_string()).unwrap();
    dir
}

struct Engine {
    state: Arc<EngineState>,
    handler: DirectiveHandler,
    render: RenderLoop,
    sv: u64,
    frame: u64,
}

impl Engine {
    async fn new() -> Engine {
        let state = Arc::new(EngineState::new(30));
        let handler = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
        let render = RenderLoop::new(state.clone()).await.unwrap_or_else(|e| {
            panic!("wgpu adapter unavailable; tests must FAIL loudly, not skip: {e}")
        });
        Engine {
            state,
            handler,
            render,
            sv: 0,
            frame: 100,
        }
    }

    async fn send(
        &mut self,
        command: &str,
        target: serde_json::Value,
        payload: serde_json::Value,
    ) -> Result<(), nbe_engine::directive::DirectiveError> {
        self.sv += 1;
        self.handler
            .apply(&DirectiveFrame {
                v: PROTOCOL_VERSION.into(),
                kind: DirectiveKind::Directive,
                seq: self.sv,
                state_version: self.sv,
                command: command.into(),
                target,
                payload,
            })
            .await
    }

    async fn load(&mut self, dir: &tempfile::TempDir, added: Option<serde_json::Value>) {
        let mut payload = serde_json::json!({ "packagePath": dir.path().to_string_lossy() });
        if let Some(added) = added {
            payload["addedItems"] = added;
        }
        self.send("show.load", serde_json::json!({}), payload)
            .await
            .unwrap();
        self.state.clock.lock().unwrap().start();
    }

    async fn items(&mut self, added: serde_json::Value) {
        self.send(
            command::RUNDOWN_ITEMS,
            serde_json::json!({}),
            serde_json::json!({ "added": added, "graphics": [] }),
        )
        .await
        .unwrap();
    }

    /// Cut to `item`; what the middle of the View shows.
    async fn on_air(&mut self, item: &str) -> [u8; 4] {
        self.send(
            "view.cut",
            serde_json::json!({ "itemRef": item }),
            serde_json::json!({ "transition": "cut" }),
        )
        .await
        .unwrap();
        self.centre().await
    }

    async fn centre(&mut self) -> [u8; 4] {
        self.frame += 1;
        self.render.injected_view_delay = None;
        self.render
            .render_frame(self.frame, Some(Duration::from_secs(5)));
        let bytes = self.render.readback_view().await;
        let at = (((VIEW_H / 2) * VIEW_W + VIEW_W / 2) * 4) as usize;
        [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]
    }

    fn sounds(&self, item: &str) -> usize {
        self.state
            .item_audio
            .lock()
            .unwrap()
            .get(item)
            .map_or(0, |v| v.len())
    }
}

#[tokio::test]
async fn an_added_item_airs_as_what_it_is_a_copy_of() {
    let dir = package();
    let mut e = Engine::new().await;
    e.load(&dir, None).await;
    assert_eq!(e.on_air("A-2").await, BLACK, "precondition: no such item");

    e.items(serde_json::json!([
        { "id": "A-2", "of": "A", "sceneRef": "SCN_A" },
        { "id": "B-2", "of": "B", "sceneRef": "SCN_B" },
        { "id": "SPARE-2", "of": null, "sceneRef": "SPARE" }
    ]))
    .await;
    assert_eq!(e.on_air("B-2").await, BLUE);
    assert_eq!(e.on_air("A-2").await, GREEN);
    assert_eq!(e.on_air("SPARE-2").await, GREEN);
    assert_eq!(
        [
            e.sounds("A"),
            e.sounds("A-2"),
            e.sounds("B"),
            e.sounds("B-2")
        ],
        [1, 1, 0, 0],
        "it sounds as the item it copies does, a muted one muted"
    );

    // The set is whole: one no longer named is gone, but not off the air.
    assert_eq!(e.on_air("A-2").await, GREEN);
    e.items(serde_json::json!([])).await;
    assert_eq!(
        e.centre().await,
        GREEN,
        "what is on air stays on air as it is taken off the list"
    );
    assert_eq!(e.on_air("A").await, GREEN);
    // Past the cut's own frame, by the show's clock.
    tokio::time::sleep(Duration::from_millis(150)).await;
    e.items(serde_json::json!([])).await;
    assert_eq!(e.on_air("A-2").await, BLACK, "and then it is gone");
}

#[tokio::test]
async fn a_load_and_a_resync_bring_the_added_items() {
    let dir = package();
    let added = serde_json::json!([{ "id": "B-2", "of": "B", "sceneRef": "SCN_B" }]);
    let mut e = Engine::new().await;
    e.load(&dir, Some(added.clone())).await;
    assert_eq!(e.on_air("B-2").await, BLUE, "there from the load");
    e.load(&dir, None).await;
    assert_eq!(
        e.on_air("B-2").await,
        BLACK,
        "a load starts from the package"
    );

    // A restarted engine: the resync loads the package and puts B-2 on air.
    let mut e = Engine::new().await;
    let snapshot = |added: serde_json::Value| {
        serde_json::json!({
            "showState": "RUNNING",
            "packagePath": dir.path().to_string_lossy(),
            "packageLoadStateVersion": 1,
            "viewItem": "B-2",
            "viewItemStartFrame": 0,
            "previewItem": null,
            "visibleOverlays": [],
            "fallbackActive": false,
            "addedItems": added,
        })
    };
    e.send(command::RESYNC, serde_json::json!({}), snapshot(added))
        .await
        .unwrap();
    assert_eq!(e.centre().await, BLUE, "on air again after a restart");

    // One that does not read refuses the resync whole, before anything moves.
    let bad = e
        .send(
            command::RESYNC,
            serde_json::json!({}),
            snapshot(serde_json::json!([{ "id": 4 }])),
        )
        .await;
    assert_eq!(bad.unwrap_err().code(), "E_BAD_PAYLOAD");
    assert_eq!(e.centre().await, BLUE);
}

#[test]
fn the_packages_own_items_are_never_changed_by_it() {
    let mut index = PackageIndex::build(&manifest(), std::path::Path::new("/nowhere"));
    let own = (
        index.item_scene.clone(),
        index.item_kind.clone(),
        index.item_audio_policy.clone(),
        index.item_captions.clone(),
    );
    let item = |id: &str, of: Option<&str>, scene: Option<&str>| AddedItem {
        id: id.into(),
        of: of.map(Into::into),
        scene: scene.map(Into::into),
    };
    index.set_added_items(
        vec![
            item("B", Some("A"), Some("SCN_A")), // the package's own id
            item("A-2", Some("A"), Some("SCN_A")),
            item("S-2", Some("S"), None),
        ],
        |_| false,
    );
    assert_eq!(index.item_scene["B"], "SCN_B");
    assert_eq!(index.item_kind["S-2"], "slate", "another slate is a slate");
    assert_eq!(index.item_captions["A-2"], index.item_captions["A"]);
    index.set_added_items(vec![], |_| false);
    assert_eq!(
        own,
        (
            index.item_scene,
            index.item_kind,
            index.item_audio_policy,
            index.item_captions
        ),
        "as the package had them"
    );
}

/// v0.4.46 row 78: an added item leaves the show from the Preview, and what the
/// control plane names is there in the same moment, a clip of it waiting on its
/// first frame; or nothing is.
#[tokio::test]
async fn an_added_item_leaves_the_preview_with_another_in_its_place() {
    let dir = package();
    let mut e = Engine::new().await;
    e.load(&dir, None).await;
    let one = serde_json::json!([{ "id": "A-2", "of": "A", "sceneRef": "SCN_A" }]);
    let preview = |e: &Engine| e.state.preview_item.lock().unwrap().clone();
    for (named, there) in [
        (serde_json::json!("B"), Some("B")),
        (serde_json::json!(null), None),
    ] {
        e.items(one.clone()).await;
        let target = serde_json::json!({});
        let staged = serde_json::json!({ "itemRef": "A-2" });
        e.send("preview.set", target.clone(), staged).await.unwrap();
        // The set of added items by itself moves nothing there.
        e.items(one.clone()).await;
        assert_eq!(preview(&e).as_deref(), Some("A-2"));
        let payload = serde_json::json!({ "added": [], "graphics": [], "preview": named });
        e.send(command::RUNDOWN_ITEMS, target, payload)
            .await
            .unwrap();
        assert_eq!(preview(&e).as_deref(), there);
    }
}
