//! Prompt 11 — the automation engine runtime (SPEC §13, AC-25).
//!
//! Rule 7 throughout: every rule arrives the way production gets it — a
//! manifest, `show.load` over the WebSocket, `nbe-preflight` — and every
//! firing runs through the server's one command path and is asserted on the
//! AUDIT LOG, the artifact AC-25 #4 names. Nothing here calls the evaluator's
//! matching internals and asserts a return value.

import { test, beforeEach, afterEach } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { WebSocket } from "ws";

import { AuditLog, type AuditRecord } from "./audit.js";
import { createControlPlaneServer, type ControlPlaneServer } from "./server.js";
import { ControlPlaneState, type PackageInfo } from "./state.js";
import { AutomationEvaluator, type ActionRequest, type AutomationAudit, type ParsedRule } from "./automation.js";
import { NO_PREFLIGHT } from "./test-preflight.js";
import { tempDir } from "./test-tmp.js";

process.env.NBE_PREFLIGHT_TIMEOUT_MS ??= "5000";

const ADMIN = "admin-token";
const OPERATOR = "operator-token";
const RENDER = "render-token";

let server: ControlPlaneServer;
let state: ControlPlaneState;
let auditPath: string;
/**
 * The evaluator's clock, frozen unless a test moves it: the limiter keys on
 * a frame index read from this clock, and two triggers a millisecond apart
 * can otherwise straddle a 33 ms boundary.
 */
let clockMs = 0;
const FRAME_MS = 1000 / 30;
/**
 * Move the frozen clock into the NEXT frame — to its middle, not its edge.
 * `clockMs += FRAME_MS` drifted: 1000/30 is not exact, so the tenth step
 * floored into the ninth step's frame index (333.33…/33.33… → 9), and the
 * limiter read two frames as one. A frame's middle is half a frame from
 * either edge, far outside any rounding.
 */
const nextFrame = (): void => {
  clockMs = (Math.floor(clockMs / FRAME_MS) + 1.5) * FRAME_MS;
};

beforeEach(async () => {
  clockMs = 0;
  state = new ControlPlaneState();
  auditPath = join(tempDir("nbe-auto-audit-"), "audit.jsonl");
  server = await createControlPlaneServer({
    // These tests are of other things than delivery: commands run with no
    // render node connected, as before SPEC v0.4.44 row 2.
    acceptCommandsWithoutRenderNode: true,
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [OPERATOR]: "operator", [RENDER]: "render" } },
    audit: new AuditLog(auditPath),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    showStopGraceMs: 150,
    warn: () => {},
    automationClock: () => clockMs,
  });
});

afterEach(async () => {
  if (server) await server.close();
});

// ---------------------------------------------------------------------------
// Harness
// ---------------------------------------------------------------------------

export function automationPackage(automation: unknown[], extra: Record<string, unknown> = {}): string {
  const dir = tempDir("nbe-auto-pkg-");
  mkdirSync(join(dir, "media"), { recursive: true });
  writeFileSync(join(dir, "media", "fallback.png"), "png");
  writeFileSync(join(dir, "media", "a.png"), "png");
  writeFileSync(
    join(dir, "manifest.json"),
    JSON.stringify({
      manifestVersion: "0.4",
      network: { id: "nbe", name: "Test" },
      show: {
        id: "show-auto",
        title: "Automation",
        video: { width: 1920, height: 1080, frameRate: 30, colorSpace: "rec709" },
        audio: { sampleRate: 48000, loudnessTargetLufs: -16, truePeakDbtp: -1.5 },
        fallbackAssetId: "fallback",
      },
      qualityProfile: "consumer",
      assets: [
        { id: "fallback", kind: "image", source: "media/fallback.png" },
        { id: "a_img", kind: "image", source: "media/a.png" },
      ],
      scenes: [{ id: "SCN", elements: [{ id: "main", kind: "clip", z: 1, assetId: "a_img" }] }],
      rundown: {
        id: "R",
        items: [
          { id: "A1", kind: "sceneRef", sceneRef: "SCN" },
          { id: "A2", kind: "sceneRef", sceneRef: "SCN" },
          { id: "A3", kind: "sceneRef", sceneRef: "SCN" },
          // Timed: a take puts it PLAYING, and the engine's `end` makes it DONE.
          { id: "AT", kind: "sceneRef", sceneRef: "SCN", durationFrames: 60 },
          // WU4: an autoFollow item and the item after it; and an autoFollow
          // item that is the last in the rundown.
          { id: "AF", kind: "sceneRef", sceneRef: "SCN", durationFrames: 60, autoFollow: true },
          { id: "AN", kind: "sceneRef", sceneRef: "SCN" },
          { id: "AZ", kind: "sceneRef", sceneRef: "SCN", durationFrames: 60, autoFollow: true },
        ],
      },
      control: {
        bindings: [
          { id: "take-key", action: "view.take", trigger: { kind: "hotkey", key: "F1" } },
          { id: "cmp-1", action: "view.take", trigger: { kind: "companionKey", page: 1, bank: 1, key: "1/1" } },
        ],
      },
      automation,
      ...extra,
    }),
  );
  return dir;
}

export function conn(role: string, token: string): WebSocket {
  return new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, {
    headers: { authorization: `Bearer ${token}`, "x-nbe-role": role },
  });
}

function connect(ws: WebSocket): Promise<void> {
  return new Promise((resolve, reject) => {
    ws.once("open", () => resolve());
    ws.once("error", reject);
  });
}

function send(ws: WebSocket, command: string, payload: Record<string, unknown> = {}, extra: Record<string, unknown> = {}): Promise<Record<string, unknown>> {
  const id = randomUUID();
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      ws.off("message", onMsg);
      reject(new Error(`no response to "${command}" within 15000 ms`));
    }, 15_000);
    const onMsg = (buf: Buffer) => {
      const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
      if (msg.requestId === id) {
        clearTimeout(timer);
        ws.off("message", onMsg);
        resolve(msg);
      }
    };
    ws.on("message", onMsg);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload, ...extra }));
  });
}

function audit(): AuditRecord[] {
  if (!existsSync(auditPath)) return [];
  return readFileSync(auditPath, "utf8")
    .split("\n")
    .filter((l) => l.length > 0)
    .map((l) => JSON.parse(l) as AuditRecord);
}

function automationRows(): AuditRecord[] {
  return audit().filter((r) => r.kind === "automation");
}


/** Load a package over the wire and start the show; returns the admin socket. */
async function loadAndStart(automation: unknown[], start = true): Promise<WebSocket> {
  const ws = conn("admin", ADMIN);
  await connect(ws);
  const load = await send(ws, "show.load", { packagePath: automationPackage(automation) });
  assert.equal(load.status, "ok", `show.load must succeed: ${JSON.stringify(load)}`);
  if (start) {
    // show.start waits for a connected engine to have the load (#262): under
    // load its ack can come after the start, which is then refused (LOADING).
    if (server.wsBridge.renderNodeCount() > 0) assert.ok(await server.awaitApplied(Number(load.stateVersion), 5000), "the engine applied the load");
    const s = await send(ws, "show.start", {});
    assert.equal(s.status, "ok", `show.start must succeed: ${JSON.stringify(s)}`);
  }
  await server.automation.settled();
  return ws;
}

const markerRule = (id: string, trigger: Record<string, unknown>, extra: Record<string, unknown> = {}) => ({
  id,
  trigger,
  action: { command: "marker.add", payload: { name: `by-${id}` } },
  ...extra,
});

// ---------------------------------------------------------------------------
// WU1 — the audit kind, the one command path, enabled/disable, refusal
// ---------------------------------------------------------------------------

test("the audit kind union carries automation (WU1: the type accepted no automation writes)", () => {
  // Exhaustive over the union: adding a kind without handling it here, or
  // removing "automation", fails to compile (`never`) — the pin the draft
  // asked for, since nothing else enumerates the kinds.
  const label = (k: AuditRecord["kind"]): string => {
    switch (k) {
      case "command":
      case "auth":
      case "preflight":
      case "automation":
        return k;
      default: {
        const unreachable: never = k;
        return unreachable;
      }
    }
  };
  assert.deepEqual(
    (["command", "auth", "preflight", "automation"] as const).map(label),
    ["command", "auth", "preflight", "automation"],
  );
  const log = new AuditLog(join(tempDir("nbe-auto-kind-"), "a.jsonl"));
  const rec = log.record({ kind: "automation", actor: "automation:r", event: "automation.action", outcome: "ok" });
  assert.equal(rec.kind, "automation");
  assert.equal(rec.actor, "automation:r");
});

test("a rule fires through the real command path and its action is audited as automation", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([
    markerRule("on-air", { kind: "stateChange", params: { field: "showState", to: "RUNNING" } }),
  ]);
  const rows = automationRows().filter((r) => r.event === "automation.action");
  assert.equal(rows.length, 1, `one action row: ${JSON.stringify(automationRows())}`);
  const row = rows[0]!;
  assert.equal(row.outcome, "ok");
  assert.equal(row.command, "marker.add");
  assert.equal(row.actor, "automation:on-air");
  assert.equal(row.role, "operator", "an automation action faces an operator's preconditions (§13.1)");
  assert.equal(row.detail?.["ruleId"], "on-air");
  assert.deepEqual(row.detail?.["trigger"], { kind: "stateChange", field: "showState", from: "LOADED", to: "RUNNING" });
  assert.equal(typeof row.detail?.["latencyMs"], "number");
  // WU7: the span's three instants, in order — observed, queued, dispatched.
  const [observedAt, queuedAt, dispatchedAt] = ["observedAt", "queuedAt", "dispatchedAt"].map((k) => row.detail?.[k]);
  assert.ok(
    typeof observedAt === "number" && typeof queuedAt === "number" && typeof dispatchedAt === "number",
    `the row carries the span's instants: ${JSON.stringify(row.detail)}`,
  );
  assert.ok(observedAt <= queuedAt && queuedAt <= dispatchedAt, "observed ≤ queued ≤ dispatched");
  assert.ok((row.stateVersionAfter ?? 0) > (row.stateVersionBefore ?? 0), "the action bumped the version once");
  assert.ok(state.markers.some((m) => m.name === "by-on-air"), "the action's effect is real state");
  ws.close();
});

test("a rule disabled in the manifest never fires; automation.enable re-arms it", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([
    markerRule("pv", { kind: "stateChange", params: { field: "previewItem" } }, { enabled: false }),
  ]);
  assert.equal(state.automationRules.get("pv"), false, "the manifest's enabled:false is honoured at load");
  assert.equal((await send(ws, "preview.set", { itemRef: "A1" })).status, "ok");
  await server.automation.settled();
  assert.equal(automationRows().length, 0, "a disabled rule is not an attempt: nothing fires, nothing is audited");

  assert.equal((await send(ws, "automation.enable", { ruleId: "pv" })).status, "ok");
  assert.equal((await send(ws, "preview.set", { itemRef: "A2" })).status, "ok");
  await server.automation.settled();
  const rows = automationRows().filter((r) => r.event === "automation.action" && r.outcome === "ok");
  assert.equal(rows.length, 1, "re-armed, it fires on the next change");
  assert.deepEqual(rows[0]!.detail?.["trigger"], { kind: "stateChange", field: "previewItem", from: "A1", to: "A2" });
  ws.close();
});

test("an action refused by a precondition is refused exactly as an operator's, and audited as refused", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([
    {
      id: "stopper",
      trigger: { kind: "stateChange", params: { field: "previewItem", to: "A1" } },
      action: { command: "item.stop", payload: { itemId: "A1" } },
    },
  ]);
  // The operator's own attempt, for comparison.
  const human = await send(ws, "item.stop", { itemId: "A1" });
  assert.equal(human.status, "error");
  const humanCode = (human.error as { code: string }).code;

  assert.equal((await send(ws, "preview.set", { itemRef: "A1" })).status, "ok");
  await server.automation.settled();
  const row = automationRows().find((r) => r.event === "automation.action");
  assert.ok(row, "the refused attempt is in the audit log");
  assert.equal(row.outcome, "rejected");
  assert.equal(row.errorCode, humanCode, "the same refusal a human gets");
  assert.equal(row.actor, "automation:stopper");
  ws.close();
});

test("a rule that cannot be evaluated refuses the load, by name — never accepted and inert", { skip: NO_PREFLIGHT }, async () => {
  const ws = conn("admin", ADMIN);
  await connect(ws);
  const r = await send(ws, "show.load", {
    packagePath: automationPackage([
      markerRule("rss", { kind: "rssKeyword", params: { keyword: "breaking" } }),
    ]),
  });
  assert.equal(r.status, "error");
  const err = r.error as { code: string; message: string };
  assert.equal(err.code, "E_PREFLIGHT_FAILED");
  assert.match(err.message, /automation rule `rss`/);
  assert.match(err.message, /rssKeyword/);
  assert.equal(state.pkg, null, "nothing was loaded");
  ws.close();
});

// ---------------------------------------------------------------------------
// The params contract: one verdict per fixture, shared with the Rust reading
// (crates/nbe-core/tests/automation_rules.rs reads the same file).
// ---------------------------------------------------------------------------

test("every fixture rule gets its verdict from the control plane's reading, the same as preflight's", async () => {
  const { parseRule } = await import("./automation.js");
  const fixture = JSON.parse(
    readFileSync(new URL("../../../crates/nbe-core/tests/fixtures/automation_rules.json", import.meta.url), "utf8"),
  ) as {
    refs: { items: string[]; scenes: string[]; bindings: Record<string, string | null> };
    cases: Array<{ valid: boolean; trigger: Record<string, unknown>; conditions?: Record<string, unknown>[]; reason?: string }>;
  };
  const ctx = {
    items: new Set(fixture.refs.items),
    scenes: new Set(fixture.refs.scenes),
    bindings: new Map(Object.entries(fixture.refs.bindings).map(([k, v]) => [k, v ?? undefined])),
  };
  assert.ok(fixture.cases.length >= 30, `the fixture must exercise every kind; has ${fixture.cases.length}`);
  const wrong: string[] = [];
  fixture.cases.forEach((c, i) => {
    const id = `case${i}`;
    const verdict = parseRule(
      {
        id,
        trigger: c.trigger as never,
        ...(c.conditions ? { conditions: c.conditions } : {}),
        action: { command: "marker.add", payload: { name: "m" } },
      },
      ctx,
    );
    const valid = typeof verdict !== "string";
    if (valid !== c.valid) wrong.push(`${id} ${JSON.stringify(c.trigger)}: expected valid=${c.valid}, got ${JSON.stringify(verdict)}`);
    else if (!valid) {
      assert.ok((verdict as string).startsWith(`automation rule \`${id}\`: `), `a refusal names the rule: ${verdict}`);
      if (c.reason !== undefined && !(verdict as string).includes(c.reason)) {
        wrong.push(`${id}: the refusal must say ${JSON.stringify(c.reason)}; got ${JSON.stringify(verdict)}`);
      }
    }
  });
  assert.deepEqual(wrong, [], "verdicts that disagree with the fixture");
});

// ---------------------------------------------------------------------------
// SPEC §13.2's field domains (v0.4.8 row 9): a `from` or `to` its field can
// never take refuses the load, by name. Per field: no field borrows another's
// vocabulary. `nbe_core::automation` holds the same lists in the same words.
//
// Where `held` fires (v0.4.8 row 11): the transition tests live in
// `belief.test.ts`, on a real server and the command path, with automation's
// own audit rows as the witness. There, live→held fires `from: "live"` and
// `to: "held"` once, a `to: "idle"` rule stays silent on a hold, and a
// correction fires nothing (D4). Placed there by the user's ruling of
// 2026-10-18 (PR #56, finding 5); this suite tests what a rule may name.
// ---------------------------------------------------------------------------

const stateChangeRule = (params: Record<string, unknown>) => ({
  id: "sc",
  trigger: { kind: "stateChange" as const, params },
  action: { command: "marker.add", payload: { name: "m" } },
});

test("the domains are per field: held reads for streamState and is refused for recordState", async () => {
  const { parseRule } = await import("./automation.js");
  const ctx = { items: new Set<string>(), scenes: new Set<string>(), bindings: new Map<string, string | undefined>() };
  assert.notEqual(typeof parseRule(stateChangeRule({ field: "streamState", to: "held" }), ctx), "string", "held is a streamState value");
  assert.equal(
    parseRule(stateChangeRule({ field: "recordState", to: "held" }), ctx),
    'automation rule `sc`: stateChange trigger `to` "held" is outside recordState\'s domain (idle, recording)',
  );
});

test("every field takes its whole domain and refuses a value outside it, misspellings included", async () => {
  const { parseRule, STATE_FIELDS } = await import("./automation.js");
  const ctx = { items: new Set(["A1"]), scenes: new Set(["S1"]), bindings: new Map<string, string | undefined>() };
  const fields: Array<[string, unknown[], unknown[]]> = [
    ["showState", ["UNLOADED", "LOADED", "RUNNING", "STOPPED"], ["Running", "PAUSED", null]],
    ["viewItem", ["A1", null], ["S1", "A9", 1]],
    ["previewItem", ["A1", "S1", null], ["S9", true]],
    ["streamState", ["idle", "live", "held"], ["reconnecting", "recording", "Live"]],
    ["recordState", ["idle", "recording"], ["held", "live", "recordng"]],
    ["automationHold", [true, false], ["true", 1]],
    ["fallbackActive", [true, false], ["false", 0]],
    ["itemState", ["READY", "ARMED", "LIVE", "PLAYING", "DONE", "MISSING", "ERROR"], ["PLAYNG", "live", "held"]],
  ];
  assert.deepEqual(
    fields.map(([f]) => f),
    [...STATE_FIELDS],
    "every field is covered",
  );
  for (const [field, inside, outside] of fields) {
    const params = (key: string, v: unknown) => ({ field, [key]: v, ...(field === "itemState" ? { itemRef: "A1" } : {}) });
    for (const key of ["from", "to"]) {
      for (const v of inside) {
        const r = parseRule(stateChangeRule(params(key, v)), ctx);
        assert.notEqual(typeof r, "string", `${field} ${key} ${JSON.stringify(v)} must read: ${String(r)}`);
      }
      for (const v of outside) {
        const r = parseRule(stateChangeRule(params(key, v)), ctx);
        assert.equal(typeof r, "string", `${field} ${key} ${JSON.stringify(v)} must be refused`);
        assert.ok(
          (r as string).includes(`\`${key}\` ${JSON.stringify(v)} is outside ${field}'s domain (`),
          `${field} ${key} ${JSON.stringify(v)}: ${String(r)}`,
        );
      }
    }
  }
});

test("a previewItem rule naming a scene loads, and does not fire: scene.arm is refused unbuilt", { skip: NO_PREFLIGHT }, async () => {
  // Both readers at load: preflight's (the package's scene ids) and the
  // control plane's own (package.ts passes them too). `scene.arm` into an
  // empty preview wrote the scene id to previewItem (state.ts, armScene)
  // while the engine's preview did not change; it is refused in this build
  // (v0.4.44 row 1), so nothing changes and the rule does not fire.
  const ws = await loadAndStart([markerRule("armed", { kind: "stateChange", params: { field: "previewItem", to: "SCN" } })]);
  const res = await send(ws, "scene.arm", { sceneId: "SCN" });
  assert.equal(res.status, "error");
  assert.equal((res.error as { code?: string } | undefined)?.code, "E_UNSUPPORTED_FEATURE");
  await server.automation.settled();
  const rows = automationRows().filter((r) => r.event === "automation.action");
  assert.equal(rows.length, 0, "the rule did not fire");
  ws.close();
});

test("an action payload preflight cannot judge refuses the load at the control plane's own read", { skip: NO_PREFLIGHT }, async () => {
  // Preflight checks an action's command name and required KEYS, as it does
  // for a control binding; the payload's full §16 validation is the control
  // plane's (the command schemas live here). `itemRef: 5` has the key and the
  // wrong type: preflight passes it, the control plane's read refuses it —
  // this layer, and only this layer.
  const ws = conn("admin", ADMIN);
  await connect(ws);
  const r = await send(ws, "show.load", {
    packagePath: automationPackage([
      // A hotkey trigger: a cut cannot cause one, so the rule is no cycle
      // (WU5's check, §13.4) and preflight passes it to this layer.
      { id: "badcut", trigger: { kind: "hotkey", params: { bindingId: "take-key" } }, action: { command: "view.cut", payload: { itemRef: 5 } } },
    ]),
  });
  assert.equal(r.status, "error");
  const err = r.error as { code: string; message: string };
  assert.equal(err.code, "E_PREFLIGHT_FAILED");
  assert.match(err.message, /^automationRule: automation rule `badcut`: action payload is not a valid view\.cut payload/);
  assert.equal(state.pkg, null);
  ws.close();
});

test("an automation action faces an operator's role check, not an admin's", { skip: NO_PREFLIGHT }, async () => {
  // plugin.reload is admin-only (§16.0). A rule acts as operator (§13.1), so
  // its plugin.reload is refused E_AUTH — where an admin would have reached
  // the handler and been told E_NOT_FOUND.
  const ws = await loadAndStart([
    {
      id: "reloader",
      trigger: { kind: "stateChange", params: { field: "previewItem", to: "A1" } },
      action: { command: "plugin.reload", payload: { pluginId: "nope" } },
    },
  ]);
  const admin = await send(ws, "plugin.reload", { pluginId: "nope" });
  assert.notEqual((admin.error as { code: string }).code, "E_AUTH", "an admin gets past the role check");
  assert.equal((await send(ws, "preview.set", { itemRef: "A1" })).status, "ok");
  await server.automation.settled();
  const row = automationRows().find((r) => r.event === "automation.action");
  assert.ok(row);
  assert.equal(row.outcome, "rejected");
  assert.equal(row.errorCode, "E_AUTH", "the rule is refused as an operator is");
  ws.close();
});

// ---------------------------------------------------------------------------
// WU2 — the once-per-frame limiter, hold, and the pending queue (B5)
// ---------------------------------------------------------------------------

test("a rule that would fire twice in one frame fires once; the second is audited rate-limited", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([markerRule("pv", { kind: "stateChange", params: { field: "previewItem" } })]);
  // Two changes in the same frame (the clock is not moved between them).
  assert.equal((await send(ws, "preview.set", { itemRef: "A1" })).status, "ok");
  assert.equal((await send(ws, "preview.set", { itemRef: "A2" })).status, "ok");
  await server.automation.settled();
  let rows = automationRows();
  assert.equal(rows.filter((r) => r.event === "automation.action").length, 1, "fired once in the frame");
  const limited = rows.filter((r) => r.event === "automation.rateLimited");
  assert.equal(limited.length, 1, `the second is audited as rate-limited: ${JSON.stringify(rows)}`);
  assert.equal(limited[0]!.actor, "automation:pv");
  assert.equal(limited[0]!.outcome, "rejected");

  // The next frame, it fires again: a limit per frame, not a latch.
  nextFrame();
  assert.equal((await send(ws, "preview.set", { itemRef: "A3" })).status, "ok");
  await server.automation.settled();
  rows = automationRows();
  assert.equal(rows.filter((r) => r.event === "automation.action").length, 2, "a new frame fires again");
  ws.close();
});

test("a held engine fires nothing — each suppression audited — and release resumes", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([markerRule("pv", { kind: "stateChange", params: { field: "previewItem" } })]);
  assert.equal((await send(ws, "automation.hold", { hold: true })).status, "ok");
  nextFrame();
  assert.equal((await send(ws, "preview.set", { itemRef: "A1" })).status, "ok");
  await server.automation.settled();
  let rows = automationRows();
  assert.equal(rows.filter((r) => r.event === "automation.action").length, 0, "held: nothing dispatched");
  const suppressed = rows.filter((r) => r.event === "automation.suppressedByHold");
  assert.equal(suppressed.length, 1, "the held trigger is audited");
  assert.equal(suppressed[0]!.actor, "automation:pv");

  assert.equal((await send(ws, "automation.hold", { hold: false })).status, "ok");
  nextFrame();
  assert.equal((await send(ws, "preview.set", { itemRef: "A2" })).status, "ok");
  await server.automation.settled();
  rows = automationRows();
  assert.equal(rows.filter((r) => r.event === "automation.action").length, 1, "released: it fires");
  ws.close();
});

test("a hold cancels every pending action before it dispatches (B5, AC-25 #2)", { skip: NO_PREFLIGHT }, async () => {
  // One trigger fires three rules, queued in manifest order: the first
  // engages the hold, so the other two are PENDING — fired, not yet
  // dispatched — when the hold lands. They must be cancelled, not run.
  const ws = await loadAndStart([
    {
      id: "holder",
      trigger: { kind: "stateChange", params: { field: "previewItem", to: "A1" } },
      action: { command: "automation.hold", payload: { hold: true } },
    },
    markerRule("b", { kind: "stateChange", params: { field: "previewItem", to: "A1" } }),
    markerRule("c", { kind: "stateChange", params: { field: "previewItem", to: "A1" } }),
  ]);
  assert.equal((await send(ws, "preview.set", { itemRef: "A1" })).status, "ok");
  await server.automation.settled();
  const rows = automationRows();
  const actions = rows.filter((r) => r.event === "automation.action");
  assert.deepEqual(actions.map((r) => r.actor), ["automation:holder"], "only the hold itself dispatched");
  const cancelled = rows.filter((r) => r.event === "automation.cancelledByHold");
  assert.deepEqual(cancelled.map((r) => r.actor), ["automation:b", "automation:c"], "both pending actions cancelled, audited");
  // WU7: AC-25 #2's number — hold accepted → pending cancelled — on each row.
  for (const r of cancelled) {
    const { heldAt, cancelledAt, latencyMs } = r.detail as Record<string, unknown>;
    assert.ok(
      typeof heldAt === "number" && typeof cancelledAt === "number" && latencyMs === cancelledAt - heldAt,
      `the cancellation carries its latency: ${JSON.stringify(r.detail)}`,
    );
  }
  assert.equal(state.markers.length, 0, "no cancelled action reached state");
  assert.equal(state.automationHold, true);
  ws.close();
});

test("a snapshot.recall that restores a held snapshot cancels pending actions too (§13.5: hold is a state)", { skip: NO_PREFLIGHT }, async () => {
  // The hold is engaged by whichever accepted command sets `automationHold`.
  // Recalling a snapshot saved while held sets it with no `automation.hold` —
  // the path WU2 found missed (e985e40). The recall is the first of three
  // actions one trigger queues; the other two are pending when it lands.
  // The trigger is A2 going on air: a recall changes `previewItem`, so a
  // `previewItem` trigger would make the recaller a cycle of one, which
  // preflight refuses since WU5 (§13.4) — a recall is not a take.
  const trig = { kind: "mediaStart", params: { itemRef: "A2" } };
  const ws = await loadAndStart([
    { id: "recaller", trigger: trig, action: { command: "snapshot.recall", payload: { name: "held" } } },
    markerRule("b", trig),
    markerRule("c", trig),
  ]);
  assert.equal((await send(ws, "automation.hold", { hold: true })).status, "ok");
  assert.equal((await send(ws, "snapshot.save", { name: "held" })).status, "ok");
  assert.equal((await send(ws, "automation.hold", { hold: false })).status, "ok");
  nextFrame();
  assert.equal((await send(ws, "view.cut", { itemRef: "A2" })).status, "ok");
  await server.automation.settled();
  const rows = automationRows();
  assert.deepEqual(
    rows.filter((r) => r.event === "automation.action").map((r) => r.actor),
    ["automation:recaller"],
    "only the recall dispatched",
  );
  assert.deepEqual(
    rows.filter((r) => r.event === "automation.cancelledByHold").map((r) => r.actor),
    ["automation:b", "automation:c"],
    "the hold the recall restored cancelled both pending actions, audited",
  );
  assert.equal(state.markers.length, 0, "no cancelled action reached state");
  assert.equal(state.automationHold, true, "the recall restored the hold");
  ws.close();
});

// ---------------------------------------------------------------------------
// WU3 — the trigger adapters, each through its real source
// ---------------------------------------------------------------------------

/** A render-role session, for the engine frames that are trigger sources. */
async function renderSession(): Promise<WebSocket> {
  const r = conn("render", RENDER);
  await connect(r);
  return r;
}

function engineTelemetry(extra: Record<string, unknown>): string {
  return JSON.stringify({
    v: "0.3",
    kind: "engineTelemetry",
    ts: Date.now(),
    masterClockFrame: 10,
    droppedFramesTotal: 0,
    renderGpuTimeMs: 1,
    decodeSessions: 0,
    vramUsedMib: 0,
    textureCacheUsedMib: 0,
    streamBufferMs: -1,
    recordSpaceMib: 0,
    masterClockDriftMs: 0,
    fallbackActive: false,
    degradationRung: 0,
    ...extra,
  });
}

/** Wait for the server to have processed everything sent on `ws` so far. */
async function flushed(ws: WebSocket): Promise<void> {
  await send(ws, "system.status", {}); // answered after every earlier frame on this socket
  await server.automation.settled();
}

function firedTriggers(): unknown[] {
  return automationRows()
    .filter((r) => r.event === "automation.action" && r.outcome === "ok")
    .map((r) => r.detail?.["trigger"]);
}

test("mediaStart fires when a take puts its item on air (B3: control-plane-side)", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([markerRule("start-a2", { kind: "mediaStart", params: { itemRef: "A2" } })]);
  assert.equal((await send(ws, "view.cut", { itemRef: "A1" })).status, "ok");
  nextFrame();
  assert.equal((await send(ws, "preview.set", { itemRef: "A2" })).status, "ok");
  assert.equal((await send(ws, "view.take", {})).status, "ok");
  await server.automation.settled();
  assert.deepEqual(firedTriggers(), [{ kind: "mediaStart", itemRef: "A2" }], "only A2's start, once");
  ws.close();
});

test("mediaEnd fires on the engine's end of a PLAYING item — and not for a stopped one", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([markerRule("end-at", { kind: "mediaEnd", params: { itemRef: "AT" } })]);
  const render = await renderSession();
  const end = JSON.stringify({ v: "0.3", kind: "itemEvent", itemRef: "AT", event: "end" });

  // Stopped, then the engine's late end: PLAYING -> READY -> (end dropped).
  assert.equal((await send(ws, "view.cut", { itemRef: "AT" })).status, "ok");
  assert.equal(state.itemStates.get("AT"), "PLAYING");
  assert.equal((await send(ws, "item.stop", { itemId: "AT" })).status, "ok");
  render.send(end);
  await flushed(render);
  assert.deepEqual(firedTriggers(), [], "a stop is not a completion (§13.4.1's item.stop row)");

  // Taken again, and completed: PLAYING -> DONE is mediaEnd.
  nextFrame();
  assert.equal((await send(ws, "view.cut", { itemRef: "AT" })).status, "ok");
  render.send(end);
  await flushed(render);
  assert.equal(state.itemStates.get("AT"), "DONE");
  assert.deepEqual(firedTriggers(), [{ kind: "mediaEnd", itemRef: "AT" }]);
  render.close();
  ws.close();
});

test("timer fires atMs of show clock after show.start", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([markerRule("t50", { kind: "timer", params: { atMs: 50 } })], false);
  await new Promise((r) => setTimeout(r, 120));
  assert.deepEqual(firedTriggers(), [], "the show clock has not started: no timer");
  assert.equal((await send(ws, "show.start", {})).status, "ok");
  const deadline = Date.now() + 3000;
  while (firedTriggers().length === 0 && Date.now() < deadline) {
    await new Promise((r) => setTimeout(r, 20));
    await server.automation.settled();
  }
  assert.deepEqual(firedTriggers(), [{ kind: "timer", ruleId: "t50" }]);
  ws.close();
});

test("timeOfDay fires when the local wall clock reaches `at`", { skip: NO_PREFLIGHT }, async () => {
  const at = new Date(Date.now() + 2000);
  const hhmmss = [at.getHours(), at.getMinutes(), at.getSeconds()].map((n) => String(n).padStart(2, "0")).join(":");
  const ws = await loadAndStart([markerRule("tod", { kind: "timeOfDay", params: { at: hhmmss } })]);
  const deadline = Date.now() + 5000;
  while (firedTriggers().length === 0 && Date.now() < deadline) {
    await new Promise((r) => setTimeout(r, 50));
    await server.automation.settled();
  }
  assert.deepEqual(firedTriggers(), [{ kind: "timeOfDay", ruleId: "tod" }], `at ${hhmmss}`);
  ws.close();
});

/** This instant's local h:m:s, resolved through `setHours`, is this instant. */
function roundTripsThroughSetHours(instant: Date): boolean {
  const back = new Date(instant);
  back.setHours(instant.getHours(), instant.getMinutes(), instant.getSeconds(), 0);
  return back.getTime() === instant.getTime();
}

/**
 * R24: a timer can fire while the wall clock still reads before its instant
 * (61 and 65 of 2000 `setTimeout`s fired 1 ms early on the reference machine).
 * The re-arm read the wall clock at fire time, found the same instant still
 * ahead, and fired the rule again a millisecond later. Here the evaluator's
 * wall clock is steered, read by read: 40 ms short of the instant when the
 * rule is armed, 1 ms short when the timer fires, and from then on running in
 * real time from the instant, as a wall clock would. Under the frozen clock this suite's
 * server runs on, the second fire lands in another frame and runs its action
 * again; under a live clock it lands in the same frame and the frame limiter
 * audits it as rate-limited. Either is a second fire of a once-a-day rule.
 */
for (const clockKind of ["frozen", "live"] as const) {
  test(`timeOfDay fires once when its timer fires a millisecond before the wall instant (R24, ${clockKind} clock)`, async () => {
    const instant = new Date();
    instant.setSeconds(instant.getSeconds() + 5, 0);
    // The rule names a local h:m:s, which the evaluator resolves through
    // `setHours`. In DST's repeated hour, the second pass's h:m:s resolves to
    // the first pass, behind the arming read, so the rule arms for tomorrow and
    // fires 0 times (R24's test note). Step to an instant that round-trips.
    while (!roundTripsThroughSetHours(instant)) instant.setTime(instant.getTime() + 3_600_000);
    // Each re-arm reads the wall clock once: arming, the first fire, then on.
    let reads = 0;
    let firstFireAt = 0;
    const wallNow = (): Date => {
      reads += 1;
      if (reads === 1) return new Date(instant.getTime() - 40);
      if (reads === 2) {
        firstFireAt = performance.now();
        return new Date(instant.getTime() - 1);
      }
      return new Date(instant.getTime() + (performance.now() - firstFireAt));
    };
    const executed: ActionRequest[] = [];
    const audits: AutomationAudit[] = [];
    const evaluator = new AutomationEvaluator({
      state: new ControlPlaneState(),
      execute: async (req) => {
        executed.push(req);
        return { ok: true, stateVersion: 1 };
      },
      audit: (rec) => audits.push(rec),
      clock: clockKind === "frozen" ? () => 0 : () => performance.now(),
      wallNow,
    });
    const rule: ParsedRule = {
      id: "tod",
      trigger: { kind: "timeOfDay", at: { h: instant.getHours(), m: instant.getMinutes(), s: instant.getSeconds() } },
      conditions: [],
      action: { command: "marker.add", payload: {} },
      enabled: true,
    };
    evaluator.load({ automation: [rule], houseRate: 30 } as unknown as PackageInfo);
    // Armed for 40 ms; when the timer fires, the wall clock still reads 1 ms short.
    await new Promise((r) => setTimeout(r, 200));
    await evaluator.settled();
    evaluator.close();
    assert.equal(executed.length, 1, `one action for one instant; got ${executed.length}`);
    assert.deepEqual(
      audits.filter((a) => a.event === "automation.rateLimited"),
      [],
      "no second fire for the frame limiter to catch",
    );
  });
}

test("hotkey fires when its binding fires, whatever the carried command's outcome", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([markerRule("hk", { kind: "hotkey", params: { bindingId: "take-key" } })]);
  // The binding's own command is refused (no preview armed) — the key was
  // still pressed.
  const r = await send(ws, "view.take", {}, { intentSource: "keyboard/desk:take-key" });
  assert.equal(r.status, "error");
  await server.automation.settled();
  assert.deepEqual(firedTriggers(), [{ kind: "hotkey", bindingId: "take-key" }]);
  // Another binding does not fire this rule.
  nextFrame();
  await send(ws, "view.take", {}, { intentSource: "companion/xl:cmp-1" });
  await server.automation.settled();
  assert.equal(firedTriggers().length, 1);
  ws.close();
});

test("streamHealth fires on a change TO its transport state; the first observation is a baseline", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([
    markerRule("sh-live", { kind: "streamHealth", params: { state: "live" } }),
    markerRule("sh-redial", { kind: "streamHealth", params: { state: "reconnecting" } }),
  ]);
  const render = await renderSession();
  for (const [token, expect] of [
    ["live", []], // baseline: the control plane has observed nothing before
    ["live", []], // no change
    ["reconnecting", [{ kind: "streamHealth", state: "reconnecting", from: "live" }]], // the redial
    ["live", [{ kind: "streamHealth", state: "live", from: "reconnecting" }]],
    ["none", []], // a stub, never a state
  ] as const) {
    const before = firedTriggers().length;
    nextFrame();
    render.send(engineTelemetry({ streamTransportState: token }));
    await flushed(render);
    assert.deepEqual(firedTriggers().slice(before), expect, `after ${token}`);
  }
  render.close();
  ws.close();
});

test("audioLevel fires on the engine's matching crossing (v0.4.7) and not on another", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([
    markerRule("hot-mic", { kind: "audioLevel", params: { bus: "mic", thresholdDbfs: -12 } }),
  ]);
  const render = await renderSession();
  const crossing = (threshold: number, direction: string) =>
    JSON.stringify({ v: "0.3", kind: "audioLevelCrossing", ts: 1768000000000.5, bus: "mic", thresholdDbfs: threshold, direction, levelDbfs: -3, masterFrame: 900 });
  render.send(crossing(-12, "falling")); // the other direction
  render.send(crossing(-20, "rising")); // another threshold
  render.send(crossing(-12, "rising"));
  await flushed(render);
  assert.deepEqual(firedTriggers(), [
    { kind: "audioLevel", bus: "mic", thresholdDbfs: -12, direction: "rising", levelDbfs: -3, masterFrame: 900, ts: 1768000000000.5 },
  ]);
  render.close();
  ws.close();
});

// ---------------------------------------------------------------------------
// WU4 — autoFollow: advance on media end, through the same queue, held by hold
// ---------------------------------------------------------------------------

const END = (itemRef: string) => JSON.stringify({ v: "0.3", kind: "itemEvent", itemRef, event: "end" });

function followRows(): AuditRecord[] {
  return automationRows().filter((r) => (r.event ?? "").startsWith("autoFollow."));
}

test("autoFollow advances to the next rundown item when its item completes", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([]);
  const render = await renderSession();
  assert.equal((await send(ws, "view.cut", { itemRef: "AF" })).status, "ok");
  render.send(END("AF"));
  await flushed(render);
  assert.equal(state.viewItem, "AN", "the next item is on air");
  const rows = followRows();
  assert.equal(rows.length, 1, JSON.stringify(rows));
  assert.equal(rows[0]!.event, "autoFollow.advance");
  assert.equal(rows[0]!.outcome, "ok");
  assert.equal(rows[0]!.actor, "autoFollow:AF");
  assert.equal(rows[0]!.command, "view.cut");
  render.close();
  ws.close();
});

test("autoFollow does not advance for an item without it, or for a stopped item", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([]);
  const render = await renderSession();
  // AT carries no autoFollow: it completes, and the View stays on it.
  assert.equal((await send(ws, "view.cut", { itemRef: "AT" })).status, "ok");
  render.send(END("AT"));
  await flushed(render);
  assert.equal(state.viewItem, "AT");
  // AF stopped, then the engine's late end: no completion, no advance.
  assert.equal((await send(ws, "view.cut", { itemRef: "AF" })).status, "ok");
  assert.equal((await send(ws, "item.stop", { itemId: "AF" })).status, "ok");
  render.send(END("AF"));
  await flushed(render);
  assert.equal(state.viewItem, "AF");
  assert.deepEqual(followRows(), [], "no advance, nothing audited");
  render.close();
  ws.close();
});

test("a hold suppresses autoFollow (§13.5 #2), audited", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([]);
  const render = await renderSession();
  assert.equal((await send(ws, "view.cut", { itemRef: "AF" })).status, "ok");
  assert.equal((await send(ws, "automation.hold", { hold: true })).status, "ok");
  render.send(END("AF"));
  await flushed(render);
  assert.equal(state.viewItem, "AF", "held: the View does not advance");
  const rows = followRows();
  assert.deepEqual(rows.map((r) => r.event), ["autoFollow.suppressedByHold"]);
  assert.equal(rows[0]!.actor, "autoFollow:AF");
  render.close();
  ws.close();
});

test("a pending autoFollow is cancelled by a hold that lands before it dispatches (B5)", { skip: NO_PREFLIGHT }, async () => {
  // A rule on AF's end engages the hold; it is queued ahead of the advance,
  // so the advance is PENDING when the hold lands.
  const ws = await loadAndStart([
    {
      id: "holder",
      trigger: { kind: "mediaEnd", params: { itemRef: "AF" } },
      action: { command: "automation.hold", payload: { hold: true } },
    },
  ]);
  const render = await renderSession();
  assert.equal((await send(ws, "view.cut", { itemRef: "AF" })).status, "ok");
  render.send(END("AF"));
  await flushed(render);
  assert.equal(state.viewItem, "AF", "the advance never dispatched");
  const cancelled = automationRows().filter((r) => r.event === "automation.cancelledByHold");
  assert.deepEqual(cancelled.map((r) => r.actor), ["autoFollow:AF"]);
  render.close();
  ws.close();
});

// ~~"autoFollow on the last rundown item goes nowhere, and says so"~~ — WU4's
// first landing audited `autoFollow.endOfRundown`. The user's word
// (2026-09-27): a completion with no next item is a no-op that audits
// nothing, because nothing was attempted (§2c).
test("autoFollow on the last rundown item is a no-op that audits nothing", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([]);
  const render = await renderSession();
  assert.equal((await send(ws, "view.cut", { itemRef: "AZ" })).status, "ok");
  render.send(END("AZ"));
  await flushed(render);
  assert.equal(state.viewItem, "AZ");
  assert.equal(state.itemStates.get("AZ"), "DONE", "the item did complete");
  assert.deepEqual(automationRows(), [], "nothing attempted, nothing audited");
  render.close();
  ws.close();
});

test("autoFollow advances once per completion, never twice, and the limiter counts it", { skip: NO_PREFLIGHT }, async () => {
  const ws = await loadAndStart([]);
  const render = await renderSession();
  // A duplicate end for one completion: one advance.
  assert.equal((await send(ws, "view.cut", { itemRef: "AF" })).status, "ok");
  render.send(END("AF"));
  render.send(END("AF"));
  await flushed(render);
  assert.equal(followRows().filter((r) => r.event === "autoFollow.advance").length, 1, "one advance per completion");
  // Taken and completed again in the SAME frame (the clock is frozen): the
  // once-per-frame limiter counts autoFollow like a rule's action.
  assert.equal((await send(ws, "view.cut", { itemRef: "AF" })).status, "ok");
  render.send(END("AF"));
  await flushed(render);
  const rows = automationRows();
  assert.equal(rows.filter((r) => r.event === "autoFollow.advance").length, 1, "no second advance in the frame");
  const limited = rows.filter((r) => r.event === "automation.rateLimited");
  assert.deepEqual(limited.map((r) => r.actor), ["autoFollow:AF"], "the second is audited as rate-limited");
  assert.equal(state.viewItem, "AF", "the limited advance never ran");
  // The next frame, it advances again.
  nextFrame();
  assert.equal((await send(ws, "view.cut", { itemRef: "AF" })).status, "ok");
  render.send(END("AF"));
  await flushed(render);
  assert.equal(automationRows().filter((r) => r.event === "autoFollow.advance").length, 2);
  assert.equal(state.viewItem, "AN");
  render.close();
  ws.close();
});

// ---------------------------------------------------------------------------
// WU5 — self-triggers: the runtime's suppression, and §13.4.1 row by row
// ---------------------------------------------------------------------------

/** §13.4.1 as data — the same file preflight's cycle check reads. */
const EFFECTS = JSON.parse(
  readFileSync(new URL("../../../crates/nbe-core/src/automation_effects.json", import.meta.url), "utf8"),
) as { commands: Record<string, { stateChange?: string[]; mediaStart?: boolean; deferred?: string[]; item?: string }> };

test("a rule's action carries its chain into the triggers it raises in the same dispatch", { skip: NO_PREFLIGHT }, async () => {
  // r1's action changes previewItem, which r2 listens for. r2's firing names
  // r1 in its chain — the fact the runtime's self-trigger suppression reads.
  const ws = await loadAndStart([
    {
      id: "r1",
      trigger: { kind: "stateChange", params: { field: "showState", to: "RUNNING" } },
      action: { command: "preview.set", payload: { itemRef: "A1" } },
    },
    markerRule("r2", { kind: "stateChange", params: { field: "previewItem" } }),
  ]);
  const rows = automationRows().filter((r) => r.event === "automation.action");
  assert.deepEqual(
    rows.map((r) => [r.actor, r.detail?.["chain"]]),
    [
      ["automation:r1", []],
      ["automation:r2", ["r1"]],
    ],
  );
  ws.close();
});

test("the runtime suppresses a rule its own action re-triggered (§13.4), audited", { skip: NO_PREFLIGHT }, async () => {
  // No manifest preflight admits can do this through the command path: the
  // static check refuses every cycle §13.4.1's data shows, and the data
  // over-approximates. The suppression exists for an edge the data lacks, so
  // it is reached here the way such an edge would reach it — an event raised
  // with the rule in its chain, through the evaluator's one entry — and
  // asserted on the audit log.
  const ws = await loadAndStart([markerRule("self", { kind: "stateChange", params: { field: "previewItem" } })]);
  const before = automationRows().length;
  const event = { kind: "stateChange", field: "previewItem", from: null, to: "A1" } as const;
  nextFrame();
  server.automation.fire(event, { chain: ["self"] });
  await server.automation.settled();
  let rows = automationRows().slice(before);
  assert.deepEqual(
    rows.map((r) => [r.event, r.actor, r.detail?.["chain"]]),
    [["automation.suppressedSelfTrigger", "automation:self", ["self"]]],
  );
  assert.equal(state.markers.length, 0, "nothing dispatched");
  // Another rule's chain is not this rule's: it fires.
  nextFrame();
  server.automation.fire(event, { chain: ["other"] });
  await server.automation.settled();
  rows = automationRows().slice(before);
  assert.deepEqual(
    rows.map((r) => r.event),
    ["automation.suppressedSelfTrigger", "automation.action"],
  );
  ws.close();
});

test("§13.4.1, row by row: every command raises only the same-dispatch triggers its row names", { skip: NO_PREFLIGHT }, async () => {
  // Watchers on every field a stateChange rule can name, and on mediaStart.
  // Each command runs from a fresh admin session (§10.7's limiter is per
  // connection), a frame apart, and the watchers it raises — fired, held or
  // limited, all audited — must be cells its §13.4.1 row names. A trigger
  // raised and NOT named is a missing edge: the cycle check's unsafe side.
  const FIELDS = ["showState", "viewItem", "previewItem", "streamState", "recordState", "automationHold", "fallbackActive"];
  const ITEMS = ["A1", "A2", "AT"];
  const pkg = automationPackage([
    ...FIELDS.map((f) => markerRule(`w-${f}`, { kind: "stateChange", params: { field: f } })),
    ...ITEMS.map((i) => markerRule(`w-itemState-${i}`, { kind: "stateChange", params: { field: "itemState", itemRef: i } })),
    markerRule("w-mediaStart", { kind: "mediaStart" }),
    markerRule("idle", { kind: "hotkey", params: { bindingId: "take-key" } }), // for automation.enable/disable to name
  ], {
    // Templates, so the graphics, breaking and ticker rows have commands that
    // can be accepted (a ticker is declared by a ticker template, package.ts).
    templates: [
      { id: "TPL", kind: "generic" },
      { id: "BRK", kind: "breakingBanner" },
      { id: "TCK", kind: "ticker" },
    ],
  });
  const render = await renderSession();
  // An engine acks the load before show.start is accepted (state.engineNotLoaded).
  render.on("message", (buf: Buffer) => {
    const m = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (m["kind"] === "directive" && m["command"] === "show.load") {
      render.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: m["stateVersion"] }));
    }
  });
  const cmd = async (command: string, payload: Record<string, unknown>): Promise<Record<string, unknown>> => {
    nextFrame();
    const c = conn("admin", ADMIN);
    await connect(c);
    const r = await send(c, command, payload);
    c.close();
    await server.automation.settled();
    return r;
  };
  const setup = async (command: string, payload: Record<string, unknown> = {}): Promise<void> => {
    const r = await cmd(command, payload);
    assert.equal(r.status, "ok", `setup ${command}: ${JSON.stringify(r)}`);
  };
  const WATCHED = new Set(["automation.action", "automation.suppressedByHold", "automation.rateLimited", "automation.suppressedSelfTrigger"]);
  const raised = (from: number): Set<string> => {
    const out = new Set<string>();
    for (const r of automationRows().slice(from)) {
      const trig = r.detail?.["trigger"] as { kind: string; field?: string } | undefined;
      if (!WATCHED.has(r.event ?? "") || !r.actor?.startsWith("automation:w-") || !trig) continue;
      out.add(trig.kind === "stateChange" ? `stateChange:${trig.field}` : trig.kind);
    }
    return out;
  };
  const declared = (command: string): Set<string> => {
    const e = EFFECTS.commands[command];
    assert.ok(e, `${command} has a §13.4.1 row`);
    return new Set([...(e.stateChange ?? []).map((f) => `stateChange:${f}`), ...(e.mediaStart ? ["mediaStart"] : [])]);
  };
  const seen = new Map<string, Set<string>>();
  const accepted = new Map<string, boolean>();
  const unnamed: string[] = [];
  const probe = async (command: string, payload: Record<string, unknown> = {}): Promise<void> => {
    const from = automationRows().length;
    const r = await cmd(command, payload);
    accepted.set(command, (accepted.get(command) ?? false) || r.status === "ok");
    const got = raised(from);
    const want = declared(command);
    for (const k of got) if (!want.has(k)) unnamed.push(`${command} ${JSON.stringify(payload)} raised ${k}`);
    const u = seen.get(command) ?? new Set<string>();
    for (const k of got) u.add(k);
    seen.set(command, u);
  };

  await probe("show.load", { packagePath: pkg });
  assert.ok(await server.awaitApplied(state.packageLoadStateVersion ?? -1, 2000), "the engine applied the load");
  await probe("show.preflight", {});
  await probe("show.start", {});
  await probe("preview.set", { itemRef: "A1" });
  // v0.4.46 row 4: running the Preview's clip changes no field a rule names.
  await probe("preview.play", { playing: true });
  await setup("view.fallback");
  await setup("preview.set", { itemRef: "A2" });
  await probe("view.take", {});
  await setup("view.fallback");
  await setup("preview.set", { itemRef: "A1" });
  await probe("view.cut", { itemRef: "A1" });
  // v0.4.46 row 9: the T-bar's first move is a take, held at the bar; its
  // next moves carry it on and raise nothing more.
  await setup("preview.set", { itemRef: "A2" });
  await probe("view.tbar", { position: 0.5 });
  await probe("view.tbar", { position: 1 });
  // v0.4.46 row 80: let go early, what was on the View is there again. It had
  // not left it: what begins with a scene does not begin once more.
  await setup("preview.set", { itemRef: "A1" });
  await setup("view.tbar", { position: 0.2 });
  const letGo = automationRows().length;
  await probe("view.tbar", { position: 0.2, letGo: true });
  assert.equal(state.viewItem, "A2");
  assert.deepEqual([raised(letGo).has("stateChange:viewItem"), raised(letGo).has("mediaStart")], [true, false]);
  await setup("view.cut", { itemRef: "AT" });
  await probe("item.stop", { itemId: "AT" });
  await probe("item.arm", { itemId: "A2" });
  await probe("item.unarm", { itemId: "A2" });
  await setup("view.cut", { itemRef: "AT" });
  render.send(END("AT"));
  await flushed(render);
  await probe("item.reset", { itemId: "AT" });
  await setup("view.cut", { itemRef: "A1" });
  await probe("view.fallback", {});
  // v0.4.20 row 1: a fade writes ftbActive, which no rule can name.
  await probe("view.ftb", { on: true });
  await probe("view.ftb", { on: false });
  await probe("automation.hold", { hold: true });
  await probe("automation.hold", { hold: false });
  // A held snapshot with A2 on air and A1 in preview, recalled over A1 on air.
  await setup("view.cut", { itemRef: "A2" });
  await setup("preview.set", { itemRef: "A1" });
  await setup("automation.hold", { hold: true });
  await setup("snapshot.save", { name: "held" });
  await setup("automation.hold", { hold: false });
  await setup("view.cut", { itemRef: "A1" });
  await probe("snapshot.recall", { name: "held" });
  await setup("automation.hold", { hold: false });
  await probe("record.start", {});
  await probe("record.stop", {});
  // v0.4.46 row 14: a stream started behind, and its DUMP.
  await probe("stream.start", { delaySeconds: 5 });
  await probe("stream.dump", {});
  await probe("stream.stop", {});
  // `scene.arm` writes `previewItem` only when the preview is empty
  // (`armScene`) — the path the two-key pass of 2026-09-29 found this probe
  // never took (A1 was still in preview). Empty it first: a cut of the
  // previewed item clears the preview.
  await setup("view.cut", { itemRef: "A1" });
  assert.equal(state.previewItem, null, "precondition: the preview is empty for scene.arm");
  // The rows whose cells change nothing a stateChange rule can name — and
  // `scene.arm`, first, whose one cell was conditional until it was refused
  // unbuilt (v0.4.44 row 1).
  for (const [command, payload] of [
    ["scene.arm", { sceneId: "SCN" }],
    ["scene.apply", { sceneId: "SCN", target: "preview" }],
    ["element.toggle", { elementId: "main", visible: false }],
    ["element.set", { elementId: "main", patch: {} }],
    // v0.4.46 row 62: refused, `main` is no slideshow, which raises nothing either.
    ["slides.step", { elementId: "main", by: 1 }],
    ["graphic.show", { templateId: "TPL", fields: {} }],
    ["graphic.hide", {}],
    ["graphic.update", { elementId: "main", fields: {} }],
    ["breaking.show", { headline: "h" }],
    ["breaking.hide", {}],
    ["overlay.show", { overlayId: "o" }],
    ["overlay.hide", { overlayId: "o" }],
    ["clock.configure", { elementId: "main" }],
    ["ticker.setSource", { source: "manual" }],
    ["ticker.override", { items: [] }],
    ["ticker.clearOverride", {}],
    ["ticker.refreshRss", {}],
    // v0.4.46 row 71: refused, no such headline and no feeds here, which raises nothing either.
    ["ticker.set", { paused: false }],
    ["ticker.skip", { id: "none" }],
    ["ticker.feed.set", { url: "https://example.test/rss" }],
    // v0.4.46 row 72: what its steps raise is theirs, in their own dispatches.
    ["routine.set", { steps: [{ command: "marker.add", payload: { name: "here" } }] }],
    ["routine.run", { routineId: "1" }],
    ["routine.stop", {}],
    ["routine.watch", { on: true }],
    ["routine.remove", { routineId: "1" }],
    ["soundboard.play", { assetId: "a_img" }],
    ["soundboard.stop", {}],
    ["soundboard.stopAll", {}],
    ["audio.bus.set", { bus: "music", gainDb: -6 }],
    // v0.4.46 row 17: the library's level in one item, and back.
    ["audio.sceneLevel.set", { itemId: "A1", bus: "sfx", gainDb: -6 }],
    ["audio.sceneLevel.set", { itemId: "A1", bus: "sfx", gainDb: null }],
    // v0.4.46 row 21: the show's length, and back to the manifest's; its row
    // is a note (no field a rule names changes).
    ["show.length.set", { lengthFrames: 54000 }],
    ["show.length.set", { lengthFrames: null }],
    ["audio.duck", { bus: "music", enabled: true }],
    // v0.4.46 row 30: the running order, changed, taken back, done again and
    // put back as written.
    ["rundown.move", { itemId: "A2", beforeItemId: "A1" }],
    ["rundown.skip", { itemId: "A2", skip: true }],
    ["rundown.add", { itemId: "A2", beforeItemId: null }],
    ["rundown.remove", { itemId: "A2-2" }],
    // v0.4.46 row 34: a scene's own graphic, on and off.
    ["rundown.graphic", { itemId: "A2", templateId: "TPL", fields: { text: "Ana" } }],
    ["rundown.graphic", { itemId: "A2", templateId: "TPL", fields: null }],
    // v0.4.46 row 37: something more in a scene.
    ["scene.set", { sceneId: "SCN", elements: [{ id: "main" }, { source: { kind: "camera", id: "main" } }] }],
    // v0.4.46 row 44: nothing of this show is missing: refused.
    ["asset.set", { files: [{ assetId: "a_img", file: "storm.png", name: "Storm" }] }],
    // v0.4.46 row 61: how a transition key goes.
    ["transition.set", { kind: "wipe", shape: "circle" }],
    ["edit.undo", {}],
    ["edit.redo", {}],
    ["rundown.restore", {}],
    ["audio.dynamics.set", { processor: "autoLevel", active: true }],
    ["audio.compressor.set", { thresholdDbfs: -22 }],
    ["audio.analyzer.set", { active: true }],
    ["guest.connect", { guestId: "g1", whipUrl: "https://guest.invalid/g1/whip" }],
    ["guest.mute", { guestId: "g1", muted: true }],
    ["guest.backstage", { guestId: "g1", backstage: false }],
    ["guest.message", { guestId: "g1", text: "Please wrap up" }],
    // v0.4.46 row 11: talk to a guest, then stop.
    ["audio.talkback", { on: true, guestId: "g1" }],
    ["audio.talkback", { on: false }],
    ["guest.setLayout", { guestId: "g1", layout: "pip" }],
    ["guest.placeholder", { guestId: "g1" }],
    ["guest.configureReturn", { guestId: "g1" }],
    ["guest.getTurn", { guestId: "g1" }],
    ["guest.link", { guestId: "g1" }],
    // An unknown jti: refused E_NOT_FOUND, which raises nothing (its row is empty).
    ["guest.revokeLink", { jti: "6f1c1b62-3f5a-4c55-9a7e-2a5bb7a1c0d4" }],
    ["guest.disconnect", { guestId: "g1" }],
    // v0.4.46 row 28: a web page opened, steered and closed (this show has none: refused).
    ["browser.open", { browserId: "w", url: "https://page.invalid/" }],
    ["input.set", { input: "mic", device: "auto" }],
    ["webcam.set", { on: false }],
    ["stream.place.set", { place: "twitch", on: false }],
    ["chat.set", { place: "twitch", channel: "" }],
    ["browser.control", { browserId: "w", action: "reload" }],
    ["browser.close", { browserId: "w" }],
    ["automation.disable", { ruleId: "idle" }],
    ["automation.enable", { ruleId: "idle" }],
    ["snapshot.save", { name: "plain" }],
    ["marker.add", { name: "m" }],
    ["caption.cue", { text: "c" }],
    ["captions.set", { on: true }],
    ["plugin.reload", { pluginId: "p" }],
    ["system.status", {}],
    ["system.telemetry.subscribe", {}],
    ["system.telemetry.unsubscribe", {}],
  ] as const) {
    await probe(command, payload as Record<string, unknown>);
  }
  // `show.stop` sets `streamState` and `recordState` idle on the engine's
  // acknowledgement of its own directive (commands/show.ts; v0.4.8 row 6);
  // they change only if an output was active — the path the pass found this
  // probe never took. Start both first, and acknowledge the stop as the
  // engine does once its outputs have quiesced.
  await setup("record.start", {});
  await setup("stream.start", {});
  render.on("message", (buf: Buffer) => {
    const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (msg.kind === "directive" && msg.command === "show.stop") {
      render.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: msg.stateVersion }));
    }
  });
  await probe("show.stop", {});
  // show.getState (approved 2026-11-12): read-only, its row is empty, so a
  // probe that raises nothing is the check.
  await probe("show.getState", {});
  await probe("show.unload", {});
  // show.adopt (v0.4.10 row 6): its row is empty (an adoption fires no rule);
  // with no render node held it is refused, and raises nothing either way.
  await probe("show.adopt", { force: true });

  const refused = [...accepted].filter(([, ok]) => !ok).map(([c]) => c);
  // One command per §13.4.1 row (19 rows) must be ACCEPTED, or its row is
  // checked against nothing: a refused command raises nothing and passes.
  const ONE_PER_ROW = [
    "view.take", "item.stop", "show.start", "show.stop", "show.load", "preview.set",
    "snapshot.recall", "view.fallback", "stream.start", "record.start", "soundboard.play", "graphic.show",
    "ticker.setSource", "ticker.refreshRss", "guest.connect", "automation.hold", "marker.add", "system.status",
  ];
  assert.deepEqual(ONE_PER_ROW.filter((c) => !accepted.get(c)), [], "a row with no accepted command is unchecked");
  // The scene row (`scene.arm`, `scene.apply`) has no accepted command in
  // this build: both are refused unbuilt (v0.4.44 row 1), change nothing and
  // raise nothing, so the row's empty cells are what the probe checks.
  assert.deepEqual(["scene.arm", "scene.apply"].map((c) => accepted.get(c)), [false, false], "the scene row is refused");
  console.log(`ROW CHECK: ${accepted.size} commands probed, ${accepted.size - refused.length} accepted; refused by their own preconditions: ${refused.join(", ") || "none"}`);
  assert.deepEqual(unnamed, [], "triggers raised that the command's §13.4.1 row does not name — missing edges");
  assert.deepEqual(
    Object.keys(EFFECTS.commands).filter((c) => !accepted.has(c)),
    [],
    "every §13.4.1 row's commands are probed",
  );
  // Each named same-dispatch cell is demonstrated, not only allowed — except
  // where this package cannot reach it, which is stated.
  const NOT_REACHED: Record<string, string[]> = {
    // Loaded from UNLOADED, nothing is on air to clear. A load over a loaded
    // show clears them (state.ts loadPackage), and the new rules see it: the
    // evaluator loads them before the diff (server.ts afterAccepted).
    "show.load": ["stateChange:viewItem", "stateChange:previewItem", "stateChange:fallbackActive", "stateChange:itemState"],
    // The handler takes as every take does; under the slate it is refused before (row 80).
    "view.tbar": ["stateChange:fallbackActive"],
  };
  const undemonstrated: string[] = [];
  for (const [command] of Object.entries(EFFECTS.commands)) {
    const want = declared(command);
    if (want.size === 0) continue;
    assert.ok(accepted.get(command), `${command}, whose row names triggers, must be accepted to be checked`);
    for (const k of want) {
      if (!seen.get(command)?.has(k) && !(NOT_REACHED[command] ?? []).includes(k)) undemonstrated.push(`${command}: ${k}`);
    }
  }
  assert.deepEqual(undemonstrated, [], "cells a row names that no probe demonstrated");
  render.close();
});

// ---------------------------------------------------------------------------
// §13.3 (v0.4.7): a rule's actions are exempt from §10.7's command limiter
// ---------------------------------------------------------------------------

test("a rule firing on every frame, past 5 actions a second, is not throttled by the operator limiter (§13.3)", { skip: NO_PREFLIGHT }, async () => {
  // §10.7's limiter admits 10 per burst and refills 5/s, per connection per
  // command family. A rule dispatches on its own connection, so before the
  // exemption its 11th action in a burst was refused E_RATE_LIMITED — below
  // once per frame. The triggers are engine frames (audioLevelCrossing), which
  // no limiter sees, one per frame: only the rule's own actions could be
  // throttled.
  const ws = await loadAndStart([markerRule("fast", { kind: "audioLevel", params: { bus: "mic", thresholdDbfs: -12 } })]);
  const render = await renderSession();
  const N = 30;
  const started = performance.now();
  for (let i = 0; i < N; i++) {
    nextFrame(); // a new frame each time: §13.3 #3 admits every one
    render.send(
      JSON.stringify({ v: "0.3", kind: "audioLevelCrossing", ts: Date.now(), bus: "mic", thresholdDbfs: -12, direction: "rising", levelDbfs: -3, masterFrame: i }),
    );
    await flushed(render);
  }
  const seconds = (performance.now() - started) / 1000;
  // The check discriminates only if the operator limiter WOULD have refused:
  // it admits at most 10 + 5·seconds over the run.
  assert.ok(10 + 5 * seconds < N, `ran ${seconds.toFixed(2)} s: too slow for the limiter to have refused any of ${N}`);
  const rows = automationRows().filter((r) => r.event === "automation.action" && r.actor === "automation:fast");
  assert.equal(rows.length, N, "every firing dispatched");
  assert.deepEqual(
    rows.filter((r) => r.outcome !== "ok").map((r) => r.errorCode ?? r.outcome),
    [],
    "no action refused — in particular none E_RATE_LIMITED",
  );
  assert.equal(state.markers.filter((m) => m.name === "by-fast").length, N, "every action reached state");
  render.close();
  ws.close();
});

// ---------------------------------------------------------------------------
// The Prompt 13 re-plan's P1, the recall leg (SPEC v0.4.8 row 1): the engine
// applies `snapshot.recall`. Its engine half is `prompt13_recall.rs`; the two
// together, against the real binary, `recall.e2e.ts`.
// ---------------------------------------------------------------------------

/**
 * Every directive a render session receives, in order (show.resync first),
 * each acknowledged as the engine acknowledges one it applies: since SPEC
 * v0.4.44 row 7 a reply waits (up to 250 ms) for its directive's outcome, and
 * a node that never answers would move the clock estimate these tests read.
 */
function directivesOn(render: WebSocket): Array<Record<string, unknown>> {
  const seen: Array<Record<string, unknown>> = [];
  render.on("message", (buf: Buffer) => {
    const frame = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (frame["kind"] !== "directive") return;
    seen.push(frame);
    render.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: frame["stateVersion"] }));
  });
  return seen;
}

test("snapshot.recall reaches the engine resolved: the recalled item as a cut, the overlays wholesale, never the name", { skip: NO_PREFLIGHT }, async () => {
  // Before the fix the control plane forwarded the recall's payload — the
  // snapshot's NAME — and the engine routed nothing for it. §5.9.1: the
  // engine never resolves, so the directive carries the resolved View: the
  // take's resolution of a cut (`resolveTransition`), `target.itemRef` only
  // when the recalled item is not the one on air (null for an empty View),
  // and the snapshot's overlays wholesale.
  const ws = await loadAndStart([]);
  const render = await renderSession();
  const directives = directivesOn(render);
  const recalls = () => directives.filter((d) => d["command"] === "snapshot.recall");
  const resolved = { transition: "cut", audio: { transition: "follow" }, visibleOverlays: [] };

  render.send(engineTelemetry({ masterClockFrame: 10 }));
  await flushed(render);
  assert.equal((await send(ws, "snapshot.save", { name: "empty" })).status, "ok");
  assert.equal((await send(ws, "view.cut", { itemRef: "A1" })).status, "ok");
  assert.equal((await send(ws, "snapshot.save", { name: "a1" })).status, "ok");
  assert.equal((await send(ws, "view.cut", { itemRef: "A2" })).status, "ok");
  render.send(engineTelemetry({ masterClockFrame: 500 }));
  await flushed(render);
  // The operator's slate is up when the recall lands.
  assert.equal((await send(ws, "view.fallback", {})).status, "ok");

  const r1 = await send(ws, "snapshot.recall", { name: "a1" });
  assert.equal(r1.status, "ok");
  await flushed(render);
  assert.deepEqual(
    recalls().map((d) => ({ stateVersion: d["stateVersion"], target: d["target"], payload: d["payload"] })),
    [{ stateVersion: r1["stateVersion"], target: { itemRef: "A1" }, payload: resolved }],
    "A2 → A1: the recalled item, as the take's resolved cut, at the recall's stateVersion",
  );
  assert.equal(state.viewItem, "A1");
  assert.equal(state.viewItemStartFrame, 500, "the recalled item starts now, as a take's does");
  // Release parity, the control plane's half: a recall does not clear the
  // fallback flag, so the engine must not release the slate either
  // (prompt13_recall.rs pins the engine's half).
  assert.equal(state.fallbackActive, true, "a recall is not a clear site");

  // The recalled item is already on air: nothing on the View moves.
  assert.equal((await send(ws, "snapshot.recall", { name: "a1" })).status, "ok");
  // A snapshot saved before anything was taken: the View empties.
  assert.equal((await send(ws, "snapshot.recall", { name: "empty" })).status, "ok");
  await flushed(render);
  assert.deepEqual(
    recalls().slice(1).map((d) => d["target"]),
    [{}, { itemRef: null }],
    "already on air: no itemRef; an empty snapshot: itemRef null",
  );
  assert.equal(state.viewItem, null);
  assert.equal(state.viewItemStartFrame, null);
  render.close();
  ws.close();
});

test("a recall is not a cut for autoFollow: the rundown goes on from the snapshot's position", { skip: NO_PREFLIGHT }, async () => {
  // autoFollow keeps no pointer: it advances from the item that ENDS
  // (server.ts, itemEvent → `order[indexOf(ended) + 1]`), and only through a
  // PLAYING → DONE completion. So the snapshot's position holds when the
  // recall restores the item states with the View: the item it took off air
  // cannot complete and advance past the snapshot — the engine drops that
  // item's pending end (prompt13_recall.rs), and here an end that arrived
  // anyway finds it no longer PLAYING. The recall itself fires neither
  // autoFollow nor mediaStart (B3: it is not a take).
  const ws = conn("admin", ADMIN);
  await connect(ws);
  const pkg = automationPackage([markerRule("w-start", { kind: "mediaStart" })], {
    rundown: {
      id: "R",
      items: [
        { id: "P1", kind: "sceneRef", sceneRef: "SCN", durationFrames: 60, autoFollow: true },
        { id: "P2", kind: "sceneRef", sceneRef: "SCN" },
        { id: "Q1", kind: "sceneRef", sceneRef: "SCN", durationFrames: 60, autoFollow: true },
        { id: "Q2", kind: "sceneRef", sceneRef: "SCN" },
      ],
    },
  });
  assert.equal((await send(ws, "show.load", { packagePath: pkg })).status, "ok");
  assert.equal((await send(ws, "show.start", {})).status, "ok");
  const render = await renderSession();

  assert.equal((await send(ws, "view.cut", { itemRef: "P1" })).status, "ok");
  assert.equal((await send(ws, "snapshot.save", { name: "at-p1" })).status, "ok");
  nextFrame();
  assert.equal((await send(ws, "view.cut", { itemRef: "Q1" })).status, "ok");
  nextFrame();
  assert.equal((await send(ws, "snapshot.recall", { name: "at-p1" })).status, "ok");
  await server.automation.settled();
  assert.equal(state.viewItem, "P1");
  assert.deepEqual(followRows(), [], "the recall fires no autoFollow");
  assert.deepEqual(
    firedTriggers(),
    [
      { kind: "mediaStart", itemRef: "P1" },
      { kind: "mediaStart", itemRef: "Q1" },
    ],
    "the two cuts started media; the recall did not",
  );

  // The item the recall took off air ends anyway: no advance to Q2.
  nextFrame();
  render.send(END("Q1"));
  await flushed(render);
  assert.equal(state.viewItem, "P1", "Q1's late end cannot advance the rundown past the snapshot");
  assert.deepEqual(followRows(), []);

  // The recalled item completes: the rundown goes on from P1, to P2.
  nextFrame();
  render.send(END("P1"));
  await flushed(render);
  assert.equal(state.viewItem, "P2");
  assert.deepEqual(
    followRows().map((r) => [r.event, r.actor]),
    [["autoFollow.advance", "autoFollow:P1"]],
    "one advance, by P1's completion",
  );
  render.close();
  ws.close();
});

test("a take directive carries the ITEM's duration for a timed item, apart from the transition's (SPEC v0.4.8 row 2)", { skip: NO_PREFLIGHT }, async () => {
  // The engine schedules an item's end from `itemDurationFrames` alone. Before
  // v0.4.8 row 2 it read the transition's `durationFrames`, so a cut never
  // ended a timed item and a mix ended it at the mix's length. The control
  // plane resolves the item's duration from the package (§5.9.1): present for
  // a timed item, absent for an untimed one, on view.cut, view.take and
  // snapshot.recall alike.
  const ws = await loadAndStart([]);
  const render = await renderSession();
  const directives = directivesOn(render);
  const takes = () =>
    directives
      .filter((d) => d["command"] === "view.take" || d["command"] === "snapshot.recall")
      .map((d) => ({ command: d["command"], target: d["target"], payload: d["payload"] }));

  // AT is timed (60 frames); A1 is not.
  assert.equal((await send(ws, "view.cut", { itemRef: "AT" })).status, "ok");
  assert.equal((await send(ws, "snapshot.save", { name: "on-at" })).status, "ok");
  assert.equal((await send(ws, "preview.set", { itemRef: "A1" })).status, "ok");
  assert.equal((await send(ws, "view.take", { transition: "mix", durationFrames: 15 })).status, "ok");
  assert.equal((await send(ws, "snapshot.recall", { name: "on-at" })).status, "ok");
  await flushed(render);
  assert.deepEqual(takes(), [
    { command: "view.take", target: { itemRef: "AT" }, payload: { transition: "cut", itemDurationFrames: 60 } },
    {
      command: "view.take",
      target: { itemRef: "A1" },
      // No item duration: A1 is untimed. The mix's 15 frames are the transition's.
      payload: { transition: "mix", durationFrames: 15, audio: { transition: "follow", durationFrames: 15 } },
    },
    {
      command: "snapshot.recall",
      target: { itemRef: "AT" },
      payload: { transition: "cut", audio: { transition: "follow" }, itemDurationFrames: 60, visibleOverlays: [] },
    },
  ]);
  render.close();
  ws.close();
});

// ---------------------------------------------------------------------------
// SPEC v0.4.44 row 7: a session's command waits (up to 250 ms) for its
// directive's outcome and is answered by a refusal; a rule's action does not
// wait, as no operator waits on it.
// ---------------------------------------------------------------------------

test("a rule's action does not wait for its directive's outcome: refused by the render node, it stands, audited ok, and the refusal is audited apart", { skip: NO_PREFLIGHT }, async () => {
  const render = await renderSession();
  render.on("message", (buf: Buffer) => {
    const frame = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (frame["kind"] !== "directive") return;
    const sv = frame["stateVersion"];
    render.send(
      frame["command"] === "marker.add"
        ? JSON.stringify({ v: "0.3", kind: "directiveRefused", stateVersion: sv, command: "marker.add", code: "E_DISK", reason: "marker sidecar not writable" })
        : JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: sv }),
    );
  });
  await loadAndStart([markerRule("on-air", { kind: "stateChange", params: { field: "showState", to: "RUNNING" } })]);
  const refused = () => audit().some((r) => r.event === "directive.refused" && r.detail?.["command"] === "marker.add");
  for (let i = 0; i < 300 && !refused(); i++) await new Promise((r) => setTimeout(r, 10));
  assert.ok(refused(), "the render node's refusal is audited");
  const rows = automationRows().filter((r) => r.event === "automation.action");
  assert.equal(rows.length, 1);
  assert.equal(rows[0]!.outcome, "ok", "the action is not answered by the refusal");
  assert.deepEqual(
    state.markers.map((m) => m.name),
    ["by-on-air"],
    "nor undone by it",
  );
});

test("a command's rules hear only its own change: a command another connection runs inside its outcome wait fires its rule once (SPEC v0.4.44 row 7)", { skip: NO_PREFLIGHT }, async () => {
  // A bound long enough that the second command starts inside the first's wait.
  await server.close();
  server = await createControlPlaneServer({
    acceptCommandsWithoutRenderNode: true,
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [OPERATOR]: "operator", [RENDER]: "render" } },
    audit: new AuditLog(auditPath),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    showStopGraceMs: 150,
    warn: () => {},
    automationClock: () => clockMs,
    commandOutcomeWaitMs: 1000,
  });
  // The render node applies everything until view.ftb, then answers nothing
  // (a node busy past the bound): both commands below go unconfirmed.
  const render = await renderSession();
  let silent = false;
  render.on("message", (buf: Buffer) => {
    const frame = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (frame["kind"] !== "directive") return;
    if (frame["command"] === "view.ftb") silent = true;
    if (!silent) render.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: frame["stateVersion"] }));
  });
  const admin = await loadAndStart([markerRule("pv", { kind: "stateChange", params: { field: "previewItem" } })]);
  const other = conn("operator", OPERATOR);
  await connect(other);

  const ftb = send(admin, "view.ftb", { on: true });
  for (let i = 0; i < 300 && !silent; i++) await new Promise((r) => setTimeout(r, 5));
  assert.ok(silent, "view.ftb's directive reached the render node");
  const preview = send(other, "preview.set", { itemRef: "A2" });
  const [a, b] = await Promise.all([ftb, preview]);
  assert.equal(a.status, "ok");
  assert.equal((a.data as Record<string, unknown>)["applied"], false);
  assert.equal(b.status, "ok");
  await server.automation.settled();
  // Every firing of the rule leaves a row: the action, or (a second firing in
  // the same frame) its rate limit. preview.set's change is heard once, by
  // preview.set; view.ftb's acceptance, read after its wait, heard it again.
  const firings = automationRows().filter(
    (r) => (r.event === "automation.action" || r.event === "automation.rateLimited") && r.detail?.["ruleId"] === "pv",
  );
  assert.deepEqual(firings.map((r) => r.event), ["automation.action"]);
  other.close();
});
