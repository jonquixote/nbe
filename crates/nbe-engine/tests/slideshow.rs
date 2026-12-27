//! SPEC §7.17 (v0.4.46 row 62): a slideshow, one picture after the other in
//! one box.
//!
//! Pixels, through the real render loop, the made_scenes shape. GPU required;
//! no adapter fails loudly. When each picture comes is counted in frames of
//! the show and never in time, so that a slow machine sees the same. How it
//! goes by itself is in `slides.rs`'s own tests; the control plane's half is
//! `packages/control-plane/src/slideshow.test.ts`.

use nbe_engine::channel::slides_frame;
use nbe_engine::directive::{DirectiveError, DirectiveHandler};
use nbe_engine::render::{RenderLoop, PREVIEW_H, PREVIEW_W, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{
    command, DirectiveFrame, DirectiveKind, EngineFrame, MediaState, PROTOCOL_VERSION,
};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

type Px = [u8; 3];
const RED: Px = [255, 0, 0];
const GREEN: Px = [0, 255, 0];
const BLUE: Px = [0, 0, 255];
const WHITE: Px = [255, 255, 255];
const BLACK: Px = [0, 0, 0];

const MIDDLE: (f32, f32) = (0.5, 0.5);
/// Beside an upright picture in the middle of the frame.
const EDGE: (f32, f32) = (0.1, 0.5);

/// How long a picture stays in these, and comes, in frames.
const STAYS: u64 = 30;
const COMES: u64 = 10;

/// A picture `w` by `h` of one colour.
fn picture(dir: &std::path::Path, id: &str, (w, h): (u32, u32), color: [u8; 4]) -> Value {
    let source = format!("media/{id}.png");
    image::RgbaImage::from_pixel(w, h, image::Rgba(color))
        .save(dir.join(&source))
        .unwrap();
    json!({ "id": id, "kind": "image", "source": source })
}

/// A slideshow of `ids` over the green fill, a second each and ten frames to
/// come, going as `more` says.
fn trip(ids: &[&str], more: Value) -> Value {
    let mut slides = json!({ "assetIds": ids, "seconds": 1, "changeSeconds": 1.0 / 3.0 });
    for (key, v) in more.as_object().unwrap() {
        slides[key] = v.clone();
    }
    json!({ "id": "trip", "kind": "slideshow", "z": 1, "slides": slides })
}

fn at(mut element: Value, [x, y, w, h]: [f64; 4]) -> Value {
    element["transform"] = json!({ "x": x, "y": y, "w": w, "h": h });
    element
}

fn fill(color: &str) -> Value {
    json!({ "id": "fill", "kind": "graphic", "z": 0, "templateId": "t", "fields": { "color": color } })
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
    /// A show whose scene SHOW has `slideshow` over green; `overlay` is one of
    /// its own.
    async fn new(slideshow: Value) -> Engine {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("media")).unwrap();
        let wide = (32, 18);
        let assets = [
            ("slate", wide, [12, 200, 90, 255]),
            ("red", wide, [255, 0, 0, 255]),
            ("blue", wide, [0, 0, 255, 255]),
            ("tall", (18, 32), [255, 255, 255, 255]),
            ("faint", wide, [255, 0, 0, 128]),
        ]
        .map(|(id, size, color)| picture(dir.path(), id, size, color));
        let mut small = at(trip(&["red", "blue"], json!({})), [0.0, 0.0, 0.2, 0.2]);
        small["id"] = json!("corner");
        let manifest = json!({
            "manifestVersion": "0.4",
            "network": { "id": "nbe", "name": "T" },
            "show": {
                "id": "s", "title": "T", "fallbackAssetId": "slate",
                "video": { "width": 1920, "height": 1080, "frameRate": 30, "colorSpace": "rec709" },
                "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16, "truePeakDbtp": -1.5 }
            },
            "assets": assets,
            "scenes": [
                { "id": "SHOW", "elements": [fill("#00ff00"), slideshow] },
                { "id": "BLACK", "elements": [] }
            ],
            "overlays": [{ "id": "OV", "elements": [small] }],
            "control": { "bindings": [] },
            "rundown": { "id": "R", "items": [
                { "id": "A", "kind": "sceneRef", "sceneRef": "SHOW" },
                { "id": "B", "kind": "sceneRef", "sceneRef": "BLACK" }
            ]}
        });
        std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
        let mut e = Self::bare(dir).await;
        let payload = json!({ "packagePath": e.dir.path().to_string_lossy() });
        e.send("show.load", json!({}), payload).await.unwrap();
        e.state.clock.lock().unwrap().start();
        e
    }

    async fn bare(dir: tempfile::TempDir) -> Engine {
        let state = Arc::new(EngineState::new(30));
        let out = Arc::new(OutgoingQueue::default());
        let handler = DirectiveHandler::new(state.clone(), out.clone());
        let render = RenderLoop::new(state.clone()).await.unwrap_or_else(|e| {
            panic!("wgpu adapter unavailable; tests must FAIL loudly, not skip: {e}")
        });
        Engine {
            state,
            out,
            handler,
            render,
            sv: 0,
            frame: 0,
            dir,
        }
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

    async fn step(&mut self, payload: Value) -> Result<(), DirectiveError> {
        let mut payload = payload;
        payload["elementId"] = json!("trip");
        self.send("slides.step", json!({}), payload).await
    }

    fn draw(&mut self) {
        self.frame += 1;
        self.render
            .render_frame(self.frame, Some(Duration::from_secs(5)));
    }

    /// Cut to `item`: the next frame drawn is its first.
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

    /// Draw `frames` frames, and read places of the last on the View.
    async fn after<const N: usize>(&mut self, frames: u64, at: [(f32, f32); N]) -> [Px; N] {
        for _ in 0..frames {
            self.draw();
        }
        let bytes = self.render.readback_view().await;
        at.map(|p| pixel(&bytes, VIEW_W, VIEW_H, p))
    }

    /// What the control plane is told: "view SHOW trip red".
    fn told(&self) -> Option<Vec<String>> {
        let EngineFrame::Slides { slides, .. } = slides_frame(&self.state)? else {
            panic!("no slides frame")
        };
        let say = |s: Option<String>| s.unwrap_or("-".into());
        Some(
            slides
                .into_iter()
                .map(|s| {
                    format!(
                        "{} {} {} {}",
                        s.on,
                        say(s.scene_id),
                        s.element_id,
                        say(s.asset_id)
                    )
                })
                .collect(),
        )
    }
}

fn pixel(bytes: &[u8], w: u32, h: u32, (x, y): (f32, f32)) -> Px {
    let at = (((y * h as f32) as u32 * w + (x * w as f32) as u32) * 4) as usize;
    [bytes[at], bytes[at + 1], bytes[at + 2]]
}

/// `part` of the way from `a` to `b`, to two levels.
fn is_between(px: Px, a: Px, b: Px, part: f32) -> bool {
    (0..3).all(|i| {
        let want = a[i] as f32 + (b[i] as f32 - a[i] as f32) * part;
        (px[i] as f32 - want).abs() <= 2.0
    })
}

/// How far the `n`th frame of a change is, from 1.
fn part(n: u64) -> f32 {
    n as f32 / (COMES + 1) as f32
}

#[tokio::test]
async fn one_picture_after_the_other_each_mixed_into_the_next() {
    let mut e = Engine::new(trip(&["red", "blue", "tall"], json!({}))).await;
    e.cut("A").await;
    assert_eq!(e.after(1, [MIDDLE, EDGE]).await, [RED; 2], "at once");
    assert_eq!(e.after(STAYS - 1, [MIDDLE]).await, [RED], "for its time");
    for n in 1..=COMES {
        let [px] = e.after(1, [MIDDLE]).await;
        assert!(
            is_between(px, RED, BLUE, part(n)),
            "frame {n} of the change is {px:?}, and what is behind the two is never seen"
        );
    }
    assert_eq!(e.after(1, [MIDDLE, EDGE]).await, [BLUE; 2]);
    // Into an upright one: what is behind the box comes at its sides.
    let _ = e.after(STAYS - COMES - 1, [MIDDLE]).await;
    let [middle, edge] = e.after(4, [MIDDLE, EDGE]).await;
    assert!(is_between(middle, BLUE, WHITE, part(4)), "{middle:?}");
    assert!(is_between(edge, BLUE, GREEN, part(4)), "{edge:?}");
    assert_eq!(
        e.after(COMES, [MIDDLE, EDGE]).await,
        [WHITE, GREEN],
        "whole, in the middle"
    );
    // And round, out of the upright one.
    let _ = e.after(STAYS - 4 - COMES, [MIDDLE]).await;
    let [middle, edge] = e.after(4, [MIDDLE, EDGE]).await;
    assert!(is_between(middle, WHITE, RED, part(4)), "{middle:?}");
    assert!(is_between(edge, GREEN, RED, part(4)), "{edge:?}");
}

#[tokio::test]
async fn half_seen_or_half_transparent_it_mixes_the_same() {
    // Red at half its strength over green, then the blue one.
    let mut half = trip(&["red", "blue"], json!({}));
    half["opacity"] = json!(0.5);
    let mut e = Engine::new(half).await;
    e.cut("A").await;
    let [red] = e.after(1, [MIDDLE]).await;
    assert!(is_between(red, GREEN, RED, 0.5), "{red:?}");
    let [px] = e.after(STAYS + 4, [MIDDLE]).await;
    assert!(
        is_between(px, [128, 128, 0], [0, 128, 128], part(5)),
        "{px:?}"
    );

    // A picture with a half transparent colour, into one that is solid.
    let mut e = Engine::new(trip(&["faint", "blue"], json!({}))).await;
    e.cut("A").await;
    let [faint] = e.after(1, [MIDDLE]).await;
    assert!(is_between(faint, GREEN, RED, 128.0 / 255.0), "{faint:?}");
    let [px] = e.after(STAYS + 4, [MIDDLE]).await;
    assert!(is_between(px, [128, 127, 0], BLUE, part(5)), "{px:?}");
}

#[tokio::test]
async fn it_is_cut_or_fills_the_frame_when_it_is_told_to() {
    let mut e = Engine::new(trip(
        &["red", "tall"],
        json!({ "change": "cut", "fill": true }),
    ))
    .await;
    e.cut("A").await;
    assert_eq!(e.after(STAYS, [MIDDLE]).await, [RED]);
    assert_eq!(
        e.after(1, [MIDDLE, EDGE]).await,
        [WHITE; 2],
        "its edges are cut off, and nothing beside it"
    );
}

#[tokio::test]
async fn one_slides_in_the_box_and_nowhere_else() {
    let right_half = [0.5, 0.25, 0.5, 0.5];
    let mut e = Engine::new(at(
        trip(&["red", "blue"], json!({ "change": "slide" })),
        right_half,
    ))
    .await;
    e.cut("A").await;
    // Beside the box on each side; its left and its right end.
    let places = [(0.45, 0.5), (0.52, 0.5), (0.98, 0.5), (0.75, 0.2)];
    assert_eq!(e.after(STAYS, places).await, [GREEN, RED, RED, GREEN]);
    let mut seen = Vec::new();
    for _ in 1..=COMES {
        let [beside, left, right, over] = e.after(1, places).await;
        assert_eq!([beside, over], [GREEN; 2], "outside the box");
        seen.push((left, right));
    }
    assert!(
        seen.contains(&(RED, BLUE)),
        "it comes from the right: {seen:?}"
    );
    assert!(!seen.contains(&(BLUE, RED)), "{seen:?}");
    assert_eq!(e.after(1, places).await, [GREEN, BLUE, BLUE, GREEN]);

    // Back, from the left.
    e.step(json!({ "by": -1 })).await.unwrap();
    let mut seen = Vec::new();
    for _ in 1..=COMES {
        let [beside, left, right, _] = e.after(1, places).await;
        assert_eq!(beside, GREEN, "outside the box");
        seen.push((left, right));
    }
    assert!(
        seen.contains(&(RED, BLUE)) && !seen.contains(&(BLUE, RED)),
        "{seen:?}"
    );
}

#[tokio::test]
async fn the_operator_takes_it_on_and_the_control_plane_is_told() {
    let mut e = Engine::new(trip(
        &["red", "blue", "tall"],
        json!({ "byHand": true, "change": "cut" }),
    ))
    .await;
    e.cut("A").await;
    assert_eq!(
        e.after(3 * STAYS, [MIDDLE]).await,
        [RED],
        "it waits for a hand"
    );
    assert_eq!(e.told().unwrap(), ["view SHOW trip red"]);
    e.step(json!({ "by": 1 })).await.unwrap();
    assert_eq!(e.after(1, [MIDDLE]).await, [BLUE]);
    assert_eq!(e.told().unwrap(), ["view SHOW trip blue"]);
    assert_eq!(e.told(), None, "once");
    e.step(json!({ "assetId": "tall", "scope": "SHOW" }))
        .await
        .unwrap();
    assert_eq!(e.after(1, [MIDDLE]).await, [WHITE]);
    for bad in [
        json!({}),
        json!({ "by": 2 }),
        json!({ "by": 1, "assetId": "red" }),
        json!({ "by": 1, "x": 1 }),
    ] {
        let refused = e.step(bad).await.unwrap_err();
        assert!(refused.to_string().contains("E_BAD_PAYLOAD"), "{refused}");
    }

    // In the Preview, with something else on the air; and from there as it is.
    e.cut("B").await;
    let _ = e.after(40, [MIDDLE]).await;
    assert_eq!(e.told().unwrap(), Vec::<String>::new(), "off the air");
    e.send("preview.set", json!({}), json!({ "itemRef": "A" }))
        .await
        .unwrap();
    assert_eq!(e.after(1, [MIDDLE]).await, [BLACK]);
    e.step(json!({ "by": 1 })).await.unwrap();
    e.draw();
    let bytes = e.render.readback_preview().await;
    assert_eq!(pixel(&bytes, PREVIEW_W, PREVIEW_H, MIDDLE), BLUE);
    assert_eq!(e.told().unwrap(), ["preview SHOW trip blue"]);
    e.cut("A").await;
    assert_eq!(e.after(1, [MIDDLE]).await, [BLUE], "as the hand left it");
}

#[tokio::test]
async fn after_the_last_it_goes_and_what_is_behind_it_is_seen() {
    let ends = json!({ "loop": false, "hideWhenDone": true });
    let mut e = Engine::new(trip(&["red", "blue"], ends)).await;
    e.cut("A").await;
    assert_eq!(e.after(2 * STAYS, [MIDDLE]).await, [BLUE]);
    let [px] = e.after(5, [MIDDLE]).await;
    assert!(is_between(px, BLUE, GREEN, part(5)), "{px:?}");
    assert_eq!(e.after(COMES, [MIDDLE]).await, [GREEN]);
    assert_eq!(e.told().unwrap(), ["view SHOW trip -"]);
}

#[tokio::test]
async fn a_picture_put_in_is_shown_when_it_is_there() {
    let mut e = Engine::new(trip(&["red"], json!({}))).await;
    e.cut("A").await;
    let with = |ids: &[&str], file: Option<&std::path::Path>| {
        let media: Vec<Value> = file
            .iter()
            .map(|f| json!({ "id": "media-new", "file": f, "kind": "image" }))
            .collect();
        json!({ "added": [], "graphics": [], "media": media, "scenes": [{ "id": "SHOW", "elements": [
            fill("#00ff00"), trip(ids, json!({ "change": "cut" })),
        ] }] })
    };
    let file = e.dir.path().join("new.png");
    image::RgbaImage::from_pixel(32, 18, image::Rgba([0, 0, 255, 255]))
        .save(&file)
        .unwrap();
    let both = with(&["red", "media-new"], Some(&file));
    e.send(command::RUNDOWN_ITEMS, json!({}), both)
        .await
        .unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    while !e.out.drain().iter().any(|f| {
        matches!(f, EngineFrame::Media { media, .. } if media.iter().any(|m| m.state == MediaState::Ready))
    }) {
        assert!(Instant::now() < until, "the picture was not prepared within 20 s");
        assert_eq!(e.after(1, [MIDDLE]).await, [RED], "until then the other");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let turns = e.after(STAYS + 1, [MIDDLE]).await;
    assert_eq!(turns, [BLUE], "and it is the next");
    // Taken out while it is there: the one that is left, at once.
    e.send(command::RUNDOWN_ITEMS, json!({}), with(&["red"], None))
        .await
        .unwrap();
    assert_eq!(e.after(1, [MIDDLE]).await, [RED]);
}

#[tokio::test]
async fn an_engine_that_starts_anew_goes_on_where_it_was() {
    let first = Engine::new(trip(&["red", "blue", "tall"], json!({ "byHand": true }))).await;
    let mut e = Engine::bare(first.dir).await;
    e.state.clock.lock().unwrap().start();
    e.frame = 1000;
    let snapshot = |picture: &str| {
        json!({
            "showState": "RUNNING",
            "packagePath": e.dir.path().to_string_lossy(),
            "packageLoadStateVersion": 5,
            "viewItem": "A",
            "viewItemStartFrame": 0,
            "visibleOverlays": ["OV"],
            "slides": [
                { "sceneId": "SHOW", "elementId": "trip", "assetId": picture },
                { "elementId": "corner", "assetId": picture },
            ],
        })
    };
    let (blue, tall) = (snapshot("blue"), snapshot("tall"));
    e.send(command::RESYNC, json!({}), blue).await.unwrap();
    let corner = (0.1, 0.1);
    assert_eq!(e.after(1, [MIDDLE, corner]).await, [BLUE; 2]);
    let mut told = e.told().unwrap();
    told.sort();
    assert_eq!(told, ["view - corner blue", "view SHOW trip blue"]);
    // Told again by a control plane that is behind, the View stays as it is.
    e.send(command::RESYNC, json!({}), tall).await.unwrap();
    assert_eq!(e.after(1, [MIDDLE]).await, [BLUE]);
    assert!(e.told().is_some(), "and says again where it is");
}

#[tokio::test]
async fn while_a_wipe_brings_it_the_box_cuts_it_all_the_same() {
    // The next picture comes from the right, for longer than the wipe takes.
    let slides = trip(
        &["red", "blue"],
        json!({ "change": "slide", "changeSeconds": 1, "byHand": true }),
    );
    let mut e = Engine::new(at(slides, [0.0, 0.0, 0.5, 1.0])).await;
    *e.state.view_item.lock().unwrap() = Some("B".into());
    let wipe = json!({ "transition": "wipe", "durationFrames": 20 });
    e.send("view.take", json!({ "itemRef": "A" }), wipe)
        .await
        .unwrap();
    let start = {
        let t = e.state.transition.lock().unwrap();
        t.as_ref().unwrap().start_frame
    };
    e.frame = start - 1;
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for n in 0..19 {
        let [l, r, beside] = e.after(1, [(0.1, 0.5), (0.45, 0.5), (0.55, 0.5)]).await;
        assert!(
            [BLACK, GREEN].contains(&beside),
            "beside the box: {beside:?}"
        );
        left.push(l);
        right.push(r);
        if n == 0 {
            e.step(json!({ "by": 1 })).await.unwrap();
        }
    }
    assert_eq!(right[2], BLACK, "the wipe is not there yet: {right:?}");
    assert_eq!((left[18], right[18]), (RED, BLUE), "{left:?} {right:?}");
}
