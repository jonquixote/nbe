//! SPEC v0.4.46 row 84, §12.8.2: what a video does after its last picture,
//! and where each one on the View is, which is the render node's to say
//! (`crates/nbe-engine/src/clips.rs`, and its tests there).

import { test } from "node:test";
import assert from "node:assert/strict";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { EngineFrameSchema } from "./protocol.js";
import { MockRenderBridge } from "./render-bridge.js";
import { ControlPlaneState, type OwnMedia, type PackageElement, type PackageInfo, type PackageItem, type SceneElementView } from "./state.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };
const code = (c: string) => (e: unknown) => (e as { code?: string }).code === c;

const SCENES: Record<string, PackageElement[]> = {
  HOST: [
    { id: "cam", kind: "camera", cameraId: "main", z: 10 },
    { id: "report", kind: "clip", assetId: "film", z: 20, visible: false },
    { id: "goes", kind: "clip", assetId: "film", z: 30, atEnd: "hide" },
    { id: "photo", kind: "clip", assetId: "beach", z: 40 },
    { id: "round", kind: "clip", assetId: "globe", z: 50 },
    { id: "wall", kind: "videoLoop", assetId: "globe", z: 1 },
  ],
  FIELD: [{ id: "report", kind: "clip", assetId: "film", z: 1 }],
};

function show(): PackageInfo {
  const items: PackageItem[] = Object.keys(SCENES).map((id) => ({ id: id[0]!, kind: "sceneRef", sceneRef: id }));
  const own = (is: OwnMedia["is"], frames?: number) => ({ is, ...(frames === undefined ? {} : { frames }) });
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    items: new Map(items.map((i) => [i.id, i])),
    sequences: new Set(["R"]),
    scenes: new Map(Object.entries(SCENES).map(([id, elements]) => [id, { name: id, elements }])),
    elements: new Map(Object.values(SCENES).flat().map((e) => [e.id, { id: e.id, kind: e.kind, visible: true }])),
    overlays: new Set(),
    overlayFiles: new Map(),
    overlayElements: new Map(),
    overlayScenes: new Map(),
    templates: new Set(),
    breakingTemplates: new Set(),
    tickerExists: false,
    clockElements: new Set(),
    plugins: new Set(),
    automationRules: new Set(),
    automation: [],
    bindings: new Map(),
    assets: new Map([["film", "film.mp4"], ["globe", "globe.mp4"], ["beach", "beach.png"]]),
    media: new Map([["film", own("clip", 150)], ["globe", own("loop")], ["beach", own("still")]]),
    pictures: ["beach"],
    videoClips: new Set(["film"]),
    transitionPresets: new Map(),
    fallbackAssetId: "beach",
  } as unknown as PackageInfo;
}

function board() {
  const state = new ControlPlaneState();
  state.loadPackage(show());
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: noPersist };
  const run = async (command: string, payload: Record<string, unknown> = {}) =>
    (
      await dispatch(deps, buildRegistry(deps), {
        connectionId: "c1",
        role: "operator" as never,
        envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
      })
    ).data as { visible?: boolean; itemId: string };
  type View = {
    scenes: Array<{ id: string; elements: SceneElementView[] }>;
    clips: unknown[];
    rundown: { undo: { did: string } | null; items: Array<{ id: string; durationFrames: number | null }> };
  };
  const view = () => state.showStateView() as unknown as View;
  const atEnd = (scene: string, id: string) => view().scenes.find((s) => s.id === scene)!.elements.find((e) => e.id === id)!.atEnd;
  const set = (elementId: string, to: string, scope?: string) => run("element.set", { elementId, ...(scope && { scope }), patch: { atEnd: to } });
  return { state, run, view, atEnd, set, sent: () => bridge.drain().map((d) => [d.command, d.payload]) };
}

test("what a video does at its end is set for a scene or for all, and nothing else has one", async () => {
  const { state, run, view, atEnd, set, sent } = board();
  const all = () => ["cam", "report", "goes", "photo", "round", "wall"].map((id) => atEnd("HOST", id));
  assert.deepEqual(all(), [null, "stay", "hide", null, null, null]);
  await set("report", "again", "HOST");
  assert.deepEqual(sent(), [["element.set", { elementId: "report", scope: "HOST", patch: { atEnd: "again" } }]]);
  assert.deepEqual([atEnd("HOST", "report"), atEnd("FIELD", "report"), view().rundown.undo?.did], ["again", "stay", "atEnd"]);
  assert.deepEqual(state.resyncSnapshot().elementPatches, { "HOST/report": { atEnd: "again" } });
  await set("report", "hide");
  assert.deepEqual([atEnd("HOST", "report"), atEnd("FIELD", "report")], ["hide", "hide"]);
  await run("edit.undo");
  assert.deepEqual([atEnd("HOST", "report"), atEnd("FIELD", "report")], ["again", "stay"]);
  // As it was written, it is not changed.
  await set("report", "stay", "HOST");
  assert.deepEqual(state.rundownPlan()!.patches, {});
  sent();
  for (const id of ["cam", "photo", "round", "wall"]) await assert.rejects(set(id, "hide"), code("E_UNSUPPORTED_FEATURE"), id);
  await assert.rejects(set("report", "later"), code("E_BAD_PAYLOAD"));
  assert.deepEqual(sent(), []);
});

test("since when each plays, the render node says, and hears again when it starts anew", () => {
  const { state, view } = board();
  const clips = [{ sceneId: "HOST", elementId: "goes", sinceFrame: 900, frames: 150 }, { elementId: "over", sinceFrame: 100, frames: 30 }];
  const frame = { v: "0.3", kind: "clips", clips };
  assert.deepEqual(EngineFrameSchema.parse(frame), frame);
  for (const wrong of [{ sinceFrame: -1 }, { frames: 2 ** 64 }]) {
    assert.equal(EngineFrameSchema.safeParse({ ...frame, clips: [{ ...clips[0], ...wrong }] }).success, false);
  }
  const version = state.stateVersion;
  assert.equal(state.noteClips(clips), true);
  assert.equal(state.noteClips(structuredClone(clips)), false, "no news");
  assert.equal(state.stateVersion, version, "it plays by itself: no change of the show");
  assert.deepEqual(view().clips, [clips[0], { sceneId: null, ...clips[1] }]);
  assert.deepEqual((state.resyncSnapshot() as { clips: unknown }).clips, clips);
  state.loadPackage(show());
  assert.deepEqual(view().clips, [], "another show");
});

test("one that went at its end is shown again by the same press", async () => {
  const { state, run, sent } = board();
  const press = async (elementId: string) => (await run("element.toggle", { elementId, scope: "HOST" })).visible;
  state.noteClips([{ sceneId: "HOST", elementId: "goes", sinceFrame: 900, frames: 150 }]);
  state.lastKnownMasterFrame = 1049;
  assert.equal(await press("goes"), false, "it plays: it goes");
  assert.equal(await press("goes"), true);
  state.lastKnownMasterFrame = 1050;
  sent();
  assert.equal(await press("goes"), true, "it is over, and gone");
  assert.deepEqual(sent(), [["element.toggle", { elementId: "goes", scope: "HOST", visible: true }]]);
  // One whose last picture stands is to be seen, and goes.
  await run("element.set", { elementId: "goes", scope: "HOST", patch: { atEnd: "stay" } });
  assert.equal(await press("goes"), false);
});

test("a scene of a clip that plays again has no length", async () => {
  const { state, run, view } = board();
  const { itemId } = await run("rundown.add", { scene: { name: "Film", elements: [{ source: { kind: "media", id: "film" } }] }, beforeItemId: null });
  const length = () => view().rundown.items.find((i) => i.id === itemId)!.durationFrames;
  const scene = state.pkg!.items.get(itemId)!.sceneRef!;
  const clip = state.pkg!.scenes.get(scene)!.elements[0]!.id;
  assert.equal(length(), 150);
  await run("element.set", { elementId: clip, scope: scene, patch: { atEnd: "again" } });
  assert.equal(length(), null);
  await run("edit.undo");
  assert.equal(length(), 150);
});
