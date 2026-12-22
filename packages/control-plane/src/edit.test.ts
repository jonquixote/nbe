//! SPEC v0.4.46 row 33: `edit.undo` and `edit.redo` over an element's changes.
//!
//! One list with the running order's (row 30), so the last thing the hand did
//! is what comes back. A drag sends many values and is one change. The render
//! node is sent every element's changes after a step, the whole set. Its half
//! is `crates/nbe-engine/tests/element_route.rs`.

import { test, mock } from "node:test";
import assert from "node:assert/strict";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { MockRenderBridge } from "./render-bridge.js";
import { ControlPlaneState, type PackageInfo } from "./state.js";

const el = (id: string, kind: string) => ({ id, kind, z: 1 });

function show(): PackageInfo {
  const scenes = { HOST: [el("cam", "camera"), el("bg", "videoLoop")], TWO: [el("cam", "camera"), el("guest", "guest")] };
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    items: new Map(["A", "B"].map((id, i) => [id, { id, kind: "sceneRef", sceneRef: i ? "TWO" : "HOST" }])),
    sequences: new Set(["R"]),
    scenes: new Map(Object.entries(scenes).map(([id, elements]) => [id, { elements }])),
    elements: new Map(Object.values(scenes).flat().map((e) => [e.id, e])),
    overlays: new Set(),
    templates: new Set(),
    bindings: new Map(),
    assets: new Map(),
    transitionPresets: new Map(),
    automation: [],
  } as unknown as PackageInfo;
}

function board() {
  const state = new ControlPlaneState();
  state.loadPackage(show());
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: { onDirty: () => {}, flushNow: () => {} } };
  const run = async (command: string, payload: Record<string, unknown> = {}, byRule = false, role = "operator") =>
    (
      await dispatch(deps, buildRegistry(deps), {
        connectionId: "c1",
        role: role as never,
        envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
        byRule,
      })
    ).data;
  const sent = () => bridge.drain().map((d) => ({ command: d.command, payload: d.payload }));
  const next = (which: "undo" | "redo") => (state.showStateView().rundown as Record<string, unknown>)[which];
  const patches = () => Object.fromEntries(state.elementPatches);
  return { state, run, sent, next, patches };
}

const box = (x: number) => ({ transform: { x, y: 0.1, w: 0.4, h: 0.4 } });

test("a change to an element is taken back and done again, and the engine is sent the whole set", async () => {
  const { run, sent, next, patches } = board();
  await run("element.set", { elementId: "cam", scope: "TWO", patch: box(0.2) });
  await run("element.toggle", { elementId: "guest", scope: "TWO" });
  sent();
  const changed = patches();
  assert.deepEqual(next("undo"), { did: "hide", itemId: null, elementId: "guest", sceneId: "TWO" });

  assert.deepEqual(await run("edit.undo"), { did: "hide", itemId: null, elementId: "guest", sceneId: "TWO" });
  assert.deepEqual(sent(), [{ command: "element.patches", payload: { patches: { "TWO/cam": box(0.2) } } }]);
  assert.deepEqual(next("undo"), { did: "place", itemId: null, elementId: "cam", sceneId: "TWO" });
  await run("edit.undo");
  assert.deepEqual(sent(), [{ command: "element.patches", payload: { patches: {} } }], "as the show has it: no change is left");
  assert.equal(next("undo"), null);

  await run("edit.redo");
  await run("edit.redo");
  assert.deepEqual(patches(), changed);
  assert.equal(next("redo"), null);
});

test("a drag is one change; a pause, another element or another scene begins the next", async () => {
  mock.timers.enable({ apis: ["Date"], now: 1_000_000 });
  try {
    const { run, patches } = board();
    const drag = async (elementId: string, scope: string | undefined, xs: number[]) => {
      for (const x of xs) {
        await run("element.set", { elementId, ...(scope ? { scope } : {}), patch: box(x) });
        mock.timers.tick(33);
      }
    };
    await drag("cam", "TWO", [0.1, 0.2, 0.3]);
    mock.timers.tick(1_000);
    await drag("cam", "TWO", [0.4, 0.5]);
    await drag("guest", "TWO", [0.1, 0.2]);
    await drag("cam", "HOST", [0.6, 0.7]);
    const steps: unknown[] = [];
    for (let i = 0; i < 4; i++) {
      await run("edit.undo");
      steps.push(patches());
    }
    assert.deepEqual(steps, [
      { "TWO/cam": box(0.5), "TWO/guest": box(0.2) },
      { "TWO/cam": box(0.5) },
      { "TWO/cam": box(0.3) },
      {},
    ]);
    await assert.rejects(run("edit.undo"), /nothing to undo/);
  } finally {
    mock.timers.reset();
  }
});

test("a change to every scene gives back what each scene had of its own", async () => {
  const { run, patches } = board();
  await run("element.set", { elementId: "cam", scope: "TWO", patch: { opacity: 0.3 } });
  await run("element.set", { elementId: "cam", patch: { opacity: 0.8 } });
  assert.deepEqual(patches(), { cam: { opacity: 0.8 } }, "the last word: the scene's own gives way");
  await run("edit.undo");
  assert.deepEqual(patches(), { "TWO/cam": { opacity: 0.3 } });
  await run("edit.redo");
  assert.deepEqual(patches(), { cam: { opacity: 0.8 } });
});

test("one list with the running order: the last thing the hand did comes back first", async () => {
  const { run, sent, next, state } = board();
  await run("rundown.move", { itemId: "B", beforeItemId: "A" });
  await run("element.set", { elementId: "cam", scope: "HOST", patch: { opacity: 0.5 } });
  await run("rundown.skip", { itemId: "A", skip: true });
  sent();
  await run("edit.undo");
  assert.deepEqual(sent(), [], "the running order alone: nothing for the engine");
  await run("edit.undo");
  assert.deepEqual(sent().map((d) => d.command), ["element.patches"]);
  assert.deepEqual(next("undo"), { did: "move", itemId: "B", elementId: null, sceneId: null });
  await run("edit.undo");
  assert.deepEqual([...state.pkg!.items.keys()], ["A", "B"]);
});

test("what a rule changes is not the hand's to undo, and the hand's own still is", async () => {
  const { run, next, patches } = board();
  await run("element.set", { elementId: "cam", scope: "HOST", patch: { opacity: 0.5 } });
  await run("element.toggle", { elementId: "bg", visible: false }, true);
  assert.deepEqual(next("undo"), { did: "opacity", itemId: null, elementId: "cam", sceneId: "HOST" });
  await run("edit.undo");
  assert.deepEqual(patches(), { bg: { visible: false } }, "the rule's change stands");
});

test("a producer takes back the order's changes and never an element's", async () => {
  const { run, sent, patches, state } = board();
  const producer = (command: string, payload = {}) => run(command, payload, false, "producer");
  await producer("rundown.move", { itemId: "B", beforeItemId: "A" });
  await producer("edit.undo");
  await producer("edit.redo");
  assert.deepEqual([...state.pkg!.items.keys()], ["B", "A"], "the order is the producer's too");

  await run("element.set", { elementId: "cam", scope: "TWO", patch: box(0.2) });
  sent();
  await assert.rejects(producer("edit.undo"), (e: { code?: string }) => e.code === "E_AUTH");
  await run("edit.undo");
  sent();
  await assert.rejects(producer("edit.redo"), (e: { code?: string }) => e.code === "E_AUTH");
  assert.deepEqual([patches(), sent()], [{}, []], "nothing moved, and the engine heard nothing");
});
