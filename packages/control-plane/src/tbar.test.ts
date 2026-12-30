//! SPEC v0.4.46 row 9 (the operator's principle 5; sheet 1 C7): the T-bar.
//! `view.tbar`'s first move off the top brings the Preview on air as a take
//! the hand holds (a mix or a wipe at the bar's position); later moves carry
//! it on or back; the end completes it. Any other take, a recall, a load or
//! an unload lets it go. The control plane says where the hand is (`tbar`).
//! Row 80: let go before half, or pulled up to the top, the take is given
//! back; let go later, it is finished.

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

test("later moves carry the take on or back, and the end completes it", async () => {
  const { deps, state, bridge } = await staged();
  await run(deps, "view.tbar", { position: 0.2 });
  bridge.drain();
  await run(deps, "view.tbar", { position: 0.6, transition: "wipe" });
  assert.deepEqual(state.tbar, { item: "A2", position: 0.6 });
  let sent = bridge.drain();
  assert.deepEqual(sent.map((d) => [d.command, d.payload]), [["view.tbar", { position: 0.6 }]], "a move, not a new take");
  await run(deps, "view.tbar", { position: 0.6 });
  assert.deepEqual(bridge.drain(), [], "where it is: nothing");
  await run(deps, "view.tbar", { position: 0.3 });
  assert.deepEqual(state.tbar, { item: "A2", position: 0.3 }, "pulled back, it goes back");
  assert.deepEqual(bridge.drain().map((d) => d.payload), [{ position: 0.3 }]);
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

/** What both monitors have, and how each item stands. */
const monitors = (state: ControlPlaneState) => [state.viewItem, state.previewItem, ...["A1", "A2", "A3"].map((i) => state.itemStateOf(i))];

test("let go before half, it goes back by itself: what was on the View had never left (v0.4.46 row 80)", async () => {
  const { deps, state, bridge } = await staged();
  const before = [monitors(state), state.viewItemStartFrame];
  assert.deepEqual(monitors(state), ["A1", "A2", "LIVE", "ARMED", "READY"]);
  await run(deps, "view.tbar", { position: 0.2, durationFrames: 20, ready: "next" });
  assert.deepEqual(monitors(state), ["A2", "A3", "READY", "LIVE", "ARMED"], "a take, and the next one is ready");
  bridge.drain();
  await run(deps, "view.tbar", { position: 0.4, letGo: true });
  assert.deepEqual([monitors(state), state.viewItemStartFrame], before);
  assert.equal(state.tbar, null);
  assert.deepEqual(
    bridge.drain().map((d) => [d.command, d.payload]),
    [["view.tbar", { position: 0, overFrames: 8, back: { itemRef: "A1" }, thenPreview: "A2" }]],
    "as long as its switch takes for that part of the way",
  );
  // It is seen until it is gone: nothing that would be seen may change yet.
  assert.deepEqual(state.itemsOnAir(), ["A1", "A2"]);
  assert.deepEqual(state.itemsOnAir(Date.now() + 1_300), ["A1"]);
  // And the bar is free for the next one.
  await run(deps, "view.tbar", { position: 0.1 });
  assert.equal(bridge.drain()[0]!.command, "view.take");
});

test("let go from half on, it is finished; at the top, it is back at once (v0.4.46 row 80)", async () => {
  const { deps, state, bridge } = await staged();
  await run(deps, "view.tbar", { position: 0.2, durationFrames: 20 });
  bridge.drain();
  await run(deps, "view.tbar", { position: 0.5, letGo: true });
  assert.deepEqual([state.viewItem, state.tbar], ["A2", null]);
  assert.deepEqual(bridge.drain().map((d) => d.payload), [{ position: 1, overFrames: 10 }]);
  // The hand is gone, and says so again: nothing begins by that.
  await run(deps, "preview.set", { itemRef: "A3" });
  bridge.drain();
  await run(deps, "view.tbar", { position: 0.9, letGo: true });
  assert.deepEqual([state.viewItem, state.previewItem, bridge.drain()], ["A2", "A3", []]);

  await run(deps, "view.tbar", { position: 0.3 });
  bridge.drain();
  await run(deps, "view.tbar", { position: 0 });
  assert.deepEqual([state.viewItem, state.previewItem, state.tbar], ["A2", "A3", null]);
  assert.deepEqual(bridge.drain().map((d) => d.payload), [{ position: 0, overFrames: 0, back: { itemRef: "A2" }, thenPreview: "A3" }]);
});

test("a long switch does not make a bar that is let go wait: a second at most", async () => {
  const { deps, bridge } = await staged();
  await run(deps, "view.tbar", { position: 0.2, durationFrames: 300 });
  bridge.drain();
  await run(deps, "view.tbar", { position: 0.4, letGo: true });
  assert.equal(bridge.drain()[0]!.payload["overFrames"], 30);
});

test("what was put in the Preview by hand meanwhile stays there; the first take of a show goes back to nothing", async () => {
  {
    const { deps, state, bridge } = await staged();
    await run(deps, "view.tbar", { position: 0.2 });
    await run(deps, "preview.set", { itemRef: "A3" });
    bridge.drain();
    await run(deps, "view.tbar", { position: 0.2, letGo: true });
    assert.deepEqual(monitors(state), ["A1", "A3", "LIVE", "READY", "ARMED"]);
    assert.equal(bridge.drain()[0]!.payload["thenPreview"], "A3");
  }
  {
    const { deps, state, bridge } = makeDeps();
    await run(deps, "preview.set", { itemRef: "A2" });
    await run(deps, "view.tbar", { position: 0.2 });
    bridge.drain();
    await run(deps, "view.tbar", { position: 0.2, letGo: true });
    assert.deepEqual(monitors(state), [null, "A2", "READY", "ARMED", "READY"]);
    assert.deepEqual(bridge.drain()[0]!.payload["back"], { itemRef: null });
  }
});

test("a scene with a length that comes back ends when it would have", async () => {
  const { deps, state, bridge } = makeDeps();
  state.requireItem("A1").durationFrames = 900;
  await run(deps, "view.cut", { itemRef: "A1" });
  await run(deps, "preview.set", { itemRef: "A2" });
  await run(deps, "view.tbar", { position: 0.2 });
  state.viewItemTakenAtMs = Date.now();
  bridge.drain();
  await run(deps, "view.tbar", { position: 0.2, letGo: true });
  assert.equal(state.itemStateOf("A1"), "PLAYING");
  const back = bridge.drain()[0]!.payload["back"] as { itemRef: string; remainingFrames: number };
  assert.ok(back.itemRef === "A1" && back.remainingFrames > 890 && back.remainingFrames <= 900, JSON.stringify(back));
});

test("what comes back is as it is now: a scene that died meanwhile stays off the air, a stopped one stays stopped", async () => {
  {
    const { deps, state, bridge } = await staged();
    await run(deps, "view.tbar", { position: 0.2, durationFrames: 20 });
    // The clip of the scene that goes off is given up on (the engine's word).
    state.markErrorHeld("A1", "held: E_CLIP_DECODE");
    bridge.drain();
    await run(deps, "view.tbar", { position: 0 });
    assert.deepEqual([state.viewItem, state.tbar], ["A2", { item: "A2", position: 0 }], "at the top the hand still has it");
    await run(deps, "view.tbar", { position: 0, letGo: true });
    assert.deepEqual([state.viewItem, state.tbar, state.itemStateOf("A1")], ["A2", null, "ERROR"]);
    assert.deepEqual(bridge.drain().map((d) => d.payload), [{ position: 0 }, { position: 1, overFrames: 20 }], "the one that can be shown is finished");
  }
  {
    const { deps, state } = makeDeps();
    state.requireItem("A1").durationFrames = 900;
    await run(deps, "view.cut", { itemRef: "A1" });
    state.stopItem("A1");
    await run(deps, "preview.set", { itemRef: "A2" });
    await run(deps, "view.tbar", { position: 0.2 });
    await run(deps, "view.tbar", { position: 0.2, letGo: true });
    assert.deepEqual([state.viewItem, state.itemStateOf("A1"), state.airings.at(-1)?.item], ["A1", "READY", null]);
  }
});

test("the slate that goes up while the hand is on the bar stays, and what is under it says nothing until it goes", async () => {
  const { deps, state } = await staged();
  await run(deps, "view.tbar", { position: 0.2 });
  await run(deps, "view.fallback", { reason: "operator" });
  await run(deps, "view.tbar", { position: 0.2, letGo: true });
  assert.deepEqual([state.fallbackActive, state.viewItem, state.airings.at(-1)?.item], [true, "A1", null]);
  await run(deps, "view.fallback", { on: false });
  assert.equal(state.airings.at(-1)?.item, "A1");
});

test("under the slate there is nothing to mix from: the bar is refused, and what the slate covers stays covered", async () => {
  const { deps, state, bridge } = await staged();
  await run(deps, "view.fallback", { reason: "operator" });
  bridge.drain();
  await assert.rejects(run(deps, "view.tbar", { position: 0.1 }), (e: unknown) => (e as { code?: string }).code === "E_FORBIDDEN_STATE");
  assert.deepEqual([state.fallbackActive, state.viewItem, bridge.drain()], [true, "A1", []]);
  await run(deps, "view.take", { transition: "mix" });
  assert.equal(state.fallbackActive, false, "a switch takes it off");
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
