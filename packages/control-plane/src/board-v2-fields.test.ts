//! Board v2's control-plane fields (2026-12-04): what an operator surface needs
//! to tell "on air" from "connected" and "muted", and to run the take timers.
//! - the status snapshot: `viewItemStartFrame` (the on-air clock; before this
//!   only the render node's resync carried it), `viewSources` and
//!   `previewSources` (the live sources each bus's item puts on air),
//!   `audioBuses` (each bus's mute and gain), `guests` (each guest's mute);
//! - `show.getState`'s items: `sceneRef`;
//! - the tick: `recordLiveSince` and `streamLiveSince`.

import { test } from "node:test";
import assert from "node:assert/strict";

import { ControlPlaneState, type PackageInfo, type PackageItem } from "./state.js";
import { buildTick, newWorldTelemetry } from "./telemetry.js";

function pkg(): PackageInfo {
  const items = new Map<string, PackageItem>([
    ["A1", { id: "A1", kind: "sceneRef", sceneRef: "SCN_DESK" }],
    ["B1", { id: "B1", kind: "sceneRef", sceneRef: "SCN_TWO" }],
    ["C1", { id: "C1", kind: "live", sourceId: "camera:wide" }],
    ["D1", { id: "D1", kind: "sceneRef", sceneRef: "SCN_SLATE" }],
  ]);
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: undefined,
    items,
    sequences: new Set(["R"]),
    scenes: new Map([
      ["SCN_DESK", { elements: [{ id: "cam", kind: "camera", cameraId: "main" }, { id: "lt", kind: "lowerThird" }] }],
      ["SCN_TWO", { elements: [{ id: "cam", kind: "camera", cameraId: "main" }, { id: "g", kind: "guest", guestId: "g1" }] }],
      ["SCN_SLATE", { elements: [{ id: "img", kind: "image" }] }],
    ]),
    elements: new Map(),
    overlays: new Set(),
    templates: new Set(),
    breakingTemplates: new Set(),
    tickerExists: false,
    clockElements: new Set(),
    plugins: new Set(),
    automationRules: new Set(),
    automation: [],
    bindings: new Map(),
    assets: new Map(),
    transitionPresets: new Map(),
    fallbackAssetId: undefined,
  } as unknown as PackageInfo;
}

test("sourcesOf: a scene's cameras and guests, a live item's own source, nothing for a slate or no item", () => {
  const state = new ControlPlaneState();
  state.loadPackage(pkg());
  assert.deepEqual(state.sourcesOf("A1"), ["camera:main"]);
  assert.deepEqual(state.sourcesOf("B1"), ["camera:main", "guest:g1"]);
  assert.deepEqual(state.sourcesOf("C1"), ["camera:wide"]);
  assert.deepEqual(state.sourcesOf("D1"), []);
  assert.deepEqual(state.sourcesOf(null), []);
  assert.deepEqual(state.sourcesOf("nope"), []);
});

test("the status snapshot carries the View's start frame, both buses' sources, the bus mutes and the guests' mutes", () => {
  const state = new ControlPlaneState();
  state.loadPackage(pkg());
  state.viewItem = "B1";
  state.viewItemStartFrame = 5400;
  state.previewItem = "A1";
  state.audioBuses.set("mic", { muted: true, gainDb: -3 });
  state.audioBuses.set("sfx", { muted: false });
  state.guests.set("g1", { guestId: "g1", displayName: "Ana", layout: "pip", muted: true, letIn: true, returnConfig: { mode: "programMinusSelf", includeOtherGuests: false } });
  const s = state.statusSnapshot();
  assert.equal(s["viewItemStartFrame"], 5400);
  assert.deepEqual(s["viewSources"], ["camera:main", "guest:g1"]);
  assert.deepEqual(s["previewSources"], ["camera:main"]);
  assert.deepEqual(s["audioBuses"], { mic: { muted: true, gainDb: -3 }, sfx: { muted: false, gainDb: null } });
  assert.deepEqual(s["guests"], [{ guestId: "g1", displayName: "Ana", muted: true, letIn: true, message: null }]);
  state.viewItem = null;
  assert.equal(state.statusSnapshot()["viewItemStartFrame"], null, "no View item: no start frame");
});

test("show.getState's items carry their sceneRef", () => {
  const state = new ControlPlaneState();
  state.loadPackage(pkg());
  const items = (state.showStateView()["rundown"] as { items: Array<{ id: string; sceneRef: string | null }> }).items;
  assert.deepEqual(items.map((i) => [i.id, i.sceneRef]), [["A1", "SCN_DESK"], ["B1", "SCN_TWO"], ["C1", null], ["D1", "SCN_SLATE"]]);
});

test("recordLiveSince and streamLiveSince: set when the output goes live, held while live, cleared when it stops; on every tick", () => {
  const state = new ControlPlaneState();
  state.loadPackage(pkg());
  const world = newWorldTelemetry();
  assert.equal(buildTick(state, world, 1000).recordLiveSince, null);
  state.recordState = "recording";
  assert.equal(buildTick(state, world, 2000).recordLiveSince, 2000);
  assert.equal(buildTick(state, world, 9000).recordLiveSince, 2000, "held while recording");
  state.streamState = "live";
  assert.equal(buildTick(state, world, 9500).streamLiveSince, 9500);
  state.recordState = "idle";
  const t = buildTick(state, world, 10_000);
  assert.equal(t.recordLiveSince, null, "cleared when it stops");
  assert.equal(t.streamLiveSince, 9500);
  state.recordState = "recording";
  assert.equal(buildTick(state, world, 12_000).recordLiveSince, 12_000, "a new take starts its own clock");
});

test("v0.4.26: the engine's load passes through from a fresh report, -1 without one (never a fabricated 0)", () => {
  const state = new ControlPlaneState();
  const world = newWorldTelemetry();
  const none = buildTick(state, world, 1000);
  assert.deepEqual([none.engineCpuPercent, none.frameWorkMsMax, none.frameWorkMsMean], [-1, -1, -1], "no engine report");
  world.last = {
    receivedAt: 1000,
    frame: { engineCpuPercent: 37.5, frameWorkMsMax: 11.25, frameWorkMsMean: 4.5 },
  } as unknown as NonNullable<typeof world.last>;
  const fresh = buildTick(state, world, 1500);
  assert.deepEqual([fresh.engineCpuPercent, fresh.frameWorkMsMax, fresh.frameWorkMsMean], [37.5, 11.25, 4.5]);
  const stale = buildTick(state, world, 1000 + 2001);
  assert.equal(stale.engineCpuPercent, -1, "a stale report is no measurement");
});

test("v0.4.28: the program's loudness and true peak pass through from a fresh report, -1 without one", () => {
  const state = new ControlPlaneState();
  const world = newWorldTelemetry();
  const read = (t: ReturnType<typeof buildTick>) => [t.programMomentaryLufs, t.programShortTermLufs, t.programIntegratedLufs, t.programTruePeakDbtp];
  assert.deepEqual(read(buildTick(state, world, 1000)), [-1, -1, -1, -1], "no engine report");
  world.last = {
    receivedAt: 1000,
    frame: { programMomentaryLufs: -15.25, programShortTermLufs: -16.5, programIntegratedLufs: -16, programTruePeakDbtp: -1.75 },
  } as unknown as NonNullable<typeof world.last>;
  assert.deepEqual(read(buildTick(state, world, 1500)), [-15.25, -16.5, -16, -1.75]);
  assert.deepEqual(read(buildTick(state, world, 1000 + 2001)), [-1, -1, -1, -1], "a stale report is no measurement");
});

test("v0.4.30: the master auto-level passes through from a fresh report, with v0.4.39's profile and target source; null without one", () => {
  const state = new ControlPlaneState();
  const world = newWorldTelemetry();
  assert.equal(buildTick(state, world, 1000).audioAutoLevel, null, "no engine report");
  const line = { enabled: true, source: "default", targetLufs: -14, gainDb: 1.5, profile: "streaming-14", targetSource: "profile" };
  world.last = { receivedAt: 1000, frame: { audioAutoLevel: line } } as unknown as NonNullable<typeof world.last>;
  assert.deepEqual(buildTick(state, world, 1500).audioAutoLevel, line);
  assert.equal(buildTick(state, world, 1000 + 2001).audioAutoLevel, null, "a stale report is no measurement");
});

test("v0.4.35: the master spectrum passes through from a fresh report; null while off, or without one", () => {
  const state = new ControlPlaneState();
  const world = newWorldTelemetry();
  assert.equal(buildTick(state, world, 1000).masterSpectrumDb, null, "no engine report");
  world.last = { receivedAt: 1000, frame: {} } as unknown as NonNullable<typeof world.last>;
  assert.equal(buildTick(state, world, 1500).masterSpectrumDb, null, "the analyzer off: the engine omits it");
  const bands = Array.from({ length: 30 }, (_, i) => -60 + i);
  world.last = { receivedAt: 1000, frame: { masterSpectrumDb: bands } } as unknown as NonNullable<typeof world.last>;
  assert.deepEqual(buildTick(state, world, 1500).masterSpectrumDb, bands);
  assert.equal(buildTick(state, world, 1000 + 2001).masterSpectrumDb, null, "a stale report is no measurement");
});

test("v0.4.29: the master compressor passes through from a fresh report; null and -1 without one", () => {
  const state = new ControlPlaneState();
  const world = newWorldTelemetry();
  const none = buildTick(state, world, 1000);
  assert.deepEqual([none.audioCompressor, none.masterCompressorGrDb], [null, -1], "no engine report");
  const line = { preset: "gentle", source: "default", thresholdDbfs: -20, ratio: 2, kneeDb: 6, attackMs: 10, releaseMs: 200 };
  world.last = { receivedAt: 1000, frame: { audioCompressor: line, masterCompressorGrDb: 2.5 } } as unknown as NonNullable<typeof world.last>;
  const fresh = buildTick(state, world, 1500);
  assert.deepEqual([fresh.audioCompressor, fresh.masterCompressorGrDb], [line, 2.5]);
  const stale = buildTick(state, world, 1000 + 2001);
  assert.deepEqual([stale.audioCompressor, stale.masterCompressorGrDb], [null, -1], "a stale report is no measurement");
});

test("v0.4.27: the engine's GPU line passes through from a fresh report, null without one", () => {
  const state = new ControlPlaneState();
  const world = newWorldTelemetry();
  assert.equal(buildTick(state, world, 1000).gpu, null);
  const gpu = { setting: "discrete", source: "default", adapter: "AMD Radeon Pro 555X", kind: "discrete" };
  world.last = { receivedAt: 1000, frame: { gpu } } as unknown as NonNullable<typeof world.last>;
  assert.deepEqual(buildTick(state, world, 1500).gpu, gpu);
  assert.equal(buildTick(state, world, 1000 + 2001).gpu, null, "a stale report is no GPU line");
});
