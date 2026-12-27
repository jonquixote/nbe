//! SPEC v0.4.46 row 51: the show is a camera in other programs. The View is
//! given to that camera as it is on the air, and nothing that camera does, or
//! does not do, costs the show a frame. The control plane's half is
//! `packages/control-plane/src/webcam-set.test.ts`.
//!
//! The real render loop, the real tick and real shared pictures; the camera
//! is one of these tests. This Mac's own is never opened here.

use nbe_decode::webcam::WebcamError;
use nbe_decode::zerocopy::{SharedSurface, SurfacePool};
use nbe_engine::directive::DirectiveHandler;
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_engine::tick::run_tick;
use nbe_engine::webcam::Camera;
use nbe_protocol::{
    DirectiveFrame, DirectiveKind, EngineFrame, WebcamReport, WebcamState as Is, PROTOCOL_VERSION,
};
use serde_json::{json, Value};
use std::any::Any;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the test's camera does, and what it has had.
#[derive(Default)]
struct Seen {
    /// This Mac has no such camera.
    away: AtomicBool,
    /// It keeps every picture and gives none back.
    keeps: AtomicBool,
    opened: AtomicUsize,
    closed: AtomicUsize,
    had: AtomicUsize,
    last: Mutex<Option<wgpu::Texture>>,
}

thread_local! {
    /// What the camera keeps, on the one thread that has it.
    static KEPT: RefCell<Vec<Box<dyn Any>>> = const { RefCell::new(Vec::new()) };
}

struct TestCamera(Arc<Seen>);

impl Camera for TestCamera {
    fn show(&mut self, picture: &SharedSurface, rate: u32) -> Result<bool, WebcamError> {
        assert_eq!(rate, 30);
        if self.0.keeps.load(SeqCst) {
            let kept = Box::new(picture.pixel_buffer().clone());
            KEPT.with(|k| k.borrow_mut().push(kept));
        }
        *self.0.last.lock().unwrap() = Some(picture.texture().clone());
        self.0.had.fetch_add(1, SeqCst);
        Ok(true)
    }
}

impl Drop for TestCamera {
    fn drop(&mut self) {
        KEPT.with(|k| k.borrow_mut().clear());
        self.0.closed.fetch_add(1, SeqCst);
    }
}

struct Desk {
    state: Arc<EngineState>,
    out: Arc<OutgoingQueue>,
    handler: DirectiveHandler,
    render: RenderLoop,
    seen: Arc<Seen>,
    frame: u64,
    version: u64,
    dir: tempfile::TempDir,
}

/// Four corners of four colours: nothing else looks like it, upside down or
/// with red and blue changed.
fn package() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    let corners = image::RgbaImage::from_fn(192, 108, |x, y| match (x < 96, y < 54) {
        (true, true) => image::Rgba([220, 30, 40, 255]),
        (false, true) => image::Rgba([20, 160, 60, 255]),
        (true, false) => image::Rgba([30, 50, 200, 255]),
        (false, false) => image::Rgba([230, 200, 90, 255]),
    });
    corners.save(dir.path().join("media/slate.png")).unwrap();
    let manifest = json!({
        "manifestVersion": "0.4",
        "network": { "id": "nbe", "name": "T" },
        "show": {
            "id": "s", "title": "T", "fallbackAssetId": "slate",
            "video": { "width": 1920, "height": 1080, "frameRate": 30, "colorSpace": "rec709" },
            "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16, "truePeakDbtp": -1.5 }
        },
        "assets": [{ "id": "slate", "kind": "image", "source": "media/slate.png" }],
        "scenes": [{ "id": "FOUR", "elements": [{ "id": "all", "kind": "clip", "assetId": "slate", "z": 0 }] }],
        "control": { "bindings": [] },
        "rundown": { "id": "R", "items": [{ "id": "A1", "kind": "sceneRef", "sceneRef": "FOUR" }] }
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    dir
}

impl Desk {
    /// An engine that draws; `None`, said aloud, where pictures cannot be
    /// shared.
    async fn new() -> Option<Self> {
        let state = Arc::new(EngineState::new(30));
        let render = RenderLoop::new(state.clone())
            .await
            .expect("wgpu adapter unavailable; tests must FAIL loudly, not skip");
        let device = state.render_device().expect("a device");
        if !nbe_decode::zerocopy::is_available(&device, VIEW_W, VIEW_H) {
            eprintln!("SKIP: no zero-copy chain on this machine");
            return None;
        }
        let seen = Arc::new(Seen::default());
        let of = seen.clone();
        *state.webcam_open.lock().unwrap() = Arc::new(move || {
            if of.away.load(SeqCst) {
                return Err(WebcamError::Missing);
            }
            of.opened.fetch_add(1, SeqCst);
            Ok(Box::new(TestCamera(of.clone())) as Box<dyn Camera>)
        });
        let out = Arc::new(OutgoingQueue::default());
        let mut desk = Self {
            handler: DirectiveHandler::new(state.clone(), out.clone()),
            state,
            out,
            render,
            seen,
            frame: 0,
            version: 0,
            dir: package(),
        };
        let load = json!({ "packagePath": desk.dir.path() });
        desk.send("show.load", load).await.unwrap();
        *desk.state.view_item.lock().unwrap() = Some("A1".into());
        // A load says how the devices stand.
        assert_eq!(states(&desk.told()), [Is::Off]);
        Some(desk)
    }

    async fn send(&mut self, command: &str, payload: Value) -> Result<(), String> {
        self.version += 1;
        let d = DirectiveFrame {
            v: PROTOCOL_VERSION.into(),
            kind: DirectiveKind::Directive,
            seq: self.version,
            state_version: self.version,
            command: command.into(),
            target: json!({}),
            payload,
        };
        self.handler.apply(&d).await.map_err(|e| format!("{e}"))
    }

    async fn turn(&mut self, on: bool) {
        self.send("webcam.set", json!({ "on": on })).await.unwrap();
    }

    async fn tick(&mut self) {
        run_tick(&mut self.render, &self.state, self.frame, None).await;
        self.frame += 1;
    }

    /// Everything the control plane was told of the camera since last asked.
    fn told(&self) -> Vec<WebcamReport> {
        let frames = self.out.drain().into_iter();
        let mut told: Vec<_> = frames
            .filter_map(|f| match f {
                EngineFrame::Devices { webcam, .. } => Some(webcam),
                _ => None,
            })
            .collect();
        told.dedup();
        told
    }

    /// Draw the show until the control plane is told `state`; all it was told.
    async fn until(&mut self, state: Is) -> Vec<WebcamReport> {
        let by = Instant::now() + Duration::from_secs(20);
        let mut told = Vec::new();
        loop {
            told.extend(self.told());
            if told.last().is_some_and(|r| r.state == state) {
                return told;
            }
            assert!(Instant::now() < by, "never {state:?}: {told:?}");
            self.tick().await;
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// One frame that the camera has had, and its texture.
    async fn one_seen(&mut self) -> wgpu::Texture {
        let by = Instant::now() + Duration::from_secs(20);
        loop {
            let before = self.seen.had.load(SeqCst);
            self.tick().await;
            // The render loop's poll at the start of a frame is what tells the
            // camera's thread that a picture is drawn: here nothing draws
            // while it is looked at, so its own look does (`DrawDone::wait`).
            let soon = Instant::now() + Duration::from_secs(3);
            while Instant::now() < soon {
                if self.seen.had.load(SeqCst) > before {
                    return self.seen.last.lock().unwrap().clone().unwrap();
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            assert!(Instant::now() < by, "the camera has no picture");
        }
    }
}

fn states(told: &[WebcamReport]) -> Vec<Is> {
    told.iter().map(|r| r.state).collect()
}

/// `readback` has the bytes as they lie: the camera's picture is blue first.
fn rgba(mut px: Vec<u8>) -> Vec<u8> {
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    px
}

#[tokio::test]
async fn the_camera_has_the_show_as_it_is_on_the_air() {
    let Some(mut desk) = Desk::new().await else {
        return;
    };
    desk.tick().await;
    assert_eq!(
        desk.seen.opened.load(SeqCst),
        0,
        "off until it is turned on"
    );
    desk.turn(true).await;
    assert_eq!(states(&desk.until(Is::On).await), [Is::Opening, Is::On]);

    let seen = desk.one_seen().await;
    let given = rgba(desk.render.gpu.try_readback_rgba(&seen).await.unwrap());
    let view = desk.render.readback_view().await;
    let at = |px: &[u8], x: u32, y: u32| {
        let i = ((y * VIEW_W + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    assert_eq!(at(&view, 100, 100), [220, 30, 40, 255], "the show itself");
    assert_eq!(at(&view, VIEW_W - 100, VIEW_H - 100), [230, 200, 90, 255]);
    assert!(given == view, "to the pixel");

    // Whatever format the View is drawn in: a recording and a stream have it
    // drawn into a picture of their own, blue first.
    let device = desk.state.render_device().unwrap();
    let pool = SurfacePool::new(&device, VIEW_W, VIEW_H, 1).unwrap();
    let own = pool.acquire();
    desk.render.set_view_surface(own.clone()).unwrap();
    let seen = desk.one_seen().await;
    let given = rgba(desk.render.gpu.try_readback_rgba(&seen).await.unwrap());
    assert!(given == view, "and from there");
    let drawn = own.unwrap();
    let drawn = desk.render.gpu.try_readback_rgba(drawn.texture());
    assert!(
        rgba(drawn.await.unwrap()) == view,
        "the show was drawn there"
    );
    desk.render.set_view_surface(None).unwrap();

    desk.turn(false).await;
    assert_eq!(states(&desk.told()), [Is::Off]);
    let had = desk.seen.had.load(SeqCst);
    let by = Instant::now() + Duration::from_secs(10);
    while desk.seen.closed.load(SeqCst) == 0 {
        assert!(Instant::now() < by, "the camera is let go of");
        std::thread::sleep(Duration::from_millis(5));
    }
    desk.tick().await;
    assert!(desk.seen.had.load(SeqCst) <= had + 2, "what was on its way");
    assert_eq!(states(&desk.told()), [], "and nothing more is said of it");
}

#[tokio::test]
async fn a_camera_that_is_not_there_is_waited_for() {
    let Some(mut desk) = Desk::new().await else {
        return;
    };
    desk.seen.away.store(true, SeqCst);
    desk.turn(true).await;
    let told = desk.until(Is::Missing).await;
    assert_eq!(states(&told), [Is::Opening, Is::Missing]);
    desk.seen.away.store(false, SeqCst);
    assert_eq!(states(&desk.until(Is::On).await), [Is::On]);
}

#[tokio::test]
async fn a_camera_that_stands_still_costs_the_show_nothing_and_is_taken_up_again() {
    let Some(mut desk) = Desk::new().await else {
        return;
    };
    desk.seen.keeps.store(true, SeqCst);
    desk.turn(true).await;
    let told = desk.until(Is::Failed).await;
    assert_eq!(states(&told), [Is::Opening, Is::On, Is::Failed]);
    let why = told.last().unwrap().reason.clone().unwrap_or_default();
    assert!(why.contains("stopped taking the picture"), "{why}");
    let had = desk.seen.had.load(SeqCst);
    assert!(
        had <= 5,
        "it had every picture there is, and no more: {had}"
    );
    // The show went on being drawn all the while.
    let view = desk.render.readback_view().await;
    assert_eq!(view[..4], [220, 30, 40, 255]);

    desk.seen.keeps.store(false, SeqCst);
    assert_eq!(states(&desk.until(Is::On).await), [Is::On]);
    assert_eq!(desk.seen.opened.load(SeqCst), 2, "opened anew");
}

#[tokio::test]
async fn it_is_this_macs_and_not_the_shows() {
    let Some(mut desk) = Desk::new().await else {
        return;
    };
    // An engine that was restarted is told that it was on.
    let snapshot = |on: bool| json!({ "loadedPackagePath": null, "webcam": on });
    desk.send("show.resync", snapshot(true)).await.unwrap();
    desk.until(Is::On).await;
    // Told once more, and with another show, it goes on as it is.
    desk.send("show.resync", snapshot(true)).await.unwrap();
    let load = json!({ "packagePath": desk.dir.path() });
    desk.send("show.load", load).await.unwrap();
    desk.send("show.unload", json!({})).await.unwrap();
    desk.one_seen().await;
    let counts = |s: &Seen| (s.opened.load(SeqCst), s.closed.load(SeqCst));
    assert_eq!(counts(&desk.seen), (1, 0));
    desk.told();
    desk.send("show.resync", snapshot(false)).await.unwrap();
    assert_eq!(states(&desk.told()).last(), Some(&Is::Off));
}

#[tokio::test]
async fn an_engine_that_draws_nothing_refuses_and_says_why() {
    let state = Arc::new(EngineState::new(30));
    let out = Arc::new(OutgoingQueue::default());
    let handler = DirectiveHandler::new(state.clone(), out);
    let set = |payload: Value| DirectiveFrame {
        v: PROTOCOL_VERSION.into(),
        kind: DirectiveKind::Directive,
        seq: 1,
        state_version: 1,
        command: "webcam.set".into(),
        target: json!({}),
        payload,
    };
    let refused = handler.apply(&set(json!({ "on": true }))).await;
    let refused = refused.unwrap_err().to_string();
    assert!(refused.contains("not being drawn yet"), "{refused}");
    assert!(state.webcam.lock().unwrap().is_none());
    let refused = handler.apply(&set(json!({}))).await.unwrap_err();
    assert!(refused.to_string().contains("E_BAD_PAYLOAD"), "{refused}");
}

/// Two counts say whether this program still has a picture. Whether another
/// one does, only the surface knows.
#[tokio::test]
async fn a_picture_another_program_still_shows_is_not_drawn_into() {
    let state = Arc::new(EngineState::new(30));
    let _render = RenderLoop::new(state.clone()).await.expect("an adapter");
    let device = state.render_device().unwrap();
    let Ok(pool) = SurfacePool::new(&device, 64, 64, 1) else {
        eprintln!("SKIP: no zero-copy chain on this machine");
        return;
    };
    let id = pool.surface_ids()[0];
    let shown = nbe_decode::surface::SharedPicture::open(id).expect("the surface");
    // In use for as long as it is read (`IOSurfaceIncrementUseCount`), as by
    // a program that shows it.
    let while_shown =
        shown.read(|_, _| (pool.acquire().is_some(), pool.acquire_unshown().is_some()));
    assert_eq!(while_shown, Some((true, false)));
    assert!(pool.acquire_unshown().is_some(), "and after");
}
