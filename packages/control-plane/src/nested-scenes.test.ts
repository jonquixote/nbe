//! SPEC v0.4.46 row 60: a scene in a scene, and groups.
//!
//! The operator puts one scene of the show into another, and makes one thing
//! of several. What is seen through a scene is on the air with it. The render
//! node's half is `crates/nbe-engine/tests/made_scenes.rs`, and the rule of how
//! far scenes go into one another is `crates/nbe-core/src/scene_graph.rs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { mediaFolder } from "./media.js";
import { MockRenderBridge } from "./render-bridge.js";
import { fitPlan, RundownPlanSchema } from "./rundown.js";
import { nestingFault, type ShowScene } from "./scenes.js";
import { ControlPlaneState, type PackageElement, type PackageInfo, type PackageItem } from "./state.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };
const code = (c: string, says = /./) => (e: unknown) => (e as { code?: string }).code === c && says.test((e as Error).message);
const CORNER = { x: 0.6, y: 0.1, w: 0.35, h: 0.35 };
const HALF = { x: 0.5, y: 0, w: 0.5, h: 0.5 };

const SCENES: Record<string, PackageElement[]> = {
  HOST: [
    { id: "cam", kind: "camera", cameraId: "main", z: 10 },
    { id: "logo", kind: "clip", assetId: "logo_png", z: 30, transform: { x: 0.8, y: 0, w: 0.1, h: 0.1 } },
    { id: "name", kind: "templateGraphic", templateId: "lt", z: 40 },
  ],
  TALK: [{ id: "ana", kind: "guest", guestId: "guest1", z: 5, transform: CORNER }],
  CLIP: [{ id: "film", kind: "clip", assetId: "film_mp4", z: 0 }],
  // As a show has them written: two in a corner, and another scene over them.
  DUO: [
    { id: "duo", kind: "group", z: 10, children: ["left", "right"], transform: HALF },
    { id: "left", kind: "camera", cameraId: "main", z: 1, transform: { x: 0, y: 0, w: 0.5, h: 1 } },
    { id: "right", kind: "guest", guestId: "guest1", z: 2, transform: { x: 0.5, y: 0, w: 0.5, h: 1 } },
    { id: "film-in-it", kind: "sceneRef", sceneRef: "CLIP", z: 20 },
  ],
};

function show(more: Partial<PackageInfo> = {}, written = SCENES): PackageInfo {
  const items: PackageItem[] = [
    { id: "A", kind: "sceneRef", sceneRef: "HOST" },
    { id: "B", kind: "sceneRef", sceneRef: "TALK" },
    { id: "D", kind: "sceneRef", sceneRef: "DUO" },
  ];
  const all = Object.values(written).flat();
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    items: new Map(items.map((i) => [i.id, i])),
    sequences: new Set(["R"]),
    scenes: new Map(Object.entries(written).map(([id, elements]) => [id, { name: `${id[0]}${id.slice(1).toLowerCase()}`, elements }])),
    elements: new Map(all.map((e) => [e.id, { id: e.id, kind: e.kind, visible: true, boxFixed: e.kind === "templateGraphic" }])),
    overlays: new Set(["OV"]),
    overlayFiles: new Map([["OV", []]]),
    overlayScenes: new Map([["OV", ["CLIP"]]]),
    templates: new Set(["lt"]),
    breakingTemplates: new Set(),
    tickerExists: false,
    clockElements: new Set(),
    plugins: new Set(),
    automationRules: new Set(),
    automation: [],
    bindings: new Map(),
    assets: new Map([["logo_png", "logo.png"], ["film_mp4", "film.mp4"]]),
    transitionPresets: new Map(),
    ...more,
  } as unknown as PackageInfo;
}

type SceneView = { id: string; name: string; elements: Array<{ id: string; kind: string; source: unknown; group: string | null; box: { x: number; y: number; w: number; h: number } }> };

function board(pkg = show()) {
  const state = new ControlPlaneState();
  const root = mkdtempSync(join(tmpdir(), "nbe-nested-"));
  mkdirSync(mediaFolder(root, "show-1"), { recursive: true });
  for (const f of ["storm-1.mp4", "map-1.png"]) writeFileSync(join(mediaFolder(root, "show-1"), f), "x");
  state.mediaRoot = root;
  state.loadPackage(pkg);
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: noPersist };
  const run = async (command: string, payload: Record<string, unknown> = {}, role = "operator") =>
    (
      await dispatch(deps, buildRegistry(deps), {
        connectionId: "c1",
        role: role as never,
        envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
      })
    ).data as { itemId: string; elements: string[]; did: string };
  const set = (sceneId: string, elements: unknown[], role?: string) => run("scene.set", { sceneId, elements }, role);
  const make = (name: string, elements: unknown[]) => run("rundown.add", { scene: { name, elements }, beforeItemId: null });
  const sent = () => bridge.drain().map((d) => d.payload as { scenes: Array<{ id: string; elements: PackageElement[] }>; elementPatches?: Record<string, unknown> });
  const view = () => state.showStateView() as { scenes: SceneView[]; files: Array<{ id: string }>; rundown: { undo: { did: string } | null; items: Array<{ id: string; clip: boolean; media: { name: string } | null }> } };
  const scene = (id: string) => view().scenes.find((s) => s.id === id)?.elements ?? [];
  /** What is in a scene, the lowest first, each group round what is in it. */
  const inside = (id: string) => {
    const all = [...scene(id)].reverse();
    const of = (g: string | null): string => all.filter((e) => e.group === g).map((e) => (e.kind === "group" ? `${e.id}(${of(e.id)})` : e.id)).join(" ");
    return of(null);
  };
  /** Where the viewers see an element of a scene. */
  const seen = (id: string, elementId: string): number[] => {
    const e = scene(id).find((e) => e.id === elementId)!;
    let { x, y, w, h } = e.box;
    for (let g = e.group; g !== null; ) {
      const of = scene(id).find((s) => s.id === g)!;
      [x, y, w, h] = [of.box.x + x * of.box.w, of.box.y + y * of.box.h, w * of.box.w, h * of.box.h];
      g = of.group;
    }
    return [x, y, w, h].map((v) => Math.round(v * 1000) / 1000);
  };
  const has = (id: string) => ({ id });
  return { state, run, set, make, sent, view, scene, inside, seen, has };
}

const other = (id: string, box?: object) => ({ source: { kind: "scene", id }, ...(box && { box }) });

test("a scene is put into another one, and follows it", async () => {
  const { set, sent, scene, inside, view, run } = board();
  const { elements } = await set("HOST", [{ id: "cam" }, other("TALK", CORNER), { id: "logo" }, { id: "name" }]);
  assert.deepEqual(elements, ["cam", "scene-TALK", "logo", "name"]);
  assert.deepEqual(scene("HOST").find((e) => e.id === "scene-TALK"), {
    ...scene("HOST").find((e) => e.id === "scene-TALK"),
    kind: "sceneRef",
    source: { kind: "scene", id: "TALK" },
    group: null,
    box: CORNER,
  });
  assert.deepEqual(sent()[0]!.scenes[0]!.elements[1], { id: "scene-TALK", z: 1, transform: CORNER, kind: "sceneRef", sceneRef: "TALK" });
  assert.equal(view().rundown.undo!.did, "putIn");
  // It is the same scene still: something more in it is in both.
  await set("TALK", [{ id: "ana" }, { source: { kind: "camera", id: "main" }, box: HALF }]);
  assert.equal(inside("TALK"), "ana cam");
  assert.equal(inside("HOST"), "cam scene-TALK logo name");
  await run("edit.undo");
  await run("edit.undo");
  assert.equal(inside("HOST"), "cam logo name");
});

test("a scene is never in itself, nor more than four deep, nor more than eight in one", async () => {
  const { set, make, inside } = board();
  await assert.rejects(set("HOST", [{ id: "cam" }, other("HOST")]), code("E_BAD_PAYLOAD", /Host would be in itself/));
  await assert.rejects(set("CLIP", [{ id: "film" }, other("DUO")]), code("E_BAD_PAYLOAD", /in itself/), "the show's own has it already");
  await assert.rejects(set("HOST", [other("GONE")]), code("E_NOT_FOUND"));
  assert.equal(inside("HOST"), "cam logo name", "and nothing changed");

  // CLIP in DUO, and that in three more: four deep.
  await make("One", [other("DUO")]);
  await make("Two", [other("scene-one")]);
  await make("Three", [other("scene-two")]);
  await assert.rejects(make("Four", [other("scene-three")]), code("E_FORBIDDEN_STATE", /four deep/));
  // The change need not be of the one that gets too deep.
  await assert.rejects(set("CLIP", [{ id: "film" }, other("TALK")]), code("E_FORBIDDEN_STATE", /Three .*four deep/));
  // DUO has a group and a scene: three with itself, so two of them are six.
  await make("Many", [other("DUO"), other("DUO"), other("TALK"), other("TALK")]);
  await assert.rejects(set("scene-many", [{ id: "scene-DUO" }, { id: "scene-DUO-2" }, { id: "scene-TALK" }, { id: "scene-TALK-2" }, other("HOST")]), code("E_FORBIDDEN_STATE", /eight/));
});

test("how deep and how many is told at once, however often a scene is in the next", () => {
  const scenes = Array.from({ length: 60 }, (_, n) => [`S${n}`, n === 59 ? [] : ["a", "b"].map((id) => ({ id, kind: "sceneRef", sceneRef: `S${n + 1}` }))] as const);
  const look = new Map<string, readonly PackageElement[]>(scenes);
  assert.deepEqual(nestingFault(look.keys(), (id) => look.get(id)), { is: "deep", sceneId: "S0" });
});

test("what is seen through a scene is on the air with it", async () => {
  const { state, set, make, view } = board();
  await set("HOST", [{ id: "cam" }, other("DUO", CORNER)]);
  const item = (id: string) => view().rundown.items.find((i) => i.id === id)!;
  assert.equal(item("A").clip, true, "a clip two scenes down is cued in the Preview, and played from there");
  assert.deepEqual(state.sourcesOf("A").sort(), ["camera:main", "guest:guest1"]);

  state.armItem("A");
  state.take("A");
  assert.deepEqual(state.filesOnAir(), ["film_mp4"]);
  // A producer readies what is not on the air, and may not touch what is.
  await set("TALK", [other("CLIP")], "producer");
  await assert.rejects(set("CLIP", [], "producer"), code("E_AUTH"));
  await assert.rejects(set("DUO", [{ id: "left" }], "producer"), code("E_AUTH"));
  await set("CLIP", [], "operator");

  // An overlay has it on the air as an item does.
  const over = board();
  over.state.visibleOverlays.add("OV");
  assert.deepEqual(over.state.filesOnAir(), ["film_mp4"]);
  await assert.rejects(over.set("CLIP", [], "producer"), code("E_AUTH"));
  await make("Ready", [other("TALK")]);
});

test("a scene made here, and a file, stay in the show while a scene has them in it", async () => {
  const { run, make, set, view } = board();
  const { itemId } = await make("Two shot", [{ file: "storm-1.mp4", name: "Storm" }]);
  await set("HOST", [{ id: "cam" }, other("scene-two-shot", CORNER)]);
  await run("rundown.remove", { itemId });
  assert.ok(view().scenes.some((s) => s.id === "scene-two-shot"), "it is in the host's scene");
  assert.deepEqual(view().files.map((f) => f.id), ["media-storm"]);
  await set("HOST", [{ id: "cam" }]);
  assert.ok(!view().scenes.some((s) => s.id === "scene-two-shot"));
  assert.deepEqual(view().files, []);
  await run("edit.undo");
  assert.deepEqual(view().files.map((f) => f.id), ["media-storm"]);

  // A file's own scene can be in one too, and a scene waits for its file.
  const file = board();
  const storm = await file.run("rundown.add", { file: "storm-1.mp4", name: "Storm", beforeItemId: null });
  const { itemId: waits } = await file.make("Box", [other("media-storm", CORNER)]);
  await file.run("rundown.remove", { itemId: storm.itemId });
  assert.equal(file.view().rundown.items.find((i) => i.id === waits)!.media?.name, "Storm");
  assert.throws(() => file.state.requireShowable(waits), code("E_FORBIDDEN_STATE", /Storm is still getting ready/));
});

test("things of a scene are made one group, and are themselves again", async () => {
  const { state, set, sent, inside, scene, view, seen, run } = board();
  const { elements } = await set("HOST", [{ id: "cam" }, { id: "logo" }, { id: "name" }, { group: ["cam", "logo"] }]);
  assert.deepEqual(elements, ["cam", "logo", "name", "group"]);
  assert.equal(inside("HOST"), "name group(cam logo)");
  assert.equal(view().rundown.undo!.did, "group");
  assert.deepEqual(sent()[0]!.scenes[0]!.elements.at(-1), { id: "group", z: 3, kind: "group", children: ["cam", "logo"] });
  assert.deepEqual(scene("HOST").find((e) => e.id === "group")!.source, null);

  // Moved as one; and out of it each stays where it was seen.
  await run("element.set", { elementId: "group", scope: "HOST", patch: { transform: HALF } });
  assert.deepEqual(seen("HOST", "logo"), [0.9, 0, 0.05, 0.05]);
  sent();
  await set("HOST", [{ id: "cam" }, { id: "logo" }, { id: "name" }]);
  assert.equal(inside("HOST"), "cam logo name");
  assert.deepEqual([seen("HOST", "cam"), seen("HOST", "logo")], [[0.5, 0, 0.5, 0.5], [0.9, 0, 0.05, 0.05]]);
  assert.deepEqual(sent().at(-1)!.elementPatches, { "HOST/cam": { transform: HALF }, "HOST/logo": { transform: { x: 0.9, y: 0, w: 0.05, h: 0.05 } } });
  assert.equal(state.elementPatches.has("HOST/group"), false, "a new group is not where the last one was");

  // One undo puts the group back, where it was moved to.
  await run("edit.undo");
  assert.equal(inside("HOST"), "name group(cam logo)");
  assert.deepEqual(scene("HOST").find((e) => e.id === "group")!.box, HALF);
  assert.deepEqual(seen("HOST", "logo"), [0.9, 0, 0.05, 0.05]);
  await run("edit.redo");
  assert.deepEqual(seen("HOST", "logo"), [0.9, 0, 0.05, 0.05]);

  // Moved in between, it stays where it is now.
  await set("HOST", [{ id: "cam" }, { id: "logo" }, { id: "name" }, { group: ["cam", "logo"] }]);
  assert.deepEqual(scene("HOST").find((e) => e.id === "group")!.box, { x: 0, y: 0, w: 1, h: 1 });
  assert.deepEqual(seen("HOST", "logo"), [0.9, 0, 0.05, 0.05]);
});

test("a group of the show's own is changed, and is itself again", async () => {
  const { state, set, inside, seen, view, has } = board();
  assert.equal(inside("DUO"), "duo(left right) film-in-it");
  const right = seen("DUO", "right");
  assert.deepEqual(right, [0.75, 0, 0.25, 0.5]);
  const all = ["left", "right", "duo", "film-in-it"].map(has);
  // One out of it.
  await set("DUO", [has("left"), has("right"), { id: "duo", children: ["left"] }, has("film-in-it")]);
  assert.equal(inside("DUO"), "right duo(left) film-in-it");
  assert.deepEqual(seen("DUO", "right"), right);
  // Something else into it, and it too stays where it is.
  await set("DUO", [has("left"), has("right"), { id: "duo", children: ["left", "film-in-it"] }, has("film-in-it")]);
  assert.deepEqual(seen("DUO", "film-in-it"), [0, 0, 1, 1]);
  assert.deepEqual(state.elementPatches.get("DUO/film-in-it")!.transform, { x: -1, y: 0, w: 2, h: 2 });
  // As the show has it: nothing is changed any more.
  await set("DUO", [has("left"), has("right"), { id: "duo", children: ["left", "right"] }, has("film-in-it")]);
  assert.equal(inside("DUO"), "duo(left right) film-in-it");
  assert.deepEqual([state.rundownPlan()!.scenes, state.rundownPlan()!.patches], [[], {}]);
  // What is taken out of the scene is out of its group, and the last takes the group with it.
  await set("DUO", all.filter((e) => e.id !== "right"));
  assert.equal(inside("DUO"), "duo(left) film-in-it");
  await set("DUO", [has("duo"), has("film-in-it")]);
  assert.equal(inside("DUO"), "film-in-it");
  assert.equal(view().rundown.undo!.did, "takeOut");
});

test("a group can be in a group, and no thing in two", async () => {
  const { set, inside } = board();
  const some = [{ id: "cam" }, { id: "logo" }, { id: "name" }];
  await set("HOST", [...some, { group: ["cam", "logo"] }]);
  await set("HOST", [...some, { id: "group" }, { group: ["group", "name"] }]);
  assert.equal(inside("HOST"), "group-2(name group(cam logo))");
  const bad: Array<[unknown[], string, RegExp]> = [
    [[...some, { group: ["cam"] }, { group: ["cam"] }], "E_BAD_PAYLOAD", /cam cannot be in/],
    [[...some, { id: "group" }, { group: ["cam"] }], "E_BAD_PAYLOAD", /cam cannot be in group and in group-3/],
    [[...some, { id: "group", children: ["group-2"] }, { id: "group-2", children: ["group"] }], "E_BAD_PAYLOAD", /cannot be in itself/],
    [[...some, { id: "group", children: ["group"] }], "E_BAD_PAYLOAD", /cannot be in itself/],
    [[...some, { group: ["ana"] }], "E_NOT_FOUND", /no element ana/],
    [[{ id: "cam", children: ["logo"] }, { id: "logo" }], "E_BAD_PAYLOAD", /cam is not a group/],
    [[...some, { group: [] }], "E_BAD_PAYLOAD", /./],
  ];
  for (const [elements, is, says] of bad) await assert.rejects(set("HOST", elements), code(is, says), JSON.stringify(elements));
  assert.equal(inside("HOST"), "group-2(name group(cam logo))", "nothing of it was done");
});

test("a kept show fits the package as it is now", () => {
  const scenes: ShowScene[] = [
    { id: "scene-one", name: "One", made: true, elements: [{ id: "a", source: { kind: "scene", id: "GONE" } }, { id: "b", source: { kind: "scene", id: "scene-two" } }, { id: "cam", of: "HOST" }] },
    { id: "scene-two", name: "Two", made: true, elements: [{ id: "c", source: { kind: "scene", id: "CLIP" } }] },
    { id: "scene-lost", name: "Lost", made: true, elements: [] },
    { id: "CLIP", name: null, made: false, elements: [{ id: "film", of: "CLIP" }, { id: "d", source: { kind: "scene", id: "TALK" } }] },
  ];
  const plan = RundownPlanSchema.parse({ order: ["A", "one"], skipped: [], added: [{ id: "one", of: null, sceneRef: "scene-one" }], scenes });
  const items = show().items;
  const fit = (written: Record<string, PackageElement[]>) => fitPlan(plan, items, { ...(show({}, written) as unknown as Parameters<typeof fitPlan>[2]) });
  const names = (p: ReturnType<typeof fit>) => p.scenes.map((s) => `${s.id}: ${s.elements.map((e) => e.id).join(" ")}`);
  assert.deepEqual(names(fit(SCENES)), ["scene-one: b cam", "scene-two: c", "CLIP: film d"], "a scene that is gone is in no other, and one nobody shows is not in the show");
  // The show was edited, and its guest's scene has the clip's in it now: the
  // one put into the clip's by hand would close the circle.
  const round = { ...SCENES, TALK: [...SCENES.TALK!, { id: "x", kind: "sceneRef", sceneRef: "CLIP" }] };
  assert.deepEqual(names(fit(round)), ["scene-one: b cam", "scene-two: c"]);
});
