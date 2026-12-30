//! SPEC v0.4.46 row 62: a slideshow, pictures of the show one after the other.
//!
//! It is one element, whose list of pictures and way of going are its own; a
//! step takes it on by hand. Which picture is there is the render node's to
//! say (`crates/nbe-engine/src/slides.rs`, and its tests there).

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { mediaFolder } from "./media.js";
import { EngineFrameSchema, PLAIN_SLIDES, type MediaReport } from "./protocol.js";
import { MockRenderBridge } from "./render-bridge.js";
import { fitPlan, RundownPlanSchema } from "./rundown.js";
import { ControlPlaneState, type PackageElement, type PackageInfo, type PackageItem, type SceneElementView } from "./state.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };
const code = (c: string, says = /./) => (e: unknown) => (e as { code?: string }).code === c && says.test((e as Error).message);
const CORNER = { x: 0.6, y: 0.1, w: 0.35, h: 0.35 };

const SCENES: Record<string, PackageElement[]> = {
  HOST: [{ id: "cam", kind: "camera", cameraId: "main", z: 10 }],
  // As a show has one written, which says no more than it must.
  TRIP: [{ id: "trip", kind: "slideshow", z: 1, slides: { assetIds: ["beach", "boat"], seconds: 8 } }],
  OVER: [{ id: "trip-again", kind: "sceneRef", sceneRef: "TRIP", z: 1 }],
};

function show(more: Partial<PackageInfo> = {}): PackageInfo {
  const items: PackageItem[] = Object.keys(SCENES).map((id) => ({ id: id[0]!, kind: "sceneRef", sceneRef: id }));
  const pictures = ["beach", "boat", "slate"];
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    items: new Map(items.map((i) => [i.id, i])),
    sequences: new Set(["R"]),
    scenes: new Map(Object.entries(SCENES).map(([id, elements]) => [id, { name: id, elements }])),
    elements: new Map(Object.values(SCENES).flat().map((e) => [e.id, { id: e.id, kind: e.kind, visible: true }])),
    overlays: new Set(["OV"]),
    overlayFiles: new Map(),
    overlayElements: new Map([["OV", [{ id: "strip", kind: "slideshow", slides: { assetIds: ["boat"] } }]]]),
    overlayScenes: new Map(),
    templates: new Set(),
    breakingTemplates: new Set(),
    tickerExists: false,
    clockElements: new Set(),
    plugins: new Set(),
    automationRules: new Set(),
    automation: [],
    bindings: new Map(),
    assets: new Map([...pictures.map((p) => [p, `${p}.png`] as const), ["film", "film.mp4"]]),
    pictures,
    videoClips: new Set(["film"]),
    transitionPresets: new Map(),
    fallbackAssetId: "slate",
    ...more,
  } as unknown as PackageInfo;
}

function board(pkg = show()) {
  const state = new ControlPlaneState();
  const root = mkdtempSync(join(tmpdir(), "nbe-slides-"));
  mkdirSync(mediaFolder(root, "show-1"), { recursive: true });
  for (const f of ["one-1.png", "two-1.png", "three-1.png", "storm-1.mp4"]) writeFileSync(join(mediaFolder(root, "show-1"), f), "x");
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
    ).data as { itemId: string; elements: string[] };
  const set = (sceneId: string, elements: unknown[], role?: string) => run("scene.set", { sceneId, elements }, role);
  const view = () =>
    state.showStateView() as {
      scenes: Array<{ id: string; elements: SceneElementView[] }>;
      files: Array<{ id: string }>;
      slides: unknown[];
      rundown: { undo: { did: string; elementId: string | null } | null; items: Array<{ id: string; clip: boolean; media: { name: string } | null }> };
    };
  const slides = (sceneId: string, elementId: string) => view().scenes.find((s) => s.id === sceneId)?.elements.find((e) => e.id === elementId)?.slides ?? null;
  const ids = (sceneId: string, elementId: string) => slides(sceneId, elementId)?.pictures.map((p) => p.id);
  /** What the render node says of the files put into the show. */
  const says = (of: Record<string, MediaReport["state"]>) => state.noteMedia(Object.entries(of).map(([id, s]) => ({ id, state: s, hasAudio: false })));
  return { state, run, set, view, slides, ids, says, sent: () => bridge.drain() };
}

const file = (name: string) => ({ file: `${name.toLowerCase()}-1.png`, name });

test("pictures dropped together are one slideshow, and it is a scene or in one", async () => {
  const { state, run, set, view, slides, sent } = board();
  const put = (file: string) => join(state.mediaFolder()!, file);
  const { itemId } = await run("rundown.add", { scene: { name: "Trip", elements: [{ slides: { pictures: [file("One"), file("Two"), { assetId: "beach" }] } }] }, beforeItemId: null });
  assert.deepEqual(slides("scene-trip", "slideshow"), {
    ...PLAIN_SLIDES,
    pictures: [
      { id: "media-one", name: "One", state: "loading", path: put("one-1.png") },
      { id: "media-two", name: "Two", state: "loading", path: put("two-1.png") },
      { id: "beach", name: "beach.png", state: "ready", path: "/tmp/none/beach.png" },
    ],
  });
  const [directive] = sent();
  assert.deepEqual((directive!.payload as { scenes: Array<{ elements: unknown }> }).scenes[0]!.elements, [
    { id: "slideshow", z: 0, kind: "slideshow", slides: { ...PLAIN_SLIDES, assetIds: ["media-one", "media-two", "beach"] } },
  ]);
  assert.equal(state.addedMedia().length, 2, "its files are in the show");
  assert.equal(view().rundown.items.find((i) => i.id === itemId)!.clip, false, "nothing of it is cued or played");

  // In a corner of a scene there is, and going its own way.
  const { elements } = await set("HOST", [{ id: "cam" }, { slides: { pictures: [file("Three"), file("Three")], change: "slide", byHand: true }, box: CORNER }]);
  assert.deepEqual(elements, ["cam", "slideshow-2"], "one of another scene has that name");
  assert.deepEqual(slides("HOST", "slideshow-2"), { ...PLAIN_SLIDES, change: "slide", byHand: true, pictures: [{ id: "media-three", name: "Three", state: "loading", path: put("three-1.png") }] });
  assert.equal(view().rundown.undo!.did, "putIn");
  // And it leaves the show with its pictures.
  await set("HOST", [{ id: "cam" }]);
  assert.deepEqual(view().files.map((f) => f.id), ["media-one", "media-two"]);
});

test("its pictures and its way are changed, and one undo each brings them back", async () => {
  const { set, view, slides, ids, run } = board();
  const change = (slides: object) => set("TRIP", [{ id: "trip", slides }]);
  assert.deepEqual({ ...slides("TRIP", "trip"), pictures: 0 }, { ...PLAIN_SLIDES, seconds: 8, pictures: 0 }, "what the show does not say is told as it goes");

  await change({ pictures: [{ assetId: "boat" }, { assetId: "beach" }, file("One")] });
  assert.deepEqual(ids("TRIP", "trip"), ["boat", "beach", "media-one"]);
  assert.equal(slides("TRIP", "trip")!.seconds, 8, "the rest stays as it is");
  assert.deepEqual(view().rundown.undo, { did: "slides", itemId: null, elementId: "trip", sceneId: "TRIP" });
  await change({ seconds: 3, loop: false, hideWhenDone: true });
  assert.deepEqual(ids("TRIP", "trip"), ["boat", "beach", "media-one"]);
  assert.equal(slides("TRIP", "trip")!.seconds, 3);

  await run("edit.undo");
  assert.equal(slides("TRIP", "trip")!.seconds, 8);
  await run("edit.undo");
  assert.deepEqual(ids("TRIP", "trip"), ["beach", "boat"]);
  assert.deepEqual(view().files, [], "and the picture that came with it is gone");
});

test("back as it was written, the scene is as written", async () => {
  const { state, set } = board();
  await set("TRIP", [{ id: "trip", slides: { fill: true } }]);
  assert.equal(state.changedScenes().length, 1);
  await set("TRIP", [{ id: "trip", slides: { fill: false } }]);
  assert.deepEqual(state.changedScenes(), []);
});

test("what is not a slideshow, or no picture, is refused, and nothing changes", async () => {
  const { state, set, run, ids } = board();
  const before = JSON.stringify(state.rundownPlan());
  const trip = (pictures: unknown[]) => set("TRIP", [{ id: "trip", slides: { pictures } }]);
  await assert.rejects(set("HOST", [{ id: "cam", slides: { seconds: 2 } }]), code("E_BAD_PAYLOAD", /cam is not a slideshow/));
  await assert.rejects(set("TRIP", [{ id: "trip", children: ["trip"] }]), code("E_BAD_PAYLOAD", /not a group/));
  await assert.rejects(trip([{ assetId: "film" }]), code("E_BAD_PAYLOAD", /film is not a picture$/));
  await assert.rejects(trip([{ assetId: "gone" }]), code("E_NOT_FOUND"));
  await assert.rejects(trip([{ file: "storm-1.mp4", name: "Storm" }]), code("E_BAD_PAYLOAD", /shows pictures, and nothing else/));
  await assert.rejects(trip([{ file: "ships-1.csv", name: "Ships" }]), code("E_BAD_PAYLOAD", /shows pictures, and nothing else/));
  await assert.rejects(trip([{ file: "four-1.png", name: "Four" }]), code("E_NOT_FOUND"));
  await assert.rejects(trip([]), code("E_BAD_PAYLOAD"));
  await assert.rejects(set("HOST", [{ slides: { seconds: 3 } }]), code("E_BAD_PAYLOAD"), "a new one has pictures");
  for (const patch of [{ chromaKey: { enabled: true } }, { transform: { crop: { u: 0.1 } } }, { effects: { warmth: 0.1 } }]) {
    await assert.rejects(run("element.set", { elementId: "trip", patch }), code("E_UNSUPPORTED_FEATURE", /is a slideshow/));
    await assert.rejects(run("element.set", { elementId: "trip", scope: "TRIP", patch }), code("E_UNSUPPORTED_FEATURE", /is a slideshow/));
  }
  assert.equal(JSON.stringify(state.rundownPlan()), before);
  assert.deepEqual(ids("TRIP", "trip"), ["beach", "boat"]);
  await run("element.set", { elementId: "trip", patch: { transform: CORNER, opacity: 0.5 } });
});

test("a picture of it that failed stays in it until it is taken out", async () => {
  const { set, slides, ids, says } = board();
  await set("TRIP", [{ id: "trip", slides: { pictures: [file("One"), { assetId: "boat" }] } }]);
  says({ "media-one": "failed" });
  assert.equal(slides("TRIP", "trip")!.pictures[0]!.state, "failed");
  await set("TRIP", [{ id: "trip", slides: { pictures: [{ assetId: "boat" }, { assetId: "media-one" }] } }]);
  assert.deepEqual(ids("TRIP", "trip"), ["boat", "media-one"], "it has it: it is only moved");
  await assert.rejects(set("HOST", [{ id: "cam" }, { slides: { pictures: [{ assetId: "media-one" }] } }]), code("E_BAD_PAYLOAD"), "another one cannot have it");
});

test("it can be shown as soon as one of its pictures is there", async () => {
  const { state, run, says } = board();
  const { itemId } = await run("rundown.add", { scene: { name: "Two", elements: [{ slides: { pictures: [file("One"), file("Two")] } }] }, beforeItemId: null });
  assert.throws(() => state.requireShowable(itemId), code("E_FORBIDDEN_STATE", /One is still getting ready/));
  says({ "media-one": "failed", "media-two": "loading" });
  assert.throws(() => state.requireShowable(itemId), code("E_FORBIDDEN_STATE", /Two is still getting ready/), "one on its way before one that failed");
  says({ "media-one": "failed", "media-two": "ready" });
  state.requireShowable(itemId);
});

test("its pictures are on the air with it, and a producer may not change it there", async () => {
  const { state, set, run } = board();
  state.armItem("O");
  state.take("O");
  assert.deepEqual(state.filesOnAir(), ["beach", "boat"], "through the scene it is in");
  await assert.rejects(set("TRIP", [{ id: "trip", slides: { seconds: 2 } }], "producer"), code("E_AUTH"));
  await assert.rejects(run("slides.step", { elementId: "trip", by: 1 }, "producer"), code("E_AUTH"));
  await set("TRIP", [{ id: "trip", slides: { seconds: 2 } }]);
});

test("a step goes to one that is there, and to a picture it has", async () => {
  const { state, run, sent } = board();
  const step = (payload: object) => run("slides.step", { elementId: "trip", ...payload });
  await assert.rejects(step({ by: 1 }), code("E_FORBIDDEN_STATE", /neither on the View nor in the Preview/));
  await run("preview.set", { itemRef: "O" });
  sent();
  await step({ by: 1 });
  await step({ scope: "TRIP", assetId: "boat" });
  assert.deepEqual(sent().map((d) => [d.command, d.payload]), [
    ["slides.step", { elementId: "trip", by: 1 }],
    ["slides.step", { elementId: "trip", scope: "TRIP", assetId: "boat" }],
  ]);
  await assert.rejects(step({ assetId: "film" }), code("E_NOT_FOUND", /no picture film/));
  await assert.rejects(step({}), code("E_BAD_PAYLOAD"));
  await assert.rejects(step({ by: 1, assetId: "boat" }), code("E_BAD_PAYLOAD"));
  await assert.rejects(step({ by: 2 }), code("E_BAD_PAYLOAD"));
  await assert.rejects(step({ scope: "HOST", by: 1 }), code("E_NOT_FOUND"));
  await assert.rejects(run("slides.step", { elementId: "cam", by: 1 }), code("E_BAD_PAYLOAD", /cam is not a slideshow/));

  // One of an overlay, while that is up.
  state.pkg!.elements.set("strip", { id: "strip", kind: "slideshow" });
  await assert.rejects(run("slides.step", { elementId: "strip", by: 1 }), code("E_FORBIDDEN_STATE"));
  state.visibleOverlays.add("OV");
  await run("slides.step", { elementId: "strip", by: -1 });
});

test("where it is, the render node says, and hears again when it starts anew", () => {
  const { state, view } = board();
  const at = [
    { on: "view" as const, sceneId: "TRIP", elementId: "trip", assetId: "boat" },
    { on: "view" as const, elementId: "strip" },
    { on: "preview" as const, sceneId: "TRIP", elementId: "trip", assetId: "beach" },
  ];
  const frame = { v: "0.3", kind: "slides", slides: at };
  assert.deepEqual(EngineFrameSchema.parse(frame), frame);
  assert.equal(EngineFrameSchema.safeParse({ ...frame, slides: [{ ...at[0], on: "air" }] }).success, false);

  const version = state.stateVersion;
  assert.equal(state.noteSlides(at), true);
  assert.equal(state.noteSlides(structuredClone(at)), false, "no news");
  assert.equal(state.stateVersion, version, "it changes by itself: no change of the show");
  assert.deepEqual(view().slides[1], { on: "view", sceneId: null, elementId: "strip", assetId: null });
  const resync = state.resyncSnapshot() as { slides: unknown };
  assert.deepEqual(resync.slides, [{ sceneId: "TRIP", elementId: "trip", assetId: "boat" }, { elementId: "strip" }], "the View's; the Preview begins again");
  state.loadPackage(show());
  assert.deepEqual(view().slides, [], "another show");
});

test("it opens the way it was left, without the pictures the show has no more", async () => {
  const { state, set, run } = board();
  await run("rundown.add", { scene: { name: "Mine", elements: [{ slides: { pictures: [{ assetId: "beach" }] } }, { slides: { pictures: [file("One"), { assetId: "beach" }], seconds: 2 } }] }, beforeItemId: null });
  await set("TRIP", [{ id: "trip", slides: { pictures: [{ assetId: "beach" }], fill: true } }]);
  const kept = RundownPlanSchema.parse(JSON.parse(JSON.stringify(state.rundownPlan())));
  assert.deepEqual(kept, state.rundownPlan());
  assert.deepEqual(fitPlan(kept, show().items, show()), kept);
  const without = show({ assets: new Map([["boat", "boat.png"]]) });
  const fitted = fitPlan(kept, without.items, without);
  assert.deepEqual(fitted.scenes.map((s) => [s.id, s.elements]), [
    ["scene-mine", [{ id: "slideshow-2", slides: { ...PLAIN_SLIDES, seconds: 2, assetIds: ["media-one"] } }]],
  ], "one with none left is gone, and the show's own is as written");
  assert.deepEqual(fitted.media.map((m) => m.id), ["media-one"]);
});
