//! SPEC v0.4.46 row 34: a graphic that comes in with a scene, and one that
//! goes by itself.
//!
//! A graphic given to an item is part of the running order: kept for the show,
//! copied and removed with its item, taken back by `edit.undo`. The render node
//! draws it as one of the item's own pictures; its half is
//! `crates/nbe-engine/tests/scene_graphics.rs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { MockRenderBridge } from "./render-bridge.js";
import { StatePersistence } from "./persistence.js";
import { GRAPHICS_MAX } from "./rundown.js";
import { ControlPlaneState, type PackageInfo, type PackageItem } from "./state.js";

const ITEMS: PackageItem[] = [
  { id: "A", kind: "sceneRef", sceneRef: "OPEN" },
  { id: "B", kind: "sceneRef", sceneRef: "HOST" },
];

function show(templates = ["NAME", "BANNER"]): PackageInfo {
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: undefined,
    items: new Map(ITEMS.map((i) => [i.id, i])),
    sequences: new Set(["R"]),
    scenes: new Map(["OPEN", "HOST"].map((id) => [id, { elements: [] }])),
    elements: new Map(),
    overlays: new Set(),
    templates: new Set(templates),
    breakingTemplates: new Set(["BANNER"]),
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

function board() {
  const state = new ControlPlaneState();
  state.loadPackage(show());
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: { onDirty: () => {}, flushNow: () => {} } };
  const run = async (command: string, payload: Record<string, unknown> = {}, role = "operator") =>
    (
      await dispatch(deps, buildRegistry(deps), {
        connectionId: "c1",
        role: role as never,
        envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
      })
    ).data as Record<string, unknown>;
  const sent = () => bridge.drain().map((d) => ({ command: d.command, payload: d.payload }));
  return { state, run, sent };
}
const code = (want: string) => (e: unknown) => (e as { code?: string }).code === want;
type Item = { id: string; graphics: Array<{ templateId: string; fields: unknown; seconds: number | null }> };
const given = (s: ControlPlaneState) =>
  Object.fromEntries((s.showStateView().rundown as { items: Item[] }).items.filter((i) => i.graphics.length > 0).map((i) => [i.id, i.graphics]));

const ANA = { templateId: "NAME", fields: { name: "Ana" } };
const BEN = { templateId: "NAME", fields: { name: "Ben" } };

test("a graphic is given to a scene, changed and taken off, each one step back", async () => {
  const { state, run, sent } = board();
  await run("rundown.graphic", { itemId: "B", ...ANA });
  assert.deepEqual(given(state), { B: [{ ...ANA, seconds: null }] });
  assert.deepEqual(sent(), [{ command: "rundown.items", payload: { added: [], graphics: [{ itemId: "B", ...ANA, seconds: null }], media: [], scenes: [] } }]);

  // The same template again is the same graphic with other words.
  await run("rundown.graphic", { itemId: "B", ...BEN, seconds: 8 });
  assert.deepEqual(given(state), { B: [{ ...BEN, seconds: 8 }] });
  await run("rundown.graphic", { itemId: "B", templateId: "BANNER", fields: { headline: "News" } });
  assert.equal(given(state).B!.length, 2, "another template stands beside it");

  await run("rundown.graphic", { itemId: "B", templateId: "NAME", fields: null });
  assert.deepEqual(given(state).B!.map((g) => g.templateId), ["BANNER"]);
  const names = async (command: string) => [(await run(command)).did, given(state).B?.map((g) => [g.templateId, Object.values(g.fields as object)[0]]) ?? []];
  assert.deepEqual(await names("edit.undo"), ["graphicOff", [["NAME", "Ben"], ["BANNER", "News"]]]);
  assert.deepEqual(await names("edit.undo"), ["graphic", [["NAME", "Ben"]]]);
  assert.deepEqual(await names("edit.undo"), ["graphic", [["NAME", "Ana"]]]);
  assert.deepEqual(await names("edit.undo"), ["graphic", []]);
  assert.deepEqual(await names("edit.redo"), ["graphic", [["NAME", "Ana"]]]);
  sent();
  await run("rundown.graphic", { itemId: "B", ...ANA });
  assert.deepEqual(sent(), [], "the same words again change nothing");
});

test("what the show does not have is refused, changing nothing", async () => {
  const { state, run, sent } = board();
  await assert.rejects(run("rundown.graphic", { itemId: "NOPE", ...ANA }), code("E_NOT_FOUND"));
  await assert.rejects(run("rundown.graphic", { itemId: "B", templateId: "NOPE", fields: {} }), code("E_NOT_FOUND"));
  await assert.rejects(run("rundown.graphic", { itemId: "B", templateId: "NAME", fields: null }), code("E_NOT_FOUND"), "it has none to take off");
  await assert.rejects(run("rundown.add", { sceneId: "HOST", beforeItemId: null, graphic: { templateId: "NOPE", fields: {} } }), code("E_NOT_FOUND"));
  await assert.rejects(run("rundown.graphic", { itemId: "B", templateId: "NAME", fields: { name: "x".repeat(4_000) } }), code("E_BAD_PAYLOAD"));
  assert.deepEqual([given(state), sent(), [...state.pkg!.items.keys()]], [{}, [], ["A", "B"]]);
});

test("a scene is added with its graphic in one step, and a copy has what it was made from", async () => {
  const { state, run, sent } = board();
  const news = { templateId: "BANNER", fields: { headline: "News" } };
  assert.deepEqual(await run("rundown.add", { sceneId: "HOST", beforeItemId: "B", graphic: news }), { itemId: "B-2" });
  assert.deepEqual([...state.pkg!.items.keys()], ["A", "B-2", "B"]);
  assert.deepEqual(given(state), { "B-2": [{ ...news, seconds: null }] });
  assert.equal(sent().length, 1, "one directive carries both");

  await run("rundown.add", { itemId: "B-2", beforeItemId: null });
  assert.deepEqual(Object.keys(given(state)), ["B-2", "B-3"]);
  await run("rundown.remove", { itemId: "B-2" });
  assert.deepEqual(Object.keys(given(state)), ["B-3"], "it goes with its scene");
  await run("edit.undo");
  assert.deepEqual(Object.keys(given(state)), ["B-2", "B-3"], "and comes back with it");
  await run("edit.undo");
  await run("edit.undo");
  assert.deepEqual([[...state.pkg!.items.keys()], given(state)], [["A", "B"], {}]);
});

test("the show's graphics are kept with its order, go with the load, and are in a resync", async () => {
  const path = join(mkdtempSync(join(tmpdir(), "nbe-graphics-")), "state.json");
  const first = board();
  const kept = new StatePersistence(first.state, path);
  await first.run("rundown.graphic", { itemId: "B", ...ANA, seconds: 8 });
  await kept.onCommitted("rundown.graphic");
  const state = new ControlPlaneState();
  new StatePersistence(state, path).restore();
  state.loadPackage(show());
  assert.deepEqual(state.sceneGraphics(), [{ itemId: "B", ...ANA, seconds: 8 }]);
  assert.deepEqual(state.resyncSnapshot().sceneGraphics, [{ itemId: "B", ...ANA, seconds: 8 }]);
  // The template has left the package.
  state.loadPackage(show(["BANNER"]));
  assert.deepEqual(state.sceneGraphics(), []);
});

test("a producer readies a scene and does not touch the picture on the air", async () => {
  const { state, run, sent } = board();
  await run("view.cut", { itemRef: "A" });
  await run("rundown.graphic", { itemId: "B", ...ANA }, "producer");
  sent();
  await assert.rejects(run("rundown.graphic", { itemId: "A", ...ANA }, "producer"), code("E_AUTH"));
  await run("rundown.graphic", { itemId: "A", ...ANA });
  sent();
  await assert.rejects(run("rundown.graphic", { itemId: "A", templateId: "NAME", fields: null }, "producer"), code("E_AUTH"));
  await assert.rejects(run("edit.undo", {}, "producer"), code("E_AUTH"), "nor by taking the operator's back");
  await assert.rejects(run("rundown.restore", {}, "producer"), code("E_AUTH"), "nor with the whole order");
  assert.deepEqual([Object.keys(given(state)), sent()], [["A", "B"], []]);
  await run("edit.undo");
  await run("edit.undo", {}, "producer");
  assert.deepEqual(given(state), {}, "B's was the producer's to take back");
});

test("nor the one a transition is still taking off it", async () => {
  const { state, run } = board();
  const mine = (itemId: string) => run("rundown.graphic", { itemId, ...ANA }, "producer");
  await run("view.cut", { itemRef: "A" });
  await run("preview.set", { itemRef: "B" });
  // Held half way by the hand: both are seen, for as long as it is held.
  await run("view.tbar", { position: 0.5 });
  assert.deepEqual(state.itemsOnAir(Date.now() + 3_600_000), ["B", "A"]);
  await assert.rejects(mine("A"), code("E_AUTH"));
  await run("view.tbar", { position: 1 });
  await assert.rejects(mine("A"), code("E_AUTH"), "the render node may not have drawn the end yet");
  assert.deepEqual(state.itemsOnAir(Date.now() + 1_001), ["B"]);

  // A timed one, for its length: 90 frames at 30 a second.
  await run("preview.set", { itemRef: "A" });
  await run("view.take", { transition: "mix", durationFrames: 90 });
  await assert.rejects(mine("B"), code("E_AUTH"));
  assert.deepEqual([state.itemsOnAir(Date.now() + 3_500), state.itemsOnAir(Date.now() + 4_001)], [["A", "B"], ["A"]]);
  // A take that comes in on that one: whatever it came in over may be seen
  // still, to the end of both.
  await run("rundown.add", { itemId: "A", beforeItemId: null });
  await run("preview.set", { itemRef: "A-2" });
  await run("view.take", { transition: "mix", durationFrames: 30 });
  await assert.rejects(mine("B"), code("E_AUTH"));
  assert.deepEqual([2_500, 3_500, 4_001].map((ms) => state.itemsOnAir(Date.now() + ms)), [["A-2", "A", "B"], ["A-2", "A", "B"], ["A-2"]]);
});

test("nothing a command brings can leave the render node a resync it cannot read", async () => {
  const { run } = board();
  const deep = JSON.parse("[".repeat(5_000) + "]".repeat(5_000));
  const half = "Ana \ud83d";
  for (const [command, payload] of [
    ["graphic.show", { templateId: "NAME", fields: { name: deep } }],
    ["graphic.show", { templateId: "NAME", fields: { name: ["Ana", { [half]: 1 }] } }],
    ["graphic.show", { ...ANA, elementId: half }],
    ["graphic.show", { ...ANA, z: 1e300 }],
    ["graphic.update", { elementId: "x", fields: { name: deep } }],
    ["rundown.graphic", { itemId: "A", templateId: "NAME", fields: { name: half } }],
    ["breaking.show", { headline: half }],
  ] as const) {
    await assert.rejects(run(command, payload), code("E_BAD_PAYLOAD"), command);
  }
  await run("graphic.show", { templateId: "NAME", fields: { name: "Ana \u{1f600}", more: { list: [1, "two", { three: true }] } }, z: 5 });
});

test("a scene's graphics are as many as the render node keeps ready", async () => {
  const { state, run } = board();
  const plan = state.rundownPlan()!;
  state.setRundownPlan({ ...plan, graphics: Array.from({ length: GRAPHICS_MAX }, (_, n) => ({ itemId: "A", templateId: `T${n}`, fields: {}, seconds: null })) });
  await assert.rejects(run("rundown.graphic", { itemId: "B", ...ANA }), code("E_FORBIDDEN_STATE"));
  await assert.rejects(run("rundown.add", { itemId: "A", beforeItemId: null }), code("E_FORBIDDEN_STATE"), "a copy brings its graphics");
  await run("rundown.add", { itemId: "B", beforeItemId: null });
});

// -- a graphic over every scene, for so many seconds --------------------------

test("a graphic shown for some seconds is let go of when they are up, and says what it says", async () => {
  const { state, run, sent } = board();
  const view = () => {
    const v = state.showStateView() as { graphics: unknown; breakingVisible: boolean; breakingFields: unknown };
    return [v.graphics, v.breakingVisible, v.breakingFields];
  };
  const t0 = Date.now();
  await run("graphic.show", { ...ANA, seconds: 8 });
  await run("graphic.show", { templateId: "BANNER", elementId: "stays", fields: { headline: "Held" } });
  await run("breaking.show", { headline: "News", subhead: "More", seconds: 20 });
  assert.deepEqual(sent().map((d) => d.payload.seconds), [8, undefined, 20], "the render node times it");
  const ana = { elementId: "NAME-graphic", ...ANA };
  const held = { elementId: "stays", templateId: "BANNER", fields: { headline: "Held" } };
  assert.deepEqual(view(), [[ana, held], true, { headline: "News", subhead: "More" }]);

  assert.deepEqual(state.expireGraphics(t0 + 7_900), []);
  assert.deepEqual(state.expireGraphics(t0 + 9_000), ["graphics"]);
  assert.deepEqual(view(), [[held], true, { headline: "News", subhead: "More" }]);
  assert.deepEqual(state.expireGraphics(t0 + 21_000), ["breakingVisible", "breakingFields"]);
  assert.deepEqual(view(), [[held], false, null]);
  assert.deepEqual(state.expireGraphics(t0 + 1e9), [], "one with no time stays");
});

test("a resync carries what is up over every scene, with the time it has left; a load leaves nothing up", async () => {
  const { state, run } = board();
  const t0 = Date.now();
  await run("graphic.show", { ...ANA, z: 7, seconds: 10 });
  await run("breaking.show", { headline: "News" });
  const { graphics, breaking } = state.resyncSnapshot(t0 + 4_000) as { graphics: Array<Record<string, unknown>>; breaking: unknown };
  const { seconds, ...rest } = graphics[0]!;
  assert.deepEqual([graphics.length, rest, breaking], [1, { elementId: "NAME-graphic", ...ANA, z: 7 }, { headline: "News" }]);
  assert.ok(Math.abs((seconds as number) - 6) < 0.5, `about six seconds left, not ${String(seconds)}`);
  await run("breaking.hide");
  assert.equal(state.resyncSnapshot().breaking, null);

  await run("breaking.show", { headline: "News" });
  state.loadPackage(show());
  assert.deepEqual([state.graphics.size, state.breakingVisible, state.breakingFields], [0, false, null]);
});
