//! nbe-preflight: CI-runnable show-package validator.
//! SPEC Section 19: exit 0 air-ready, 1 warnings only, 2 errors.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Parser;
use nbe_core::{AssetReport, MissingAsset, PreflightReport};
use std::collections::HashSet;

/// How many frames a preflight decode pass will read per asset. Preflight is
/// allowed to be slow; it is not allowed to be unbounded.
const DECODE_FRAME_LIMIT: usize = 100_000;

/// SPEC §12.4's absolute short-loop frame cap, widened for the comparison
/// against a `periodFrames` the schema leaves unbounded.
///
/// The number itself lives in `nbe_core::loop_cache` with the rule it
/// parameterises, so preflight and the engine cannot hold different §12.4s.
const ABSOLUTE_LOOP_FRAME_CAP: u64 = nbe_core::loop_cache::ABSOLUTE_LOOP_FRAME_CAP as u64;

/// SPEC §8.4 residency for one second of clip audio: 48 kHz x 2 ch x f32.
const AUDIO_BYTES_PER_SECOND: u64 = 48_000 * 2 * 4;

/// The pixel dimensions one frame of an asset occupies (SPEC §12.11.1).
///
/// The chain is fixed **here**, and no caller may supply its own: the asset's
/// **probed** size where preflight measured it, otherwise the **house** frame
/// from `show.video`. (The schema declares no per-asset resolution, so there is
/// no third rung to consult — `show.video` is the declaration.) The house frame
/// over-states a small asset rather than under-stating a large one, which is
/// the direction a resource report should err.
///
/// This was two chains. The §12.5 gate fell back to a hardcoded 1920x1080 while
/// the estimator fell back to the house frame, so on a 4K package with an
/// unprobed loop asset the gate planned at 1080p — where 30 RGBA8 frames fit
/// the 256 MiB default — while the estimator planned at 4K, where 7 do: the
/// package came back `airReady: true` with §12.5's mandatory-`vram` failure
/// silenced and the loop charged nothing. Both halves called one shared
/// function and still disagreed, because a shared function is only shared if
/// its arguments are too.
fn asset_dimensions(
    id: &str,
    manifest: &serde_json::Value,
    report: &nbe_core::PreflightReport,
) -> (u64, u64) {
    let video = manifest.get("show").and_then(|s| s.get("video"));
    let house = |field: &str, fallback: u64| {
        video
            .and_then(|v| v.get(field))
            .and_then(|v| v.as_u64())
            .unwrap_or(fallback)
    };
    let probed = report.assets.iter().find(|a| a.id == id);
    (
        probed
            .and_then(|a| a.width)
            .map(u64::from)
            .unwrap_or_else(|| house("width", 1920)),
        probed
            .and_then(|a| a.height)
            .map(u64::from)
            .unwrap_or_else(|| house("height", 1080)),
    )
}

/// SPEC §12.5's residency decision for one declared loop.
///
/// Both callers — the estimator ("what does this package demand?") and the
/// §12.5 mandatory-`vram` check ("does this package fit?") — must answer from
/// the same plan, or preflight contradicts itself inside a single run. The plan
/// itself lives in `nbe-core` so preflight and the engine cannot disagree
/// either. Every input the plan needs is assembled here, from the manifest and
/// the report: a caller passes the asset, not the arithmetic.
fn loop_plan(
    asset: &serde_json::Value,
    lm: &serde_json::Value,
    manifest: &serde_json::Value,
    report: &nbe_core::PreflightReport,
) -> nbe_core::loop_cache::CachePlan {
    let id = asset.get("id").and_then(|v| v.as_str()).unwrap_or("");
    let (width, height) = asset_dimensions(id, manifest, report);
    use nbe_core::loop_cache::{CacheBudget, LoopSpec, HELD_LOOP_FORMAT};
    let kind = asset.get("kind").and_then(|v| v.as_str()).unwrap_or("");
    let has_alpha = kind == "alphaVideo";
    nbe_core::loop_cache::plan(
        LoopSpec {
            width: width.min(u32::MAX as u64) as u32,
            height: height.min(u32::MAX as u64) as u32,
            period_frames: lm
                .get("periodFrames")
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
                .min(u32::MAX as u64) as u32,
            has_alpha,
            // ~~Absent a declaration, §12.3's ladder: an opaque source takes the
            // NV12 rung, alpha content takes RGBA8.~~ (§2c, v0.4.8 row 13: that,
            // and planning a declared format, planned a residency the engine
            // does not hold.) Until §12.3's ladder lands, every loop is planned
            // at the format the engine holds it in, whatever it declares, so
            // §12.5's verdict and the estimator's charge describe this engine.
            yuv_sampling: false,
            gop_frames: 0,
            declared_format: Some(HELD_LOOP_FORMAT),
        },
        // §12.4's table, with the manifest's ceiling where it declares one.
        // Built by the same constructor the engine uses.
        CacheBudget::from_manifest(
            lm.get("vramBudgetMib")
                .and_then(|v| v.as_u64())
                .map(|v| v.min(u32::MAX as u64) as u32),
        ),
    )
}

/// R23: what the engine draws for a loop its budget cannot hold, and the ways
/// out, in the words a refusal carries. The engine holds `held` frames and
/// draws the last of them for the rest of every period, because it does not
/// stream loops (§12.8 is unbuilt for loops). Raising the budget is offered
/// only when some budget holds the loop: §12.4's total caps every declaration.
fn loop_freeze(plan: &nbe_core::loop_cache::CachePlan, period: u64, held: u64) -> String {
    let total = nbe_core::loop_cache::DEFAULT_TOTAL_LOOP_MIB;
    let needed = (period as f64 * plan.frame_cost_mib).ceil() as u64;
    let at_total = (f64::from(total) / plan.frame_cost_mib).floor() as u64;
    let remedy = if needed <= u64::from(total) {
        format!(
            "Raise vramBudgetMib to {needed} or more, shorten the loop to {held} frames or \
             fewer, or wait for SPEC §12.3's format ladder or loop streaming."
        )
    } else {
        format!(
            "No budget holds it (SPEC §12.4's {total} MiB total holds {at_total} frames of \
             this size): shorten the loop to {held} frames or fewer at this budget \
             ({at_total} at vramBudgetMib {total}), or wait for SPEC §12.3's format ladder or \
             loop streaming."
        )
    };
    format!(
        "loops {period} frames, but its {} MiB budget holds {held} at RGBA8, the format \
         this engine holds: the engine draws frame {} for the rest of every period, because \
         it does not stream loops (R23; SPEC §12.8). {remedy}",
        plan.effective_budget_mib,
        held.saturating_sub(1)
    )
}

/// The decode-derived fields of an `AssetReport` (SPEC §19.2).
#[derive(Default)]
struct DecodeFacts {
    first_frame_ok: Option<bool>,
    last_frame_ok: Option<bool>,
    cfr: Option<bool>,
    frame_rate: Option<f64>,
    width: Option<u32>,
    height: Option<u32>,
    duration_frames: Option<u32>,
}

impl DecodeFacts {
    fn from_probe(p: &nbe_decode::AssetProbe) -> Self {
        Self {
            // A probe decodes every frame, so reaching the end means both the
            // first and the last frame decoded.
            first_frame_ok: Some(true),
            last_frame_ok: Some(true),
            cfr: Some(p.cfr),
            frame_rate: Some(p.measured_frame_rate),
            width: Some(p.width),
            height: Some(p.height),
            duration_frames: Some(p.frame_count as u32),
        }
    }
}

/// Validate an NBE show package for air-readiness.
#[derive(Parser, Debug)]
#[command(name = "nbe-preflight", version, about)]
struct Args {
    /// Path to the show package directory containing manifest.json.
    #[arg(long)]
    package_path: PathBuf,

    /// Exit 0 even when warnings are present (exit 2 still on errors).
    #[arg(long)]
    allow_warnings: bool,

    /// The house rate of the engine this package is destined for, if known.
    ///
    /// SPEC §7.15: preflight validates a package in isolation and cannot know
    /// the target, so it WARNS on a mismatch and never fails. `show.load` —
    /// which knows both the package and the running engine — refuses.
    #[arg(long)]
    house_rate: Option<u32>,
}

/// Registered §16 commands: the keys of `CommandPayloadSchemas` in
/// `packages/control-plane/src/protocol.ts`. A control binding's `action`
/// must name one of these; anything else cannot execute and fails preflight
/// (Prompt 08 work item 5). Keep in sync with protocol.ts when §16 grows.
const REGISTERED_COMMANDS: &[&str] = &[
    "show.load",
    "show.preflight",
    "show.start",
    "show.stop",
    "show.unload",
    "show.length.set",
    // v0.4.10 row 6: review4 case C's third choice, admin-only.
    "show.adopt",
    // Approved 2026-11-12 (the operator-shell draft, finding 1): read-only.
    "show.getState",
    "preview.set",
    "preview.play",
    "view.take",
    // v0.4.46 row 9: the T-bar.
    "view.tbar",
    "view.cut",
    "view.fallback",
    "view.ftb",
    "scene.arm",
    "scene.apply",
    "item.arm",
    "item.unarm",
    "item.stop",
    "item.reset",
    "rundown.move",
    "rundown.skip",
    "rundown.add",
    "asset.set",
    "rundown.remove",
    "rundown.graphic",
    "scene.set",
    "transition.set",
    "rundown.restore",
    "edit.undo",
    "edit.redo",
    "element.toggle",
    "element.set",
    "slides.step",
    "graphic.show",
    "graphic.hide",
    "graphic.update",
    "breaking.show",
    "breaking.hide",
    "overlay.show",
    "overlay.hide",
    "ticker.setSource",
    "ticker.override",
    "ticker.clearOverride",
    "ticker.refreshRss",
    "ticker.set",
    "ticker.skip",
    "ticker.feed.set",
    "routine.set",
    "routine.remove",
    "routine.run",
    "routine.stop",
    "routine.watch",
    "soundboard.play",
    "soundboard.stop",
    "soundboard.stopAll",
    "audio.bus.set",
    "audio.sceneLevel.set",
    "audio.duck",
    "audio.dynamics.set",
    "audio.compressor.set",
    "audio.analyzer.set",
    "audio.talkback",
    "guest.mute",
    "guest.backstage",
    "guest.message",
    "guest.connect",
    "guest.disconnect",
    "guest.setLayout",
    "guest.placeholder",
    "guest.configureReturn",
    "guest.getTurn",
    "guest.link",
    "guest.revokeLink",
    "browser.open",
    "browser.control",
    "browser.close",
    "input.set",
    "webcam.set",
    "automation.enable",
    "automation.disable",
    "automation.hold",
    "snapshot.save",
    "snapshot.recall",
    "marker.add",
    "caption.cue",
    "captions.set",
    "plugin.reload",
    "clock.configure",
    "record.start",
    "record.stop",
    "stream.start",
    "stream.stop",
    "stream.dump",
    "stream.place.set",
    "chat.set",
    "system.status",
    "system.telemetry.subscribe",
    "system.telemetry.unsubscribe",
];

/// Minimal required payload keys per action family. `view.take` takes none
/// (every field is optional); anything not listed here is accepted as long
/// as it is an object — full payload validation belongs to the §16 schema,
/// not preflight. Absent payload counts as `{}`: a command whose keys are
/// required fails with no payload just as with an empty one.
fn required_payload_keys(action: &str) -> &'static [&'static str] {
    match action {
        "show.load" => &["packagePath"],
        "preview.set" => &["itemRef"],
        "preview.play" => &["playing"],
        "view.tbar" => &["position"],
        "view.cut" => &["itemRef"],
        "scene.arm" | "scene.apply" | "scene.set" => &["sceneId"],
        "item.arm" | "item.unarm" | "item.stop" | "item.reset" => &["itemId"],
        "rundown.move" => &["itemId", "beforeItemId"],
        "rundown.skip" => &["itemId", "skip"],
        "rundown.add" => &["beforeItemId"],
        "asset.set" => &["files"],
        "rundown.remove" => &["itemId"],
        "rundown.graphic" => &["itemId", "templateId", "fields"],
        "transition.set" => &["kind"],
        "element.toggle" | "element.set" | "slides.step" => &["elementId"],
        "graphic.show" => &["templateId"],
        "graphic.update" => &["elementId"],
        "breaking.show" => &["headline"],
        "overlay.show" | "overlay.hide" => &["overlayId"],
        "ticker.setSource" => &["source"],
        "ticker.skip" => &["id"],
        "ticker.feed.set" => &["url"],
        "routine.run" | "routine.remove" => &["routineId"],
        "routine.watch" => &["on"],
        "soundboard.play" => &["assetId"],
        "audio.bus.set" | "audio.duck" => &["bus"],
        "audio.sceneLevel.set" => &["itemId", "bus", "gainDb"],
        "show.length.set" => &["lengthFrames"],
        "audio.dynamics.set" => &["processor", "active"],
        "audio.analyzer.set" => &["active"],
        "audio.talkback" => &["on"],
        "guest.backstage" => &["guestId", "backstage"],
        "guest.message" => &["guestId", "text"],
        "guest.mute"
        | "guest.connect"
        | "guest.disconnect"
        | "guest.setLayout"
        | "guest.placeholder"
        | "guest.configureReturn"
        | "guest.getTurn"
        | "guest.link" => &["guestId"],
        "guest.revokeLink" => &["jti"],
        "browser.open" => &["browserId", "url"],
        "browser.control" => &["browserId", "action"],
        "browser.close" => &["browserId"],
        "input.set" => &["input"],
        "webcam.set" => &["on"],
        "stream.place.set" => &["place"],
        "chat.set" => &["place", "channel"],
        "automation.enable" | "automation.disable" => &["ruleId"],
        "snapshot.save" | "snapshot.recall" | "marker.add" => &["name"],
        "caption.cue" => &["text"],
        "plugin.reload" => &["pluginId"],
        "clock.configure" => &["elementId"],
        _ => &[],
    }
}

/// Commands that are the operator's alone. A show can come from anyone and
/// brings its rules and its deck keys with it, each under any label: none may
/// open a camera or a microphone (v0.4.46 row 39), say where the operator's
/// stream goes (row 42), whose chat their Mac reads (row 48), whether their
/// Zoom call is shown the show (row 51), which feeds it reads (row 71), who of
/// the guests is heard (row 92) or what they are told (row 93).
const NOT_FOR_A_SHOW: &[&str] = &[
    "input.set",
    "webcam.set",
    "guest.backstage",
    "guest.message",
    "stream.place.set",
    "chat.set",
    "ticker.feed.set",
    "routine.set",
    "routine.remove",
    "routine.watch",
];

/// What is the operator's alone in a command that a show may use otherwise.
/// Asking macOS to let a web page be heard (v0.4.46 row 45), or which window
/// of this Mac the show has (row 50), puts its question on their screen,
/// though a show may steer a page. And whether what they say is written down
/// (row 85) is not for a show to say, though it may have captions.
fn theirs_alone<'a>(
    action: &str,
    payload: impl Fn(&str) -> Option<&'a serde_json::Value>,
) -> Option<&'static str> {
    match action {
        "browser.control" => match payload("action").and_then(|v| v.as_str()) {
            Some("hear") => Some("ask for a page to be heard"),
            Some("choose") => Some("ask which window the show has"),
            _ => None,
        },
        "captions.set" => payload("hear").map(|_| "say whether the operator is written down"),
        _ => None,
    }
}

/// The files a show can be opened without (v0.4.46 row 44): what they show or
/// sound is not there, and the rest of the show is as written. Without a font
/// the words would be other than they were set, and without its slate a show
/// has nothing to fall back to.
const CAN_BE_MISSING: &[&str] = &["video", "alphaVideo", "image", "audio", "chart"];

/// Assumption 17 runtime parity: `resolveCommand` accepts `program.*` and
/// `layer.*` deprecated aliases, so preflight must too — a binding the bus
/// would execute must not fail preflight. Returns the canonical action.
fn canonical_action(action: &str) -> Option<&'static str> {
    if let Some(hit) = REGISTERED_COMMANDS.iter().find(|c| **c == action) {
        return Some(hit);
    }
    for (from, to) in [("program.", "view."), ("layer.", "element.")] {
        if let Some(rest) = action.strip_prefix(from) {
            if let Some(hit) = REGISTERED_COMMANDS
                .iter()
                .find(|c| **c == format!("{to}{rest}"))
            {
                return Some(hit);
            }
        }
    }
    None
}

fn run(package_path: &Path, house_rate: Option<u32>) -> Result<(PreflightReport, bool)> {
    let mut report = PreflightReport::default();
    let manifest_path = package_path.join("manifest.json");

    let raw = std::fs::read_to_string(&manifest_path)
        .with_context(|| format!("failed to read manifest at {}", manifest_path.display()))?;
    let manifest_json: serde_json::Value = serde_json::from_str(&raw).with_context(|| {
        format!(
            "manifest.json is not valid JSON: {}",
            manifest_path.display()
        )
    })?;

    // Version gate first, then schema (SPEC 6.7, Assumption 18, AC-28).
    let mut had_errors = false;
    match nbe_core::validate_manifest(&manifest_json) {
        Ok(()) => {
            report.manifest_valid = true;
        }
        Err(e) => {
            report.manifest_valid = false;
            had_errors = true;
            // The names the engine's load check uses too (v0.4.44 row 4).
            report.push_error(nbe_core::unbuilt::validation_message(&e));
        }
    }

    // The house video format the assets are measured against (SPEC §6.2).
    let house_resolution = manifest_json
        .get("show")
        .and_then(|s| s.get("video"))
        .and_then(|v| {
            Some((
                v.get("width")?.as_u64()? as u32,
                v.get("height")?.as_u64()? as u32,
            ))
        });
    let house_frame_rate = manifest_json
        .get("show")
        .and_then(|s| s.get("video"))
        .and_then(|v| v.get("frameRate"))
        .and_then(|v| v.as_u64())
        .map(|r| r as u32);

    // Asset existence: only meaningful once schema validation passes,
    // but we check regardless so the report is complete.
    let fallback = manifest_json
        .pointer("/show/fallbackAssetId")
        .and_then(|v| v.as_str());
    let mut open_without = 0;
    if let Some(assets) = manifest_json.get("assets").and_then(|a| a.as_array()) {
        for asset in assets {
            let id = asset
                .get("id")
                .and_then(|i| i.as_str())
                .unwrap_or("<unknown>")
                .to_string();
            let kind = asset.get("kind").and_then(|k| k.as_str()).map(String::from);
            let source = asset.get("source").and_then(|s| s.as_str());
            let exists = match source {
                Some(src) => package_path.join(src).exists(),
                None => false,
            };
            if !exists {
                had_errors = true;
                report.push_error(format!(
                    "missing asset: id \"{id}\" source {:?} not found relative to package root",
                    source
                ));
                let can = kind.as_deref().is_some_and(|k| CAN_BE_MISSING.contains(&k));
                if source.is_some() && can && Some(id.as_str()) != fallback {
                    open_without += 1;
                }
                report.missing.push(MissingAsset {
                    id: id.clone(),
                    kind: kind.clone(),
                    source: source.map(String::from),
                });
            }
            // Decode-based checks (Prompt 05 Step 7, SPEC §19): only for
            // media that exists and claims to be video.
            let mut decoded = DecodeFacts::default();
            // §12.11.1 needs an image's OWN dimensions: a 200x100 logo is
            // 0.08 MiB, not the 7.91 MiB of a house-resolution frame. Reading
            // only the header keeps this cheap — no decode, no pixels.
            if exists && kind.as_deref() == Some("image") {
                // Non-fatal by design. An unreadable image is arguably a
                // preflight failure, but v0.4's content list does not
                // authorise a new failure mode — that would be enlarging the
                // revision past its scope. If the header will not parse we
                // fall back to the house frame, which over-states demand
                // rather than under-stating it.
                if let Ok((w, h)) =
                    image::image_dimensions(package_path.join(source.unwrap_or_default()))
                {
                    decoded.width = Some(w);
                    decoded.height = Some(h);
                }
            }

            // SPEC §7.20: a chart that cannot be read would air as nothing.
            let mut chart = None;
            if exists && kind.as_deref() == Some("chart") {
                let file = package_path.join(source.unwrap_or_default());
                match nbe_core::chart::ChartData::read(&file) {
                    Ok(data) => chart = Some(data.facts()),
                    Err(why) => {
                        had_errors = true;
                        report.push_error(format!("chart: asset \"{id}\" is no chart: {why}"));
                    }
                }
            }

            let is_video = matches!(kind.as_deref(), Some("video") | Some("alphaVideo"));
            if exists && is_video {
                let path = package_path.join(source.unwrap_or_default());
                // Item 12 step 2: a decoder starved on a loaded machine is
                // retried once after 500 ms; a corrupt file is not.
                match nbe_decode::retry_transient(
                    || nbe_decode::probe_asset(&path, DECODE_FRAME_LIMIT),
                    std::time::Duration::from_millis(500),
                ) {
                    Ok(probe) => {
                        decoded = DecodeFacts::from_probe(&probe);
                        // AC-3: a variable frame rate is an error, not a
                        // warning — VFR media cannot hold cadence on air.
                        if !probe.cfr {
                            had_errors = true;
                            report.push_error(format!(
                                "vfr: asset \"{id}\" is not constant frame rate (measured {:.3} fps); SPEC §6.2 requires CFR",
                                probe.measured_frame_rate
                            ));
                        }
                        if let Some((want_w, want_h)) = house_resolution {
                            if probe.width != want_w || probe.height != want_h {
                                had_errors = true;
                                report.push_error(format!(
                                    "resolution: asset \"{id}\" is {}x{}, house format is {want_w}x{want_h}",
                                    probe.width, probe.height
                                ));
                            }
                        }
                        // Cadence: a source slower than the house rate is
                        // legal and held (SPEC §18); a source FASTER than the
                        // house rate loses frames, which is a warning an
                        // operator should see before air.
                        if let Some(house_rate) = house_frame_rate {
                            let src = probe.nominal_frame_rate.round() as u32;
                            if src > house_rate {
                                report.push_warning(format!(
                                    "cadence: asset \"{id}\" is {src} fps against a {house_rate} fps house rate; frames will be dropped"
                                ));
                            }
                        }
                        // Declared duration versus decoded reality.
                        if let Some(expected) =
                            asset.get("expectedDurationFrames").and_then(|v| v.as_u64())
                        {
                            if expected != probe.frame_count {
                                report.push_warning(format!(
                                    "duration: asset \"{id}\" declares {expected} frames, decoded {}",
                                    probe.frame_count
                                ));
                            }
                        }
                        // Declared loop period versus reality (SPEC §12.10).
                        if let Some(period) = asset
                            .get("loop")
                            .and_then(|l| l.get("periodFrames"))
                            .and_then(|v| v.as_u64())
                        {
                            if period != probe.frame_count {
                                had_errors = true;
                                report.push_error(format!(
                                    "loop: asset \"{id}\" declares periodFrames {period}, decoded {} frames",
                                    probe.frame_count
                                ));
                            }
                        }
                        // Alpha presence for assets that promise it.
                        if kind.as_deref() == Some("alphaVideo") && !probe.has_alpha {
                            had_errors = true;
                            report.push_error(format!(
                                "alpha: asset \"{id}\" is declared alphaVideo but carries no alpha"
                            ));
                        }
                    }
                    Err(e) => {
                        had_errors = true;
                        report.push_error(format!("decode: asset \"{id}\" failed to decode: {e}"));
                    }
                }
            }

            report.assets.push(AssetReport {
                id,
                kind,
                exists,
                decode_first_frame_ok: decoded.first_frame_ok,
                decode_last_frame_ok: decoded.last_frame_ok,
                cfr: decoded.cfr,
                frame_rate: decoded.frame_rate,
                width: decoded.width,
                height: decoded.height,
                duration_frames: decoded.duration_frames,
                chart,
                ..Default::default()
            });
        }
    }

    // SPEC §17.5 (v0.4): an Item carrying fields belonging to another `kind`
    // is a contradiction, not a harmless extra. `{"kind":"slate","sceneRef":…}`
    // validated schema-clean and preflighted air-ready while the renderer drew
    // a slate and the audio path resolved the scene — a slate on air with the
    // previous item's audio. There is no correct precedence; the package is
    // invalid.
    for item in manifest_json
        .get("rundown")
        .and_then(|r| r.get("items"))
        .and_then(|i| i.as_array())
        .into_iter()
        .flatten()
    {
        let id = item
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("<unnamed>");
        let kind = item.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        // §17.5 #1 is a GENERAL rule: an Item MUST NOT carry fields belonging
        // to a kind other than its own. The first implementation covered only
        // the two cases the spec lists as illustrations, which left
        // `clipRef + sceneRef` legal — and that one is live: `index_sequence`
        // fills `item_scene` from `sceneRef` regardless of kind, and
        // `drawn_elements` special-cases only `slate`, so the engine draws the
        // scene and resolves its audio for an item the manifest calls a clip.
        //
        // Expressed as "which field belongs to which kind", so a new kind
        // cannot quietly inherit permission to carry everything.
        let owned: &[&str] = match kind {
            "sceneRef" => &["sceneRef"],
            "clipRef" => &["assetId"],
            "liveRef" => &["sourceId"],
            "slate" => &[],
            // An unknown kind is the schema's problem, not this check's.
            _ => continue,
        };
        let offending: Vec<&str> = ["sceneRef", "assetId", "sourceId"]
            .into_iter()
            .filter(|f| !owned.contains(f))
            .collect();
        for field in &offending {
            if item.get(*field).is_some() {
                had_errors = true;
                report.push_error(format!(
                    "contradictoryItem: item \"{id}\" is kind \"{kind}\" but carries \"{field}\" (SPEC §17.5)"
                ));
            }
        }
    }

    // SPEC §10.6 (v0.4.42 row 4): an item's captions read as `caption.cue`'s
    // text does (the control plane's `captionText`, protocol.ts) — one or two
    // lines, each 1 to 42 characters once trimmed, no control character but
    // the `\n` between them — or the cue would draw what the operator's
    // command refuses. A cue at or past a timed item's end never airs.
    for item in manifest_json
        .get("rundown")
        .and_then(|r| r.get("items"))
        .and_then(|i| i.as_array())
        .into_iter()
        .flatten()
    {
        let id = item
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("<unnamed>");
        let duration = item.get("durationFrames").and_then(|v| v.as_u64());
        let captions = item
            .get("captions")
            .and_then(|c| c.as_array())
            .into_iter()
            .flatten();
        for (n, cap) in captions.enumerate() {
            let text = cap.get("text").and_then(|v| v.as_str()).unwrap_or("");
            if let Some(why) = caption_text_problem(text) {
                had_errors = true;
                report.push_error(format!(
                    "badCaption: item \"{id}\" caption {n}: {why} (SPEC §10.6)"
                ));
            }
            let at = cap.get("atFrame").and_then(|v| v.as_u64()).unwrap_or(0);
            if let Some(d) = duration.filter(|d| at >= *d) {
                report.push_warning(format!(
                    "captionAfterEnd: item \"{id}\" caption {n} at frame {at} is at or past the item's end ({d} frames): it never airs (SPEC §10.6)"
                ));
            }
        }
    }

    // Prompt 11 (WU1, and B1 before it): every automation rule must read. A
    // rule whose trigger params or conditions the evaluator cannot evaluate
    // — an unmetered bus, a typo'd key, a hotkey on a non-hotkey binding, an
    // rssKeyword rule with no RSS source — would never fire, and a rule
    // accepted and silently inert is what Prompt 11 §9 forbids. The decision
    // is preflight's (Addendum 02a §1.4); the control plane's reading holds
    // the same verdicts (`nbe-core/tests/fixtures/automation_rules.json`).
    // The action is a command, checked the way a control binding's is: a
    // registered command, with its required keys. (A manifest whose
    // automation does not parse at all is the schema's refusal, above.)
    let rules: Vec<nbe_core::manifest::AutomationRule> = manifest_json
        .get("automation")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .ok()
        .flatten()
        .unwrap_or_default();
    let refs = nbe_core::automation::RuleRefs {
        items: manifest_json
            .get("rundown")
            .and_then(|r| r.get("items"))
            .and_then(|i| i.as_array())
            .into_iter()
            .flatten()
            .filter_map(|i| i.get("id").and_then(|v| v.as_str()).map(String::from))
            .collect(),
        scenes: manifest_json
            .get("scenes")
            .and_then(|s| s.as_array())
            .into_iter()
            .flatten()
            .filter_map(|s| s.get("id").and_then(|v| v.as_str()).map(String::from))
            .collect(),
        bindings: manifest_json
            .get("control")
            .and_then(|c| c.get("bindings"))
            .and_then(|b| b.as_array())
            .into_iter()
            .flatten()
            .filter_map(|b| {
                let id = b.get("id").and_then(|v| v.as_str())?;
                let kind = b
                    .get("trigger")
                    .and_then(|t| t.get("kind"))
                    .and_then(|k| k.as_str())
                    .map(String::from);
                Some((id.to_string(), kind))
            })
            .collect(),
    };
    for rule in &rules {
        if let Err(e) = nbe_core::automation::validate_rule(rule, &refs) {
            had_errors = true;
            report.push_error(format!("automationRule: {e} (SPEC §13.2)"));
            continue;
        }
        let Some(action) = canonical_action(&rule.action.command) else {
            had_errors = true;
            report.push_error(format!(
                "automationRule: automation rule `{}`: action command `{}` is not a command (SPEC §13.1)",
                rule.id, rule.action.command
            ));
            continue;
        };
        if NOT_FOR_A_SHOW.contains(&action) {
            had_errors = true;
            report.push_error(format!(
                "automationRule: automation rule `{}`: a rule may not run {action} (SPEC §16.9b)",
                rule.id
            ));
            continue;
        }
        let payload = rule.action.payload.as_ref();
        if action == "stream.start" && payload.is_some_and(|p| p.contains_key("url")) {
            had_errors = true;
            report.push_error(format!(
                "automationRule: automation rule `{}`: a rule may start the stream, but not say where it goes (SPEC §16.14)",
                rule.id
            ));
            continue;
        }
        if let Some(what) = theirs_alone(action, |key| payload.and_then(|p| p.get(key))) {
            had_errors = true;
            report.push_error(format!(
                "automationRule: automation rule `{}`: a rule may not {what} (SPEC §16.9a, §16.11)",
                rule.id
            ));
            continue;
        }
        for key in required_payload_keys(action) {
            if !rule
                .action
                .payload
                .as_ref()
                .is_some_and(|p| p.contains_key(*key))
            {
                had_errors = true;
                report.push_error(format!(
                    "automationRule: automation rule `{}`: action {action} is missing required payload field `{key}` (SPEC §13.1)",
                    rule.id
                ));
            }
        }
    }
    // SPEC §13.4 / AC-25 #3: a rule whose action can re-trigger it, directly
    // or through other rules, is refused by name — over §13.4.1's effects as
    // data (`nbe_core::automation_effects`), with each action read under its
    // canonical name so an alias cannot hide an edge.
    let canonical_rules: Vec<_> = rules
        .iter()
        .map(|r| {
            let mut r = r.clone();
            if let Some(c) = canonical_action(&r.action.command) {
                r.action.command = c.to_string();
            }
            r
        })
        .collect();
    if let Some(cycle) = nbe_core::automation_effects::find_cycle(&canonical_rules) {
        had_errors = true;
        report.push_error(format!(
            "automationRule: {} (SPEC §13.4)",
            nbe_core::automation_effects::describe_cycle(&cycle)
        ));
    }

    // U9, SPEC §12.4: the resident loops together, against the total budget.
    let mut resident_loop_mib = 0.0_f64;
    let mut resident_loops: Vec<String> = Vec::new();

    // SPEC §12.4: the absolute short-loop frame cap. Checked before the
    // resource arithmetic so a package past the bound is refused by name
    // rather than saturating into a number that means nothing.
    for asset in manifest_json
        .get("assets")
        .and_then(|a| a.as_array())
        .into_iter()
        .flatten()
    {
        let id = asset
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("<unnamed>");
        if let Some(period) = asset
            .get("loop")
            .and_then(|l| l.get("periodFrames"))
            .and_then(|v| v.as_u64())
        {
            // `expectedDurationFrames` is the same class of unbounded input as
            // `periodFrames`: `minimum: 1`, no maximum, and §8.4's residency is
            // `frames * 48000 * 2 * 4 / rate`, which panicked for a large
            // declaration. Saturating arithmetic keeps the report being
            // written; a duration whose residency has no addressable byte count
            // is refused by name rather than reported as a saturated number
            // nobody can act on.
            if period > ABSOLUTE_LOOP_FRAME_CAP {
                had_errors = true;
                report.push_error(format!(
                    "loopPeriod: asset \"{id}\" declares periodFrames {period}, beyond SPEC \
                     §12.4's absolute short-loop cap of {ABSOLUTE_LOOP_FRAME_CAP}"
                ));
            }

            // §12.5: "unless `cachePolicy: vram` is mandatory, in which case
            // preflight MUST fail". A package demanding residency the budget
            // cannot give does not quietly stream — it does not fit, and an
            // operator needs to hear that before air rather than discover it
            // as a different picture than the one they authored.
            //
            // R23 (the user's ruling of 2026-10-19): "otherwise it MUST be
            // streamed" has no implementation here, because this engine does
            // not stream loops. A loop its budget cannot hold freezes: the
            // engine holds its budget's frames and draws the last of them for
            // the rest of every period. So preflight refuses it whatever its
            // `cachePolicy`, never with a warning, and names the freeze and the
            // remedies. A period past §12.4's cap is refused above, by name.
            let lm = asset.get("loop").expect("checked above");
            let plan = loop_plan(asset, lm, &manifest_json, &report);
            let held = nbe_core::loop_cache::loop_held_frames(&plan, period);
            let freezes = period <= ABSOLUTE_LOOP_FRAME_CAP && held < period;
            // U1, SPEC §12.10: the per-loop report, from the one plan both
            // the checks below and the engine read. `cachePolicySelected`
            // speaks the manifest's vocabulary (`vram`, `stream`); a loop the
            // engine would freeze is refused below, and its reason says so.
            report.loops.push(nbe_core::LoopReport {
                asset_id: id.to_string(),
                period_frames: Some(period.min(u64::from(u32::MAX)) as u32),
                seamless: lm.get("seamless").and_then(|v| v.as_bool()),
                selected_texture_format: serde_json::to_value(plan.selected_texture_format)
                    .ok()
                    .and_then(|v| v.as_str().map(String::from)),
                frame_cost_mib: Some((plan.frame_cost_mib * 100.0).round() / 100.0),
                effective_budget_mib: Some(plan.effective_budget_mib),
                max_frames_by_budget: Some(plan.max_frames_by_budget),
                cache_policy_selected: Some(
                    match plan.cache_policy_selected {
                        nbe_core::loop_cache::CachePolicy::Vram => "vram",
                        nbe_core::loop_cache::CachePolicy::Streaming => "stream",
                    }
                    .to_string(),
                ),
                vram_resident: Some(plan.vram_resident),
                reason: Some(if freezes {
                    format!("refused: it {}", loop_freeze(&plan, period, held))
                } else {
                    plan.reason.clone()
                }),
            });
            if !freezes && period <= ABSOLUTE_LOOP_FRAME_CAP {
                resident_loop_mib += held as f64 * plan.frame_cost_mib;
                resident_loops.push(id.to_string());
            }
            if lm.get("cachePolicy").and_then(|v| v.as_str()) == Some("vram") {
                if plan.cache_policy_selected != nbe_core::loop_cache::CachePolicy::Vram {
                    had_errors = true;
                    let freeze = if freezes {
                        format!(" It {}", loop_freeze(&plan, period, held))
                    } else {
                        String::new()
                    };
                    report.push_error(format!(
                        "loopBudget: asset \"{id}\" mandates cachePolicy \"vram\" but its \
                         {period} frames exceed the budget's {} at RGBA8, the format this \
                         engine holds (SPEC §12.5; §12.3's note).{freeze}",
                        plan.max_frames_by_budget
                    ));
                }
            } else if freezes {
                had_errors = true;
                report.push_error(format!(
                    "loopFreeze: asset \"{id}\" {}",
                    loop_freeze(&plan, period, held)
                ));
            }
        }

        if matches!(
            asset.get("kind").and_then(|v| v.as_str()),
            Some("audio") | Some("video") | Some("alphaVideo")
        ) {
            let frames = asset
                .get("expectedDurationFrames")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            if frames.checked_mul(AUDIO_BYTES_PER_SECOND).is_none() {
                had_errors = true;
                report.push_error(format!(
                    "audioDuration: asset \"{id}\" declares expectedDurationFrames {frames}, \
                     whose §8.4 residency has no addressable byte count"
                ));
            }
        }
    }

    // U9, SPEC §12.4: "a loop is VRAM-resident only if … totalShortLoopCache
    // <= totalBudget". Past the total a loop must stream, and this engine
    // does not stream loops (R23), so the package is refused by name, as a
    // single loop over its own budget is.
    let total = nbe_core::loop_cache::DEFAULT_TOTAL_LOOP_MIB;
    if resident_loop_mib > f64::from(total) {
        had_errors = true;
        report.push_error(format!(
            "loopTotalBudget: the package's {} looped assets ({}) hold {:.0} MiB together at RGBA8, \
             over SPEC §12.4's total short-loop budget of {total} MiB; this engine does not stream \
             loops (§12.8), so shorten or shrink a loop, or loop fewer assets",
            resident_loops.len(),
            resident_loops.join(", "),
            resident_loop_mib
        ));
    }

    // SPEC §12.11 (v0.4): package demand, always reported.
    report.resources = resource_demand(&manifest_json, &report);
    // §7.15 #2: warn only when we were TOLD a target rate and it differs.
    // Warning merely because a package declares a rate would make every
    // package non-air-ready and teach operators to pass --allow-warnings by
    // reflex, which is how a warning stops meaning anything.
    if let (Some(declared), Some(target)) = (report.resources.declared_house_rate, house_rate) {
        if declared != target {
            report.push_warning(format!(
                "houseRate: package declares {declared} fps but the target runs at {target} fps; \
                 loading it there will mis-map every non-house-rate asset (SPEC §7.15)"
            ));
        }
    }

    // SPEC §7.10 / step 5 §3.4: overlay IDs are unique across the `overlays`
    // array, and overlay element references resolve against the same indexes a
    // scene element's do. The schema already constrains overlay element shape
    // (`Overlay` carries `Element[]`), so this is a reference check, not a
    // shape check: an `assetId` must name a declared asset, a `templateId` a
    // declared template, a `sceneRef` a declared scene.
    if let Some(overlays) = manifest_json.get("overlays").and_then(|o| o.as_array()) {
        let ids = |key: &str| -> HashSet<String> {
            manifest_json
                .get(key)
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.get("id").and_then(|v| v.as_str()).map(String::from))
                        .collect()
                })
                .unwrap_or_default()
        };
        let asset_ids: HashSet<String> = ids("assets");
        let template_ids: HashSet<String> = ids("templates");
        let scene_ids: HashSet<String> = ids("scenes");

        // A template's fonts must resolve too: `fontAssetIds` lives on the
        // template, not the element, so it is checked against the template the
        // element names.
        let template_fonts: std::collections::HashMap<String, Vec<String>> = manifest_json
            .get("templates")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|t| {
                        let id = t.get("id").and_then(|v| v.as_str())?.to_string();
                        let fonts = t
                            .get("fontAssetIds")
                            .and_then(|f| f.as_array())
                            .map(|f| {
                                f.iter()
                                    .filter_map(|v| v.as_str().map(String::from))
                                    .collect()
                            })
                            .unwrap_or_default();
                        Some((id, fonts))
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut seen = HashSet::new();
        for overlay in overlays {
            let id = overlay.get("id").and_then(|v| v.as_str()).unwrap_or("");
            if !seen.insert(id.to_string()) {
                had_errors = true;
                report.push_error(format!(
                    "duplicateOverlay: id \"{id}\" appears more than once in the overlays array"
                ));
            }
            for el in overlay
                .get("elements")
                .and_then(|e| e.as_array())
                .into_iter()
                .flatten()
            {
                // SPEC §7.10 (v0.4.19 row 1): overlays animate linearly, with
                // no delay. The render node reads an animation's
                // `durationFrames` and nothing else, so another easing, or a
                // delay, is declared and not drawn: say so, rather than let
                // the show air with a motion its author did not get.
                let eid = el.get("id").and_then(|v| v.as_str()).unwrap_or("");
                for (which, key) in [("enter", "enterAnimation"), ("exit", "exitAnimation")] {
                    let Some(anim) = el.get(key) else { continue };
                    if let Some(easing) = anim.get("easing").and_then(|v| v.as_str()) {
                        if easing != "linear" {
                            report.push_warning(format!(
                                "overlayEasing: overlay \"{id}\" element \"{eid}\" declares {which} easing \"{easing}\"; \
                                 overlays animate linearly (SPEC §7.10), so it will be drawn linear"
                            ));
                        }
                    }
                    if anim
                        .get("delayFrames")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0)
                        > 0
                    {
                        report.push_warning(format!(
                            "overlayDelay: overlay \"{id}\" element \"{eid}\" declares an {which} delayFrames; \
                             overlays animate with no delay (SPEC §7.10), so it will start at once"
                        ));
                    }
                }
                if let Some(aid) = el.get("assetId").and_then(|v| v.as_str()) {
                    if !asset_ids.contains(aid) {
                        had_errors = true;
                        report.push_error(format!(
                            "overlayAsset: overlay \"{id}\" references undeclared assetId \"{aid}\""
                        ));
                    }
                }
                if let Some(tid) = el.get("templateId").and_then(|v| v.as_str()) {
                    if !template_ids.contains(tid) {
                        had_errors = true;
                        report.push_error(format!(
                            "overlayTemplate: overlay \"{id}\" references undeclared templateId \"{tid}\""
                        ));
                    } else if let Some(fonts) = template_fonts.get(tid) {
                        for font in fonts {
                            if !asset_ids.contains(font) {
                                had_errors = true;
                                report.push_error(format!(
                                    "overlayFont: overlay \"{id}\" template \"{tid}\" references undeclared fontAssetId \"{font}\""
                                ));
                            }
                        }
                    }
                }
                if let Some(sid) = el.get("sceneRef").and_then(|v| v.as_str()) {
                    if !scene_ids.contains(sid) {
                        had_errors = true;
                        report.push_error(format!(
                            "overlaySceneRef: overlay \"{id}\" references undeclared sceneRef \"{sid}\""
                        ));
                    }
                }
            }
        }
    }

    if unbuilt_features(&manifest_json, &mut report) {
        had_errors = true;
    }
    if sting_presets(&manifest_json, &mut report, house_frame_rate) {
        had_errors = true;
    }
    if wipe_pictures(&manifest_json, &mut report) {
        had_errors = true;
    }
    if scene_transitions(&manifest_json, &mut report) {
        had_errors = true;
    }

    // Prompt 08 work item 5 (companion mapping): control.bindings reference
    // the registered §16 command list, and a present trigger must carry its
    // kind-required fields. A missing trigger is allowed (triggerless
    // intent). Like the overlay block above, this is a reference check, not
    // a shape check: the schema already constrains binding shape.
    if let Some(bindings) = manifest_json
        .get("control")
        .and_then(|c| c.get("bindings"))
        .and_then(|b| b.as_array())
    {
        // Trigger rule (Prompt 08, WS-only): every present trigger names a
        // known kind and a non-empty key — the key is what a button, chord,
        // or note matches on. `companionKey` page/bank stay optional: an
        // omitted axis is a wildcard the matcher honours
        // (most-specific-wins, profile order breaks ties — documented on
        // `findCompanionEntry`, pinned by the control-plane suite). A missing
        // trigger is allowed: the intent is API-only and the deck generator
        // skips it (it cannot be button-fired). Identical triggers on two
        // bindings shadow silently, so duplicates fail by name.
        let mut seen_triggers = HashSet::new();
        for binding in bindings {
            let id = binding.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let action = binding.get("action").and_then(|v| v.as_str()).unwrap_or("");
            let canonical = canonical_action(action);
            if canonical.is_none() {
                had_errors = true;
                report.push_error(format!(
                    "invalidBinding: binding \"{id}\" names unknown action \"{action}\" (E_PREFLIGHT_FAILED)"
                ));
            }
            // What a rule may not do, a key of the show's may not either.
            if canonical.is_some_and(|a| NOT_FOR_A_SHOW.contains(&a)) {
                had_errors = true;
                report.push_error(format!(
                    "invalidBinding: binding \"{id}\": a show's key may not run {action} (SPEC §16.9b, §16.14)"
                ));
            }
            if canonical == Some("stream.start")
                && binding
                    .get("payload")
                    .is_some_and(|p| p.get("url").is_some())
            {
                had_errors = true;
                report.push_error(format!(
                    "invalidBinding: binding \"{id}\": a show's key may start the stream, but not say where it goes (SPEC §16.14)"
                ));
            }
            let payload = |key: &str| binding.get("payload").and_then(|p| p.get(key));
            if let Some(what) = canonical.and_then(|a| theirs_alone(a, payload)) {
                had_errors = true;
                report.push_error(format!(
                    "invalidBinding: binding \"{id}\": a show's key may not {what} (SPEC §16.9a, §16.11)"
                ));
            }
            // Absent payload counts as `{}`: required keys are required.
            match binding.get("payload") {
                None => {
                    for key in required_payload_keys(canonical.unwrap_or(action)) {
                        had_errors = true;
                        report.push_error(format!(
                            "invalidBinding: binding \"{id}\" action \"{action}\" payload is missing required key \"{key}\" (E_PREFLIGHT_FAILED)"
                        ));
                    }
                }
                Some(p) if !p.is_object() => {
                    had_errors = true;
                    report.push_error(format!(
                        "invalidBinding: binding \"{id}\" action \"{action}\" has non-object payload (E_PREFLIGHT_FAILED)"
                    ));
                }
                Some(p) => {
                    for key in required_payload_keys(canonical.unwrap_or(action)) {
                        if p.get(key).is_none() {
                            had_errors = true;
                            report.push_error(format!(
                                "invalidBinding: binding \"{id}\" action \"{action}\" payload is missing required key \"{key}\" (E_PREFLIGHT_FAILED)"
                            ));
                        }
                    }
                }
            }
            if let Some(trigger) = binding.get("trigger") {
                let kind = trigger.get("kind").and_then(|v| v.as_str()).unwrap_or("");
                // Empty string is not a key: `Some("")` must not pass.
                let key = trigger
                    .get("key")
                    .and_then(|v| v.as_str())
                    .filter(|k| !k.is_empty());
                let known_kind =
                    ["companionKey", "hotkey", "midi", "webButton", "osc"].contains(&kind);
                let missing_field: Option<&str> = match kind {
                    "companionKey" | "hotkey" | "midi" | "webButton" | "osc" => {
                        if key.is_none() {
                            Some("key")
                        } else {
                            None
                        }
                    }
                    _ => {
                        had_errors = true;
                        report.push_error(format!(
                            "invalidBindingTrigger: binding \"{id}\" has unknown trigger kind \"{kind}\" (E_PREFLIGHT_FAILED)"
                        ));
                        None
                    }
                };
                if let Some(field) = missing_field {
                    had_errors = true;
                    report.push_error(format!(
                        "invalidBindingTrigger: binding \"{id}\" trigger kind \"{kind}\" is missing required field \"{field}\" (E_PREFLIGHT_FAILED)"
                    ));
                } else if known_kind {
                    let page = trigger.get("page").and_then(|v| v.as_u64());
                    let bank = trigger.get("bank").and_then(|v| v.as_u64());
                    let sig = format!(
                        "{}|{}|{}|{}",
                        kind,
                        page.map_or(String::from("-"), |p| p.to_string()),
                        bank.map_or(String::from("-"), |b| b.to_string()),
                        key.unwrap_or("-")
                    );
                    if !seen_triggers.insert(sig) {
                        had_errors = true;
                        report.push_error(format!(
                            "duplicateBindingTrigger: binding \"{id}\" trigger shadows another binding's identical trigger (E_PREFLIGHT_FAILED)"
                        ));
                    }
                }
            }
        }
    }

    report.can_open = report.manifest_valid && report.errors.len() == open_without;
    report.finalize();
    Ok((report, had_errors))
}

/// A sting preset's clip and cut point (SPEC v0.4.43 row 2). Its clip must
/// be a plain video clip the package declares (`video` or `alphaVideo`, no
/// `loop`), and its cut point must fall within the clip's length at the house
/// rate: errors, since the control plane refuses a take through the first and
/// the engine would cut on the clip's last frame for the second. A sting
/// preset that names no clip, or no cut point, warns: a take through it must
/// name one. Returns true when it reported an error.
fn sting_presets(
    manifest: &serde_json::Value,
    report: &mut PreflightReport,
    house_rate: Option<u32>,
) -> bool {
    let mut had_errors = false;
    let presets = manifest
        .get("transitions")
        .and_then(|t| t.as_array())
        .cloned()
        .unwrap_or_default();
    for preset in presets {
        if preset.get("kind").and_then(|k| k.as_str()) != Some("sting") {
            continue;
        }
        let pid = preset.get("id").and_then(|x| x.as_str()).unwrap_or("");
        let Some(asset_id) = preset.get("stingAssetId").and_then(|x| x.as_str()) else {
            report.push_warning(format!(
                "stingNoClip: transition preset \"{pid}\" is a sting with no stingAssetId; a take through it must name one"
            ));
            continue;
        };
        let declared = manifest
            .get("assets")
            .and_then(|a| a.as_array())
            .and_then(|a| {
                a.iter()
                    .find(|x| x.get("id").and_then(|i| i.as_str()) == Some(asset_id))
            })
            .cloned();
        let Some(asset) = declared else {
            had_errors = true;
            report.push_error(format!(
                "badSting: transition preset \"{pid}\" plays asset \"{asset_id}\", which the package does not declare"
            ));
            continue;
        };
        let kind = asset.get("kind").and_then(|k| k.as_str()).unwrap_or("");
        if !matches!(kind, "video" | "alphaVideo") || asset.get("loop").is_some() {
            had_errors = true;
            report.push_error(format!(
                "badSting: transition preset \"{pid}\" plays asset \"{asset_id}\", which is not a plain video clip (video or alphaVideo, no loop)"
            ));
            continue;
        }
        let Some(cut) = preset.get("cutPointFrame").and_then(|c| c.as_u64()) else {
            report.push_warning(format!(
                "stingNoCutPoint: transition preset \"{pid}\" is a sting with no cutPointFrame; a take through it must name one"
            ));
            continue;
        };
        // The clip's length at the house rate, as the engine counts it, when
        // the probe read one.
        let probed = report.assets.iter().find(|a| a.id == asset_id);
        let length = match (probed, house_rate) {
            (Some(a), Some(house)) => match (a.duration_frames, a.frame_rate) {
                (Some(n), Some(rate)) if rate > 0.0 && n > 0 => {
                    Some((n as f64 * house as f64 / rate).ceil() as u64)
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(length) = length {
            if cut >= length {
                had_errors = true;
                report.push_error(format!(
                    "badSting: transition preset \"{pid}\" cuts at frame {cut}, not within its sting's {length} frames"
                ));
            }
        }
    }
    had_errors
}

/// The picture a wipe goes by (SPEC v0.4.46 row 61) is an image the package
/// declares: anything else would air as the shape under it. Returns true when
/// it reported an error.
fn wipe_pictures(manifest: &serde_json::Value, report: &mut PreflightReport) -> bool {
    let list = |key: &str| {
        manifest
            .get(key)
            .and_then(|l| l.as_array())
            .into_iter()
            .flatten()
    };
    let text = |v: &serde_json::Value, key: &str| {
        v.get(key)
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string()
    };
    let mut had_errors = false;
    for preset in list("transitions").filter(|t| text(t, "kind") == "wipe") {
        let picture = text(preset, "matteAssetId");
        if picture.is_empty() {
            continue;
        }
        let what = match list("assets").find(|a| text(a, "id") == picture) {
            Some(asset) if text(asset, "kind") == "image" => continue,
            Some(_) => "which is not a picture (an image asset)",
            None => "which the package does not declare",
        };
        had_errors = true;
        report.push_error(format!(
            "badWipe: transition preset \"{}\" goes by the picture \"{picture}\", {what}",
            text(preset, "id")
        ));
    }
    had_errors
}

/// SPEC features the schema accepts and the engine does not build yet
/// (SPEC v0.4.40 row 1). What would air as nothing is an error: an element of
/// an unbuilt kind, a chroma key, a scene that extends another. What would air
/// as something plainer is a warning: a transition preset of an unbuilt kind
/// airs as a cut, and a declared plugin is never loaded. Returns true when it
/// reported an error.
/// SPEC v0.4.46 row 10: a scene's own transition (`transitionIn`) and its
/// pairs (`transitionFrom`) name presets the package declares, and a pair
/// names an item of the rundown. A dangling name would leave the space bar
/// doing something other than what the package says, so it is an error.
fn scene_transitions(manifest: &serde_json::Value, report: &mut PreflightReport) -> bool {
    let presets: std::collections::HashSet<&str> = manifest
        .get("transitions")
        .and_then(|t| t.as_array())
        .into_iter()
        .flatten()
        .filter_map(|p| p.get("id").and_then(|i| i.as_str()))
        .collect();
    let items: Vec<&serde_json::Value> = manifest
        .get("rundown")
        .and_then(|r| r.get("items"))
        .and_then(|i| i.as_array())
        .into_iter()
        .flatten()
        .collect();
    let item_ids: std::collections::HashSet<&str> = items
        .iter()
        .filter_map(|i| i.get("id").and_then(|v| v.as_str()))
        .collect();
    let mut had_errors = false;
    for item in items {
        let id = item
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("<unnamed>");
        if let Some(p) = item.get("transitionIn").and_then(|v| v.as_str()) {
            if !presets.contains(p) {
                had_errors = true;
                report.push_error(format!(
                    "unknownTransition: item \"{id}\" comes on air by transition preset \"{p}\", which the package does not declare"
                ));
            }
        }
        let pairs = item.get("transitionFrom").and_then(|v| v.as_object());
        for (from, p) in pairs.into_iter().flatten() {
            if !item_ids.contains(from.as_str()) {
                had_errors = true;
                report.push_error(format!(
                    "unknownTransition: item \"{id}\" has a transition from item \"{from}\", which is not in the rundown"
                ));
            }
            let p = p.as_str().unwrap_or("");
            if !presets.contains(p) {
                had_errors = true;
                report.push_error(format!(
                    "unknownTransition: item \"{id}\" comes on air from \"{from}\" by transition preset \"{p}\", which the package does not declare"
                ));
            }
        }
    }
    had_errors
}

fn unbuilt_features(manifest: &serde_json::Value, report: &mut PreflightReport) -> bool {
    // The table and the words are nbe-core's, so the engine's load check
    // refuses by the same names (v0.4.44 row 4).
    let mut had_errors = false;
    for finding in nbe_core::unbuilt::unbuilt_findings(manifest) {
        match finding.severity {
            nbe_core::unbuilt::Severity::Error => {
                had_errors = true;
                report.push_error(finding.message);
            }
            nbe_core::unbuilt::Severity::Warning => report.push_warning(finding.message),
        }
    }
    had_errors
}

/// SPEC §12.11.1: worst-case resident demand of a package.
///
/// Never a failure here: preflight cannot know what machine the package will
/// play on, and refusing on a guess is worse than reporting the number
/// (§12.11.3).
///
/// This READS the manifest rather than inferring from structure. The first
/// version inferred, and was wrong by 2.6x under, 13x over, 38x over, and
/// reported 0 MiB for an hour of audio: it ignored `textureFormat` and
/// `cachePolicy` — both in the schema, both stating the answer — charged every
/// image a full house-resolution frame, and sized loops by the show's
/// resolution instead of the asset's. That is precisely the defect §17.5
/// exists to abolish, committed in the same revision that wrote §17.5.
fn resource_demand(
    manifest: &serde_json::Value,
    report: &nbe_core::PreflightReport,
) -> nbe_core::ResourceReport {
    const MIB: u64 = 1024 * 1024;
    let video = manifest.get("show").and_then(|s| s.get("video"));
    let house_w = video
        .and_then(|v| v.get("width"))
        .and_then(|v| v.as_u64())
        .unwrap_or(1920);
    let house_h = video
        .and_then(|v| v.get("height"))
        .and_then(|v| v.as_u64())
        .unwrap_or(1080);
    let declared_house_rate = video
        .and_then(|v| v.get("frameRate"))
        .and_then(|v| v.as_u64())
        .map(|r| r as u32);

    // View + preview render targets and the fallback slate, RGBA8 at house
    // resolution. Unconditional.
    let mut vram = house_w
        .saturating_mul(house_h)
        .saturating_mul(4)
        .saturating_mul(3);
    // Whether the package declares a loop: the residency note rides on it.
    let mut any_loop = false;

    for asset in manifest
        .get("assets")
        .and_then(|a| a.as_array())
        .into_iter()
        .flatten()
    {
        let id = asset.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let kind = asset.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        // One chain, shared with the loop planner: probed, else the house
        // frame.
        let (w, h) = asset_dimensions(id, manifest, report);

        match asset.get("loop") {
            Some(lm) => {
                let period = lm.get("periodFrames").and_then(|v| v.as_u64()).unwrap_or(0);

                // §12.2/§12.5: residency is a DECISION, not a declaration.
                // `cachePolicy: "auto"` means "let the budget decide", and the
                // first version honoured only the literal `"stream"` — so an
                // auto loop the budget mandates streaming for was charged as
                // resident (measured 2396 MiB where maxFrames = 32), and
                // `vramBudgetMib` was never read at all.
                //
                // The decision lives in `nbe_core::loop_cache::plan`, the same
                // function the engine uses to size its ring. One rule, one
                // implementation, across crates.
                //
                // ~~A loop the plan streams, or one declaring `cachePolicy:
                // "stream"`, is charged nothing.~~ (§2c, v0.4.8 row 13: this
                // engine does not stream loops. It decodes a loop's frames up to
                // its budget at load and holds them, whatever `cachePolicy` says,
                // so charging a loop over its budget nothing reported a residency
                // the engine does not hold.) A loop is charged the frames the
                // engine holds: its length if it fits its budget, else its
                // budget's frames. The length is the probed one; a loop preflight
                // could not probe is charged on its declared period, the worst
                // case, beside its decode error.
                any_loop = true;
                let plan = loop_plan(asset, lm, manifest, report);
                let length = report
                    .assets
                    .iter()
                    .find(|x| x.id == id)
                    .and_then(|x| x.duration_frames)
                    .map(u64::from)
                    .unwrap_or(period);
                let held = nbe_core::loop_cache::loop_held_frames(&plan, length);

                // The charge is read off the plan — format AND resolution —
                // rather than re-derived here. A second copy of the ladder is a
                // second place to be wrong about what a frame costs, and a
                // second copy of the dimensions is how the §12.5 gate and this
                // estimator came to disagree about the same loop.
                let per_frame = (plan.frame_cost_mib * MIB as f64) as u64;
                // Saturating, not wrapping. `periodFrames` has `minimum: 1`
                // and NO maximum in the schema, so a package may legally
                // declare a period near u64::MAX. That PANICKED preflight in
                // debug and wrapped in release — and a panic means no report
                // is written at all, which breaks P1's locked
                // report-on-every-run behaviour.
                vram = vram.saturating_add(held.saturating_mul(per_frame));
            }
            // §12.7: images upload whole, at their OWN size.
            None if kind == "image" => {
                vram = vram.saturating_add(w.saturating_mul(h).saturating_mul(4));
            }
            // §12.11.1's clipDemandMiB (v0.4.8 row 12): a plain clip holds its
            // head and its read-ahead window resident from show.load (§12.8.1),
            // at the engine's RGBA8 cost for its own dimensions. The length is
            // the probed one; a clip preflight could not probe charges nothing,
            // because its decode failure is already the report's error.
            None if kind == "video" || kind == "alphaVideo" => {
                let length = report
                    .assets
                    .iter()
                    .find(|x| x.id == id)
                    .and_then(|x| x.duration_frames)
                    .map(u64::from)
                    .unwrap_or(0);
                let resident = nbe_core::loop_cache::clip_resident_frames(
                    length,
                    nbe_core::loop_cache::HOUSE_GOP_FRAMES,
                );
                vram = vram
                    .saturating_add(resident.saturating_mul(w.saturating_mul(h).saturating_mul(4)));
            }
            None => {}
        }
    }

    // §8.4 makes soundboard and clip audio RAM-resident from show.load, as
    // f32: 48 kHz x 2 ch x 4 B = 384 kB/s. An hour is 1.32 GiB.
    //
    // `expectedDurationFrames` is optional in the schema, so an audio asset may
    // declare no duration. Taking the larger of declared and probed means an
    // hour of audio is no longer reported as 0 MiB — the exact scenario §12.11
    // was written for.
    let rate = declared_house_rate.unwrap_or(30) as u64;
    let audio_bytes: u64 = manifest
        .get("assets")
        .and_then(|a| a.as_array())
        .into_iter()
        .flatten()
        .filter(|a| {
            matches!(
                a.get("kind").and_then(|v| v.as_str()),
                Some("audio") | Some("video") | Some("alphaVideo")
            )
        })
        .map(|a| {
            let id = a.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let declared = a
                .get("expectedDurationFrames")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let probed = report
                .assets
                .iter()
                .find(|x| x.id == id)
                .and_then(|x| x.duration_frames)
                .map(u64::from)
                .unwrap_or(0);
            declared.max(probed).saturating_mul(AUDIO_BYTES_PER_SECOND) / rate.max(1)
        })
        // `sum()` panics on overflow in debug just as `*` did: the saturation
        // has to survive the fold, not only each term.
        .fold(0u64, u64::saturating_add);

    nbe_core::ResourceReport {
        vram_demand_mib: vram / MIB,
        audio_demand_mib: audio_bytes / MIB,
        declared_house_rate,
        // §19.2.1 (v0.4.8 row 13): the number above rests on an assumption
        // about loops, so a package with a loop carries it in words.
        residency_note: any_loop.then(|| nbe_core::loop_cache::LOOP_RESIDENCY_NOTE.to_string()),
    }
}

fn main() -> ExitCode {
    tracing_subscriber::fmt::init();

    let args = Args::parse();

    let (report, had_errors) = match run(&args.package_path, args.house_rate) {
        Ok(v) => v,
        Err(e) => {
            let mut report = PreflightReport::default();
            report.push_error(format!("{e:#}"));
            report.finalize();
            (report, true)
        }
    };

    // Write the report next to the manifest (SPEC 19.2).
    let report_path = args.package_path.join("preflight_report.json");
    match serde_json::to_string_pretty(&report) {
        Ok(json) => {
            if let Err(e) = std::fs::write(&report_path, json) {
                eprintln!("error: failed to write {}: {e}", report_path.display());
                return ExitCode::from(2);
            }
        }
        Err(e) => {
            eprintln!("error: failed to serialize preflight report: {e}");
            return ExitCode::from(2);
        }
    }

    let has_warnings = !report.warnings.is_empty();
    if had_errors {
        eprintln!(
            "preflight FAILED ({} error(s), {} warning(s)): report at {}",
            report.errors.len(),
            report.warnings.len(),
            report_path.display()
        );
        ExitCode::from(2)
    } else if has_warnings && !args.allow_warnings {
        eprintln!(
            "preflight warnings only ({} warning(s)): not air-ready without --allow-warnings. report at {}",
            report.warnings.len(),
            report_path.display()
        );
        ExitCode::from(1)
    } else {
        println!(
            "preflight OK: air-ready. report at {}",
            report_path.display()
        );
        ExitCode::from(0)
    }
}

/// Why a caption's text cannot be shown, in `caption.cue`'s words
/// (protocol.ts `captionText`), or `None` when it can.
fn caption_text_problem(text: &str) -> Option<&'static str> {
    if text.chars().any(|c| c != '\n' && c.is_control()) {
        return Some(
            "caption text carries a control character (only \\n, between two lines, is allowed)",
        );
    }
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() > 2 {
        return Some("a caption is one or two lines");
    }
    if lines.iter().any(|l| l.trim().is_empty()) {
        return Some("a caption line is empty");
    }
    if lines.iter().any(|l| l.trim().chars().count() > 42) {
        return Some("a caption line is at most 42 characters");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::REGISTERED_COMMANDS;

    /// §13.4.1's data must name exactly the commands a rule's action can name:
    /// a registered command with no effects row would cause nothing in the
    /// cycle check — a missing edge, the unsafe direction.
    #[test]
    fn every_registered_command_has_an_effects_row_and_no_other_does() {
        let effects: std::collections::BTreeSet<&str> =
            nbe_core::automation_effects::command_effects()
                .keys()
                .map(String::as_str)
                .collect();
        let registered: std::collections::BTreeSet<&str> =
            REGISTERED_COMMANDS.iter().copied().collect();
        assert_eq!(
            registered.difference(&effects).collect::<Vec<_>>(),
            Vec::<&&str>::new(),
            "registered commands with no §13.4.1 row"
        );
        assert_eq!(
            effects.difference(&registered).collect::<Vec<_>>(),
            Vec::<&&str>::new(),
            "§13.4.1 rows naming no registered command"
        );
    }
}
