//! The audio thread never waits on the compressor's gain-reduction lock (the
//! operator's order of 2026-12-07): with the tick holding it, a cycle returns
//! at once and carries the block's reduction; once free, the next block
//! publishes it, merged by max, so the tick still reads it.

use std::sync::{mpsc, Arc};
use std::time::Duration;

use nbe_engine::audio::{BusId, Source};
use nbe_engine::audio_control::AudioCommand;
use nbe_engine::audio_driver::{AudioDriver, NullSink};
use nbe_engine::compressor::default_settings;
use nbe_engine::state::EngineState;

const HOUSE_RATE: u32 = 30;
const BLOCK: usize = 48_000 / HOUSE_RATE as usize;

#[test]
fn a_held_reduction_lock_is_skipped_and_carried_never_waited_on() {
    let state = Arc::new(EngineState::new(HOUSE_RATE));
    state
        .audio_commands
        .lock()
        .unwrap()
        .push(AudioCommand::SetCompressor {
            settings: default_settings(),
            source: "default",
        });
    let mut driver = AudioDriver::new(state.clone(), Box::new(NullSink::new(BLOCK)), HOUSE_RATE);
    // 10 dB over gentle's -20 dBFS threshold: about 5 dB of reduction.
    driver.graph.set_source(
        BusId::Music,
        vec![Source::Tone {
            hz: 997.0,
            amplitude: 10f32.powf(-10.0 / 20.0) * 2f32.sqrt(),
        }],
    );
    for f in 0..HOUSE_RATE as u64 {
        driver.cycle(f);
    }
    // The tick takes what was published: from here the slot is empty.
    let _ = nbe_engine::telemetry::compressor_reduction_for_tick(&state);

    // The tick holds the lock: the audio thread's cycles must not wait.
    let guard = state.compressor_reduction.lock().unwrap();
    let (tx, rx) = mpsc::channel();
    // One loud block while held, then 1.5 s of silence, still held: the
    // compressor releases to nothing, so only the carry still knows the
    // loud block's reduction.
    let worker = std::thread::spawn(move || {
        driver.cycle(100);
        driver.graph.set_source(BusId::Music, Vec::new());
        for f in 1..45u64 {
            driver.cycle(100 + f);
        }
        tx.send(driver.gr_publish_skips).unwrap();
        driver
    });
    let skips = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the audio cycles returned while the tick held the lock: they never wait");
    assert_eq!(skips, 45, "each held block was carried, not published");
    assert_eq!(guard.0, None, "nothing was written under the tick's hold");
    drop(guard);

    let mut driver = worker.join().unwrap();
    driver.cycle(200);
    let gr = nbe_engine::telemetry::compressor_reduction_for_tick(&state);
    assert!(
        gr > 4.0 && gr < 6.0,
        "the loud held block's reduction reaches the tick, carried: {gr:.2} dB"
    );
    assert_eq!(driver.gr_publish_skips, 45, "the free lock is taken");
    driver.cycle(201);
    let after = nbe_engine::telemetry::compressor_reduction_for_tick(&state);
    assert!(after < 0.5, "carried once, then cleared: {after:.2} dB");
}
