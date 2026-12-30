//! A take has a track for each part of the show beside the whole of it
//! (v0.4.46 row 91): what the graph gives each part's tap, and what is in the
//! file.
//!
//! The first two tests need no encoder and no clock. The last makes a real
//! take and reads it with ffprobe and ffmpeg; without them it says SKIP.

#[path = "common/ffmpeg_tools.rs"]
mod ffmpeg_tools;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use nbe_engine::audio::{AudioGraph, BusId, Source};
use nbe_engine::record::{AudioTap, PartOf, RecordMsg, RecordSession};

const RATE: i64 = 48_000;
/// A tenth of a second.
const BLOCK: usize = 4_800;

fn tone(hz: f32, amplitude: f32) -> Vec<Source> {
    vec![Source::Tone { hz, amplitude }]
}

fn parts() -> Vec<(PartOf, String)> {
    [
        (PartOf::Bus(BusId::Mic), "Microphone"),
        (PartOf::Bus(BusId::Music), "Music"),
        (PartOf::Guest("g1".into()), "Ana"),
        (PartOf::OtherGuests, "Other guests"),
    ]
    .map(|(of, title)| (of, title.to_string()))
    .into()
}

/// Where a part's sound begins and all of it, which must be of one piece.
fn all(tap: &AudioTap) -> Option<(i64, Vec<f32>)> {
    let segments = tap.drain_segments();
    assert!(segments.len() <= 1, "one piece, not {}", segments.len());
    let (at, samples) = segments.into_iter().next()?;
    Some((at.expect("placed"), samples))
}

/// How loud `hz` is in the left of `stereo`, as a tone's amplitude.
fn level(stereo: &[f32], hz: f32) -> f32 {
    let lefts: Vec<f32> = stereo.iter().step_by(2).copied().collect();
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (n, v) in lefts.iter().enumerate() {
        let at = std::f64::consts::TAU * f64::from(hz) * n as f64 / RATE as f64;
        re += f64::from(*v) * at.cos();
        im -= f64::from(*v) * at.sin();
    }
    (2.0 * re.hypot(im) / lefts.len() as f64) as f32
}

#[test]
fn each_part_is_what_it_gave_the_show_and_no_more() {
    let mut graph = AudioGraph::new(30);
    graph.set_source(BusId::Mic, tone(400.0, 0.2));
    graph.set_source(BusId::Music, tone(1_000.0, 0.2));
    // No part is asked for: it is in the whole alone.
    graph.set_source(BusId::Sfx, tone(3_000.0, 0.2));
    graph.bus_mut(BusId::Music).set_gain_db(-6.0, 0.0);
    for (guest, hz) in [("g1", 500.0), ("g2", 700.0), ("g3", 900.0)] {
        graph.upsert_guest(guest, tone(hz, 0.1));
    }
    let tap = Arc::new(AudioTap::new().with_parts(parts()));
    graph.set_record_tap(tap.clone());
    let mut out = vec![0.0; BLOCK * 2];
    // The first block has the ramps in it.
    for n in 0..4 {
        graph.render_at(&mut out, n * BLOCK as i64);
    }
    let (_, whole) = all(&tap).expect("the whole");
    let of = |whose: PartOf| {
        let (at, samples) = all(tap.of(&whose).expect("it has a tap")).expect("it sounds");
        assert_eq!((at, samples.len()), (0, 8 * BLOCK), "{whose:?}");
        samples[2 * BLOCK..].to_vec()
    };
    let mic = of(PartOf::Bus(BusId::Mic));
    let music = of(PartOf::Bus(BusId::Music));
    let ana = of(PartOf::Guest("g1".into()));
    let others = of(PartOf::OtherGuests);
    for (name, part, hz, want) in [
        ("the microphone", &mic, 400.0, 0.2),
        ("music, by its fader", &music, 1_000.0, 0.1),
        ("Ana", &ana, 500.0, 0.1),
        ("one other guest", &others, 700.0, 0.1),
        ("another", &others, 900.0, 0.1),
    ] {
        let got = level(part, hz);
        assert!((got - want).abs() < 0.01, "{name}: {got} of {want}");
    }
    for hz in [400.0, 500.0, 700.0, 900.0, 1_000.0, 3_000.0] {
        assert!(level(&whole[2 * BLOCK..], hz) > 0.05, "{hz} in the whole");
        let alone = [(&mic, 400.0), (&music, 1_000.0), (&ana, 500.0)];
        for (part, own) in alone.iter().filter(|(_, own)| *own != hz) {
            let got = level(part, hz);
            assert!(got < 0.001, "{hz} in the part of {own}: {got}");
        }
        if hz != 700.0 && hz != 900.0 {
            assert!(level(&others, hz) < 0.001, "{hz} among the others");
        }
    }
}

#[test]
fn a_part_that_is_muted_or_gives_nothing_is_silent() {
    let mut graph = AudioGraph::new(30);
    graph.set_source(BusId::Mic, tone(400.0, 0.2));
    graph.bus_mut(BusId::Mic).set_muted(true, 0.0);
    let tap = Arc::new(AudioTap::new().with_parts(parts()));
    graph.set_record_tap(tap.clone());
    let mut out = vec![0.0; BLOCK * 2];
    for n in 0..2 {
        graph.render_at(&mut out, n * BLOCK as i64);
    }
    let (_, mic) = all(tap.of(&PartOf::Bus(BusId::Mic)).unwrap()).expect("muted, and there");
    let last = mic[2 * BLOCK..].iter().fold(0.0f32, |p, v| p.max(v.abs()));
    assert_eq!(last, 0.0, "what you muted is in no track");
    for quiet in [PartOf::Bus(BusId::Music), PartOf::OtherGuests] {
        assert!(all(tap.of(&quiet).unwrap()).is_none(), "{quiet:?}");
    }
}

/// The whole show muted: its parts are kept nowhere either, and the captions
/// hear nothing of the microphone.
#[test]
fn a_show_that_is_muted_is_in_no_track_and_in_no_caption() {
    let mut graph = AudioGraph::new(30);
    graph.set_source(BusId::Mic, tone(400.0, 0.2));
    graph.set_source(BusId::Music, tone(1_000.0, 0.2));
    graph.upsert_guest("g1", tone(500.0, 0.1));
    graph.upsert_guest("g2", tone(700.0, 0.1));
    let tap = Arc::new(AudioTap::new().with_parts(parts()));
    let words = Arc::new(AudioTap::new());
    graph.set_record_tap(tap.clone());
    graph.set_voice_tap(Some(words.clone()));
    let mut out = vec![0.0; BLOCK * 2];
    graph.render_at(&mut out, 0);
    graph.bus_mut(BusId::Master).set_muted(true, 10.0);
    graph.render_at(&mut out, BLOCK as i64);
    graph.render_at(&mut out, 2 * BLOCK as i64);
    graph.bus_mut(BusId::Master).set_muted(false, 10.0);
    graph.render_at(&mut out, 3 * BLOCK as i64);
    graph.render_at(&mut out, 4 * BLOCK as i64);
    let mut kept = vec![("the captions".to_string(), all(&words))];
    kept.extend(tap.parts().iter().map(|p| (p.title.clone(), all(&p.tap))));
    for (title, sound) in kept {
        let (_, sound) = sound.expect("it sounds");
        let loudest = |from: usize, to: usize| {
            let part = &sound[2 * from..2 * to];
            part.iter().fold(0.0f32, |p, v| p.max(v.abs()))
        };
        assert!(loudest(0, BLOCK) > 0.05, "{title}, before");
        // The mute takes 10 ms, 480 frames.
        assert_eq!(loudest(BLOCK + 480, 3 * BLOCK), 0.0, "{title}, muted");
        assert!(loudest(4 * BLOCK, 5 * BLOCK) > 0.05, "{title}, after");
    }
}

/// A frame whose content changes every frame, so each encodes to a real unit.
fn picture(i: u64, w: u32, h: u32) -> Vec<u8> {
    let shade = |n: u32| (n.wrapping_add(i as u32 * 7) % 256) as u8;
    (0..w * h)
        .flat_map(|p| [shade(p % w), shade(p / w), shade(p), 255])
        .collect()
}

fn run(tool: &Path, args: &[&str], file: &Path, rest: &[&str]) -> Vec<u8> {
    let made = Command::new(tool)
        .args(["-v", "error"])
        .args(args)
        .arg(file)
        .args(rest)
        .output()
        .expect("it runs");
    let said = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{args:?}: {said}");
    made.stdout
}

#[test]
fn a_take_has_a_named_track_for_each_part_as_long_as_the_whole() {
    const FPS: u32 = 30;
    let tools = (ffmpeg_tools::ffprobe(), ffmpeg_tools::ffmpeg());
    let (Some(ffprobe), Some(ffmpeg)) = tools else {
        eprintln!("SKIP: no ffprobe or no ffmpeg");
        return;
    };
    if !nbe_engine::record::session::encoder_available() {
        eprintln!("SKIP: no hardware H.264 encoder on this machine");
        return;
    }
    // Three seconds from master frame 10. Ana speaks in the second alone, the
    // microphone all through, the whole is both; no music, no other guest.
    let (first, frames) = (10u64, 90u64);
    let start = first as i64 * RATE / i64::from(FPS);
    let tap = Arc::new(AudioTap::new().with_parts(parts()));
    let sound = |hz: f32, from: i64, seconds: i64| -> (i64, Vec<f32>) {
        let one = |n: i64| {
            let at = (from + n) as f64 * f64::from(hz) * std::f64::consts::TAU / RATE as f64;
            [0.1 * at.sin() as f32; 2]
        };
        (from, (0..seconds * RATE).flat_map(one).collect())
    };
    let (_, mic) = sound(400.0, start, 3);
    let (later, ana) = sound(1_000.0, start + RATE, 1);
    let mut whole = mic.clone();
    for (n, v) in ana.iter().enumerate() {
        whole[2 * RATE as usize + n] += v;
    }
    tap.of(&PartOf::Bus(BusId::Mic))
        .unwrap()
        .push_at(&mic, start);
    tap.of_guest("g1").unwrap().push_at(&ana, later);
    tap.push_at(&whole, start);

    let dir = tempfile::tempdir().expect("a folder");
    let skipped = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let (w, h) = (640, 360);
    let mut session = RecordSession::open(
        dir.path(),
        "partshow",
        "ep01",
        "20261229T000000Z",
        w,
        h,
        FPS,
        tap,
        skipped,
    )
    .expect("the take opens");
    let tx = session.frame_sender();
    for f in first..first + frames {
        tx.send(RecordMsg::Frame {
            rgba: picture(f, w, h),
            frame: Some(f),
        })
        .expect("the record thread takes the frame");
    }
    drop(tx);
    let file = session
        .stop_and_finish(Duration::from_secs(30))
        .expect("the take finishes");

    let read = run(&ffprobe, &["-show_streams", "-of", "json"], &file, &[]);
    let read: serde_json::Value = serde_json::from_slice(&read).expect("JSON");
    let streams = read["streams"].as_array().expect("streams");
    let sounds: Vec<_> = streams
        .iter()
        .filter(|s| s["codec_type"] == "audio")
        .collect();
    let titles: Vec<_> = sounds
        .iter()
        .map(|s| s["tags"]["handler_name"].as_str().unwrap_or("none"))
        .collect();
    let want = [
        "The whole show",
        "Microphone",
        "Music",
        "Ana",
        "Other guests",
    ];
    assert_eq!(titles, want);
    let on: Vec<_> = sounds
        .iter()
        .map(|s| s["disposition"]["default"].as_i64())
        .collect();
    assert_eq!(
        on,
        [Some(1), Some(0), Some(0), Some(0), Some(0)],
        "a player plays the whole"
    );
    let long: Vec<_> = sounds.iter().map(|s| s["duration"].as_str()).collect();
    assert!(
        long.iter().all(|l| l.is_some() && *l == long[0]),
        "{long:?}"
    );

    let track = |n: usize| -> Vec<f32> {
        let map = format!("0:a:{n}");
        let rest = ["-map", &map, "-f", "f32le", "-"];
        let bytes = run(&ffmpeg, &["-i"], &file, &rest);
        let (samples, _) = bytes.as_chunks::<4>();
        samples.iter().map(|b| f32::from_le_bytes(*b)).collect()
    };
    let second = |samples: &[f32], n: usize| {
        // The middle half of it: AAC smears an edge.
        let rate = RATE as usize;
        samples[2 * n * rate + rate / 2..][..rate].to_vec()
    };
    let has = |samples: &[f32], n, hz| level(&second(samples, n), hz) > 0.08;
    let [whole, mic, music, ana, others] = [0, 1, 2, 3, 4].map(track);
    for n in 0..3 {
        assert!(
            has(&mic, n, 400.0) && !has(&mic, n, 1_000.0),
            "microphone, {n}"
        );
        assert!(has(&whole, n, 400.0), "the whole has the microphone, {n}");
        assert_eq!(
            has(&whole, n, 1_000.0),
            n == 1,
            "and Ana when they speak, {n}"
        );
        assert_eq!(has(&ana, n, 1_000.0), n == 1, "Ana, {n}");
        assert!(!has(&ana, n, 400.0), "and nobody else, {n}");
    }
    for (title, quiet) in [("music", music), ("other guests", others)] {
        let loudest = quiet.iter().fold(0.0f32, |p, v| p.max(v.abs()));
        assert!(loudest < 0.001, "{title}: {loudest}");
    }
}
