//! SPEC v0.4.46 row 43: a Mac that stands still for a moment does not cost
//! the host their picture, wherever in the frame it stops.
//!
//! The real thing: this process is stopped and let go on by the system while
//! a frame is being drawn. A file of its own, because everything in the
//! process stops.

use nbe_engine::render::RenderLoop;
use nbe_engine::state::EngineState;
use nbe_engine::watchdog::Watchdog;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

const BUDGET: Duration = Duration::from_millis(100);
const WORK: Duration = Duration::from_millis(400);

#[tokio::test]
async fn a_frame_in_which_the_engine_stood_still_puts_no_slate_up() {
    let state = Arc::new(EngineState::new(30));
    let mut render = match RenderLoop::new(state.clone()).await {
        Ok(r) => r,
        Err(e) => panic!("wgpu adapter unavailable; tests must FAIL loudly, not skip: {e}"),
    };
    render.render_frame(0, None);

    // Two seconds of trouble already: with the standstill counted too, the
    // three that put the slate up at the next late frame (§10.3).
    let trouble = |render: &mut RenderLoop| {
        render.watchdog = Watchdog::new(state.clone());
        for missed in [10, 8] {
            render.watchdog.report_frame(missed, BUDGET);
        }
        render.injected_view_delay = Some(WORK);
    };
    trouble(&mut render);
    let me = std::process::id();
    let stops = format!("sleep 0.2; kill -STOP {me}; sleep 1.5; kill -CONT {me}");
    let mut stops = Command::new("sh").args(["-c", &stops]).spawn().expect("sh");
    let report = render.render_frame(1, Some(BUDGET));
    assert!(stops.wait().expect("sh").success());
    let late = report.view_late_by.expect("late, for whoever was watching");
    assert!(
        late > 3 * BUDGET,
        "and the engine stood still in the middle of it: {late:?}"
    );
    let still = report.view_stood_still;
    assert!(
        still >= Duration::from_millis(1_400) && still <= late + BUDGET,
        "it stood still for {still:?} of the frame"
    );
    assert!(render.render_frame(2, Some(BUDGET)).view_late_by.is_some());
    assert!(!state.fallback_active(), "late by {late:?}, and no slate");
    assert_eq!(state.watchdog_trips_total.load(Ordering::SeqCst), 0);

    // As late by its own work, it is a fault as ever (§10.3).
    trouble(&mut render);
    render.injected_view_delay = Some(Duration::from_millis(1_300));
    let late = render.render_frame(3, Some(BUDGET)).view_late_by;
    assert!(late > Some(3 * BUDGET), "{late:?}");
    render.injected_view_delay = Some(WORK);
    render.render_frame(4, Some(BUDGET));
    assert!(state.fallback_active(), "late by {late:?} of its own");
}
