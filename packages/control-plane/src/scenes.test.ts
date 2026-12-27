//! SPEC v0.4.46 row 37: scenes made and changed on the board.
//!
//! A scene is made of what the show has, the lowest first, and one of the
//! show's own can be changed the same way. It is kept with the running order,
//! taken back by the same undo, and sent to the render node whole. The render
//! node's half is `crates/nbe-engine/tests/made_scenes.rs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { mediaFolder } from "./media.js";
import { StatePersistence } from "./persistence.js";
import { SCENE_ELEMENTS_MAX } from "./protocol.js";
import { MockRenderBridge } from "./render-bridge.js";
import { RundownPlanSchema } from "./rundown.js";
import { SCENES_MAX } from "./scenes.js";
import { ControlPlaneState, type PackageElement, type PackageInfo, type PackageItem } from "./state.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };
const code = (c: string) => (e: unknown) => (e as { code?: string }).code === c;
const FULL = { x: 0, y: 0, w: 1, h: 1 };
const CORNER = { x: 0.6, y: 0.1, w: 0.35, h: 0.35 };

const HOST: PackageElement[] = [
  { id: "logo", kind: "clip", assetId: "logo_png", z: 30, transform: { x: 0.8, y: 0, w: 0.1, h: 0.1 } },
  { id: "cam", kind: "camera", cameraId: "main", z: 10 },
];
const GUEST: PackageElement[] = [{ id: "ana", kind: "guest", guestId: "guest1", z: 5, transform: CORNER }];

function show(more: Partial<PackageInfo> = {}): PackageInfo {
  const items: PackageItem[] = [
    { id: "A", kind: "sceneRef", sceneRef: "HOST" },
    { id: "B", kind: "sceneRef", sceneRef: "TALK" },
  ];
  const scenes = new Map([
    ["HOST", { name: "Host", elements: HOST }],
    ["TALK", { name: "Guest", elements: GUEST }],
  ]);
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: undefined,
    items: new Map(items.map((i) => [i.id, i])),
    sequences: new Set(["R"]),
    scenes,
    elements: new Map([...HOST, ...GUEST].map((e) => [e.id, { id: e.id, kind: e.kind, visible: true, boxFixed: false }])),
    overlays: new Set(),
    templates: new Set(),
    breakingTemplates: new Set(),
    tickerExists: false,
    clockElements: new Set(),
    plugins: new Set(),
    automationRules: new Set(),
    automation: [],
    bindings: new Map(),
    assets: new Map([["logo_png", "logo.png"]]),
    transitionPresets: new Map(),
    fallbackAssetId: undefined,
    ...more,
  } as unknown as PackageInfo;
}

type Sent = { command: string; payload: { scenes: Array<{ id: string; elements: PackageElement[] }>; media: unknown[]; elementPatches?: unknown } };
type FileView = { id: string; name: string; file: string; kind: string; state: string; reason: string | null };
type SceneView = { id: string; name: string | null; elements: Array<{ id: string; kind: string; source: unknown; box: unknown; visible: boolean }> };

function board(state = new ControlPlaneState(), pkg = show()) {
  const root = mkdtempSync(join(tmpdir(), "nbe-scenes-"));
  mkdirSync(mediaFolder(root, "show-1"), { recursive: true });
  for (const f of ["storm-1.mp4", "map-1.png"]) writeFileSync(join(mediaFolder(root, "show-1"), f), "x");
  state.mediaRoot ??= root;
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
    ).data as { itemId: string; elements: string[]; did: string; elementId: string | null; sceneId: string | null };
  const set = (sceneId: string, elements: unknown[], more = {}, role?: string) => run("scene.set", { sceneId, elements, ...more }, role);
  const make = (name: string, elements: unknown[], beforeItemId: string | null = null, role?: string) => run("rundown.add", { scene: { name, elements }, beforeItemId }, role);
  const sent = () => bridge.drain().map((d) => ({ command: d.command, payload: d.payload })) as Sent[];
  const view = () => state.showStateView() as { scenes: SceneView[]; guestIds: string[]; cameraIds: string[]; browsers: unknown[]; files: FileView[]; rundown: { items: Array<{ id: string; sceneRef: string; clip: boolean; media: { name: string; state: string } | null }>; changed: boolean } };
  const scene = (id: string) => view().scenes.find((s) => s.id === id);
  /** What is in a scene, the lowest first. */
  const inside = (id: string) => scene(id)!.elements.map((e) => e.id).reverse().join(" ");
  return { state, run, set, make, sent, view, scene, inside };
}

const cam = { source: { kind: "camera", id: "main" } };
const ana = { source: { kind: "guest", id: "guest1" }, box: CORNER };

test("a scene is made of a camera and a guest, and is in the show at once", async () => {
  const { state, make, sent, scene, view } = board();
  const { itemId } = await make("Two shot", [cam, ana], "B");
  assert.equal(itemId, "scene-two-shot-2");
  assert.deepEqual([...state.pkg!.items.keys()], ["A", itemId, "B"]);
  const made = scene("scene-two-shot")!;
  assert.equal(made.name, "Two shot");
  // The top first, each by the id the show knows its source by, so that a
  // MOVE from the host's scene finds the same camera in this one.
  assert.deepEqual(made.elements.map((e) => [e.id, e.source, e.box]), [
    ["ana", { kind: "guest", id: "guest1" }, CORNER],
    ["cam", { kind: "camera", id: "main" }, FULL],
  ]);
  const [directive, ...more] = sent();
  assert.deepEqual(more, []);
  assert.equal(directive!.command, "rundown.items");
  assert.deepEqual(directive!.payload.scenes, [
    {
      id: "scene-two-shot",
      elements: [
        { id: "cam", z: 0, kind: "camera", cameraId: "main" },
        { id: "ana", z: 1, transform: CORNER, kind: "guest", guestId: "guest1" },
      ],
    },
  ]);
  assert.deepEqual([view().cameraIds, view().guestIds], [["main"], ["guest1"]]);
});

test("a scene of the show's own is changed: something more in it, out of it, over it, and its name", async () => {
  const { state, set, run, sent, inside, scene, view } = board();
  assert.equal(inside("HOST"), "cam logo", "as the show has it, by z");

  // Something more, lowest first: a page under the logo.
  const out = await set("HOST", [{ id: "cam" }, { source: { kind: "browser", id: "page-1" }, box: CORNER }, { id: "logo" }]);
  assert.deepEqual(out.elements, ["cam", "browser-page-1", "logo"]);
  assert.equal(inside("HOST"), "cam browser-page-1 logo");
  assert.deepEqual(view().browsers, [{ browserId: "page-1", url: null }], "the show has the page now");
  const [directive] = sent();
  assert.deepEqual(directive!.payload.scenes[0]!.elements.map((e) => [e.id, e.z, e.kind]), [["cam", 0, "camera"], ["browser-page-1", 1, "browser"], ["logo", 2, "clip"]]);
  assert.deepEqual(directive!.payload.scenes[0]!.elements[2]!.transform, HOST[0]!.transform, "where it was");
  assert.equal(state.nextEdit("undo")!.did, "putIn");
  assert.equal(state.nextEdit("undo")!.elementId, "browser-page-1");

  // Another order.
  await set("HOST", [{ id: "logo" }, { id: "cam" }, { id: "browser-page-1" }]);
  assert.equal(inside("HOST"), "logo cam browser-page-1");
  assert.equal(state.nextEdit("undo")!.did, "layers");

  // Out again, and another name.
  await set("HOST", [{ id: "logo" }, { id: "cam" }]);
  assert.equal(state.nextEdit("undo")!.did, "takeOut");
  await run("scene.set", { sceneId: "HOST", name: "Me" });
  assert.equal(scene("HOST")!.name, "Me");
  assert.equal(state.nextEdit("undo")!.did, "rename");
  assert.equal(inside("TALK"), "ana", "no other scene is touched");

  // One undo for each, back to the show as written.
  const names = [];
  for (let i = 0; i < 4; i++) names.push((await run("edit.undo")).did);
  assert.deepEqual(names, ["rename", "takeOut", "layers", "putIn"]);
  assert.equal(inside("HOST"), "cam logo");
  assert.equal(scene("HOST")!.name, "Host");
  assert.equal(view().rundown.changed, false, "nothing of it is left");
  assert.deepEqual(sent().at(-1)!.payload.scenes, []);
  assert.equal((await run("edit.redo")).did, "putIn");
  assert.equal(inside("HOST"), "cam browser-page-1 logo");
});

test("a scene put back by hand as the show has it is the show's own again", async () => {
  const { set, view, sent } = board();
  await set("HOST", [{ id: "logo" }, { id: "cam" }]);
  assert.equal(view().rundown.changed, true);
  await set("HOST", [{ id: "cam" }, { id: "logo" }]);
  assert.equal(view().rundown.changed, false);
  assert.deepEqual(sent().at(-1)!.payload.scenes, [], "the render node goes back to the package's own");
});

test("something another scene has comes with the way it is there", async () => {
  const { set, scene, inside, run } = board();
  await set("TALK", [{ id: "ana" }, { id: "logo", of: "HOST" }]);
  assert.equal(inside("TALK"), "ana logo");
  assert.deepEqual(scene("TALK")!.elements[0]!.box, { x: 0.8, y: 0, w: 0.1, h: 0.1 });
  // One id is one thing: a change to it in every scene is of both.
  await run("element.toggle", { elementId: "logo", visible: false });
  assert.deepEqual(["HOST", "TALK"].map((s) => scene(s)!.elements.find((e) => e.id === "logo")!.visible), [false, false]);
});

test("a camera, a guest or a page out of its last scene can still be put back, and let go", async () => {
  const { state, set, make, run, view } = board();
  const has = () => [view().cameraIds, view().guestIds, view().browsers];
  await set("HOST", [{ id: "logo" }]);
  await set("TALK", []);
  assert.deepEqual(has(), [["main"], ["guest1"], []], "the show's own are the show's");

  // One the operator added, connected; a page they added, opened. Undone,
  // both are still there: a guest is not hung up on by an undo.
  const page = { source: { kind: "browser", id: "page-1" } };
  await make("Us", [{ source: { kind: "guest", id: "guest2" } }, page]);
  await run("guest.connect", { guestId: "guest2", whipUrl: "http://127.0.0.1:8889/guest2/whip" }, "admin");
  await run("browser.open", { browserId: "page-1", url: "https://news.example/" });
  await run("edit.undo");
  assert.deepEqual(has(), [["main"], ["guest1", "guest2"], [{ browserId: "page-1", url: null }]]);
  assert.deepEqual(state.resyncSnapshot().browserPages, { "page-1": "https://news.example/" });
  await run("browser.control", { browserId: "page-1", action: "reload" });
  await run("browser.close", { browserId: "page-1" });
  await run("guest.disconnect", { guestId: "guest2" }, "admin");
  assert.deepEqual(has(), [["main"], ["guest1"], []], "let go, they are gone");
});

test("a window or a screen of this Mac is in a scene as a page is, and stays one out of its last scene (row 50)", async () => {
  const { state, set, make, run, view, sent, inside } = board();
  const screen = { source: { kind: "screen", id: "screen1" } };
  await make("Share", [screen]);
  assert.equal(inside("scene-share"), "screen-screen1");
  const element = sent()[0]!.payload.scenes[0]!.elements[0]!;
  assert.deepEqual([element.kind, element.browserId, element.url], ["browser", "screen1", "screen:"]);
  assert.deepEqual(view().browsers, [{ browserId: "screen1", url: "screen:" }]);
  // Beside the camera it is the same thing, under the same name.
  await set("HOST", [{ id: "cam" }, { ...screen, box: CORNER }]);
  assert.equal(inside("HOST"), "cam screen-screen1");

  await run("browser.open", { browserId: "screen1", url: "screen:" });
  await set("HOST", [{ id: "cam" }]);
  await set("scene-share", []);
  assert.deepEqual(view().browsers, [{ browserId: "screen1", url: "screen:" }], "still open, and still a screen");
  await run("browser.close", { browserId: "screen1" });
  assert.deepEqual(view().browsers, []);
  assert.deepEqual(state.resyncSnapshot().browserPages, {});
});

test("the same source twice in one scene is two things", async () => {
  const { make, inside } = board();
  await make("Twice", [cam, { ...cam, box: CORNER }]);
  assert.equal(inside("scene-twice"), "cam camera-main");
  await make("Twice", [cam]);
  assert.equal(inside("scene-twice-2"), "cam", "another scene of the same name is another scene");
});

test("a file put into the show can be in any scene, whole in its place", async () => {
  const { state, make, set, run, scene, sent, view } = board();
  const added = await run("rundown.add", { file: "storm-1.mp4", name: "Storm", beforeItemId: null });
  state.noteMedia([{ id: "media-storm", state: "ready", transform: { x: 0.34, y: 0, w: 0.32, h: 1 }, durationFrames: 74, hasAudio: true }]);
  await set("HOST", [{ id: "cam" }, { source: { kind: "media", id: "media-storm" }, box: { x: 0.5, y: 0, w: 0.5, h: 0.5 } }]);
  const box = scene("HOST")!.elements[0]!.box as typeof FULL;
  assert.equal(scene("HOST")!.elements[0]!.id, "media-storm");
  // 0.32 by 1 of the View, in the top right quarter: as tall as it, in its middle.
  assert.deepEqual([box.x, box.y, box.w, box.h].map((v) => Number(v.toFixed(3))), [0.67, 0, 0.16, 0.5]);
  assert.equal(view().rundown.items.find((i) => i.id === "A")!.clip, true, "the Preview can play it");

  // With the whole View to itself it is as it is in its own scene: a small
  // picture is not blown up.
  await set("TALK", [{ source: { kind: "media", id: "media-storm" } }]);
  assert.deepEqual(scene("TALK")!.elements[0]!.box, { x: 0.34, y: 0, w: 0.32, h: 1 });
  await run("edit.undo");

  // Its own item goes: the file stays, for the scene it is in.
  await run("rundown.remove", { itemId: added.itemId });
  assert.equal(sent().at(-1)!.payload.media.length, 1);
  assert.equal(scene("media-storm")!.name, "Storm");
  // And goes with the last of them.
  await set("HOST", [{ id: "cam" }]);
  assert.deepEqual(sent().at(-1)!.payload.media, []);
  await assert.rejects(make("No", [{ source: { kind: "media", id: "media-storm" } }]), code("E_NOT_FOUND"));
});

test("a file is put straight into a scene, with no item of its own", async () => {
  const { state, make, set, run, scene, inside, sent, view } = board();
  const map = { file: "map-1.png", name: "Map of the coast", box: CORNER };
  await set("HOST", [{ id: "cam" }, map, { id: "logo" }]);
  assert.equal(inside("HOST"), "cam media-map-of-the-coast logo");
  assert.deepEqual(scene("HOST")!.elements[1]!.box, CORNER, "where the hand put it, until its shape is known");
  assert.deepEqual(view().files, [{ id: "media-map-of-the-coast", name: "Map of the coast", file: "map-1.png", kind: "image", state: "loading", reason: null }]);
  assert.deepEqual([...state.pkg!.items.keys()], ["A", "B"]);
  const [directive, ...more] = sent();
  assert.deepEqual([directive!.payload.media.length, directive!.payload.scenes.length, more], [1, 1, []], "one directive brings the file and the scene");
  assert.equal(state.nextEdit("undo")!.did, "putIn");

  // The same file once more is the same file.
  await make("Map and me", [cam, map]);
  assert.equal(view().files.length, 1);
  await run("edit.undo");
  await run("edit.undo");
  assert.deepEqual(view().files, []);
  assert.equal(inside("HOST"), "cam logo");
  await assert.rejects(set("HOST", [{ id: "cam" }, { file: "gone.png", name: "Gone" }]), code("E_NOT_FOUND"));
  await assert.rejects(set("HOST", [{ file: "../map-1.png", name: "Away" }]), code("E_BAD_PAYLOAD"));
});

test("a scene waits for its file only when it shows nothing else", async () => {
  const { state, make, run, view } = board();
  const waits = (id: string) => view().rundown.items.find((i) => i.id === id)!.media?.state;
  await run("rundown.add", { file: "map-1.png", name: "Map", beforeItemId: null });
  const map = { source: { kind: "media", id: "media-map" } };
  const alone = (await make("Alone", [map])).itemId;
  const withMe = (await make("With me", [cam, map])).itemId;
  assert.throws(() => state.requireShowable(alone), code("E_FORBIDDEN_STATE"));
  state.requireShowable(withMe);
  // The board is told the same, to say why a scene cannot go on.
  assert.deepEqual([alone, withMe, "A"].map(waits), ["loading", undefined, undefined]);
  state.noteMedia([{ id: "media-map", state: "failed", reason: "not a picture", hasAudio: false }]);
  assert.throws(() => state.requireShowable(alone), code("E_ASSET_MISSING"));
  state.requireShowable(withMe);
  state.requireShowable("A");
  assert.deepEqual([alone, withMe, "A"].map(waits), ["failed", undefined, undefined]);
});

test("a scene of the operator's goes with the last item that plays it, and undo brings it back", async () => {
  const { make, run, scene, sent } = board();
  const { itemId } = await make("Two shot", [cam, ana]);
  const again = await run("rundown.add", { itemId, beforeItemId: null });
  await run("rundown.remove", { itemId });
  assert.ok(scene("scene-two-shot"), "the other one plays it");
  await run("rundown.remove", { itemId: again.itemId });
  assert.equal(scene("scene-two-shot"), undefined);
  assert.deepEqual(sent().at(-1)!.payload.scenes, []);
  await run("edit.undo");
  assert.equal(scene("scene-two-shot")!.elements.length, 2);
});

test("a change kept for one scene never comes to another of the same name", async () => {
  const { make, run, scene } = board();
  await make("Two shot", [cam, ana]);
  await run("element.toggle", { elementId: "cam", scope: "scene-two-shot", visible: false });
  await run("edit.undo");
  await run("edit.undo");
  await make("Two shot", [cam]);
  assert.equal(scene("scene-two-shot"), undefined);
  assert.equal(scene("scene-two-shot-2")!.elements[0]!.visible, true);
});

test("what is asked for wrongly is refused, and nothing changed", async () => {
  const { state, set, make, run, sent } = board();
  const before = JSON.stringify(state.showStateView());
  const no: Array<[Promise<unknown>, string]> = [
    [set("NOPE", [{ id: "cam" }]), "E_NOT_FOUND"],
    [set("HOST", [{ id: "ana" }]), "E_NOT_FOUND"],
    [set("HOST", [{ id: "cam", of: "NOPE" }]), "E_NOT_FOUND"],
    [set("HOST", [{ id: "cam" }, { id: "cam" }]), "E_BAD_PAYLOAD"],
    [set("HOST", Array.from({ length: SCENE_ELEMENTS_MAX + 1 }, () => cam)), "E_BAD_PAYLOAD"],
    [run("scene.set", { sceneId: "HOST" }), "E_BAD_PAYLOAD"],
    [make("  ", [cam]), "E_BAD_PAYLOAD"],
    [make("Two", [cam], "NOPE"), "E_NOT_FOUND"],
    [make("Two", [cam], null, "monitor"), "E_AUTH"],
  ];
  for (const [asked, why] of no) await assert.rejects(asked, code(why));
  assert.equal(JSON.stringify(state.showStateView()), before);
  assert.deepEqual(sent(), []);
});

test("a show holds only so many made scenes", async () => {
  const { state, make, set } = board();
  const plan = state.rundownPlan()!;
  const many = Array.from({ length: SCENES_MAX }, (_, n) => ({ id: `scene-${n}`, name: null, made: true, elements: [] }));
  state.setRundownPlan({ ...plan, scenes: many });
  await assert.rejects(make("One more", [cam]), code("E_FORBIDDEN_STATE"));
  await assert.rejects(set("HOST", [{ id: "cam" }]), code("E_FORBIDDEN_STATE"));
});

test("a producer readies a scene and may not touch the one on the air", async () => {
  const { state, set, run, inside } = board();
  state.viewItem = "A";
  await set("TALK", [{ id: "ana" }, cam], {}, "producer");
  await assert.rejects(set("HOST", [{ id: "cam" }], {}, "producer"), code("E_AUTH"));
  await run("scene.set", { sceneId: "HOST", name: "Me" }, "producer");
  await set("HOST", [{ id: "cam" }]);
  await assert.rejects(run("edit.undo", {}, "producer"), code("E_AUTH"));
  assert.equal(inside("HOST"), "cam");
  await run("edit.undo");
  assert.equal(inside("HOST"), "cam logo");
});

test("a producer changes no element by a restore, an undo or a redo", async () => {
  const { state, run } = board();
  state.viewItem = "A";
  await run("rundown.skip", { itemId: "B", skip: true }, "producer");
  await run("rundown.restore", {}, "producer");
  await run("edit.undo", {}, "producer");
  await run("element.toggle", { elementId: "cam", visible: false });
  const as = () => JSON.stringify([state.rundownPlan(), [...state.elementPatches]]);
  let was = as();
  await assert.rejects(run("rundown.restore", {}, "producer"), code("E_AUTH"));
  assert.equal(as(), was);
  await run("rundown.restore");
  was = as();
  await assert.rejects(run("edit.undo", {}, "producer"), code("E_AUTH"), "it would hide the camera again");
  assert.equal(as(), was);
  await run("edit.undo");
  assert.equal(state.elementVisible("cam"), false);
  await assert.rejects(run("edit.redo", {}, "producer"), code("E_AUTH"));
});

test("the show opens the way it was left: its scenes, and what was moved in them by hand", async () => {
  const path = join(mkdtempSync(join(tmpdir(), "nbe-scenes-journal-")), "state.json");
  const first = board();
  const kept = new StatePersistence(first.state, path);
  await first.make("Two shot", [cam, ana]);
  await first.set("HOST", [{ id: "logo" }, { id: "cam" }], { name: "Me" });
  await first.run("element.set", { elementId: "cam", scope: "scene-two-shot", patch: { transform: { x: 0.1, y: 0, w: 0.5, h: 0.5 } } });
  const plan = first.state.rundownPlan()!;
  assert.deepEqual(RundownPlanSchema.parse(JSON.parse(JSON.stringify(plan))), plan);
  await kept.onCommitted("scene.set");

  const next = new ControlPlaneState();
  new StatePersistence(next, path).restore();
  const { state, scene, inside } = board(next);
  assert.equal(inside("HOST"), "logo cam");
  assert.equal(scene("HOST")!.name, "Me");
  assert.deepEqual(scene("scene-two-shot")!.elements[1]!.box, { x: 0.1, y: 0, w: 0.5, h: 0.5 });
  const load = state.changesForLoad() as { changedScenes: Array<{ id: string }>; elementPatches: object };
  assert.deepEqual(load.changedScenes.map((s) => s.id), ["scene-two-shot", "HOST"]);
  assert.deepEqual(Object.keys(load.elementPatches), ["scene-two-shot/cam"]);
  assert.deepEqual((state.resyncSnapshot(0) as { changedScenes: unknown }).changedScenes, load.changedScenes);

  // Another show has none of it.
  state.loadPackage(show({ showId: "show-2" }));
  assert.equal(state.elementPatches.size, 0);
  assert.equal(scene("scene-two-shot"), undefined);
});

test("what a rule changes is tonight's, and what a hand changes is the show's", async () => {
  const { state, run } = board();
  state.patchElement("logo", { visible: false });
  await run("element.toggle", { elementId: "cam", visible: false });
  assert.deepEqual(state.rundownPlan()!.patches, { cam: { visible: false } });
  state.loadPackage(show());
  assert.deepEqual(Object.fromEntries(state.elementPatches), { cam: { visible: false } });
  // As it was: nothing is kept.
  await run("element.toggle", { elementId: "cam", visible: true });
  assert.equal(state.rundownPlans.size, 0);
  state.loadPackage(show());
  assert.deepEqual(Object.fromEntries(state.elementPatches), {});
});

test("an element put back by hand to where it was leaves the show as written", async () => {
  const { state, run, view } = board();
  const change = (patch: object, scope?: string) => run("element.set", { elementId: "cam", ...(scope ? { scope } : {}), patch });
  const written = { visible: true, opacity: 1, transform: { x: 0, y: 0, w: 1, h: 1 } };
  const box = { x: 0.5, y: 0, w: 0.5, h: 1 };
  await change({ visible: false, opacity: 0.4, transform: box }, "HOST");
  assert.equal(view().rundown.changed, true);
  // One thing at a time: what still differs is still kept.
  await change({ visible: true }, "HOST");
  assert.deepEqual(state.rundownPlan()!.patches, { "HOST/cam": { opacity: 0.4, transform: box } });
  await change({ opacity: 1 }, "HOST");
  assert.deepEqual(state.rundownPlan()!.patches, { "HOST/cam": { transform: box } });
  await change(written, "HOST");
  assert.deepEqual([view().rundown.changed, state.rundownPlans.size], [false, 0]);
  await change({ visible: false });
  await change({ visible: true });
  assert.equal(view().rundown.changed, false, "nor in every scene");
  // Changed in every scene but for one: that one is a change of its own.
  await change({ opacity: 0.4 });
  await change({ opacity: 1 }, "HOST");
  assert.deepEqual(state.rundownPlan()!.patches, { cam: { opacity: 0.4 }, "HOST/cam": { opacity: 1 } });
});

test("the show as written has its elements as written, in one step and one undo", async () => {
  const { state, run, set, inside, sent } = board();
  await set("HOST", [{ id: "cam" }]);
  await run("element.set", { elementId: "cam", patch: { opacity: 0.5 } });
  sent();
  await run("rundown.restore");
  assert.equal(inside("HOST"), "cam logo");
  assert.equal(state.elementPatches.size, 0);
  const [all, ...more] = sent();
  assert.deepEqual([all!.payload.scenes, all!.payload.elementPatches, more], [[], {}, []], "one directive carries both");
  await run("edit.undo");
  assert.equal(inside("HOST"), "cam");
  assert.deepEqual(Object.fromEntries(state.elementPatches), { cam: { opacity: 0.5 } });
});

test("a kept scene is fitted to a show edited since", () => {
  const { state } = board();
  const plan = state.rundownPlan()!;
  const from = (id: string, of: string) => ({ id, of });
  const kept = {
    ...plan,
    order: ["A", "B", "scene-x-2"],
    added: [{ id: "scene-x-2", of: null, sceneRef: "scene-x" }],
    scenes: [
      { id: "scene-x", name: "X", made: true, elements: [from("cam", "HOST"), from("gone", "HOST")] },
      { id: "HOST", name: null, made: false, elements: [from("cam", "HOST"), from("logo", "HOST"), from("gone", "HOST")] },
      { id: "AWAY", name: "Away", made: false, elements: [] },
      { id: "TALK", name: "Mine", made: true, elements: [] },
    ],
  };
  state.rundownPlans.set("show-1", kept);
  state.loadPackage(show());
  // HOST is as written once what is gone from it is; AWAY is no scene of the
  // show; TALK, once the operator's, is the package's.
  assert.deepEqual(state.rundownPlan()!.scenes, [{ id: "scene-x", name: "X", made: true, elements: [from("cam", "HOST")] }]);
  assert.equal(state.pkg!.scenes.get("TALK")!.name, "Guest");
});
