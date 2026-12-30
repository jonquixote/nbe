//! SPEC v0.4.46 row 39: the operator chooses which camera and which microphone
//! the show has, on the board and while it is on the air. What is on goes on
//! until the chosen one is there, and for good when that one does not start.
//! The control plane's half is `packages/control-plane/src/input-set.test.ts`;
//! which device an input has is decided in `devices.rs`, with its own tests.
//!
//! The directive handler, the frame mailboxes and the audio graph: no render
//! loop and no GPU. Every device is a test one, and nothing here looks for the
//! ones of this Mac.

use nbe_engine::audio::{AudioGraph, CHANNELS, SAMPLE_RATE};
use nbe_engine::audio_control::apply;
use nbe_engine::devices::Connected;
use nbe_engine::directive::DirectiveHandler;
use nbe_engine::live::FrameMailbox;
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{
    DirectiveFrame, DirectiveKind, EngineFrame, InputDevice, InputState, PROTOCOL_VERSION,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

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
        "scenes": [{ "id": "CAM", "elements": [
            { "id": "own", "kind": "camera", "cameraId": "main", "z": 0 }
        ]}],
        "control": { "bindings": [] },
        "rundown": { "id": "R", "items": [{ "id": "CAM", "kind": "sceneRef", "sceneRef": "CAM" }] }
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    dir
}

/// One show at a time: the environment and the running microphones are the
/// process's.
static TURN: Mutex<()> = Mutex::new(());

struct Desk {
    state: Arc<EngineState>,
    out: Arc<OutgoingQueue>,
    handler: DirectiveHandler,
    rt: tokio::runtime::Runtime,
    graph: AudioGraph,
    sample: i64,
    version: u64,
    dir: tempfile::TempDir,
    _turn: MutexGuard<'static, ()>,
}

const CAM: &str = "camera:main";
const MIC: &str = "mic";

impl Desk {
    /// An engine started with this microphone, or with none, and the test
    /// camera.
    fn started(mic: Option<&str>) -> Self {
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("NBE_CAMERAS", "main=synthetic");
        match mic {
            Some(device) => std::env::set_var("NBE_MICS", format!("main={device}")),
            None => std::env::remove_var("NBE_MICS"),
        }
        let state = Arc::new(EngineState::new(30));
        let out = Arc::new(OutgoingQueue::default());
        Self {
            handler: DirectiveHandler::new(state.clone(), out.clone()),
            state,
            out,
            rt: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap(),
            graph: AudioGraph::new(30),
            sample: 0,
            version: 0,
            dir: package(),
            _turn: turn,
        }
    }

    /// And with its show loaded; `inputs` is what the operator set before.
    fn with_show(mic: Option<&str>, inputs: Option<Value>) -> Self {
        let mut desk = Self::started(mic);
        let mut load = json!({ "packagePath": desk.dir.path() });
        if let Some(inputs) = inputs {
            load["inputs"] = inputs;
        }
        desk.send("show.load", load).unwrap();
        desk
    }

    fn send(&mut self, command: &str, payload: Value) -> Result<(), String> {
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
        self.rt
            .block_on(self.handler.apply(&d))
            .map_err(|e| format!("{e}"))
    }

    fn choose(&mut self, input: &str, device: &str) -> Result<(), String> {
        self.send("input.set", json!({ "input": input, "device": device }))
    }

    /// The last list of devices the control plane was sent.
    fn told(&self) -> Told {
        let frames = self.out.drain();
        let last = frames.into_iter().rev().find_map(|f| match f {
            EngineFrame::Devices {
                cameras, inputs, ..
            } => Some(Told { cameras, inputs }),
            _ => None,
        });
        last.expect("the control plane was told")
    }

    /// Wait until `input` is `state`, and what the control plane was told then:
    /// its device and why.
    fn until(&self, input: &str, state: InputState) -> (Option<String>, Option<String>) {
        let by = Instant::now() + Duration::from_secs(10);
        let mut last = None;
        loop {
            for f in self.out.drain() {
                if let EngineFrame::Devices { inputs, .. } = f {
                    last = inputs.into_iter().find(|i| i.input == input);
                }
            }
            if let Some(l) = last.as_ref().filter(|l| l.state == state) {
                return (l.device.clone(), l.reason.clone());
            }
            assert!(Instant::now() < by, "{input} is not {state:?}: {last:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Wait until `input` runs on `device`: it is still on, with the one
    /// before, for a moment after another was chosen.
    fn until_it_has(&self, input: &str, device: &str) {
        let by = Instant::now() + Duration::from_secs(10);
        loop {
            let (has, _) = self.until(input, InputState::On);
            if has.as_deref() == Some(device) {
                return;
            }
            assert!(Instant::now() < by, "{input} still has {has:?}");
        }
    }

    /// `ms` of the show, in blocks of 2 ms and in real time.
    fn hear(&mut self, ms: usize) -> Vec<f32> {
        const BLOCK: usize = SAMPLE_RATE as usize / 500;
        let mut heard = Vec::new();
        let mut began = Instant::now();
        for n in 0..ms / 2 {
            let due = began + Duration::from_millis(2 * n as u64);
            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
            // What a machine that stood still took is not caught up, faster
            // than the microphone gives its samples.
            let late = due.elapsed();
            if late > Duration::from_millis(10) {
                began += late;
            }
            let asked = std::mem::take(&mut *self.state.audio_commands.lock().unwrap());
            let library = self.state.audio_assets.lock().unwrap().clone();
            apply(&mut self.graph, asked, &library);
            let mut out = vec![0.0; BLOCK * CHANNELS];
            self.graph.render_at(&mut out, self.sample);
            heard.extend_from_slice(&out);
            self.sample += BLOCK as i64;
        }
        heard
    }

    /// The tones in a third of a second, once a change is through.
    fn tones(&mut self) -> (f32, f32) {
        self.hear(150);
        let heard = self.hear(300);
        (tone_at(&heard, 440.0), tone_at(&heard, 880.0))
    }

    fn camera(&self) -> Arc<FrameMailbox> {
        self.state.live.mailbox(CAM).expect("the camera's place")
    }
}

struct Told {
    cameras: Vec<InputDevice>,
    inputs: Vec<nbe_protocol::InputReport>,
}

/// The level of the tone `hz` in `buf`, in dBFS, whatever holes the test
/// microphone has on a busy machine: as in `own_mic.rs`, which says why.
fn tone_at(buf: &[f32], hz: f64) -> f32 {
    let part = (SAMPLE_RATE as usize / 40 * CHANNELS).min(buf.len());
    let mut parts: Vec<f64> = buf
        .chunks_exact(part)
        .map(|p| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, frame) in p.as_chunks::<CHANNELS>().0.iter().enumerate() {
                let w = 2.0 * std::f64::consts::PI * hz * i as f64 / SAMPLE_RATE as f64;
                re += f64::from(frame[0]) * w.cos();
                im -= f64::from(frame[0]) * w.sin();
            }
            (re * re + im * im) * (2.0 * CHANNELS as f64 / part as f64).powi(2)
        })
        .collect();
    parts.sort_by(f64::total_cmp);
    let power = match parts.last() {
        Some(loudest) if *loudest < SMEARED => parts[parts.len() / 2],
        _ => parts.iter().sum::<f64>() / parts.len() as f64,
    };
    (10.0 * power.max(1e-18).log10()) as f32
}

/// The most that a hole in another tone of -20 dBFS puts at this one's pitch,
/// in a fortieth of a second: -44 dBFS (computed for every place, length and
/// phase of a hole, for 440, 880 and 1000 Hz). -40, as a power.
const SMEARED: f64 = 1e-4;

/// The test microphones are at -20 dBFS; a busy machine has room.
fn heard(level: f32) -> bool {
    (-24.0..-17.0).contains(&level)
}
const SILENT: f32 = -60.0;

/// The number a test camera wrote into its picture: its own count, from 1 when
/// it was opened.
fn count_in(frame: &nbe_engine::live::LiveFrame) -> u64 {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let block = (nbe_engine::live::CODE_BLOCK * w as f32) as usize;
    let x0 = (nbe_engine::live::CODE_X0 * w as f32) as usize;
    let y0 = (nbe_engine::live::CODE_Y0 * h as f32) as usize;
    let white = |bit: usize| {
        let at = ((y0 + block / 2) * w + x0 + bit * block + block / 2) * 4;
        let read = |bytes: &[u8], _| bytes[at] > 128;
        frame.pixels.read(frame.width, frame.height, read).unwrap()
    };
    (0..16).fold(0, |n, bit| (n << 1) | u64::from(white(bit)))
}

#[test]
fn another_microphone_is_heard_when_it_is_chosen() {
    let mut desk = Desk::with_show(Some("synthetic:440"), None);
    let (first, second) = desk.tones();
    assert!(heard(first) && second < SILENT, "{first:.1} {second:.1}");

    desk.choose(MIC, "synthetic:880").unwrap();
    // The voice goes on: no tenth of a second without one of the two.
    let over = desk.hear(900);
    for (n, part) in over.chunks(over.len() / 9).enumerate() {
        let level = tone_at(part, 440.0).max(tone_at(part, 880.0));
        assert!(level > -30.0, "{n}00 ms after: {level:.1} dBFS");
    }
    let (first, second) = desk.tones();
    assert!(heard(second) && first < SILENT, "{first:.1} {second:.1}");
    let (device, _) = desk.until(MIC, InputState::On);
    assert_eq!(device.as_deref(), Some("synthetic:880"));
}

#[test]
fn a_show_can_be_given_a_microphone_and_have_none() {
    let mut desk = Desk::with_show(None, None);
    assert_eq!(desk.until(MIC, InputState::Off).0, None);
    assert!(desk.tones().0 < SILENT);

    desk.choose(MIC, "synthetic:440").unwrap();
    desk.until(MIC, InputState::On);
    let level = desk.tones().0;
    assert!(heard(level), "{level:.1} dBFS");

    desk.choose(MIC, "none").unwrap();
    desk.until(MIC, InputState::Off);
    assert!(desk.tones().0 < SILENT);
    assert!(desk.state.live.show_mic().is_none(), "it is let go of");
}

#[test]
fn a_microphone_that_does_not_start_does_not_take_the_voice() {
    let mut desk = Desk::with_show(Some("synthetic:440"), None);
    desk.choose(MIC, "synthetic:broken").unwrap();
    let (device, why) = desk.until(MIC, InputState::Failed);
    assert_eq!(device.as_deref(), Some("synthetic:broken"));
    assert!(why.unwrap().contains("broken"));
    let level = desk.tones().0;
    assert!(heard(level), "{level:.1} dBFS");
}

#[test]
fn a_cameras_picture_goes_on_until_the_chosen_one_has_its_own() {
    let mut desk = Desk::with_show(None, None);
    desk.until(CAM, InputState::On);
    let camera = desk.camera();
    let next = || camera.take(Duration::from_secs(2)).expect("a picture");
    // Far enough on that the second camera's own count is told apart.
    let mut last = next();
    while count_in(&last) < 40 {
        last = next();
    }

    let asked = Instant::now();
    desk.choose(CAM, "synthetic:700").unwrap();
    assert!(
        asked.elapsed() < Duration::from_millis(300),
        "nobody waits for it: {:?}",
        asked.elapsed()
    );
    let (mut old_ones, mut longest, mut at) = (0, Duration::ZERO, Instant::now());
    loop {
        let frame = next();
        longest = longest.max(at.elapsed());
        at = Instant::now();
        assert!(frame.seq > last.seq, "{} after {}", frame.seq, last.seq);
        let taken_over = count_in(&frame) < count_in(&last);
        last = frame;
        if taken_over {
            break;
        }
        old_ones += 1;
    }
    // 700 ms of opening at 30 a second.
    assert!(old_ones >= 15, "{old_ones} of the first camera's");
    assert!(longest < Duration::from_millis(400), "{longest:?} without");
    for _ in 0..5 {
        let frame = next();
        assert!(frame.seq > last.seq && count_in(&frame) > count_in(&last));
        last = frame;
    }
    assert!(Arc::ptr_eq(&camera, &desk.camera()));
    let (device, _) = desk.until(CAM, InputState::On);
    assert_eq!(device.as_deref(), Some("synthetic:700"));
}

/// Two choices in quick succession: the last one counts, however long the
/// first takes to open.
#[test]
fn the_last_one_chosen_is_the_one_it_has() {
    let mut desk = Desk::with_show(None, None);
    desk.until(CAM, InputState::On);
    desk.choose(CAM, "synthetic:900").unwrap();
    let (opening, _) = desk.until(CAM, InputState::Opening);
    assert_eq!(opening.as_deref(), Some("synthetic:900"));
    desk.choose(CAM, "synthetic:100").unwrap();
    let (device, _) = desk.until(CAM, InputState::On);
    assert_eq!(device.as_deref(), Some("synthetic:100"));
    std::thread::sleep(Duration::from_millis(1_300));
    // Its own count goes on; the late one was let go of.
    let camera = desk.camera();
    let mut last = camera.take(Duration::from_secs(2)).unwrap();
    for _ in 0..5 {
        let frame = camera.take(Duration::from_secs(2)).unwrap();
        assert!(count_in(&frame) > count_in(&last));
        last = frame;
    }
    assert!(count_in(&last) > 25, "{}", count_in(&last));
}

/// And the other way round: the first is there long before the last one, and
/// is never seen.
#[test]
fn one_that_was_not_chosen_last_is_not_shown_when_it_is_there_first() {
    let mut desk = Desk::with_show(None, None);
    desk.until(CAM, InputState::On);
    let camera = desk.camera();
    let next = || count_in(&camera.take(Duration::from_secs(2)).expect("a picture"));
    while next() < 10 {}
    desk.choose(CAM, "synthetic:200").unwrap();
    let (opening, _) = desk.until(CAM, InputState::Opening);
    assert_eq!(opening.as_deref(), Some("synthetic:200"));
    desk.choose(CAM, "synthetic:1200").unwrap();
    // Each camera counts its own pictures from 1.
    let (mut last, asked, mut came) = (next(), Instant::now(), Vec::new());
    while asked.elapsed() < Duration::from_millis(3_000) {
        let count = next();
        if count < last {
            came.push(asked.elapsed());
        }
        last = count;
    }
    assert!(
        came.len() == 1 && came[0] > Duration::from_secs(1),
        "{came:?}"
    );
    let (device, _) = desk.until(CAM, InputState::On);
    assert_eq!(device.as_deref(), Some("synthetic:1200"));
}

/// A camera that opens and gives no picture, as one does that macOS does not
/// allow: the one before goes on, and the operator is told why.
#[test]
fn a_camera_that_gives_no_picture_is_not_taken() {
    let mut desk = Desk::with_show(None, None);
    desk.until(CAM, InputState::On);
    let camera = desk.camera();
    // Longer than a camera is waited for (`CAMERA_START`, 5 s).
    std::env::set_var("NBE_SYNTHETIC_CAMERA_STALL", "0:6000");
    desk.choose(CAM, "synthetic:1").unwrap();
    let (mut last, asked) = (0, Instant::now());
    while asked.elapsed() < Duration::from_secs(4) {
        let frame = camera.take(Duration::from_secs(2)).expect("a picture");
        assert!(count_in(&frame) > last, "the first camera's own count");
        last = count_in(&frame);
    }
    let (device, why) = desk.until(CAM, InputState::Failed);
    std::env::remove_var("NBE_SYNTHETIC_CAMERA_STALL");
    assert_eq!(device.as_deref(), Some("synthetic:1"));
    assert!(why.is_some_and(|w| w.contains("no picture")));
    camera.take(Duration::ZERO);
    let frame = camera.take(Duration::from_secs(2)).expect("a picture");
    assert!(count_in(&frame) > last);
}

#[test]
fn a_camera_that_does_not_start_leaves_the_picture_there_is() {
    let mut desk = Desk::with_show(None, None);
    desk.until(CAM, InputState::On);
    desk.choose(CAM, "synthetic:broken").unwrap();
    let (device, why) = desk.until(CAM, InputState::Failed);
    assert_eq!(device.as_deref(), Some("synthetic:broken"));
    assert!(why.is_some());
    desk.camera().take(Duration::ZERO);
    assert!(desk.camera().take(Duration::from_secs(2)).is_some());
}

#[test]
fn a_restarted_engine_and_a_new_show_have_what_was_chosen() {
    let chosen = json!({
        MIC: { "device": "synthetic:880" },
        CAM: { "device": "synthetic:1", "mirror": true }
    });
    let mut desk = Desk::with_show(Some("synthetic:440"), Some(chosen.clone()));
    assert!(heard(desk.tones().1), "with the show");
    desk.send(
        "input.set",
        json!({ "input": CAM, "device": "synthetic:2" }),
    )
    .unwrap();
    desk.until_it_has(CAM, "synthetic:2");
    drop(desk);

    let mut desk = Desk::started(Some("synthetic:440"));
    let snapshot = json!({
        "showState": "RUNNING",
        "masterFrame": 0,
        "packagePath": desk.dir.path(),
        "packageLoadStateVersion": 1,
        "viewItem": "CAM",
        "viewItemStartFrame": 0,
        "previewItem": null,
        "itemStates": { "CAM": "PLAYING" },
        "visibleOverlays": [],
        "elementPatches": {},
        "inputs": chosen,
        "fallbackActive": false,
    });
    desk.send("show.resync", snapshot).unwrap();
    desk.until_it_has(CAM, "synthetic:1");
    let (first, second) = desk.tones();
    assert!(heard(second) && first < SILENT, "{first:.1} {second:.1}");
}

#[test]
fn what_is_connected_is_told_and_what_is_not_is_refused() {
    let mut desk = Desk::with_show(Some("synthetic:440"), None);
    let webcam = InputDevice {
        id: "webcam-1".into(),
        name: "A webcam".into(),
    };
    let there = Connected {
        cameras: vec![webcam.clone()],
        default_camera: Some(webcam.id.clone()),
        ..Connected::default()
    };
    desk.handler.on_connected(there.clone());
    let told = desk.told();
    assert_eq!(told.cameras, [webcam]);
    let of = |input: &str| {
        let line = told.inputs.iter().find(|i| i.input == input).unwrap();
        (line.device.as_deref(), line.state)
    };
    assert_eq!(of(CAM), (Some("synthetic"), InputState::On));
    assert_eq!(of(MIC), (Some("synthetic:440"), InputState::On));
    desk.handler.on_connected(there);
    assert!(desk.out.drain().is_empty(), "the same again is no news");

    let refused = desk.choose(CAM, "webcam-2").unwrap_err();
    assert!(refused.contains("E_NOT_FOUND"), "{refused}");
    assert!(desk.choose(CAM, "synthetic").is_ok());
    for bad in [json!({}), json!({ "input": CAM, "device": 7 })] {
        let refused = desk.send("input.set", bad).unwrap_err();
        assert!(refused.contains("E_BAD_PAYLOAD"), "{refused}");
    }
}

/// A camera without a device is lost at once: the slate does not wait for a
/// picture that nobody is going to send.
#[test]
fn a_camera_with_no_device_is_not_waited_for() {
    let mut desk = Desk::with_show(None, None);
    desk.until(CAM, InputState::On);
    desk.choose(CAM, "none").unwrap();
    assert_eq!(desk.until(CAM, InputState::Off).0, None);
    let camera = desk.camera();
    let more = camera.take(Duration::from_millis(300));
    assert!(more.is_none(), "nothing more of the one it had");
    assert!(!camera.is_starting());
}
