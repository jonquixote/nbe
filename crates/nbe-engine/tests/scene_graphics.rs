//! SPEC v0.4.46 row 34: a graphic that comes in with a scene and goes with
//! it, and one that goes by itself.
//!
//! A graphic given to an item (`rundown.items`, a load, a resync) is one of
//! that item's pictures: `PackageIndex::resolve` draws it over the item's
//! scene, so it is on the Preview before it airs, and in any transition with
//! the scene it belongs to. One up over every scene (`graphic.show`,
//! `breaking.show`) may have a time. The control plane's half is
//! `packages/control-plane/src/scene-graphics.test.ts`.
//!
//! Pixels, through the real render loop, the added_items shape. GPU required;
//! no adapter fails loudly.

use nbe_engine::directive::{DirectiveError, DirectiveHandler};
use nbe_engine::render::{RenderLoop, PREVIEW_H, PREVIEW_W, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_engine::telemetry::build_tick;
use nbe_protocol::{command, DirectiveFrame, DirectiveKind, EngineFrame, PROTOCOL_VERSION};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

type Px = [u8; 3];
const GREEN: Px = [0, 255, 0];
const BLUE: Px = [0, 0, 255];
const RED: Px = [255, 0, 0];
const WHITE: Px = [255, 255, 255];

/// In the box the name template draws in (the frame's lower left quarter),
/// and well outside it and the banner's.
const IN_NAME: (f32, f32) = (0.25, 0.75);
const OUTSIDE: (f32, f32) = (0.75, 0.5);
const IN_BANNER: (f32, f32) = (0.75, 0.05);

fn package() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([12, 200, 90, 255]))
        .save(dir.path().join("media/slate.png"))
        .unwrap();
    let font = "tests/fixtures/overlay_show/media/Amiri-Regular.ttf";
    let bytes = std::fs::read(format!("../../{font}"))
        .or_else(|_| std::fs::read(font))
        .expect("the fixture's packaged font");
    std::fs::write(dir.path().join("media/amiri.ttf"), bytes).unwrap();
    let fill = |id: &str, colour: &str| {
        json!({ "id": id, "elements": [
            { "id": format!("fill_{id}"), "kind": "graphic", "z": 1, "templateId": "fill", "fields": { "color": colour } }
        ]})
    };
    let manifest = json!({
        "manifestVersion": "0.4",
        "network": { "id": "nbe", "name": "T" },
        "show": {
            "id": "s", "title": "T", "fallbackAssetId": "slate",
            "video": { "width": 1920, "height": 1080, "frameRate": 30, "colorSpace": "rec709" },
            "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16, "truePeakDbtp": -1.5 }
        },
        "assets": [
            { "id": "slate", "kind": "image", "source": "media/slate.png" },
            { "id": "amiri", "kind": "font", "source": "media/amiri.ttf" }
        ],
        "templates": [
            { "id": "fill", "kind": "generic" },
            { "id": "name", "kind": "lowerThirdName", "fontAssetIds": ["amiri"], "fields": [{ "name": "name" }] },
            { "id": "banner", "kind": "breakingBanner", "fontAssetIds": ["amiri"], "fields": [{ "name": "headline" }] }
        ],
        "scenes": [ fill("GREEN", "#00ff00"), fill("BLUE", "#0000ff") ],
        "overlays": [
            // Never shown: where each template draws.
            { "id": "places", "elements": [
                { "id": "name_place", "kind": "graphic", "z": 1, "templateId": "name", "fields": { "color": "#ffffff" },
                  "transform": { "x": 0.0, "y": 0.5, "w": 0.5, "h": 0.5 } },
                { "id": "banner_place", "kind": "graphic", "z": 1, "templateId": "banner", "fields": { "color": "#ffffff" },
                  "transform": { "x": 0.0, "y": 0.0, "w": 1.0, "h": 0.1 } }
            ]}
        ],
        "control": { "bindings": [] },
        "rundown": { "id": "R", "items": [
            { "id": "A", "kind": "sceneRef", "sceneRef": "GREEN" },
            { "id": "B", "kind": "sceneRef", "sceneRef": "BLUE" }
        ]}
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    dir
}

/// A red box in the name's place: solid, so its pixels say exactly what is
/// drawn there. `seconds` null: as long as its item.
fn red(item: &str, seconds: Value) -> Value {
    json!({ "itemId": item, "templateId": "name", "fields": { "color": "#ff0000" }, "seconds": seconds })
}

struct Engine {
    state: Arc<EngineState>,
    handler: DirectiveHandler,
    render: RenderLoop,
    sv: u64,
}

impl Engine {
    async fn new() -> Engine {
        let state = Arc::new(EngineState::new(30));
        let handler = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
        let mut render = RenderLoop::new(state.clone()).await.unwrap_or_else(|e| {
            panic!("wgpu adapter unavailable; tests must FAIL loudly, not skip: {e}")
        });
        render.injected_view_delay = None;
        Engine {
            state,
            handler,
            render,
            sv: 0,
        }
    }

    async fn loaded(dir: &tempfile::TempDir, graphics: Value) -> Engine {
        let mut e = Engine::new().await;
        let mut payload = json!({ "packagePath": dir.path().to_string_lossy() });
        if !graphics.is_null() {
            payload["sceneGraphics"] = graphics;
        }
        e.send("show.load", json!({}), payload).await.unwrap();
        e.state.clock.lock().unwrap().start();
        e
    }

    async fn send(
        &mut self,
        command: &str,
        target: Value,
        payload: Value,
    ) -> Result<(), DirectiveError> {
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

    async fn give(&mut self, graphics: Value) {
        self.send(
            command::RUNDOWN_ITEMS,
            json!({}),
            json!({ "added": [], "graphics": graphics }),
        )
        .await
        .unwrap();
    }

    /// Cut to `item`; the frame it went on air.
    async fn cut(&mut self, item: &str) -> u64 {
        self.send(
            "view.cut",
            json!({ "itemRef": item }),
            json!({ "transition": "cut" }),
        )
        .await
        .unwrap();
        self.state.view_item_start_frame.load(Ordering::SeqCst)
    }

    /// What the View shows at `frame`, at each place.
    async fn view<const N: usize>(&mut self, frame: u64, at: [(f32, f32); N]) -> [Px; N] {
        self.render
            .render_frame(frame, Some(Duration::from_secs(5)));
        let bytes = self.render.readback_view().await;
        at.map(|p| pixel(&bytes, VIEW_W, VIEW_H, p))
    }

    async fn preview<const N: usize>(&mut self, frame: u64, at: [(f32, f32); N]) -> [Px; N] {
        self.render
            .render_frame(frame, Some(Duration::from_secs(5)));
        let bytes = self.render.readback_preview().await;
        at.map(|p| pixel(&bytes, PREVIEW_W, PREVIEW_H, p))
    }

    /// The report's graphics and banner.
    fn reported(&self) -> (Vec<String>, bool) {
        match build_tick(&self.state) {
            EngineFrame::EngineTelemetry { fields, .. } => {
                (fields.overlay_state.graphics, fields.overlay_state.breaking)
            }
            other => panic!("a report, got {other:?}"),
        }
    }
}

fn pixel(bytes: &[u8], w: u32, h: u32, (x, y): (f32, f32)) -> Px {
    let at = (((y * h as f32) as u32 * w + (x * w as f32) as u32) * 4) as usize;
    [bytes[at], bytes[at + 1], bytes[at + 2]]
}

/// Within a few levels: a blend's rounding.
fn near(a: Px, b: Px) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3)
}

#[tokio::test]
async fn a_graphic_given_to_a_scene_is_up_while_that_scene_is_and_shows_on_the_preview_first() {
    let dir = package();
    let mut e = Engine::loaded(&dir, Value::Null).await;
    let t = e.cut("A").await;
    assert_eq!(e.view(t, [IN_NAME, OUTSIDE]).await, [GREEN, GREEN]);

    e.give(json!([red("B", Value::Null)])).await;
    assert_eq!(
        e.view(t + 1, [IN_NAME]).await,
        [GREEN],
        "it is B's, not A's"
    );
    e.send("preview.set", json!({}), json!({ "itemRef": "B" }))
        .await
        .unwrap();
    assert_eq!(
        e.preview(t + 2, [IN_NAME, OUTSIDE]).await,
        [RED, BLUE],
        "seen with its scene before it airs"
    );
    let t = e.cut("B").await;
    assert_eq!(
        e.view(t, [IN_NAME, OUTSIDE]).await,
        [RED, BLUE],
        "from its scene's first frame"
    );
    assert_eq!(
        e.view(t + 100_000, [IN_NAME]).await,
        [RED],
        "for as long as the scene"
    );
    let t = e.cut("A").await;
    assert_eq!(e.view(t, [IN_NAME]).await, [GREEN], "and gone with it");

    // The set is whole, and what is on air changes with it.
    e.give(json!([red("A", Value::Null)])).await;
    assert_eq!(e.view(t + 1, [IN_NAME, OUTSIDE]).await, [RED, GREEN]);
    e.give(json!([])).await;
    assert_eq!(e.view(t + 2, [IN_NAME]).await, [GREEN], "taken off");
    // Another package's template draws nothing and is not an error.
    e.give(json!([{ "itemId": "A", "templateId": "NOPE", "fields": { "color": "#ff0000" }, "seconds": null }])).await;
    assert_eq!(e.view(t + 3, [IN_NAME]).await, [GREEN]);
}

#[tokio::test]
async fn a_transition_carries_it_with_the_scene_it_belongs_to() {
    let dir = package();
    let mut e = Engine::loaded(&dir, json!([red("A", Value::Null)])).await;
    let t = e.cut("A").await;
    assert_eq!(
        e.view(t, [IN_NAME, OUTSIDE]).await,
        [RED, GREEN],
        "there from the load"
    );
    tokio::time::sleep(Duration::from_millis(100)).await;

    // A mix held half way by the hand: A's name goes out as A does.
    e.send(
        "view.take",
        json!({ "itemRef": "B" }),
        json!({ "transition": "mix", "durationFrames": 30, "handPosition": 0.5 }),
    )
    .await
    .unwrap();
    let t = e.state.view_item_start_frame.load(Ordering::SeqCst);
    let [name, outside] = e.view(t, [IN_NAME, OUTSIDE]).await;
    assert!(
        near(name, [128, 0, 128]),
        "half of A's name over half of B: {name:?}"
    );
    assert!(near(outside, [0, 128, 128]), "half and half: {outside:?}");
    // Row 80: given back, A is there with its name, as long as it has been.
    e.send(
        "view.tbar",
        json!({}),
        json!({ "position": 0.0, "overFrames": 0, "back": { "itemRef": "A" }, "thenPreview": "B" }),
    )
    .await
    .unwrap();
    assert_eq!(e.view(t + 1, [IN_NAME, OUTSIDE]).await, [RED, GREEN]);
    e.send(
        "view.take",
        json!({ "itemRef": "B" }),
        json!({ "transition": "mix", "durationFrames": 30, "handPosition": 0.5 }),
    )
    .await
    .unwrap();
    let t = e.state.view_item_start_frame.load(Ordering::SeqCst);
    e.send("view.tbar", json!({}), json!({ "position": 1.0 }))
        .await
        .unwrap();
    assert_eq!(e.view(t + 1, [IN_NAME, OUTSIDE]).await, [BLUE, BLUE]);
}

#[tokio::test]
async fn one_with_a_time_goes_by_itself_on_the_view_and_stays_on_the_preview() {
    let dir = package();
    let mut e = Engine::loaded(&dir, json!([red("A", json!(2.0))])).await;
    e.send("preview.set", json!({}), json!({ "itemRef": "A" }))
        .await
        .unwrap();
    assert_eq!(
        e.preview(5_000, [IN_NAME]).await,
        [RED],
        "on the Preview nothing has begun"
    );
    let t = e.cut("A").await;
    assert_eq!(
        e.view(t + 52, [IN_NAME]).await,
        [RED],
        "whole until its last eight frames"
    );
    let [half] = e.view(t + 56, [IN_NAME]).await;
    assert!(near(half, [128, 128, 0]), "then it fades: {half:?}");
    assert_eq!(
        e.view(t + 60, [IN_NAME]).await,
        [GREEN],
        "two seconds, at thirty a second"
    );
    assert_eq!(e.view(t + 9_000, [IN_NAME]).await, [GREEN]);
}

#[tokio::test]
async fn a_graphic_over_every_scene_may_have_a_time_too_and_the_report_follows() {
    let dir = package();
    let mut e = Engine::loaded(&dir, Value::Null).await;
    let red = json!({ "color": "#ff0000" });
    e.send(
        "graphic.show",
        json!({}),
        json!({ "templateId": "name", "fields": red, "seconds": 60.0 }),
    )
    .await
    .unwrap();
    e.send(
        "graphic.show",
        json!({}),
        json!({ "templateId": "banner", "elementId": "stays", "fields": red }),
    )
    .await
    .unwrap();
    let start = e.state.master_frame().unwrap();
    let t = e.cut("A").await;
    assert_eq!(e.view(t, [IN_NAME, IN_BANNER]).await, [RED, RED]);
    assert_eq!(
        e.view(start + 1_900, [IN_NAME, IN_BANNER]).await,
        [GREEN, RED],
        "one has gone, one stays"
    );
    e.cut("B").await;
    let t = e.state.view_item_start_frame.load(Ordering::SeqCst);
    assert_eq!(
        e.view(t, [IN_NAME, IN_BANNER]).await,
        [RED, RED],
        "over every scene"
    );

    // The report says what is up now, by the show's own clock.
    assert_eq!(
        e.reported(),
        (vec!["name-graphic".to_string(), "stays".into()], false)
    );
    for (command, payload) in [
        (
            "graphic.show",
            json!({ "templateId": "name", "fields": red, "seconds": 1.0 }),
        ),
        (
            "breaking.show",
            json!({ "headline": "News", "seconds": 1.0 }),
        ),
    ] {
        e.send(command, json!({}), payload).await.unwrap();
    }
    assert_eq!(
        e.reported(),
        (vec!["name-graphic".to_string(), "stays".into()], true)
    );
    tokio::time::sleep(Duration::from_millis(1_300)).await;
    assert_eq!(
        e.reported(),
        (vec!["stays".to_string()], false),
        "both went by themselves"
    );

    for bad in [json!("soon"), json!([1])] {
        let refused = e
            .send(
                "graphic.show",
                json!({}),
                json!({ "templateId": "name", "fields": red, "seconds": bad }),
            )
            .await;
        assert_eq!(refused.unwrap_err().code(), "E_BAD_PAYLOAD");
    }
}

#[tokio::test]
async fn a_restarted_engine_has_every_graphic_back_from_the_resync() {
    let dir = package();
    let snapshot = |extra: Value| {
        let mut s = json!({
            "showState": "RUNNING",
            "packagePath": dir.path().to_string_lossy(),
            "packageLoadStateVersion": 1,
            "viewItem": "A",
            "viewItemStartFrame": 0,
            "previewItem": null,
            "visibleOverlays": [],
            "fallbackActive": false,
        });
        s.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        s
    };
    let all = json!({
        "sceneGraphics": [red("A", Value::Null)],
        "graphics": [{ "elementId": "side", "templateId": "banner", "fields": { "color": "#0000ff" }, "seconds": 20.0 }],
        "breaking": null,
    });
    let mut e = Engine::new().await;
    e.send(command::RESYNC, json!({}), snapshot(all))
        .await
        .unwrap();
    let now = e.state.master_frame().unwrap();
    assert_eq!(
        e.view(now + 1, [IN_NAME, IN_BANNER, OUTSIDE]).await,
        [RED, BLUE, GREEN]
    );
    assert_eq!(
        e.view(now + 700, [IN_NAME, IN_BANNER]).await,
        [RED, GREEN],
        "with the time it had left"
    );

    // One that says nothing about them changes nothing; one that says none, takes them down.
    e.send(command::RESYNC, json!({}), snapshot(json!({})))
        .await
        .unwrap();
    assert_eq!(e.view(now + 2, [IN_NAME, IN_BANNER]).await, [RED, BLUE]);
    e.send(
        command::RESYNC,
        json!({}),
        snapshot(
            json!({ "sceneGraphics": [], "graphics": [], "breaking": { "headline": "News" } }),
        ),
    )
    .await
    .unwrap();
    assert_eq!(e.view(now + 3, [IN_NAME]).await, [GREEN]);
    assert_eq!(
        e.reported(),
        (vec![], true),
        "the banner is up and nothing else"
    );
    e.send(
        command::RESYNC,
        json!({}),
        snapshot(json!({ "graphics": [], "breaking": null })),
    )
    .await
    .unwrap();
    assert_eq!(e.reported(), (vec![], false));

    let bad = e
        .send(
            command::RESYNC,
            json!({}),
            snapshot(json!({ "sceneGraphics": [{ "itemId": "A" }] })),
        )
        .await;
    assert_eq!(bad.unwrap_err().code(), "E_BAD_PAYLOAD");
}

/// The words of a scene's graphic are made ready when it is given, never on a
/// frame: each once, and none again because another changed.
#[tokio::test]
async fn its_words_are_shaped_before_the_scene_airs_and_only_new_ones() {
    let dir = package();
    let mut e = Engine::loaded(&dir, Value::Null).await;
    let named = |item: &str, name: &str| json!({ "itemId": item, "templateId": "name", "fields": { "name": name }, "seconds": null });
    let prep = e.state.text_prep().expect("the text worker");
    let shaped = || prep.shaped_total.load(Ordering::SeqCst);
    let before = shaped();
    e.give(json!([named("A", "Ana"), named("B", "Ben")])).await;
    assert_eq!(shaped() - before, 2);
    let ink = |bytes: &[u8]| {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[..3] == WHITE)
            .count()
    };
    let t = e.cut("A").await;
    e.view(t, [IN_NAME]).await;
    let ana = ink(&e.render.readback_view().await);
    assert!(
        ana > 500,
        "Ana's name is drawn on her scene's first frame: {ana} px"
    );

    e.give(json!([named("A", "Ana"), named("B", "Benedikta")]))
        .await;
    assert_eq!(shaped() - before, 3, "B's words are new, A's are not");
    e.view(t + 1, [IN_NAME]).await;
    assert_eq!(
        ink(&e.render.readback_view().await),
        ana,
        "A's picture did not change"
    );
    let t = e.cut("B").await;
    e.view(t, [IN_NAME]).await;
    assert!(ink(&e.render.readback_view().await) > 500);
    assert_eq!(
        prep.misses_total.load(Ordering::SeqCst),
        0,
        "no frame waited for words"
    );
}
