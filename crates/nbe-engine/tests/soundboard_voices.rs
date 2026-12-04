//! The tick's `soundboardVoices` (the user's ruling of 2026-12-04, GUI PR 4:
//! "sound playing" state for the board): the voices playing now, oldest
//! first, with how far in each is and whether a stop is ramping it out. An
//! empty list when none play. Driven through the real audio driver on the
//! null sink, from the same intents the directive path publishes.

use nbe_engine::audio::{CHANNELS, SAMPLE_RATE};
use nbe_engine::audio_control::AudioCommand;
use nbe_engine::audio_driver::{AudioDriver, NullSink};
use nbe_engine::state::EngineState;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const BLOCK: usize = SAMPLE_RATE as usize / 30;

/// A resident asset of `seconds` of a quiet tone.
fn asset(seconds: f64) -> Arc<Vec<f32>> {
    let frames = (seconds * SAMPLE_RATE as f64) as usize;
    let mut s = Vec::with_capacity(frames * CHANNELS);
    for n in 0..frames {
        let v = 0.1 * (n as f32 * 0.05).sin();
        s.push(v);
        s.push(v);
    }
    Arc::new(s)
}

fn rig() -> (Arc<EngineState>, AudioDriver) {
    let state = Arc::new(EngineState::new(30));
    {
        let mut a = state.audio_assets.lock().unwrap();
        a.insert("whoosh".into(), asset(1.0));
        a.insert("bed_news".into(), asset(60.0));
    }
    state.package_generation.fetch_add(1, Ordering::SeqCst);
    let driver = AudioDriver::new(state.clone(), Box::new(NullSink::new(BLOCK)), 30);
    (state, driver)
}

fn play(state: &EngineState, asset_id: &str) {
    state
        .audio_commands
        .lock()
        .unwrap()
        .push(AudioCommand::Play {
            asset_id: asset_id.into(),
            gain_db: 0.0,
        });
}

fn tick_voices(state: &EngineState) -> serde_json::Value {
    let tick = serde_json::to_value(nbe_engine::telemetry::build_tick(state)).unwrap();
    tick["soundboardVoices"].clone()
}

#[test]
fn no_voice_playing_is_an_empty_list_on_the_tick() {
    let (state, mut driver) = rig();
    for f in 0..5 {
        driver.cycle(f);
    }
    assert_eq!(
        tick_voices(&state),
        serde_json::json!([]),
        "always emitted, empty"
    );
}

#[test]
fn a_voice_is_on_the_tick_from_its_first_block_to_its_end() {
    let (state, mut driver) = rig();
    play(&state, "whoosh");
    driver.cycle(0);
    let v = tick_voices(&state);
    assert_eq!(v.as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v[0]["assetId"], "whoosh");
    assert_eq!(v[0]["durationMs"], 1000);
    assert!(v[0]["playbackId"].as_u64().is_some());
    // Played out (1 s, 30 blocks): gone from the list.
    for f in 1..40 {
        driver.cycle(f);
    }
    assert_eq!(
        tick_voices(&state),
        serde_json::json!([]),
        "a finished voice leaves the list"
    );
}

#[test]
fn the_elapsed_time_follows_on_the_meter_windows_boundary() {
    let (state, mut driver) = rig();
    play(&state, "bed_news");
    driver.cycle(0);
    assert!(
        tick_voices(&state)[0]["elapsedMs"].as_u64().unwrap() <= 34,
        "first block"
    );
    // 45 blocks, 1.5 s: the window closed once (block 30), so the elapsed time
    // read then is about 1 s; never more than played.
    for f in 1..45 {
        driver.cycle(f);
    }
    let elapsed = tick_voices(&state)[0]["elapsedMs"].as_u64().unwrap();
    assert!(
        (900..=1500).contains(&elapsed),
        "republished on the boundary: {elapsed}"
    );
    assert_eq!(tick_voices(&state)[0]["durationMs"], 60_000);
}

#[test]
fn two_voices_oldest_first_and_stop_all_clears_them_within_one_block() {
    let (state, mut driver) = rig();
    play(&state, "bed_news");
    driver.cycle(0);
    play(&state, "whoosh");
    driver.cycle(1);
    let v = tick_voices(&state);
    let ids: Vec<&str> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["assetId"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        ["bed_news", "whoosh"],
        "oldest first, at once (not on the window)"
    );
    assert_eq!(v[0]["durationMs"], 60_000);
    assert!(
        v[0].get("stopping").is_none(),
        "no stopping flag: no tick could show one"
    );

    // A stop's 10 ms ramp ends both inside the next 33 ms block.
    state
        .audio_commands
        .lock()
        .unwrap()
        .push(AudioCommand::StopAll);
    driver.cycle(2);
    assert_eq!(
        tick_voices(&state),
        serde_json::json!([]),
        "stop-all empties the list in one block"
    );
}

#[test]
fn an_older_engines_tick_without_the_field_still_parses() {
    let (state, _driver) = rig();
    let mut tick = serde_json::to_value(nbe_engine::telemetry::build_tick(&state)).unwrap();
    tick.as_object_mut().unwrap().remove("soundboardVoices");
    let back: nbe_protocol::EngineFrame = serde_json::from_value(tick).expect("defaulted on read");
    let again = serde_json::to_value(back).unwrap();
    assert_eq!(again["soundboardVoices"], serde_json::json!([]));
}
