//! nbe-engine binary (Prompt 03 Step 1): boot config, telemetry subscriber, and
//! the control plane channel. Per prompt constraints: clock state is in an
//! Arc<EngineState>; the clock FSM is derived by MainLoop from directives so
//! other tasks can read state.

use nbe_engine::audio_driver;
use nbe_engine::channel::{self, EngineConfig};
use nbe_engine::render::RenderLoop;
use nbe_engine::state::{EngineState, SharedEngineState, SharedOutgoing};
use std::sync::Arc;

/// The engine has a thread of its own, and the main thread is macOS's: it is
/// there that a process learns of a camera plugged in or unplugged after it
/// started (v0.4.46 row 39).
fn main() -> anyhow::Result<()> {
    let engine = std::thread::Builder::new()
        .name("nbe-engine".into())
        // As much as a main thread has.
        .stack_size(8 << 20)
        .spawn(|| {
            let run = || tokio::runtime::Runtime::new()?.block_on(engine());
            // Nobody waits for this thread: how it ends is how the engine does.
            let code = match std::panic::catch_unwind(run) {
                Ok(Ok(())) => 0,
                Ok(Err(e)) => {
                    eprintln!("Error: {e:?}");
                    1
                }
                Err(_) => 101,
            };
            std::process::exit(code);
        })?;
    #[cfg(target_os = "macos")]
    {
        drop(engine);
        nbe_engine::decode::capture::serve_main_loop()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = engine.join();
        Ok(())
    }
}

async fn engine() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let ctrl =
        std::env::var("NBE_CP_URL").unwrap_or_else(|_| "ws://127.0.0.1:8462/nbe/v0.3".into());
    let token = std::env::var("NBE_RENDER_TOKEN")
        .map_err(|_| anyhow::anyhow!("NBE_RENDER_TOKEN required"))?;
    let house_rate: u32 = std::env::var("NBE_HOUSE_RATE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30);

    let state: SharedEngineState = Arc::new(EngineState::new(house_rate));
    let outgoing: SharedOutgoing = Arc::new(Default::default());

    let cfg = EngineConfig {
        control_plane_url: ctrl,
        token,
        house_rate,
        telemetry_interval_ms: 1000,
    };

    // The audio driver runs on its own task, on the audio cadence — never in
    // the render loop (SPEC §8.9, §7.13). It owns the graph, drains the
    // intents the directive path publishes, and publishes the v0.3.3 audio
    // telemetry fields. Without it the graph is a mechanism nothing drives.
    //
    // Started before the GPU: audio does not depend on wgpu, and a slow or
    // failing device init must not silence the show.
    //
    // The sink is chosen by `NBE_AUDIO_SINK` (the device-audio design record,
    // D7): `device`, the default, opens the default output device on macOS;
    // `null` runs the silent sink, which is what CI and every test harness
    // set. A device that does not open falls back to silence, its reason on
    // the tick's device line (D6). B1: with the outbound queue, so an
    // `audioLevel` crossing reaches the control plane within the block it
    // happened in.
    let sink = audio_driver::sink_choice(std::env::var("NBE_AUDIO_SINK").ok().as_deref());
    let device = sink == audio_driver::SinkChoice::Device;
    let audio = audio_driver::spawn_with_events(state.clone(), house_rate, outgoing.clone(), sink);
    // SPEC v0.4.46 row 47: the Mac stays awake while a show runs.
    nbe_engine::awake::spawn(&state);

    // The render loop runs on its own task, driven by master-clock frame
    // boundaries — not a spin. It renders even while the clock is STOPPED so
    // the operator always has a picture (the fallback slate).
    let mut render = RenderLoop::new(state.clone()).await?;
    // GUI PR 5: the board's Preview thumbnails, only with the flag (off by
    // default; the dress and the soak never set it).
    if let Ok(v) = std::env::var(nbe_engine::thumbs::THUMBS_ENV) {
        match nbe_engine::thumbs::port_from_env(Some(&v)) {
            Some(port) => {
                if let Err(e) = render.enable_thumbs(port, house_rate) {
                    tracing::error!(error = %e, port, "preview thumbnails could not start; running without them");
                }
            }
            None => {
                tracing::warn!(value = %v, "NBE_PREVIEW_THUMBS is not a port; preview thumbnails stay off")
            }
        }
    }
    // 2026-12-19: the board's View thumbnails, by the same rules (off unless
    // set): the View visible on the board with no stream.
    if let Ok(v) = std::env::var(nbe_engine::thumbs::VIEW_THUMBS_ENV) {
        match nbe_engine::thumbs::port_from_env(Some(&v)) {
            Some(port) => {
                if let Err(e) = render.enable_view_thumbs(port, house_rate) {
                    tracing::error!(error = %e, port, "view thumbnails could not start; running without them");
                }
            }
            None => {
                tracing::warn!(value = %v, "NBE_VIEW_THUMBS is not a port; view thumbnails stay off")
            }
        }
    }
    // A test seam for the real binary: `NBE_FORCE_NO_ENCODER=1` makes the
    // encoder probe answer "none", as `record::set_force_no_encoder` does for
    // the crate's tests, so `record.start` and `stream.start` are refused as
    // on a machine without a hardware H.264 encoder. Every machine the
    // operator-signal e2e runs on now has one (CI's runners included), so
    // without this its refused-start leg ran on no real engine. Set before
    // the probe is warmed; announced, never silent.
    if std::env::var("NBE_FORCE_NO_ENCODER").as_deref() == Ok("1") {
        nbe_engine::record::set_force_no_encoder(true);
        tracing::warn!(
            "NBE_FORCE_NO_ENCODER=1: the hardware encoder is reported absent (a test seam)"
        );
    }
    // SPEC §9.6.4 (v0.4.42 row 6): the Preview publish, only with the
    // variable (off by default). A refusal is logged by name and the engine
    // runs on without it.
    if let Ok(url) = std::env::var(nbe_engine::record::preview_publish::PREVIEW_PUBLISH_ENV) {
        if let Err(e) = nbe_engine::record::preview_publish::open(&state, &url, house_rate) {
            tracing::error!(error = %e, "preview publish did not open; running without it");
        }
    }
    // Warm the hardware-encoder probe off the directive path: the first
    // answer opens a real VideoToolbox session (~190 ms), and a positive one
    // is cached for the process (see `record::session::encoder_available`),
    // so `record.start` / `stream.start` never pay it.
    tokio::task::spawn_blocking(nbe_engine::record::encoder_available);
    // v0.4.46 row 39: the cameras and microphones there are, from here on.
    let handler = nbe_engine::directive::DirectiveHandler::new(state.clone(), outgoing.clone());
    nbe_engine::devices::watch(move |connected| handler.on_connected(connected));
    let render_state = state.clone();
    // The render/record loop below hands frames to the dedicated record
    // thread over a bounded channel; the thread owns the hardware encoder
    // across takes, and that handle is !Send (a raw VideoToolbox session
    // pointer) — so the loop runs as a thread-local task on a LocalSet
    // instead of `tokio::spawn` (whose `Send` bound forbids it). No new
    // threads: the set is driven on this thread, and the render
    // budget/deadline path is untouched by the choice of spawner.
    let render_loops = tokio::task::LocalSet::new();
    render_loops.spawn_local(async move {
        // Cadence and tick both live in the library (`nbe_engine::tick`), so
        // tests drive this exact loop. Output costs accumulate into
        // `record_tap_ms` / `stream_tap_ms`, never the render budget: the
        // stream's share of a tick is one bounded `try_send` (the stream
        // thread encodes; the loop never does).
        nbe_engine::tick::run_loop(&mut render, &render_state, house_rate, |_| true).await;
    });

    let engine = render_loops.run_until(channel::run_forever(cfg, state, outgoing));
    if !device {
        // The null sink holds nothing to put back: termination stays the
        // default, untouched.
        engine.await;
        return Ok(());
    }
    // An orderly shutdown closes the device sink, and closing restores the
    // device's prior rate (D1 a). The handlers exist only with a device, so a
    // null-sink engine's termination is unchanged. The exit codes are the
    // signals' own (128 + n), as a default termination would report.
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let code = tokio::select! {
        () = engine => 0,
        _ = terminate.recv() => 143,
        _ = tokio::signal::ctrl_c() => 130,
    };
    audio.stop();
    std::process::exit(code);
}
