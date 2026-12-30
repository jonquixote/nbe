//! SPEC v0.4.46 row 84, §12.8.2: a video plays from its first picture each
//! time it is shown, and stays, goes or plays again at its end.
//!
//! Pixels, through the real render loop, on a running master clock. The clip
//! is `cfr_30.mp4`: ten red pictures, ten green, ten blue. GPU and
//! VideoToolbox required; without them these tests fail.

use nbe_engine::audio_control::AudioCommand;
use nbe_engine::channel::clips_frame;
use nbe_engine::directive::{DirectiveError, DirectiveHandler};
use nbe_engine::render::{RenderLoop, PREVIEW_H, PREVIEW_W, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::command::RESYNC;
use nbe_protocol::{DirectiveFrame, DirectiveKind, EngineFrame, PROTOCOL_VERSION};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

type Px = [u8; 3];
const LASTS: u64 = 30;

fn directive(command: &str, sv: u64, target: Value, payload: Value) -> DirectiveFrame {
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

/// Item A's scene is yellow, with the clip over it, switched off; B's has the
/// clip from its start. `own` is laid over the clip in A.
fn package(own: Value) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    let media = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/media");
    for (from, to) in [("cfr_30.mp4", "clip.mp4"), ("av_tone.mp4", "tone.mp4")] {
        std::fs::copy(media.join(from), dir.path().join("media").join(to)).unwrap();
    }
    image::RgbaImage::from_pixel(8, 8, image::Rgba([9, 9, 9, 255]))
        .save(dir.path().join("media/slate.png"))
        .unwrap();
    let back = json!({ "id": "back", "kind": "graphic", "z": 0, "templateId": "t",
        "fields": { "color": "#ffff00" } });
    let mut clip = json!({ "id": "clip", "kind": "clip", "z": 1, "assetId": "clip",
        "visible": false, "entrance": { "kind": "cut" } });
    for (k, v) in own.as_object().unwrap() {
        clip[k] = v.clone();
    }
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
            { "id": "clip", "kind": "video", "source": "media/clip.mp4", "format": "h264" },
            { "id": "tone", "kind": "video", "source": "media/tone.mp4", "format": "h264" }
        ],
        "scenes": [
            { "id": "SCN_A", "elements": [back.clone(), clip] },
            { "id": "SCN_B", "elements": [back.clone(),
                { "id": "clip", "kind": "clip", "z": 1, "assetId": "clip" }] },
            { "id": "SCN_T", "elements": [back,
                { "id": "tone", "kind": "clip", "z": 1, "assetId": "tone", "visible": false }] }
        ],
        "control": { "bindings": [] },
        "rundown": { "id": "R", "items": [
            { "id": "A", "kind": "sceneRef", "sceneRef": "SCN_A" },
            { "id": "B", "kind": "sceneRef", "sceneRef": "SCN_B" },
            { "id": "T", "kind": "sceneRef", "sceneRef": "SCN_T" }
        ]}
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    dir
}

struct Engine {
    state: Arc<EngineState>,
    handler: DirectiveHandler,
    render: RenderLoop,
    sv: u64,
    path: String,
}

impl Engine {
    async fn new(dir: &Path) -> Engine {
        let state = Arc::new(EngineState::new(30));
        let handler = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
        let render = RenderLoop::new(state.clone())
            .await
            .expect("a wgpu adapter to read the picture back");
        Engine {
            state,
            handler,
            render,
            sv: 0,
            path: dir.to_string_lossy().into(),
        }
    }

    /// Item `item` on the View, and the clock running.
    async fn on(dir: &Path, item: &str) -> Engine {
        let mut e = Engine::new(dir).await;
        let load = json!({ "packagePath": e.path });
        e.send("show.load", json!({}), load).await.unwrap();
        e.send("show.start", json!({}), json!({})).await.unwrap();
        e.cut(item).await;
        e
    }

    async fn send(&mut self, command: &str, to: Value, what: Value) -> Result<(), DirectiveError> {
        self.sv += 1;
        self.handler
            .apply(&directive(command, self.sv, to, what))
            .await
    }

    async fn cut(&mut self, item: &str) {
        let (to, cut) = (json!({ "itemRef": item }), json!({ "transition": "cut" }));
        self.send("view.cut", to, cut).await.unwrap();
    }

    async fn show(&mut self, element: &str, visible: bool) {
        let what = json!({ "elementId": element, "visible": visible });
        self.send("element.toggle", json!({}), what).await.unwrap();
    }

    async fn at_end(&mut self, what: &str) -> Result<(), DirectiveError> {
        let set = json!({ "elementId": "clip", "patch": { "atEnd": what } });
        self.send("element.set", json!({}), set).await
    }

    fn now(&self) -> u64 {
        self.state.master_frame().unwrap()
    }

    fn draw(&mut self, frame: u64) {
        self.render
            .render_frame(frame, Some(Duration::from_secs(5)));
    }

    /// The middle of the View at `frame`.
    async fn view(&mut self, frame: u64) -> Px {
        self.draw(frame);
        middle(&self.render.readback_view().await, VIEW_W, VIEW_H)
    }

    async fn preview(&mut self, frame: u64) -> Px {
        self.draw(frame);
        middle(&self.render.readback_preview().await, PREVIEW_W, PREVIEW_H)
    }

    /// Since when the clip on the View plays, as the control plane is told.
    fn told(&mut self) -> Vec<(String, u64, u64)> {
        let next = self.now() + 1;
        self.draw(next);
        match clips_frame(&self.state) {
            Some(EngineFrame::Clips { clips, .. }) => clips
                .into_iter()
                .map(|c| (c.element_id, c.since_frame, c.frames))
                .collect(),
            None => panic!("nothing new"),
            Some(other) => panic!("{other:?}"),
        }
    }

    /// The same, of the one clip there is.
    fn since(&mut self) -> u64 {
        let told = self.told();
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!((told[0].0.as_str(), told[0].2), ("clip", LASTS));
        told[0].1
    }

    async fn until(&self, frame: u64) {
        while self.now() < frame {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

fn middle(bytes: &[u8], width: u32, height: u32) -> Px {
    let i = (((height / 2) * width + width / 2) * 4) as usize;
    [bytes[i], bytes[i + 1], bytes[i + 2]]
}

/// Which of the pictures `px` is of, or the yellow behind them.
fn is(px: Px) -> &'static str {
    match px.map(|c| c > 128) {
        [true, false, false] => "red",
        [false, true, false] => "green",
        [false, false, true] => "blue",
        [true, true, false] => "yellow",
        _ => panic!("{px:?}"),
    }
}

impl Engine {
    async fn seen(&mut self, since: u64, at: &[u64]) -> Vec<&'static str> {
        let mut seen = Vec::new();
        for n in at {
            seen.push(is(self.view(since + n).await));
        }
        seen
    }
}

#[tokio::test]
async fn one_switched_on_later_plays_from_its_first_picture_each_time() {
    let dir = package(json!({}));
    let mut e = Engine::on(dir.path(), "A").await;
    let start = e.now();
    assert_eq!(is(e.view(start + 1).await), "yellow");
    // Longer than the clip lasts.
    e.until(start + LASTS + 6).await;
    e.show("clip", true).await;
    let first = e.since();
    assert!(first > start + LASTS, "{first} of {start}");
    let whole = [0, 9, 10, 20, 29, 30, 100];
    let colours = ["red", "red", "green", "blue", "blue", "blue", "blue"];
    assert_eq!(e.seen(first, &whole).await, colours);
    e.show("clip", false).await;
    assert_eq!(e.told(), [], "it is not there");
    e.show("clip", true).await;
    let again = e.since();
    assert!(again > first);
    assert_eq!(e.seen(again, &whole).await, colours);
    // Something else that changes leaves it where it is.
    let half = json!({ "elementId": "clip", "patch": { "opacity": 0.99 } });
    e.send("element.set", json!({}), half).await.unwrap();
    assert_eq!(e.seen(again, &[12, 22]).await, ["green", "blue"]);
    assert!(clips_frame(&e.state).is_none());
}

#[tokio::test]
async fn at_its_end_it_goes_and_a_press_brings_it_back() {
    let dir = package(json!({ "atEnd": "hide", "visible": true }));
    let mut e = Engine::on(dir.path(), "A").await;
    let first = e.since();
    let seen = e.seen(first, &[0, 29, 30, 90]).await;
    assert_eq!(seen, ["red", "blue", "yellow", "yellow"]);
    // On already, and playing: nothing begins anew.
    e.show("clip", true).await;
    let next = e.now() + 1;
    e.draw(next);
    assert!(clips_frame(&e.state).is_none());
    e.until(first + LASTS + 1).await;
    e.show("clip", true).await;
    let again = e.since();
    assert!(again > first + LASTS);
    assert_eq!(
        e.seen(again, &[0, 10, 31]).await,
        ["red", "green", "yellow"]
    );
}

#[tokio::test]
async fn it_goes_as_it_leaves() {
    let fade = json!({ "kind": "fade", "durationFrames": 10 });
    let dir = package(json!({ "atEnd": "hide", "visible": true, "entrance": fade }));
    let mut e = Engine::on(dir.path(), "A").await;
    let first = e.since();
    let whole = e.view(first + 29).await;
    let half = e.view(first + 34).await;
    let gone = e.view(first + 41).await;
    assert_eq!((is(whole), is(gone)), ("blue", "yellow"));
    // Blue over yellow: as it goes the red of the yellow comes.
    assert!(
        whole[0] + 40 < half[0] && half[0] + 40 < gone[0],
        "{whole:?} {half:?} {gone:?}"
    );
}

#[tokio::test]
async fn it_plays_again_and_again() {
    let dir = package(json!({ "visible": true }));
    let mut e = Engine::on(dir.path(), "A").await;
    let first = e.since();
    assert_eq!(e.seen(first, &[30, 45]).await, ["blue", "blue"]);
    e.at_end("again").await.unwrap();
    let at = [29, 30, 39, 40, 59, 60, 70, 599, 600];
    let seen = e.seen(first, &at).await;
    let round = [
        "blue", "red", "red", "green", "blue", "red", "green", "blue", "red",
    ];
    assert_eq!(seen, round);
    assert_eq!(e.told(), [], "it has no end to tell of");
}

#[tokio::test]
async fn only_a_clip_has_an_end() {
    let dir = package(json!({}));
    let mut e = Engine::on(dir.path(), "A").await;
    let set = json!({ "elementId": "back", "patch": { "atEnd": "hide" } });
    let no = e.send("element.set", json!({}), set).await.unwrap_err();
    assert!(no.to_string().contains("E_UNSUPPORTED_FEATURE"), "{no}");
    assert!(e.at_end("sometimes").await.is_err());
    e.at_end("hide").await.unwrap();
}

/// In the Preview it waits on its first picture, and plays once it is taken.
#[tokio::test]
async fn switched_on_in_the_preview_it_plays_once_it_is_on_the_air() {
    let dir = package(json!({}));
    let mut e = Engine::on(dir.path(), "B").await;
    e.send("preview.set", json!({}), json!({ "itemRef": "A" }))
        .await
        .unwrap();
    e.until(e.now() + 40).await;
    e.show("clip", true).await;
    let now = e.now();
    assert_eq!(is(e.preview(now + 1).await), "red");
    assert_eq!(is(e.preview(now + 25).await), "red");
    e.cut("A").await;
    let since = e.since();
    assert!(since > now);
    assert_eq!(e.seen(since, &[0, 10, 20]).await, ["red", "green", "blue"]);
}

/// A scene that is stopped holds the picture its clip is at, and goes on from
/// there; one switched on meanwhile waits on its first.
#[tokio::test]
async fn it_stops_with_its_scene() {
    let dir = package(json!({ "visible": true }));
    let mut e = Engine::on(dir.path(), "A").await;
    let first = e.since();
    e.until(first + 12).await;
    let item = json!({ "itemId": "A" });
    e.send("item.stop", json!({}), item).await.unwrap();
    let held = e.now();
    let there = is(e.view(held + 1).await);
    assert_eq!(is(e.view(held + 200).await), there);
    e.show("clip", false).await;
    e.show("clip", true).await;
    assert_eq!(is(e.view(held + 201).await), "red");
    assert_eq!(is(e.view(held + 400).await), "red");
}

/// An engine that starts anew has it where it was, and says so.
#[tokio::test]
async fn after_a_restart_it_is_where_it_was() {
    let dir = package(json!({}));
    let mut e = Engine::new(dir.path()).await;
    let load = json!({ "packagePath": e.path });
    e.send("show.load", json!({}), load).await.unwrap();
    let snapshot = json!({
        "showState": "RUNNING", "packagePath": e.path, "packageLoadStateVersion": 1,
        "viewItem": "A", "viewItemStartFrame": 0, "previewItem": null,
        "visibleOverlays": [], "fallbackActive": false,
        "elementPatches": { "SCN_A/clip": { "visible": true } },
        "clips": [{ "sceneId": "SCN_A", "elementId": "clip", "sinceFrame": 500, "frames": LASTS }]
    });
    e.send(RESYNC, json!({}), snapshot).await.unwrap();
    assert_eq!(is(e.view(505).await), "red");
    assert_eq!(e.seen(500, &[15, 25, 60]).await, ["green", "blue", "blue"]);
    let Some(EngineFrame::Clips { clips, .. }) = clips_frame(&e.state) else {
        panic!("the control plane is to be told");
    };
    assert_eq!((clips.len(), clips[0].since_frame), (1, 500));
}

/// Its sound begins with its picture, and goes round with it.
#[tokio::test]
async fn it_is_heard_from_where_it_is_seen() {
    let dir = package(json!({}));
    let mut e = Engine::on(dir.path(), "T").await;
    let heard = |e: &Engine| {
        let all = std::mem::take(&mut *e.state.audio_commands.lock().unwrap());
        all.into_iter().rev().find_map(|c| match c {
            AudioCommand::TakeItem { sources, .. } => Some(sources),
            _ => None,
        })
    };
    assert_eq!(heard(&e).unwrap(), []);
    let start = e.now();
    e.until(start + 20).await;
    e.show("tone", true).await;
    let sources = heard(&e).unwrap();
    let (_, since, frames) = e.told().remove(0);
    assert_eq!(sources.len(), 1);
    assert_eq!((sources[0].began, sources[0].looping), (Some(since), false));
    assert!(since >= start + 20);
    let set = json!({ "elementId": "tone", "patch": { "atEnd": "again" } });
    e.send("element.set", json!({}), set).await.unwrap();
    let sources = heard(&e).unwrap();
    assert_eq!((sources[0].began, sources[0].looping), (Some(since), true));
    // As long as its pictures: `frames` of the house's 30.
    assert_eq!(sources[0].period, Some(frames * 1600));
}
