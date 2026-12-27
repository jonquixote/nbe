//! SPEC v0.4.46 row 44: a show loaded without some of its files, and a found
//! file in the place of each.
//!
//! The load and a resync name the assets the package is without
//! (`missingAssets`); a found file comes as any file put into the show does
//! (`rundown.items`' `media`), by the asset's own id, with the package's
//! scenes that show it. The control plane's half is
//! `packages/control-plane/src/missing-files.test.ts`.
//!
//! Pixels, through the real render loop, the dropped_media shape. GPU
//! required; no adapter fails loudly. The clip is a phone's (dropped_media.rs):
//! 74 pictures in the middle third of the View, red at its top left, and in
//! its middle a square whose luma is 30 + 80 t.

use nbe_engine::directive::{DirectiveError, DirectiveHandler};
use nbe_engine::media::{HEAD_FRAMES, WINDOW_FRAMES};
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{
    command, DirectiveFrame, DirectiveKind, EngineFrame, MediaReport, MediaState, PROTOCOL_VERSION,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

type Px = [u8; 3];
const GREEN: Px = [0, 255, 0];
const BLACK: Px = [0, 0, 0];
/// The clip's top left corner in the View, its colour, the clip's middle, and
/// the empty side beside it.
const TOP_LEFT: (f32, f32) = (0.37, 0.1);
const RED: Px = [255, 24, 0];
const MIDDLE: (f32, f32) = (0.5, 0.5);
const SIDE: (f32, f32) = (0.1, 0.5);

/// How many pictures the clip has at 30 fps.
const LENGTH: u64 = 74;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/media")
        .join(name)
}

fn shows(id: &str, kind: &str, asset: &str) -> Value {
    json!({ "id": id, "kind": kind, "z": 1, "assetId": asset })
}

/// A show whose files are not there, but for its slate. A scene has the name
/// of the picture it shows.
fn package() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([12, 200, 90, 255]))
        .save(dir.path().join("media/slate.png"))
        .unwrap();
    let green = json!({ "id": "fill", "kind": "graphic", "z": 0, "templateId": "t", "fields": { "color": "#00ff00" } });
    let item = |id: &str, scene: &str| json!({ "id": id, "kind": "sceneRef", "sceneRef": scene });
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
            { "id": "storm", "kind": "video", "source": "media/storm.mp4", "format": "h264" },
            { "id": "bg", "kind": "video", "source": "media/bg.mp4", "format": "h264" },
            { "id": "card", "kind": "image", "source": "media/card.png" },
            { "id": "horn", "kind": "audio", "source": "media/horn.wav" },
        ],
        "scenes": [
            { "id": "STORM", "elements": [shows("clip", "clip", "storm")] },
            { "id": "LOOP", "elements": [shows("loop", "videoLoop", "bg")] },
            { "id": "card", "elements": [green, shows("pic", "clip", "card")] },
        ],
        "overlays": [{ "id": "BUG", "elements": [shows("bug", "videoLoop", "bg")] }],
        "control": { "bindings": [] },
        "rundown": { "id": "R", "items": [
            item("storm-item", "STORM"), item("loop-item", "LOOP"), item("card-item", "card")
        ]}
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    dir
}

const MISSING: [&str; 4] = ["storm", "bg", "card", "horn"];

fn video(id: &str) -> Value {
    json!({ "id": id, "file": fixture("phone_sideways_720_vfr.mp4"), "kind": "video" })
}

/// A scene of the package, with its found file, as the control plane sends it.
fn scene(id: &str, elements: Value) -> Value {
    json!({ "id": id, "elements": elements })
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

    /// These were found, and these of the package's scenes show them.
    async fn find(&mut self, media: Vec<Value>, scenes: Vec<Value>) {
        self.send(
            command::RUNDOWN_ITEMS,
            json!({}),
            json!({ "added": [], "graphics": [], "media": media, "scenes": scenes }),
        )
        .await
        .unwrap();
        self.softly();
    }

    /// What a change brings in and takes out, and a file that is ready, comes
    /// and goes over 9 frames (v0.4.46 row 65): these tests ask for what is
    /// there then.
    fn softly(&mut self) {
        let now = self.state.master_frame().unwrap_or(0);
        self.frame = self.frame.max(now + 10);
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
            let newest = self.out.drain().into_iter().rev().find_map(|f| match f {
                EngineFrame::Media { media, .. } => Some(media),
                _ => None,
            });
            if let Some(r) = newest {
                if r.iter().all(|m| m.state != MediaState::Loading) {
                    self.softly();
                    return r;
                }
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the files were not prepared within 40 s");
    }

    /// Cut to `item` at the next frame drawn (dropped_media.rs).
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
            self.render
                .render_frame(self.frame, Some(Duration::from_secs(5)));
        }
    }

    async fn view<const N: usize>(&mut self, at: [(f32, f32); N]) -> [Px; N] {
        self.draw();
        let bytes = self.render.readback_view().await;
        at.map(|(x, y)| {
            let row = (y * VIEW_H as f32) as u32;
            let i = ((row * VIEW_W + (x * VIEW_W as f32) as u32) * 4) as usize;
            [bytes[i], bytes[i + 1], bytes[i + 2]]
        })
    }

    /// The moment of the clip the View shows, in seconds, read off its middle.
    async fn moment(&mut self) -> f64 {
        let [px] = self.view([MIDDLE]).await;
        (f64::from(px[1]) * 219.0 / 255.0 + 16.0 - 30.0) / 80.0
    }

    /// The loop plays from its beginning at the next frame, round and round.
    async fn goes_round(&mut self) {
        assert!(LENGTH > u64::from(HEAD_FRAMES + WINDOW_FRAMES) * 2);
        for n in (0..LENGTH + 40).map(|n| n % LENGTH) {
            self.has_read(n).await;
            let (t, got) = (n as f64 / 30.0, self.moment().await);
            // The file has no picture between 0.983 s and 1.167 s.
            let gap = if (0.99..1.16).contains(&t) { 0.17 } else { 0.0 };
            assert!(
                got > t - gap - 0.06 && got < t + 0.02,
                "picture {n}: {got:.3} s shown, {t:.3} s due"
            );
        }
    }

    fn sounds(&self) -> Vec<String> {
        let held = self.state.audio_assets.lock().unwrap();
        held.keys().cloned().collect()
    }

    fn faults(&self) -> usize {
        self.out
            .drain()
            .iter()
            .filter(|f| matches!(f, EngineFrame::ItemEvent { .. }))
            .count()
    }
}

/// The coding of the clip moves its flat colours a few levels.
fn near(a: Px, b: Px) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 6)
}

#[tokio::test]
async fn a_show_without_some_of_its_files_airs_the_rest_of_each_scene() {
    let mut e = Engine::new(json!({ "missingAssets": MISSING })).await;
    assert_eq!(e.faults(), 0, "nothing is wrong that was not known");
    assert_eq!(e.state.decode_failures_total.load(Ordering::SeqCst), 0);
    e.cut("card-item").await;
    assert_eq!(e.view([MIDDLE]).await, [GREEN]);
    // A file that is there again by now is not taken: the control plane still
    // has it as missing, and would refuse what the engine shows.
    std::fs::copy(
        fixture("phone_sideways_720_vfr.mp4"),
        e.dir.path().join("media/storm.mp4"),
    )
    .unwrap();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([9, 9, 200, 255]))
        .save(e.dir.path().join("media/card.png"))
        .unwrap();
    let path = e.dir.path().to_string_lossy().to_string();
    let load = json!({ "packagePath": path, "missingAssets": MISSING });
    e.send("show.load", json!({}), load).await.unwrap();
    e.cut("card-item").await;
    assert_eq!(e.view([MIDDLE]).await, [GREEN]);
    e.cut("storm-item").await;
    assert_eq!(e.view([MIDDLE]).await, [BLACK]);
    assert_eq!(e.sounds(), [""; 0]);
    // A file that nobody said is missing is a fault, as ever.
    let load = json!({ "packagePath": path, "missingAssets": ["storm", "card", "horn"] });
    e.send("show.load", json!({}), load).await.unwrap();
    assert_eq!(e.faults(), 1, "the item that shows it");
}

#[tokio::test]
async fn a_found_clip_has_the_missing_ones_place() {
    let mut e = Engine::new(json!({ "missingAssets": MISSING })).await;
    e.cut("storm-item").await;
    assert_eq!(e.view([TOP_LEFT]).await, [BLACK]);
    let there = scene("STORM", json!([shows("clip", "clip", "storm")]));
    e.find(vec![video("storm")], vec![there]).await;
    let ready = e.settled().await;
    assert_eq!(
        (ready[0].id.as_str(), ready[0].state),
        ("storm", MediaState::Ready)
    );
    e.cut("storm-item").await;
    let [corner, side] = e.view([TOP_LEFT, SIDE]).await;
    assert!(near(corner, RED), "{corner:?}");
    assert_eq!(side, BLACK, "whole, in the middle, and not stretched");
    let heard = |e: &Engine| {
        let map = e.state.item_audio.lock().unwrap();
        map.get("storm-item")
            .into_iter()
            .flatten()
            .map(|s| s.asset_id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        (heard(&e), e.sounds()),
        (vec!["storm".into()], vec!["storm".into()])
    );

    // Another in its place, of another kind: a picture.
    let card =
        json!({ "id": "storm", "file": e.dir.path().join("media/slate.png"), "kind": "image" });
    let there = scene("STORM", json!([shows("clip", "clip", "storm")]));
    e.find(vec![card], vec![there]).await;
    assert_eq!(e.settled().await[0].state, MediaState::Ready);
    let [middle] = e.view([MIDDLE]).await;
    assert!(near(middle, [12, 200, 90]), "{middle:?}");
    assert!(heard(&e).is_empty() && e.sounds().is_empty());

    // Taken back: the scene is without it again, and it can be found again.
    e.find(vec![], vec![]).await;
    assert_eq!(e.view([MIDDLE]).await, [BLACK]);
    assert!(e.render.resident_loops().is_empty());
    let there = scene("STORM", json!([shows("clip", "clip", "storm")]));
    e.find(vec![video("storm")], vec![there]).await;
    assert_eq!(e.settled().await[0].state, MediaState::Ready);
    e.cut("storm-item").await;
    let [corner] = e.view([TOP_LEFT]).await;
    assert!(near(corner, RED), "{corner:?}");
}

/// Its scene has the picture's own name, and stays the package's.
#[tokio::test]
async fn a_found_picture_makes_no_scene_and_takes_none() {
    let mut e = Engine::new(json!({ "missingAssets": MISSING })).await;
    let green = json!({ "id": "fill", "kind": "graphic", "z": 0, "templateId": "t", "fields": { "color": "#00ff00" } });
    let mut pic = shows("pic", "clip", "card");
    pic["transform"] = json!({ "x": 0.5, "y": 0.0, "w": 0.5, "h": 1.0 });
    let file = e.dir.path().join("media/slate.png");
    let card = json!({ "id": "card", "file": file, "kind": "image" });
    let there_again = scene("card", json!([green, pic]));
    e.find(vec![card.clone()], vec![there_again.clone()]).await;
    e.cut("card-item").await;
    assert_eq!(e.view([SIDE]).await, [GREEN], "the scene, ready or not");
    e.settled().await;
    // A square picture in the right half: 1080 lines would need 1080 across,
    // the half has 960, so it is 960 square in the middle of it.
    let at = [(0.75, 0.5), (0.52, 0.5), (0.75, 0.03), (0.25, 0.5)];
    let [middle, left, above, beside] = e.view(at).await;
    assert!(near(middle, [12, 200, 90]) && near(left, [12, 200, 90]));
    assert_eq!([above, beside], [GREEN, GREEN]);

    // Taken back on the air it goes softly, as whatever is taken out does,
    // and it is gone then (v0.4.46 row 65).
    while e.state.master_frame().unwrap() <= e.frame {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let before = e.state.master_frame().unwrap();
    e.find(vec![], vec![]).await;
    let there = std::mem::replace(&mut e.frame, before - 1);
    let mut blue = Vec::new();
    while e.frame < there {
        let [[_, _, b]] = e.view([(0.75, 0.5)]).await;
        blue.push(b);
    }
    assert!(blue.is_sorted_by(|a, b| a >= b), "{blue:?}");
    let steps: std::collections::BTreeSet<u8> = blue.iter().copied().collect();
    assert_eq!((blue[0], steps.len()), (90, 10), "nine frames: {blue:?}");
    assert_eq!(e.view([MIDDLE, (0.75, 0.5)]).await, [GREEN, GREEN]);
    // The same file again is there as it was: nothing of it is to be prepared.
    e.find(vec![card.clone()], vec![there_again]).await;
    let [middle] = e.view([(0.75, 0.5)]).await;
    assert!(near(middle, [12, 200, 90]), "{middle:?}");
}

#[tokio::test]
async fn a_found_loop_goes_round() {
    let mut e = Engine::new(json!({ "missingAssets": MISSING })).await;
    let there = scene("LOOP", json!([shows("loop", "videoLoop", "bg")]));
    e.find(vec![video("bg")], vec![there]).await;
    e.settled().await;
    e.cut("loop-item").await;
    e.goes_round().await;
}

/// An overlay's elements are the package's own: nothing is sent of them.
#[tokio::test]
async fn a_found_loop_goes_round_in_an_overlay() {
    let mut e = Engine::new(json!({ "missingAssets": MISSING })).await;
    e.find(vec![video("bg")], vec![]).await;
    e.settled().await;
    e.send("overlay.show", json!({ "overlayId": "BUG" }), json!({}))
        .await
        .unwrap();
    let next = e.frame + 1;
    for overlay in e.state.overlays.lock().unwrap().values_mut() {
        overlay.anim_start = next;
    }
    e.goes_round().await;
}

#[tokio::test]
async fn a_found_sound_can_be_played_and_a_silent_file_is_none() {
    let mut e = Engine::new(json!({ "missingAssets": MISSING })).await;
    let sound = |name: &str| json!({ "id": "horn", "file": fixture(name), "kind": "audio" });
    e.find(vec![sound("cadence_12.mp4")], vec![]).await;
    let silent = e.settled().await;
    assert_eq!(silent[0].state, MediaState::Failed);
    assert_eq!(
        silent[0].reason.as_deref(),
        Some("There is no sound in this file.")
    );
    e.find(vec![sound("tone_44k1.wav")], vec![]).await;
    let ready = e.settled().await;
    assert_eq!(
        (ready[0].state, ready[0].has_audio),
        (MediaState::Ready, true)
    );
    assert_eq!(e.sounds(), ["horn"]);
    e.find(vec![], vec![]).await;
    assert_eq!(e.sounds(), [""; 0]);
}

#[tokio::test]
async fn an_engine_that_comes_back_is_told_again() {
    let mut e = Engine::new(json!({ "missingAssets": MISSING })).await;
    let there = scene("STORM", json!([shows("clip", "clip", "storm")]));
    let snapshot = |e: &Engine, version: u64| {
        json!({
            "showState": "RUNNING",
            "packagePath": e.dir.path().to_string_lossy(),
            "packageLoadStateVersion": version,
            "viewItem": "storm-item",
            "viewItemStartFrame": e.frame + 1,
            "missingAssets": MISSING,
            "addedItems": [],
            "addedMedia": [video("storm")],
            "changedScenes": [there],
        })
    };
    let again = snapshot(&e, 77);
    e.send(command::RESYNC, json!({}), again).await.unwrap();
    let ready = e.settled().await;
    assert_eq!(
        (ready[0].id.as_str(), ready[0].state),
        ("storm", MediaState::Ready)
    );
    let [corner] = e.view([TOP_LEFT]).await;
    assert!(near(corner, RED), "{corner:?}");
    assert_eq!(e.state.decode_failures_total.load(Ordering::SeqCst), 0);
}
