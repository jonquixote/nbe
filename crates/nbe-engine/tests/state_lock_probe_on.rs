//! The state-lock probe, on (`NBE_LOCK_TIMING=1`): a forced wait on each of
//! the nine engine state locks is reported, naming the lock, the waiting
//! thread and the last holder; a wait under the threshold is counted, not
//! reported; the line is written after the waiter releases; the lock hands
//! back the same values and the same poisoning as `std::sync::Mutex`.
//!
//! Its own test binary with one test: the probe reads the switch once per
//! process, so the environment is set before any lock is taken.

use nbe_engine::state::EngineState;
use nbe_engine::state_lock::StateMutex;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Captured {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
    fn lines(&self, pat: &str) -> Vec<String> {
        self.text()
            .lines()
            .filter(|l| l.contains(pat))
            .map(str::to_string)
            .collect()
    }
}

/// The engine state under test, so the log writer can look at the locks.
static STATE: OnceLock<&'static EngineState> = OnceLock::new();
/// Wait lines written while any of the nine locks was still held.
static WRITTEN_IN_A_HOLD: AtomicUsize = AtomicUsize::new(0);

/// Whether any of the nine state locks is held right now.
fn any_held(s: &EngineState) -> bool {
    use std::sync::TryLockError::WouldBlock;
    matches!(s.clock.try_lock(), Err(WouldBlock))
        || matches!(s.view_item.try_lock(), Err(WouldBlock))
        || matches!(s.preview_item.try_lock(), Err(WouldBlock))
        || matches!(s.overlays.try_lock(), Err(WouldBlock))
        || matches!(s.graphics.try_lock(), Err(WouldBlock))
        || matches!(s.record_state.try_lock(), Err(WouldBlock))
        || matches!(s.record_session.try_lock(), Err(WouldBlock))
        || matches!(s.record_tap_selection.try_lock(), Err(WouldBlock))
        || matches!(s.stream_session.try_lock(), Err(WouldBlock))
}

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if buf.windows(15).any(|w| w == b"NBE-STATE-LOCK ") {
            if let Some(s) = STATE.get() {
                if any_held(s) {
                    WRITTEN_IN_A_HOLD.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A thread named `holder-<lock>` takes the lock and holds it `hold`; once it
/// holds, a thread named `waiter-<lock>` takes it. Returns what the log held
/// while the waiter still held the lock, and how long the waiter's `lock()`
/// call took from outside (an upper bound on the wait the probe measures).
fn contend<T: Send + 'static>(
    lock: &'static StateMutex<T>,
    hold: Duration,
    log: &Captured,
) -> (String, Duration) {
    let (held_tx, held_rx) = mpsc::channel();
    let holder = std::thread::Builder::new()
        .name(format!("holder-{}", lock.name()))
        .spawn(move || {
            let _g = lock.lock().unwrap();
            held_tx.send(()).unwrap();
            std::thread::sleep(hold);
        })
        .unwrap();
    held_rx.recv().unwrap();
    let log_inside = log.clone();
    let waiter = std::thread::Builder::new()
        .name(format!("waiter-{}", lock.name()))
        .spawn(move || {
            let t = std::time::Instant::now();
            let g = lock.lock().unwrap();
            let outside = t.elapsed();
            // Still holding: the line must not be written yet.
            let inside = log_inside.text();
            drop(g);
            (inside, outside)
        })
        .unwrap();
    holder.join().unwrap();
    waiter.join().unwrap()
}

fn wait_ms(line: &str) -> f64 {
    let after = line.split(" waited ").nth(1).expect("a waited figure");
    after.split(' ').next().unwrap().parse().unwrap()
}

#[test]
fn the_probe_on_reports_each_state_locks_forced_wait_with_lock_waiter_and_holder() {
    std::env::set_var("NBE_LOCK_TIMING", "1");
    std::env::remove_var("NBE_LOCK_TIMING_MS"); // the default, 10 ms
    let log = Captured::default();
    let writer = log.clone();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .with_writer(move || writer.clone())
            .finish(),
    )
    .unwrap();
    assert!(nbe_engine::state_lock::enabled());

    let state: &'static EngineState = Box::leak(Box::new(EngineState::new(30)));
    STATE.set(state).ok().unwrap();

    // Each of the nine: a 150 ms hold gives one line naming that lock, the
    // waiter and the holder; nothing is written while the waiter holds.
    macro_rules! each {
        ($($field:ident),*) => {$(
            let before = log.lines("NBE-STATE-LOCK ").len();
            let (inside, _) = contend(&state.$field, Duration::from_millis(150), &log);
            let lines = log.lines("NBE-STATE-LOCK ");
            assert_eq!(lines.len(), before + 1, "{}: one line for one wait: {lines:#?}", stringify!($field));
            assert_eq!(
                inside.matches("NBE-STATE-LOCK ").count(),
                before,
                "{}: the line is written after the waiter releases, not inside the hold",
                stringify!($field)
            );
            let line = lines.last().unwrap();
            let want = format!("NBE-STATE-LOCK {} waited ", stringify!($field));
            assert!(line.contains(&want), "names the lock: {line}");
            assert!(line.contains(&format!("on thread waiter-{}#", stringify!($field))), "names the waiter: {line}");
            assert!(line.contains(&format!("last holder holder-{}#", stringify!($field))), "names the holder: {line}");
            assert!(line.contains("holding for "), "{line}");
            assert!(line.contains("nbe_state_lock"), "under its target: {line}");
            let ms = wait_ms(line);
            assert!((10.0..2000.0).contains(&ms), "{}: waited {ms} ms for a 150 ms hold", stringify!($field));
        )*};
    }
    each!(
        clock,
        view_item,
        preview_item,
        overlays,
        graphics,
        record_state,
        record_session,
        record_tap_selection,
        stream_session
    );
    assert_eq!(
        WRITTEN_IN_A_HOLD.load(Ordering::SeqCst),
        0,
        "every wait line is written after its lock is released"
    );

    // Under the threshold: counted, not written. The hold is a 3 ms sleep,
    // but a CI runner can stretch it past 10 ms (PR #322's first run: 10.267
    // ms, correctly reported), so the check is on what was measured: a wait
    // the waiter saw end inside 10 ms writes no line, and any line written
    // carries 10 ms or more. Up to five tries for one wait under 10 ms.
    for _ in 0..5 {
        let before = log.lines("NBE-STATE-LOCK ").len();
        let (_, outside) = contend(&state.clock, Duration::from_millis(3), &log);
        let lines = log.lines("NBE-STATE-LOCK ");
        for line in &lines[before..] {
            assert!(
                wait_ms(line) >= 10.0,
                "only a wait at the threshold is written: {line}"
            );
        }
        if outside < Duration::from_millis(10) {
            assert_eq!(
                lines.len(),
                before,
                "a wait under 10 ms ({outside:?}) writes no line: {}",
                log.text()
            );
            break;
        }
    }
    let clock = state.clock.waits();
    assert_eq!(clock.name, "clock");
    assert_eq!(
        clock.waits_at_threshold as usize,
        log.lines("NBE-STATE-LOCK clock waited ").len(),
        "every wait at the threshold is written, and only those"
    );
    assert!(
        clock.waits_1ms >= 1,
        "the 150 ms wait counts at 1 ms or more: {clock:?}"
    );
    assert!(clock.max_wait_ms >= 10.0, "{clock:?}");
    assert!(clock.max_waiter.starts_with("waiter-clock#"), "{clock:?}");
    assert!(clock.max_holder.starts_with("holder-clock#"), "{clock:?}");

    // An uncontended lock and try_lock report nothing.
    let before = log.lines("NBE-STATE-LOCK ").len();
    for _ in 0..1000 {
        drop(state.graphics.lock().unwrap());
        drop(state.record_session.try_lock().unwrap());
    }
    assert_eq!(log.lines("NBE-STATE-LOCK ").len(), before);

    // The summary names every lock and the clock's longest wait.
    let summary = state.lock_wait_summary();
    assert!(
        summary.starts_with("NBE-STATE-LOCK-SUMMARY threshold 10 ms; "),
        "{summary}"
    );
    for name in [
        "clock",
        "view_item",
        "preview_item",
        "overlays",
        "graphics",
        "record_state",
        "record_session",
        "record_tap_selection",
        "stream_session",
    ] {
        assert!(
            summary.contains(&format!("{name} waits>=1ms ")),
            "{name} in {summary}"
        );
    }
    assert!(
        summary.contains("waiting on holder-clock#"),
        "the clock's longest wait names its holder: {summary}"
    );

    // Same values, same poisoning, as std::sync::Mutex.
    *state.view_item.lock().unwrap() = Some("A".into());
    assert_eq!(state.view_item.lock().unwrap().as_deref(), Some("A"));
    let poisoned = std::thread::spawn(|| {
        let _g = state.preview_item.lock().unwrap();
        panic!("poison the lock on purpose");
    })
    .join();
    assert!(poisoned.is_err());
    let err = state.preview_item.lock().expect_err("poisoned, as std");
    assert_eq!(*err.into_inner(), None);
    assert!(matches!(
        state.preview_item.try_lock(),
        Err(std::sync::TryLockError::Poisoned(_))
    ));
}
