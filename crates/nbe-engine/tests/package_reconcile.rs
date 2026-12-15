//! SPEC v0.4.8 row 5 — a resync reconciles the package by load identity.
//!
//! The control plane put `packagePath` on every `show.resync` and the engine
//! ignored it. A package is loaded by `show.load` and nowhere else
//! (`show.start` only starts the clock), so an engine restarted mid-show came
//! back knowing the View, the overlays and the end, but holding no package: it
//! could not render the item the snapshot said was on air, nor anything after
//! it, and the manual recovery was a stop-load-start on air.
//!
//! The snapshot now carries the package and the control plane's load
//! generation, the `stateVersion` of its last `show.load`. The engine knows
//! the generation of the load it applied. Equal: nothing. Different, or none
//! loaded: `show.load`'s own body runs before the rest of the resync. A load
//! that fails is not fatal: the rest applies, the on-air item is reported
//! `missing`, and the generated slate is on air. A resync at an identity whose
//! load failed retries it (the retry rule, the user's word of 2026-10-09), once
//! per resync and never between them.
//!
//! Pixels, through the real render loop, the prompt13_recall shape. GPU
//! required; no adapter fails loudly. The control plane's side, against the
//! real binary, is `packages/control-plane/src/package-reconcile.e2e.ts`.

use nbe_engine::directive::DirectiveHandler;
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{
    command::RESYNC, DirectiveFrame, DirectiveKind, EngineFrame, ItemEvent, PROTOCOL_VERSION,
};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
/// An empty scene clears to black (`render.rs`: "a defined picture").
const BLACK: [u8; 4] = [0, 0, 0, 255];
/// The generated slate (`state.rs` `fallback_image`): what the slate shows
/// when no packaged slate is resident.
const GENERATED_SLATE: [u8; 4] = [191, 89, 13, 255];
/// `write_package`'s own slate image: the packaged slate, resident only when
/// that package is loaded.
const PACKAGED_SLATE: [u8; 4] = [12, 200, 90, 255];
const ON_TIME: Duration = Duration::from_secs(5);
/// A frame well past any take or resync the real clock reaches in a test.
const F: u64 = 100;

/// A package whose item A1 fills the View with `a1` (`#rrggbb`).
fn write_package(dir: &std::path::Path, a1: &str) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        64,
        32,
        image::Rgba([12, 200, 90, 255]),
    ))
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
                { "id": "SCN_A1", "elements": [
                    { "id": "fill", "kind": "graphic", "z": 1, "templateId": "t",
                      "fields": { "color": a1 } }
                ]}
            ],
            "rundown": { "id": "R", "items": [
                { "id": "A1", "kind": "sceneRef", "sceneRef": "SCN_A1" }
            ]},
            "control": { "bindings": [] }
        })
        .to_string(),
    )
    .unwrap();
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

fn show_load(sv: u64, path: &std::path::Path) -> DirectiveFrame {
    directive(
        "show.load",
        sv,
        serde_json::json!({}),
        serde_json::json!({ "packagePath": path.to_string_lossy() }),
    )
}

fn take_a1(sv: u64) -> DirectiveFrame {
    directive(
        "view.take",
        sv,
        serde_json::json!({ "itemRef": "A1" }),
        serde_json::json!({ "transition": "cut" }),
    )
}

/// A `show.resync` as the control plane sends one (`state.ts`
/// `resyncSnapshot`): a running show with A1 on air, and the package pair.
fn resync(sv: u64, package_path: Option<&str>, load_sv: Option<u64>) -> DirectiveFrame {
    resync_slate(sv, package_path, load_sv, false)
}

/// The same, with the control plane's `fallbackActive`: true once it has
/// marked the on-air item MISSING (`state.ts` `markMissing`).
fn resync_slate(
    sv: u64,
    package_path: Option<&str>,
    load_sv: Option<u64>,
    fallback_active: bool,
) -> DirectiveFrame {
    directive(
        RESYNC,
        sv,
        serde_json::json!({}),
        serde_json::json!({
            "showState": "RUNNING",
            "packagePath": package_path,
            "packageLoadStateVersion": load_sv,
            "viewItem": "A1",
            "viewItemStartFrame": 0,
            "previewItem": null,
            "visibleOverlays": [],
            "fallbackActive": fallback_active,
        }),
    )
}

struct Engine {
    state: Arc<EngineState>,
    handler: DirectiveHandler,
    outgoing: Arc<OutgoingQueue>,
    render: RenderLoop,
}

/// An engine as a restart leaves it: running its render loop, no package.
async fn fresh_engine() -> Engine {
    let state = Arc::new(EngineState::new(30));
    let outgoing = Arc::new(OutgoingQueue::default());
    let handler = DirectiveHandler::new(state.clone(), outgoing.clone());
    let render = match RenderLoop::new(state.clone()).await {
        Ok(r) => r,
        Err(e) => panic!("wgpu adapter unavailable; tests must FAIL loudly, not skip: {e}"),
    };
    Engine {
        state,
        handler,
        outgoing,
        render,
    }
}

/// An engine that loaded `path` by `show.load` at stateVersion 1 and took A1.
async fn loaded_engine(path: &std::path::Path) -> Engine {
    let e = fresh_engine().await;
    e.handler.apply(&show_load(1, path)).await.unwrap();
    e.state.clock.lock().unwrap().start();
    e.handler.apply(&take_a1(2)).await.unwrap();
    e
}

fn centre_px(bytes: &[u8]) -> [u8; 4] {
    let idx = (((VIEW_H / 2) * VIEW_W + VIEW_W / 2) * 4) as usize;
    [bytes[idx], bytes[idx + 1], bytes[idx + 2], bytes[idx + 3]]
}

async fn view(e: &mut Engine) -> [u8; 4] {
    e.render.injected_view_delay = None;
    assert!(e
        .render
        .render_frame(F, Some(ON_TIME))
        .view_late_by
        .is_none());
    centre_px(&e.render.readback_view().await)
}

fn attempts(e: &Engine) -> u64 {
    e.state.package_load_attempts.load(Ordering::SeqCst)
}

fn missing(frames: &[EngineFrame], item: &str) -> usize {
    frames
        .iter()
        .filter(|f| {
            matches!(f, EngineFrame::ItemEvent { event: ItemEvent::Missing, item_ref, .. } if item_ref == item)
        })
        .count()
}

fn tick_fallback(state: &EngineState) -> bool {
    match nbe_engine::telemetry::build_tick(state) {
        EngineFrame::EngineTelemetry { fields, .. } => fields.fallback_active,
        other => panic!("expected engineTelemetry, got {other:?}"),
    }
}

#[tokio::test]
async fn g1_a_restarted_engine_reloads_its_package_and_the_on_air_item_renders_again() {
    // The restart: the engine holds no package, the snapshot names one.
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path(), "#ff0000");
    let mut e = fresh_engine().await;
    assert_eq!(view(&mut e).await, BLACK, "precondition: nothing to render");
    e.handler
        .apply(&resync(5, Some(&dir.path().to_string_lossy()), Some(3)))
        .await
        .unwrap();
    let picture = view(&mut e).await;
    assert_eq!(
        (picture, attempts(&e)),
        (RED, 1),
        "(the View, load attempts): A1 renders again, after one load"
    );
}

#[tokio::test]
async fn g2_a_divergent_package_is_replaced_and_the_previous_show_never_renders() {
    // A stop-load-start while the engine was away: the snapshot names another
    // package. The engine's own is the previous show's.
    let old = tempfile::tempdir().unwrap();
    write_package(old.path(), "#ff0000");
    let new = tempfile::tempdir().unwrap();
    write_package(new.path(), "#00ff00");
    let mut e = loaded_engine(old.path()).await;
    assert_eq!(view(&mut e).await, RED, "precondition: the old show's A1");
    e.handler
        .apply(&resync(9, Some(&new.path().to_string_lossy()), Some(7)))
        .await
        .unwrap();
    let picture = view(&mut e).await;
    assert_eq!(
        (picture, attempts(&e)),
        (GREEN, 2),
        "(the View, load attempts): the new show's A1, not the previous show's"
    );
}

#[tokio::test]
async fn g3_an_equal_identity_loads_nothing() {
    // A blip reconnect: the snapshot names the package the engine loaded, at
    // the generation it loaded it (the `show.load` at stateVersion 1).
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path(), "#ff0000");
    let mut e = loaded_engine(dir.path()).await;
    let boundary = e.state.package_generation.load(Ordering::SeqCst);
    e.handler
        .apply(&resync(3, Some(&dir.path().to_string_lossy()), Some(1)))
        .await
        .unwrap();
    let picture = view(&mut e).await;
    assert_eq!(
        (
            attempts(&e),
            e.state.package_generation.load(Ordering::SeqCst) - boundary,
            picture
        ),
        (1, 0, RED),
        "(load attempts, load boundaries crossed, the View): no load ran"
    );
}

#[tokio::test]
async fn g4_a_same_path_reload_during_the_outage_reloads() {
    // `show.load { mode: "reload" }` while the engine was away: the same path,
    // a new generation, and the content changed on disk. Path equality alone
    // would miss it.
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path(), "#ff0000");
    let mut e = loaded_engine(dir.path()).await;
    assert_eq!(view(&mut e).await, RED, "precondition: A1 as first loaded");
    write_package(dir.path(), "#00ff00");
    e.handler
        .apply(&resync(8, Some(&dir.path().to_string_lossy()), Some(6)))
        .await
        .unwrap();
    let picture = view(&mut e).await;
    assert_eq!(
        (picture, attempts(&e)),
        (GREEN, 2),
        "(the View, load attempts): the reloaded content"
    );
}

#[tokio::test]
async fn g5_a_package_that_does_not_load_is_not_fatal_and_is_reported() {
    // A broken path: the resync still applies, the on-air item is reported
    // missing, and the generated slate is on air. A later resync at the same
    // identity retries the load once (the retry rule), and nothing retries
    // between resyncs: attempts happen only on a resync, never in a loop.
    let mut e = fresh_engine().await;
    let broken = "/nonexistent/nbe-package-reconcile";
    let applied = e.handler.apply(&resync(5, Some(broken), Some(3))).await;
    let first = e.outgoing.drain();
    assert!(
        applied.is_ok(),
        "a load failure must not refuse the resync (the connection would drop): {applied:?}"
    );
    let picture = view(&mut e).await;
    // Read in its own statement: inside the tuple the guard lives to the end
    // of the whole assert, through `tick_fallback`, and the tick reads
    // `view_item` too (v0.4.39 row 4, `viewItemHasAudio`): a std Mutex taken
    // twice on one thread deadlocks.
    let view_item = e.state.view_item.lock().unwrap().clone();
    assert_eq!(
        (
            missing(&first, "A1"),
            view_item,
            e.state.is_running(),
            tick_fallback(&e.state),
            picture,
            attempts(&e),
        ),
        (1, Some("A1".to_string()), true, true, GENERATED_SLATE, 1),
        "(missing A1, the View, running, slate, the picture, attempts): the rest applied, the failure surfaced"
    );
    e.handler
        .apply(&resync(6, Some(broken), Some(3)))
        .await
        .unwrap();
    let retried = (attempts(&e), missing(&e.outgoing.drain(), "A1"));
    // Between resyncs nothing retries: frames render, time passes, the count
    // holds.
    for _ in 0..3 {
        view(&mut e).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        (retried, attempts(&e)),
        ((2, 1), 2),
        "((attempts, missing) after a second resync at the same identity, attempts after): one attempt per resync, none between"
    );
}

#[tokio::test]
async fn g6_a_failed_show_load_then_a_resync_at_its_identity_never_airs_the_previous_show() {
    // PR #40's two-key pass: a forwarded `show.load` that fails at the engine
    // leaves the previous show's index in place (its failure path is
    // unchanged). A resync naming that load's identity must not trust it: the
    // previous show's slate and items never air under the new show's names.
    let old = tempfile::tempdir().unwrap();
    write_package(old.path(), "#ff0000");
    let mut e = loaded_engine(old.path()).await;
    assert_eq!(view(&mut e).await, RED, "precondition: the old show's A1");
    let broken = std::path::Path::new("/nonexistent/nbe-package-reconcile-failed-load");
    let load = e.handler.apply(&show_load(7, broken)).await;
    assert!(
        load.is_err(),
        "precondition: the show.load fails at the engine: {load:?}"
    );
    e.outgoing.drain();
    e.handler
        .apply(&resync(9, broken.to_str(), Some(7)))
        .await
        .unwrap();
    let frames = e.outgoing.drain();
    let on_slate = view(&mut e).await;
    e.handler.apply(&take_a1(10)).await.unwrap();
    let after_take = view(&mut e).await;
    assert_eq!(
        (missing(&frames, "A1"), on_slate, after_take),
        (1, GENERATED_SLATE, BLACK),
        "(missing A1, the slate, after the next take): never the previous show's slate or red"
    );
}

#[tokio::test]
async fn g7_a_failed_load_heals_on_the_next_resync_once_the_path_is_fixed() {
    // The retry rule (the user's word of 2026-10-09): the package is missing
    // when a restarted engine first resyncs; it is put back on disk; the next
    // resync, at the SAME identity, loads it. No new `show.load`, no engine
    // restart. The control plane marked A1 MISSING, so its next snapshot
    // carries the slate; the operator's `item.reset` and `view.cut` bring A1
    // back (the take below).
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("show");
    let p = path.to_str().unwrap();
    let mut e = fresh_engine().await;
    e.handler.apply(&resync(5, Some(p), Some(3))).await.unwrap();
    let first = e.outgoing.drain();
    let failed_picture = view(&mut e).await;
    let failed = (missing(&first, "A1"), failed_picture, attempts(&e));
    write_package(&path, "#ff0000");
    e.handler
        .apply(&resync_slate(6, Some(p), Some(3), true))
        .await
        .unwrap();
    let second = e.outgoing.drain();
    let healed_picture = view(&mut e).await;
    let healed = (missing(&second, "A1"), healed_picture, attempts(&e));
    e.handler.apply(&take_a1(7)).await.unwrap();
    let after_take = view(&mut e).await;
    assert_eq!(
        (failed, healed, after_take),
        ((1, GENERATED_SLATE, 1), (0, PACKAGED_SLATE, 2), RED),
        "((missing, picture, attempts) at the failed resync, at the healing resync, A1 after the take): healed at the same identity"
    );
}

#[tokio::test]
async fn g5b_a_failed_reload_never_leaves_the_previous_show_renderable() {
    // A divergent package whose load fails: the previous show's package is
    // gone, so even after the slate comes down the old A1 does not render.
    let old = tempfile::tempdir().unwrap();
    write_package(old.path(), "#ff0000");
    let mut e = loaded_engine(old.path()).await;
    assert_eq!(view(&mut e).await, RED, "precondition: the old show's A1");
    e.handler
        .apply(&resync(9, Some("/nonexistent/nbe-other-show"), Some(7)))
        .await
        .unwrap();
    let on_slate = view(&mut e).await;
    // The operator's next take releases the slate (release parity).
    e.handler.apply(&take_a1(10)).await.unwrap();
    assert_eq!(
        (on_slate, view(&mut e).await),
        (GENERATED_SLATE, BLACK),
        "(after the failed reload, after the next take): never the previous show's red"
    );
}

/// A `show.resync` from a control plane that holds no package, as
/// `state.ts` `resyncSnapshot` sends one after `unloadPackage`: the pair
/// present and null, nothing on either bus, no slate, no fade.
fn resync_unloaded(sv: u64) -> DirectiveFrame {
    directive(
        RESYNC,
        sv,
        serde_json::json!({}),
        serde_json::json!({
            "showState": "UNLOADED",
            "packagePath": null,
            "packageLoadStateVersion": null,
            "viewItem": null,
            "previewItem": null,
            "visibleOverlays": [],
            "fallbackActive": false,
            "ftbActive": false,
        }),
    )
}

fn show_unload(sv: u64) -> DirectiveFrame {
    directive(
        "show.unload",
        sv,
        serde_json::json!({}),
        serde_json::json!({}),
    )
}

/// (path, a load that worked, an index): what of a package the engine holds.
fn held(state: &EngineState) -> (bool, bool, bool) {
    let path = state.package_path.lock().unwrap().is_some();
    let loaded = state.loaded_package.lock().unwrap().is_some();
    let index = state.package.lock().unwrap().is_some();
    (path, loaded, index)
}

#[tokio::test]
async fn u1_show_unload_takes_the_show_off_air_and_a_new_load_airs() {
    // SPEC v0.4.44 row 3. The engine had no route: after an unload the old
    // View stayed on air under a control plane that said nothing was loaded.
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path(), "#ff0000");
    let mut e = loaded_engine(dir.path()).await;
    *e.state.preview_item.lock().unwrap() = Some("A1".into());
    e.state.overlays.lock().unwrap().insert(
        "lower".into(),
        nbe_engine::state::OverlayRuntime {
            on_air: true,
            anim_start: 0,
            duration_frames: 1,
            phase: nbe_engine::state::OverlayPhase::Steady,
        },
    );
    assert_eq!(view(&mut e).await, RED, "precondition: A1 on air");
    // A decode lease the show still holds (a clip's): the unload releases it,
    // as a load releases the previous show's first.
    let lease = e.state.sessions.acquire().expect("a session under the cap");
    assert_eq!(e.state.sessions.active(), 1, "precondition: one lease held");
    e.handler.apply(&show_unload(4)).await.unwrap();
    assert_eq!(
        e.state.sessions.active(),
        0,
        "the unload released the show's decode sessions"
    );
    drop(lease);
    let picture = view(&mut e).await;
    let view_item = e.state.view_item.lock().unwrap().clone();
    let preview = e.state.preview_item.lock().unwrap().clone();
    let overlays = e.state.overlays.lock().unwrap().len();
    assert_eq!(
        (picture, view_item, preview, overlays),
        (BLACK, None, None, 0),
        "(the View, its item, the preview, overlays): nothing of the show"
    );
    assert_eq!(
        (held(&e.state), e.state.is_running(), e.state.last_applied()),
        ((false, false, false), false, 4),
        "(package held, clock running, applied): none, stopped, acknowledged"
    );
    let other = tempfile::tempdir().unwrap();
    write_package(other.path(), "#00ff00");
    e.handler.apply(&show_load(5, other.path())).await.unwrap();
    e.handler.apply(&take_a1(6)).await.unwrap();
    assert_eq!(view(&mut e).await, GREEN, "a load after the unload airs");
}

#[tokio::test]
async fn u2_show_unload_releases_the_operators_slate() {
    // §10.3 release parity: the control plane clears `fallbackActive` in
    // `unloadPackage`, and that clear now reaches the engine.
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path(), "#ff0000");
    let mut e = loaded_engine(dir.path()).await;
    e.handler
        .apply(&directive(
            "view.fallback",
            3,
            serde_json::json!({}),
            serde_json::json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(
        (view(&mut e).await, tick_fallback(&e.state)),
        (PACKAGED_SLATE, true),
        "precondition: the operator's slate"
    );
    e.handler.apply(&show_unload(4)).await.unwrap();
    let picture = view(&mut e).await;
    assert_eq!(
        (picture, tick_fallback(&e.state)),
        (BLACK, false),
        "(the View, the tick's fallbackActive): released, not the generated slate"
    );
}

#[tokio::test]
async fn u3_show_unload_lifts_the_fade_to_black() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path(), "#ff0000");
    let e = loaded_engine(dir.path()).await;
    // As a resync with `ftbActive: true` leaves it: black at once.
    e.state.set_ftb(true);
    assert_eq!(e.state.ftb_level(F), 1.0, "precondition: faded to black");
    e.handler.apply(&show_unload(4)).await.unwrap();
    assert_eq!(
        e.state.ftb_level(F),
        0.0,
        "the control plane's unload clears ftbActive; so does the engine's"
    );
}

#[tokio::test]
async fn u4_a_resync_naming_no_package_unloads_the_engines() {
    // The heal for an unload the engine missed: it was away, or the
    // directive was dropped (v0.4.44 row 2 resyncs it). Before, a snapshot
    // with no package left the engine's alone, and the old show stayed.
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path(), "#ff0000");
    let mut e = loaded_engine(dir.path()).await;
    e.handler.apply(&resync_unloaded(3)).await.unwrap();
    let picture = view(&mut e).await;
    assert_eq!(
        (attempts(&e), picture, held(&e.state)),
        (1, BLACK, (false, false, false)),
        "(load attempts, the View, package held): no load tried, nothing on air, nothing held"
    );
}

#[tokio::test]
async fn u5_a_resync_naming_no_package_to_an_engine_holding_none_moves_nothing() {
    // Every connect before a load sends this snapshot: no generation moves,
    // so the render loop has nothing to drop and the resync waits on nothing.
    let e = fresh_engine().await;
    let before = e.state.package_generation.load(Ordering::SeqCst);
    e.handler.apply(&resync_unloaded(3)).await.unwrap();
    assert_eq!(e.state.package_generation.load(Ordering::SeqCst), before);
    // A failed load leaves its path (and its packaged slate): that is held.
    *e.state.package_path.lock().unwrap() = Some("/a/failed/load".into());
    e.handler.apply(&resync_unloaded(4)).await.unwrap();
    assert_eq!(
        held(&e.state),
        (false, false, false),
        "a failed load's path goes too"
    );
}

#[tokio::test]
async fn u6_a_resync_with_a_path_but_no_generation_leaves_the_package_alone() {
    // An older control plane names the package but not its generation:
    // there is nothing to reconcile against, and the package stays.
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path(), "#ff0000");
    let mut e = loaded_engine(dir.path()).await;
    e.handler
        .apply(&resync(3, Some(&dir.path().to_string_lossy()), None))
        .await
        .unwrap();
    let picture = view(&mut e).await;
    assert_eq!(
        (attempts(&e), picture),
        (1, RED),
        "(load attempts, the View): untouched"
    );
}

#[tokio::test]
async fn u7_a_resync_with_no_package_key_says_nothing_about_the_package() {
    // The snapshot convention: an absent key leaves its state alone. Only a
    // present null names "no package".
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path(), "#ff0000");
    let mut e = loaded_engine(dir.path()).await;
    e.handler
        .apply(&directive(
            RESYNC,
            3,
            serde_json::json!({}),
            serde_json::json!({ "showState": "RUNNING", "viewItem": "A1", "viewItemStartFrame": 0 }),
        ))
        .await
        .unwrap();
    let picture = view(&mut e).await;
    assert_eq!(
        (held(&e.state), picture),
        ((true, true, true), RED),
        "(package held, the View): untouched"
    );
}

#[tokio::test]
async fn a_resync_whose_package_identity_does_not_read_is_refused_before_anything_applies() {
    // A load generation with no path is incoherent: the control plane's
    // strict parse never sends one, so it is refused, and nothing moves.
    let e = fresh_engine().await;
    let err = e
        .handler
        .apply(&resync(5, None, Some(3)))
        .await
        .expect_err("a generation with no path is refused");
    assert!(
        err.to_string().contains("package identity does not read"),
        "the refusal names the cause: {err}"
    );
    assert_eq!(
        (
            e.state.view_item.lock().unwrap().clone(),
            e.state.is_running(),
            attempts(&e)
        ),
        (None, false, 0),
        "(the View, running, attempts): nothing applied"
    );
}

// ---------------------------------------------------------------------------
// SPEC v0.4.44 row 4: the engine checks a package at load, before anything
// moves, by preflight's own table and names (`nbe_core::unbuilt`).
// ---------------------------------------------------------------------------

/// `write_package`'s package, its manifest then changed by `edit`.
fn write_package_with(dir: &std::path::Path, a1: &str, edit: impl FnOnce(&mut serde_json::Value)) {
    write_package(dir, a1);
    let path = dir.join("manifest.json");
    let mut m: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    edit(&mut m);
    std::fs::write(&path, m.to_string()).unwrap();
}

fn ndi_on(m: &mut serde_json::Value) {
    m["features"] = serde_json::json!({ "ndi": { "enabled": true } });
}

#[tokio::test]
async fn c4a_a_show_load_of_a_package_preflight_refuses_is_refused_by_its_names_and_the_previous_show_leaves_the_air(
) {
    let old = tempfile::tempdir().unwrap();
    write_package(old.path(), "#ff0000");
    let mut e = loaded_engine(old.path()).await;
    assert_eq!(view(&mut e).await, RED, "precondition: the old show's A1");
    // Two refusals, so the words between them are checked too.
    let bad = tempfile::tempdir().unwrap();
    write_package_with(bad.path(), "#00ff00", |m| {
        m["scenes"][0]["elements"][0]["chromaKey"] =
            serde_json::json!({ "enabled": true, "color": "green" });
        ndi_on(m);
    });
    let refused = e
        .handler
        .apply(&show_load(3, bad.path()))
        .await
        .expect_err("a chroma key and NDI on air nothing: refused");
    assert_eq!(refused.code(), "E_PREFLIGHT_FAILED");
    assert_eq!(
        refused.reason(),
        nbe_core::unbuilt::load_refusals(
            &serde_json::from_str(
                &std::fs::read_to_string(bad.path().join("manifest.json")).unwrap()
            )
            .unwrap()
        )
        .join("; "),
        "the refusal is preflight's words, word for word"
    );
    assert!(
        refused.reason().starts_with("unbuiltChromaKey: ")
            && refused.reason().contains("; unbuiltNdi: "),
        "{}",
        refused.reason()
    );
    let picture = view(&mut e).await;
    assert_eq!(
        (picture, held(&e.state)),
        (BLACK, (false, false, false)),
        "(the View, package held): the previous show is not left on air under a load the control plane believes in"
    );
    let good = tempfile::tempdir().unwrap();
    write_package(good.path(), "#00ff00");
    e.handler.apply(&show_load(4, good.path())).await.unwrap();
    e.handler.apply(&take_a1(5)).await.unwrap();
    assert_eq!(
        view(&mut e).await,
        GREEN,
        "a package that passes then loads and airs"
    );
}

#[tokio::test]
async fn c4b_a_manifest_the_schema_refuses_is_refused_by_the_schemas_words() {
    let old = tempfile::tempdir().unwrap();
    write_package(old.path(), "#ff0000");
    let e = loaded_engine(old.path()).await;
    let bad = tempfile::tempdir().unwrap();
    write_package_with(bad.path(), "#00ff00", |m| {
        m.as_object_mut().unwrap().remove("control");
    });
    let refused = e
        .handler
        .apply(&show_load(3, bad.path()))
        .await
        .expect_err("no control: the schema refuses it");
    assert_eq!(refused.code(), "E_PREFLIGHT_FAILED");
    assert!(
        refused
            .reason()
            .contains("\"control\" is a required property"),
        "{}",
        refused.reason()
    );
    assert_eq!(held(&e.state), (false, false, false));
}

#[tokio::test]
async fn c4c_what_airs_as_something_plainer_never_refuses_a_load() {
    // A `move` preset airs as a cut, and preflight only warns: so does the
    // engine's check, and the package loads.
    let dir = tempfile::tempdir().unwrap();
    write_package_with(dir.path(), "#ff0000", |m| {
        m["transitions"] = serde_json::json!([{ "id": "T_MOVE", "kind": "move" }]);
    });
    let mut e = loaded_engine(dir.path()).await;
    assert_eq!(view(&mut e).await, RED);
}

#[tokio::test]
async fn c4d_a_resync_reload_of_a_package_changed_on_disk_is_refused_reported_and_heals_when_put_back(
) {
    // The way a package reached the engine unchecked: preflight passed at the
    // control plane's load, then the package changed on disk, and an engine
    // restart reloaded it from the resync.
    let dir = tempfile::tempdir().unwrap();
    write_package_with(dir.path(), "#ff0000", ndi_on);
    let path = dir.path().to_string_lossy().to_string();
    let mut e = fresh_engine().await;
    e.handler
        .apply(&resync(5, Some(&path), Some(3)))
        .await
        .expect("a load failure never refuses the resync");
    let frames = e.outgoing.drain();
    let picture = view(&mut e).await;
    assert_eq!(
        (missing(&frames, "A1"), picture, held(&e.state)),
        (1, GENERATED_SLATE, (false, false, false)),
        "(A1 reported missing, the View, package held): the generated slate, never the package's parts"
    );
    write_package(dir.path(), "#ff0000");
    e.handler
        .apply(&resync_slate(6, Some(&path), Some(3), false))
        .await
        .unwrap();
    assert_eq!(
        view(&mut e).await,
        RED,
        "put back, the next resync loads it"
    );
}
