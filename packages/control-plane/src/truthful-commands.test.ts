//! SPEC v0.4.40 rows 2 and 3: commands answer what this build did.
//!
//! - A take resolves its preset's kind when the payload names none. A zod
//!   default of "cut" on `view.take` made every preset-only take a cut.
//! - wipe, sting, move and DVE are not drawn: a take through one resolves as
//!   the cut it airs as, and its result says so.
//! - `plugin.reload` is refused: there is no plugin runtime.
//! - `ticker.refreshRss` answers `refreshed: false`: no feed is fetched.
//!
//! Through the same dispatch pipeline every command uses (no binary needed).

import { test } from "node:test";
import assert from "node:assert/strict";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { ControlPlaneState, type PackageInfo } from "./state.js";
import { MockRenderBridge } from "./render-bridge.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };

function makeDeps(): { deps: DispatchDeps; bridge: MockRenderBridge } {
  const state = new ControlPlaneState();
  const pkg: PackageInfo = {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: undefined,
    items: new Map([["A", { id: "A", kind: "sceneRef", sceneRef: "S" }]]),
    sequences: new Set(["R"]),
    scenes: new Map(),
    elements: new Map(),
    overlays: new Set(),
    templates: new Set(),
    breakingTemplates: new Set(),
    tickerExists: true,
    clockElements: new Set(),
    plugins: new Set(["fx"]),
    automationRules: new Set(),
    automation: [],
    bindings: new Map(),
    assets: new Map(),
    transitionPresets: new Map<string, Record<string, unknown>>([
      ["P_MIX", { kind: "mix", durationFrames: 12 }],
      ["P_WIPE", { kind: "wipe", durationFrames: 20 }],
      ["P_PLAIN", { durationFrames: 9 }],
    ]),
    fallbackAssetId: undefined,
  };
  state.loadPackage(pkg);
  const bridge = new MockRenderBridge();
  return { deps: { state, bridge, persistence: noPersist }, bridge };
}

async function run(d: DispatchDeps, command: string, payload: Record<string, unknown>, role = "operator") {
  return dispatch(d, buildRegistry(d), {
    connectionId: "c1",
    role: role as never,
    envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
  });
}

/** Take item A with `payload`; the take's result data and the directive payload the engine got. */
async function take(payload: Record<string, unknown>) {
  const { deps, bridge } = makeDeps();
  await run(deps, "preview.set", { itemRef: "A" });
  bridge.drain();
  const res = await run(deps, "view.take", payload);
  const sent = bridge.drain().filter((d) => d.command === "view.take");
  assert.equal(sent.length, 1, "one take directive");
  return { data: res.data as Record<string, unknown>, directive: sent[0]!.payload as Record<string, unknown> };
}

test("a preset-only take airs the preset's kind and length, not a cut", async () => {
  const { data, directive } = await take({ preset: "P_MIX" });
  assert.equal(directive.transition, "mix");
  assert.equal(directive.durationFrames, 12);
  assert.equal(data.transition, undefined, "a built kind carries no note");
});

test("the payload's transition still wins over the preset's kind", async () => {
  const { directive } = await take({ preset: "P_MIX", transition: "cut" });
  assert.equal(directive.transition, "cut");
});

test("a take naming neither a transition nor a preset kind is a cut", async () => {
  for (const payload of [{}, { preset: "P_PLAIN" }]) {
    const { data, directive } = await take(payload);
    assert.equal(directive.transition, "cut", JSON.stringify(payload));
    assert.equal(data.transition, undefined, JSON.stringify(payload));
  }
});

test("an unbuilt transition resolves as the cut it airs as, and the result says so", async () => {
  for (const kind of ["wipe", "sting", "move", "dve"]) {
    const { data, directive } = await take({ transition: kind, durationFrames: 30 });
    assert.equal(directive.transition, "cut", kind);
    assert.equal(directive.durationFrames, undefined, `${kind}: a cut carries no transition length`);
    const note = data.transition as Record<string, unknown> | undefined;
    assert.equal(note?.requested, kind);
    assert.equal(note?.aired, "cut");
    assert.match(String(note?.reason), /not built yet \(SPEC §7\.9\)/);
  }
});

test("an unbuilt preset kind resolves the same way", async () => {
  const { data, directive } = await take({ preset: "P_WIPE" });
  assert.equal(directive.transition, "cut");
  assert.equal((data.transition as Record<string, unknown>).requested, "wipe");
});

test("a mix is drawn, so it is neither downgraded nor noted", async () => {
  const { data, directive } = await take({ transition: "mix", durationFrames: 15 });
  assert.equal(directive.transition, "mix");
  assert.equal(directive.durationFrames, 15);
  assert.equal(data.transition, undefined);
});

test("plugin.reload is refused as unbuilt for a declared plugin, and sends nothing", async () => {
  const { deps, bridge } = makeDeps();
  bridge.drain();
  await assert.rejects(run(deps, "plugin.reload", { pluginId: "fx" }, "admin"), (e: unknown) => {
    const err = e as { code?: string; message?: string };
    return err.code === "E_UNSUPPORTED_FEATURE" && /SPEC §14/.test(String(err.message));
  });
  await assert.rejects(run(deps, "plugin.reload", { pluginId: "nope" }, "admin"), (e: unknown) => {
    return (e as { code?: string }).code === "E_NOT_FOUND";
  });
  assert.deepEqual(bridge.drain(), []);
});

test("ticker.refreshRss answers that nothing was fetched", async () => {
  const { deps } = makeDeps();
  const res = await run(deps, "ticker.refreshRss", {});
  const data = res.data as Record<string, unknown>;
  assert.equal(data.refreshed, false);
  assert.match(String(data.reason), /no RSS feed is fetched/);
});
