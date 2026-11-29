//! The frame-start device poll runs only while a thread waits on a draw
//! (2026-11-29). With nobody waiting it fired no flag anyone needed, and on CI
//! one held the render thread 40.5 ms ([CI-read], #241's dress, step 5,
//! before any take). The heartbeat still advances every frame, so a waiter
//! can tell a drawing render thread from a stopped one.

use std::sync::atomic::Ordering;
use std::time::Duration;

use nbe_engine::record::{AwaitDraw, DrawDone, DRAW_WAIT};
use nbe_engine::render::RenderLoop;
use nbe_engine::state::EngineState;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_render_thread_polls_only_while_a_draw_is_waited_on() {
    let state = std::sync::Arc::new(EngineState::new(30));
    let Ok(mut render) = RenderLoop::new(state).await else {
        eprintln!("SKIP: no wgpu adapter on this machine");
        return;
    };
    let sync = render.poll_sync();

    // Nobody waits: thirty frames, no poll, and the heartbeat moves.
    for f in 0..30u64 {
        render.render_frame(f, None);
    }
    assert_eq!(
        sync.polls.load(Ordering::Acquire),
        0,
        "no poll while nobody waits"
    );
    assert_eq!(
        sync.frames.load(Ordering::Acquire),
        30,
        "the heartbeat advances every frame"
    );

    // A thread waits on each draw: the render thread polls for it, and every
    // draw is seen done. The Preview is drawn after the View (2026-11-29), and
    // its submit can fire the View's flag before the next frame starts, so
    // the Preview is failed here: only the frame-start poll can fire the flag.
    render.fail_preview = true;
    let (tx, rx) = std::sync::mpsc::channel::<Option<DrawDone>>();
    let consumer = std::thread::spawn(move || {
        let mut seen = 0;
        while let Ok(Some(d)) = rx.recv() {
            assert!(d.wait(DRAW_WAIT), "every draw is seen done");
            seen += 1;
        }
        seen
    });
    for f in 30..60u64 {
        render.render_frame(f, None);
        tx.send(Some(DrawDone::of_view(&render).expect("the View drew")))
            .unwrap();
        std::thread::sleep(Duration::from_millis(33));
    }
    tx.send(None).unwrap();
    let mut f = 60u64;
    while !consumer.is_finished() {
        render.render_frame(f, None);
        f += 1;
        std::thread::sleep(Duration::from_millis(33));
    }
    assert_eq!(consumer.join().unwrap(), 30);
    assert!(
        sync.polls.load(Ordering::Acquire) > 0,
        "the render thread polled while the consumer waited"
    );
    assert_eq!(
        sync.waiters.load(Ordering::Acquire),
        0,
        "every waiter counted itself out"
    );
}
