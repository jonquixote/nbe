//! SPEC v0.4.46 row 47 (§11.7, Finding R14): the Mac does not fall asleep, nor
//! turn its display off, while a show runs. `pmset -g assertions` is macOS's
//! own word on who keeps it awake.
#![cfg(target_os = "macos")]

use nbe_engine::awake::{needed, spawn};
use nbe_engine::lock::LockExt;
use nbe_engine::state::{EngineState, RecordState, StreamState};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Whether macOS says that this process keeps the display on.
fn kept_awake() -> bool {
    let out = std::process::Command::new("pmset")
        .args(["-g", "assertions"])
        .output()
        .expect("pmset");
    let mine = format!("pid {}(", std::process::id());
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .any(|l| l.contains(&mine) && l.contains("PreventUserIdleDisplaySleep"))
}

fn within_ten_seconds(what: &str, met: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !met() {
        assert!(Instant::now() < end, "waited 10 s: {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_running_show_keeps_the_mac_awake_and_its_end_lets_it_sleep() {
    let state = Arc::new(EngineState::new(30));
    spawn(&state);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!kept_awake(), "an engine with no show leaves the Mac alone");
    for round in ["first", "second"] {
        state.start_clock();
        within_ten_seconds(&format!("the {round} show keeps it awake"), kept_awake);
        state.clock.locked().stop();
        within_ten_seconds(&format!("the {round} show is over"), || !kept_awake());
    }
    state.start_clock();
    within_ten_seconds("a third", kept_awake);
    drop(state);
    within_ten_seconds("the engine is gone", || !kept_awake());
}

#[test]
fn what_is_still_being_finished_needs_it_too() {
    let state = EngineState::new(30);
    assert!(!needed(&state));
    *state.record_state.locked() = RecordState::Recording;
    assert!(needed(&state), "a recording is written to its end");
    *state.record_state.locked() = RecordState::Idle;
    *state.stream_state.locked() = StreamState::Live;
    assert!(needed(&state), "a stream is sent to its end");
    *state.stream_state.locked() = StreamState::Idle;
    assert!(!needed(&state));
}
