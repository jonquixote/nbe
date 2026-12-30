//! SPEC v0.4.46 row 38: the operator's microphone is the show's, not a
//! camera's. It is heard in every scene until it is muted, and a guest talked
//! to hears it whatever is on the air. Until then it came with the camera
//! element of a scene: over a guest filling the frame, a web page or a clip,
//! nobody heard the operator, on the air or in talkback, while the board said
//! that the microphone was live.
//!
//! The directive handler and the audio graph, no render loop and no GPU. The
//! microphone is the test one, a 440 Hz tone at -20 dBFS.

use nbe_engine::audio::{AudioGraph, BusId, Source, CHANNELS, SAMPLE_RATE};
use nbe_engine::audio_control::{apply, AudioCommand, AudioInput, GuestReturnFeed};
use nbe_engine::audio_ring::RingProducer;
use nbe_engine::directive::DirectiveHandler;
use nbe_engine::live::LiveAudio;
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const HOUSE_RATE: u32 = 30;

/// Three seconds of 1 kHz at -20 dBFS.
fn bed_wav() -> Vec<u8> {
    let data: Vec<u8> = (0..3 * SAMPLE_RATE)
        .flat_map(|n| {
            let v = (2.0 * std::f64::consts::PI * 1_000.0 * n as f64 / SAMPLE_RATE as f64).sin();
            let v = ((v * 3_276.7) as i16).to_le_bytes();
            [v, v].concat()
        })
        .collect();
    let mut wav = Vec::from(*b"RIFF");
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(*b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    for v in [1u16, CHANNELS as u16] {
        wav.extend(v.to_le_bytes());
    }
    for v in [SAMPLE_RATE, SAMPLE_RATE * 4] {
        wav.extend(v.to_le_bytes());
    }
    for v in [4u16, 16] {
        wav.extend(v.to_le_bytes());
    }
    wav.extend(*b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    wav
}

fn package() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    std::fs::write(dir.path().join("media/bed.wav"), bed_wav()).unwrap();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([12, 200, 90, 255]))
        .save(dir.path().join("media/slate.png"))
        .unwrap();
    let element = |kind: &str, more: Value| {
        let mut e = json!({ "id": kind, "kind": kind, "z": 0 });
        e.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        e
    };
    let item = |id: &str, scene: &str| json!({ "id": id, "kind": "sceneRef", "sceneRef": scene });
    let mut policy_mute = item("SILENT", "STILL");
    policy_mute["audioPolicy"] = json!("mute");
    let manifest = json!({
        "manifestVersion": "0.4",
        "network": { "id": "nbe", "name": "T" },
        "show": {
            "id": "s", "title": "T", "fallbackAssetId": "slate",
            "video": { "width": 1920, "height": 1080, "frameRate": HOUSE_RATE, "colorSpace": "rec709" },
            "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16, "truePeakDbtp": -1.5 }
        },
        "assets": [
            { "id": "slate", "kind": "image", "source": "media/slate.png" },
            { "id": "bed", "kind": "audio", "source": "media/bed.wav" }
        ],
        "scenes": [
            { "id": "CAM", "elements": [element("camera", json!({ "cameraId": "main" }))] },
            { "id": "CAM_LOW", "elements": [element("camera", json!({ "cameraId": "main", "audio": { "gainDb": -12 } }))] },
            { "id": "CAM_QUIET", "elements": [element("camera", json!({ "cameraId": "main", "audio": { "muted": true } }))] },
            { "id": "TWO", "elements": [
                element("camera", json!({ "cameraId": "main", "audio": { "muted": true } })),
                { "id": "side", "kind": "camera", "cameraId": "side", "z": 1 }
            ] },
            { "id": "BED", "elements": [element("clip", json!({ "assetId": "bed" }))] },
            { "id": "GUEST", "elements": [element("guest", json!({ "guestId": "g1" }))] },
            { "id": "STILL", "elements": [element("clip", json!({ "assetId": "slate" }))] }
        ],
        "control": { "bindings": [] },
        "rundown": { "id": "R", "items": [
            item("CAM", "CAM"), item("CAM2", "CAM"), item("CAM_LOW", "CAM_LOW"), item("CAM_QUIET", "CAM_QUIET"),
            item("TWO", "TWO"), item("BED", "BED"), item("GUEST", "GUEST"), item("STILL", "STILL"), policy_mute,
            { "id": "SLATE", "kind": "slate", "audioPolicy": "mute" }
        ]}
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    dir
}

/// One show at a time: the running microphones are the process's.
static TURN: Mutex<()> = Mutex::new(());

/// A show loaded, and the audio graph as the audio thread drives it: what the
/// handler asks for is applied before each block.
struct Desk {
    state: Arc<EngineState>,
    handler: DirectiveHandler,
    rt: tokio::runtime::Runtime,
    graph: AudioGraph,
    /// The next sample to play, and when its block is due: the microphone runs
    /// in real time.
    sample: i64,
    started: Instant,
    version: u64,
    _dir: tempfile::TempDir,
    _turn: MutexGuard<'static, ()>,
}

/// What was played: on the air, and to the guest.
struct Heard {
    program: Vec<f32>,
    guest: Vec<f32>,
    /// The mic bus's level after each block, in dB: 0 at unity.
    level: Vec<f32>,
}

impl Desk {
    fn new() -> Self {
        let mut desk = Self::with_no_show();
        let path = desk.path();
        desk.send("show.load", json!({ "packagePath": path }))
            .unwrap();
        desk
    }

    fn path(&self) -> String {
        self._dir.path().to_string_lossy().to_string()
    }

    /// An engine that has just started.
    fn with_no_show() -> Self {
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("NBE_CAMERAS", "main=synthetic,side=synthetic");
        std::env::set_var("NBE_MICS", "main=synthetic:440");
        let state = Arc::new(EngineState::new(HOUSE_RATE));
        let mut graph = AudioGraph::new(HOUSE_RATE);
        graph.upsert_guest("g1", Vec::new());
        Self {
            handler: DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default())),
            state,
            rt: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap(),
            graph,
            sample: 0,
            started: Instant::now(),
            version: 0,
            _dir: package(),
            _turn: turn,
        }
    }

    /// What the control plane sends an engine that connects: a running show
    /// with `item` on the View since its clock's start.
    fn resync(&mut self, item: &str, buses: Value, item_state: &str) {
        let snapshot = json!({
            "showState": "RUNNING",
            "masterFrame": 0,
            "packagePath": self.path(),
            "packageLoadStateVersion": 1,
            "viewItem": item,
            "viewItemStartFrame": 0,
            "previewItem": null,
            "itemStates": { item: item_state },
            "visibleOverlays": [],
            "elementPatches": {},
            "audioBuses": buses,
            "libraryLevels": { "BED": -20.0 },
            "fallbackActive": false,
        });
        self.send("show.resync", snapshot).unwrap();
    }

    fn send(&mut self, command: &str, payload: Value) -> Result<(), String> {
        self.send_to(json!({}), command, payload)
    }

    fn send_to(&mut self, target: Value, command: &str, payload: Value) -> Result<(), String> {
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
        self.rt
            .block_on(self.handler.apply(&d))
            .map_err(|e| format!("{command}: {e:?}"))
    }

    fn cut(&mut self, item: &str) {
        let target = json!({ "itemRef": item });
        self.send_to(target, "view.cut", json!({})).unwrap();
    }

    /// `ms` of the show in blocks of 2 ms.
    fn play(&mut self, ms: usize) -> Heard {
        const BLOCK: usize = SAMPLE_RATE as usize / 500;
        let mut heard = Heard {
            program: Vec::new(),
            guest: Vec::new(),
            level: Vec::new(),
        };
        // From now on: what a load took is not caught up, faster than the
        // microphone gives its samples.
        let played = Duration::from_secs_f64(self.sample as f64 / SAMPLE_RATE as f64);
        self.started = Instant::now().checked_sub(played).unwrap();
        for _ in 0..ms / 2 {
            let due = Duration::from_secs_f64(self.sample as f64 / SAMPLE_RATE as f64);
            if let Some(wait) = (self.started + due).checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
            // Nor is what a machine that stood still took.
            let late = self.started.elapsed().saturating_sub(due);
            if late > Duration::from_millis(10) {
                self.started += late;
            }
            let asked = std::mem::take(&mut *self.state.audio_commands.lock().unwrap());
            let library = self.state.audio_assets.lock().unwrap().clone();
            apply(&mut self.graph, asked, &library);
            let mut out = vec![0.0; BLOCK * CHANNELS];
            self.graph.render_at(&mut out, self.sample);
            heard.program.extend_from_slice(&out);
            self.graph
                .render_guest_return_at("g1", &mut out, self.sample);
            heard.guest.extend_from_slice(&out);
            heard.level.push(self.graph.bus(BusId::Mic).gain_now_db());
            self.sample += BLOCK as i64;
        }
        heard
    }

    /// What was asked for, with some of the show heard after each of it: the
    /// audio thread may come by between any two.
    fn play_one_by_one(&mut self) -> Vec<f32> {
        let asked = std::mem::take(&mut *self.state.audio_commands.lock().unwrap());
        let mut heard = Vec::new();
        for one in asked {
            self.state.audio_commands.lock().unwrap().push(one);
            heard.extend(self.play(40).program);
        }
        heard
    }

    /// A third of a second, once the change before it is through.
    fn hear(&mut self) -> Heard {
        self.play(100);
        self.play(300)
    }

    fn mic_closed(&self) -> Option<bool> {
        let tick = serde_json::to_value(nbe_engine::telemetry::build_tick(&self.state)).unwrap();
        tick.get("micClosed").map(|v| v.as_bool().unwrap())
    }
}

/// The level of the tone `hz` in `buf`, in dBFS: its power in each fortieth of
/// a second (whole waves of every tone here), and the mean of those. Over all
/// of it at once, a hole of a thousandth of a second in the test microphone
/// turns the rest of a 440 Hz tone against what came before it, and a voice
/// that is there measures as none (two CI runs on 2026-12-23).
///
/// Such a hole also sounds at every other pitch for that moment, and a guest
/// who is muted measured as -64.6 dBFS (two CI runs on 2026-12-28). So where no
/// part has more than a hole puts there, it is the level of the middle one: a
/// tone that is there at all, in any part, still counts in full.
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

#[test]
fn a_hole_in_one_tone_is_not_another_tone() {
    // `on` with a hole every 70 ms, each of another length, and for `also` ms
    // a tone of 1000 Hz beside it.
    let heard = |also: usize| {
        let ms = SAMPLE_RATE as usize / 1000;
        let wave = |hz: f64, i: usize| {
            0.1 * (2.0 * std::f64::consts::PI * hz * i as f64 / SAMPLE_RATE as f64).sin()
        };
        let mut played = 0;
        let mut buf = Vec::new();
        for i in 0..300 * ms {
            let (nth, at) = (i / (70 * ms), i % (70 * ms));
            let mut now = 0.0;
            if !(30 * ms..30 * ms + (nth + 1) * 24).contains(&at) {
                now = wave(440.0, played);
                played += 1;
            }
            if i < also * ms {
                now += wave(1_000.0, i);
            }
            buf.extend([now as f32; CHANNELS]);
        }
        tone_at(&buf, 1_000.0)
    };
    assert!(heard(0) < SILENT, "none there: {:.1}", heard(0));
    // In one of its twelve parts it is there, and counts.
    assert!((-32.0..-30.0).contains(&heard(25)), "{:.1}", heard(25));
    assert!((-21.0..-19.0).contains(&heard(300)), "{:.1}", heard(300));
}

fn voice(buf: &[f32]) -> f32 {
    tone_at(buf, 440.0)
}

/// The test microphone is at -20 dBFS. Its ring may run short on a busy
/// machine, so "heard" has room; what is closed is 60 dB down.
const HEARD: std::ops::Range<f32> = -24.0..-17.0;
const SILENT: f32 = -65.0;

#[test]
fn the_microphone_is_heard_in_every_scene() {
    let mut desk = Desk::new();
    let before = voice(&desk.hear().program);
    assert!(HEARD.contains(&before), "a show loaded: {before:.1} dBFS");
    desk.send("show.start", json!({})).unwrap();
    for item in ["CAM", "GUEST", "STILL", "CAM"] {
        desk.cut(item);
        let level = voice(&desk.hear().program);
        assert!(HEARD.contains(&level), "{item} on the air: {level:.1} dBFS");
        assert_eq!(desk.mic_closed(), None, "{item}");
    }
    // The item stopped is not the voice over it.
    desk.send("item.stop", json!({ "itemId": "CAM" })).unwrap();
    let level = voice(&desk.hear().program);
    assert!(HEARD.contains(&level), "after a stop: {level:.1} dBFS");
}

#[test]
fn a_cut_does_not_break_the_voice() {
    let mut desk = Desk::new();
    desk.send("show.start", json!({})).unwrap();
    desk.cut("CAM");
    desk.hear();
    for item in ["CAM2", "GUEST", "STILL", "CAM"] {
        desk.cut(item);
        let lowest = desk.play(60).level.into_iter().fold(0.0, f32::min);
        assert!(lowest > -0.1, "to {item}: down to {lowest:.1} dB");
    }
}

#[test]
fn a_guest_talked_to_hears_it_whatever_is_on_the_air() {
    let mut desk = Desk::new();
    let talk = |desk: &mut Desk, on: bool| {
        desk.send("audio.talkback", json!({ "on": on, "guestId": "g1" }))
            .unwrap();
        desk.hear()
    };
    let before = talk(&mut desk, true);
    assert!(HEARD.contains(&voice(&before.guest)), "before the show");
    assert!(voice(&before.program) < SILENT, "it is not on the air");
    talk(&mut desk, false);
    desk.send("show.start", json!({})).unwrap();
    // The scene of a guest alone, and one that has the microphone off.
    for item in ["GUEST", "CAM_QUIET"] {
        desk.cut(item);
        let on = talk(&mut desk, true);
        let (guest, air) = (voice(&on.guest), voice(&on.program));
        assert!(HEARD.contains(&guest), "{item}: the guest, {guest:.1} dBFS");
        assert!(air < SILENT, "{item}: on the air, {air:.1} dBFS");
        talk(&mut desk, false);
    }
}

/// What the show as written says of the microphone holds while that item is on
/// the air, no longer, and the tick says so.
#[test]
fn an_item_that_has_it_off_closes_it_and_the_next_one_opens_it() {
    let mut desk = Desk::new();
    desk.send("show.start", json!({})).unwrap();
    for item in ["CAM_QUIET", "SILENT"] {
        desk.cut(item);
        let level = voice(&desk.hear().program);
        assert!(level < SILENT, "{item}: {level:.1} dBFS");
        assert_eq!(desk.mic_closed(), Some(true), "{item}");
        // The fader is the operator's: moved now, it is heard at the next.
        desk.send("audio.bus.set", json!({ "bus": "mic", "gainDb": 0 }))
            .unwrap();
        assert!(voice(&desk.hear().program) < SILENT, "{item}: the fader");
        desk.cut("STILL");
        let level = voice(&desk.hear().program);
        assert!(HEARD.contains(&level), "after {item}: {level:.1} dBFS");
        assert_eq!(desk.mic_closed(), None, "after {item}");
    }
    desk.cut("CAM_LOW");
    let low = voice(&desk.hear().program);
    assert!((-36.0..-29.0).contains(&low), "at -12 dB: {low:.1} dBFS");
    desk.cut("STILL");
    let level = voice(&desk.hear().program);
    assert!(HEARD.contains(&level), "at unity again: {level:.1} dBFS");
}

#[test]
fn muted_it_stays_muted_through_every_take() {
    let mut desk = Desk::new();
    desk.send("show.start", json!({})).unwrap();
    desk.send("audio.bus.set", json!({ "bus": "mic", "muted": true }))
        .unwrap();
    for item in ["CAM", "GUEST", "CAM_QUIET", "STILL"] {
        desk.cut(item);
        let level = voice(&desk.hear().program);
        assert!(level < SILENT, "{item}: {level:.1} dBFS");
    }
    desk.send("audio.bus.set", json!({ "bus": "mic", "muted": false }))
        .unwrap();
    assert!(HEARD.contains(&voice(&desk.hear().program)), "opened again");
}

/// SPEC v0.4.46 row 52: a resync has the mute of a guest who was there all the
/// time, and of what they hear; one that says nothing of them changes nothing.
#[test]
fn a_resync_mutes_a_guest_who_stayed() {
    let mut desk = Desk::new();
    let tone = Source::Tone {
        hz: 1_000.0,
        amplitude: 0.1,
    };
    desk.graph.upsert_guest("g1", vec![tone]);
    let mut heard = |guests: Value| {
        let snapshot = match guests {
            Value::Null => json!({ "showState": "LOADED" }),
            g => json!({ "showState": "LOADED", "guestLevels": g }),
        };
        desk.send("show.resync", snapshot).unwrap();
        let heard = desk.hear();
        (tone_at(&heard.program, 1_000.0), voice(&heard.guest))
    };
    let (guest, host) = heard(Value::Null);
    assert!(HEARD.contains(&guest), "the guest on the air: {guest:.1}");
    assert!(HEARD.contains(&host), "what they hear: {host:.1}");
    let other = json!({ "muted": false });
    let (guest, host) = heard(json!({ "g1": { "muted": true }, "gone": other }));
    assert!(guest < SILENT, "muted: {guest:.1}");
    assert!(HEARD.contains(&host), "they hear the host: {host:.1}");
    let (guest, host) =
        heard(json!({ "g1": { "muted": false, "gainDb": -12, "return": { "muted": true } } }));
    assert!((-36.0..-29.0).contains(&guest), "12 dB down: {guest:.1}");
    assert!(host < SILENT, "they hear nothing: {host:.1}");
    let (guest, host) = heard(Value::Null);
    assert!((-36.0..-29.0).contains(&guest), "as it was: {guest:.1}");
    assert!(host < SILENT, "as it was: {host:.1}");
}

/// What nobody but the operator hears.
const NOT_THERE: f32 = -60.0;

/// Two guests in the graph as `guest.connect` puts them there, each with a
/// tone of their own: g1's is 1 kHz, g2's 2 kHz.
fn with_guests(desk: &mut Desk) {
    for (guest_id, hz) in [("g1", 1_000.0), ("g2", 2_000.0)] {
        let (input, _producer) = tone_input(hz);
        let join = AudioCommand::UpsertGuest {
            guest_id: guest_id.into(),
            input: AudioInput(input),
            feed: GuestReturnFeed(Arc::new(Mutex::new(None))),
        };
        apply(&mut desk.graph, vec![join], &BTreeMap::new());
        assert!(
            desk.graph
                .bus_peaks()
                .contains_key(&format!("guestIn:{guest_id}")),
            "who connects is backstage"
        );
        // The same guest with a tone that does not end.
        desk.graph.upsert_guest(guest_id, vec![tone(hz, 0.1)]);
        desk.graph.begin_backstage(guest_id);
    }
}

/// SPEC v0.4.46 row 92, §8.5.1: who joins hears the show, and neither the
/// viewers nor the other guests hear them until they are let in; then all do,
/// whatever is on the View, until they are sent backstage. Until row 92 they
/// were on the air from the moment they connected.
#[test]
fn a_guest_who_joins_is_backstage_until_they_are_let_in() {
    let mut desk = Desk::new();
    desk.send("show.start", json!({})).unwrap();
    desk.cut("STILL");
    with_guests(&mut desk);
    let g2 = |heard: &Heard| {
        (
            tone_at(&heard.program, 2_000.0),
            tone_at(&heard.guest, 2_000.0),
        )
    };
    let told = |desk: &Desk| desk.graph.bus_peaks().get("guestIn:g2").copied();

    desk.graph.reset_meters();
    let heard = desk.hear();
    let (air, other) = g2(&heard);
    assert!(air < NOT_THERE, "joined, on the air: {air:.1} dBFS");
    assert!(other < NOT_THERE, "joined, to the other guest: {other:.1}");
    assert!(HEARD.contains(&voice(&heard.guest)), "they hear the host");
    let level = told(&desk).expect("the operator is told that they arrive");
    assert!((-21.0..-19.0).contains(&level), "at {level:.1} dBFS");

    // Let in with the take that shows them, in its one directive.
    let let_in = |on: bool| json!({ "letIn": { "g2": on } });
    desk.send_to(json!({ "itemRef": "GUEST" }), "view.cut", let_in(true))
        .unwrap();
    let (air, other) = g2(&desk.hear());
    assert!(HEARD.contains(&air), "let in, on the air: {air:.1} dBFS");
    assert!(HEARD.contains(&other), "to the other guest: {other:.1}");
    assert_eq!(told(&desk), None, "their own level says it now");
    desk.cut("STILL");
    let (air, _) = g2(&desk.hear());
    assert!(HEARD.contains(&air), "over the next picture: {air:.1} dBFS");
    assert!(
        tone_at(&desk.hear().program, 1_000.0) < NOT_THERE,
        "and g1 not"
    );

    // Their mute is a thing of its own.
    let mute = |on: bool| json!({ "guestId": "g2", "muted": on });
    desk.send("guest.mute", mute(true)).unwrap();
    let mut out = let_in(false);
    out["guestId"] = json!("g2");
    out["backstage"] = json!(true);
    desk.send("guest.backstage", out).unwrap();
    desk.send("guest.mute", mute(false)).unwrap();
    let (air, other) = g2(&desk.hear());
    assert!(air < NOT_THERE, "backstage, open: {air:.1} dBFS");
    assert!(other < NOT_THERE, "to the other guest: {other:.1}");

    // An engine that was there all the time is told by a resync.
    let levels = json!({ "g2": { "muted": false, "letIn": true } });
    desk.send(
        "show.resync",
        json!({ "showState": "RUNNING", "guestLevels": levels }),
    )
    .unwrap();
    let (air, _) = g2(&desk.hear());
    assert!(HEARD.contains(&air), "after a resync: {air:.1} dBFS");
}

/// A command that is refused lets nobody in, and one that is not says how long
/// its picture takes to come.
#[test]
fn what_lets_a_guest_in_goes_with_its_command_or_not_at_all() {
    let mut desk = Desk::new();
    desk.send("show.start", json!({})).unwrap();
    let doors = |desk: &Desk| -> Vec<AudioCommand> {
        let asked = std::mem::take(&mut *desk.state.audio_commands.lock().unwrap());
        asked
            .into_iter()
            .filter(|c| matches!(c, AudioCommand::LetGuestIn { .. }))
            .collect()
    };
    let door = |over_frames: u64| AudioCommand::LetGuestIn {
        guest_id: "g1".into(),
        in_show: true,
        over_frames,
    };
    let let_in = json!({ "letIn": { "g1": true } });
    let to = |item: &str| json!({ "itemRef": item });
    // A call that says nowhere to call is refused.
    let call = json!({ "guestId": "g1", "letIn": { "g1": true } });
    desk.send("guest.connect", call).unwrap_err();
    assert_eq!(doors(&desk), [], "refused");
    assert!(desk
        .send_to(to("GUEST"), "view.cut", json!({ "letIn": { "g1": "yes" } }))
        .is_err());
    assert_eq!(doors(&desk), [], "nor what is neither in nor out");
    desk.send_to(to("GUEST"), "view.cut", let_in).unwrap();
    assert_eq!(doors(&desk), [door(0)], "a cut");
    let mix = json!({ "transition": "mix", "durationFrames": 24, "letIn": { "g1": true } });
    desk.send_to(to("CAM"), "view.take", mix).unwrap();
    assert_eq!(doors(&desk), [door(24)], "a mix");
    let mute = json!({ "guestId": "g1", "muted": false, "letIn": { "g1": true } });
    desk.send("guest.mute", mute).unwrap();
    assert_eq!(doors(&desk), [door(0)], "no take: at once");
}

/// They come in over the picture's own transition, and no longer than a second.
#[test]
fn a_guest_comes_in_with_their_picture() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    for (over_frames, whole_ms) in [(0, 10), (15, 500), (300, 1_000)] {
        g.upsert_guest("g1", vec![tone(1_000.0, 0.1)]);
        g.begin_backstage("g1");
        let enter = AudioCommand::LetGuestIn {
            guest_id: "g1".into(),
            in_show: true,
            over_frames,
        };
        apply(&mut g, vec![enter], &BTreeMap::new());
        let mut out = vec![0.0; whole_ms / 2 * SAMPLE_RATE as usize / 1_000 * CHANNELS];
        g.render_at(&mut out, 0);
        let half = g.guest_bus_mut("g1").unwrap().gain_now_db();
        assert!(
            (half + 6.0).abs() < 0.1,
            "half way of {whole_ms} ms: {half:.1} dB"
        );
        let half_way = out.len() as i64 / CHANNELS as i64;
        g.render_at(&mut out, half_way);
        let whole = g.guest_bus_mut("g1").unwrap().gain_now_db();
        assert!(whole.abs() < 0.1, "after {whole_ms} ms: {whole:.1} dB");
        g.remove_guest("g1");
    }
}

/// A word aside goes both ways: the operator hears whom they talk to on this
/// Mac, backstage and muted, and nobody else does.
#[test]
fn the_operator_hears_whom_they_talk_to_and_nobody_else_does() {
    const N: usize = 4_800;
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_source(BusId::Mic, vec![tone(440.0, 0.1)]);
    g.set_ifb(true);
    g.upsert_guest("g1", vec![tone(1_000.0, 0.1)]);
    g.upsert_guest("g2", vec![tone(2_000.0, 0.1)]);
    g.begin_backstage("g1");
    g.guest_bus_mut("g2").unwrap().set_muted(true, 5.0);
    let mut at = 0;
    let mut hear = |g: &mut AudioGraph, talk: Option<&str>| {
        let talk = AudioCommand::Talkback {
            on: talk.is_some(),
            guest_id: talk.map(str::to_string),
        };
        apply(g, vec![talk], &BTreeMap::new());
        let (mut air, mut here, mut other) = (Vec::new(), Vec::new(), vec![0.0; N]);
        for _ in 0..3 {
            air = vec![0.0; N];
            g.render_at(&mut air, at);
            here = g.ifb_mix(N).unwrap().to_vec();
            g.render_guest_return_at("g2", &mut other, at);
            at += (N / CHANNELS) as i64;
        }
        let of = |buf: &[f32], hz: f64| tone_at(buf, hz) > NOT_THERE;
        (
            (of(&here, 1_000.0), of(&here, 2_000.0)),
            of(&air, 1_000.0) || of(&air, 2_000.0) || of(&other, 1_000.0),
        )
    };
    assert_eq!(hear(&mut g, None), ((false, false), false), "nobody talks");
    assert_eq!(
        hear(&mut g, Some("g1")),
        ((true, false), false),
        "backstage"
    );
    assert_eq!(hear(&mut g, Some("g2")), ((false, true), false), "muted");
    assert_eq!(
        hear(&mut g, None),
        ((false, false), false),
        "and it is over"
    );
    // Who is on the air already is heard once, at the same level.
    g.let_guest_in("g1", true, 5.0);
    let level = |g: &mut AudioGraph, at: i64| {
        let mut out = vec![0.0; N];
        g.render_at(&mut out, at);
        tone_at(g.ifb_mix(N).unwrap(), 1_000.0)
    };
    let start = 12 * (N / CHANNELS) as i64;
    level(&mut g, start);
    let before = level(&mut g, start + 2_400);
    g.set_talkback(Some(nbe_engine::audio::TalkTarget::All));
    level(&mut g, start + 4_800);
    let while_talking = level(&mut g, start + 7_200);
    assert!(
        (before - while_talking).abs() < 0.2,
        "in the show: {before:.1}, talked to: {while_talking:.1} dBFS"
    );
}

/// So that somebody who talks into a muted microphone can be told.
#[test]
fn muted_it_is_told_what_nobody_hears() {
    let mut desk = Desk::new();
    let unheard = |desk: &mut Desk| {
        desk.graph.reset_meters();
        desk.hear();
        let levels = desk.graph.bus_peaks();
        (levels["mic"], levels.get("micIn").copied())
    };
    desk.send("show.start", json!({})).unwrap();
    let (open, none) = unheard(&mut desk);
    assert_eq!(none, None, "open, its own level says it");
    let mute = |on: bool| json!({ "bus": "mic", "muted": on, "gainDb": -20 });
    desk.send("audio.bus.set", mute(true)).unwrap();
    desk.hear();
    let (air, heard) = unheard(&mut desk);
    assert!(air < f64::from(SILENT), "on the air: {air:.1} dBFS");
    let heard = heard.expect("what it hears");
    assert!(
        (heard - open).abs() < 1.5,
        "as loud as it was, whatever the fader: {heard:.1} and {open:.1} dBFS"
    );
    desk.send("audio.bus.set", mute(false)).unwrap();
    assert_eq!(unheard(&mut desk).1, None);
}

/// A show that is not there any more has no microphone open.
#[test]
fn it_is_closed_with_its_show() {
    let mut desk = Desk::new();
    for unload in [true, false] {
        assert!(desk.state.live.show_mic().is_some());
        desk.play(50);
        assert!(desk.graph.has_mic());
        if unload {
            desk.send("show.unload", json!({})).unwrap();
        } else {
            let nowhere = desk._dir.path().join("nowhere");
            desk.send("show.load", json!({ "packagePath": nowhere }))
                .expect_err("there is no show there");
        }
        assert!(desk.state.live.show_mic().is_none(), "the device is let go");
        desk.play(50);
        assert!(!desk.graph.has_mic(), "and the graph has let go of it");
        let path = desk.path();
        desk.send("show.load", json!({ "packagePath": path }))
            .unwrap();
    }
}

/// The loudest sample, in dBFS.
fn peak(buf: &[f32]) -> f32 {
    20.0 * buf.iter().fold(1e-6f32, |p, v| p.max(v.abs())).log10()
}

/// The engine went away and another one is in its place: muted, the operator
/// stays muted, from its first sample on. Before, the control plane told it of
/// no bus, so the microphone was open under a board that said it was muted.
#[test]
fn an_engine_that_restarts_has_the_mute_before_the_microphone() {
    let mut desk = Desk::with_no_show();
    let muted = json!({ "mic": { "muted": true }, "sfx": { "muted": false, "gainDb": -9 } });
    desk.resync("STILL", muted, "PLAYING");
    let loudest = peak(&desk.play(400).program);
    assert!(loudest < SILENT, "{loudest:.1} dBFS");
    assert!(desk.graph.has_mic(), "it is there, and muted");
    let library = desk.graph.bus(BusId::Sfx).effective_gain_db();
    assert_eq!(library, -9.0, "and the other faders are where they were");
    desk.send("audio.bus.set", json!({ "bus": "mic", "muted": false }))
        .unwrap();
    let level = voice(&desk.hear().program);
    assert!(HEARD.contains(&level), "opened: {level:.1} dBFS");
}

/// On to an item that has the microphone off it does not open even for a
/// moment; on to another it is heard again without a take.
#[test]
fn an_engine_that_restarts_has_the_microphone_as_the_item_on_the_air_has_it() {
    let mut desk = Desk::with_no_show();
    desk.resync("SILENT", json!({}), "PLAYING");
    let loudest = peak(&desk.play_one_by_one());
    assert!(loudest < SILENT, "while it comes back: {loudest:.1} dBFS");
    let loudest = peak(&desk.play(400).program);
    assert!(loudest < SILENT, "{loudest:.1} dBFS");
    assert_eq!(desk.mic_closed(), Some(true));
    // The connection drops and comes back: nothing is touched.
    desk.resync("SILENT", json!({}), "PLAYING");
    assert!(peak(&desk.play(200).program) < SILENT);
    desk.cut("CAM");
    assert!(HEARD.contains(&voice(&desk.hear().program)));
    desk.resync("CAM", json!({}), "PLAYING");
    let lowest = desk.play(200).level.into_iter().fold(0.0, f32::min);
    assert!(lowest > -0.1, "the voice goes on: down to {lowest:.1} dB");
    drop(desk);

    let mut desk = Desk::with_no_show();
    desk.resync("CAM", json!({}), "PLAYING");
    let level = voice(&desk.hear().program);
    assert!(HEARD.contains(&level), "{level:.1} dBFS");
    assert_eq!(desk.mic_closed(), None);
}

/// And the item on the air is heard again, from where it is, unless the
/// operator had stopped it.
#[test]
fn an_engine_that_restarts_plays_the_item_on_the_air() {
    for (state, heard) in [("PLAYING", true), ("DONE", true), ("READY", false)] {
        let mut desk = Desk::with_no_show();
        desk.resync("BED", json!({}), state);
        let level = tone_at(&desk.hear().program, 1_000.0);
        let is = if heard {
            HEARD.contains(&level)
        } else {
            level < SILENT
        };
        assert!(is, "{state}: {level:.1} dBFS");
        let library = desk.graph.bus(BusId::Sfx).gain_now_db();
        assert!((library + 20.0).abs() < 0.1, "its own level: {library:.1}");
    }
}

/// A change to the item on the air counts for the microphone also when the
/// item has been stopped.
#[test]
fn a_stopped_items_change_opens_and_closes_it() {
    let mut desk = Desk::new();
    desk.send("show.start", json!({})).unwrap();
    desk.cut("TWO");
    assert!(
        HEARD.contains(&voice(&desk.hear().program)),
        "one of the two has it"
    );
    desk.send("item.stop", json!({ "itemId": "TWO" })).unwrap();
    for visible in [false, true] {
        desk.send(
            "element.set",
            json!({ "elementId": "side", "patch": { "visible": visible } }),
        )
        .unwrap();
        let level = voice(&desk.hear().program);
        let closed = desk.mic_closed();
        if visible {
            assert!(HEARD.contains(&level), "shown again: {level:.1} dBFS");
            assert_eq!(closed, None);
        } else {
            assert!(level < SILENT, "hidden: {level:.1} dBFS");
            assert_eq!(closed, Some(true));
        }
    }
}

/// An item with no scene can have it off too, and FALLBACK opens nothing: what
/// the tick says is what the audio does. The next show starts with it open.
#[test]
fn a_slate_can_have_it_off_and_fallback_does_not_open_it() {
    let mut desk = Desk::new();
    desk.send("show.start", json!({})).unwrap();
    desk.cut("SLATE");
    assert!(voice(&desk.hear().program) < SILENT, "the slate");
    assert_eq!(desk.mic_closed(), Some(true));
    desk.send("view.fallback", json!({})).unwrap();
    assert!(voice(&desk.hear().program) < SILENT, "FALLBACK");
    assert_eq!(desk.mic_closed(), Some(true));
    let path = desk.path();
    desk.send("show.load", json!({ "packagePath": path }))
        .unwrap();
    let level = voice(&desk.hear().program);
    assert!(HEARD.contains(&level), "another show: {level:.1} dBFS");
    assert_eq!(desk.mic_closed(), None);
}

/// A tone as an input that has all its samples already.
fn tone_input(hz: f32) -> (Arc<LiveAudio>, RingProducer) {
    let (input, mut producer) = LiveAudio::new();
    let samples: Vec<f32> = (0..4_000)
        .flat_map(|n| {
            let v = 0.1 * (2.0 * std::f32::consts::PI * hz * n as f32 / SAMPLE_RATE as f32).sin();
            [v; CHANNELS]
        })
        .collect();
    producer.push(&samples);
    (input, producer)
}

/// SPEC v0.4.46 row 50: an app of this Mac that the show has the window of is
/// on the air at the clips' level, and this Mac, which hears it from the app,
/// does not play it a second time. What else is on the same bus it does.
#[test]
fn this_mac_does_not_play_its_own_app_twice() {
    const N: usize = 2_400;
    let (input, _producer) = tone_input(440.0);
    let mut g = AudioGraph::new(HOUSE_RATE);
    let app = Source::Live {
        input: input.clone(),
        gain: 1.0,
    };
    g.set_source(BusId::Clip, vec![tone(1_000.0, 0.1), app]);
    g.bus_mut(BusId::Clip).set_gain_db(-6.0, 5.0);
    assert!(
        !g.leaves_out_here(),
        "a page is played here by the show alone"
    );
    input.set_heard_here(true);
    assert!(g.leaves_out_here());
    g.set_ifb(true);
    let (mut air, mut here) = (Vec::new(), Vec::new());
    for n in 0..3 {
        let mut out = vec![0.0; N];
        g.render_at(&mut out, (n * N / CHANNELS) as i64);
        here.extend_from_slice(g.ifb_mix(N).unwrap());
        air.extend_from_slice(&out);
    }
    let late = N..3 * N;
    let (air, here) = (&air[late.clone()], &here[late]);
    assert!(voice(air) > -45.0, "on the air: {:.1} dBFS", voice(air));
    assert!(
        voice(here) < voice(air) - 40.0,
        "here: {:.1} dBFS",
        voice(here)
    );
    let (a, h) = (tone_at(air, 1_000.0), tone_at(here, 1_000.0));
    assert!((a - h).abs() < 0.1, "the clip beside it: {a:.1} and {h:.1}");
}

/// This Mac plays the program without the operator's own voice, which its
/// microphone would hear again. The rest is as it is on the air, frame for
/// frame: a tone on the clip bus, a guest, the master fader, the auto-level,
/// the compressor and the ceiling.
#[test]
fn this_mac_does_not_play_the_voice_back() {
    const N: usize = 2_400;
    let run = |mic: bool| {
        let mut g = AudioGraph::new(HOUSE_RATE);
        g.set_compressor(nbe_engine::compressor::preset("strong").unwrap());
        g.set_source(BusId::Clip, vec![tone(1_000.0, 0.5)]);
        g.upsert_guest("g1", vec![tone(2_000.0, 0.4)]);
        g.bus_mut(BusId::Master).set_gain_db(-3.0, 5.0);
        let (input, _producer) = tone_input(440.0);
        if mic {
            g.set_mic(Some(input));
        }
        g.set_ifb(true);
        if !mic {
            g.set_auto_level(true, -16.0);
            g.set_limiter_ceiling_dbtp(-14.0);
        }
        let (mut air, mut here) = (Vec::new(), Vec::new());
        // The auto-level needs its three seconds, and moves slowly.
        for n in 0..if mic { 3 } else { 300 } {
            let mut out = vec![0.0; N];
            g.render_at(&mut out, (n * N / CHANNELS) as i64);
            here.extend_from_slice(g.ifb_mix(N).unwrap());
            air.extend_from_slice(&out);
        }
        (air, here, g.auto_level().gain_db())
    };
    let (air, here, levelled) = run(false);
    assert!(
        levelled.abs() > 1.0,
        "the auto-level is at work: {levelled:.1} dB"
    );
    assert!(peak(&air[600 * N / 4..]) < -13.0, "the ceiling holds");
    assert!(air == here, "with no microphone they are the same");
    let (air, here, _) = run(true);
    let late = N..3 * N;
    let (air, here) = (&air[late.clone()], &here[late]);
    // At -20 dBFS beside the clip's -6; the compressor holds both down alike.
    let below = tone_at(air, 1_000.0) - voice(air);
    assert!(
        (12.0..17.0).contains(&below),
        "on the air: {below:.1} dB under the clip"
    );
    assert!(
        voice(here) < voice(air) - 40.0,
        "here: {:.1} dBFS",
        voice(here)
    );
    for hz in [1_000.0, 2_000.0] {
        let (a, h) = (tone_at(air, hz), tone_at(here, hz));
        assert!(
            (a - h).abs() < 0.5,
            "{hz} Hz: {a:.1} on the air, {h:.1} here"
        );
    }
}

fn tone(hz: f32, amplitude: f32) -> Source {
    Source::Tone { hz, amplitude }
}

/// Before the show has started its clock stands, and every block is due at the
/// same place in it. The microphone goes on: its level moves as somebody
/// speaks, and a guest who waits hears them.
#[test]
fn the_microphone_is_heard_before_the_show_starts() {
    const N: usize = 1_600 * CHANNELS;
    let (input, mut producer) = nbe_engine::live::LiveAudio::new();
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_limiter_ceiling_dbtp(0.0);
    g.set_mic(Some(input));
    g.upsert_guest("g1", Vec::new());
    let latency = g.latency_frames() as i64;
    let peak = |out: &[f32]| out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    // It comes in.
    let play = |g: &mut AudioGraph| {
        let (mut out, mut hears) = (vec![0.0; N], vec![0.0; N]);
        g.render_at(&mut out, latency);
        g.render_guest_return_at("g1", &mut hears, latency);
        (peak(&out), peak(&hears))
    };
    for _ in 0..3 {
        play(&mut g);
    }
    // Each twice: the limiter has a little of the block before in it.
    for said in [0.2, 0.0, 0.1] {
        producer.push(&[said; N]);
        play(&mut g);
        producer.push(&[said; N]);
        let (air, guest) = play(&mut g);
        assert!((air - said).abs() < 0.01, "said {said}, the show has {air}");
        assert!(
            (guest - said).abs() < 0.01,
            "said {said}, a guest hears {guest}"
        );
    }
}

/// Another microphone takes the place of the one that was open, at its level,
/// also in the middle of a take.
#[test]
fn another_microphone_takes_its_place() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    let take = |g: &mut AudioGraph| {
        let item = AudioCommand::TakeItem {
            item_ref: "A".into(),
            sources: Vec::new(),
            t0: 0,
            mode: "follow".into(),
            ramp_ms: 10.0,
            crossfade_frames: 0,
            library_db: None,
            mic_closed: false,
        };
        apply(g, vec![item], &BTreeMap::new());
    };
    let mut at = 0;
    // In short blocks: a feed is exchanged between two of them.
    let mut play = |g: &mut AudioGraph, frames: usize| {
        let mut out = vec![0.0; frames * CHANNELS];
        for block in out.chunks_mut(48 * CHANNELS) {
            g.render_at(block, at);
            at += 48;
        }
        out
    };
    let (first, _p) = tone_input(500.0);
    let (second, _q) = tone_input(3_000.0);
    let (third, _r) = tone_input(6_000.0);
    g.set_mic(Some(first));
    play(&mut g, 960);
    let out = play(&mut g, 480);
    assert!(tone_at(&out, 500.0) > -23.0, "the first");
    take(&mut g);
    g.set_mic(Some(second.clone()));
    play(&mut g, 960);
    let out = play(&mut g, 480);
    assert!(tone_at(&out, 3_000.0) > -23.0, "the second");
    assert!(tone_at(&out, 500.0) < -60.0, "the first has gone");
    // A bus on its way to something new when the microphone is exchanged.
    g.swap_source_through_silence(BusId::Mic, vec![tone(9_000.0, 0.1)], 0.0, 10.0);
    g.set_mic(Some(third));
    play(&mut g, 960);
    let out = play(&mut g, 480);
    assert!(tone_at(&out, 6_000.0) > -23.0, "the third");
    assert!(tone_at(&out, 9_000.0) > -23.0, "and what was coming");
    assert!(tone_at(&out, 3_000.0) < -60.0, "the second has gone");
    g.set_mic(None);
    play(&mut g, 960);
    let out = play(&mut g, 480);
    assert!(tone_at(&out, 6_000.0) < -60.0, "closed");
    assert!(!g.has_mic());
}
