//! SPEC v0.4.46 row 75, §16.2: a take leaves the next scene in the Preview.
//! `ready: "next"` on a take, a cut or the T-bar's first move puts the scene
//! that comes after the one taken there, in the same directive; the board
//! asks for it, so its switches always have something to bring in.

import { test } from "node:test";
import assert from "node:assert/strict";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { MockRenderBridge } from "./render-bridge.js";
import { ControlPlaneState, type PackageInfo } from "./state.js";

const FULL = { id: "", z: 0 };

/** A, B, C and D are pictures; G is a guest who fills it. */
function show(): PackageInfo {
  const names = ["A", "B", "G", "C", "D"];
  const scenes = names.map((id) => {
    const e = id === "G" ? { ...FULL, id: "eG", kind: "guest", guestId: "g1" } : { ...FULL, id: `e${id}`, kind: "clip", assetId: `pic${id}`, still: true };
    return [`S_${id}`, { elements: [e] }] as const;
  });
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: undefined,
    items: new Map(names.map((id) => [id, { id, kind: "sceneRef", sceneRef: `S_${id}`, ...(id === "B" ? { durationFrames: 90 } : {}) }])),
    sequences: new Set(["R"]),
    scenes: new Map(scenes),
    elements: new Map(scenes.map(([, s]) => [s.elements[0]!.id, s.elements[0]!])),
    overlays: new Set(),
    templates: new Set(),
    breakingTemplates: new Set(),
    tickerExists: false,
    clockElements: new Set(),
    plugins: new Set(),
    automationRules: new Set(),
    automation: [],
    bindings: new Map(),
    assets: new Map(names.map((id) => [`pic${id}`, { id: `pic${id}`, kind: "image" }])),
    transitionPresets: new Map(),
    fallbackAssetId: undefined,
  } as unknown as PackageInfo;
}

function desk() {
  const state = new ControlPlaneState();
  state.loadPackage(show());
  // The guest has not joined.
  state.noteLive([]);
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: { onDirty: () => {}, flushNow: () => {} } };
  const registry = buildRegistry(deps);
  const run = (command: string, payload: Record<string, unknown> = {}) =>
    dispatch(deps, registry, {
      connectionId: "c1",
      role: "operator",
      envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
    });
  const sent = () => bridge.drain().map((d) => ({ command: d.command, payload: d.payload as Record<string, unknown> }));
  const monitors = () => [state.viewItem, state.previewItem];
  return { state, run, sent, monitors };
}

test("a take leaves the scene after it in the Preview, in one directive", async () => {
  const { state, run, sent, monitors } = desk();
  await run("preview.set", { itemRef: "A" });
  sent();
  await run("view.take", { transition: "mix", durationFrames: 15, ready: "next" });
  assert.deepEqual(monitors(), ["A", "B"]);
  assert.equal(state.itemStateOf("B"), "ARMED");
  const [d, ...more] = sent();
  assert.deepEqual([d!.command, d!.payload["thenPreview"], d!.payload["ready"], more], ["view.take", "B", undefined, []]);
  // And again, with nothing else pressed. The guest is not there, so not next.
  await run("view.take", { ready: "next" });
  assert.deepEqual(monitors(), ["B", "C"]);
  assert.equal(state.itemStateOf("A"), "READY");
});

test("after the last scene the one that left is next", async () => {
  const { run, monitors } = desk();
  await run("view.cut", { itemRef: "B" });
  await run("view.cut", { itemRef: "D", ready: "next" });
  assert.deepEqual(monitors(), ["D", "B"]);
});

test("what is skipped, missing or without its guest is passed over", async () => {
  const { state, run, monitors } = desk();
  state.itemStates.set("B", "MISSING");
  await run("rundown.skip", { itemId: "C", skip: true });
  await run("view.cut", { itemRef: "A", ready: "next" });
  assert.deepEqual(monitors(), ["A", "D"]);
  state.noteLive([{ source: "guest:g1", lost: false }]);
  await run("view.cut", { itemRef: "D", ready: "next" });
  await run("view.cut", { itemRef: "A", ready: "next" });
  assert.deepEqual(monitors(), ["A", "G"], "joined");
  // One that has run is ready again.
  state.itemStates.set("G", "DONE");
  await run("preview.set", { itemRef: "D" });
  await run("view.take", { ready: "next" });
  await run("view.cut", { itemRef: "A", ready: "next" });
  assert.equal(state.itemStateOf("G"), "ARMED");
});

test("a scene put on the air past the Preview leaves the Preview alone", async () => {
  const { run, sent, monitors } = desk();
  await run("preview.set", { itemRef: "D" });
  sent();
  await run("view.cut", { itemRef: "A", ready: "next" });
  assert.deepEqual(monitors(), ["A", "D"]);
  assert.equal(sent()[0]!.payload["thenPreview"], undefined);
});

test("the T-bar's first move does the same", async () => {
  const { run, sent, monitors } = desk();
  await run("preview.set", { itemRef: "A" });
  sent();
  await run("view.tbar", { position: 0.1, ready: "next" });
  assert.deepEqual(monitors(), ["A", "B"]);
  await run("view.tbar", { position: 1, ready: "next" });
  assert.deepEqual(monitors(), ["A", "B"]);
  assert.deepEqual(sent().map((d) => [d.command, d.payload["thenPreview"]]), [["view.take", "B"], ["view.tbar", undefined]]);
});

test("a take that says nothing of it does as the last one that did", async () => {
  const { state, run, monitors } = desk();
  await run("preview.set", { itemRef: "A" });
  await run("view.take");
  assert.deepEqual(monitors(), ["A", null], "as ever, until it is asked for");
  await run("view.cut", { itemRef: "B", ready: "next" });
  assert.deepEqual(monitors(), ["B", "C"]);
  // A rule's cut, a deck's TAKE.
  await run("view.cut", { itemRef: "C" });
  assert.deepEqual(monitors(), ["C", "D"]);
  await run("view.take", { ready: "nothing" });
  assert.deepEqual(monitors(), ["D", null]);
  await run("view.cut", { itemRef: "A" });
  assert.deepEqual(monitors(), ["A", null]);
  assert.equal(state.resyncSnapshot()["previewItem"], null);
});

test("a take that is refused changes neither monitor", async () => {
  const { state, run, sent, monitors } = desk();
  await run("preview.set", { itemRef: "A" });
  sent();
  await assert.rejects(run("view.take", { preset: "none such", ready: "next" }));
  assert.deepEqual([monitors(), sent()], [[null, "A"], []]);
  assert.equal(state.itemStateOf("B"), "READY");
});
