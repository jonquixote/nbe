//! SPEC v0.4.46 row 30: the running order, changed as the show runs.
//!
//! A plan laid over the package: scenes moved, skipped, added and removed,
//! taken back and done again, and kept for the show from one run to the next.
//! The render node resolves items by id, so it hears of the added items, the
//! whole set, and of nothing else. Its half is
//! `crates/nbe-engine/tests/added_items.rs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { buildRegistry, dispatch, roleAllowed, type DirectiveOutcome, type DispatchDeps } from "./dispatch.js";
import { MockRenderBridge } from "./render-bridge.js";
import { StatePersistence } from "./persistence.js";
import { previewStepTarget, type StepView } from "./preview-step.js";
import { fitPlan, type RundownPlan } from "./rundown.js";
import { ControlPlaneState, type PackageInfo, type PackageItem } from "./state.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };

const ITEMS: PackageItem[] = [
  { id: "A", kind: "sceneRef", sceneRef: "OPEN", durationFrames: 150, autoFollow: true, audioPolicy: "bed" },
  { id: "B", kind: "sceneRef", sceneRef: "HOST", plannedFrames: 600 },
  { id: "C", kind: "sceneRef", sceneRef: "FIELD", durationFrames: 300, transitionIn: "wipe" },
  { id: "D", kind: "sceneRef", sceneRef: "CLOSE" },
];

function show(items: PackageItem[] = ITEMS, scenes = ["OPEN", "HOST", "FIELD", "CLOSE", "SPARE"]): PackageInfo {
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: undefined,
    items: new Map(items.map((i) => [i.id, i])),
    sequences: new Set(["R"]),
    scenes: new Map(scenes.map((id) => [id, { elements: [] }])),
    elements: new Map(),
    overlays: new Set(),
    templates: new Set(["NAME"]),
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

function board(pkg = show(), extra: Partial<DispatchDeps> = {}) {
  const state = new ControlPlaneState();
  state.loadPackage(pkg);
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: noPersist, ...extra };
  const run = async (command: string, payload: Record<string, unknown> = {}) =>
    (
      await dispatch(deps, buildRegistry(deps), {
        connectionId: "c1",
        role: "operator" as never,
        envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
      })
    ).data;
  const sent = () => bridge.drain().map((d) => ({ command: d.command, payload: d.payload }));
  return { state, run, sent };
}

type View = { changed: boolean; undo: unknown; redo: unknown; items: Array<{ id: string; skipped: boolean; added: boolean; durationFrames: number | null; sceneRef: string | null }> };
const rundown = (s: ControlPlaneState) => s.showStateView().rundown as View;
const order = (s: ControlPlaneState) => rundown(s).items.map((i) => (i.skipped ? `(${i.id})` : i.id)).join(" ");
const code = (want: string) => (e: unknown) => (e as { code?: string }).code === want;

test("a scene moves: the board, what plays next and the deck's NEXT all follow the new order, and the engine is not told", async () => {
  const { state, run, sent } = board();
  assert.equal(order(state), "A B C D");
  assert.equal(rundown(state).changed, false, "the show opens as written");

  await run("rundown.move", { itemId: "C", beforeItemId: "B" });
  assert.equal(order(state), "A C B D");
  assert.equal(rundown(state).changed, true);
  assert.equal(state.itemAfter("A"), "C", "A follows on to C now");
  state.viewItem = "A";
  assert.deepEqual(previewStepTarget(state.showStateView() as StepView, "next"), { itemRef: "C", skipped: [] });

  await run("rundown.move", { itemId: "A", beforeItemId: null });
  assert.equal(order(state), "C B D A", "to the end");
  assert.equal(state.itemAfter("A"), undefined);
  await run("rundown.move", { itemId: "B", beforeItemId: "B" });
  assert.equal(order(state), "C B D A", "in front of itself is where it is");
  assert.deepEqual(sent(), [], "the engine knows no order");

  await assert.rejects(run("rundown.move", { itemId: "NOPE", beforeItemId: null }), code("E_NOT_FOUND"));
  await assert.rejects(run("rundown.move", { itemId: "A", beforeItemId: "NOPE" }), code("E_NOT_FOUND"));
});

test("a skipped scene stays on the board and is passed over; so is one known to be broken", async () => {
  const { state, run } = board();
  await run("rundown.skip", { itemId: "B", skip: true });
  assert.equal(order(state), "A (B) C D");
  assert.equal(state.itemAfter("A"), "C");
  state.viewItem = "A";
  assert.deepEqual(previewStepTarget(state.showStateView() as StepView, "next"), {
    itemRef: "C",
    skipped: [{ id: "B", state: "SKIPPED" }],
  });
  state.itemStates.set("C", "MISSING");
  assert.equal(state.itemAfter("A"), "D", "a scene whose media is missing does not stop the show");
  state.itemStates.set("C", "ERROR");
  assert.equal(state.itemAfter("A"), "D");

  await run("rundown.skip", { itemId: "B", skip: false });
  assert.equal(order(state), "A B C D");
  assert.equal(state.itemAfter("A"), "B");
  assert.equal(rundown(state).changed, false, "put back, the show is as written again");
});

test("a scene added is another airing of it, with its length, sound and way on air; the engine gets the whole set", async () => {
  const { state, run, sent } = board();
  assert.deepEqual(await run("rundown.add", { itemId: "A", beforeItemId: "D" }), { itemId: "A-2" });
  assert.equal(order(state), "A B C A-2 D");
  assert.deepEqual(state.pkg!.items.get("A-2"), { ...ITEMS[0]!, id: "A-2" });
  assert.deepEqual(sent(), [{ command: "rundown.items", payload: { added: [{ id: "A-2", of: "A", sceneRef: "OPEN" }], graphics: [], media: [], scenes: [] } }]);

  // A scene brings the length of the item that plays it; one nothing plays comes bare.
  assert.deepEqual(await run("rundown.add", { sceneId: "FIELD", beforeItemId: null }), { itemId: "C-2" });
  assert.equal(state.pkg!.items.get("C-2")!.durationFrames, 300);
  assert.deepEqual(await run("rundown.add", { sceneId: "SPARE", beforeItemId: null }), { itemId: "SPARE-2" });
  assert.deepEqual(state.pkg!.items.get("SPARE-2"), { id: "SPARE-2", kind: "sceneRef", sceneRef: "SPARE" });
  // A copy of a copy is of the same thing.
  assert.deepEqual(await run("rundown.add", { itemId: "A-2", beforeItemId: "B" }), { itemId: "A-3" });
  assert.equal(order(state), "A A-3 B C A-2 D C-2 SPARE-2");
  assert.deepEqual(sent().at(-1)!.payload, {
    added: [
      { id: "A-2", of: "A", sceneRef: "OPEN" },
      { id: "C-2", of: "C", sceneRef: "FIELD" },
      { id: "SPARE-2", of: null, sceneRef: "SPARE" },
      { id: "A-3", of: "A", sceneRef: "OPEN" },
    ],
    graphics: [],
    media: [],
    scenes: [],
  });
  assert.deepEqual(rundown(state).items.filter((i) => i.added).map((i) => i.id), ["A-3", "A-2", "C-2", "SPARE-2"]);

  // An engine that starts again is sent them.
  assert.deepEqual(state.resyncSnapshot(0).addedItems, state.addedItems());
  await assert.rejects(run("rundown.add", { sceneId: "NOPE", beforeItemId: null }), code("E_NOT_FOUND"));
  await assert.rejects(run("rundown.add", { itemId: "NOPE", beforeItemId: null }), code("E_NOT_FOUND"));
  await assert.rejects(run("rundown.add", { itemId: "A", sceneId: "OPEN", beforeItemId: null }), code("E_BAD_PAYLOAD"));
});

/** Every way an added scene leaves the show. */
const OUT = [["rundown.remove", { itemId: "A-2" }], ["edit.undo", {}], ["rundown.restore", {}]] as const;

test("a scene leaves the show from the Preview, and what was there before it is back (v0.4.46 row 78)", async () => {
  for (const [command, payload] of OUT) {
    const { state, run, sent } = board();
    await run("preview.set", { itemRef: "C" });
    await run("rundown.add", { itemId: "A", beforeItemId: null });
    await run("preview.set", { itemRef: "A-2" });
    sent();
    await run(command, payload);
    assert.deepEqual([order(state), state.previewItem, state.itemStateOf("C")], ["A B C D", "C", "ARMED"], command);
    // In one directive: no frame of the Preview is without a scene.
    assert.deepEqual(sent(), [{ command: "rundown.items", payload: { added: [], graphics: [], media: [], scenes: [], preview: "C" } }], command);
  }
});

test("with nothing there before, the nearest scene that can be shown is in the Preview; with none, it is empty", async () => {
  const { state, run, sent } = board();
  await run("rundown.add", { itemId: "A", beforeItemId: "C" });
  assert.equal(order(state), "A B A-2 C D");
  await run("preview.set", { itemRef: "A-2" });
  await run("rundown.skip", { itemId: "C", skip: true });
  state.viewItem = "D";
  await run("rundown.remove", { itemId: "A-2" });
  assert.equal(state.previewItem, "B", "C is skipped and D is on the air");

  await run("rundown.add", { itemId: "A", beforeItemId: "C" });
  await run("preview.set", { itemRef: "A-3" });
  for (const id of ["A", "B"]) state.itemStates.set(id, "MISSING");
  sent();
  await run("edit.undo");
  assert.equal(state.previewItem, null);
  assert.equal(sent().at(-1)!.payload["preview"], null);
  // Done again, it is in the show; the Preview stays as it is.
  await run("edit.redo");
  assert.deepEqual([order(state), state.previewItem], ["A B A-3 (C) D", null]);
});

test("only an added scene is removed, and not while it is on air, by any way out", async () => {
  const { state, run, sent } = board();
  await assert.rejects(run("rundown.remove", { itemId: "A" }), /skip it instead/);
  await run("rundown.add", { itemId: "A", beforeItemId: null });
  sent();
  // In the Preview as well as on the air: the Preview keeps it too.
  for (const preview of [null, "A-2"]) {
    state.viewItem = "A-2";
    state.previewItem = preview;
    for (const [command, payload] of OUT) {
      await assert.rejects(run(command, payload), code("E_FORBIDDEN_STATE"), `${command} with it on air`);
      assert.equal(order(state), "A B C D A-2");
      assert.equal(state.previewItem, preview);
    }
  }
  state.viewItem = state.previewItem = null;
  assert.deepEqual(sent(), [], "a refused change tells the engine nothing");
  await run("rundown.remove", { itemId: "A-2" });
  assert.equal(order(state), "A B C D");
  assert.deepEqual(sent(), [{ command: "rundown.items", payload: { added: [], graphics: [], media: [], scenes: [] } }]);
});

test("undo and redo step through the changes, each named; a new change ends the redo", async () => {
  const { state, run, sent } = board();
  await assert.rejects(run("edit.undo"), /nothing to undo/);
  await run("rundown.move", { itemId: "D", beforeItemId: "B" });
  await run("rundown.skip", { itemId: "C", skip: true });
  await run("rundown.add", { itemId: "B", beforeItemId: null });
  await run("rundown.move", { itemId: "B", beforeItemId: "B" }); // changes nothing: nothing to undo
  assert.equal(order(state), "A D B (C) B-2");
  assert.deepEqual(rundown(state).undo, { did: "add", itemId: "B-2", elementId: null, sceneId: null });
  assert.equal(rundown(state).redo, null);

  sent();
  assert.deepEqual(await run("edit.undo"), { did: "add", itemId: "B-2", elementId: null, sceneId: null });
  assert.deepEqual(sent(), [{ command: "rundown.items", payload: { added: [], graphics: [], media: [], scenes: [] } }], "the engine forgets it");
  assert.deepEqual(await run("edit.undo"), { did: "skip", itemId: "C", elementId: null, sceneId: null });
  assert.deepEqual(await run("edit.undo"), { did: "move", itemId: "D", elementId: null, sceneId: null });
  assert.equal(order(state), "A B C D");
  assert.equal(rundown(state).changed, false);
  assert.deepEqual(sent(), [], "nor hears of an order");

  assert.deepEqual(rundown(state).redo, { did: "move", itemId: "D", elementId: null, sceneId: null });
  for (let i = 0; i < 3; i++) await run("edit.redo");
  assert.equal(order(state), "A D B (C) B-2");
  assert.deepEqual(sent(), [{ command: "rundown.items", payload: { added: [{ id: "B-2", of: "B", sceneRef: "HOST" }], graphics: [], media: [], scenes: [] } }]);

  await run("rundown.restore");
  assert.equal(order(state), "A B C D");
  await run("edit.undo");
  assert.equal(order(state), "A D B (C) B-2", "the show put back as written is one step, taken back in one");
  await run("rundown.skip", { itemId: "A", skip: true });
  await assert.rejects(run("edit.redo"), /nothing to redo/);
});

test("an id that aired, or that an undo could bring back, is not given to another scene", async () => {
  const { state, run } = board();
  await run("rundown.add", { itemId: "A", beforeItemId: null });
  await run("rundown.remove", { itemId: "A-2" });
  assert.deepEqual(await run("rundown.add", { itemId: "A", beforeItemId: null }), { itemId: "A-3" });
  state.itemStates.set("B-2", "DONE");
  assert.deepEqual(await run("rundown.add", { itemId: "B", beforeItemId: null }), { itemId: "B-3" });
});

test("a change the engine refuses is put back, and undo passes over it", async () => {
  let outcome: DirectiveOutcome = { kind: "applied" };
  const { state, run } = board(show(), { awaitOutcome: async () => outcome });
  await run("rundown.move", { itemId: "D", beforeItemId: "A" });
  outcome = { kind: "refused", code: "E_BAD_PAYLOAD", reason: "test" };
  await assert.rejects(run("rundown.add", { itemId: "A", beforeItemId: null }), code("E_BAD_PAYLOAD"));
  assert.equal(order(state), "D A B C");
  outcome = { kind: "applied" };
  assert.deepEqual(rundown(state).undo, { did: "move", itemId: "D", elementId: null, sceneId: null });
  await run("edit.undo");
  assert.equal(order(state), "A B C D");
});

test("the order is kept for the show from one run to the next, and goes to the engine with the load", async () => {
  const path = join(mkdtempSync(join(tmpdir(), "nbe-rundown-")), "state.json");
  const first = board();
  const kept = new StatePersistence(first.state, path);
  await first.run("rundown.move", { itemId: "D", beforeItemId: "A" });
  await first.run("rundown.add", { itemId: "B", beforeItemId: null });
  await first.run("rundown.skip", { itemId: "C", skip: true });
  await kept.onCommitted("rundown.skip");

  const state = new ControlPlaneState();
  new StatePersistence(state, path).restore();
  assert.equal(state.pkg, null, "no show is loaded by it");
  state.loadPackage(show());
  assert.equal(order(state), "D A B (C) B-2");
  assert.deepEqual(state.addedItems(), [{ id: "B-2", of: "B", sceneRef: "HOST" }]);
  assert.equal(rundown(state).undo, null, "what was done in an earlier run is not undone step by step");
  // Another show is as it was written; this one is still as it was left.
  state.loadPackage({ ...show(), showId: "show-2" });
  assert.equal(order(state), "A B C D");
  state.loadPackage(show());
  assert.equal(order(state), "D A B (C) B-2");
});

test("a kept order is fitted to a show edited since: gone items go, new ones stand where they were written", () => {
  const plan: RundownPlan = {
    order: ["D", "A", "B", "C", "B-2", "C-2", "X-2"],
    skipped: ["B", "C"],
    added: [
      { id: "B-2", of: "B", sceneRef: "HOST" },
      { id: "C-2", of: "C", sceneRef: "FIELD" },
      { id: "X-2", of: "X", sceneRef: "GONE" },
    ],
    graphics: [
      { itemId: "B", templateId: "NAME", fields: { name: "Ana" }, seconds: null },
      { itemId: "C-2", templateId: "NAME", fields: { name: "Ben" }, seconds: 8 },
      { itemId: "D", templateId: "GONE", fields: { name: "Cy" }, seconds: null },
    ],
    media: [],
    found: [],
    scenes: [],
    patches: {},
    switches: { wipe: { shape: "circle", durationFrames: 30 } },
    routines: [{ id: "1", name: "Open", steps: [{ command: "view.cut", payload: { itemRef: "GONE" } }], when: null }],
  };
  // B is gone and its scene is not; N is new after C; Z is new and first.
  // Of the graphics, B's went with it and D's template is gone.
  const now = show([{ id: "Z", kind: "sceneRef", sceneRef: "OPEN" }, ITEMS[0]!, ITEMS[2]!, { id: "N", kind: "sceneRef", sceneRef: "SPARE" }, ITEMS[3]!]);
  assert.deepEqual(fitPlan(plan, now.items, now), {
    order: ["Z", "D", "A", "C", "N", "B-2", "C-2"],
    skipped: ["C"],
    added: [
      { id: "B-2", of: null, sceneRef: "HOST" },
      { id: "C-2", of: "C", sceneRef: "FIELD" },
    ],
    graphics: [{ itemId: "C-2", templateId: "NAME", fields: { name: "Ben" }, seconds: 8 }],
    media: [],
    found: [],
    scenes: [],
    patches: {},
    switches: { wipe: { shape: "circle", durationFrames: 30 } },
    // A step that names what is gone is refused when it goes, and says so.
    routines: plan.routines,
  });
  // The package has taken an added id for its own: the package's stands.
  const taken = show([...ITEMS, { id: "B-2", kind: "slate" }]);
  assert.deepEqual(fitPlan(plan, taken.items, taken).added.map((a) => a.id), ["C-2"]);
});

test("a producer puts the show in order too; a monitor does not", () => {
  for (const command of ["rundown.move", "rundown.skip", "rundown.add", "rundown.remove", "rundown.graphic", "rundown.restore", "transition.set", "scene.set", "edit.undo", "edit.redo"] as const) {
    for (const [role, may] of [["admin", true], ["operator", true], ["producer", true], ["monitor", false]] as const) {
      assert.equal(roleAllowed(role, command), may, `${role} ${command}`);
    }
  }
});

// SPEC §5.4.1, v0.4.46 row 31: a client reads the show again only for a key it
// draws from, so a change must be named by what it changed.
test("a change is named by the state's keys, never by the command", async () => {
  const { state, run } = board();
  const changedBy = async (command: string, payload: Record<string, unknown> = {}) => {
    const before = state.captureKeys();
    await run(command, payload);
    return state.keysChangedSince(before).sort();
  };
  assert.deepEqual(await changedBy("rundown.move", { itemId: "D", beforeItemId: "A" }), ["rundown"]);
  assert.deepEqual(await changedBy("rundown.skip", { itemId: "B", skip: true }), ["rundown"]);
  assert.deepEqual(await changedBy("rundown.skip", { itemId: "B", skip: true }), [], "skipped already: nothing changed");
  assert.deepEqual(await changedBy("show.length.set", { lengthFrames: 9000 }), ["rundown"], "the lane counts to it");
  assert.deepEqual(await changedBy("automation.hold", { hold: true }), ["automationHold"]);
  const staged = await changedBy("preview.set", { itemRef: "C" });
  for (const key of ["previewItem", "itemStates"]) assert.ok(staged.includes(key), `${key} in ${String(staged)}`);
  assert.ok(!staged.includes("rundown") && !staged.includes("viewItem"), String(staged));

  const before = state.captureKeys();
  state.loadPackage(show());
  assert.ok(state.keysChangedSince(before).includes("package"), "the same folder loaded again is another package");
});
