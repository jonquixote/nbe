//! Every guest in a file of their own beside the show's recording (SPEC
//! v0.4.46 row 94): as long as the take, their picture and their voice where
//! they were in the show, black and silence where they were not there.
//!
//! The first test makes a real take and reads it with ffprobe and ffmpeg;
//! without them it says SKIP. The rest need no encoder.

#[path = "common/ffmpeg_tools.rs"]
mod ffmpeg_tools;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use nbe_engine::audio::{AudioGraph, Source};
use nbe_engine::live::{FrameMailbox, FramePixels, LiveFrame};
use nbe_engine::record::own::Clock;
use nbe_engine::record::{AudioTap, RecordMsg, RecordSession};

const RATE: usize = 48_000;
const FPS: usize = 30;
/// The sound of one picture.
const BLOCK: usize = RATE / FPS;
const BLUE: [u8; 4] = [160, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [0, 0, 220, 255];

fn run(tool: &Path, args: &[&str]) -> Vec<u8> {
    let made = Command::new(tool).args(["-v", "error"]).args(args).output();
    let made = made.expect("it runs");
    let said = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{args:?}: {said}");
    made.stdout
}

fn frame(bgra: [u8; 4], seq: u64) -> LiveFrame {
    let (width, height) = (1280, 720);
    LiveFrame {
        width,
        height,
        pixels: FramePixels::Packed(bgra.repeat((width * height) as usize)),
        seq,
    }
}

fn tone(hz: f64, from: usize) -> Vec<f32> {
    let one = |n: usize| {
        let at = (from + n) as f64 * hz * std::f64::consts::TAU / RATE as f64;
        [0.2 * at.sin() as f32; 2]
    };
    (0..BLOCK).flat_map(one).collect()
}

fn a_take(dir: &Path, tap: Arc<AudioTap>) -> RecordSession {
    let skipped = Arc::new(AtomicU64::new(0));
    let (episode, began) = ("ep01", "20261230T000000Z");
    RecordSession::open(dir, "own", episode, began, 640, 360, 30, tap, skipped)
        .expect("the take opens")
}

/// What the takes here find on the disk; one test at a time.
fn room(mib: f64) -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    let turn = ONE.lock().unwrap_or_else(|p| p.into_inner());
    nbe_engine::record::thread::set_free_space_override(Some(mib));
    turn
}

/// The mean colour of each picture.
fn pictures(ffmpeg: &Path, file: &Path) -> Vec<[u8; 3]> {
    let rest = [
        "-map",
        "0:v",
        "-vf",
        "fps=30,scale=1:1:flags=area",
        "-pix_fmt",
        "rgb24",
        "-f",
        "rawvideo",
        "-",
    ];
    let args = [&["-i", file.to_str().unwrap()][..], &rest].concat();
    run(ffmpeg, &args).as_chunks::<3>().0.to_vec()
}

fn names(dir: &Path) -> Vec<String> {
    let all = std::fs::read_dir(dir).expect("the folder");
    let mut names: Vec<_> = all
        .map(|f| {
            f.expect("a file")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn a_guest_has_a_file_of_their_own_in_step_with_the_take() {
    let tools = (ffmpeg_tools::ffprobe(), ffmpeg_tools::ffmpeg());
    let (Some(ffprobe), Some(ffmpeg)) = tools else {
        eprintln!("SKIP: no ffprobe or no ffmpeg");
        return;
    };
    if !nbe_engine::record::session::encoder_available() {
        eprintln!("SKIP: no hardware H.264 encoder on this machine");
        return;
    }
    let _turn = room(50_000.0);
    let dir = tempfile::tempdir().expect("a folder");
    let whole = Arc::new(AudioTap::new());
    let mut take = a_take(dir.path(), whole.clone());
    let to_take = take.frame_sender();
    let now = Arc::new(AtomicU64::new(0));
    let clock = || -> Clock {
        let now = now.clone();
        Arc::new(move || Some(now.load(Ordering::SeqCst)))
    };
    // Ana is here all along, and is white while she speaks. Ben comes two
    // seconds into it, and is gone again after two more.
    let (first, last) = (10u64, 190u64);
    let (ana_box, ben_box) = (FrameMailbox::default(), FrameMailbox::default());
    let (ana, ana_voice) = take.guests.of("g1", "Ana", clock()).expect("Ana's");
    ana_box.copy_to(Some(ana));
    let mut ben_voice = None;
    for n in first..=last {
        now.store(n, Ordering::SeqCst);
        if n == 70 {
            let (ben, voice) = take.guests.of("g2", "Ben", clock()).expect("Ben's");
            ben_box.copy_to(Some(ben));
            ben_voice = Some(voice);
        }
        let at = n as usize * BLOCK;
        whole.push_at(&[0.0; 2 * BLOCK], at as i64);
        let speaks = (100..130).contains(&n);
        let voice = if speaks {
            tone(1_000.0, at)
        } else {
            vec![0.0; 2 * BLOCK]
        };
        ana_voice.push_at(&voice, at as i64);
        if let Some(voice) = ben_voice.as_ref().filter(|_| n < 120) {
            voice.push_at(&tone(500.0, at), at as i64);
        }
        if n % 10 == 0 {
            ana_box.publish(frame(if speaks { WHITE } else { BLUE }, n));
            if (70..=110).contains(&n) {
                ben_box.publish(frame(RED, n));
            }
        }
        let shade = (n % 200) as u8;
        let picture = RecordMsg::Frame {
            rgba: [shade, 0, 0, 255].repeat(640 * 360),
            frame: Some(n),
        };
        to_take.send(picture).expect("the take takes it");
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(to_take);
    let lines = take.guests.lines();
    let ended: Vec<_> = lines.iter().map(|l| (&*l.guest_id, &l.ended)).collect();
    assert_eq!(ended, [("g1", &None), ("g2", &None)]);
    let file = take
        .stop_and_finish(Duration::from_secs(30))
        .expect("whole");

    let want = [
        "own_ep01_20261230T000000Z.markers.json",
        "own_ep01_20261230T000000Z.mp4",
        "own_ep01_20261230T000000Z_Ana.mp4",
        "own_ep01_20261230T000000Z_Ben.mp4",
    ];
    assert_eq!(names(dir.path()), want, "and no chapters of their own");
    let of = |name: &str| {
        dir.path()
            .join(format!("own_ep01_20261230T000000Z_{name}.mp4"))
    };
    let tells = |file: &PathBuf| -> serde_json::Value {
        let args = ["-show_streams", "-of", "json", file.to_str().unwrap()];
        serde_json::from_slice(&run(&ffprobe, &args)).expect("JSON")
    };
    let seconds = |stream: &serde_json::Value| -> f64 {
        stream["duration"]
            .as_str()
            .expect("a length")
            .parse()
            .unwrap()
    };
    let long = seconds(&tells(&file)["streams"][0]);
    // Whether a tone is heard in the sound of every picture.
    let sound = |file: &PathBuf, hz: f64| -> Vec<bool> {
        let args = [
            "-i",
            file.to_str().unwrap(),
            "-map",
            "0:a",
            "-ac",
            "1",
            "-f",
            "f32le",
            "-",
        ];
        let bytes = run(&ffmpeg, &args);
        let samples: Vec<f32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        let loud = |part: &[f32; BLOCK]| {
            let (mut re, mut im) = (0.0, 0.0);
            for (n, v) in part.iter().enumerate() {
                let at = std::f64::consts::TAU * hz * n as f64 / RATE as f64;
                re += f64::from(*v) * at.cos();
                im += f64::from(*v) * at.sin();
            }
            2.0 * f64::hypot(re, im) / part.len() as f64 > 0.05
        };
        samples.as_chunks::<BLOCK>().0.iter().map(loud).collect()
    };
    // The pictures or sounds from the first that is so to the last.
    fn span<T>(all: &[T], so: impl Fn(&T) -> bool) -> (usize, usize) {
        let first = all.iter().position(&so).expect("it is there");
        let last = all.iter().rposition(&so).expect("it is there");
        assert!(all[first..=last].iter().all(so), "of one piece");
        (first, last)
    }
    let near = |got: (usize, usize), want: (usize, usize), what: &str| {
        let off = got.0.abs_diff(want.0).max(got.1.abs_diff(want.1));
        assert!(off <= 1, "{what}: {got:?}, not {want:?}");
    };
    for (name, voice) in [("Ana", 1_000.0), ("Ben", 500.0)] {
        let file = of(name);
        let told = tells(&file);
        let (video, audio) = (&told["streams"][0], &told["streams"][1]);
        assert_eq!(
            (&video["width"], &video["height"]),
            (&1280.into(), &720.into())
        );
        assert_eq!(
            audio["tags"]["handler_name"], name,
            "an editor reads whose it is"
        );
        assert_eq!(told["streams"].as_array().map(Vec::len), Some(2));
        for stream in [video, audio] {
            let theirs = seconds(stream);
            assert!((theirs - long).abs() < 0.05, "{name}: {theirs} s of {long}");
        }
        let (seen, heard) = (pictures(&ffmpeg, &file), sound(&file, voice));
        let dark = |p: &[u8; 3]| p.iter().all(|c| *c < 24);
        if name == "Ana" {
            near(
                span(&seen, |p| p.iter().all(|c| *c > 200)),
                (90, 119),
                "white",
            );
            near(span(&heard, |loud| *loud), (90, 119), "her voice");
            let black = seen.iter().filter(|p| dark(p)).count();
            assert_eq!(black, 0, "she was here all along");
        } else {
            // The last picture stands for a second before it is let go.
            near(span(&seen, |p| !dark(p)), (60, 129), "his picture");
            near(span(&heard, |loud| *loud), (60, 109), "his voice");
        }
    }
}

/// Who is there for the first time well into it was not there before.
#[test]
fn a_guest_who_comes_late_is_not_seen_before() {
    let Some(ffmpeg) = ffmpeg_tools::ffmpeg() else {
        eprintln!("SKIP: no ffmpeg");
        return;
    };
    if !nbe_engine::record::session::encoder_available() {
        eprintln!("SKIP: no hardware H.264 encoder on this machine");
        return;
    }
    let _turn = room(50_000.0);
    let dir = tempfile::tempdir().expect("a folder");
    let mut take = a_take(dir.path(), Arc::new(AudioTap::new()));
    let to_take = take.frame_sender();
    let now = Arc::new(AtomicU64::new(0));
    let theirs = FrameMailbox::default();
    for n in 0..=300u64 {
        now.store(n, Ordering::SeqCst);
        if n == 200 {
            let clock = now.clone();
            let clock: Clock = Arc::new(move || Some(clock.load(Ordering::SeqCst)));
            let (pictures, _) = take.guests.of("g1", "Ana", clock).expect("a file");
            theirs.copy_to(Some(pictures));
            theirs.publish(frame(WHITE, n));
        }
        let picture = RecordMsg::Frame {
            rgba: [(n % 200) as u8, 0, 0, 255].repeat(640 * 360),
            frame: Some(n),
        };
        to_take.send(picture).expect("the take takes it");
        std::thread::sleep(Duration::from_millis(8));
    }
    drop(to_take);
    take.stop_and_finish(Duration::from_secs(30))
        .expect("whole");
    let file = dir.path().join("own_ep01_20261230T000000Z_Ana.mp4");
    let seen = pictures(&ffmpeg, &file);
    let white = |p: &[u8; 3]| p.iter().all(|c| *c > 200);
    let from = seen.iter().position(white).expect("they are there");
    assert!(from.abs_diff(200) <= 1, "from {from}");
}

/// Who comes back goes on in their file, and two of one name have two: this
/// Mac's disk does not tell "Ana" from "ANA".
#[test]
fn a_guest_has_one_file_whatever_they_are_called() {
    let _turn = room(50_000.0);
    let dir = tempfile::tempdir().expect("a folder");
    let mut take = a_take(dir.path(), Arc::new(AudioTap::new()));
    let clock = || -> Clock { Arc::new(|| None) };
    let mut tap = |id: &str, name: &str| take.guests.of(id, name, clock()).expect("a file").1;
    let first = tap("g1", "Ana");
    assert!(Arc::ptr_eq(&first, &tap("g1", "Ana, again")), "the same");
    assert!(!Arc::ptr_eq(&first, &tap("g2", "ANA")), "somebody else");
    for (id, name) in [("g3", "ana"), ("g4", "../../é"), ("g5", "")] {
        tap(id, name);
    }
    let called: Vec<_> = take.guests.names();
    assert_eq!(called, ["Ana", "ANA-2", "ana-3", "Guest", "Guest-2"]);
    take.abandon();
    drop(take);
    assert!(
        names(dir.path()).iter().all(|n| !n.contains("Ana")),
        "a take without a picture leaves none"
    );
}

/// Where the disk is short, all of it is the show's own recording's.
#[test]
fn a_guest_has_no_file_where_the_disk_is_short_and_the_reason_is_told() {
    let _turn = room(3_000.0);
    let dir = tempfile::tempdir().expect("a folder");
    let mut take = a_take(dir.path(), Arc::new(AudioTap::new()));
    assert!(take.guests.of("g1", "Ana", Arc::new(|| None)).is_err());
    nbe_engine::record::thread::set_free_space_override(Some(5_000.0));
    let why = |take: &RecordSession| take.guests.lines()[0].ended.clone();
    assert!(why(&take).is_some_and(|w| w.contains("3000 MiB free")));
    assert!(take.guests.of("g1", "Ana", Arc::new(|| None)).is_ok());
    assert_eq!((why(&take), take.guests.lines().len()), (None, 1));
    take.abandon();
}

/// The file has what they said: neither the fader, nor the mute, nor the door
/// that keeps them backstage is in it. The show has none of it.
#[test]
fn a_guests_own_sound_is_from_before_the_shows_hands() {
    let mut graph = AudioGraph::new(30);
    let voice = || {
        vec![Source::Tone {
            hz: 1_000.0,
            amplitude: 0.2,
        }]
    };
    for id in ["g1", "g2"] {
        graph.upsert_guest(id, voice());
    }
    graph.begin_backstage("g1");
    let bus = graph.guest_bus_mut("g2").expect("g2");
    bus.set_gain_db(-40.0, 0.0);
    bus.set_muted(true, 0.0);
    let taps = ["g1", "g2"].map(|id| {
        let tap = Arc::new(AudioTap::new());
        graph.tap_guest(id, tap.clone());
        tap
    });
    let mut out = vec![0.0; 2 * BLOCK];
    let peak = |s: &[f32]| s.iter().fold(0.0f32, |p, v| p.max(v.abs()));
    // The first block has the ramps in it.
    graph.render_at(&mut out, 0);
    graph.render_at(&mut out, BLOCK as i64);
    assert_eq!(peak(&out), 0.0, "nobody hears them");
    for tap in &taps {
        let all = tap.drain_segments();
        let (at, samples) = all.first().expect("it sounds");
        assert_eq!((*at, samples.len()), (Some(0), 4 * BLOCK));
        assert!((peak(samples) - 0.2).abs() < 0.01, "{}", peak(samples));
    }
    // Who calls again goes on in it; with the take it is over.
    graph.remove_guest("g1");
    graph.upsert_guest("g1", voice());
    graph.render_at(&mut out, 2 * BLOCK as i64);
    assert_eq!(taps[0].drain_segments().len(), 1);
    graph.clear_guest_taps();
    graph.render_at(&mut out, 3 * BLOCK as i64);
    assert!(taps
        .iter()
        .skip(1)
        .all(|t| t.end_position() == Some(3 * BLOCK as i64)));
}
