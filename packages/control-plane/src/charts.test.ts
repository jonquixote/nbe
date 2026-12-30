//! SPEC v0.4.46 row 70, §7.20: a chart drawn of a table of numbers.
//!
//! The show has one of its own, or is given a file; how it is shown is said
//! part by part, and airs as it is said here (`crates/nbe-core/src/chart.rs`
//! reads the file, `crates/nbe-engine/src/chart.rs` draws it).

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { mediaFolder } from "./media.js";
import { indexPackage, type PreflightReportShape } from "./package.js";
import { PLAIN_CHART, type ChartFacts, type ChartPart } from "./protocol.js";
import { MockRenderBridge } from "./render-bridge.js";
import { CHARTS_MAX, fitPlan, RundownPlanSchema } from "./rundown.js";
import { ControlPlaneState, type SceneElementView } from "./state.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };
const code = (c: string, says = /./) => (e: unknown) => (e as { code?: string }).code === c && says.test((e as Error).message);
const SHOULDER = { x: 0.6, y: 0.1, w: 0.35, h: 0.5 };
const FACTS: ChartFacts = { title: "Rain and heat", lines: [{ id: "rain", name: "Rain" }, { id: "heat", name: "Heat" }], cases: ["As it is", "With trees"] };

const ASSETS = [
  { id: "slate", kind: "image", source: "media/slate.png" },
  { id: "storm", kind: "video", source: "media/storm.mp4" },
  { id: "world", kind: "chart", source: "media/world.json" },
  { id: "lost", kind: "chart", source: "media/lost.csv" },
];

/** A show with two charts of its own, the file of one of them gone. */
function pack() {
  const dir = mkdtempSync(join(tmpdir(), "nbe-charts-"));
  mkdirSync(join(dir, "media"));
  for (const a of ASSETS) if (a.id !== "lost") writeFileSync(join(dir, a.source), "x");
  writeFileSync(join(dir, "manifest.json"), JSON.stringify({
    manifestVersion: "0.4",
    show: { id: "show-1", title: "Charts", video: { width: 1920, height: 1080, frameRate: 30 }, fallbackAssetId: "slate", outputs: {} },
    assets: ASSETS,
    scenes: [
      { id: "HOST", elements: [{ id: "cam", kind: "camera", cameraId: "main", z: 1 }] },
      { id: "WORLD", elements: [{ id: "graph", kind: "chart", assetId: "world", z: 1, chart: { look: "combined" } }, { id: "clip", kind: "clip", assetId: "storm", z: 2 }] },
    ],
    rundown: { id: "R", items: [{ id: "H", kind: "sceneRef", sceneRef: "HOST" }, { id: "W", kind: "sceneRef", sceneRef: "WORLD" }] },
  }));
  return indexPackage(dir, { assets: [{ id: "world", chart: FACTS }] } as unknown as PreflightReportShape);
}

/** That show, loaded, with these in its media folder. */
function board(files = ["rain-1.csv", "heat-1.json", "lost-1.csv", "fire-1.mp4"]) {
  const state = new ControlPlaneState();
  const root = mkdtempSync(join(tmpdir(), "nbe-charts-files-"));
  mkdirSync(mediaFolder(root, "show-1"), { recursive: true });
  for (const f of files) writeFileSync(join(mediaFolder(root, "show-1"), f), "x");
  state.mediaRoot = root;
  state.loadPackage(pack());
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: noPersist };
  const run = async (command: string, payload: Record<string, unknown> = {}) =>
    (
      await dispatch(deps, buildRegistry(deps), {
        connectionId: "c1",
        role: "operator" as never,
        envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
      })
    ).data as { itemId: string; elements: string[] };
  const chart = (elementId: string, chart: unknown, scope?: string) => run("element.set", { elementId, ...(scope && { scope }), patch: { chart } });
  const seen = (sceneId: string, id: string): SceneElementView => state.sceneElementsView(sceneId).find((e) => e.id === id)!;
  const sent = () => bridge.drain().map(({ command, payload }) => ({ command, payload: payload as Record<string, never> }));
  const media = (id: string) => state.mediaView().find((m) => m.id === id)!;
  return { state, run, chart, seen, sent, media };
}

test("how a chart is shown is said part by part, and the rest is as the show has it", async () => {
  const { state, run, chart, seen, sent } = board();
  assert.equal(seen("WORLD", "clip").chart, null, "what is no chart");
  assert.deepEqual(seen("WORLD", "graph").chart, { look: "combined", lines: null });

  await chart("graph", { lines: ["rain"] }, "WORLD");
  assert.deepEqual(sent(), [{ command: "element.set", payload: { elementId: "graph", scope: "WORLD", patch: { chart: { lines: ["rain"] } } } }]);
  await chart("graph", { look: "panels" });
  assert.deepEqual(seen("WORLD", "graph").chart, { look: "panels", lines: ["rain"] });
  assert.deepEqual(seen("WORLD", "graph").declared.chart, { look: "combined", lines: null });
  assert.deepEqual(state.resyncSnapshot().elementPatches, { graph: { chart: { look: "panels" } }, "WORLD/graph": { chart: { lines: ["rain"] } } });
  assert.equal((state.showStateView().rundown as { undo: { did: string } }).undo.did, "chart");
  await run("edit.undo");
  assert.equal(seen("WORLD", "graph").chart!.look, "combined");

  // As the show has it is no change, and nothing is kept of it.
  await chart("graph", { lines: null }, "WORLD");
  assert.deepEqual(state.rundownPlan()!.patches, {});
});

test("a chart goes from one look to the other, and to another place, in one change that takes a while", async () => {
  const { run, sent, seen } = board();
  const patch = { transform: { x: 0, y: 0, w: 1, h: 1 }, chart: { look: "panels" }, frame: { opacity: 0 } };
  await run("element.set", { elementId: "graph", scope: "WORLD", patch, overFrames: 20 });
  assert.deepEqual(sent(), [{ command: "element.set", payload: { elementId: "graph", scope: "WORLD", patch, overFrames: 20 } }]);
  assert.equal(seen("WORLD", "graph").chart!.look, "panels");
});

test("a table put into the show is a chart, and the render node says what is in it", async () => {
  const { state, run, seen, sent, media } = board();
  const { itemId } = await run("rundown.add", { file: "rain-1.csv", name: "Rain", beforeItemId: null });
  const [directive] = sent();
  assert.deepEqual((directive!.payload as unknown as { media: Array<{ id: string; kind: string }> }).media.map((m) => [m.id, m.kind]), [["media-rain", "chart"]]);
  const item = () => (state.showStateView().rundown as { items: Array<{ id: string; clip: boolean; durationFrames: number | null }> }).items.find((i) => i.id === itemId)!;
  assert.deepEqual([media("media-rain").kind, media("media-rain").chart], ["chart", null]);
  state.noteMedia([{ id: "media-rain", state: "ready", transform: { x: 0, y: 0, w: 1, h: 1 }, hasAudio: false, chart: FACTS }]);
  assert.deepEqual(media("media-rain").chart, FACTS);
  assert.deepEqual([item().clip, item().durationFrames], [false, null], "nothing of it plays");
  assert.deepEqual([seen("media-rain", "media-rain").kind, seen("media-rain", "media-rain").chart], ["chart", PLAIN_CHART]);
  // One of the show's own was read before the show.
  assert.deepEqual([media("world").kind, media("world").chart, media("world").shape], ["chart", FACTS, null]);
});

test("a chart is put into a scene as it is to be shown", async () => {
  const { state, run, seen, sent } = board();
  const together: ChartPart = { look: "combined", lines: ["heat"] };
  const { elements } = await run("scene.set", {
    sceneId: "HOST",
    elements: [
      { id: "cam" },
      // By the name the other scene has for it: a Move takes it from one to the other.
      { source: { kind: "media", id: "world" }, box: SHOULDER, frame: { heading: "The world" }, chart: together },
      { file: "heat-1.json", name: "Heat", box: SHOULDER, chart: { look: "combined" } },
    ],
  });
  assert.deepEqual(elements, ["cam", "graph", "media-heat"]);
  const made = (sent()[0]!.payload as unknown as { scenes: Array<{ elements: unknown[] }> }).scenes[0]!.elements;
  assert.deepEqual(made[1], { id: "graph", z: 1, transform: SHOULDER, frame: { heading: "The world" }, chart: together, kind: "chart", assetId: "world" });
  assert.deepEqual([seen("HOST", "graph").chart, seen("HOST", "graph").box], [together, SHOULDER], "its box is its own, whatever its frame");
  assert.deepEqual(seen("HOST", "media-heat").chart, { look: "combined", lines: null });
  // The next night it is as it was made.
  const plan = RundownPlanSchema.parse(JSON.parse(JSON.stringify(state.rundownPlan())));
  const fresh = pack();
  assert.deepEqual(fitPlan(plan, fresh.items, fresh), state.rundownPlan());

  await run("rundown.add", { scene: { name: "Whole", elements: [{ source: { kind: "media", id: "world" }, chart: { look: "combined" } }] }, beforeItemId: null });
  assert.equal(seen("scene-whole", "graph").chart!.look, "combined");
});

test("what a chart does not have is refused, and what is no chart has no look of one", async () => {
  const { state, run, chart } = board();
  const before = JSON.stringify(state.resyncSnapshot());
  await assert.rejects(chart("clip", { look: "panels" }, "WORLD"), code("E_UNSUPPORTED_FEATURE", /clip is no chart/));
  for (const patch of [{ effects: { blur: 1 } }, { chromaKey: { enabled: true } }, { transform: { crop: { w: 0.5 } } }]) {
    await assert.rejects(run("element.set", { elementId: "graph", scope: "WORLD", patch }), code("E_UNSUPPORTED_FEATURE", /is a chart, which is drawn whole/), JSON.stringify(patch));
  }
  for (const bad of [{ look: "pie" }, { lines: [] }, { lines: [1] }, { lines: Array(9).fill("rain") }, { color: "#ffffff" }, true]) {
    await assert.rejects(chart("graph", bad, "WORLD"), code("E_BAD_PAYLOAD"), JSON.stringify(bad));
  }
  const world = { source: { kind: "media", id: "world" } };
  for (const [wanted, says] of [
    [{ ...world, audio: { muted: true } }, /a chart has no sound/],
    [{ source: { kind: "media", id: "storm" }, chart: { look: "combined" } }, /storm is no chart/],
    [{ source: { kind: "camera", id: "main" }, chart: { look: "combined" } }, /is no chart/],
    [{ file: "fire-1.mp4", name: "Fire", chart: { look: "combined" } }, /is no chart/],
    [{ slides: { pictures: [{ file: "rain-1.csv", name: "Rain" }] } }, /a slideshow shows pictures/],
  ] as const) {
    await assert.rejects(run("scene.set", { sceneId: "HOST", elements: [wanted] }), code("E_BAD_PAYLOAD", says), JSON.stringify(wanted));
  }
  await assert.rejects(run("transition.set", { kind: "wipe", shape: "picture", picture: { file: "rain-1.csv", name: "Rain" } }), code("E_BAD_PAYLOAD"));
  assert.equal(JSON.stringify(state.resyncSnapshot()), before);
});

test("a chart that is missing is found again as a chart, and by nothing else", async () => {
  const { run, media } = board();
  assert.deepEqual([media("lost").kind, media("lost").state], ["chart", "missing"]);
  await assert.rejects(run("asset.set", { files: [{ assetId: "lost", file: "fire-1.mp4", name: "Fire" }] }), code("E_BAD_PAYLOAD", /lost\.csv is a chart: choose a \.json or a \.csv/));
  await run("asset.set", { files: [{ assetId: "lost", file: "lost-1.csv", name: "Lost" }] });
  assert.notEqual(media("lost").state, "missing");
});

test(`a show has ${CHARTS_MAX} charts put into it at most`, async () => {
  const names = Array.from({ length: CHARTS_MAX + 1 }, (_, i) => `rain-${i + 1}.csv`);
  const { run } = board(names);
  for (const file of names.slice(0, CHARTS_MAX)) await run("rundown.add", { file, name: "Rain", beforeItemId: null });
  await assert.rejects(run("rundown.add", { file: names.at(-1), name: "Rain", beforeItemId: null }), code("E_FORBIDDEN_STATE", /already has \d+ charts/));
});
