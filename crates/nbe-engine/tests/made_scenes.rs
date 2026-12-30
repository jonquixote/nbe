//! SPEC v0.4.46 row 37: scenes made and changed on the board while the show
//! runs.
//!
//! `rundown.items`, a load and a resync name the scenes that are not as the
//! package has them, each with what is in it, the lowest first. The control
//! plane's half is `packages/control-plane/src/scenes.test.ts`.
//!
//! Pixels, through the real render loop, the dropped_media shape. GPU
//! required; no adapter fails loudly. The file put into scenes is a phone's
//! clip: 720x1280 upright, with a tone, its corners red, green over blue,
//! white.

use nbe_engine::directive::{DirectiveError, DirectiveHandler};
use nbe_engine::live::{CaptureHandle, FrameMailbox, FramePixels, LiveFrame, LIVE_LOSS_MS};
use nbe_engine::render::{RenderLoop, PREVIEW_H, PREVIEW_W, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{
    command, DirectiveFrame, DirectiveKind, EngineFrame, InputState, MediaState, PROTOCOL_VERSION,
};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

type Px = [u8; 3];
const RED: Px = [255, 0, 0];
const GREEN: Px = [0, 255, 0];
const BLUE: Px = [0, 0, 255];
const BLACK: Px = [0, 0, 0];

const LEFT: (f32, f32) = (0.25, 0.5);
const RIGHT: (f32, f32) = (0.75, 0.5);

/// Three scenes: GREEN, a fill; HOST, blue with a red box on its right half;
/// CAM, a camera of the package's own.
fn package() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([12, 200, 90, 255]))
        .save(dir.path().join("media/slate.png"))
        .unwrap();
    let manifest = json!({
        "manifestVersion": "0.4",
        "network": { "id": "nbe", "name": "T" },
        "show": {
            "id": "s", "title": "T", "fallbackAssetId": "slate",
            "video": { "width": 1920, "height": 1080, "frameRate": 30, "colorSpace": "rec709" },
            "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16, "truePeakDbtp": -1.5 }
        },
        "assets": [{ "id": "slate", "kind": "image", "source": "media/slate.png" }],
        "scenes": [
            { "id": "GREEN", "elements": [fill("fill", "#00ff00", 0)] },
            { "id": "HOST", "elements": [fill("back", "#0000ff", 0), red_box(1)] },
            { "id": "CAM", "elements": [camera("own", 0)] }
        ],
        "overlays": [{ "id": "OV", "elements": [inset("HOST", 0, [0.0, 0.0, 0.5, 0.5])] }],
        "control": { "bindings": [] },
        "rundown": { "id": "R", "items": [
            { "id": "A", "kind": "sceneRef", "sceneRef": "GREEN" },
            { "id": "B", "kind": "sceneRef", "sceneRef": "HOST" },
            { "id": "C", "kind": "sceneRef", "sceneRef": "CAM" }
        ]}
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    dir
}

fn fill(id: &str, color: &str, z: i64) -> Value {
    json!({ "id": id, "kind": "graphic", "z": z, "templateId": "t", "fields": { "color": color } })
}

fn red_box(z: i64) -> Value {
    let mut e = fill("box", "#ff0000", z);
    e["transform"] = json!({ "x": 0.5, "y": 0.0, "w": 0.5, "h": 1.0 });
    e
}

fn camera(id: &str, z: i64) -> Value {
    json!({ "id": format!("camera-{id}"), "kind": "camera", "z": z, "cameraId": id })
}

/// The phone's clip, as an element of a scene; in a box, or as it is.
fn clip(z: i64, at: Option<[f64; 4]>) -> Value {
    let mut e = json!({ "id": "storm", "kind": "clip", "z": z, "assetId": "storm" });
    if let Some([x, y, w, h]) = at {
        e["transform"] = json!({ "x": x, "y": y, "w": w, "h": h });
    }
    e
}

/// Another scene, as one picture in a box (v0.4.46 row 60).
fn inset(of: &str, z: i64, [x, y, w, h]: [f64; 4]) -> Value {
    json!({ "id": format!("in-{of}"), "kind": "sceneRef", "z": z, "sceneRef": of,
            "transform": { "x": x, "y": y, "w": w, "h": h } })
}

/// The right lower quarter.
const QUARTER: [f64; 4] = [0.5, 0.5, 0.5, 0.5];

fn with(mut element: Value, key: &str, value: Value) -> Value {
    element[key] = value;
    element
}

fn file() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/media/phone_sideways_720_vfr.mp4");
    json!({ "id": "storm", "file": path, "kind": "video" })
}

fn scene(id: &str, elements: Vec<Value>) -> Value {
    json!({ "id": id, "elements": elements })
}

/// The item `<scene>-item`, showing that scene.
fn item(scene: &str) -> Value {
    json!({ "id": format!("{scene}-item"), "of": null, "sceneRef": scene })
}

/// What of the show is not as written: the added items, the files, the scenes.
#[derive(Clone, Default)]
struct Changed {
    items: Vec<Value>,
    media: Vec<Value>,
    scenes: Vec<Value>,
}

struct Engine {
    state: Arc<EngineState>,
    out: Arc<OutgoingQueue>,
    handler: DirectiveHandler,
    render: RenderLoop,
    sv: u64,
    frame: u64,
    dir: tempfile::TempDir,
}

impl Engine {
    async fn new(first: Value) -> Engine {
        static CAMERAS: Once = Once::new();
        CAMERAS.call_once(|| {
            std::env::set_var(
                "NBE_CAMERAS",
                "own=synthetic,late=synthetic:700,dead=no-such-device",
            )
        });
        let state = Arc::new(EngineState::new(30));
        let out = Arc::new(OutgoingQueue::default());
        let handler = DirectiveHandler::new(state.clone(), out.clone());
        let render = RenderLoop::new(state.clone()).await.unwrap_or_else(|e| {
            panic!("wgpu adapter unavailable; tests must FAIL loudly, not skip: {e}")
        });
        let mut e = Engine {
            state,
            out,
            handler,
            render,
            sv: 0,
            frame: 0,
            dir: package(),
        };
        let mut payload = first;
        payload["packagePath"] = json!(e.dir.path().to_string_lossy());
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
        let done = self
            .handler
            .apply(&DirectiveFrame {
                v: PROTOCOL_VERSION.into(),
                kind: DirectiveKind::Directive,
                seq: self.sv,
                state_version: self.sv,
                command: command.into(),
                target,
                payload,
            })
            .await;
        if [command::RUNDOWN_ITEMS, "element.set"].contains(&command) {
            self.softly();
        }
        done
    }

    /// What a change brings in and takes out, and a file that is ready, comes
    /// and goes over 9 frames (v0.4.46 row 65): these tests ask for what is
    /// there then.
    fn softly(&mut self) {
        let now = self.state.master_frame().unwrap_or(0);
        self.frame = self.frame.max(now + 10);
    }

    async fn change(&mut self, to: &Changed) {
        self.change_with(to, json!({})).await;
    }

    /// The same, with whatever else the one step changed.
    async fn change_with(&mut self, to: &Changed, more: Value) {
        let mut payload =
            json!({ "added": to.items, "graphics": [], "media": to.media, "scenes": to.scenes });
        for (key, v) in more.as_object().unwrap() {
            payload[key] = v.clone();
        }
        self.send(command::RUNDOWN_ITEMS, json!({}), payload)
            .await
            .unwrap();
    }

    fn draw(&mut self) {
        self.frame += 1;
        self.render
            .render_frame(self.frame, Some(Duration::from_secs(5)));
    }

    /// Draw until no file is being prepared.
    async fn settled(&mut self) {
        let until = Instant::now() + Duration::from_secs(40);
        while Instant::now() < until {
            self.draw();
            for f in self.out.drain() {
                if let EngineFrame::Media { media, .. } = f {
                    if media.iter().all(|m| m.state != MediaState::Loading) {
                        assert!(media.iter().all(|m| m.state == MediaState::Ready));
                        self.softly();
                        return;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the files were not prepared within 40 s");
    }

    /// Cut to `item`; the cut is over at the next frame drawn.
    async fn cut(&mut self, item: &str) {
        let cut = json!({ "transition": "cut" });
        self.send("view.cut", json!({ "itemRef": item }), cut)
            .await
            .unwrap();
        self.state
            .view_item_start_frame
            .store(self.frame + 1, std::sync::atomic::Ordering::SeqCst);
        *self.state.transition.lock().unwrap() = None;
    }

    /// Draw one more frame and read places of the View.
    async fn view<const N: usize>(&mut self, at: [(f32, f32); N]) -> [Px; N] {
        self.draw();
        let bytes = self.render.readback_view().await;
        at.map(|p| pixel(&bytes, VIEW_W, VIEW_H, p))
    }

    async fn preview<const N: usize>(&mut self, at: [(f32, f32); N]) -> [Px; N] {
        self.draw();
        let bytes = self.render.readback_preview().await;
        at.map(|p| pixel(&bytes, PREVIEW_W, PREVIEW_H, p))
    }

    /// Whether the View shows the whole clip in this box, upright.
    async fn shows_the_clip(&mut self, [x, y, w, h]: [f32; 4]) -> bool {
        let at = |a: f32, b: f32| (x + w * a, y + h * b);
        let shown = self
            .view([at(0.12, 0.1), at(0.88, 0.1), at(0.12, 0.9), at(0.88, 0.9)])
            .await;
        // Its red is read as BT.709's, as the file does not say.
        let clip = [[255, 24, 0], [0, 216, 0], [0, 15, 255], [255, 255, 255]];
        let it_does = shown.iter().zip(clip).all(|(a, b)| near(*a, b));
        if !it_does {
            eprintln!("frame {} shows {shown:?}", self.frame);
        }
        it_does
    }

    fn has_scene(&self, id: &str) -> bool {
        let pkg = self.state.package.lock().unwrap();
        pkg.as_ref().unwrap().scenes.contains_key(id)
    }

    /// The assets an item plays.
    fn plays(&self, item: &str) -> Vec<String> {
        let map = self.state.item_audio.lock().unwrap();
        let sources = map.get(item).into_iter().flatten();
        sources.map(|s| s.asset_id.clone()).collect()
    }

    /// Whether the slate is up as soon as macOS has said that there is no
    /// such camera, which takes it seconds on a hot Mac: not when the 5 s are
    /// over that one that is starting is awaited.
    async fn slate_for_the_dead(&mut self) -> bool {
        let failed = |live: &nbe_engine::live::LiveInputs| match live.devices.frame() {
            EngineFrame::Devices { inputs, .. } => inputs
                .iter()
                .any(|i| i.input == "camera:dead" && i.state == InputState::Failed),
            other => panic!("{other:?}"),
        };
        let until = Instant::now() + Duration::from_secs(20);
        while !failed(&self.state.live) {
            assert!(Instant::now() < until, "macOS says nothing of it");
            self.slate_within(1).await;
        }
        self.slate_within(1_000).await
    }

    /// Until these are the sources that run.
    async fn runs_only(&mut self, these: &[&str]) {
        let until = Instant::now() + Duration::from_secs(5);
        while runs(self) != these {
            assert!(Instant::now() < until, "still {:?}", runs(self));
            self.slate_within(10).await;
        }
    }

    /// Draw for so long, as the show would; whether the slate was ever up.
    async fn slate_within(&mut self, ms: u64) -> bool {
        let until = Instant::now() + Duration::from_millis(ms);
        let mut up = false;
        while Instant::now() < until {
            self.draw();
            up |= self
                .state
                .fallback_held_by(nbe_engine::state::FallbackSource::LiveLoss);
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        up
    }
}

fn pixel(bytes: &[u8], w: u32, h: u32, (x, y): (f32, f32)) -> Px {
    let at = (((y * h as f32) as u32 * w + (x * w as f32) as u32) * 4) as usize;
    [bytes[at], bytes[at + 1], bytes[at + 2]]
}

/// The coding of the clip moves its flat colours a few levels.
fn near(a: Px, b: Px) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 6)
}

fn runs(e: &Engine) -> Vec<String> {
    e.state.live.video_source_ids()
}

fn made(elements: Vec<Value>) -> Changed {
    Changed {
        items: vec![item("scene-x")],
        scenes: vec![scene("scene-x", elements)],
        ..Changed::default()
    }
}

#[tokio::test]
async fn a_scene_made_shows_what_is_in_it_the_lowest_first() {
    let mut e = Engine::new(json!({})).await;
    e.cut("A").await;
    e.change(&made(vec![fill("fill", "#00ff00", 0), red_box(1)]))
        .await;
    assert_eq!(
        e.view([LEFT, RIGHT]).await,
        [GREEN; 2],
        "the View is as it was"
    );
    e.send(
        "preview.set",
        json!({}),
        json!({ "itemRef": "scene-x-item" }),
    )
    .await
    .unwrap();
    assert_eq!(e.preview([LEFT, RIGHT]).await, [GREEN, RED]);
    e.cut("scene-x-item").await;
    assert_eq!(e.view([LEFT, RIGHT]).await, [GREEN, RED]);

    // The box behind the fill, on the air, at the next frame.
    e.change(&made(vec![red_box(0), fill("fill", "#00ff00", 1)]))
        .await;
    assert_eq!(e.view([LEFT, RIGHT]).await, [GREEN; 2]);
    // And nothing in it at all.
    e.change(&made(vec![])).await;
    assert_eq!(e.view([LEFT, RIGHT]).await, [BLACK; 2]);
}

/// v0.4.46 row 65: on the air it comes and goes over a few frames, in every
/// one of them a little more, or less.
#[tokio::test]
async fn what_is_put_in_on_the_air_comes_softly_and_goes_softly() {
    let mut e = Engine::new(json!({})).await;
    let red = || fill("back", "#ff0000", 0);
    e.change(&made(vec![red()])).await;
    e.cut("scene-x-item").await;
    e.draw();
    for comes in [true, false] {
        let mut now = vec![red()];
        now.extend(comes.then(|| fill("over", "#0000ff", 1)));
        // What the last change began is over, by the show's clock too.
        while e.state.master_frame().unwrap() <= e.frame {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let from = e.state.master_frame().unwrap();
        e.change(&made(now)).await;
        let there = e.frame;
        e.frame = from - 1;
        let mut blue = Vec::new();
        while e.frame < there {
            let [[_, _, b]] = e.view([LEFT]).await;
            blue.push(b);
        }
        let ends = (blue[0], *blue.last().unwrap());
        assert_eq!(ends, if comes { (0, 255) } else { (255, 0) }, "{blue:?}");
        let on = |w: &[u8]| if comes { w[1] >= w[0] } else { w[1] <= w[0] };
        assert!(blue.windows(2).all(on), "{blue:?}");
        let steps: std::collections::BTreeSet<u8> = blue.iter().copied().collect();
        assert_eq!(steps.len(), 10, "nine frames: {blue:?}");
    }
}

#[tokio::test]
async fn a_scene_of_the_packages_is_itself_again_when_it_is_not_changed() {
    let mut e = Engine::new(json!({})).await;
    e.cut("B").await;
    assert_eq!(e.view([LEFT, RIGHT]).await, [BLUE, RED]);
    let host = |elements| Changed {
        scenes: vec![scene("HOST", elements)],
        ..Changed::default()
    };
    e.change(&host(vec![red_box(0)])).await;
    assert_eq!(e.view([LEFT, RIGHT]).await, [BLACK, RED], "the back is out");
    e.change(&host(vec![fill("fill", "#00ff00", 0)])).await;
    assert_eq!(e.view([LEFT, RIGHT]).await, [GREEN; 2], "changed twice");
    e.change(&Changed::default()).await;
    assert_eq!(e.view([LEFT, RIGHT]).await, [BLUE, RED], "as written");
}

#[tokio::test]
async fn one_taken_out_stays_for_as_long_as_it_is_shown() {
    let mut e = Engine::new(json!({})).await;
    e.change(&made(vec![red_box(0)])).await;
    e.cut("scene-x-item").await;
    e.change(&Changed::default()).await;
    assert_eq!(e.view([LEFT, RIGHT]).await, [BLACK, RED], "on the air");
    e.cut("A").await;
    e.change(&Changed::default()).await;
    assert!(!e.has_scene("scene-x"));
    assert!(e.has_scene("HOST"));
}

#[tokio::test]
async fn a_file_is_whole_in_the_middle_of_its_box() {
    let mut e = Engine::new(json!({})).await;
    let with = |elements| Changed {
        media: vec![file()],
        ..made(elements)
    };
    let fill = || fill("fill", "#00ff00", 0);
    let right = Some([0.5, 0.0, 0.5, 1.0]);
    e.change(&with(vec![fill(), clip(1, right)])).await;
    e.cut("scene-x-item").await;
    assert_eq!(e.view([LEFT, RIGHT]).await, [GREEN; 2], "not ready yet");
    assert!(e.plays("scene-x-item").is_empty());
    e.settled().await;
    // As high as the View, 0.3164 of it wide, in the middle of its half.
    let wide = 720.0 / 1280.0 * 9.0 / 16.0;
    e.cut("scene-x-item").await;
    assert!(e.shows_the_clip([0.75 - wide / 2.0, 0.0, wide, 1.0]).await);
    assert_eq!(e.view([LEFT, (0.52, 0.5)]).await, [GREEN; 2]);
    assert_eq!(e.plays("scene-x-item"), ["storm"]);

    // Its box a quarter of the View, at the left: it moves, still whole.
    let corner = Some([0.0, 0.0, 0.5, 0.5]);
    e.change(&with(vec![fill(), clip(1, corner)])).await;
    e.cut("scene-x-item").await;
    let half = wide / 2.0;
    assert!(e.shows_the_clip([0.25 - half / 2.0, 0.0, half, 0.5]).await);
    assert_eq!(e.view([RIGHT]).await, [GREEN]);

    // No box: where its own scene has it.
    e.change(&with(vec![fill(), clip(1, None)])).await;
    e.cut("scene-x-item").await;
    assert!(e.shows_the_clip([0.5 - wide / 2.0, 0.0, wide, 1.0]).await);

    // Out of the show with the last scene that has it, and not before.
    let mut out = with(vec![fill(), clip(1, None)]);
    out.items.clear();
    out.scenes.clear();
    out.media.clear();
    e.change(&out).await;
    e.cut("scene-x-item").await;
    assert!(
        e.shows_the_clip([0.5 - wide / 2.0, 0.0, wide, 1.0]).await,
        "the View has it"
    );
    e.cut("A").await;
    e.change(&out).await;
    e.draw();
    assert!(e.render.resident_loops().is_empty());
    assert!(!e.has_scene("scene-x") && !e.has_scene("storm"));
}

/// v0.4.46 row 87: a video of either kind and a picture, each with nothing on
/// the left and half of a yellow on the right, over blue.
#[tokio::test]
async fn what_is_seen_through_in_a_file_is_seen_through_in_the_show() {
    let mut e = Engine::new(json!({})).await;
    let glass = image::RgbaImage::from_fn(64, 36, |x, _| {
        image::Rgba(if x < 32 { [0; 4] } else { [255, 255, 0, 128] })
    });
    let png = e.dir.path().join("glass.png");
    glass.save(&png).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/media");
    for (file, kind) in [
        (fixtures.join("half_straight.mov"), "video"),
        (fixtures.join("half_premultiplied.mov"), "video"),
        (png, "image"),
    ] {
        let id = file.file_stem().unwrap().to_string_lossy().into_owned();
        let shown = json!({ "id": "glass", "kind": "clip", "assetId": id, "z": 1 });
        e.change(&Changed {
            media: vec![json!({ "id": id, "file": file, "kind": kind })],
            ..made(vec![fill("fill", "#0000ff", 0), shown])
        })
        .await;
        e.settled().await;
        e.cut("scene-x-item").await;
        // Half way over the edge between them there is a quarter of the
        // yellow, and nothing of the black that a file has where it is clear.
        let [left, right, edge] = e.view([LEFT, RIGHT, (0.5, 0.5)]).await;
        let near = |a: Px, b: Px| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 14);
        assert!(near(left, BLUE), "{id}: {left:?}");
        assert!(near(right, [128, 128, 127]), "{id}: {right:?}");
        assert!(near(edge, [66, 66, 189]), "{id}: {edge:?}");
        e.cut("A").await;
    }
}

#[tokio::test]
async fn a_files_own_scene_takes_something_more() {
    let mut e = Engine::new(json!({})).await;
    let wide = 720.0 / 1280.0 * 9.0 / 16.0;
    let whole = [0.5 - wide / 2.0, 0.0, wide, 1.0];
    // Named in the same step as the file, before it is ready.
    let mut show = Changed {
        items: vec![item("storm")],
        media: vec![file()],
        scenes: vec![scene(
            "storm",
            vec![fill("fill", "#00ff00", 0), clip(1, None)],
        )],
    };
    e.change(&show).await;
    e.settled().await;
    e.cut("storm-item").await;
    assert!(e.shows_the_clip(whole).await);
    assert_eq!(e.view([(0.1, 0.5)]).await, [GREEN]);
    assert_eq!(e.plays("storm-item"), ["storm"]);
    show.scenes.clear();
    e.change(&show).await;
    e.cut("storm-item").await;
    assert!(
        e.shows_the_clip(whole).await,
        "its own scene again, as it was"
    );
    assert_eq!(e.view([(0.1, 0.5)]).await, [BLACK]);
}

#[tokio::test]
async fn what_a_hand_changed_of_it_is_there_when_it_comes_back() {
    let mut e = Engine::new(json!({})).await;
    let show = made(vec![fill("fill", "#00ff00", 0), red_box(1)]);
    e.change(&show).await;
    let hide = json!({ "elementId": "box", "scope": "scene-x", "patch": { "visible": false } });
    e.send("element.set", json!({}), hide).await.unwrap();
    e.cut("scene-x-item").await;
    assert_eq!(e.view([LEFT, RIGHT]).await, [GREEN; 2]);
    e.cut("A").await;
    e.change(&Changed::default()).await;
    assert!(!e.has_scene("scene-x"));
    // Another step meanwhile says every change there is, this one too.
    let kept = json!({ "elementPatches": { "scene-x/box": { "visible": false } } });
    e.change_with(&Changed::default(), kept).await;
    // Undone: the control plane sends the scene, and no change of an element.
    e.change(&show).await;
    e.cut("scene-x-item").await;
    assert_eq!(e.view([LEFT, RIGHT]).await, [GREEN; 2], "still hidden");
    // A step that changes both says both, and they air in the same frame.
    e.change_with(
        &made(vec![red_box(0)]),
        json!({ "elementPatches": { "scene-x/box": { "transform": { "x": 0.0, "y": 0.0, "w": 0.5, "h": 1.0 } } } }),
    )
    .await;
    assert_eq!(e.view([LEFT, RIGHT]).await, [RED, BLACK]);
}

#[tokio::test]
async fn a_load_and_a_resync_carry_them() {
    let all = json!({
        "addedItems": [item("scene-x"), item("storm")],
        "addedMedia": [file()],
        "changedScenes": [
            scene("scene-x", vec![fill("fill", "#00ff00", 0), red_box(1)]),
            scene("HOST", vec![red_box(0)]),
        ],
        "elementPatches": { "HOST/box": { "opacity": 0.0 } },
    });
    let mut e = Engine::new(all.clone()).await;
    e.settled().await;
    e.cut("scene-x-item").await;
    assert_eq!(e.view([LEFT, RIGHT]).await, [GREEN, RED]);
    e.cut("B").await;
    assert_eq!(
        e.view([LEFT, RIGHT]).await,
        [BLACK; 2],
        "changed and hidden"
    );

    // An engine that starts anew in the middle of the show.
    let snapshot = |e: &Engine, version: u64, more: Value| {
        let mut s = json!({
            "showState": "RUNNING",
            "packagePath": e.dir.path().to_string_lossy(),
            "packageLoadStateVersion": version,
            "viewItem": "scene-x-item",
            "viewItemStartFrame": 0,
        });
        for (key, v) in more.as_object().unwrap() {
            s[key] = v.clone();
        }
        s
    };
    let again = snapshot(&e, 77, all);
    e.send(command::RESYNC, json!({}), again).await.unwrap();
    assert_eq!(e.view([LEFT, RIGHT]).await, [GREEN, RED]);
    // One that says nothing of them changes nothing; one with none has none.
    let nothing_said = snapshot(&e, 77, json!({ "addedItems": [item("scene-x")] }));
    e.send(command::RESYNC, json!({}), nothing_said)
        .await
        .unwrap();
    assert_eq!(e.view([LEFT, RIGHT]).await, [GREEN, RED]);
    let mut none = snapshot(
        &e,
        77,
        json!({ "addedItems": [], "addedMedia": [], "changedScenes": [], "elementPatches": {} }),
    );
    none["viewItem"] = json!("B");
    e.send(command::RESYNC, json!({}), none).await.unwrap();
    assert_eq!(e.view([LEFT, RIGHT]).await, [BLUE, RED], "as written");

    // What does not read is refused whole.
    let bad = json!({ "added": [], "graphics": [], "media": [], "scenes": [{ "id": "HOST" }] });
    let refused = e.send(command::RUNDOWN_ITEMS, json!({}), bad).await;
    assert!(matches!(refused, Err(DirectiveError::Invalid(why)) if why.contains("scenes")));
    assert_eq!(e.view([LEFT, RIGHT]).await, [BLUE, RED]);
}

#[tokio::test]
async fn a_camera_opens_when_a_scene_has_it_and_nothing_waits_for_it() {
    let mut e = Engine::new(json!({})).await;
    assert_eq!(runs(&e), ["camera:own"], "the package's");
    let show = made(vec![fill("fill", "#00ff00", 0), camera("late", 1)]);

    // Made, and on the air before the device has opened: 700 ms.
    let asked = Instant::now();
    e.change(&show).await;
    e.cut("scene-x-item").await;
    let took = asked.elapsed();
    assert!(took < Duration::from_millis(350), "waited {took:?} for it");
    assert_eq!(e.view([LEFT]).await, [GREEN], "what is under it, meanwhile");
    assert!(
        !e.slate_within(1_500).await,
        "it was not lost before it came"
    );
    let [left] = e.view([(0.02, 0.02)]).await;
    assert_ne!(left, GREEN, "its picture is over the fill");
    assert_eq!(runs(&e), ["camera:late", "camera:own"]);

    // The package's own runs on with no scene showing it; the other does not.
    e.cut("A").await;
    let without = Changed {
        scenes: vec![scene("CAM", vec![])],
        ..Changed::default()
    };
    e.change(&without).await;
    e.change(&without).await;
    let until = Instant::now() + Duration::from_secs(5);
    while runs(&e) != ["camera:own"] {
        assert!(Instant::now() < until, "still {:?}", runs(&e));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // One that cannot be opened is a camera lost on the View, at once: it is
    // not awaited as one that is starting is.
    e.change(&made(vec![fill("fill", "#00ff00", 0)])).await;
    e.cut("scene-x-item").await;
    assert!(!e.slate_within(100).await);
    e.change(&made(vec![camera("dead", 0)])).await;
    assert!(e.slate_for_the_dead().await);
    // It keeps its place, with no device: the board has a row for it, to
    // choose another one on (row 39).
    assert_eq!(runs(&e), ["camera:dead", "camera:own"]);
}

/// The show with the camera `late` on the View, which takes `frames` to leave.
async fn with_a_camera_that_leaves(frames: u64) -> Engine {
    let mut e = Engine::new(json!({})).await;
    let slow = json!({ "kind": "fade", "durationFrames": frames });
    let late = with(camera("late", 0), "entrance", slow);
    e.change(&made(vec![late])).await;
    e.cut("scene-x-item").await;
    e.runs_only(&["camera:late", "camera:own"]).await;
    e
}

/// v0.4.46 row 65: one that is taken out on the air is seen until it has left
/// the picture, and is closed then with nobody asking.
#[tokio::test]
async fn a_camera_taken_out_on_the_air_runs_until_it_has_left() {
    let mut e = with_a_camera_that_leaves(60).await;
    let from = e.state.master_frame().unwrap();
    e.change(&made(vec![])).await;
    while e.state.master_frame().unwrap() < from + 50 {
        assert_eq!(runs(&e), ["camera:late", "camera:own"]);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    e.runs_only(&["camera:own"]).await;
}

/// It does not stay open when the show is stopped meanwhile, or when a resync
/// says that it is not there.
#[tokio::test]
async fn a_camera_on_its_way_out_is_closed_with_the_clock_and_by_a_resync() {
    let mut e = with_a_camera_that_leaves(600).await;
    e.change(&made(vec![])).await;
    assert_eq!(runs(&e), ["camera:late", "camera:own"]);
    e.state.clock.lock().unwrap().stop();
    e.runs_only(&["camera:own"]).await;

    let mut e = with_a_camera_that_leaves(600).await;
    let show = made(vec![]);
    let without = json!({
        "packagePath": e.dir.path().to_string_lossy(), "viewItem": "scene-x-item",
        "addedItems": show.items, "addedMedia": show.media, "changedScenes": show.scenes,
    });
    e.send(command::RESYNC, json!({}), without).await.unwrap();
    e.runs_only(&["camera:own"]).await;
}

/// v0.4.46 row 43: a camera is lost when it gives nothing while the show goes
/// on, not when the whole machine stood still for a moment.
#[tokio::test]
async fn a_machine_that_stood_still_does_not_lose_its_camera() {
    let mut e = Engine::new(json!({})).await;
    struct Mine;
    impl CaptureHandle for Mine {}
    let mine = Arc::new(FrameMailbox::default());
    let live = &e.state.live;
    live.add_video_source("camera:mine".into(), mine.clone(), Box::new(Mine));
    let mut seq = 0;
    let mut picture = || {
        seq += 1;
        mine.publish(LiveFrame {
            width: 2,
            height: 2,
            pixels: FramePixels::Packed([0, 0, 255, 255].repeat(4)),
            seq,
        });
    };
    picture();
    e.change(&made(vec![camera("mine", 0)])).await;
    e.cut("scene-x-item").await;
    for _ in 0..10 {
        picture();
        assert!(!e.slate_within(30).await, "it runs");
    }
    assert_eq!(e.view([LEFT]).await, [RED]);

    // Neither the show nor the camera went on: nothing is drawn meanwhile.
    std::thread::sleep(Duration::from_millis(LIVE_LOSS_MS + 300));
    assert!(
        !e.slate_within(30).await,
        "the machine was away, not the camera"
    );
    picture();
    assert_eq!(e.view([LEFT]).await, [RED]);

    // The show goes on without the camera: it is lost, and not before time.
    assert!(!e.slate_within(LIVE_LOSS_MS - 100).await);
    assert!(e.slate_within(300).await);
    e.cut("A").await;
    // It is back, and gone again while another scene is on: taken, it is lost
    // at once.
    picture();
    assert!(!e.slate_within(LIVE_LOSS_MS + 200).await, "not on the View");
    assert_eq!(e.view([LEFT]).await, [GREEN]);
    e.cut("scene-x-item").await;
    e.draw();
    let held = nbe_engine::state::FallbackSource::LiveLoss;
    assert!(e.state.fallback_held_by(held));
}

/// v0.4.46 row 60: another scene in this one is drawn whole first, and shown
/// as one picture: in its box, with what is behind it seen where it has
/// nothing, and what is done to it done to all of it at once.
#[tokio::test]
async fn a_scene_in_a_scene_is_one_picture() {
    let mut e = Engine::new(json!({})).await;
    let back = || fill("fill", "#00ff00", 0);
    let (blue, red, outside) = ((0.6, 0.75), (0.9, 0.75), (0.25, 0.25));
    let host = || inset("HOST", 1, QUARTER);
    e.change(&made(vec![back(), host()])).await;
    e.cut("scene-x-item").await;
    assert_eq!(e.view([outside, blue, red]).await, [GREEN, BLUE, RED]);
    e.cut("A").await;
    let next = json!({ "itemRef": "scene-x-item" });
    e.send("preview.set", json!({}), next).await.unwrap();
    assert_eq!(e.preview([outside, blue, red]).await, [GREEN, BLUE, RED]);

    // Half there: all of it, not the box over its own background.
    e.cut("scene-x-item").await;
    let half = with(host(), "opacity", json!(0.5));
    e.change(&made(vec![back(), half])).await;
    let [_, left, right] = e.view([outside, blue, red]).await;
    assert!(near(left, [0, 128, 128]), "{left:?}");
    assert!(near(right, [128, 128, 0]), "{right:?}");

    // A part of it, its right half, in the whole box; and its blue taken out.
    let crop = json!({ "x": 0.5, "y": 0.5, "w": 0.5, "h": 0.5,
                       "crop": { "u": 0.5, "v": 0.0, "w": 0.5, "h": 1.0 } });
    e.change(&made(vec![back(), with(host(), "transform", crop)]))
        .await;
    assert_eq!(e.view([outside, blue, red]).await, [GREEN, RED, RED]);
    let key = json!({ "enabled": true, "color": "blue" });
    e.change(&made(vec![back(), with(host(), "chromaKey", key)]))
        .await;
    assert_eq!(e.view([outside, blue, red]).await, [GREEN, GREEN, RED]);

    // It is changed: so is every place it is in. Where it has nothing now,
    // what is behind it is seen.
    let mut show = made(vec![back(), host()]);
    show.scenes.push(scene("HOST", vec![red_box(0)]));
    e.change(&show).await;
    assert_eq!(e.view([outside, blue, red]).await, [GREEN, GREEN, RED]);
}

/// Colours that are half there keep their strength on their way through.
#[tokio::test]
async fn what_is_half_there_in_it_is_half_there_outside_it() {
    let mut e = Engine::new(json!({})).await;
    let half = || with(fill("half", "#ff0000", 1), "opacity", json!(0.5));
    e.change(&made(vec![fill("fill", "#00ff00", 0), half()]))
        .await;
    e.cut("scene-x-item").await;
    let plainly = e.view([LEFT]).await;
    let mut show = made(vec![
        fill("fill", "#00ff00", 0),
        inset("HOST", 1, [0.0, 0.0, 1.0, 1.0]),
    ]);
    show.scenes.push(scene("HOST", vec![half()]));
    e.change(&show).await;
    let [there] = e.view([LEFT]).await;
    assert!(near(there, plainly[0]), "{there:?} is not {plainly:?}");
}

/// SPEC §7.6: what is in a group is moved, hidden and laid over the rest with
/// it, and is nowhere else.
#[tokio::test]
async fn a_group_is_one_thing() {
    let mut e = Engine::new(json!({})).await;
    let patch = with(
        fill("patch", "#0000ff", 9),
        "transform",
        json!({ "x": 0.0, "y": 0.0, "w": 0.5, "h": 1.0 }),
    );
    let group = json!({ "id": "both", "kind": "group", "z": 1, "children": ["box", "patch"],
                        "transform": { "x": 0.5, "y": 0.5, "w": 0.5, "h": 0.5 } });
    let all = |behind: bool| {
        let mut its = vec![red_box(8), patch.clone(), group.clone()];
        its.insert(if behind { 3 } else { 0 }, fill("fill", "#00ff00", 0));
        made(its)
    };
    let (blue, red, outside) = ((0.6, 0.75), (0.9, 0.75), (0.9, 0.25));
    e.change(&all(false)).await;
    e.cut("scene-x-item").await;
    assert_eq!(e.view([outside, blue, red]).await, [GREEN, BLUE, RED]);
    // Behind the fill, with everything that is in it.
    e.change(&all(true)).await;
    assert_eq!(e.view([outside, blue, red]).await, [GREEN; 3]);
    e.change(&all(false)).await;
    for (id, then) in [("box", [BLUE, GREEN]), ("both", [GREEN, GREEN])] {
        let hide = json!({ "elementId": id, "scope": "scene-x", "patch": { "visible": false } });
        e.send("element.set", json!({}), hide).await.unwrap();
        assert_eq!(e.view([blue, red]).await, then, "without {id}");
    }
}

/// v0.4.46 row 66: its colours and its edges are those of one picture, and get
/// there over the frames that the change asks for.
#[tokio::test]
async fn a_scene_in_a_scene_looks_as_one_picture_is_told_to() {
    let mut e = Engine::new(json!({})).await;
    let of = |look: Value| {
        let two = with(inset("HOST", 1, QUARTER), "effects", look);
        made(vec![fill("fill", "#00ff00", 0), two])
    };
    let (blue, red, outside) = ((0.6, 0.75), (0.9, 0.75), (0.25, 0.25));
    e.change(&of(json!({ "saturation": -1 }))).await;
    e.cut("scene-x-item").await;
    let grey = |y: u8| [y; 3];
    let [out, left, right] = e.view([outside, blue, red]).await;
    assert_eq!(out, GREEN);
    assert!(
        near(left, grey(18)) && near(right, grey(54)),
        "{left:?} {right:?}"
    );

    // Its two halves run into each other, and its corners are its own.
    e.change(&of(json!({ "blur": 1, "corners": 0.5 }))).await;
    let middle = (0.75, 0.75);
    let [out, both, corner] = e.view([outside, middle, (0.505, 0.51)]).await;
    assert_eq!([out, corner], [GREEN; 2]);
    assert!(near(both, [128, 0, 128]), "{both:?}");

    e.change(&of(json!({}))).await;
    assert_eq!(e.view([outside, blue, red]).await, [GREEN, BLUE, RED]);
    while e.state.master_frame().unwrap() == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let from = e.state.master_frame().unwrap();
    let patch = json!({ "effects": { "saturation": -1 } });
    let set =
        json!({ "elementId": "in-HOST", "scope": "scene-x", "patch": patch, "overFrames": 9 });
    e.send("element.set", json!({}), set).await.unwrap();
    e.frame = from - 1;
    let mut reds = Vec::new();
    while reds.last() != Some(&54) && reds.len() < 60 {
        let [[r, ..]] = e.view([red]).await;
        reds.push(r);
    }
    assert_eq!(reds[0], 255, "{reds:?}");
    let steps: std::collections::BTreeSet<u8> = reds.iter().copied().collect();
    assert_eq!((steps.len(), reds.last()), (10, Some(&54)), "{reds:?}");
    assert!(reds.is_sorted_by(|a, b| a >= b), "{reds:?}");
}

/// What a scene in a scene shows is heard, and once, however often it is
/// there; and its file is prepared, waited for and kept as one of the item's.
#[tokio::test]
async fn what_it_shows_is_heard_once_and_stays_in_the_show() {
    let mut e = Engine::new(json!({})).await;
    let mut show = made(vec![fill("fill", "#00ff00", 0), inset("storm", 1, QUARTER)]);
    show.media = vec![file()];
    e.change(&show).await;
    e.cut("scene-x-item").await;
    assert!(e.plays("scene-x-item").is_empty(), "not ready yet");
    e.settled().await;
    e.cut("scene-x-item").await;
    let wide = 720.0 / 1280.0 * 9.0 / 16.0;
    let there = [0.75 - wide / 4.0, 0.5, wide / 2.0, 0.5];
    assert!(e.shows_the_clip(there).await);
    assert_eq!(e.plays("scene-x-item"), ["storm"]);

    show.scenes[0] = scene(
        "scene-x",
        vec![
            clip(0, None),
            inset("storm", 1, QUARTER),
            with(
                inset("storm", 2, [0.0, 0.0, 0.5, 0.5]),
                "id",
                json!("again"),
            ),
        ],
    );
    e.change(&show).await;
    e.cut("scene-x-item").await;
    assert_eq!(e.plays("scene-x-item"), ["storm"], "once");
    assert!(e.shows_the_clip(there).await);

    // Out of the show, while the View shows it by way of the other scene.
    e.change(&Changed::default()).await;
    assert!(e.shows_the_clip(there).await);
    e.cut("A").await;
    e.change(&Changed::default()).await;
    e.draw();
    assert!(e.render.resident_loops().is_empty());
    assert!(!e.has_scene("scene-x") && !e.has_scene("storm"));
}

/// A camera in it is opened, and is one the View can lose.
#[tokio::test]
async fn a_camera_in_it_is_the_shows_camera() {
    let mut e = Engine::new(json!({})).await;
    // The show runs, with its camera on.
    e.slate_within(300).await;
    e.change(&made(vec![inset("CAM", 0, [0.0, 0.0, 1.0, 1.0])]))
        .await;
    e.cut("scene-x-item").await;
    assert!(!e.slate_within(1_500).await);
    assert_ne!(e.view([(0.02, 0.02)]).await, [BLACK], "its picture");
    let mut show = made(vec![inset("CAM", 0, [0.0, 0.0, 1.0, 1.0])]);
    show.scenes.push(scene("CAM", vec![camera("dead", 0)]));
    e.change(&show).await;
    assert!(e.slate_for_the_dead().await);
}

/// An overlay may be another scene too, over whatever is on.
#[tokio::test]
async fn an_overlay_can_be_a_scene() {
    let mut e = Engine::new(json!({})).await;
    e.cut("A").await;
    e.send("overlay.show", json!({ "overlayId": "OV" }), json!({}))
        .await
        .unwrap();
    for _ in 0..3 {
        e.draw();
    }
    let seen = e.view([(0.1, 0.25), (0.4, 0.25), (0.75, 0.75)]).await;
    assert_eq!(seen, [BLUE, RED, GREEN]);
}
