//! SPEC v0.4.46 row 9 (the operator's principle 5; sheet 1 C7): the T-bar.
//! `view.tbar`'s first move off the top brings the Preview on air as a take
//! the hand holds (a mix or a wipe at the bar's position); later moves carry
//! it on, one way; the end completes it. Any other take, a recall, a load or
//! an unload lets it go. The control plane says where the hand is (`tbar`).

import { test } from "node:test";
import assert from "node:assert/strict";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { ControlPlaneState, type PackageElement, type PackageInfo } from "./state.js";
import { MockRenderBridge } from "./render-bridge.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };

function makeDeps(): { deps: DispatchDeps; state: ControlPlaneState; bridge: MockRenderBridge } {
  const state = new ControlPlaneState();
  state.loadPackage(packageInfo());
  const bridge = new MockRenderBridge();
  return { deps: { state, bridge, persistence: noPersist }, state, bridge };
}

function packageInfo(): PackageInfo {
  const graphic: PackageElement = { id: "g", kind: "graphic" };
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.3",
    qualityProfile: undefined,
    items: new Map([
      ["A1", { id: "A1", kind: "sceneRef", sceneRef: "SCN_A" }],
      ["A2", { id: "A2", kind: "sceneRef", sceneRef: "SCN_B" }],
      ["A3", { id: "A3", kind: "sceneRef", sceneRef: "SCN_A" }],
    ]),
    sequences: new Set(["R"]),
    scenes: new Map([
      ["SCN_A", { elements: [graphic] }],
      ["SCN_B", { elements: [graphic] }],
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
    videoClips: new Set(),
    transitionPresets: new Map(),
    fallbackAssetId: undefined,
  } as PackageInfo;
}

async function run(d: DispatchDeps, command: string, payload: Record<string, unknown>, role = "operator") {
  return dispatch(d, buildRegistry(d), {
    connectionId: "c1",
    role: role as never,
    envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
  });
}

/** On air A1, A2 staged on the Preview; the bridge emptied. */
async function staged() {
  const { deps, state, bridge } = makeDeps();
  await run(deps, "view.cut", { itemRef: "A1" });
  await run(deps, "preview.set", { itemRef: "A2" });
  bridge.drain();
  return { deps, state, bridge };
}

test("the bar's first move brings the Preview on air as a mix the hand holds, at the bar's position", async () => {
  const { deps, state, bridge } = await staged();
  const r = await run(deps, "view.tbar", { position: 0.2 });
  assert.equal(state.viewItem, "A2", "on air from the first move, as any take");
  assert.equal(state.previewItem, null);
  assert.equal(state.itemStateOf("A2"), "LIVE");
  assert.deepEqual(state.tbar, { item: "A2", position: 0.2 });
  assert.deepEqual(state.showStateView()["tbar"], { item: "A2", position: 0.2 });
  assert.deepEqual((r as { data?: Record<string, unknown> }).data?.["tbar"], { item: "A2", position: 0.2 });
  const sent = bridge.drain();
  assert.equal(sent.length, 1);
  assert.equal(sent[0]!.command, "view.take");
  assert.deepEqual(sent[0]!.target, { itemRef: "A2" });
  assert.equal(sent[0]!.payload["transition"], "mix");
  assert.equal(sent[0]!.payload["handPosition"], 0.2);
});

test("the switch in force rides the first move: a wipe keeps its edge, a length its sound", async () => {
  const { deps, bridge } = await staged();
  await run(deps, "view.tbar", { position: 0.1, transition: "wipe", direction: "left", durationFrames: 20 });
  const p = bridge.drain()[0]!.payload;
  assert.equal(p["transition"], "wipe");
  assert.equal(p["direction"], "left");
  assert.equal(p["durationFrames"], 20);
  assert.equal(p["handPosition"], 0.1);
});

test("the hand holds a slide, a swipe or a dip too: a slide keeps its travel, a dip its colour (v0.4.46 row 20)", async () => {
  for (const [kind, extra, want] of [
    ["slide", { direction: "down" }, { direction: "down" }],
    ["swipe", {}, { direction: "right" }],
    ["dip", { color: "#ffffff" }, { color: "#ffffff" }],
    ["dip", {}, { color: "#000000" }],
  ] as const) {
    const { deps, bridge } = await staged();
    await run(deps, "view.tbar", { position: 0.2, transition: kind, durationFrames: 24, ...extra });
    const p = bridge.drain()[0]!.payload;
    assert.equal(p["transition"], kind);
    assert.equal(p["handPosition"], 0.2);
    assert.equal(p["durationFrames"], 24);
    for (const [k, v] of Object.entries(want)) assert.equal(p[k], v, `${kind}: ${k}`);
  }
});

test("later moves carry the take on, one way, and the end completes it", async () => {
  const { deps, state, bridge } = await staged();
  await run(deps, "view.tbar", { position: 0.2 });
  bridge.drain();
  await run(deps, "view.tbar", { position: 0.6, transition: "wipe" });
  assert.deepEqual(state.tbar, { item: "A2", position: 0.6 });
  let sent = bridge.drain();
  assert.deepEqual(sent.map((d) => [d.command, d.payload]), [["view.tbar", { position: 0.6 }]], "a move, not a new take");
  for (const back of [0.6, 0.3, 0]) {
    await run(deps, "view.tbar", { position: back });
    assert.deepEqual(state.tbar, { item: "A2", position: 0.6 }, `${back}: pulled back, it holds`);
  }
  assert.deepEqual(bridge.drain(), [], "a move back sends nothing");
  await run(deps, "view.tbar", { position: 1 });
  assert.equal(state.tbar, null, "the end completes it");
  sent = bridge.drain();
  assert.deepEqual(sent.map((d) => [d.command, d.payload]), [["view.tbar", { position: 1 }]]);
  assert.equal(state.viewItem, "A2");
});

test("a flick to the end is a whole take in one move; a move from the top to the top is nothing", async () => {
  const { deps, state, bridge } = await staged();
  await run(deps, "view.tbar", { position: 0 });
  assert.equal(state.viewItem, "A1");
  assert.deepEqual(bridge.drain(), []);
  await run(deps, "view.tbar", { position: 1 });
  assert.equal(state.viewItem, "A2");
  assert.equal(state.tbar, null);
  assert.equal(bridge.drain()[0]!.payload["handPosition"], 1);
});

test("with nothing on the Preview the bar is refused and changes nothing", async () => {
  const { deps, state, bridge } = makeDeps();
  await run(deps, "view.cut", { itemRef: "A1" });
  bridge.drain();
  const before = state.stateVersion;
  await assert.rejects(run(deps, "view.tbar", { position: 0.3 }), (e: unknown) => {
    const err = e as { code?: string; message?: string };
    return err.code === "E_FORBIDDEN_STATE" && /nothing is on the Preview/.test(String(err.message));
  });
  assert.equal(state.stateVersion, before);
  assert.equal(state.tbar, null);
  assert.deepEqual(bridge.drain(), []);
});

test("any other take, a cut, a load, an unload, a recall or a resync lets go of the take in the hand", async () => {
  {
    const { deps, state } = await staged();
    await run(deps, "view.tbar", { position: 0.4 });
    await run(deps, "preview.set", { itemRef: "A3" });
    assert.deepEqual(state.tbar, { item: "A2", position: 0.4 }, "staging the next one does not");
    await run(deps, "view.take", { transition: "cut" });
    assert.equal(state.tbar, null, "a take does");
  }
  {
    const { deps, state } = await staged();
    await run(deps, "view.tbar", { position: 0.4 });
    await run(deps, "view.cut", { itemRef: "A3" });
    assert.equal(state.tbar, null, "a cut does");
  }
  {
    const { deps, state } = await staged();
    await run(deps, "view.tbar", { position: 0.4 });
    state.unloadPackage();
    assert.equal(state.tbar, null, "an unload does");
  }
  {
    const { deps, state } = await staged();
    await run(deps, "view.tbar", { position: 0.4 });
    state.loadPackage(packageInfo());
    assert.equal(state.tbar, null, "a load does");
  }
  {
    const { deps, state } = await staged();
    // `dispatch` throws on a refusal, so each of these is accepted.
    await run(deps, "snapshot.save", { name: "s1" }, "admin");
    await run(deps, "view.tbar", { position: 0.4 });
    await run(deps, "snapshot.recall", { name: "s1" }, "admin");
    assert.equal(state.tbar, null, "a recall does");
  }
  {
    const { deps, state } = await staged();
    await run(deps, "view.tbar", { position: 0.4 });
    state.resyncSnapshot();
    assert.equal(state.tbar, null, "a resync to the render node does: it shows the View's item whole");
  }
  {
    const { deps, state, bridge } = await staged();
    await run(deps, "view.tbar", { position: 0.4 });
    await run(deps, "view.cut", { itemRef: "A1" });
    await run(deps, "preview.set", { itemRef: "A3" });
    bridge.drain();
    await run(deps, "view.tbar", { position: 0.5 });
    assert.equal(bridge.drain()[0]!.command, "view.take", "after letting go, the next move starts a new take");
    assert.deepEqual(state.tbar, { item: "A3", position: 0.5 });
  }
});
