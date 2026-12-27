//! SPEC v0.4.46 row 61: a wipe has a shape, and the scene a transition brings
//! in is one whole picture. The control plane's half is
//! `packages/control-plane/src/transition-set.test.ts`.
//!
//! The path is the show's own: `view.take`, the render loop, the frame.

use nbe_engine::directive::DirectiveHandler;
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
use serde_json::{json, Value};
use std::sync::Arc;

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const BLACK: [u8; 3] = [0, 0, 0];

/// Pictures of one colour, and `ramp`: black at its left, white at its right.
fn package() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    let save = |name: &str, of: &dyn Fn(u32) -> [u8; 3]| {
        let image = image::RgbaImage::from_fn(256, 144, |x, _| {
            let [r, g, b] = of(x);
            image::Rgba([r, g, b, 255])
        });
        let path = dir.path().join(format!("media/{name}.png"));
        image.save(path).unwrap();
    };
    save("red", &|_| RED);
    save("blue", &|_| BLUE);
    save("green", &|_| [0, 255, 0]);
    save("ramp", &|x| [x as u8; 3]);
    let asset =
        |id: &str| json!({ "id": id, "kind": "image", "source": format!("media/{id}.png") });
    let whole = |id: &str| json!({ "id": id, "kind": "clip", "assetId": id, "z": 0 });
    let middle = json!({
        "id": "middle", "kind": "clip", "assetId": "blue", "z": 1,
        "transform": { "x": 0.25, "y": 0.25, "w": 0.5, "h": 0.5 }
    });
    let scenes = [
        json!({ "id": "RED", "elements": [whole("red")] }),
        json!({ "id": "BLUE", "elements": [whole("blue")] }),
        // A picture with nothing round it, and one with another behind it.
        json!({ "id": "SMALL", "elements": [middle] }),
        json!({ "id": "OVER", "elements": [whole("green"), middle] }),
    ];
    let item = |s: &Value| json!({ "id": s["id"], "kind": "sceneRef", "sceneRef": s["id"] });
    let items = scenes.each_ref().map(item);
    let assets = ["red", "blue", "green", "ramp"].map(asset);
    let manifest = json!({
        "manifestVersion": "0.4",
        "network": { "id": "nbe", "name": "T" },
        "show": {
            "id": "s", "title": "T", "fallbackAssetId": "red",
            "video": { "width": 1920, "height": 1080, "frameRate": 30, "colorSpace": "rec709" },
            "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16, "truePeakDbtp": -1.5 }
        },
        "assets": assets,
        "scenes": scenes,
        "control": { "bindings": [] },
        "rundown": { "id": "R", "items": items }
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    dir
}

struct Desk {
    state: Arc<EngineState>,
    handler: DirectiveHandler,
    render: RenderLoop,
    version: u64,
    _dir: tempfile::TempDir,
}

/// A frame of the View.
struct Seen(Vec<u8>);

impl Seen {
    fn at(&self, x: f32, y: f32) -> [u8; 3] {
        let at = |v: f32, of: u32| ((v * of as f32) as u32).min(of - 1);
        let i = ((at(y, VIEW_H) * VIEW_W + at(x, VIEW_W)) * 4) as usize;
        [self.0[i], self.0[i + 1], self.0[i + 2]]
    }

    #[track_caller]
    fn is(&self, (x, y): (f32, f32), want: [u8; 3], what: &str) {
        let got = self.at(x, y);
        let off = (0..3).map(|i| got[i].abs_diff(want[i])).max().unwrap();
        assert!(off <= 4, "{what}: ({x}, {y}) is {got:?}, want {want:?}");
    }
}

impl Desk {
    async fn new() -> Self {
        let dir = package();
        let state = Arc::new(EngineState::new(30));
        let mut desk = Self {
            handler: DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default())),
            render: RenderLoop::new(state.clone()).await.unwrap(),
            state,
            version: 0,
            _dir: dir,
        };
        let path = desk._dir.path().to_string_lossy().into_owned();
        desk.send("show.load", json!({}), json!({ "packagePath": path }))
            .await
            .unwrap();
        desk
    }

    async fn send(&mut self, command: &str, target: Value, payload: Value) -> Result<(), String> {
        self.version += 1;
        let d = DirectiveFrame {
            v: PROTOCOL_VERSION.into(),
            kind: DirectiveKind::Directive,
            seq: self.version,
            state_version: self.version,
            command: command.into(),
            target,
            payload,
        };
        self.handler.apply(&d).await.map_err(|e| format!("{e}"))
    }

    /// `to` is brought in over `from`; its first frame.
    async fn take(&mut self, from: &str, to: &str, how: Value) -> u64 {
        *self.state.transition.lock().unwrap() = None;
        *self.state.view_item.lock().unwrap() = Some(from.into());
        let sent = self.send("view.take", json!({ "itemRef": to }), how).await;
        sent.unwrap();
        self.start()
    }

    fn start(&self) -> u64 {
        let t = self.state.transition.lock().unwrap();
        t.as_ref().unwrap().start_frame
    }

    async fn frame(&mut self, f: u64) -> Seen {
        self.render.render_frame(f, None);
        Seen(self.render.readback_view().await)
    }
}

fn wipe(more: Value) -> Value {
    let mut how = json!({ "transition": "wipe", "durationFrames": 20 });
    for (k, v) in more.as_object().unwrap() {
        how[k] = v.clone();
    }
    how
}

/// Where nothing of the new scene is, it is black, as it is on the air alone:
/// the old scene goes there too, and nothing jumps when it is gone.
#[tokio::test]
async fn a_mix_brings_in_the_whole_scene_and_nothing_jumps_at_its_end() {
    let mut desk = Desk::new().await;
    let mix = json!({ "transition": "mix", "durationFrames": 20 });
    let s = desk.take("RED", "SMALL", mix.clone()).await;
    let half = desk.frame(s + 10).await;
    half.is((0.1, 0.1), [128, 0, 0], "beside the picture, half gone");
    half.is((0.5, 0.5), [128, 0, 128], "the picture, half there");
    let last = desk.frame(s + 19).await;
    last.is((0.1, 0.1), [13, 0, 0], "nearly gone");
    let done = desk.frame(s + 20).await;
    done.is((0.1, 0.1), BLACK, "gone");
    done.is((0.5, 0.5), BLUE, "there");

    // What is behind a picture is not seen through it on its way in.
    let s = desk.take("RED", "OVER", mix).await;
    let half = desk.frame(s + 10).await;
    half.is((0.5, 0.5), [128, 0, 128], "the picture alone");
    half.is(
        (0.1, 0.1),
        [128, 128, 0],
        "and what is behind it, beside it",
    );
}

/// The same of every other way in.
#[tokio::test]
async fn a_wipe_a_swipe_and_a_dip_bring_in_the_whole_scene() {
    let mut desk = Desk::new().await;
    let s = desk.take("RED", "SMALL", wipe(json!({}))).await;
    let half = desk.frame(s + 10).await;
    half.is((0.1, 0.1), BLACK, "wiped: black beside the picture");
    half.is((0.4, 0.5), BLUE, "wiped: the picture");
    half.is((0.6, 0.5), RED, "not yet");

    let swipe = json!({ "transition": "swipe", "durationFrames": 20, "easing": "linear" });
    let s = desk.take("RED", "SMALL", swipe).await;
    let half = desk.frame(s + 10).await;
    // Half in: its middle is at the frame's left quarter.
    half.is((0.05, 0.1), BLACK, "over the old scene, whole");
    half.is((0.1, 0.5), BLUE, "the picture on its way");
    half.is((0.45, 0.5), BLACK, "beside it");
    half.is((0.55, 0.5), RED, "the old scene stays");

    let dip = json!({ "transition": "dip", "durationFrames": 20, "color": "#ffffff" });
    let s = desk.take("RED", "SMALL", dip).await;
    let late = desk.frame(s + 15).await;
    late.is((0.1, 0.1), [128, 128, 128], "the colour goes everywhere");
    late.is((0.5, 0.5), [128, 128, 255], "the picture comes");
}

#[tokio::test]
async fn each_shape_opens_in_its_own_way() {
    let mut desk = Desk::new().await;
    type At = (f32, f32);
    // How it is asked for; how much of it is done; what is new, what is old.
    let cases: &[(Value, u64, &[At], &[At])] = &[
        (
            json!({ "shape": "circle" }),
            10,
            &[(0.5, 0.5), (0.5, 0.05), (0.75, 0.5), (0.65, 0.15)],
            &[(0.01, 0.01), (0.99, 0.99), (0.01, 0.5), (0.95, 0.5)],
        ),
        (
            json!({ "shape": "circle", "direction": "left" }),
            10,
            &[(0.01, 0.01), (0.99, 0.99), (0.01, 0.5)],
            &[(0.5, 0.5), (0.5, 0.05), (0.75, 0.5)],
        ),
        // A quarter of the way round, from the top.
        (
            json!({ "shape": "clock" }),
            5,
            &[(0.51, 0.05), (0.9, 0.1), (0.95, 0.49)],
            &[(0.95, 0.51), (0.49, 0.05), (0.1, 0.5), (0.5, 0.9)],
        ),
        (
            json!({ "shape": "clock", "direction": "left" }),
            5,
            &[(0.49, 0.05), (0.1, 0.1), (0.05, 0.49)],
            &[(0.05, 0.51), (0.51, 0.05), (0.9, 0.5), (0.5, 0.9)],
        ),
        (
            json!({ "shape": "doors" }),
            10,
            &[(0.5, 0.5), (0.26, 0.02), (0.74, 0.98)],
            &[(0.24, 0.5), (0.76, 0.5)],
        ),
        (
            json!({ "shape": "doors", "direction": "down" }),
            10,
            &[(0.5, 0.5), (0.02, 0.26), (0.98, 0.74)],
            &[(0.5, 0.24), (0.5, 0.76)],
        ),
        // They close: the new scene comes from the sides.
        (
            json!({ "shape": "doors", "direction": "left" }),
            10,
            &[(0.02, 0.5), (0.24, 0.1), (0.76, 0.9)],
            &[(0.5, 0.5), (0.26, 0.02), (0.74, 0.98)],
        ),
        (
            json!({ "shape": "doors", "direction": "up" }),
            10,
            &[(0.5, 0.02), (0.1, 0.24), (0.9, 0.76)],
            &[(0.5, 0.5), (0.02, 0.26), (0.98, 0.74)],
        ),
        // Eight slats, each half open.
        (
            json!({ "shape": "blinds" }),
            10,
            &[(0.03, 0.5), (0.155, 0.1), (0.905, 0.9)],
            &[(0.095, 0.5), (0.22, 0.1), (0.97, 0.9)],
        ),
        (
            json!({ "shape": "blinds", "direction": "up" }),
            10,
            &[(0.5, 0.97), (0.1, 0.845), (0.9, 0.095)],
            &[(0.5, 0.905), (0.1, 0.78), (0.9, 0.03)],
        ),
        (
            json!({ "shape": "diagonal" }),
            10,
            &[(0.05, 0.05), (0.9, 0.05), (0.05, 0.9)],
            &[(0.95, 0.95), (0.95, 0.1), (0.1, 0.95)],
        ),
        (
            json!({ "shape": "diagonal", "direction": "down" }),
            10,
            &[(0.95, 0.05), (0.1, 0.05), (0.95, 0.9)],
            &[(0.05, 0.95), (0.05, 0.1), (0.9, 0.95)],
        ),
        (
            json!({ "shape": "diagonal", "direction": "left" }),
            10,
            &[(0.95, 0.95), (0.95, 0.1), (0.1, 0.95)],
            &[(0.05, 0.05), (0.9, 0.05), (0.05, 0.9)],
        ),
        (
            json!({ "shape": "diagonal", "direction": "up" }),
            10,
            &[(0.05, 0.95), (0.05, 0.1), (0.9, 0.95)],
            &[(0.95, 0.05), (0.1, 0.05), (0.95, 0.9)],
        ),
        // The show's own picture: its dark parts first. Its left is black.
        (
            json!({ "matteAssetId": "ramp" }),
            10,
            &[(0.05, 0.5), (0.48, 0.1)],
            &[(0.52, 0.1), (0.95, 0.5)],
        ),
        (
            json!({ "matteAssetId": "ramp", "direction": "left" }),
            10,
            &[(0.52, 0.1), (0.95, 0.5)],
            &[(0.05, 0.5), (0.48, 0.1)],
        ),
    ];
    for (how, done, new, old) in cases {
        let s = desk.take("RED", "BLUE", wipe(how.clone())).await;
        let first = desk.frame(s).await;
        let there = desk.frame(s + done).await;
        let last = desk.frame(s + 20).await;
        for &at in new.iter().chain(*old) {
            first.is(at, RED, &format!("{how}: its first frame"));
            last.is(at, BLUE, &format!("{how}: all of it"));
        }
        for &at in *new {
            there.is(at, BLUE, &format!("{how}: there"));
        }
        for &at in *old {
            there.is(at, RED, &format!("{how}: not yet"));
        }
    }
}

/// A soft edge is as wide as it is asked to be, whole at the start and gone
/// at the end, and what is in the new scene is not seen through in it.
#[tokio::test]
async fn an_edge_is_as_soft_as_it_is_asked_to_be() {
    let mut desk = Desk::new().await;
    let soft = wipe(json!({ "softness": 0.5 }));
    let s = desk.take("RED", "BLUE", soft.clone()).await;
    desk.frame(s).await.is((0.0, 0.5), RED, "nothing yet");
    // Half way: the edge runs from 0.25 to 0.75 of the frame.
    let half = desk.frame(s + 10).await;
    half.is((0.2, 0.5), BLUE, "past it");
    half.is((0.375, 0.5), [64, 0, 191], "a quarter into the edge");
    half.is((0.5, 0.5), [128, 0, 128], "its middle");
    half.is((0.8, 0.5), RED, "before it");
    desk.frame(s + 20).await.is((0.99, 0.5), BLUE, "all of it");

    let s = desk.take("RED", "OVER", soft).await;
    let half = desk.frame(s + 10).await;
    half.is((0.5, 0.5), [128, 0, 128], "no green through the blue");
    half.is((0.5, 0.1), [128, 128, 0], "the green beside it");
}

/// A wipe that another take lands on stays as it was seen, under the new one.
#[tokio::test]
async fn a_take_that_lands_on_a_shape_begins_with_what_is_seen() {
    let mut desk = Desk::new().await;
    desk.state.clock.lock().unwrap().start();
    let circle = wipe(json!({ "shape": "circle", "softness": 0.2, "durationFrames": 60 }));
    let s = desk.take("RED", "OVER", circle).await;
    while desk.state.master_frame().unwrap() < s + 25 {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let first = desk.state.transition.lock().unwrap().clone();
    let mix = json!({ "transition": "mix", "durationFrames": 20 });
    let sent = desk.send("view.take", json!({ "itemRef": "BLUE" }), mix);
    sent.await.unwrap();
    let s2 = desk.start();
    assert!(s2 < s + 55, "it lands on the wipe");
    let new = desk.frame(s2).await;
    *desk.state.transition.lock().unwrap() = first;
    *desk.state.view_item.lock().unwrap() = Some("OVER".into());
    let seen = desk.frame(s2 - 1).await;
    let colours: std::collections::BTreeSet<_> = (0..20)
        .flat_map(|x| (0..20).map(move |y| (x as f32 / 20.0, y as f32 / 20.0)))
        .map(|at| {
            new.is(at, seen.at(at.0, at.1), "as it was seen");
            seen.at(at.0, at.1)
        })
        .collect();
    assert!(colours.len() > 4, "a soft circle was seen: {colours:?}");
}

/// The hand on the bar holds a shape where it is.
#[tokio::test]
async fn the_hand_holds_a_shape() {
    let mut desk = Desk::new().await;
    let held = wipe(json!({ "shape": "doors", "handPosition": 0.5 }));
    let s = desk.take("RED", "BLUE", held).await;
    let later = desk.frame(s + 500).await;
    later.is((0.5, 0.5), BLUE, "half open");
    later.is((0.1, 0.5), RED, "and no further");
}

/// What cannot be drawn is refused before anything changes; a picture that is
/// not there is the wipe without it.
#[tokio::test]
async fn an_unknown_shape_is_refused_and_a_picture_that_is_not_there_is_an_edge() {
    let mut desk = Desk::new().await;
    *desk.state.view_item.lock().unwrap() = Some("RED".into());
    for (how, word) in [
        (json!({ "shape": "star" }), "star"),
        (json!({ "softness": 1.5 }), "softness"),
        (json!({ "softness": -0.1 }), "softness"),
    ] {
        let sent = desk.send("view.take", json!({ "itemRef": "BLUE" }), wipe(how));
        let refused = sent.await.unwrap_err();
        assert!(refused.contains(word), "{refused}");
        assert!(desk.state.transition.lock().unwrap().is_none());
        assert_eq!(desk.state.view_item.lock().unwrap().as_deref(), Some("RED"));
    }
    let lost = wipe(json!({ "matteAssetId": "nowhere" }));
    let s = desk.take("RED", "BLUE", lost).await;
    let half = desk.frame(s + 10).await;
    half.is((0.4, 0.5), BLUE, "an edge from the left");
    half.is((0.6, 0.5), RED, "not yet");

    // One that leaves the show while the wipe runs leaves its shape.
    let circle = wipe(json!({ "matteAssetId": "ramp", "shape": "circle" }));
    let s = desk.take("RED", "BLUE", circle).await;
    let by = desk.frame(s + 10).await;
    by.is((0.05, 0.5), BLUE, "the picture's dark side");
    if let Some(t) = desk.state.transition.lock().unwrap().as_mut() {
        t.opening.picture = Some("gone".into());
    }
    let left = desk.frame(s + 11).await;
    left.is((0.5, 0.5), BLUE, "the circle's middle");
    left.is((0.05, 0.5), RED, "and nothing at its side");
}
