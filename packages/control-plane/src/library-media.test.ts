//! SPEC v0.4.46 row 64: the show's own videos and pictures, to put into a
//! scene by hand as the files put into the show are.
//!
//! The library lists them, an element made of one shows it whole in its place,
//! and a scene that lies on a clip is as long as that clip.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { mediaFolder } from "./media.js";
import { indexPackage, type PreflightReportShape } from "./package.js";
import { MockRenderBridge } from "./render-bridge.js";
import { fitPlan, RundownPlanSchema } from "./rundown.js";
import { ControlPlaneState, type SceneElementView } from "./state.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };
const code = (c: string, says = /./) => (e: unknown) => (e as { code?: string }).code === c && says.test((e as Error).message);
const CORNER = { x: 0.6, y: 0.1, w: 0.3, h: 0.3 };

const video = (id: string, more = {}) => ({ id, kind: "video", source: `media/${id}.mp4`, ...more });
const image = (id: string) => ({ id, kind: "image", source: `media/${id}.png` });
const ASSETS = [
  image("slate"), video("storm"), video("sky", { loop: { periodFrames: 60 } }), image("tower"), image("map"),
  { id: "swoosh", kind: "alphaVideo", source: "media/swoosh.mov" }, image("rings"), { id: "horn", kind: "audio", source: "media/horn.wav" }, video("lost"),
];

/** What preflight measured: a tall picture, one a hair off the View's shape, and a clip slower than the show. */
const REPORT = {
  assets: [
    { id: "storm", width: 1920, height: 1080, durationFrames: 250, frameRate: 25 },
    { id: "tower", width: 540, height: 1080 },
    { id: "map", width: 1920, height: 1078 },
  ],
} as unknown as PreflightReportShape;

function pack(report: PreflightReportShape | null = REPORT) {
  const dir = mkdtempSync(join(tmpdir(), "nbe-library-"));
  mkdirSync(join(dir, "media"));
  for (const a of ASSETS) if (a.id !== "lost") writeFileSync(join(dir, a.source), "x");
  writeFileSync(join(dir, "manifest.json"), JSON.stringify({
    manifestVersion: "0.4",
    show: { id: "show-1", title: "Library", video: { width: 1920, height: 1080, frameRate: 30 }, fallbackAssetId: "slate", outputs: {} },
    assets: ASSETS,
    transitions: [{ id: "T1", kind: "sting", stingAssetId: "swoosh" }, { id: "T2", kind: "wipe", matteAssetId: "rings" }],
    scenes: [
      { id: "HOST", elements: [{ id: "cam", kind: "camera", cameraId: "main", z: 1 }] },
      // A graphic may name a file; it does not show it.
      { id: "STORM", elements: [{ id: "storm-clip", kind: "clip", assetId: "storm", z: 1 }, { id: "card", kind: "graphic", assetId: "map", z: 2 }] },
    ],
    rundown: { id: "R", items: [{ id: "H", kind: "sceneRef", sceneRef: "HOST" }] },
  }));
  return indexPackage(dir, report);
}

function board(pkg = pack()) {
  const state = new ControlPlaneState();
  const root = mkdtempSync(join(tmpdir(), "nbe-library-files-"));
  mkdirSync(mediaFolder(root, "show-1"), { recursive: true });
  for (const f of ["fire-1.mp4", "lost-1.mp4"]) writeFileSync(join(mediaFolder(root, "show-1"), f), "x");
  state.mediaRoot = root;
  state.loadPackage(pkg);
  const deps: DispatchDeps = { state, bridge: new MockRenderBridge(), persistence: noPersist };
  const run = async (command: string, payload: Record<string, unknown>) =>
    (
      await dispatch(deps, buildRegistry(deps), {
        connectionId: "c1",
        role: "operator" as never,
        envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
      })
    ).data as { itemId: string };
  const view = () =>
    state.showStateView() as {
      scenes: Array<{ id: string; elements: SceneElementView[] }>;
      media: Array<{ id: string; name: string | null; kind: string; state: string; path: string; durationFrames: number | null; shape: number | null }>;
      rundown: { items: Array<{ id: string; sceneRef: string; durationFrames: number | null }> };
    };
  const seen = (sceneId: string, elementId: string) => view().scenes.find((s) => s.id === sceneId)?.elements.find((e) => e.id === elementId);
  const made = async (id: string, box?: object) => {
    const { itemId } = await run("rundown.add", { scene: { name: "New", elements: [{ source: { kind: "media", id }, ...(box && { box }) }] }, beforeItemId: null });
    const item = view().rundown.items.find((i) => i.id === itemId)!;
    return { item, sent: state.changedScenes().find((s) => s.id === item.sceneRef)!.elements };
  };
  return { state, pkg, run, view, seen, made, folder: mediaFolder(root, "show-1") };
}

test("the library has every video and picture but the slate and what transitions are made of", () => {
  const { view, pkg } = board();
  assert.deepEqual(view().media.map((m) => [m.id, m.kind, m.state, m.name]), [
    ["storm", "video", "ready", null], ["sky", "video", "ready", null], ["tower", "image", "ready", null], ["map", "image", "ready", null], ["lost", "video", "missing", null],
  ]);
  assert.equal(view().media[0]!.path, join(pkg.packagePath, "media/storm.mp4"));
  // 250 frames of 25 a second, in a show of 30; a loop and a picture have no end.
  assert.deepEqual(view().media.map((m) => m.durationFrames), [300, null, null, null, null]);
});

test("a file put into the show is in it too, after the show's own", async () => {
  const { run, view, folder } = board();
  await run("rundown.add", { file: "fire-1.mp4", name: "Fire", beforeItemId: null });
  assert.deepEqual(view().media.at(-1), { id: "media-fire", name: "Fire", kind: "video", state: "loading", path: join(folder, "fire-1.mp4"), durationFrames: null, shape: null, chart: null });
});

test("a scene of one of the show's clips plays it, and is as long as it", async () => {
  const { made } = board();
  const { item, sent } = await made("storm");
  // It takes the id the show knows the clip by, so a MOVE from its scene to
  // this one finds it, and nothing but what a manifest may say is sent.
  assert.deepEqual(sent, [{ id: "storm-clip", z: 0, kind: "clip", assetId: "storm" }]);
  assert.equal(item.durationFrames, 300);
});

test("a loop is put in as a loop, and has no length", async () => {
  const { made } = board();
  const { item, sent } = await made("sky");
  assert.deepEqual(sent, [{ id: "sky", z: 0, kind: "videoLoop", assetId: "sky" }]);
  assert.equal(item.durationFrames ?? null, null);
});

test("a picture is shown whole, in the middle of its place, to the viewers and on the board", async () => {
  const { made, seen } = board();
  const whole = await made("tower");
  // Half as wide as high, in a View of 16 to 9.
  const w = 540 / 1920;
  assert.deepEqual(whole.sent[0]!.transform, { x: (1 - w) / 2, y: 0, w, h: 1 });
  assert.deepEqual(seen(whole.item.sceneRef, "tower")!.box, whole.sent[0]!.transform);
  const { item, sent } = await made("tower", CORNER);
  const t = sent[0]!.transform!;
  assert.ok(Math.abs(t.w! - CORNER.h * w) < 1e-9 && Math.abs(t.h! - CORNER.h) < 1e-9, JSON.stringify(t));
  assert.ok(Math.abs(t.x! + t.w! / 2 - (CORNER.x + CORNER.w / 2)) < 1e-9);
  assert.deepEqual(seen(item.sceneRef, "tower")!.box, t);
  // One a hair off the View's shape fills it, with no line at its edge.
  assert.deepEqual((await made("map")).sent[0]!.transform, { x: 0, y: 0, w: 1, h: 1 });
});

test("one that was not measured fills its place", async () => {
  const { made } = board(pack(null));
  assert.deepEqual((await made("tower", CORNER)).sent[0]!.transform, CORNER);
  assert.equal((await made("storm")).item.durationFrames ?? null, null);
});

test("a graphic that names a file is not taken for it", async () => {
  const { made } = board();
  assert.equal((await made("map")).sent[0]!.id, "map");
});

test("what is not there, or not to be shown, is refused by name", async () => {
  const { made, run } = board();
  await assert.rejects(made("lost"), code("E_ASSET_MISSING", /lost\.mp4 is missing/));
  for (const id of ["horn", "slate", "swoosh", "nothing"]) await assert.rejects(made(id), code("E_NOT_FOUND", new RegExp(id)));
  await run("asset.set", { files: [{ assetId: "lost", file: "lost-1.mp4", name: "Lost" }] });
  assert.deepEqual((await made("lost")).sent[0], { id: "lost", z: 0, kind: "clip", assetId: "lost" });
});

test("a command cannot say what kind of file it is", async () => {
  const { run } = board();
  await assert.rejects(run("rundown.add", { scene: { name: "New", elements: [{ source: { kind: "media", id: "sky", own: "clip" } }] }, beforeItemId: null }), code("E_BAD_PAYLOAD"));
});

test("the show opens the way it was left, but for a file its package has no more", async () => {
  const { made, state } = board();
  const { item } = await made("tower");
  const kept = RundownPlanSchema.parse(JSON.parse(JSON.stringify(state.rundownPlan())));
  const pkg = pack(); // read anew, as an opening show is
  const same = fitPlan(kept, pkg.items, pkg);
  assert.deepEqual(same.scenes, kept.scenes);
  const less = { ...pkg, assets: new Map([...pkg.assets].filter(([id]) => id !== "tower")) };
  assert.deepEqual(fitPlan(kept, pkg.items, less).scenes.find((s) => s.id === item.sceneRef)?.elements, []);
});
