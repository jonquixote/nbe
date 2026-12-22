//! SPEC v0.4.46 row 36: a clip or a picture put into the show while it runs.
//!
//! `rundown.items`, a load and a resync name the files that are in the show.
//! Each is a scene of its own, prepared aside while the show draws, and drawn
//! once it is on the graphics card. The control plane's half is
//! `packages/control-plane/src/dropped-media.test.ts`.
//!
//! Pixels, through the real render loop, the added_items shape. GPU required;
//! no adapter fails loudly. The clip is a phone's: stored 1280x720, turned a
//! quarter by its file, 2.483 s with a tone; red, green over blue, white, and
//! a square in the middle whose luma is 30 + 80 t.

use nbe_engine::audio_driver::{AudioDriver, NullSink};
use nbe_engine::directive::{DirectiveError, DirectiveHandler};
use nbe_engine::media::{HEAD_FRAMES, WINDOW_FRAMES};
use nbe_engine::render::{RenderLoop, PREVIEW_H, PREVIEW_W, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{
    command, DirectiveFrame, DirectiveKind, EngineFrame, ItemEvent, MediaReport, MediaState,
    PROTOCOL_VERSION,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

type Px = [u8; 3];
const GREEN: Px = [0, 255, 0];
const BLACK: Px = [0, 0, 0];

/// In the View, the clip's four corners (it stands in the middle third), its
/// middle, and the empty side.
const TOP_LEFT: (f32, f32) = (0.37, 0.1);
const TOP_RIGHT: (f32, f32) = (0.63, 0.1);
const BOTTOM_LEFT: (f32, f32) = (0.37, 0.9);
const BOTTOM_RIGHT: (f32, f32) = (0.63, 0.9);
const MIDDLE: (f32, f32) = (0.5, 0.5);
const SIDE: (f32, f32) = (0.1, 0.5);

/// Its corners' colours, top left first. Not the pure ones: the file does not
/// say how it was coded, so its red is read as BT.709's.
const CLIP: [Px; 4] = [[255, 24, 0], [0, 216, 0], [0, 15, 255], [255, 255, 255]];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/media")
        .join(name)
}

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
        "scenes": [{ "id": "GREEN", "elements": [
            { "id": "fill", "kind": "graphic", "z": 1, "templateId": "t", "fields": { "color": "#00ff00" } }
        ]}],
        "control": { "bindings": [] },
        "rundown": { "id": "R", "items": [{ "id": "A", "kind": "sceneRef", "sceneRef": "GREEN" }]}
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    dir
}

fn clip(id: &str) -> Value {
    json!({ "id": id, "file": fixture("phone_sideways_720_vfr.mp4"), "kind": "video" })
}

/// An item showing the file `id`, named `<id>-item`.
fn item(id: &str) -> Value {
    json!({ "id": format!("{id}-item"), "of": null, "sceneRef": id })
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
        static CAMERA: std::sync::Once = std::sync::Once::new();
        CAMERA.call_once(|| std::env::set_var("NBE_CAMERAS", "slow=synthetic:700"));
        let dir = package();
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
            dir,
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

    /// These files are in the show, each with an item of its own.
    async fn give(&mut self, media: Vec<Value>) {
        let items: Vec<Value> = media
            .iter()
            .map(|m| item(m["id"].as_str().unwrap()))
            .collect();
        self.put(items, media).await;
    }

    async fn put(&mut self, items: Vec<Value>, media: Vec<Value>) {
        self.send(
            command::RUNDOWN_ITEMS,
            json!({}),
            json!({ "added": items, "graphics": [], "media": media }),
        )
        .await
        .unwrap();
    }

    /// The newest report of the files, if one came since the last look.
    fn reported(&self) -> Option<Vec<MediaReport>> {
        let mut newest = None;
        for f in self.out.drain() {
            if let EngineFrame::Media { media, .. } = f {
                newest = Some(media);
            }
        }
        newest
    }

    fn draw(&mut self) {
        self.frame += 1;
        self.render
            .render_frame(self.frame, Some(Duration::from_secs(5)));
    }

    /// Draw until no file is being prepared; what the engine then says.
    async fn settled(&mut self) -> Vec<MediaReport> {
        let until = Instant::now() + Duration::from_secs(40);
        while Instant::now() < until {
            self.draw();
            if let Some(r) = self.reported() {
                if r.iter().all(|m| m.state != MediaState::Loading) {
                    return r;
                }
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the files were not prepared within 40 s");
    }

    /// Cut to `item` at the next frame drawn. The cut is over: these tests draw
    /// faster and slower than the clock runs.
    async fn cut(&mut self, item: &str) {
        self.send(
            "view.cut",
            json!({ "itemRef": item }),
            json!({ "transition": "cut" }),
        )
        .await
        .unwrap();
        self.state
            .view_item_start_frame
            .store(self.frame + 1, Ordering::SeqCst);
        *self.state.transition.lock().unwrap() = None;
    }

    /// Wait until the clip's picture `n`, which the next frame shows, is there.
    async fn has_read(&mut self, n: u64) {
        let until = Instant::now() + Duration::from_secs(20);
        while !self.render.clip_window_report(n)[0].resident {
            assert!(Instant::now() < until, "picture {n} never came");
            tokio::time::sleep(Duration::from_millis(2)).await;
            // The frame before it again, which only reads on.
            self.render
                .render_frame(self.frame, Some(Duration::from_secs(5)));
        }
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

    /// Whether the View's four corners are the clip's, upright.
    async fn shows_the_clip(&mut self) -> bool {
        let shown = self
            .view([TOP_LEFT, TOP_RIGHT, BOTTOM_LEFT, BOTTOM_RIGHT, SIDE])
            .await;
        let it_does = shown[..4].iter().zip(CLIP).all(|(a, b)| near(*a, b)) && shown[4] == BLACK;
        if !it_does {
            eprintln!("frame {} shows {shown:?}", self.frame);
        }
        it_does
    }

    /// The moment of the clip the View shows, in seconds, read off its middle.
    async fn moment(&mut self) -> f64 {
        let [px] = self.view([MIDDLE]).await;
        (f64::from(px[1]) * 219.0 / 255.0 + 16.0 - 30.0) / 80.0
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

fn states(reports: &[MediaReport]) -> Vec<(&str, MediaState)> {
    reports.iter().map(|r| (r.id.as_str(), r.state)).collect()
}

#[tokio::test]
async fn a_phones_clip_joins_the_running_show_and_plays() {
    let mut e = Engine::new(json!({})).await;
    e.cut("A").await;
    assert_eq!(e.view([MIDDLE]).await, [GREEN]);

    let asked = Instant::now();
    e.give(vec![clip("storm")]).await;
    let answered = asked.elapsed();
    assert_eq!(
        states(&e.reported().expect("said at once")),
        [("storm", MediaState::Loading)]
    );
    // It is in the Preview already, and draws nothing there yet; the View has
    // what it had.
    e.send("preview.set", json!({}), json!({ "itemRef": "storm-item" }))
        .await
        .unwrap();
    assert_eq!(e.preview([TOP_LEFT]).await, [BLACK]);
    assert_eq!(e.view([MIDDLE]).await, [GREEN]);

    let ready = e.settled().await;
    assert_eq!(states(&ready), [("storm", MediaState::Ready)]);
    assert!(
        answered < asked.elapsed() / 2,
        "the directive did not wait for the file: {answered:?}"
    );
    assert_eq!(ready[0].duration_frames, Some(74));
    assert!(ready[0].has_audio);
    let b = ready[0].transform.expect("its place in the View");
    assert!((b.w - 0.3167).abs() < 1e-3 && b.h == 1.0, "{b:?}");
    assert!(
        e.render.loop_cache_events.is_empty(),
        "nothing of it was uploaded by the render thread"
    );

    // Cued on its first picture, upright, its sides empty.
    let [red, side] = e.preview([TOP_LEFT, SIDE]).await;
    assert!(near(red, CLIP[0]) && side == BLACK, "{red:?} {side:?}");

    e.cut("storm-item").await;
    assert!(e.shows_the_clip().await);
    // Every frame its own moment, well past the head and the window: the
    // decoder opened anew where they end. Each waits for its picture, so a
    // slow machine is slow and not wrong.
    assert!(74 > u64::from(HEAD_FRAMES + WINDOW_FRAMES) * 2);
    for n in 1..74u32 {
        e.has_read(u64::from(n)).await;
        let got = e.moment().await;
        let t = f64::from(n) / 30.0;
        // The file has no picture between 0.983 s and 1.167 s.
        let gap = if (0.99..1.16).contains(&t) { 0.17 } else { 0.0 };
        assert!(
            // A picture's time (1/30 s) and two steps of luma.
            got > t - gap - 0.06 && got < t + 0.02,
            "frame {n}: {got:.3} s shown, {t:.3} s due"
        );
    }
    // Past its end it holds its last picture.
    e.frame += 100;
    assert!(e.moment().await > 2.3);

    // Taken again, it begins at its beginning and plays on.
    e.cut("storm-item").await;
    for n in 0..45u32 {
        e.has_read(u64::from(n)).await;
        let (t, got) = (f64::from(n) / 30.0, e.moment().await);
        assert!(got < t + 0.02, "again, frame {n}: {got:.3} s shown");
    }
    assert!(e.moment().await > 1.4);
}

/// The same file in the package and dropped on the board is the same picture:
/// one is decoded to RGBA by the platform, the other to 4:2:0 and turned into
/// colour by the shader.
#[tokio::test]
async fn it_looks_as_it_would_in_the_package() {
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shows/live_show/media/field_clip.mp4");
    let mut e = Engine::new(json!({})).await;
    std::fs::copy(&file, e.dir.path().join("media/field.mp4")).unwrap();
    let path = e.dir.path().join("manifest.json");
    let mut manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    manifest["assets"].as_array_mut().unwrap().push(
        json!({ "id": "packed", "kind": "video", "source": "media/field.mp4", "format": "h264" }),
    );
    manifest["scenes"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "id": "PACKED", "elements": [
            { "id": "main", "kind": "clip", "z": 1, "assetId": "packed" }
        ]}));
    std::fs::write(&path, manifest.to_string()).unwrap();
    e.send(
        "show.load",
        json!({}),
        json!({
            "packagePath": e.dir.path().to_string_lossy(),
            "addedItems": [
                item("dropped"),
                { "id": "packed-item", "of": null, "sceneRef": "PACKED" }
            ],
            "addedMedia": [{ "id": "dropped", "file": file, "kind": "video" }],
        }),
    )
    .await
    .unwrap();
    e.settled().await;
    let mut pictures = Vec::new();
    for item in ["packed-item", "dropped-item"] {
        e.cut(item).await;
        e.frame += 12; // the same moment of each
        e.draw();
        pictures.push(e.render.readback_view().await);
    }
    let (packed, dropped) = (&pictures[0], &pictures[1]);
    let colours: std::collections::HashSet<[u8; 3]> = packed
        .as_chunks::<4>()
        .0
        .iter()
        .step_by(997)
        .map(|p| [p[0] / 32, p[1] / 32, p[2] / 32])
        .collect();
    assert!(colours.len() > 8, "a picture worth comparing: {colours:?}");
    let mut worst = 0u8;
    let mut total = 0u64;
    for (a, b) in packed.iter().zip(dropped) {
        worst = worst.max(a.abs_diff(*b));
        total += u64::from(a.abs_diff(*b));
    }
    let mean = total as f64 / packed.len() as f64;
    assert!(
        mean < 1.0 && worst < 24,
        "{mean:.2} levels apart on average, {worst} at most"
    );
}

#[tokio::test]
async fn its_sound_is_there_with_its_picture_and_goes_with_it() {
    let mut e = Engine::new(json!({})).await;
    let silent = json!({ "id": "mute", "file": fixture("cadence_12.mp4"), "kind": "video" });
    e.give(vec![clip("storm"), silent.clone()]).await;
    let plays = |e: &Engine, item: &str| -> Vec<String> {
        let map = e.state.item_audio.lock().unwrap();
        map.get(item)
            .into_iter()
            .flatten()
            .map(|s| s.asset_id.clone())
            .collect()
    };
    assert!(plays(&e, "storm-item").is_empty(), "nothing to hear yet");
    let mut driver = AudioDriver::new(e.state.clone(), Box::new(NullSink::new(1600)), 30);
    driver.set_meter_window(driver.block_duration());
    driver.cycle(0);
    let ready = e.settled().await;
    assert_eq!(
        ready.iter().map(|r| r.has_audio).collect::<Vec<_>>(),
        [true, false]
    );
    assert_eq!(plays(&e, "storm-item"), ["storm"]);
    assert!(plays(&e, "mute-item").is_empty(), "it has no sound");
    let held = |e: &Engine| e.state.audio_assets.lock().unwrap().len();
    let changes = e.state.media.sounds.load(Ordering::SeqCst);
    assert_eq!((held(&e), changes), (1, 1));

    // The audio thread was here before the clip, and plays it all the same.
    // Its sound starts on the engine's own clock, which `cut` does not keep.
    e.send(
        "view.cut",
        json!({ "itemRef": "storm-item" }),
        json!({ "transition": "cut" }),
    )
    .await
    .unwrap();
    let start = e.state.view_item_start_frame.load(Ordering::SeqCst);
    for n in 0..30 {
        driver.cycle(start + n);
    }
    let loudest = e
        .state
        .bus_peaks
        .lock()
        .unwrap()
        .values()
        .fold(-120.0, |a: f64, b| a.max(*b));
    assert!(loudest > -40.0, "the clip is heard: {loudest} dBFS");
    e.cut("A").await;

    e.give(vec![silent]).await;
    assert_eq!(held(&e), 0);
    assert_eq!(
        e.state.media.sounds.load(Ordering::SeqCst),
        2,
        "the audio thread is told"
    );
}

#[tokio::test]
async fn a_picture_is_shown_whole_in_the_middle() {
    let mut e = Engine::new(json!({})).await;
    // As wide as the View, and lower: yellow, its left tenth blue.
    let file = e.dir.path().join("wide.png");
    image::RgbaImage::from_fn(960, 270, |x, _| {
        image::Rgba(if x < 96 {
            [0, 0, 255, 255]
        } else {
            [255, 255, 0, 255]
        })
    })
    .save(&file)
    .unwrap();
    e.give(vec![json!({ "id": "map", "file": file, "kind": "image" })])
        .await;
    let ready = e.settled().await;
    assert_eq!(states(&ready), [("map", MediaState::Ready)]);
    assert_eq!(
        (ready[0].duration_frames, ready[0].has_audio),
        (None, false)
    );
    e.cut("map-item").await;
    assert_eq!(
        e.view([(0.05, 0.5), (0.5, 0.5), (0.5, 0.2), (0.5, 0.8)])
            .await,
        [[0, 0, 255], [255, 255, 0], BLACK, BLACK]
    );
    // The inspector's change is laid over the place it was given.
    e.send(
        "element.set",
        json!({}),
        json!({
            "elementId": "map",
            "scope": "map",
            "patch": { "transform": { "x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0 } }
        }),
    )
    .await
    .unwrap();
    assert_eq!(e.view([(0.5, 0.2)]).await, [[255, 255, 0]]);
}

#[tokio::test]
async fn what_is_taken_out_goes_and_what_still_shows_stays_until_it_does_not() {
    let mut e = Engine::new(json!({})).await;
    e.give(vec![clip("one"), clip("two")]).await;
    e.settled().await;
    let on_card = |e: &Engine| e.render.resident_loops().into_iter().collect::<Vec<_>>();
    assert_eq!(on_card(&e), ["one", "two"]);

    // `one` is on the View when both are taken out.
    e.cut("one-item").await;
    assert!(e.shows_the_clip().await);
    e.give(vec![]).await;
    assert_eq!(states(&e.settled().await), [("one", MediaState::Ready)]);
    assert!(e.shows_the_clip().await, "nothing on air was pulled");
    assert_eq!(on_card(&e), ["one"]);

    // Off the View, it goes with the next change.
    e.cut("A").await;
    e.give(vec![]).await;
    e.draw();
    assert!(on_card(&e).is_empty());
    assert!(e.state.video.lock().unwrap().assets.is_empty());
    assert!(e.reported().expect("said").is_empty());

    // One taken out while it was being prepared never arrives.
    e.give(vec![clip("three")]).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    e.give(vec![]).await;
    for _ in 0..100 {
        e.draw();
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert!(on_card(&e).is_empty());
    assert!(e.state.video.lock().unwrap().assets.is_empty());
    assert!(e.state.audio_assets.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_file_that_cannot_be_shown_says_why_and_the_next_one_is_not_held_up() {
    let mut e = Engine::new(json!({})).await;
    let words = e.dir.path().join("words.mp4");
    std::fs::write(&words, "not a video").unwrap();
    let gone = e.dir.path().join("gone.mp4");
    let huge = e.dir.path().join("huge.png");
    image::GrayImage::new(8193, 1).save(&huge).unwrap();
    e.give(vec![
        json!({ "id": "words", "file": words, "kind": "video" }),
        json!({ "id": "gone", "file": gone, "kind": "video" }),
        json!({ "id": "paper", "file": words, "kind": "image" }),
        json!({ "id": "tone", "file": fixture("tone_44k1.wav"), "kind": "video" }),
        json!({ "id": "folder", "file": e.dir.path(), "kind": "video" }),
        json!({ "id": "huge", "file": huge, "kind": "image" }),
        clip("storm"),
    ])
    .await;
    let settled = e.settled().await;
    let why: Vec<(&str, Option<&str>)> = settled
        .iter()
        .map(|r| (r.id.as_str(), r.reason.as_deref()))
        .collect();
    assert_eq!(
        why,
        [
            ("words", Some("There is no picture in this file.")),
            ("gone", Some("The file is not there any more.")),
            ("paper", Some("This picture cannot be read.")),
            ("tone", Some("There is no picture in this file.")),
            ("folder", Some("It is not a file.")),
            ("huge", Some("This picture is too large.")),
            ("storm", None),
        ]
    );
    assert_eq!(settled[6].state, MediaState::Ready);

    // Put right, it is ready with the next change, and what was ready stays.
    std::fs::copy(fixture("cadence_12.mp4"), &gone).unwrap();
    e.give(vec![
        json!({ "id": "gone", "file": gone, "kind": "video" }),
        clip("storm"),
    ])
    .await;
    let first = e.reported().expect("said at once");
    assert_eq!(
        states(&first),
        [("storm", MediaState::Ready), ("gone", MediaState::Loading)]
    );
    let mut now = e.settled().await;
    now.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(
        states(&now),
        [("gone", MediaState::Ready), ("storm", MediaState::Ready)]
    );
}

#[tokio::test]
async fn what_the_package_declares_is_never_replaced_nor_removed() {
    let mut e = Engine::new(json!({})).await;
    // `GREEN` is its scene, `slate` its asset.
    let as_the_package = |id: &str| {
        let mut m = clip("x");
        m["id"] = json!(id);
        m
    };
    e.give(vec![
        as_the_package("GREEN"),
        as_the_package("slate"),
        clip("storm"),
    ])
    .await;
    let settled = e.settled().await;
    let taken = Some("The show has something of this name already.");
    let why: Vec<_> = settled.iter().map(|r| r.reason.as_deref()).collect();
    assert_eq!(why, [taken, taken, None]);
    for _ in 0..2 {
        e.give(vec![]).await;
        e.cut("A").await;
        assert_eq!(e.view([MIDDLE]).await, [GREEN]);
    }
}

#[tokio::test]
async fn a_file_replaced_by_another_shape_holds_its_picture() {
    let mut e = Engine::new(json!({})).await;
    let file = e.dir.path().join("swapped.mp4");
    std::fs::copy(fixture("phone_sideways_720_vfr.mp4"), &file).unwrap();
    e.give(vec![json!({ "id": "swap", "file": file, "kind": "video" })])
        .await;
    e.settled().await;
    let wide =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shows/live_show/media/field_clip.mp4");
    std::fs::copy(wide, &file).unwrap();
    e.cut("swap-item").await;
    for _ in 0..60 {
        e.draw();
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(e.shows_the_clip().await, "the last picture it had");
    assert_eq!(e.render.clips_decoding(), 0, "given up on");
}

#[tokio::test]
async fn an_engine_that_comes_back_has_them_and_one_that_never_left_keeps_them() {
    // The files a show had when it was loaded again.
    let mut e = Engine::new(json!({
        "addedItems": [item("storm")],
        "addedMedia": [clip("storm")],
    }))
    .await;
    assert_eq!(states(&e.settled().await), [("storm", MediaState::Ready)]);

    let snapshot = |e: &Engine, version: u64| {
        json!({
            "showState": "RUNNING",
            "packagePath": e.dir.path().to_string_lossy(),
            "packageLoadStateVersion": version,
            "viewItem": "storm-item",
            "viewItemStartFrame": e.frame + 1,
            "addedItems": [item("storm")],
            "addedMedia": [clip("storm")],
        })
    };
    // A connection lost and found: the same show, the same files, still ready.
    let same = snapshot(&e, 1);
    e.send(command::RESYNC, json!({}), same).await.unwrap();
    let kept = e.reported().expect("every resync is answered");
    assert_eq!(states(&kept), [("storm", MediaState::Ready)]);
    assert!(e.shows_the_clip().await, "nothing on air blinked");

    // Another load of the show: everything of the old one goes, and the file
    // on the View is prepared again and takes its place there.
    let again = snapshot(&e, 77);
    e.send(command::RESYNC, json!({}), again).await.unwrap();
    assert_eq!(
        states(&e.reported().expect("said")),
        [("storm", MediaState::Loading)]
    );
    assert_eq!(states(&e.settled().await), [("storm", MediaState::Ready)]);
    assert!(e.shows_the_clip().await);

    // Another, and the file has gone since: the slate, never a black View.
    let mut gone = snapshot(&e, 78);
    gone["addedMedia"][0]["file"] = json!(e.dir.path().join("gone.mp4"));
    e.send(command::RESYNC, json!({}), gone).await.unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    let missing = loop {
        e.draw();
        let event = e.out.drain().into_iter().find_map(|f| match f {
            EngineFrame::ItemEvent {
                item_ref, event, ..
            } => Some((item_ref, event)),
            _ => None,
        });
        if let Some(event) = event {
            break event;
        }
        assert!(Instant::now() < until, "nothing said");
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    assert_eq!(missing, ("storm-item".into(), ItemEvent::Missing));
    let [slate] = e.view([MIDDLE]).await;
    assert!(near(slate, [12, 200, 90]), "{slate:?}");

    // A new show has none of them.
    let path = e.dir.path().to_string_lossy().to_string();
    e.send("show.load", json!({}), json!({ "packagePath": path }))
        .await
        .unwrap();
    e.draw();
    assert!(e.render.resident_loops().is_empty());
    assert!(e.state.video.lock().unwrap().assets.is_empty());
}

/// An engine that comes back mid-show opens the show's camera before it puts
/// anything on the View, and has long given the file up by then.
#[tokio::test]
async fn a_file_given_up_on_before_the_view_names_it_takes_the_slate() {
    let mut e = Engine::new(json!({})).await;
    let manifest = e.dir.path().join("manifest.json");
    let mut show: Value = serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    show["scenes"].as_array_mut().unwrap().push(json!({
        "id": "HOST", "elements": [{ "id": "cam", "kind": "camera", "z": 1, "cameraId": "slow" }]
    }));
    std::fs::write(&manifest, show.to_string()).unwrap();
    let mut gone = clip("storm");
    gone["file"] = json!(e.dir.path().join("gone.mp4"));
    let snapshot = json!({
        "showState": "RUNNING",
        "packagePath": e.dir.path().to_string_lossy(),
        "packageLoadStateVersion": 9,
        "viewItem": "storm-item",
        "viewItemStartFrame": e.frame + 1,
        "fallbackActive": false,
        "addedItems": [item("storm")],
        "addedMedia": [gone],
    });
    let started = Instant::now();
    e.send(command::RESYNC, json!({}), snapshot).await.unwrap();
    assert!(
        started.elapsed() >= Duration::from_millis(700),
        "the camera"
    );
    let missing: Vec<_> = e
        .out
        .drain()
        .into_iter()
        .filter_map(|f| match f {
            EngineFrame::ItemEvent {
                item_ref, event, ..
            } => Some((item_ref, event)),
            _ => None,
        })
        .collect();
    assert_eq!(missing, [("storm-item".into(), ItemEvent::Missing)]);
    e.draw();
    let [slate] = e.view([MIDDLE]).await;
    assert!(near(slate, [12, 200, 90]), "{slate:?}");
}

#[tokio::test]
async fn at_rest_it_holds_no_decoder_and_little_of_the_card() {
    let mut e = Engine::new(json!({})).await;
    e.give(vec![clip("one"), clip("two"), clip("three")]).await;
    e.settled().await;
    for _ in 0..10 {
        e.draw();
    }
    for clip in e.render.clip_window_report(u64::from(HEAD_FRAMES)) {
        assert_eq!(clip.head, u64::from(HEAD_FRAMES));
        assert_eq!(clip.window_len, WINDOW_FRAMES as usize);
        // 4:2:0, no larger than it shows: 0.98 MB a frame, 32 MB a clip.
        let frame = clip.slot_texture.expect("a frame of its window");
        assert_eq!((frame.width(), frame.height()), (608, 1080 * 3 / 2));
        assert_eq!(frame.format(), wgpu::TextureFormat::R8Unorm);
    }
    let decoding = |e: &Engine| e.render.clips_decoding();
    assert_eq!(decoding(&e), 0, "three at rest");
    e.send("preview.set", json!({}), json!({ "itemRef": "two-item" }))
        .await
        .unwrap();
    e.draw();
    assert_eq!(
        decoding(&e),
        1,
        "the one in the Preview, before it is taken"
    );
    e.send("preview.set", json!({}), json!({ "itemRef": "A" }))
        .await
        .unwrap();
    e.draw();
    assert_eq!(decoding(&e), 0);
}
