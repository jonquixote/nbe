//! SPEC v0.4.46 row 68: a story comes into the show whole.
//!
//! A story is several scenes made in one step: who reads, what is shown while
//! they do, who is heard. Each has its graphic, a video in one is heard or not
//! as the story wants it, and one undo takes all of it back. Which scenes a
//! kind of story has is the board's own (`Story.swift`); here they are only
//! made. The render node's half is row 37's: it is sent scenes.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { mediaFolder } from "./media.js";
import { STORY_MAX } from "./protocol.js";
import { MockRenderBridge } from "./render-bridge.js";
import { RundownPlanSchema } from "./rundown.js";
import { ControlPlaneState, type PackageElement, type PackageInfo, type PackageItem } from "./state.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };
const code = (c: string) => (e: unknown) => (e as { code?: string }).code === c;

const HOST: PackageElement[] = [{ id: "cam", kind: "camera", cameraId: "main", z: 10 }];

function show(): PackageInfo {
  const items: PackageItem[] = [{ id: "A", kind: "sceneRef", sceneRef: "HOST" }, { id: "B", kind: "sceneRef", sceneRef: "HOST" }];
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: undefined,
    items: new Map(items.map((i) => [i.id, i])),
    sequences: new Set(["R"]),
    scenes: new Map([["HOST", { name: "Host", elements: HOST }]]),
    elements: new Map(HOST.map((e) => [e.id, { id: e.id, kind: e.kind, visible: true, boxFixed: false }])),
    overlays: new Set(),
    templates: new Set(["tpl_headline", "tpl_name"]),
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

type Item = { id: string; sceneRef: string; graphics?: Array<{ templateId: string; fields: Record<string, unknown> }> };
type Sent = { command: string; payload: { added: unknown[]; graphics: unknown[]; scenes: Array<{ id: string; elements: PackageElement[] }>; media: Array<{ id: string }> } };

function board(state = new ControlPlaneState()) {
  const root = mkdtempSync(join(tmpdir(), "nbe-story-"));
  mkdirSync(mediaFolder(root, "show-1"), { recursive: true });
  for (const f of ["fire-1.mp4", "map-1.png"]) writeFileSync(join(mediaFolder(root, "show-1"), f), "x");
  state.mediaRoot ??= root;
  state.loadPackage(show());
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: noPersist };
  const run = async (command: string, payload: Record<string, unknown> = {}, role = "operator") =>
    (await dispatch(deps, buildRegistry(deps), {
      connectionId: "c1",
      role: role as never,
      envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
    })).data as { itemId: string; itemIds: string[]; did: string };
  const tell = (scenes: unknown[], beforeItemId: string | null = null) => run("rundown.add", { scenes, beforeItemId });
  const sent = () => bridge.drain().map((d) => ({ command: d.command, payload: d.payload })) as Sent[];
  const view = () => state.showStateView() as { files: Array<{ id: string }>; scenes: Array<{ id: string; name: string | null }>; rundown: { items: Item[]; changed: boolean } };
  return { state, run, tell, sent, view };
}

const cam = { source: { kind: "camera", id: "main" } };
const fire = { file: "fire-1.mp4", name: "Fire" };
/** Read in the host's own scene, over the video with its sound off, and then what is said in it. */
const FIRE = [
  { sceneId: "HOST", graphic: { templateId: "tpl_headline", fields: { headline: "Fire at the harbour" }, seconds: 8 } },
  { name: "Video: Fire", elements: [{ ...fire, audio: { muted: true } }] },
  { name: "They speak: Fire", elements: [fire], graphic: { templateId: "tpl_name", fields: { name: "Ana Ruiz" } } },
];

test("a story is in the show whole, in its order and where it was asked for, and one undo takes it back", async () => {
  const { state, run, tell, sent, view } = board();
  const { itemId, itemIds } = await tell(FIRE, "B");
  assert.equal(itemId, itemIds[0]);
  assert.deepEqual([...state.pkg!.items.keys()], ["A", ...itemIds, "B"]);
  const items = view().rundown.items.filter((i) => itemIds.includes(i.id));
  assert.deepEqual(items.map((i) => i.sceneRef), ["HOST", "scene-video-fire", "scene-they-speak-fire"]);
  assert.deepEqual(items.map((i) => (i.graphics ?? []).map((g) => [g.templateId, g.fields])), [
    [["tpl_headline", { headline: "Fire at the harbour" }]], [], [["tpl_name", { name: "Ana Ruiz" }]],
  ]);

  // The render node is told once, and has the file once.
  const [directive, ...more] = sent();
  assert.deepEqual(more, []);
  assert.equal(directive!.command, "rundown.items");
  assert.deepEqual(directive!.payload.media.map((m) => m.id), ["media-fire"]);
  const clip = { id: "media-fire", z: 0, kind: "clip", assetId: "media-fire" };
  assert.deepEqual(directive!.payload.scenes.map((s) => [s.id, s.elements]), [
    ["scene-video-fire", [{ ...clip, audio: { muted: true } }]],
    ["scene-they-speak-fire", [clip]],
  ]);
  // That is how it is planned: nothing of it is a change by hand.
  const [video] = state.sceneElementsView("scene-video-fire");
  assert.deepEqual([video!.sound, video!.declared.sound, video!.changedHere], [{ gainDb: 0, muted: true }, { gainDb: 0, muted: true }, []]);

  assert.equal((await run("edit.undo")).did, "story");
  assert.deepEqual([...state.pkg!.items.keys()], ["A", "B"]);
  assert.deepEqual([view().files, view().rundown.changed], [[], false], "nothing of it is left");
  assert.equal((await run("edit.redo")).did, "story");
  assert.deepEqual([...state.pkg!.items.keys()], ["A", ...itemIds, "B"]);
});

test("two stories of one name are two, and a scene of one that is changed keeps its sound", async () => {
  const { run, tell, state, view } = board();
  const first = await tell(FIRE);
  const second = await tell([...FIRE, FIRE[1]!]);
  assert.equal(new Set([...first.itemIds, ...second.itemIds]).size, 7);
  assert.deepEqual(view().rundown.items.map((i) => i.sceneRef).slice(5), ["HOST", "scene-video-fire-2", "scene-they-speak-fire-2", "scene-video-fire-3"]);
  await run("scene.set", { sceneId: "scene-video-fire", elements: [{ id: "media-fire" }, cam] });
  assert.equal(state.sceneElementsView("scene-video-fire").find((e) => e.id === "media-fire")!.sound!.muted, true);
});

test("a story that cannot be made whole is not made, and only a video comes with its sound set", async () => {
  const { state, tell, run, view } = board();
  const one = (element: unknown, more = {}) => [FIRE[0]!, { name: "Two", elements: [element], ...more }];
  for (const [scenes, why] of [
    [one({ file: "none-1.mp4", name: "None" }), "E_NOT_FOUND"],
    [one({ source: { kind: "guest", id: "ana" }, audio: { muted: false } }), "E_BAD_PAYLOAD"],
    [one({ ...cam, audio: { gainDb: 12 } }), "E_BAD_PAYLOAD"],
    [one(cam, { graphic: { templateId: "tpl_gone", fields: {} } }), "E_NOT_FOUND"],
    [one({ ...fire, audio: { gainDb: 13 } }), "E_BAD_PAYLOAD"],
    [[FIRE[1]!, { sceneId: "GONE" }], "E_NOT_FOUND"],
    [[{ sceneId: "HOST", name: "Both", elements: [cam] }], "E_BAD_PAYLOAD"],
    [[], "E_BAD_PAYLOAD"],
    [Array.from({ length: STORY_MAX + 1 }, () => FIRE[0]!), "E_BAD_PAYLOAD"],
  ] as const) await assert.rejects(tell([...scenes]), code(why), JSON.stringify(scenes).slice(0, 200));
  await assert.rejects(run("rundown.add", { scenes: FIRE, beforeItemId: null, graphic: FIRE[0]!.graphic }), code("E_BAD_PAYLOAD"));
  await assert.rejects(run("rundown.add", { scenes: FIRE, sceneId: "HOST", beforeItemId: null }), code("E_BAD_PAYLOAD"));
  assert.deepEqual([[...state.pkg!.items.keys()], view().files, view().scenes.length], [["A", "B"], [], 1]);
});

test("a story is kept with the show", async () => {
  const { state, tell } = board();
  const { itemIds } = await tell(FIRE);
  const plan = (state as unknown as { rundownPlan(): unknown }).rundownPlan();
  assert.deepEqual(RundownPlanSchema.parse(JSON.parse(JSON.stringify(plan))), plan);
  assert.equal(itemIds.length, 3);
});
