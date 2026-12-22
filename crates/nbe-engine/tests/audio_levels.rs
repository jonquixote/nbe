//! The fast levels (SPEC v0.4.46 row 26): what a meter moves with. Ten times
//! a second the channel takes every bus's peak since it last took them; the
//! audio thread hands each block's peaks over without ever waiting for it.

use std::sync::Arc;

use nbe_engine::analyzer::FFT_N;
use nbe_engine::audio::{db_to_linear, BusId, Source};
use nbe_engine::audio_driver::{AudioDriver, NullSink};
use nbe_engine::channel::levels_frame;
use nbe_engine::state::EngineState;
use nbe_protocol::EngineFrame;

const HOUSE_RATE: u32 = 30;
const BLOCK: usize = 48_000 / HOUSE_RATE as usize;

fn driver() -> (Arc<EngineState>, AudioDriver) {
    let state = Arc::new(EngineState::new(HOUSE_RATE));
    let driver = AudioDriver::new(state.clone(), Box::new(NullSink::new(BLOCK)), HOUSE_RATE);
    (state, driver)
}

fn tone(driver: &mut AudioDriver, db: f32) {
    driver.graph.set_source(
        BusId::Sfx,
        vec![Source::Tone {
            hz: 1000.0,
            amplitude: db_to_linear(db),
        }],
    );
}

/// The next frame's `sfx`, or `None` where there is no frame.
fn sfx(state: &EngineState) -> Option<f64> {
    match levels_frame(state)? {
        EngineFrame::AudioLevels { bus_peak_dbfs, .. } => bus_peak_dbfs.get("sfx").copied(),
        other => panic!("a levels frame, got {other:?}"),
    }
}

/// A meter window is a second long; a level is there after one block, and
/// falls in the next frame once the sound has stopped.
#[test]
fn a_level_is_heard_within_a_block_and_falls_as_soon() {
    let (state, mut driver) = driver();
    tone(&mut driver, -6.0);
    driver.cycle(0);
    let heard = sfx(&state).expect("one block is enough");
    assert!((heard - -6.0).abs() < 1.5, "the tone: {heard:.1} dBFS");

    driver.graph.set_source(BusId::Sfx, Vec::new());
    driver.cycle(1);
    let after = sfx(&state).expect("a silent block is a level too");
    assert!(after < -60.0, "it fell at once: {after:.1} dBFS");
    assert_eq!(sfx(&state), None, "no block since: nothing to say");
}

/// Three blocks between two frames: the loudest of them, not the last.
#[test]
fn a_frame_carries_the_loudest_block_since_the_last() {
    let (state, mut driver) = driver();
    driver.cycle(0);
    tone(&mut driver, -6.0);
    driver.cycle(1);
    driver.graph.set_source(BusId::Sfx, Vec::new());
    driver.cycle(2);
    let heard = sfx(&state).expect("three blocks");
    assert!((heard - -6.0).abs() < 1.5, "the stab: {heard:.1} dBFS");
}

/// The analyzer on: each frame carries the bands of the newest FFT's worth,
/// so a note that has stopped has left it 171 ms later, where the tick's
/// whole second still has it.
#[test]
fn the_spectrum_moves_with_the_sound() {
    fn bands(state: &EngineState) -> Option<Vec<f64>> {
        match levels_frame(state).expect("a frame") {
            EngineFrame::AudioLevels {
                master_spectrum_db, ..
            } => master_spectrum_db,
            other => panic!("a levels frame, got {other:?}"),
        }
    }
    const KHZ: usize = 16; // 1 kHz, `BAND_CENTRES_HZ`
    let (state, mut driver) = driver();
    driver.cycle(0);
    assert_eq!(bands(&state), None, "the analyzer is off");

    state
        .analyzer_on
        .store(true, std::sync::atomic::Ordering::Relaxed);
    tone(&mut driver, -20.0);
    let ffts = FFT_N.div_ceil(BLOCK) as u64;
    for i in 1..=ffts {
        driver.cycle(i);
    }
    let on = bands(&state).expect("on");
    assert_eq!(on.len(), 30);
    assert!((on[KHZ] - -20.0).abs() < 2.0, "the tone: {on:?}");

    driver.graph.set_source(BusId::Sfx, Vec::new());
    for i in 1..=ffts {
        driver.cycle(ffts + i);
    }
    let after = bands(&state).expect("on");
    assert!(after[KHZ] < -60.0, "it is gone: {after:?}");
    let tick = nbe_engine::telemetry::master_spectrum_for_tick(&state).expect("on");
    assert!(tick[KHZ] > -40.0, "its whole second still has it: {tick:?}");
}

/// The channel holds the slot as a block ends: the audio thread renders on
/// (this test would hang if it waited), and what that block heard is in the
/// next frame.
#[test]
fn a_held_slot_delays_a_level_and_loses_none() {
    let (state, mut driver) = driver();
    tone(&mut driver, -6.0);
    {
        let held = state.levels_unread.lock().unwrap();
        driver.cycle(0);
        assert!(held.is_empty(), "nothing was handed over");
    }
    driver.graph.set_source(BusId::Sfx, Vec::new());
    driver.cycle(1);
    let heard = sfx(&state).expect("two blocks");
    assert!((heard - -6.0).abs() < 1.5, "carried over: {heard:.1} dBFS");
    driver.cycle(2);
    let after = sfx(&state).expect("a block");
    assert!(after < -60.0, "carried once: {after:.1} dBFS");
}
