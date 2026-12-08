//! The state-lock probe, off (`NBE_LOCK_TIMING` unset): the same forced wait
//! as `state_lock_probe_on.rs` writes nothing and counts nothing, and the
//! summary says the probe is off. CI sets `NBE_LOCK_TIMING=1` for every job,
//! so this binary clears it before any lock is taken.
//!
//! Its own test binary with one test: the probe reads the switch once per
//! process.

use nbe_engine::state::EngineState;
use std::io::Write;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_probe_off_writes_and_counts_nothing_for_the_same_forced_wait() {
    std::env::remove_var("NBE_LOCK_TIMING");
    std::env::set_var("NBE_LOCK_TIMING_MS", "0"); // would report every wait if on
    let log = Captured::default();
    let writer = log.clone();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .finish(),
    )
    .unwrap();
    assert!(!nbe_engine::state_lock::enabled());

    let state: &'static EngineState = Box::leak(Box::new(EngineState::new(30)));
    let (held_tx, held_rx) = mpsc::channel();
    let holder = std::thread::Builder::new()
        .name("holder-clock".into())
        .spawn(move || {
            let _g = state.clock.lock().unwrap();
            held_tx.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(150));
        })
        .unwrap();
    held_rx.recv().unwrap();
    let t = std::time::Instant::now();
    let waiter = std::thread::Builder::new()
        .name("waiter-clock".into())
        .spawn(move || drop(state.clock.lock().unwrap()))
        .unwrap();
    holder.join().unwrap();
    waiter.join().unwrap();
    assert!(
        t.elapsed() >= Duration::from_millis(10),
        "the waiter did wait"
    );

    let text = String::from_utf8_lossy(&log.0.lock().unwrap()).into_owned();
    assert!(
        !text.contains("NBE-STATE-LOCK"),
        "off writes no line: {text}"
    );
    let clock = state.clock.waits();
    assert_eq!(
        (clock.waits_1ms, clock.waits_at_threshold, clock.max_wait_ms),
        (0, 0, 0.0),
        "off counts nothing: {clock:?}"
    );
    assert_eq!(
        state.lock_wait_summary(),
        "NBE-STATE-LOCK-SUMMARY probe off (NBE_LOCK_TIMING is not 1)"
    );
}
