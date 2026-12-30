//! SPEC v0.4.46 row 71, §6.5: a ticker, pixel by pixel.
//!
//! Through the real render loop and the directive handler. GPU required; no
//! adapter fails loudly. The ticker stands on a ground of its own, so what is
//! under it is not in the way of the words: each frame of it must be the last
//! one, moved by its speed.

use nbe_engine::directive::{DirectiveError, DirectiveHandler};
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

const FONT: &str = "../../tests/fixtures/overlay_show/media/Amiri-Regular.ttf";
/// The ticker's box: 88 pixels high at the foot, without its last line.
const TOP: usize = 988;
const HIGH: usize = 86;
const SPEED: usize = 4;

fn package() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    std::fs::copy(FONT, dir.path().join("media/font.ttf")).unwrap();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([12, 200, 90, 255]))
        .save(dir.path().join("media/slate.png"))
        .unwrap();
    let scene = |id: &str, color: &str| {
        json!({ "id": id, "elements": [
            { "id": "back", "kind": "graphic", "z": 0, "templateId": "t", "fields": { "color": color } }
        ] })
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
            { "id": "face", "kind": "font", "source": "media/font.ttf" }
        ],
        "templates": [
            { "id": "tpl", "kind": "ticker", "fontAssetIds": ["face"], "fields": [{ "name": "text" }] }
        ],
        "scenes": [scene("S", "#400000"), scene("W", "#004000")],
        "overlays": [
            { "id": "low", "elements": [{ "id": "tick", "kind": "ticker", "z": 1, "templateId": "tpl",
                "fields": { "text": "The show's own words", "speedPxPerFrame": SPEED,
                            "backingColor": "#101820", "backingOpacity": 1 },
                "transform": { "x": 0.0, "y": 0.915, "w": 1.0, "h": 0.0815 } }] }
        ],
        "control": { "bindings": [] },
        "rundown": { "id": "R", "items": [
            { "id": "A", "kind": "sceneRef", "sceneRef": "S" },
            { "id": "B", "kind": "sceneRef", "sceneRef": "W" }
        ]}
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    dir
}

/// The ticker's part of a frame.
#[derive(Clone, PartialEq)]
struct Band(Vec<u8>);

impl Band {
    fn at(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * VIEW_W as usize + x) * 4;
        [self.0[i], self.0[i + 1], self.0[i + 2]]
    }

    /// How many of its pixels, from `from` on, are not those of `other` `by`
    /// pixels to the left.
    fn differs(&self, other: &Self, by: usize, from: usize) -> usize {
        let wide = VIEW_W as usize;
        let all = (0..HIGH).flat_map(|y| (from..wide - by).map(move |x| (x, y)));
        all.filter(|(x, y)| {
            let (a, b) = (self.at(*x, *y), other.at(x + by, *y));
            a.iter().zip(b).any(|(a, b)| a.abs_diff(b) > 2)
        })
        .count()
    }

    fn share(&self, like: impl Fn([u8; 3]) -> bool) -> f32 {
        let wide = VIEW_W as usize;
        let all = (0..HIGH).flat_map(|y| (0..wide).map(move |x| (x, y)));
        all.filter(|(x, y)| like(self.at(*x, *y))).count() as f32 / (wide * HIGH) as f32
    }

    /// Letters, whatever they say.
    fn said(&self) -> f32 {
        self.share(|p| p.iter().all(|c| *c > 180))
    }
}

fn red([r, g, b]: [u8; 3]) -> bool {
    r > 150 && g < 60 && b < 60
}

struct Engine {
    state: Arc<EngineState>,
    handler: DirectiveHandler,
    render: RenderLoop,
    sv: u64,
    frame: u64,
    dir: tempfile::TempDir,
}

impl Engine {
    async fn new() -> Engine {
        Self::loaded(json!({})).await
    }

    /// With what a load says of a show that is not as written.
    async fn loaded(with: Value) -> Engine {
        let state = Arc::new(EngineState::new(30));
        let handler = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
        let render = RenderLoop::new(state.clone()).await.unwrap_or_else(|e| {
            panic!("wgpu adapter unavailable; tests must FAIL loudly, not skip: {e}")
        });
        let mut e = Engine {
            state,
            handler,
            render,
            sv: 0,
            frame: 0,
            dir: package(),
        };
        let mut load = with;
        load["packagePath"] = json!(e.dir.path().to_string_lossy());
        e.send("show.load", json!({}), load).await.unwrap();
        e.cut("A").await;
        e.send("overlay.show", json!({ "overlayId": "low" }), json!({}))
            .await
            .unwrap();
        e
    }

    async fn send(
        &mut self,
        name: &str,
        target: Value,
        given: Value,
    ) -> Result<(), DirectiveError> {
        self.sv += 1;
        let frame = DirectiveFrame {
            v: PROTOCOL_VERSION.into(),
            kind: DirectiveKind::Directive,
            seq: self.sv,
            state_version: self.sv,
            command: name.into(),
            target,
            payload: given,
        };
        self.handler.apply(&frame).await
    }

    async fn cut(&mut self, item: &str) {
        let (to, cut) = (json!({ "itemRef": item }), json!({ "transition": "cut" }));
        self.send("view.cut", to, cut).await.unwrap();
        *self.state.transition.lock().unwrap() = None;
    }

    async fn tell(&mut self, items: Value, at_once: bool) {
        let given = json!({ "items": items, "atOnce": at_once });
        self.send("ticker.override", json!({}), given)
            .await
            .unwrap();
    }

    async fn look(&mut self, look: Value) {
        self.send("ticker.set", json!({}), look).await.unwrap();
    }

    /// The next frame's ticker. The worker is let catch up, as it does between
    /// two frames of a show.
    async fn next(&mut self) -> Band {
        self.frame += 1;
        self.render
            .render_frame(self.frame, Some(Duration::from_secs(5)));
        tokio::time::sleep(Duration::from_millis(4)).await;
        let all = self.render.readback_view().await;
        assert_eq!(all.len(), (VIEW_W * VIEW_H * 4) as usize);
        let row = VIEW_W as usize * 4;
        Band(all[TOP * row..(TOP + HIGH) * row].to_vec())
    }

    /// `n` frames, each of them the last one moved.
    async fn go_by(&mut self, n: usize, mut last: Band, why: &str) -> Band {
        for i in 0..n {
            let now = self.next().await;
            let off = now.differs(&last, SPEED, 0);
            let ground = now.at(3, 1);
            assert_eq!(
                off, 0,
                "{why}: frame {i} is not the last one moved, {ground:?}"
            );
            last = now;
        }
        last
    }
}

fn headlines(from: usize, n: usize) -> Value {
    let one = |i: usize| json!({ "id": format!("h{i}"), "text": format!("Headline number {i} of the day") });
    (from..from + n).map(one).collect()
}

/// The show's own words go round and round without a seam, and a take under
/// them does not touch them.
#[tokio::test]
async fn every_frame_is_the_last_one_moved() {
    let mut e = Engine::new().await;
    let first = e.next().await;
    assert!(first.said() > 0.02, "{}", first.said());
    let ground = first.share(|p| p == [16, 24, 32]);
    assert!(ground > 0.5, "on its own ground: {ground}");
    let last = e.go_by(150, first, "alone").await;
    e.cut("B").await;
    let last = e.go_by(10, last, "over a cut").await;
    let mix = json!({ "transition": "mix", "durationFrames": 15 });
    e.send("view.take", json!({ "itemRef": "A" }), mix)
        .await
        .unwrap();
    e.go_by(20, last, "over a mix").await;
    let shaped = e.render.text_rasterizations.load(Ordering::SeqCst);
    assert_eq!(shaped, 1, "its picture was made once");
}

/// Forty headlines, one of them longer than any picture.
#[tokio::test]
async fn a_long_list_goes_by_whole() {
    let mut e = Engine::new().await;
    let mut list = headlines(0, 40);
    list[2]["text"] = json!("A very long story of the harbour ".repeat(12));
    e.tell(list, true).await;
    let first = e.next().await;
    assert!(first.said() > 0.05, "{}", first.said());
    e.go_by(900, first, "forty").await;
    assert_eq!(e.state.graphics.lock().unwrap().ticker.items.len(), 40);
}

/// News that comes in does not move a word that is being read; what the
/// operator takes out is gone with the next frame.
#[tokio::test]
async fn news_comes_after_what_is_on() {
    let mut e = Engine::new().await;
    e.tell(headlines(10, 6), true).await;
    let mut last = e.next().await;
    last = e.go_by(20, last, "six").await;
    // Two new ones, and the first three are no news any more.
    let mut list = headlines(1, 2);
    list.as_array_mut()
        .unwrap()
        .extend(headlines(13, 3).as_array().unwrap().clone());
    e.tell(list, false).await;
    last = e.go_by(500, last, "with news").await;
    // All of another list.
    e.tell(headlines(50, 6), true).await;
    let now = e.next().await;
    assert!(now.differs(&last, SPEED, 0) > 1000, "it is there at once");
    assert!(now.said() > 0.05, "and whole");
}

/// It stands still, goes on, and goes as fast as the operator says.
#[tokio::test]
async fn it_goes_as_the_operator_says() {
    let mut e = Engine::new().await;
    e.tell(headlines(0, 6), true).await;
    let last = e.next().await;
    e.look(json!({ "paused": true, "way": "scroll" })).await;
    let still = e.next().await;
    assert_eq!(still.differs(&last, 0, 0), 0, "it stands");
    e.look(json!({ "speed": 9, "paused": false, "way": "scroll" }))
        .await;
    let fast = e.next().await;
    assert_eq!(fast.differs(&still, 9, 0), 0, "nine pixels a frame");
    e.look(json!({ "paused": false, "way": "scroll" })).await;
    e.go_by(5, fast, "at the show's own speed").await;
}

/// One at a time: it is there, it stands, the next one takes its place.
#[tokio::test]
async fn one_at_a_time() {
    let mut e = Engine::new().await;
    e.look(json!({ "paused": false, "way": "flip" })).await;
    e.tell(headlines(0, 3), true).await;
    let first = e.next().await;
    assert!(first.said() > 0.02);
    for i in 0..100 {
        let now = e.next().await;
        assert_eq!(now.differs(&first, 0, 0), 0, "frame {i}");
    }
    let mut last = first.clone();
    for _ in 0..40 {
        last = e.next().await;
    }
    assert!(last.differs(&first, 0, 0) > 100, "the next one is there");
    assert!(last.said() > 0.02);
}

/// What is breaking has its red word before it, and only that.
#[tokio::test]
async fn breaking_is_red() {
    let mut e = Engine::new().await;
    e.tell(headlines(0, 3), true).await;
    assert_eq!(e.next().await.share(red), 0.0);
    e.tell(
        json!([{ "text": "The harbour is shut", "breaking": true }]),
        true,
    )
    .await;
    let now = e.next().await;
    let share = now.share(red);
    assert!((0.02..0.6).contains(&share), "{share}");
    e.go_by(300, now, "breaking").await;
}

/// The show's own words are back when there is nothing else to say.
#[tokio::test]
async fn an_empty_list_is_the_shows_own_words() {
    let mut e = Engine::new().await;
    let own = e.next().await;
    e.tell(headlines(0, 3), true).await;
    let other = e.next().await;
    assert!(other.differs(&own, 0, 0) > 1000);
    e.tell(json!([]), true).await;
    let back = e.next().await;
    assert_eq!(back.differs(&own, 0, 0), 0);
}

/// An engine that starts again, and a show that is loaded, have the ticker as
/// the operator left it.
#[tokio::test]
async fn a_load_and_a_resync_say_how_it_is() {
    let ticker = json!({
        "items": [{ "text": "The harbour is shut", "breaking": true }],
        "source": "rss", "atOnce": true, "speed": 9, "paused": false, "way": "scroll"
    });
    let mut loaded = Engine::loaded(json!({ "ticker": ticker })).await;
    let was = loaded.next().await;
    assert!(was.share(red) > 0.02);
    let now = loaded.next().await;
    assert_eq!(now.differs(&was, 9, 0), 0);
    assert_eq!(loaded.state.graphics.lock().unwrap().ticker.source, "rss");

    let mut other = Engine::new().await;
    assert_eq!(other.next().await.share(red), 0.0);
    let path = other.dir.path().to_string_lossy().to_string();
    let snapshot = json!({ "packagePath": path, "viewItem": "A", "visibleOverlays": ["low"], "ticker": ticker });
    other
        .send("show.resync", json!({}), snapshot)
        .await
        .unwrap();
    assert_eq!(other.next().await.differs(&was, 0, 0), 0);
}

/// A list that does not read changes nothing.
#[tokio::test]
async fn what_does_not_read_is_refused() {
    let mut e = Engine::new().await;
    let was = e.next().await;
    for (name, given) in [
        ("ticker.override", json!({ "items": "none" })),
        ("ticker.override", json!({ "items": [{ "id": "a" }] })),
        ("ticker.set", json!({ "paused": false, "way": "sideways" })),
    ] {
        let refused = e.send(name, json!({}), given.clone()).await;
        assert!(refused.is_err(), "{name} {given}");
    }
    e.go_by(3, was, "refused").await;
}
