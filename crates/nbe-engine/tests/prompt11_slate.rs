//! PR #34's fix round — the operator's slate comes down on a take.
//!
//! `view.fallback` holds the slate (`FallbackSource::Held`). The control
//! plane's `take` clears its `fallbackActive`; until this fix the engine kept
//! the slate on air and its tick kept reporting `fallbackActive: true` — a
//! split brain SPEC §13.4.1's take/cut row (take and cut clear the fallback
//! flag) did not describe. One release path per source: `Held` → take/cut
//! (`on_take`), `Watchdog` → the watchdog's recovery (K = 30).
//!
//! Pixels and the engine's own tick, asserted together, through the real
//! render loop and the directives the control plane sends. The control
//! plane's side of the same sequence — its state and its tick against the
//! real engine binary — is `packages/control-plane/src/slate-release.e2e.ts`.
//! GPU required; no adapter fails loudly, as in prompt04.

use nbe_engine::directive::DirectiveHandler;
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, FallbackSource, OutgoingQueue};
use nbe_engine::watchdog::WATCHDOG_CLEAR_AFTER_ON_TIME as K;
use nbe_protocol::{DirectiveFrame, DirectiveKind, EngineFrame, PROTOCOL_VERSION};
use std::sync::Arc;
use std::time::Duration;

const SLATE: [u8; 4] = [12, 200, 90, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const ON_TIME: Duration = Duration::from_secs(5);

/// The watchdog's slate up, by what it hears of a View that draws two pictures
/// a second for more than three (§10.3). That it hears the lateness of the
/// frames themselves is `prompt11_watchdog`'s.
fn watchdog_slate(state: &EngineState, render: &mut RenderLoop) {
    for _ in 0..8 {
        render.watchdog.report_frame(14, Duration::from_millis(33));
    }
    assert!(state.fallback_held_by(FallbackSource::Watchdog));
}

fn directive(
    command: &str,
    sv: u64,
    target: serde_json::Value,
    payload: serde_json::Value,
) -> DirectiveFrame {
    DirectiveFrame {
        v: PROTOCOL_VERSION.into(),
        kind: DirectiveKind::Directive,
        seq: sv,
        state_version: sv,
        command: command.into(),
        target,
        payload,
    }
}

/// A1 is red, A2 is blue, and the slate is neither.
fn make_package(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(64, 32, image::Rgba(SLATE)))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    std::fs::write(dir.join("media/slate.png"), &png).unwrap();
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::json!({
            "manifestVersion": "0.3",
            "network": { "id": "nbe", "name": "T" },
            "show": {
                "id": "s", "title": "T",
                "video": {"width":1920,"height":1080,"frameRate":30,"colorSpace":"rec709"},
                "audio": {"sampleRate":48000,"loudnessTargetLufs":-16,"truePeakDbtp":-1.5},
                "fallbackAssetId": "slate"
            },
            "qualityProfile": "potato",
            "assets": [{ "id": "slate", "kind": "image", "source": "media/slate.png" }],
            "scenes": [
                { "id": "SCN_RED", "elements": [
                    { "id": "fill", "kind": "graphic", "z": 1, "templateId": "t",
                      "fields": { "color": "#ff0000" } }
                ]},
                { "id": "SCN_BLUE", "elements": [
                    { "id": "fill", "kind": "graphic", "z": 1, "templateId": "t",
                      "fields": { "color": "#0000ff" } }
                ]}
            ],
            "rundown": { "id": "R", "items": [
                { "id": "A1", "kind": "sceneRef", "sceneRef": "SCN_RED" },
                { "id": "A2", "kind": "sceneRef", "sceneRef": "SCN_BLUE" }
            ]},
            "control": { "bindings": [] }
        })
        .to_string(),
    )
    .unwrap();
}

/// A loaded engine showing A1, with one on-time warm-up frame rendered (a cold
/// adapter's first frame is the expensive one: CI run 36356479347).
async fn engine() -> (
    tempfile::TempDir,
    Arc<EngineState>,
    DirectiveHandler,
    RenderLoop,
) {
    let dir = tempfile::tempdir().unwrap();
    make_package(dir.path());
    let state = Arc::new(EngineState::new(30));
    let handler = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
    handler
        .apply(&directive(
            "show.load",
            1,
            serde_json::json!({}),
            serde_json::json!({ "packagePath": dir.path().to_string_lossy() }),
        ))
        .await
        .unwrap();
    let mut render = match RenderLoop::new(state.clone()).await {
        Ok(r) => r,
        Err(e) => panic!("wgpu adapter unavailable; tests must FAIL loudly, not skip: {e}"),
    };
    *state.view_item.lock().unwrap() = Some("A1".into());
    assert!(render.render_frame(0, Some(ON_TIME)).view_late_by.is_none());
    (dir, state, handler, render)
}

fn centre_px(bytes: &[u8]) -> [u8; 4] {
    let idx = (((VIEW_H / 2) * VIEW_W + VIEW_W / 2) * 4) as usize;
    [bytes[idx], bytes[idx + 1], bytes[idx + 2], bytes[idx + 3]]
}

fn tick_fallback(state: &EngineState) -> bool {
    match nbe_engine::telemetry::build_tick(state) {
        EngineFrame::EngineTelemetry { fields, .. } => fields.fallback_active,
        other => panic!("expected engineTelemetry, got {other:?}"),
    }
}

/// Render `frame` on time and read the View's centre pixel.
async fn view_at(render: &mut RenderLoop, frame: u64) -> [u8; 4] {
    render.injected_view_delay = None;
    assert!(render
        .render_frame(frame, Some(ON_TIME))
        .view_late_by
        .is_none());
    centre_px(&render.readback_view().await)
}

/// The operator's slate, as the control plane forwards `view.fallback`.
async fn operator_slate(state: &EngineState, handler: &DirectiveHandler, render: &mut RenderLoop) {
    handler
        .apply(&directive(
            "view.fallback",
            2,
            serde_json::json!({}),
            serde_json::json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(
        view_at(render, 1).await,
        SLATE,
        "precondition: the slate is up"
    );
    assert!(state.fallback_held_by(FallbackSource::Held));
    assert!(tick_fallback(state), "precondition: the tick says so");
}

#[tokio::test]
async fn view_fallback_then_take_puts_the_content_back_and_the_tick_agrees() {
    let (_dir, state, handler, mut render) = engine().await;
    assert_eq!(view_at(&mut render, 0).await, RED);
    operator_slate(&state, &handler, &mut render).await;

    // What the control plane forwards for a take: a `view.take` directive whose
    // payload is `resolveTransition`'s output (commands/view.ts) — a cut here.
    handler
        .apply(&directive(
            "view.take",
            3,
            serde_json::json!({ "itemRef": "A2" }),
            serde_json::json!({ "transition": "cut" }),
        ))
        .await
        .unwrap();

    // All three, together: the View shows the content, the engine's slate
    // bit is down, and its tick — what the control plane reads — says so.
    let px = view_at(&mut render, 2).await;
    assert_eq!(
        (px, state.fallback_active(), tick_fallback(&state)),
        (BLUE, false, false),
        "after the take: (View centre pixel, slate on air, tick fallbackActive)"
    );
}

#[tokio::test]
async fn a_cut_releases_the_operators_slate_too() {
    let (_dir, state, handler, mut render) = engine().await;
    operator_slate(&state, &handler, &mut render).await;

    // The engine's own `view.cut` route (§13.4.1's row names both commands;
    // the control plane forwards its cut as `view.take` with a cut
    // transition, which the test above covers).
    handler
        .apply(&directive(
            "view.cut",
            3,
            serde_json::json!({ "itemRef": "A2" }),
            serde_json::json!({}),
        ))
        .await
        .unwrap();
    let px = view_at(&mut render, 2).await;
    assert_eq!(
        (px, state.fallback_active(), tick_fallback(&state)),
        (BLUE, false, false),
        "after the cut: (View centre pixel, slate on air, tick fallbackActive)"
    );
}

#[tokio::test]
async fn a_take_does_not_release_the_watchdogs_slate() {
    let (_dir, state, handler, mut render) = engine().await;

    watchdog_slate(&state, &mut render);

    // New content does not cure lateness: the take leaves the watchdog's
    // slate where it is — its release is the recovery's.
    handler
        .apply(&directive(
            "view.take",
            2,
            serde_json::json!({ "itemRef": "A2" }),
            serde_json::json!({ "transition": "cut" }),
        ))
        .await
        .unwrap();
    assert!(
        state.fallback_held_by(FallbackSource::Watchdog),
        "a take must not release the watchdog's slate"
    );
    for f in 0..K - 1 {
        assert_eq!(
            view_at(&mut render, 2 + f).await,
            SLATE,
            "on-time frame {} of K = {K}: the watchdog's slate stays",
            f + 1
        );
    }
    // The K-th on-time frame is drawn with the slate still up: the watchdog
    // hears a frame's lateness after rendering it, and releases on that
    // report. The frame after shows the take's content.
    assert_eq!(view_at(&mut render, 2 + K).await, SLATE);
    assert!(
        !state.fallback_active() && !tick_fallback(&state),
        "released on the K-th on-time frame's report"
    );
    assert_eq!(
        view_at(&mut render, 3 + K).await,
        BLUE,
        "the next frame shows the take's content"
    );
}

// ---------------------------------------------------------------------------
// PR #34's fix round, release parity: the engine releases the operator's slate
// exactly where the control plane clears `fallbackActive` — take/cut,
// `show.load` (`loadPackage`), and a resync that reports `false`. The
// watchdog's slate is released by none of them.
// ---------------------------------------------------------------------------

/// The snapshot a control plane sends on resync (§5.9.4), A2 on the View.
fn resync(sv: u64, fallback_active: bool) -> DirectiveFrame {
    directive(
        nbe_protocol::command::RESYNC,
        sv,
        serde_json::json!({}),
        serde_json::json!({
            "showState": "RUNNING",
            "viewItem": "A2",
            "viewItemStartFrame": 0,
            "previewItem": null,
            "itemStates": { "A2": "LIVE" },
            "sceneStates": {},
            "visibleOverlays": [],
            "automationHold": false,
            "fallbackActive": fallback_active,
            "stateVersion": sv
        }),
    )
}

fn load(dir: &std::path::Path, sv: u64) -> DirectiveFrame {
    directive(
        "show.load",
        sv,
        serde_json::json!({}),
        serde_json::json!({ "packagePath": dir.to_string_lossy() }),
    )
}

#[tokio::test]
async fn a_resync_reconciles_the_operators_slate_both_ways() {
    let (_dir, state, handler, mut render) = engine().await;

    // `true`: the control plane holds the slate; the engine engages it.
    handler.apply(&resync(2, true)).await.unwrap();
    assert_eq!(
        (
            view_at(&mut render, 1).await,
            state.fallback_held_by(FallbackSource::Held),
            tick_fallback(&state)
        ),
        (SLATE, true, true),
        "a resync reporting true: (View centre pixel, operator's slate held, tick fallbackActive)"
    );

    // `false`: a release the engine missed (a take during an outage) is
    // replayed by the snapshot; the engine lets go.
    handler.apply(&resync(3, false)).await.unwrap();
    assert_eq!(
        (
            view_at(&mut render, 2).await,
            state.fallback_held_by(FallbackSource::Held),
            tick_fallback(&state)
        ),
        (BLUE, false, false),
        "a resync reporting false: (View centre pixel, operator's slate held, tick fallbackActive)"
    );
}

#[tokio::test]
async fn a_show_load_releases_the_operators_slate() {
    let (dir, state, handler, mut render) = engine().await;
    operator_slate(&state, &handler, &mut render).await;

    // As the control plane's `loadPackage` clears `fallbackActive`.
    handler.apply(&load(dir.path(), 3)).await.unwrap();
    let px = view_at(&mut render, 2).await;
    assert_ne!(
        px, SLATE,
        "the new show does not air under the old show's slate"
    );
    assert_eq!(
        (state.fallback_active(), tick_fallback(&state)),
        (false, false),
        "after the load: (slate on air, tick fallbackActive)"
    );
}

#[tokio::test]
async fn a_load_or_a_false_resync_does_not_release_the_watchdogs_slate() {
    let (dir, state, handler, mut render) = engine().await;

    watchdog_slate(&state, &mut render);

    handler.apply(&load(dir.path(), 2)).await.unwrap();
    handler.apply(&resync(3, false)).await.unwrap();
    assert!(
        state.fallback_held_by(FallbackSource::Watchdog) && tick_fallback(&state),
        "neither a load nor a false resync releases the watchdog's slate"
    );
    for f in 0..K - 1 {
        assert_eq!(
            view_at(&mut render, 2 + f).await,
            SLATE,
            "on-time frame {} of K = {K}: the watchdog's slate stays",
            f + 1
        );
    }
    view_at(&mut render, 2 + K).await;
    assert!(
        !state.fallback_active() && !tick_fallback(&state),
        "released by its recovery alone, on the K-th on-time frame's report"
    );
}

#[tokio::test]
async fn a_persisting_render_failure_re_engages_after_any_release() {
    let (dir, state, handler, mut render) = engine().await;
    render.fail_view = true;
    render.render_frame(1, Some(ON_TIME));
    assert!(
        state.fallback_held_by(FallbackSource::Draw),
        "precondition: the failure engaged the slate"
    );

    let releases: [(&str, DirectiveFrame); 3] = [
        (
            "a take",
            directive(
                "view.take",
                2,
                serde_json::json!({ "itemRef": "A2" }),
                serde_json::json!({ "transition": "cut" }),
            ),
        ),
        ("a show.load", load(dir.path(), 3)),
        ("a resync reporting false", resync(4, false)),
    ];
    for (i, (what, d)) in releases.into_iter().enumerate() {
        handler.apply(&d).await.unwrap();
        assert!(
            !state.fallback_active(),
            "{what} released the slate of a View that could not be drawn"
        );
        render.render_frame(2 + i as u64, Some(ON_TIME));
        assert!(
            state.fallback_held_by(FallbackSource::Draw),
            "the View still fails after {what}: the next failed frame re-engages the slate"
        );
    }
}

// ---------------------------------------------------------------------------
// v0.4.46 row 73, the operator's fresh-eyes report of 2026-12-28: "the slate
// can interrupt a healthy show by itself … and after pressing SLATE I can't
// return straight to the scene I was on."
// ---------------------------------------------------------------------------

/// Who the engine's tick says holds the slate.
fn tick_by(state: &EngineState) -> Vec<String> {
    match nbe_engine::telemetry::build_tick(state) {
        EngineFrame::EngineTelemetry { fields, .. } => fields.fallback_by,
        other => panic!("expected engineTelemetry, got {other:?}"),
    }
}

fn slate(sv: u64, on: Option<bool>) -> DirectiveFrame {
    let payload = match on {
        Some(on) => serde_json::json!({ "on": on }),
        None => serde_json::json!({}),
    };
    directive("view.fallback", sv, serde_json::json!({}), payload)
}

#[tokio::test]
async fn the_slate_taken_off_again_shows_the_scene_that_was_on() {
    let (_dir, state, handler, mut render) = engine().await;
    assert!(tick_by(&state).is_empty());
    for (sv, on) in [(2, None), (4, Some(true))] {
        handler.apply(&slate(sv, on)).await.unwrap();
        assert_eq!(view_at(&mut render, sv).await, SLATE);
        assert_eq!(
            state.view_item.lock().unwrap().as_deref(),
            Some("A1"),
            "it is still the View's, under the slate"
        );
        assert_eq!(tick_by(&state), ["held"]);
        handler.apply(&slate(sv + 1, Some(false))).await.unwrap();
        assert_eq!(view_at(&mut render, sv + 1).await, RED, "it is back");
        assert!(!tick_fallback(&state) && tick_by(&state).is_empty());
    }
    // Off when it is not on: nothing.
    handler.apply(&slate(6, Some(false))).await.unwrap();
    assert_eq!(view_at(&mut render, 6).await, RED);
}

#[tokio::test]
async fn the_operators_word_does_not_take_off_the_slate_of_a_mac_that_is_behind() {
    let (_dir, state, handler, mut render) = engine().await;
    watchdog_slate(&state, &mut render);
    handler.apply(&slate(2, None)).await.unwrap();
    assert_eq!(tick_by(&state), ["held", "late"]);
    handler.apply(&slate(3, Some(false))).await.unwrap();
    assert_eq!(
        tick_by(&state),
        ["late"],
        "that one goes when it catches up"
    );
    assert_eq!(view_at(&mut render, 1).await, SLATE);
}

#[tokio::test]
async fn a_view_that_could_not_be_drawn_once_is_back_by_itself() {
    use nbe_engine::render::DRAW_AGAIN;
    let (_dir, state, _handler, mut render) = engine().await;
    let mut f = 1;
    let mut fails = |render: &mut RenderLoop| {
        render.fail_view = true;
        render.render_frame(1_000 + f, Some(ON_TIME));
        render.fail_view = false;
        f += 1;
    };
    // After a second; and after twice as long when it happens again at once.
    for (n, frames) in [(1, DRAW_AGAIN), (2, 2 * DRAW_AGAIN)] {
        fails(&mut render);
        assert_eq!(tick_by(&state), ["draw"]);
        for i in 0..frames {
            assert_eq!(view_at(&mut render, 2_000 + u64::from(i)).await, SLATE);
        }
        assert!(!state.fallback_active(), "time {n}: after {frames} frames");
        assert_eq!(view_at(&mut render, 3_000).await, RED, "time {n}");
    }
    // Once it has been well for that long, it is a first time again.
    for i in 0..2 * DRAW_AGAIN {
        render.render_frame(4_000 + u64::from(i), Some(ON_TIME));
    }
    fails(&mut render);
    for i in 0..DRAW_AGAIN {
        assert!(state.fallback_active(), "frame {i}");
        render.render_frame(5_000 + u64::from(i), Some(ON_TIME));
    }
    assert!(!state.fallback_active());
}
