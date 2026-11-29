//! The Preview cannot make the View late (SPEC §10.5; 2026-11-29). The
//! Preview is drawn after the View's submit, and the tick judges a dropped
//! View frame by that submit. Before, the Preview was drawn first, so a
//! Preview stall cost View frames ([CI-read]: main e3d164b's dress, frame 207,
//! preview_finish_ms 32.9 of render_ms 34.1; #236's dress, preview_encode_ms
//! 32.9).

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nbe_engine::render::RenderLoop;
use nbe_engine::state::EngineState;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_preview_stall_longer_than_a_frame_drops_no_view_frame() {
    let state = Arc::new(EngineState::new(30));
    let Ok(mut render) = RenderLoop::new(state.clone()).await else {
        eprintln!("SKIP: no wgpu adapter on this machine");
        return;
    };
    let budget = Duration::from_secs_f64(1.0 / 30.0);
    // A frame of warm-up off the clock, then the clock runs.
    render.render_frame(0, None);
    state.start_clock();
    // Every Preview frame stalls 50 ms, longer than the 33 ms frame.
    render.injected_preview_delay = Some(Duration::from_millis(50));
    for _ in 0..6 {
        // Start each tick on its frame's boundary, as the loop does.
        let f = state.master_frame().unwrap_or(0) + 1;
        let at = state.frame_boundary(f).expect("the clock runs");
        if let Some(rest) = at.checked_duration_since(Instant::now()) {
            tokio::time::sleep(rest).await;
        }
        nbe_engine::tick::run_tick(&mut render, &state, f, Some(budget)).await;
    }
    assert_eq!(
        state.dropped_frames_total.load(Ordering::SeqCst),
        0,
        "a Preview stall cost View frames"
    );
}
