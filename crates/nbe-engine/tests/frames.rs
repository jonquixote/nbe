//! SPEC v0.4.46 row 69, §7.19: a picture in a frame, and words in one.
//!
//! Pixels, through the real render loop. GPU required; no adapter fails
//! loudly. The show has a blue scene with a square picture on its right half,
//! red on its left and green on its right.

use nbe_engine::directive::{DirectiveError, DirectiveHandler};
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

type Px = [u8; 3];
const RED: Px = [255, 0, 0];
const GREEN: Px = [0, 255, 0];
const BLUE: Px = [0, 0, 255];
const WHITE: Px = [255; 3];

/// The right half of the View, in its parts.
const HALF: [f32; 4] = [0.5, 0.0, 0.5, 1.0];

fn boxed([x, y, w, h]: [f32; 4]) -> Value {
    json!({ "x": x, "y": y, "w": w, "h": h })
}

fn fill(id: &str, color: &str) -> Value {
    json!({ "id": id, "kind": "graphic", "z": 0, "templateId": "t", "fields": { "color": color } })
}

/// A box with everything round its picture.
fn look(heading: &str) -> Value {
    json!({ "color": "#00ffff", "width": 0.5, "panel": "#202020", "opacity": 1, "heading": heading })
}

fn package() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([12, 200, 90, 255]))
        .save(dir.path().join("media/slate.png"))
        .unwrap();
    image::RgbaImage::from_fn(400, 400, |x, _| {
        image::Rgba(if x < 200 {
            [255, 0, 0, 255]
        } else {
            [0, 255, 0, 255]
        })
    })
    .save(dir.path().join("media/square.png"))
    .unwrap();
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
            { "id": "square", "kind": "image", "source": "media/square.png" }
        ],
        "scenes": [
            { "id": "S", "elements": [
                fill("back", "#0000ff"),
                { "id": "pic", "kind": "clip", "z": 1, "assetId": "square", "transform": boxed(HALF) },
                { "id": "both", "kind": "group", "z": 2, "children": ["pic"] }
            ] },
            { "id": "W", "elements": [
                fill("back", "#0000ff"),
                { "id": "words", "kind": "card", "z": 1, "transform": boxed(HALF),
                  "frame": { "panel": "#202020", "opacity": 1, "heading": "Harbour", "text": "The first ship is in." } }
            ] },
            { "id": "SHOULDER", "elements": [
                fill("back", "#0000ff"),
                { "id": "pic", "kind": "clip", "z": 1, "assetId": "square",
                  "transform": boxed([0.62, 0.08, 0.32, 0.5]), "frame": look("Harbour reopens") }
            ] },
            { "id": "ALL", "elements": [
                fill("back", "#0000ff"),
                { "id": "pic", "kind": "clip", "z": 1, "assetId": "square", "frame": look("Every ship is in") },
                { "id": "words", "kind": "card", "z": 2, "transform": boxed([0.0, 0.9, 1.0, 0.1]),
                  "frame": { "panel": "#202020", "opacity": 1, "heading": "Harbour" } }
            ] }
        ],
        "control": { "bindings": [] },
        "rundown": { "id": "R", "items": [
            { "id": "A", "kind": "sceneRef", "sceneRef": "S" },
            { "id": "B", "kind": "sceneRef", "sceneRef": "W" },
            { "id": "C", "kind": "sceneRef", "sceneRef": "ALL" },
            { "id": "D", "kind": "sceneRef", "sceneRef": "SHOULDER" }
        ]}
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    dir
}

/// A frame of the View, read back.
struct Seen(Vec<u8>);

impl Seen {
    /// Kept as `<name>.png` in the folder `NBE_FRAMES_PICTURES`, to be looked at.
    fn keep(&self, name: &str) {
        let Ok(dir) = std::env::var("NBE_FRAMES_PICTURES") else {
            return;
        };
        let picture = image::RgbaImage::from_raw(VIEW_W, VIEW_H, self.0.clone()).unwrap();
        picture.save(format!("{dir}/{name}.png")).unwrap();
    }

    fn at(&self, (x, y): (f32, f32)) -> Px {
        let (x, y) = ((x * VIEW_W as f32) as u32, (y * VIEW_H as f32) as u32);
        let i = ((y * VIEW_W + x) * 4) as usize;
        [self.0[i], self.0[i + 1], self.0[i + 2]]
    }

    /// The part of `rect` whose pixels are `like`.
    fn share(&self, [x, y, w, h]: [f32; 4], like: impl Fn(Px) -> bool) -> f32 {
        let (across, down) = (200, 200);
        let there = (0..across * down).filter(|n| {
            let (i, j) = (n % across, n / across);
            let at = |i: usize, of: usize| (i as f32 + 0.5) / of as f32;
            like(self.at((x + w * at(i, across), y + h * at(j, down))))
        });
        there.count() as f32 / (across * down) as f32
    }
}

fn near(a: Px, b: Px) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3)
}

struct Engine {
    state: Arc<EngineState>,
    handler: DirectiveHandler,
    render: RenderLoop,
    sv: u64,
    frame: u64,
    _dir: tempfile::TempDir,
}

impl Engine {
    async fn new(item: &str) -> Engine {
        let state = Arc::new(EngineState::new(30));
        let handler = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
        let render = RenderLoop::new(state.clone()).await.unwrap_or_else(|e| {
            panic!("wgpu adapter unavailable; tests must FAIL loudly, not skip: {e}")
        });
        let dir = package();
        let path = dir.path().to_string_lossy().to_string();
        let mut e = Engine {
            state,
            handler,
            render,
            sv: 0,
            frame: 0,
            _dir: dir,
        };
        e.send("show.load", json!({}), json!({ "packagePath": path }))
            .await
            .unwrap();
        let (to, cut) = (json!({ "itemRef": item }), json!({ "transition": "cut" }));
        e.send("view.cut", to, cut).await.unwrap();
        *e.state.transition.lock().unwrap() = None;
        e
    }

    async fn send(
        &mut self,
        command: &str,
        target: Value,
        payload: Value,
    ) -> Result<(), DirectiveError> {
        self.sv += 1;
        let frame = DirectiveFrame {
            v: PROTOCOL_VERSION.into(),
            kind: DirectiveKind::Directive,
            seq: self.sv,
            state_version: self.sv,
            command: command.into(),
            target,
            payload,
        };
        self.handler.apply(&frame).await
    }

    async fn set(&mut self, element: &str, patch: Value) -> Result<(), DirectiveError> {
        let set = json!({ "elementId": element, "patch": patch });
        self.send("element.set", json!({}), set).await
    }

    async fn frame(&mut self, element: &str, frame: Value) {
        self.set(element, json!({ "frame": frame })).await.unwrap();
    }

    async fn view(&mut self) -> Seen {
        self.frame += 1;
        self.render
            .render_frame(self.frame, Some(Duration::from_secs(5)));
        Seen(self.render.readback_view().await)
    }
}

/// Its edge is round it, its picture inside that in its own shape: filling its
/// place, or all of it on the frame's ground.
#[tokio::test]
async fn a_picture_wears_a_frame() {
    let mut e = Engine::new("A").await;
    // Without one it is as it always was: drawn out to its box.
    assert_eq!(e.view().await.at((0.502, 0.01)), RED);

    let look = json!({ "color": "#ffffff", "width": 1, "panel": "#202020", "opacity": 1 });
    e.frame("pic", look).await;
    let v = e.view().await;
    // The edge at its widest is 0.02 of the height: 21 pixels.
    for at in [(0.505, 0.5), (0.995, 0.5), (0.75, 0.01), (0.75, 0.99)] {
        assert_eq!(v.at(at), WHITE, "{at:?}");
    }
    assert_eq!(v.at((0.495, 0.5)), BLUE);
    let (left, right) = ((0.6, 0.04), (0.9, 0.96));
    assert_eq!(
        [v.at(left), v.at(right)],
        [RED, GREEN],
        "it fills its place"
    );

    e.frame("pic", json!({ "whole": true })).await;
    let v = e.view().await;
    assert_eq!(
        [v.at(left), v.at(right)],
        [[0x20; 3]; 2],
        "the ground is over and under it"
    );
    assert_eq!([v.at((0.6, 0.5)), v.at((0.9, 0.5))], [RED, GREEN]);
    // As wide as it is high.
    let high = v.share([0.6, 0.0, 0.001, 1.0], |p| p == RED);
    let wide = v.share([0.5, 0.5, 0.5, 0.001], |p| p == RED || p == GREEN);
    let (high, wide) = (high * 1080.0, wide * 960.0);
    assert!((high - wide).abs() < 12.0, "{wide} x {high}");

    // Round corners are the whole box's.
    e.frame("pic", json!({ "corners": 0.5, "whole": false }))
        .await;
    let v = e.view().await;
    assert_eq!([v.at((0.502, 0.004)), v.at((0.998, 0.996))], [BLUE; 2]);

    // And off again, it is as it was.
    let none = json!({ "width": 0, "opacity": 0, "corners": 0 });
    e.frame("pic", none).await;
    assert_eq!(e.view().await.at((0.502, 0.01)), RED);
}

/// One that is half there is one thing: its ground is not seen through its
/// picture.
#[tokio::test]
async fn a_frame_and_its_picture_are_one_thing() {
    let mut e = Engine::new("A").await;
    let look =
        json!({ "color": "#ffffff", "width": 1, "panel": "#ffffff", "opacity": 1, "shadow": 1 });
    let patch = json!({ "opacity": 0.5, "frame": look });
    e.set("pic", patch).await.unwrap();
    let v = e.view().await;
    let half = |[r, g, b]: Px| {
        [
            r.div_ceil(2),
            g.div_ceil(2),
            (b as u16 + 256).div_ceil(2) as u8,
        ]
    };
    for (at, of) in [((0.6, 0.5), RED), ((0.9, 0.5), GREEN)] {
        assert!(near(v.at(at), half(of)), "{:?} of {of:?}", v.at(at));
    }
}

/// Its words are under its picture, the heading on a band of its own; and new
/// ones are there at the frame after they are said.
#[tokio::test]
async fn its_words_are_changed_on_the_air() {
    let mut e = Engine::new("A").await;
    let look = json!({ "panel": "#202020", "opacity": 1, "accent": "#ff00ff", "heading": "Harbour reopens" });
    e.frame("pic", look).await;
    let v = e.view().await;
    v.keep("heading");
    let band = |p: Px| p == [255, 0, 255];
    let high = v.share([0.5, 0.0, 0.002, 1.0], band);
    assert!(
        (0.05..0.4).contains(&high),
        "the band is {high} of its height"
    );
    assert!(band(v.at((0.501, 0.995))), "and lies at its foot");
    let place = [0.5, 1.0 - high, 0.5, high];
    let first = v.share(place, |p| p == WHITE);
    assert!(first > 0.02, "white letters on it: {first}");

    e.frame("pic", json!({ "heading": "Harbour" })).await;
    let v = e.view().await;
    let fewer = v.share(place, |p| p == WHITE);
    assert!(fewer > 0.01 && fewer < 0.8 * first, "{fewer} after {first}");
    assert_eq!(v.at((0.6, 0.3)), RED, "and its picture stays");

    e.frame("pic", json!({ "heading": "" })).await;
    let v = e.view().await;
    assert_eq!([v.at((0.6, 0.98)), v.at((0.9, 0.98))], [RED, GREEN]);
}

/// Words in a frame are an element of their own, and none without either.
#[tokio::test]
async fn words_alone_are_a_card() {
    let mut e = Engine::new("B").await;
    let light = |p: Px| p[0] > 200;
    let v = e.view().await;
    assert_eq!([v.at((0.25, 0.5)), v.at((0.51, 0.02))], [BLUE, [0x20; 3]]);
    // They were asked for at the load: here, they may take a frame more, and
    // the heading and the words under it are drawn one after the other.
    let all_there = |words: f32| (0.005..0.3).contains(&words);
    let mut words = v.share(HALF, light);
    for _ in 0..200 {
        if all_there(words) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        words = e.view().await.share(HALF, light);
    }
    assert!(all_there(words), "{words}");
    e.view().await.keep("card");

    // On a light ground they are dark.
    e.frame("words", json!({ "panel": "#ffffff" })).await;
    let v = e.view().await;
    assert_eq!(v.at((0.51, 0.02)), WHITE);
    let dark = v.share(HALF, |p| p[0] < 40);
    assert!((0.005..0.3).contains(&dark), "{dark}");

    // With no words it is not seen, whatever it stands on: there is none on
    // the air before the first is typed.
    let none = json!({ "heading": "", "text": "" });
    e.frame("words", none).await;
    assert_eq!(e.view().await.share(HALF, |p| p == BLUE), 1.0);
    e.frame("words", json!({ "heading": "Rain" })).await;
    assert_eq!(e.view().await.at((0.51, 0.02)), WHITE);
}

/// From over a shoulder to all of the View its parts go each to its own place,
/// no word of it read twice or over its picture; there it is as one set there
/// at once.
#[tokio::test]
async fn it_goes_from_a_box_to_the_full_screen() {
    let small = [0.62, 0.08, 0.32, 0.5];
    let look = json!({
        "color": "#00ffff", "width": 0.5, "panel": "#202020", "opacity": 1,
        "heading": "Harbour reopens", "text": "The first ship in nine days came in before dawn."
    });
    let mut there = Engine::new("A").await;
    let whole = json!({ "transform": boxed([0.0, 0.0, 1.0, 1.0]), "frame": look });
    there.set("pic", whole).await.unwrap();
    let there = there.view().await;
    there.keep("screen");
    let light = |p: Px| p.iter().all(|c| *c > 190);
    let all = [0.0, 0.0, 1.0, 1.0];
    let most = there.share(all, light);

    let mut e = Engine::new("A").await;
    let first = json!({ "transform": boxed(small), "frame": look });
    e.set("pic", first).await.unwrap();
    e.state.clock.lock().unwrap().start();
    while e.state.master_frame().unwrap() == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    e.frame = e.state.master_frame().unwrap() + 20;
    let v = e.view().await;
    v.keep("shoulder");
    let before = v.share(small, light);
    assert!(before > 0.005, "its words are there: {before}");

    let from = e.state.master_frame().unwrap();
    let set = json!({ "elementId": "pic", "patch": { "transform": boxed([0.0, 0.0, 1.0, 1.0]) }, "overFrames": 12 });
    e.send("element.set", json!({}), set).await.unwrap();
    e.frame = from - 1;
    let mut blue = Vec::new();
    let mut last = None;
    for _ in 0..200 {
        let v = e.view().await;
        let words = v.share(all, light);
        assert!(
            words < 1.1 * most,
            "{words} of it are letters: {most} at most"
        );
        v.keep(&format!("way-{}", blue.len()));
        blue.push(v.share(all, |p| p == BLUE));
        last = Some(v);
        if blue.last() == Some(&0.0) {
            break;
        }
    }
    assert!(blue.is_sorted_by(|a, b| a >= b), "it only grows: {blue:?}");
    let steps = blue.windows(2).filter(|w| w[0] != w[1]).count();
    assert!((8..=12).contains(&steps), "{steps} steps: {blue:?}");
    // Its last step may be the one before its rest.
    let _ = last;
    for _ in 0..3 {
        last = Some(e.view().await);
    }
    let other = last
        .unwrap()
        .0
        .iter()
        .zip(&there.0)
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(other, 0, "bytes that differ from one set there at once");
}

/// A MOVE to a scene where the same picture is all of the View takes the box
/// there; words alone go as well; and what the other scene has not is not in
/// their way.
#[tokio::test]
async fn a_move_takes_it_from_the_shoulder_in_one_scene_to_the_screen_in_the_next() {
    let half_way = json!({ "transition": "move", "durationFrames": 20, "handPosition": 0.5 });
    let mut e = Engine::new("D").await;
    let picture = |p: Px| p == RED || p == GREEN;
    let first = e.view().await.share([0.0, 0.0, 1.0, 0.9], picture);
    e.send("view.take", json!({ "itemRef": "C" }), half_way.clone())
        .await
        .unwrap();
    let v = e.view().await;
    v.keep("move-half");
    // Half way of [0.62, 0.08, 0.32, 0.5] to the whole View.
    let [x, y, w, h] = [0.31, 0.04, 0.66, 0.75];
    assert_eq!(v.share([0.0, 0.0, x - 0.01, 0.9], |p| p == BLUE), 1.0);
    assert_eq!(v.share([0.0, y + h + 0.01, 1.0, 0.1], |p| p == BLUE), 1.0);
    let edge = |p: Px| p == [0, 255, 255];
    // Its first row of pixels is a part of one, where it stands.
    let top = v.share([x + 0.002, y + 0.002, w - 0.004, 0.006], edge);
    assert_eq!(top, 1.0, "one edge round it");
    // Between the picture and its edge there is nothing, on the way as well.
    let row: Vec<Px> = (0..VIEW_W)
        .map(|n| v.at(((n as f32 + 0.5) / VIEW_W as f32, 0.3)))
        .filter(|p| *p != BLUE)
        .collect();
    let gap = |p: &&Px| p.iter().all(|c| *c < 0x80);
    assert_eq!(row.iter().filter(gap).count(), 0, "no ground is seen there");
    let now = v.share([0.0, 0.0, 1.0, 0.9], picture);
    assert!(now > 1.5 * first, "one picture, as it grows: {first} {now}");
    let ground = |p: Px| p == [0x20; 3];
    assert!(v.share([x, y, w, h], ground) > 0.05, "and its band");

    let mut e = Engine::new("B").await;
    assert!(e.view().await.share(HALF, ground) > 0.8);
    e.send("view.take", json!({ "itemRef": "C" }), half_way)
        .await
        .unwrap();
    let v = e.view().await;
    v.keep("move-words");
    // Half way of the right half to the foot of the View.
    let words = v.share([0.25, 0.46, 0.75, 0.5], ground);
    assert!(words > 0.7, "the words are on their way: {words}");
}

#[tokio::test]
async fn what_is_no_picture_wears_none_and_a_bad_frame_is_refused() {
    let mut e = Engine::new("A").await;
    for element in ["back", "both"] {
        let why = e.set(element, json!({ "frame": { "width": 1 } })).await;
        let why = format!("{:?}", why.unwrap_err());
        assert!(
            why.contains("E_UNSUPPORTED_FEATURE") && why.contains("frame"),
            "{why}"
        );
    }
    for bad in [
        json!({ "width": 1.5 }),
        json!({ "color": "red" }),
        json!({ "panel": null }),
        json!({ "heading": "x".repeat(161) }),
        json!({ "font": "mine" }),
        json!({ "glow": 1 }),
        json!(1),
    ] {
        let why = e
            .set("pic", json!({ "visible": false, "frame": bad }))
            .await;
        let why = format!("{:?}", why.unwrap_err());
        assert!(why.contains("E_BAD_PAYLOAD"), "{bad}: {why}");
    }
    assert_eq!(e.view().await.at((0.502, 0.01)), RED, "and nothing changed");
}
