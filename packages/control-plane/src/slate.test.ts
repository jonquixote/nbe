//! SPEC v0.4.46 row 73, §7.14, §10.3: the slate never interrupts a show that
//! is well, and it goes as it came. `view.fallback` with `on: false` takes it
//! off again, and so does the key of the scene it is over; what was on the
//! View is there as it was. A scene whose camera or guest is all of its
//! picture, and is not there, is not put on air unless it is asked for anyway.

import { test } from "node:test";
import assert from "node:assert/strict";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { CpError } from "./protocol.js";
import { MockRenderBridge } from "./render-bridge.js";
import { ControlPlaneState, type PackageInfo } from "./state.js";
import { buildTick, newWorldTelemetry } from "./telemetry.js";

const BESIDE = { x: 0.5, y: 0.2, w: 0.45, h: 0.45 };

/** HOST is a camera, GUEST a guest, each the whole picture; TWO has both in boxes; IN has the guest's scene in it, in a box for BOX; STILL is a picture. */
function show(): PackageInfo {
  const all = new Map<string, object>();
  const scene = (...elements: object[]) => ({
    elements: elements.map((e) => {
      const one = { id: `e${all.size}`, z: all.size, ...e };
      all.set(one.id, one);
      return one;
    }),
  });
  const items: [string, object][] = ["HOST", "GUEST", "TWO", "IN", "BOX", "STILL"].map((id) => [id, { id, kind: "sceneRef", sceneRef: `S_${id}` }]);
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: undefined,
    items: new Map([...items, ["WIDE", { id: "WIDE", kind: "live", sourceId: "camera:wide" }]]),
    sequences: new Set(["R"]),
    scenes: new Map([
      ["S_HOST", scene({ kind: "camera", cameraId: "main" }, { kind: "lowerThird", templateId: "t" })],
      ["S_GUEST", scene({ kind: "guest", guestId: "g1" })], // e2
      ["S_TWO", scene({ kind: "camera", cameraId: "main", transform: { ...BESIDE, x: 0.03 } }, { kind: "guest", guestId: "g1", transform: BESIDE })],
      ["S_IN", scene({ kind: "sceneRef", sceneRef: "S_GUEST" })],
      ["S_BOX", scene({ kind: "sceneRef", sceneRef: "S_GUEST", transform: BESIDE })],
      ["S_STILL", scene({ kind: "clip", assetId: "pic", still: true })],
    ]),
    elements: all,
    overlays: new Set(),
    templates: new Set(["t"]),
    breakingTemplates: new Set(),
    tickerExists: false,
    clockElements: new Set(),
    plugins: new Set(),
    automationRules: new Set(),
    automation: [],
    bindings: new Map(),
    assets: new Map([["pic", { id: "pic", kind: "image" }]]),
    transitionPresets: new Map(),
    fallbackAssetId: undefined,
  } as unknown as PackageInfo;
}

function desk() {
  const state = new ControlPlaneState();
  state.loadPackage(show());
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: { onDirty: () => {}, flushNow: () => {} } };
  const registry = buildRegistry(deps);
  const run = (command: string, payload: Record<string, unknown> = {}) =>
    dispatch(deps, registry, {
      connectionId: "c1",
      role: "operator",
      envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
    });
  const sent = () => bridge.drain().map((d) => ({ command: d.command, payload: d.payload }));
  /** Refused, with its reason; the show is where it was and the render node heard nothing. */
  const refused = async (command: string, payload: Record<string, unknown>, why: RegExp) => {
    const before = [state.viewItem, state.previewItem, state.fallbackActive, state.stateVersion];
    sent();
    await assert.rejects(run(command, payload), (e: unknown) => e instanceof CpError && e.code === "E_FORBIDDEN_STATE" && why.test(e.message));
    assert.deepEqual([state.viewItem, state.previewItem, state.fallbackActive, state.stateVersion], before);
    assert.deepEqual(sent(), []);
  };
  return { state, run, sent, refused };
}

test("the slate is taken off again, and what was on air is there as it was", async () => {
  const { state, run, sent } = desk();
  await run("view.cut", { itemRef: "STILL" });
  await run("view.fallback");
  assert.deepEqual([state.fallbackActive, state.viewItem, state.itemStateOf("STILL")], [true, "STILL", "LIVE"]);
  sent();
  const r = await run("view.fallback", { on: false });
  assert.deepEqual(r.data, { fallbackActive: false });
  assert.deepEqual([state.fallbackActive, state.viewItem], [false, "STILL"]);
  assert.deepEqual(sent(), [{ command: "view.fallback", payload: { on: false } }]);
  assert.equal(state.resyncSnapshot()["fallbackActive"], false);
  // Said again, and never said: nothing is wrong with that.
  await run("view.fallback", { on: false });
  await run("view.fallback", { on: true });
  assert.equal(state.fallbackActive, true);
});

test("the key of the scene the slate is over takes it off", async () => {
  const { state, run, sent } = desk();
  await run("view.cut", { itemRef: "STILL" });
  sent();
  await run("view.cut", { itemRef: "STILL" });
  assert.deepEqual(sent(), [], "it is on air: nothing to do");
  await run("view.fallback");
  sent();
  await run("view.cut", { itemRef: "STILL" });
  assert.deepEqual(sent(), [{ command: "view.fallback", payload: { on: false } }]);
  assert.deepEqual([state.fallbackActive, state.viewItem], [false, "STILL"]);
  // Another scene, as ever: a take, which takes the slate off itself.
  await run("view.fallback");
  sent();
  await run("view.cut", { itemRef: "HOST" });
  assert.deepEqual([state.fallbackActive, state.viewItem, sent().map((d) => d.command)], [false, "HOST", ["view.take"]]);
});

test("the slate stays over what cannot be shown any more", async () => {
  const { state, run, refused } = desk();
  await run("view.cut", { itemRef: "STILL" });
  state.markMissing("STILL");
  assert.equal(state.fallbackActive, true);
  await refused("view.fallback", { on: false }, /put another scene on/);
  await run("view.cut", { itemRef: "HOST" });
  assert.equal(state.fallbackActive, false);
});

const line = (source: string, lost: boolean) => ({ source, lost });

test("a scene that is a guest who is not there, or a camera without a picture, is not put on air unasked", async () => {
  const { state, run, refused } = desk();
  await run("view.cut", { itemRef: "STILL" });
  state.noteLive([line("camera:main", true), line("camera:wide", false)]);
  for (const itemRef of ["GUEST", "IN"]) await refused("view.cut", { itemRef }, /the guest is not connected/);
  await refused("view.cut", { itemRef: "HOST" }, /the camera gives no picture/);
  await run("preview.set", { itemRef: "GUEST" });
  await refused("view.take", {}, /the guest is not connected/);
  await refused("view.tbar", { position: 0.2 }, /the guest is not connected/);

  // In a box, or behind nothing that is live, nothing is interrupted.
  for (const itemRef of ["TWO", "BOX", "WIDE"]) {
    await run("view.cut", { itemRef });
    assert.equal(state.viewItem, itemRef);
  }
  // The one on air is not asked again, whatever became of it.
  state.noteLive([line("camera:wide", true)]);
  await run("view.cut", { itemRef: "WIDE" });

  // Asked for anyway.
  await run("preview.set", { itemRef: "GUEST" });
  await run("view.take", { anyway: true });
  assert.equal(state.viewItem, "GUEST");
  await run("view.cut", { itemRef: "HOST", anyway: true });
  assert.equal(state.viewItem, "HOST");
});

test("they are there: nothing is asked, and nothing while the render node has not said", async () => {
  const { state, run } = desk();
  for (const live of [null, [line("camera:main", false), line("guest:g1", false), line("camera:wide", false)]]) {
    state.noteLive(live);
    for (const itemRef of ["GUEST", "HOST", "WIDE", "IN"]) await run("view.cut", { itemRef });
    assert.deepEqual(state.itemsNotThere(), []);
  }
});

test("an element that was moved or hidden counts as it is now", async () => {
  const { state, run, refused } = desk();
  await run("view.cut", { itemRef: "STILL" });
  state.noteLive([]);
  await refused("view.cut", { itemRef: "GUEST" }, /not connected/);
  await run("element.set", { elementId: "e2", scope: "S_GUEST", patch: { transform: BESIDE } });
  assert.deepEqual(state.notThere("GUEST"), []);
  await run("view.cut", { itemRef: "GUEST" });
  assert.equal(state.viewItem, "GUEST");
});

test("the tick has the scenes that would interrupt the show, and who holds the slate", async () => {
  const { state } = desk();
  const world = newWorldTelemetry();
  assert.deepEqual([buildTick(state, world, 0).notThere, buildTick(state, world, 0).fallbackBy], [[], []]);
  const version = state.stateVersion;
  state.noteLive([line("camera:main", true), line("camera:wide", false), line("guest:g1", false)]);
  assert.deepEqual(buildTick(state, world, 0).notThere, [{ itemId: "HOST", sources: ["camera:main"] }]);
  assert.equal(state.stateVersion, version, "news of the machine is no change of the show");
});
