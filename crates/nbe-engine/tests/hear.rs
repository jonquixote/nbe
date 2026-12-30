//! SPEC v0.4.46 row 85, §10.6: what is said into the microphone is written
//! down by a program of its own, each word with its place in the show.
//!
//! The program here is a few lines of shell: it counts what it is given, and
//! says the words it was told to. No sound device, no GPU.

use nbe_engine::audio::{AudioGraph, BusId, Source, CHANNELS, SAMPLE_RATE};
use nbe_engine::hear::{Desk, Hears};
use nbe_engine::record::AudioTap;
use nbe_protocol::HeardWord;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const SECOND: usize = SAMPLE_RATE as usize;

fn program(dir: &tempfile::TempDir, says: &str) -> PathBuf {
    let path = dir.path().join("scribe");
    std::fs::write(&path, format!("#!/bin/sh\n{says}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn wanted() -> Desk {
    let mut desk = Desk::default();
    desk.wanted = true;
    desk
}

/// All the news until `enough`, or for ten seconds.
fn until(
    desk: &Desk,
    enough: impl Fn(&[Hears], &[HeardWord]) -> bool,
) -> (Vec<Hears>, Vec<HeardWord>, usize) {
    let (mut hears, mut words, mut pauses) = (vec![], vec![], 0);
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(10) && !enough(&hears, &words) {
        let news = desk.news.lock().unwrap().take();
        if let Some((now, more, pause)) = news {
            if hears.last() != Some(&now) {
                hears.push(now);
            }
            words.extend(more);
            pauses += usize::from(pause);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    (hears, words, pauses)
}

fn said(tap: &AudioTap, seconds: usize, from: i64) {
    for n in 0..seconds * 10 {
        let block = vec![0.25; SECOND / 10 * CHANNELS];
        tap.push_at(&block, from + (n * SECOND / 10) as i64);
    }
}

#[test]
fn each_word_has_its_place_in_the_show() {
    let dir = tempfile::tempdir().unwrap();
    // It answers once it has two seconds of 16 kHz, and hears half a second in.
    let scribe = program(
        &dir,
        r#"echo '{"on":"ready"}'
head -c 64000 > /dev/null
echo 'a library says something'
echo '{"on":"word","word":"Good","at":8000,"len":4800}'
echo '{"on":"word","word":" even\u0007ing. ","at":16000,"len":3200}'
echo '{"on":"word","word":"never","at":999999999,"len":1}'
echo '{"on":"pause"}'
cat > /dev/null"#,
    );
    let mut desk = Desk::default();
    assert!(desk.sync(true, 30, || Some(scribe.clone())).is_none());
    desk.wanted = true;
    let tap = desk
        .sync(true, 30, || Some(scribe.clone()))
        .expect("it is on");
    let again = desk.sync(true, 30, || panic!("it has one")).unwrap();
    assert!(Arc::ptr_eq(&tap, &again), "and stays on");
    let (hears, ..) = until(&desk, |h, _| h.contains(&Hears::On));
    assert_eq!(hears, [Hears::Starting, Hears::On]);

    said(&tap, 3, 10 * SECOND as i64);
    let (_, words, pauses) = until(&desk, |_, w| w.len() >= 2);
    let word = |word: &str, frame, frames| HeardWord {
        word: word.into(),
        frame,
        frames,
    };
    assert_eq!(words, [word("Good", 315, 9), word("evening.", 330, 6)]);
    assert_eq!(pauses, 1);

    // The show stops: so does it.
    let news = desk.news.clone();
    assert!(desk.sync(false, 30, || None).is_none());
    let ended = Instant::now();
    while news
        .lock()
        .unwrap()
        .take()
        .is_none_or(|n| n.0 != Hears::Off)
    {
        assert!(ended.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn one_that_ends_is_started_again_and_one_that_is_not_there_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let scribe = program(
        &dir,
        r#"echo '{"on":"ready"}'; [ -e "$0.stays" ] && exec sleep 30"#,
    );
    let stays = dir.path().join("scribe.stays");
    let mut desk = wanted();
    desk.sync(true, 30, || None);
    assert_eq!(until(&desk, |h, _| !h.is_empty()).0, [Hears::Missing]);
    desk.sync(true, 30, || Some(scribe));
    // The news say how it is now, not all it has been: what it was between
    // two looks is not in them. That it has ended stands until the next try.
    let (hears, ..) = until(&desk, |h, _| h.contains(&Hears::Stopped));
    assert_eq!(hears.last(), Some(&Hears::Stopped), "{hears:?}");
    std::fs::write(stays, "").unwrap();
    let (hears, ..) = until(&desk, |h, _| h.last() == Some(&Hears::On));
    assert_eq!(hears.last(), Some(&Hears::On), "{hears:?}");
}

/// A program that takes nothing costs the mixer nothing: the microphone goes
/// on into the tap, which loses the oldest.
#[test]
fn one_that_does_not_listen_holds_nothing_up() {
    let dir = tempfile::tempdir().unwrap();
    let scribe = program(&dir, r#"echo '{"on":"ready"}'; sleep 30"#);
    let mut desk = wanted();
    let tap = desk.sync(true, 30, || Some(scribe)).unwrap();
    until(&desk, |h, _| h.contains(&Hears::On));
    let began = Instant::now();
    said(&tap, 60, 0);
    assert!(began.elapsed() < Duration::from_secs(5));
    let ends = Instant::now();
    drop(desk);
    assert!(
        ends.elapsed() < Duration::from_millis(500),
        "nor does ending it"
    );
}

/// What the audience has of the microphone, and nothing else.
#[test]
fn only_what_is_on_the_air_of_the_microphone_is_written_down() {
    let tone = |v: f32| Source::Pcm {
        samples: Arc::new(vec![v; SECOND * CHANNELS]),
        t0: 0,
        round: None,
        gain: 1.0.into(),
    };
    let mut graph = AudioGraph::new(30);
    graph.set_source(BusId::Mic, vec![tone(0.25)]);
    graph.set_source(BusId::Music, vec![tone(0.5)]);
    let tap = Arc::new(AudioTap::new());
    graph.set_voice_tap(Some(tap.clone()));
    let mut at = 0;
    let mut out = vec![0.0; 1_600 * CHANNELS];
    // The last of ten blocks, by when every ramp has ended.
    let mut heard = |graph: &mut AudioGraph| {
        for _ in 0..10 {
            graph.render_at(&mut out, at);
            at += 1_600;
        }
        let (from, all) = tap.drain_segments().pop().unwrap();
        assert_eq!(from, Some(at - 16_000));
        *all.last().unwrap()
    };
    assert_eq!(heard(&mut graph), 0.25);
    graph.bus_mut(BusId::Mic).set_muted(true, 5.0);
    assert_eq!(heard(&mut graph), 0.0, "muted");
    graph.bus_mut(BusId::Mic).set_muted(false, 5.0);
    assert_eq!(heard(&mut graph), 0.25);
}
