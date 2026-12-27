//! Which of this Mac's cameras and microphones each input of the show has
//! (SPEC v0.4.46 row 39).
//!
//! An input is the show's microphone (`mic`) or one of its cameras
//! (`camera:<cameraId>`). It has the device the operator set for it
//! (`input.set`), else the one the engine was started with (`NBE_CAMERAS`,
//! `NBE_MICS`), else the one macOS would give. This module only decides and
//! remembers; [`crate::live`] opens and closes.
//!
//! - **What is on stays on** until the device that follows it gives a picture
//!   or a sound, and for good when that one does not start.
//! - **A device that is unplugged is waited for.** It is taken up again when
//!   it is back. No other camera or microphone takes the place of one the
//!   operator chose.
//! - **`auto` keeps the device it has** while it is connected: headphones that
//!   connect mid-show, and that macOS makes its default, do not take the
//!   microphone's place.

use crate::lock::LockExt;
use nbe_protocol::{InputDevice, InputReport, InputSetting, InputState, WebcamReport};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

/// The show's microphone, as an input.
pub const MIC: &str = "mic";
/// The device macOS would give.
pub const AUTO: &str = "auto";
/// No device: a show without a microphone.
pub const NONE: &str = "none";

/// How often the list of devices is read. A device is there a moment after it
/// is plugged in, as macOS itself takes a second or two to know it.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// The cameras and microphones connected to this Mac.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Connected {
    pub cameras: Vec<InputDevice>,
    pub microphones: Vec<InputDevice>,
    /// The ones macOS would give.
    pub default_camera: Option<String>,
    pub default_microphone: Option<String>,
}

/// A device of the tests: always connected, to an engine that was started with
/// one ([`Devices::test_devices`]).
fn is_synthetic(device: &str) -> bool {
    device == "synthetic" || device.starts_with("synthetic:")
}

impl Connected {
    /// What is connected now. It asks macOS and may take tens of
    /// milliseconds: never on the render thread, nor on the audio thread.
    pub fn now() -> Self {
        let mut found = Self {
            cameras: crate::live::connected_cameras(),
            microphones: crate::live::connected_microphones(),
            default_camera: crate::live::default_camera(),
            default_microphone: crate::live::default_microphone(),
        };
        // The order they are found in is not the same every time.
        let by_name = |a: &InputDevice, b: &InputDevice| (&a.name, &a.id).cmp(&(&b.name, &b.id));
        found.cameras.sort_by(by_name);
        found.microphones.sort_by(by_name);
        found
    }

    fn of(&self, input: &str) -> (&[InputDevice], Option<&String>) {
        if input == MIC {
            (&self.microphones, self.default_microphone.as_ref())
        } else {
            (&self.cameras, self.default_camera.as_ref())
        }
    }

    /// The id of the connected device `asked` names: its id, or for a
    /// microphone a part of its name, as `NBE_MICS` has it.
    fn find(&self, input: &str, asked: &str) -> Option<String> {
        if is_synthetic(asked) {
            return Some(asked.to_string());
        }
        let (devices, _) = self.of(input);
        let by_id = devices.iter().find(|d| d.id == asked);
        let by_name = || {
            devices
                .iter()
                .find(|d| input == MIC && d.name.contains(asked))
        };
        by_id.or_else(by_name).map(|d| d.id.clone())
    }
}

/// How one input stands.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    /// The device it has, or is to have.
    device: Option<String>,
    state: InputState,
    reason: Option<String>,
    /// The device that gives its picture or its sound now.
    running: Option<String>,
}

/// What [`crate::live`] is to do for an input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Nothing: it is as it should be, or being made so.
    Stay,
    /// Open this device: nothing runs.
    Open(String),
    /// Open this device beside the one that runs, which goes on until the new
    /// one is there.
    Change(String),
    /// It has no device now: let go of what runs, if something does.
    Stop,
}

#[derive(Debug, Default)]
struct Inner {
    /// Nothing until the first look: every device is taken to be there.
    connected: Option<Connected>,
    /// The name of every device seen, by its id: one that is unplugged is
    /// still called what it is called.
    names: BTreeMap<String, String>,
    set: BTreeMap<String, InputSetting>,
    lines: BTreeMap<String, Line>,
    /// How the show as a camera stands (v0.4.46 row 51), and how often it was
    /// turned on or off: what an earlier turn still says is not heard.
    webcam: WebcamReport,
    webcam_turn: u64,
}

#[derive(Debug)]
pub struct Devices {
    inner: Mutex<Inner>,
    /// Whether the engine was started with a device of the tests. To any other
    /// there is none, whoever asks for it.
    test_devices: bool,
}

/// Whether this engine was started with a camera or a microphone of the tests.
pub fn started_with_test_devices() -> bool {
    let named = |var| std::env::var(var).is_ok_and(|v| v.contains("synthetic"));
    named("NBE_CAMERAS") || named("NBE_MICS")
}

impl Default for Devices {
    fn default() -> Self {
        Self::with_test_devices(started_with_test_devices())
    }
}

impl Devices {
    pub(crate) fn with_test_devices(test_devices: bool) -> Self {
        Self {
            inner: Mutex::default(),
            test_devices,
        }
    }

    /// The device `input` is to have, as it was asked for.
    fn asked(inner: &Inner, input: &str, as_started: &str) -> String {
        let set = inner.set.get(input).and_then(|s| s.device.as_deref());
        match set.unwrap_or(as_started) {
            "default" => AUTO.to_string(),
            asked => asked.to_string(),
        }
    }

    /// What is to be done so that `input` has its device, and note it as
    /// done. `as_started` is the engine's own setting for it.
    pub fn step(&self, input: &str, as_started: &str) -> Step {
        let mut inner = self.inner.locked();
        let asked = Self::asked(&inner, input, as_started);
        let line = inner.lines.get(input).cloned();
        let running = line.as_ref().and_then(|l| l.running.clone());
        // What runs, if it is still connected.
        let alive = running.clone().filter(|r| {
            let known = inner.connected.as_ref();
            r == AUTO || known.is_none_or(|c| c.find(input, r).is_some())
        });
        let device = match (asked.as_str(), &inner.connected) {
            (NONE, _) => None,
            (AUTO, None) => Some(AUTO.to_string()),
            (AUTO, Some(c)) => alive
                .clone()
                .or_else(|| c.of(input).1.cloned())
                .or_else(|| c.of(input).0.first().map(|d| d.id.clone()))
                .or(Some(AUTO.to_string())),
            (id, None) => Some(id.to_string()),
            (id, Some(c)) => Some(c.find(input, id).unwrap_or(id.to_string())),
        };
        let there = match (&device, &inner.connected) {
            (Some(d), _) if is_synthetic(d) => self.test_devices,
            (Some(d), Some(c)) if d == AUTO => !c.of(input).0.is_empty(),
            (Some(d), Some(c)) => c.find(input, d).is_some(),
            _ => true,
        };
        let (state, step) = match &device {
            None => (InputState::Off, Step::Stop),
            // What it has until the chosen one is there goes on.
            Some(_) if !there && alive.is_some() => (InputState::Unplugged, Step::Stay),
            Some(_) if !there => (InputState::Unplugged, Step::Stop),
            Some(_) if running == device => (InputState::On, Step::Stay),
            Some(id) => match &line {
                // Being opened already, or known not to start.
                Some(l) if l.device == device && l.state == InputState::Opening => {
                    return Step::Stay
                }
                Some(l) if l.device == device && l.state == InputState::Failed => {
                    return Step::Stay
                }
                _ if running.is_some() => (InputState::Opening, Step::Change(id.clone())),
                _ => (InputState::Opening, Step::Open(id.clone())),
            },
        };
        let running = if step == Step::Stop { None } else { running };
        inner.lines.insert(
            input.to_string(),
            Line {
                device,
                state,
                reason: None,
                running,
            },
        );
        step
    }

    /// Whether `input` still waits for `device`: the operator may have chosen
    /// another while it was being opened.
    pub fn awaits(&self, input: &str, device: &str) -> bool {
        let inner = self.inner.locked();
        inner
            .lines
            .get(input)
            .is_some_and(|l| l.state == InputState::Opening && l.device.as_deref() == Some(device))
    }

    /// `device` was opened for `input`, or it would not start.
    pub fn opened(&self, input: &str, device: &str, outcome: Result<(), String>) {
        let mut inner = self.inner.locked();
        let Some(line) = inner.lines.get_mut(input) else {
            return;
        };
        match outcome {
            Ok(()) => {
                line.running = Some(device.to_string());
                line.state = InputState::On;
            }
            Err(reason) => {
                line.state = InputState::Failed;
                line.reason = Some(reason);
            }
        }
    }

    /// The show has these cameras and no other.
    pub fn keep_cameras(&self, inputs: &[String]) {
        let mut inner = self.inner.locked();
        let kept = |input: &String| input == MIC || inputs.contains(input);
        inner.lines.retain(|input, _| kept(input));
    }

    /// Every input was let go of: its show has gone.
    pub fn let_go(&self) {
        self.inner.locked().lines.clear();
    }

    /// The operator set `input`. An error, for the operator, names a device
    /// that is not connected: what the input has stays.
    pub fn set(&self, input: &str, setting: InputSetting) -> Result<(), String> {
        let mut inner = self.inner.locked();
        let there = match (setting.device.as_deref(), &inner.connected) {
            (None | Some(AUTO | NONE), _) => true,
            (Some(id), _) if is_synthetic(id) => self.test_devices,
            (Some(id), Some(c)) => c.find(input, id).is_some(),
            (Some(_), None) => true,
        };
        if !there {
            return Err("it is not connected".to_string());
        }
        // One that did not start is tried again when it is chosen again.
        if let Some(line) = inner.lines.get_mut(input) {
            if line.state == InputState::Failed {
                line.device = None;
            }
        }
        inner.set.insert(input.to_string(), setting);
        Ok(())
    }

    /// Everything the operator set, for all inputs at once: with a load, and
    /// after a resync.
    pub fn set_all(&self, settings: BTreeMap<String, InputSetting>) {
        self.inner.locked().set = settings;
    }

    /// How the operator wants the show's microphone to sound.
    pub fn sound(&self) -> nbe_protocol::VoiceSound {
        let inner = self.inner.locked();
        inner.set.get(MIC).map(|s| s.sound).unwrap_or_default()
    }

    pub fn mirrored(&self, input: &str) -> bool {
        self.inner.locked().set.get(input).is_some_and(|s| s.mirror)
    }

    /// What is connected now; whether that is news.
    pub fn connect(&self, connected: Connected) -> bool {
        let mut inner = self.inner.locked();
        let news = inner.connected.as_ref() != Some(&connected);
        for d in connected.cameras.iter().chain(&connected.microphones) {
            inner.names.insert(d.id.clone(), d.name.clone());
        }
        inner.connected = Some(connected);
        news
    }

    /// The show as a camera was turned on or off: how it stands from here on,
    /// and the turn it is.
    pub fn webcam_turned(&self, report: WebcamReport) -> u64 {
        let mut inner = self.inner.locked();
        inner.webcam = report;
        inner.webcam_turn += 1;
        inner.webcam_turn
    }

    /// How it stands now, from the one that was turned on as `turn`; whether
    /// that is still the one there is.
    pub fn webcam_says(&self, turn: u64, report: WebcamReport) -> bool {
        let mut inner = self.inner.locked();
        let current = inner.webcam_turn == turn;
        if current {
            inner.webcam = report;
        }
        current
    }

    /// All of it, for the control plane.
    pub fn frame(&self) -> nbe_protocol::EngineFrame {
        let inner = self.inner.locked();
        let connected = inner.connected.clone().unwrap_or_default();
        let named = |d: &String| d != AUTO;
        nbe_protocol::EngineFrame::Devices {
            v: nbe_protocol::PROTOCOL_VERSION.to_string(),
            cameras: connected.cameras,
            microphones: connected.microphones,
            webcam: inner.webcam.clone(),
            inputs: inner
                .lines
                .iter()
                .map(|(input, l)| InputReport {
                    input: input.clone(),
                    device: l.device.clone().filter(named),
                    name: l.device.as_ref().and_then(|d| inner.names.get(d)).cloned(),
                    state: l.state,
                    runs: l.running.is_some(),
                    reason: l.reason.clone(),
                })
                .collect(),
        }
    }
}

/// Look at what is connected from here on, on a thread of its own, and give
/// `news` every look. The first is waited for, so that a show finds its
/// devices known; not for long, should macOS not answer.
pub fn watch(news: impl Fn(Connected) + Send + 'static) {
    let (looked, first) = std::sync::mpsc::channel();
    let started = std::thread::Builder::new()
        .name("nbe-devices".into())
        .spawn(move || loop {
            news(Connected::now());
            let _ = looked.send(());
            std::thread::sleep(LOOK_EVERY);
        });
    match started {
        Ok(_) => {
            if first.recv_timeout(Duration::from_secs(3)).is_err() {
                tracing::warn!("macOS has not said which cameras and microphones there are");
            }
        }
        Err(e) => {
            tracing::error!(err = %e, "the thread that looks for cameras and microphones did not start")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAM: &str = "camera:main";

    fn device(id: &str) -> InputDevice {
        InputDevice {
            id: id.into(),
            name: format!("The {id}"),
        }
    }

    /// The first of each is the one macOS would give.
    fn connected(cameras: &[&str], microphones: &[&str]) -> Connected {
        Connected {
            cameras: cameras.iter().map(|c| device(c)).collect(),
            microphones: microphones.iter().map(|m| device(m)).collect(),
            default_camera: cameras.first().map(|c| c.to_string()),
            default_microphone: microphones.first().map(|m| m.to_string()),
        }
    }

    fn setting(device: &str) -> InputSetting {
        InputSetting {
            device: Some(device.into()),
            ..InputSetting::default()
        }
    }

    fn open(id: &str) -> Step {
        Step::Open(id.into())
    }

    fn change(id: &str) -> Step {
        Step::Change(id.into())
    }

    fn line(d: &Devices, input: &str) -> (Option<String>, InputState) {
        let nbe_protocol::EngineFrame::Devices { inputs, .. } = d.frame() else {
            unreachable!()
        };
        let l = inputs.into_iter().find(|l| l.input == input).unwrap();
        (l.device, l.state)
    }

    fn is(device: &str, state: InputState) -> (Option<String>, InputState) {
        (Some(device.into()), state)
    }

    #[test]
    fn an_input_nobody_set_has_what_macos_gives_and_keeps_it() {
        let d = Devices::with_test_devices(true);
        assert!(d.connect(connected(&["built-in", "webcam"], &["desk"])));
        assert_eq!(d.step(CAM, "default"), open("built-in"));
        assert_eq!(line(&d, CAM), is("built-in", InputState::Opening));
        assert_eq!(d.step(CAM, "default"), Step::Stay, "it is being opened");
        d.opened(CAM, "built-in", Ok(()));
        assert_eq!(line(&d, CAM), is("built-in", InputState::On));

        // Headphones connect, and macOS makes them its own.
        assert_eq!(d.step(MIC, "default"), open("desk"));
        d.opened(MIC, "desk", Ok(()));
        assert!(d.connect(connected(&["webcam", "built-in"], &["headphones", "desk"])));
        assert_eq!(d.step(MIC, "default"), Step::Stay, "the voice stays");
        assert_eq!(d.step(CAM, "default"), Step::Stay);
        assert_eq!(line(&d, MIC), is("desk", InputState::On));

        // The one it has goes: the next one macOS would give.
        assert!(d.connect(connected(&["webcam", "built-in"], &["headphones"])));
        assert_eq!(d.step(MIC, "default"), change("headphones"));
    }

    #[test]
    fn what_runs_goes_on_until_the_chosen_one_is_there() {
        let d = Devices::with_test_devices(true);
        d.connect(connected(&["built-in", "webcam", "phone"], &[]));
        d.step(CAM, "default");
        d.opened(CAM, "built-in", Ok(()));

        d.set(CAM, setting("webcam")).unwrap();
        assert_eq!(d.step(CAM, "default"), change("webcam"));
        assert!(d.awaits(CAM, "webcam"));
        // Another is chosen meanwhile.
        d.set(CAM, setting("phone")).unwrap();
        assert_eq!(d.step(CAM, "default"), change("phone"));
        assert!(!d.awaits(CAM, "webcam") && d.awaits(CAM, "phone"));
        // And the first one again, which never stopped.
        d.set(CAM, setting("built-in")).unwrap();
        assert_eq!(d.step(CAM, "default"), Step::Stay);
        assert!(!d.awaits(CAM, "phone"));
        assert_eq!(line(&d, CAM), is("built-in", InputState::On));
        // One unplugged while it was being opened does not take it off.
        d.set(CAM, setting("phone")).unwrap();
        assert_eq!(d.step(CAM, "default"), change("phone"));
        d.connect(connected(&["built-in", "webcam"], &[]));
        assert_eq!(d.step(CAM, "default"), Step::Stay);
        assert_eq!(line(&d, CAM), is("phone", InputState::Unplugged));
        d.connect(connected(&["built-in", "webcam", "phone"], &[]));
        assert_eq!(d.step(CAM, "default"), change("phone"));
    }

    #[test]
    fn one_that_does_not_start_is_said_and_tried_again_when_chosen_again() {
        let d = Devices::with_test_devices(true);
        d.connect(connected(&["built-in", "webcam"], &[]));
        d.step(CAM, "default");
        d.opened(CAM, "built-in", Ok(()));
        d.set(CAM, setting("webcam")).unwrap();
        d.step(CAM, "default");
        d.opened(CAM, "webcam", Err("it gives no picture".into()));
        assert_eq!(line(&d, CAM), is("webcam", InputState::Failed));
        assert_eq!(d.step(CAM, "default"), Step::Stay, "not over and over");
        assert_eq!(line(&d, CAM), is("webcam", InputState::Failed));
        let nbe_protocol::EngineFrame::Devices { inputs, .. } = d.frame() else {
            unreachable!()
        };
        assert_eq!(inputs[0].reason.as_deref(), Some("it gives no picture"));
        assert!(inputs[0].runs, "the one before");

        d.set(CAM, setting("webcam")).unwrap();
        assert_eq!(d.step(CAM, "default"), change("webcam"));
        d.opened(CAM, "webcam", Err("again".into()));
        d.set(CAM, setting("built-in")).unwrap();
        assert_eq!(d.step(CAM, "default"), Step::Stay, "it ran all the while");
        assert_eq!(line(&d, CAM), is("built-in", InputState::On));
    }

    #[test]
    fn a_chosen_device_that_is_unplugged_is_waited_for() {
        let d = Devices::with_test_devices(true);
        d.connect(connected(&["built-in", "webcam"], &["desk"]));
        d.set(CAM, setting("webcam")).unwrap();
        d.step(CAM, "default");
        d.opened(CAM, "webcam", Ok(()));

        d.connect(connected(&["built-in"], &["desk"]));
        assert_eq!(d.step(CAM, "default"), Step::Stop, "no other in its place");
        assert_eq!(line(&d, CAM), is("webcam", InputState::Unplugged));
        assert_eq!(d.step(CAM, "default"), Step::Stop, "still");
        let nbe_protocol::EngineFrame::Devices { inputs, .. } = d.frame() else {
            unreachable!()
        };
        assert_eq!(inputs[0].name.as_deref(), Some("The webcam"), "by its name");
        assert!(!inputs[0].runs);
        assert!(!d.connect(connected(&["built-in"], &["desk"])), "no news");

        d.connect(connected(&["built-in", "webcam"], &["desk"]));
        assert_eq!(d.step(CAM, "default"), open("webcam"));
    }

    #[test]
    fn a_device_that_is_not_connected_is_not_taken() {
        let d = Devices::with_test_devices(true);
        // Before the first look every device is taken to be there.
        d.set(CAM, setting("webcam")).unwrap();
        d.connect(connected(&["built-in"], &["desk"]));
        assert_eq!(
            d.set(CAM, setting("phone")),
            Err("it is not connected".to_string())
        );
        d.step(CAM, "default");
        assert_eq!(line(&d, CAM), is("webcam", InputState::Unplugged));
        for fine in [AUTO, "built-in", "synthetic", "synthetic:300"] {
            assert_eq!(d.set(CAM, setting(fine)), Ok(()), "{fine}");
        }
    }

    /// A name in a command, or in what is kept from another day, does not
    /// bring a test's picture into a show, nor wait for as long as it says.
    #[test]
    fn a_test_device_is_only_of_an_engine_started_with_one() {
        let d = Devices::with_test_devices(false);
        for name in ["synthetic", "synthetic:99999999999"] {
            assert!(d.set(CAM, setting(name)).is_err(), "before the first look");
            d.set_all([(CAM.to_string(), setting(name))].into());
            assert_eq!(d.step(CAM, "default"), Step::Stop, "{name}");
        }
        d.connect(connected(&["built-in"], &[]));
        assert!(d.set(CAM, setting("synthetic")).is_err());
        assert_eq!(d.step(CAM, "default"), Step::Stop);
        assert_eq!(
            line(&d, CAM),
            is("synthetic:99999999999", InputState::Unplugged)
        );
    }

    #[test]
    fn a_show_may_have_no_microphone() {
        let d = Devices::with_test_devices(true);
        d.connect(connected(&[], &["desk", "USB desk 2"]));
        assert_eq!(d.step(MIC, NONE), Step::Stop, "started without one");
        assert_eq!(line(&d, MIC), (None, InputState::Off));
        // By a part of its name, as it may be started with.
        assert_eq!(d.step(MIC, "USB"), open("USB desk 2"));
        d.opened(MIC, "USB desk 2", Ok(()));
        assert_eq!(d.step(MIC, "USB"), Step::Stay);
        d.set(MIC, setting(NONE)).unwrap();
        assert_eq!(d.step(MIC, "USB"), Step::Stop);
        assert_eq!(line(&d, MIC), (None, InputState::Off));
    }

    #[test]
    fn with_no_camera_at_all_the_first_that_comes_is_taken() {
        let d = Devices::with_test_devices(true);
        d.connect(connected(&[], &[]));
        assert_eq!(d.step(CAM, "default"), Step::Stop);
        assert_eq!(line(&d, CAM), (None, InputState::Unplugged));
        d.connect(connected(&["webcam"], &[]));
        assert_eq!(d.step(CAM, "default"), open("webcam"));
    }

    #[test]
    fn before_the_first_look_the_device_is_asked_for_by_what_there_is() {
        let d = Devices::with_test_devices(true);
        assert_eq!(d.step(CAM, "default"), open(AUTO));
        d.opened(CAM, AUTO, Ok(()));
        assert_eq!(line(&d, CAM), (None, InputState::On), "not known by name");
        d.connect(connected(&["built-in"], &[]));
        assert_eq!(d.step(CAM, "default"), Step::Stay, "it runs");
        d.step(MIC, NONE);
        d.keep_cameras(&["camera:two".to_string()]);
        let nbe_protocol::EngineFrame::Devices { inputs, .. } = d.frame() else {
            unreachable!()
        };
        let left: Vec<&str> = inputs.iter().map(|i| i.input.as_str()).collect();
        assert_eq!(left, [MIC], "a camera the show no longer has");
    }

    #[test]
    fn a_mirror_is_an_inputs_own() {
        let d = Devices::with_test_devices(true);
        let mirror = InputSetting {
            mirror: true,
            ..InputSetting::default()
        };
        d.set_all([(CAM.to_string(), mirror)].into());
        assert!(d.mirrored(CAM) && !d.mirrored("camera:two"));
        assert_eq!(d.step(CAM, "synthetic"), open("synthetic"), "as started");
        d.set_all(BTreeMap::new());
        assert!(!d.mirrored(CAM));
    }
}
