//! SPEC §16.11 `caption.cue`, §10.6 (v0.4.42 row 2; the operator's ruling 8
//! of 2026-12-08, "captions yes"): a caption cue is one or two lines of at
//! most 42 characters, on screen 0.5 to 15 s (4 s when not given). The
//! control plane checks it, refuses it unless the show runs and a take
//! records (the engine writes it beside the take, and would keep it nowhere
//! else), and forwards it as sent, with the duration filled in.

import { test } from "node:test";
import assert from "node:assert/strict";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { ControlPlaneState, type PackageInfo } from "./state.js";
import { MockRenderBridge } from "./render-bridge.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };

function makeDeps(): { deps: DispatchDeps; state: ControlPlaneState; bridge: MockRenderBridge } {
  const state = new ControlPlaneState();
  state.loadPackage({
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.3",
    qualityProfile: undefined,
    items: new Map(),
    sequences: new Set(["R"]),
    scenes: new Map(),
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
    transitionPresets: new Map(),
    fallbackAssetId: undefined,
  } as PackageInfo);
  const bridge = new MockRenderBridge();
  return { deps: { state, bridge, persistence: noPersist }, state, bridge };
}

async function run(d: DispatchDeps, payload: Record<string, unknown>, role = "operator") {
  return dispatch(d, buildRegistry(d), {
    connectionId: "c1",
    role: role as never,
    envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command: "caption.cue", payload },
  });
}

function recording(): ReturnType<typeof makeDeps> {
  const m = makeDeps();
  m.state.showState = "RUNNING";
  m.state.recordState = "recording";
  return m;
}

test("caption.cue while a take records goes to the engine as sent, its duration filled in", async () => {
  const { deps, bridge } = recording();
  await run(deps, { text: "Good evening\nfrom the newsroom", durationMs: 2500 });
  await run(deps, { text: "  Headlines at the top of the hour  " });
  const sent = bridge.drain().filter((d) => d.command === "caption.cue");
  assert.deepEqual(
    sent.map((d) => d.payload),
    [
      { text: "Good evening\nfrom the newsroom", durationMs: 2500 },
      { text: "  Headlines at the top of the hour  ", durationMs: 4000 },
    ],
  );
});

test("caption.cue is refused unless the show runs and a take records, and nothing is forwarded", async () => {
  const idle = makeDeps();
  await assert.rejects(() => run(idle.deps, { text: "hi" }), /E_FORBIDDEN_STATE.*|show is not running/);
  idle.state.showState = "RUNNING";
  await assert.rejects(() => run(idle.deps, { text: "hi" }), (e: Error) => {
    assert.match(String((e as { code?: string }).code ?? e.message), /E_FORBIDDEN_STATE/);
    assert.match(e.message, /no take is recording/);
    return true;
  });
  assert.equal(idle.bridge.drain().filter((d) => d.command === "caption.cue").length, 0);
});

test("caption.cue refuses text a caption cannot show, and durations out of 0.5-15 s", async () => {
  const { deps, bridge } = recording();
  const fortyTwo = "x".repeat(42);
  const bad: Array<[Record<string, unknown>, RegExp]> = [
    [{ text: "" }, /line is empty/],
    [{ text: "   " }, /line is empty/],
    [{ text: "one\ntwo\nthree" }, /one or two lines/],
    [{ text: "one\n\ntwo" }, /one or two lines/],
    [{ text: "a\n" }, /line is empty/],
    [{ text: `${fortyTwo}y` }, /at most 42 characters/],
    [{ text: `ok\n${fortyTwo}y` }, /at most 42 characters/],
    [{ text: "tab\there" }, /control character/],
    [{ text: "cr\r\nlf" }, /control character/],
    [{ text: "bell\u0007" }, /control character/],
    [{ text: "c1\u0085" }, /control character/],
    [{ text: "ok", durationMs: 499 }, /durationMs|500/],
    [{ text: "ok", durationMs: 15_001 }, /durationMs|15000/],
    [{ text: "ok", durationMs: 1000.5 }, /durationMs|integer/],
    [{ text: "ok", extra: 1 }, /extra|Unrecognized/],
    [{}, /text|Required/],
  ];
  for (const [payload, why] of bad) {
    await assert.rejects(() => run(deps, payload), (e: Error) => {
      assert.match(e.message, why, `${JSON.stringify(payload)}: ${e.message}`);
      return true;
    });
  }
  // The edges are accepted: two lines of exactly 42, emoji counted as one
  // character each, padding trimmed for the count, 0.5 s and 15 s.
  const emoji = "\u{1F4FA}".repeat(42);
  for (const ok of [
    { text: `${fortyTwo}\n${fortyTwo}` },
    { text: emoji },
    { text: `  ${fortyTwo}  ` },
    { text: "ok", durationMs: 500 },
    { text: "ok", durationMs: 15_000 },
  ]) {
    await run(deps, ok);
  }
  assert.equal(bridge.drain().filter((d) => d.command === "caption.cue").length, 5);
});

test("caption.cue is for the operator, producer and admin; a monitor is refused", async () => {
  const { deps } = recording();
  for (const role of ["operator", "producer", "admin"]) await run(deps, { text: "ok" }, role);
  await assert.rejects(() => run(deps, { text: "ok" }, "monitor"), /E_AUTH|role/);
});
