//! SPEC v0.4.46 row 69, §7.19: a picture in a frame, and words in one.
//!
//! What is said of a frame is said part by part, and airs as it is said here
//! (`crates/nbe-engine/src/frame.rs`, and its tests there and in
//! `tests/frames.rs`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { mediaFolder } from "./media.js";
import { NO_FRAME, type FramePart } from "./protocol.js";
import { MockRenderBridge } from "./render-bridge.js";
import { ControlPlaneState, type PackageElement, type PackageInfo, type PackageItem, type SceneElementView } from "./state.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };
const code = (c: string, says = /./) => (e: unknown) => (e as { code?: string }).code === c && says.test((e as Error).message);
const SHOULDER = { x: 0.6, y: 0.1, w: 0.35, h: 0.5 };
const NEWS: FramePart = { color: "#c8102e", width: 0.2, panel: "#0b1a2e", opacity: 0.9, accent: "#c8102e", heading: "Harbour reopens" };

const SCENES: Record<string, PackageElement[]> = {
  HOST: [
    { id: "cam", kind: "camera", cameraId: "main", z: 1 },
    { id: "name", kind: "graphic", templateId: "lower", z: 5 },
    { id: "both", kind: "group", children: ["cam"], z: 6 },
  ],
  NEWS: [
    { id: "box", kind: "clip", assetId: "beach", still: true, z: 1, transform: SHOULDER, frame: { width: 0.2, heading: "As written" } },
    { id: "note", kind: "card", z: 2, frame: { text: "A note" } },
  ],
};

function show(): PackageInfo {
  const items: PackageItem[] = Object.keys(SCENES).map((id) => ({ id: id[0]!, kind: "sceneRef", sceneRef: id }));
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
    templates: new Set(["lower"]),
    breakingTemplates: new Set(),
    tickerExists: false,
    clockElements: new Set(),
    plugins: new Set(),
    automationRules: new Set(),
    automation: [],
    bindings: new Map(),
    assets: new Map([["slate", "slate.png"], ["beach", "beach.png"], ["film", "film.mp4"]]),
    pictures: ["slate", "beach"],
    media: new Map([["beach", { is: "still" as const, shape: { x: 0.25, y: 0, w: 0.5, h: 1 } }]]),
    videoClips: new Set(["film"]),
    transitionPresets: new Map(),
    fallbackAssetId: "slate",
    qualityProfile: undefined,
  };
}

function board() {
  const state = new ControlPlaneState();
  const root = mkdtempSync(join(tmpdir(), "nbe-frames-"));
  mkdirSync(mediaFolder(root, "show-1"), { recursive: true });
  writeFileSync(join(mediaFolder(root, "show-1"), "storm-1.mp4"), "x");
  state.mediaRoot = root;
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
    ).data as { itemId: string; elements: string[] };
  const frame = (elementId: string, frame: FramePart, scope?: string) => run("element.set", { elementId, ...(scope && { scope }), patch: { frame } });
  const seen = (sceneId: string, id: string): SceneElementView => state.sceneElementsView(sceneId).find((e) => e.id === id)!;
  const sent = () => bridge.drain().map(({ command, payload }) => ({ command, payload: payload as Record<string, never> }));
  return { state, run, frame, seen, sent };
}

test("what is said of a frame stands by itself, and the rest is as the show has it", async () => {
  const { state, run, frame, seen, sent } = board();
  assert.equal(seen("HOST", "cam").frame, null, "a picture that never had one");
  assert.equal(seen("HOST", "name").frame, null);
  assert.deepEqual(seen("NEWS", "box").frame, { ...NO_FRAME, width: 0.2, heading: "As written" });

  await frame("box", { heading: "On the air" }, "NEWS");
  assert.deepEqual(sent(), [{ command: "element.set", payload: { elementId: "box", scope: "NEWS", patch: { frame: { heading: "On the air" } } } }]);
  await frame("box", { accent: "#00ff00" });
  assert.deepEqual(seen("NEWS", "box").frame, { ...NO_FRAME, width: 0.2, heading: "On the air", accent: "#00ff00" });
  assert.deepEqual(seen("NEWS", "box").declared.frame, { ...NO_FRAME, width: 0.2, heading: "As written" });
  assert.deepEqual(state.resyncSnapshot().elementPatches, { box: { frame: { accent: "#00ff00" } }, "NEWS/box": { frame: { heading: "On the air" } } });
  assert.equal((state.showStateView().rundown as { undo: { did: string } }).undo.did, "frame");

  // On no band again: said, as the last word on it.
  await frame("box", { accent: null }, "NEWS");
  assert.equal(seen("NEWS", "box").frame!.accent, null);
  await run("edit.undo");
  assert.equal(seen("NEWS", "box").frame!.accent, "#00ff00");
});

test("a frame that is as the show has it is no change", async () => {
  const { state, frame } = board();
  const kept = () => state.rundownPlan()!.patches;
  await frame("box", { heading: "New", shadow: 0.5, accent: "#00ff00" }, "NEWS");
  await frame("box", { heading: "As written" }, "NEWS");
  assert.deepEqual(kept(), { "NEWS/box": { frame: { shadow: 0.5, accent: "#00ff00" } } });
  await frame("box", { shadow: 0, accent: null }, "NEWS");
  assert.deepEqual(kept(), {}, "nothing of it is kept for the next night");
});

test("a frame's box is the frame's, whatever the shape of the picture in it", async () => {
  const { run, seen, state } = board();
  const place = { x: 0.5, y: 0, w: 0.5, h: 0.5 };
  // Half as wide as the View and as high.
  const half = { x: 0.625, y: 0, w: 0.25, h: 0.5 };
  const media = (id: string, frame?: FramePart) => ({ source: { kind: "media", id }, box: place, ...(frame && { frame }) });
  const file = (frame?: FramePart) => ({ file: "storm-1.mp4", name: "Storm", box: place, ...(frame && { frame }) });
  const { elements } = await run("scene.set", { sceneId: "HOST", elements: [media("beach"), media("beach", NEWS), media("beach", { corners: 0.5 }), file(), file({ opacity: 1 })] });
  const boxes = () => elements.map((id) => seen("HOST", id).box);
  assert.deepEqual(boxes(), [half, place, half, place, place], "nobody knows yet what shape the file has");
  state.noteMedia([{ id: "media-storm", state: "ready", transform: { x: 0.25, y: 0, w: 0.5, h: 1 }, durationFrames: 90, hasAudio: true }]);
  assert.deepEqual(boxes(), [half, place, half, half, place]);
  assert.deepEqual(state.mediaView().map((m) => [m.id, m.shape]), [["beach", 2], ["media-storm", 2]]);
});

test("what is put into a scene comes in a frame, and words alone in one", async () => {
  const { run, seen, sent } = board();
  const { elements } = await run("scene.set", {
    sceneId: "HOST",
    elements: [
      { id: "cam" },
      { id: "name" },
      { id: "both" },
      { source: { kind: "media", id: "beach" }, box: SHOULDER, frame: NEWS },
      { file: "storm-1.mp4", name: "Storm", box: SHOULDER, frame: { ...NEWS, whole: true } },
      { slides: { pictures: [{ assetId: "beach" }] }, frame: NEWS },
      { frame: { ...NEWS, text: "Nine days shut." }, box: SHOULDER },
      { frame: NEWS },
    ],
  });
  assert.deepEqual(elements, ["cam", "name", "both", "box", "media-storm", "slideshow", "words", "words-2"]);
  assert.deepEqual(seen("HOST", "box").frame, { ...NO_FRAME, ...NEWS });
  assert.equal(seen("HOST", "media-storm").frame!.whole, true);
  assert.deepEqual([seen("HOST", "words").kind, seen("HOST", "words").source, seen("HOST", "words").box], ["card", null, SHOULDER]);
  const [directive] = sent();
  const made = (directive!.payload as unknown as { scenes: Array<{ elements: PackageElement[] }> }).scenes[0]!.elements;
  assert.deepEqual(made.at(-2), { id: "words", z: 6, transform: SHOULDER, frame: { ...NEWS, text: "Nine days shut." }, kind: "card" });
  assert.deepEqual(made.at(-3)!.frame, NEWS);

  // Named again it is as it was, and what changes its pictures leaves its frame.
  await run("scene.set", { sceneId: "HOST", elements: [{ id: "slideshow", slides: { byHand: true } }, { id: "words" }] });
  assert.deepEqual([seen("HOST", "slideshow").frame, seen("HOST", "words").frame!.text], [{ ...NO_FRAME, ...NEWS }, "Nine days shut."]);
});

test("what is no picture wears none, and words have no picture to colour", async () => {
  const { state, run, frame } = board();
  const before = JSON.stringify(state.resyncSnapshot());
  await assert.rejects(frame("name", NEWS), code("E_UNSUPPORTED_FEATURE", /graphic: it is no picture to put in a frame/));
  await assert.rejects(frame("both", NEWS), code("E_UNSUPPORTED_FEATURE", /is a group/));
  for (const patch of [{ effects: { blur: 1 } }, { chromaKey: { enabled: true } }, { transform: { crop: { w: 0.5 } } }]) {
    await assert.rejects(run("element.set", { elementId: "note", patch }), code("E_UNSUPPORTED_FEATURE", /words in a frame/));
  }
  const bad = [{ width: 1.1 }, { color: "red" }, { panel: null }, { heading: "x".repeat(161) }, { text: "x".repeat(801) }, { font: "mine" }, { glow: 1 }];
  for (const f of bad) await assert.rejects(frame("cam", f as FramePart), code("E_BAD_PAYLOAD"), JSON.stringify(f));
  assert.equal(JSON.stringify(state.resyncSnapshot()), before);
  await run("element.set", { elementId: "note", scope: "NEWS", patch: { transform: SHOULDER, frame: { heading: "A heading" } } });
});
