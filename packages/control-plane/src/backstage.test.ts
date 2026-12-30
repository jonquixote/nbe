//! SPEC v0.4.46 row 92, §8.6.5: a guest who joins is backstage: they hear the
//! show, and neither the viewers nor the other guests hear them. They are in
//! the show from the first time the viewers see them, and stay in it; one key
//! lets them in by voice alone, or sends them backstage again. What opens a
//! guest's door goes with the directive that puts them on the View.

import { test } from "node:test";
import assert from "node:assert/strict";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { journalOf } from "./persistence.js";
import { CpError } from "./protocol.js";
import { MockRenderBridge } from "./render-bridge.js";
import { ControlPlaneState, type PackageInfo } from "./state.js";

const BESIDE = { x: 0.5, y: 0.2, w: 0.45, h: 0.45 };

/** HOST has nobody but the host; TWO has g1 beside them, and IN has TWO in it; BOTH has g1 and g2, of whom g2 is hidden. */
function show(): PackageInfo {
  const all = new Map<string, object>();
  const scene = (...elements: object[]) => ({
    elements: elements.map((e) => {
      const one = { id: `e${all.size}`, z: all.size, ...e };
      all.set(one.id, one);
      return one;
    }),
  });
  const host = { kind: "camera", cameraId: "main" };
  const guest = (id: string, more = {}) => ({ kind: "guest", guestId: id, transform: BESIDE, ...more });
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: undefined,
    items: new Map(["HOST", "TWO", "IN", "BOTH"].map((id) => [id, { id, kind: "sceneRef", sceneRef: `S_${id}` }])),
    sequences: new Set(["R"]),
    scenes: new Map([
      ["S_HOST", scene(host)],
      ["S_TWO", scene(host, guest("g1"))],
      ["S_IN", scene({ kind: "sceneRef", sceneRef: "S_TWO" })],
      ["S_BOTH", scene(host, guest("g1"), guest("g2", { id: "SECOND", visible: false }))],
    ]),
    elements: all,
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
    transitionPresets: new Map(),
    fallbackAssetId: undefined,
  } as unknown as PackageInfo;
}

const join = (id: string) => ({ guestId: id, whipUrl: `http://127.0.0.1:8889/${id}/whip` });

/** `engine` is what the render node makes of each directive. */
function desk(engine?: () => "applied" | "refused") {
  const state = new ControlPlaneState();
  state.loadPackage(show());
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = {
    state,
    bridge,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    ...(engine && { awaitOutcome: async () => (engine() === "applied" ? { kind: "applied" } : { kind: "refused", code: "E_ENGINE", reason: "it will not" }) }),
  };
  const registry = buildRegistry(deps);
  const run = (command: string, payload: Record<string, unknown> = {}, byRule = false) =>
    dispatch(deps, registry, {
      connectionId: "c1",
      role: "admin",
      envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
      ...(byRule && { byRule: true }),
    });
  /** What the directives since the last look said of the guests' doors, by command. */
  const doors = () => bridge.drain().map((d) => [d.command, (d.payload as Record<string, unknown>)["letIn"]]);
  const inShow = () => Object.fromEntries(state.doors());
  return { state, run, doors, inShow };
}

const code = (c: string, why?: RegExp) => (e: unknown) => e instanceof CpError && e.code === c && (why?.test(e.message) ?? true);

test("a guest who joins is backstage until the viewers see them, and then stays in the show", async () => {
  const { state, run, doors, inShow } = desk();
  await run("view.cut", { itemRef: "HOST" });
  await run("guest.connect", join("g1"));
  doors();
  assert.deepEqual(inShow(), { g1: false });
  await run("preview.set", { itemRef: "TWO" });
  assert.deepEqual([inShow(), doors()], [{ g1: false }, [["preview.set", undefined]]], "next is not on");
  await run("view.cut", { itemRef: "TWO" });
  assert.deepEqual([inShow(), doors()], [{ g1: true }, [["view.take", { g1: true }]]], "in the one directive");
  await run("view.cut", { itemRef: "HOST" });
  assert.deepEqual([inShow(), doors()], [{ g1: true }, [["view.take", undefined]]], "a voice over the next picture");
  const status = state.statusSnapshot()["guests"] as Array<{ letIn: boolean }>;
  assert.deepEqual(status.map((g) => g.letIn), [true]);
});

test("one who joins while their place is on the View is in the show at once, in a scene in a scene too", async () => {
  const { run, doors, inShow } = desk();
  await run("view.cut", { itemRef: "IN" });
  doors();
  await run("guest.connect", join("g1"));
  assert.deepEqual([inShow(), doors()], [{ g1: true }, [["guest.connect", { g1: true }]]]);
});

test("a guest who is hidden in the scene is not heard with it, until they are shown", async () => {
  const { run, doors, inShow } = desk();
  await run("guest.connect", join("g1"));
  await run("guest.connect", join("g2"));
  doors();
  await run("view.cut", { itemRef: "BOTH" });
  assert.deepEqual([inShow(), doors()], [{ g1: true, g2: false }, [["view.take", { g1: true }]]]);
  await run("element.toggle", { elementId: "SECOND", visible: true });
  assert.deepEqual([inShow(), doors()], [{ g1: true, g2: true }, [["element.toggle", { g2: true }]]]);
});

test("a key lets a guest in by voice, and sends them back; not from under the viewers' eyes, and not for a rule", async () => {
  const { run, doors, inShow } = desk();
  await run("view.cut", { itemRef: "HOST" });
  await run("guest.connect", join("g1"));
  doors();
  await run("guest.backstage", { guestId: "g1", backstage: false });
  assert.deepEqual([inShow(), doors()], [{ g1: true }, [["guest.backstage", { g1: true }]]]);
  await run("guest.backstage", { guestId: "g1", backstage: true });
  assert.deepEqual([inShow(), doors()], [{ g1: false }, [["guest.backstage", { g1: false }]]]);
  await assert.rejects(run("guest.backstage", { guestId: "g1", backstage: false }, true), code("E_AUTH"));
  await assert.rejects(run("guest.backstage", { guestId: "g9", backstage: false }), code("E_NOT_FOUND"));
  await run("view.cut", { itemRef: "TWO" });
  doors();
  await assert.rejects(run("guest.backstage", { guestId: "g1", backstage: true }), code("E_FORBIDDEN_STATE", /on the View/));
  assert.deepEqual([inShow(), doors()], [{ g1: true }, []]);
});

test("a take that is given back, or that the engine refuses, leaves the guest backstage", async () => {
  let says: "applied" | "refused" = "applied";
  const { run, doors, inShow } = desk(() => says);
  await run("view.cut", { itemRef: "HOST" });
  await run("guest.connect", join("g1"));
  await run("preview.set", { itemRef: "TWO" });
  doors();
  await run("view.tbar", { position: 0.4 });
  assert.deepEqual([inShow(), doors()], [{ g1: true }, [["view.take", { g1: true }]]]);
  await run("view.tbar", { position: 0 });
  assert.deepEqual([inShow(), doors()], [{ g1: false }, [["view.tbar", { g1: false }]]]);
  says = "refused";
  await assert.rejects(run("view.cut", { itemRef: "TWO" }), code("E_ENGINE"));
  assert.deepEqual(inShow(), { g1: false });
});

test("one who was in before a take that is given back stays in; one who is called again starts backstage", async () => {
  const { run, inShow } = desk();
  await run("view.cut", { itemRef: "HOST" });
  await run("guest.connect", join("g1"));
  await run("guest.backstage", { guestId: "g1", backstage: false });
  await run("preview.set", { itemRef: "TWO" });
  await run("view.tbar", { position: 0.4 });
  await run("view.tbar", { position: 0 });
  assert.deepEqual(inShow(), { g1: true });
  await run("guest.disconnect", { guestId: "g1" });
  await run("guest.connect", join("g1"));
  assert.deepEqual(inShow(), { g1: false });
});

test("an engine that comes back is told who is in the show, and so is a control plane", async () => {
  const { state, run } = desk();
  await run("view.cut", { itemRef: "HOST" });
  await run("guest.connect", join("g1"));
  await run("guest.connect", join("g2"));
  await run("guest.backstage", { guestId: "g1", backstage: false });
  const levels = state.resyncSnapshot()["guestLevels"] as Record<string, { letIn: boolean }>;
  assert.deepEqual([levels["g1"]?.letIn, levels["g2"]?.letIn], [true, false]);
  const kept = JSON.parse(JSON.stringify(journalOf(state))) as { guests: Record<string, { letIn: boolean }> };
  assert.deepEqual([kept.guests["g1"]?.letIn, kept.guests["g2"]?.letIn], [true, false]);
});
