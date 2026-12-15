//! SPEC v0.4.44 row 2 (the independent review's split-brain finding C2): a
//! directive that reaches no render node is refused, or said; never a
//! silent ok.
//!
//! Two ways a directive went nowhere after the operator was told ok. With no
//! render node connected the bridge dropped it (§5.9.4 rule 4), and the next
//! connection's resync aired it later, unasked: a command that would send one
//! is now refused before it changes anything (`E_ENGINE`, `noRenderNode`),
//! except the load, unload, start and the stops, whose belief the next node
//! is meant to be given. With a node connected but backed up, the bridge
//! dropped it with one stderr line: now it is counted, audited and raised,
//! and the node is resynced as soon as its socket drains; the alert clears
//! when the node applies that resync.

import { test, beforeEach, afterEach } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { ControlPlaneState } from "./state.js";
import { createControlPlaneServer, type ControlPlaneServer, type ServerOptions } from "./server.js";
import { buildRegistry, dispatch, NODE_OPTIONAL, type DispatchDeps } from "./dispatch.js";
import { MockRenderBridge, WsRenderBridge, type RenderDirective } from "./render-bridge.js";
import { CpError } from "./protocol.js";
import { buildTick, newWorldTelemetry } from "./telemetry.js";
import { NO_PREFLIGHT } from "./test-preflight.js";
import { tempDir } from "./test-tmp.js";

const ADMIN = "admin-token";
const RENDER = "render-token";

process.env.NBE_PREFLIGHT_TIMEOUT_MS ??= "5000";

let server: ControlPlaneServer | null = null;
let state: ControlPlaneState;
let auditPath = "";
const sockets: WebSocket[] = [];

function makePackage(): string {
  const dir = tempDir("nbe-delivery-");
  mkdirSync(join(dir, "media"), { recursive: true });
  writeFileSync(join(dir, "media", "fallback.png"), "png");
  writeFileSync(join(dir, "media", "A1.png"), "png");
  writeFileSync(
    join(dir, "manifest.json"),
    JSON.stringify({
      manifestVersion: "0.3",
      network: { id: "nbe", name: "Test" },
      show: {
        id: "show-1",
        title: "Test",
        video: { width: 1920, height: 1080, frameRate: 30, colorSpace: "rec709" },
        audio: { sampleRate: 48000, loudnessTargetLufs: -16, truePeakDbtp: -1.5 },
        fallbackAssetId: "fallback",
      },
      qualityProfile: "consumer",
      assets: [
        { id: "fallback", kind: "image", source: "media/fallback.png" },
        { id: "A1_clip", kind: "image", source: "media/A1.png" },
      ],
      scenes: [{ id: "SCN_A1", elements: [{ id: "main", kind: "clip", z: 1, assetId: "A1_clip" }] }],
      rundown: { id: "R", items: [{ id: "A1", kind: "sceneRef", sceneRef: "SCN_A1" }] },
      control: { bindings: [] },
    }),
  );
  return dir;
}

async function start(extra: Partial<ServerOptions> = {}): Promise<ControlPlaneServer> {
  state = new ControlPlaneState();
  server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render" } },
    audit: new AuditLog((auditPath = join(tempDir("nbe-delivery-audit-"), "audit.jsonl"))),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
    ...extra,
  });
  return server;
}

beforeEach(() => {
  server = null;
});

afterEach(async () => {
  for (const s of sockets.splice(0)) s.close();
  if (server) await server.close();
});

async function open(role: "admin" | "render", token: string): Promise<WebSocket> {
  const ws = new WebSocket(`ws://127.0.0.1:${server!.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${token}`, "x-nbe-role": role } });
  sockets.push(ws);
  await new Promise<void>((res, rej) => {
    ws.once("open", () => res());
    ws.once("error", rej);
  });
  return ws;
}

function send(ws: WebSocket, command: string, payload: Record<string, unknown> = {}): Promise<Record<string, unknown>> {
  const id = randomUUID();
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`no response to ${command}`)), 15_000);
    const onMsg = (buf: Buffer) => {
      const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
      if (msg["requestId"] !== id) return;
      clearTimeout(timer);
      ws.off("message", onMsg);
      resolve(msg);
    };
    ws.on("message", onMsg);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

async function status(): Promise<Record<string, unknown>> {
  const res = await fetch(`http://127.0.0.1:${server!.port}/nbe/v0.3/status`);
  return (await res.json()) as Record<string, unknown>;
}

async function eventually(check: () => boolean | Promise<boolean>, reads = 300): Promise<boolean> {
  for (let i = 0; i < reads; i++) {
    if (await check()) return true;
    await new Promise((r) => setTimeout(r, 10));
  }
  return check();
}

function auditRows(): Array<Record<string, unknown>> {
  return readFileSync(auditPath, "utf8")
    .split("\n")
    .filter((l) => l.trim() !== "")
    .map((l) => JSON.parse(l) as Record<string, unknown>);
}

/**
 * A fake render node: records every directive and acknowledges it, except
 * that while `holdResyncs` is set a resync's acknowledgement waits for
 * `release()`.
 */
async function renderNode(): Promise<{ seen: RenderDirective[]; holdResyncs: (on: boolean) => void; release: () => void }> {
  const ws = await open("render", RENDER);
  const seen: RenderDirective[] = [];
  let hold = false;
  const held: number[] = [];
  const ack = (sv: number) => ws.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: sv }));
  ws.on("message", (buf: Buffer) => {
    const m = JSON.parse(buf.toString("utf8")) as RenderDirective & { kind?: string };
    if (m.kind !== "directive") return;
    seen.push(m);
    if (m.command === "show.resync" && hold) held.push(m.stateVersion);
    else ack(m.stateVersion);
  });
  return {
    seen,
    holdResyncs: (on) => {
      hold = on;
    },
    release: () => {
      for (const sv of held.splice(0)) ack(sv);
    },
  };
}

// ---------------------------------------------------------------------------
// No render node connected
// ---------------------------------------------------------------------------

test("no render node connected: a command that sends a directive is refused E_ENGINE (noRenderNode) and changes nothing; the load, the start, the stops and a control-plane-only command are accepted", { skip: NO_PREFLIGHT }, async () => {
  await start();
  const admin = await open("admin", ADMIN);
  // The load and the start: the next node's resync is meant to carry them.
  assert.equal((await send(admin, "show.load", { packagePath: makePackage() }))["status"], "ok");
  assert.equal((await send(admin, "show.start", {}))["status"], "ok");

  for (const [command, payload] of [
    ["preview.set", { itemRef: "A1" }], // forwarded
    ["view.take", {}], // sends its resolution (sends: true)
    ["view.ftb", { on: true }], // forwarded
    ["record.start", {}],
    ["stream.start", {}],
    ["marker.add", { name: "m" }],
  ] as const) {
    const version = state.stateVersion;
    const before = JSON.stringify(state.statusSnapshot());
    const reply = await send(admin, command, payload);
    assert.equal(reply["status"], "error", `${command}: refused`);
    const error = reply["error"] as { code: string; message: string; details?: Record<string, unknown> };
    assert.equal(error.code, "E_ENGINE", command);
    assert.deepEqual(error.details, { reason: "noRenderNode" }, command);
    assert.match(error.message, /^no render node is connected: .* would reach nothing on air, so it was not accepted$/, command);
    assert.equal(state.stateVersion, version, `${command}: no bump`);
    assert.equal(JSON.stringify(state.statusSnapshot()), before, `${command}: nothing changed`);
  }

  // A command that sends the render node nothing is the control plane's alone.
  assert.equal((await send(admin, "item.arm", { itemId: "A1" }))["status"], "ok", "item.arm sends nothing (v0.4.44 row 1)");
  // A stop reaches its own precondition, not the node gate.
  const streamStop = await send(admin, "stream.stop", {});
  assert.notEqual((streamStop["error"] as { code: string } | undefined)?.code, "E_ENGINE", "stream.stop passed the node gate");
  assert.equal((await send(admin, "show.stop", {}))["status"], "ok", "show.stop is accepted with no node");
});

test("the gate counts nodes, not history: with a node connected the same command is accepted, and refused again once it leaves", { skip: NO_PREFLIGHT }, async () => {
  await start();
  const admin = await open("admin", ADMIN);
  const node = await renderNode();
  assert.ok(await eventually(() => server!.wsBridge.renderNodeCount() === 1));
  const load = await send(admin, "show.load", { packagePath: makePackage() });
  assert.ok(await server!.awaitApplied(Number(load["stateVersion"]), 3000));
  assert.equal((await send(admin, "show.start", {}))["status"], "ok");
  assert.equal((await send(admin, "view.ftb", { on: true }))["status"], "ok");
  assert.ok(node.seen.some((d) => d.command === "view.ftb"));
  for (const s of sockets.filter((w) => w !== admin)) s.close();
  assert.ok(await eventually(() => server!.wsBridge.renderNodeCount() === 0));
  const reply = await send(admin, "view.ftb", { on: false });
  assert.equal((reply["error"] as { code: string }).code, "E_ENGINE");
});

// ---------------------------------------------------------------------------
// A connected render node that did not take a directive
// ---------------------------------------------------------------------------

test("a directive a connected node did not take is counted, audited and raised; the node is resynced with no further command, and the alert clears when it applies that resync", { skip: NO_PREFLIGHT }, async () => {
  // Backpressure on exactly one directive: the first view.ftb.
  let dropped = false;
  await start({
    renderBackpressured: (_buffered, frame) => {
      if (frame?.command === "view.ftb" && !dropped) {
        dropped = true;
        return true;
      }
      return false;
    },
  });
  const admin = await open("admin", ADMIN);
  const node = await renderNode();
  assert.ok(await eventually(() => server!.wsBridge.renderNodeCount() === 1));
  const load = await send(admin, "show.load", { packagePath: makePackage() });
  assert.ok(await server!.awaitApplied(Number(load["stateVersion"]), 3000));
  assert.equal((await send(admin, "show.start", {}))["status"], "ok");
  assert.equal((await status())["directivesDropped"], 0);

  node.holdResyncs(true);
  const ftb = await send(admin, "view.ftb", { on: true });
  assert.equal(ftb["status"], "ok", "accepted: the drop is the wire's, after the reply was decided (C3's concern)");
  const ftbVersion = Number(ftb["stateVersion"]);

  // The node never saw the directive; it is resynced with no further command.
  assert.ok(await eventually(() => node.seen.some((d) => d.command === "show.resync" && d.stateVersion >= ftbVersion)), "resynced");
  assert.ok(!node.seen.some((d) => d.command === "view.ftb"), "the dropped directive never reached the node");
  const resync = node.seen.find((d) => d.command === "show.resync" && d.stateVersion >= ftbVersion)!;
  assert.equal(resync.payload["ftbActive"], true, "the resync carries the dropped change");

  // Counted, raised, audited — and standing while the resync is unapplied.
  let s = await status();
  assert.equal(s["directivesDropped"], 1);
  const alert = (s["alerts"] as Array<{ id: string; severity: string; reason: string }>).find((a) => a.id === "render.directiveDropped");
  assert.ok(alert, "raised");
  assert.equal(alert.severity, "warning");
  assert.match(alert.reason, new RegExp(`did not take view\\.ftb \\(stateVersion ${ftbVersion}\\)`));
  const tick = buildTick(state, newWorldTelemetry(), Date.now());
  assert.equal(tick.directivesDropped, 1, "the tick carries the count");
  const row = auditRows().find((r) => r["event"] === "render.directiveDropped" && r["command"] === "view.ftb");
  assert.ok(row, "audited");
  assert.equal(row["outcome"], "rejected");
  assert.equal((row["detail"] as Record<string, unknown>)["reason"], "backpressure");

  // The node applies the resync: the alert clears, saying why; the count stays.
  node.release();
  assert.ok(await eventually(async () => !((await status())["alerts"] as Array<{ id: string }>).some((a) => a.id === "render.directiveDropped")), "cleared");
  s = await status();
  assert.equal(s["directivesDropped"], 1, "a count since start, not a level");
  const cleared = auditRows().find(
    (r) => r["command"] === "alert" && (r["detail"] as Record<string, unknown>)["alert"] === "render.directiveDropped" && (r["detail"] as Record<string, unknown>)["edge"] === "cleared",
  );
  assert.ok(cleared, "the clear is audited");
  assert.match(String((cleared["detail"] as Record<string, unknown>)["cause"]), /the render node applied show\.resync at stateVersion \d+/);
});

test("a node still backed up is not resynced until its socket drains; then it is", { skip: NO_PREFLIGHT }, async () => {
  let backedUp = false;
  await start({
    renderBackpressured: (_buffered, frame) => backedUp && (frame === null || frame.command !== "show.resync"),
  });
  const admin = await open("admin", ADMIN);
  const node = await renderNode();
  assert.ok(await eventually(() => server!.wsBridge.renderNodeCount() === 1));
  const load = await send(admin, "show.load", { packagePath: makePackage() });
  assert.ok(await server!.awaitApplied(Number(load["stateVersion"]), 3000));
  const resyncsBefore = node.seen.filter((d) => d.command === "show.resync").length;
  backedUp = true;
  assert.equal((await send(admin, "view.ftb", { on: true }))["status"], "ok");
  await new Promise((r) => setTimeout(r, 400));
  assert.equal(node.seen.filter((d) => d.command === "show.resync").length, resyncsBefore, "no resync into a backed-up socket");
  backedUp = false;
  assert.ok(await eventually(() => node.seen.filter((d) => d.command === "show.resync").length > resyncsBefore), "resynced once it drained");
});

// ---------------------------------------------------------------------------
// Units: the bridge, dispatch's declaration rule, the registry, production
// ---------------------------------------------------------------------------

test("the bridge tells a session's onDrop of each directive it did not take; the seq is consumed; a send with no session is not backpressure", () => {
  const bridge = new WsRenderBridge();
  bridge.send({ command: "view.ftb", target: {}, payload: {}, stateVersion: 1 });
  assert.equal(bridge.backpressureDroppedCount(), 0, "no node: §5.9.4 rule 4's drop, not a backlog");
  const drops: RenderDirective[] = [];
  let accept = true;
  const sent: RenderDirective[] = [];
  bridge.register((f) => {
    if (accept) sent.push(f);
    return accept;
  }, (f) => drops.push(f));
  bridge.send({ command: "view.ftb", target: {}, payload: {}, stateVersion: 2 });
  accept = false;
  bridge.send({ command: "view.ftb", target: {}, payload: {}, stateVersion: 3 });
  accept = true;
  bridge.send({ command: "view.ftb", target: {}, payload: {}, stateVersion: 4 });
  assert.deepEqual(drops.map((f) => [f.stateVersion, f.seq]), [[3, 1]]);
  assert.deepEqual(sent.map((f) => f.seq), [0, 2], "the dropped frame's seq is consumed: the node meets a gap");
  assert.equal(bridge.backpressureDroppedCount(), 1);
});

test("a command that sends its resolution but does not declare it is refused before the bump (a control-plane fault, not a silent bypass of the node gate)", async () => {
  const state = new ControlPlaneState();
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: { onDirty: () => {}, flushNow: () => {} }, renderNodeCount: () => 1 };
  const registry = buildRegistry(deps);
  registry.set("view.fallback", { forward: false, handler: () => ({ extraDirectives: [{ command: "view.fallback", payload: {} }] }) });
  const before = state.stateVersion;
  await assert.rejects(
    () => dispatch(deps, registry, { connectionId: "t", role: "admin", envelope: { v: "0.3", id: randomUUID(), command: "view.fallback", payload: {} } }),
    (e: unknown) => e instanceof CpError && e.code === "E_ENGINE" && /does not declare \(sends: true\)/.test(e.message),
  );
  assert.equal(state.stateVersion, before);
  assert.deepEqual(bridge.drain(), []);
});

test("every command that returns its resolution as a directive declares it, and every node-optional command is one that sends", () => {
  const deps: DispatchDeps = { state: new ControlPlaneState(), bridge: new MockRenderBridge(), persistence: { onDirty: () => {}, flushNow: () => {} } };
  const registry = buildRegistry(deps);
  const undeclared: string[] = [];
  for (const [command, def] of registry) {
    if (/extraDirectives/.test(def.handler.toString()) && !def.forward && !def.sends) undeclared.push(command);
  }
  assert.deepEqual(undeclared, []);
  for (const command of NODE_OPTIONAL) {
    const def = registry.get(command as never);
    assert.ok(def, `${command} is a registered command`);
    assert.ok(def.forward || def.sends, `${command} sends a directive, so exempting it means something`);
  }
});

test("production never accepts commands without a render node, nor fakes backpressure", () => {
  const index = readFileSync(join(import.meta.dirname, "index.ts"), "utf8");
  assert.doesNotMatch(index, /acceptCommandsWithoutRenderNode/);
  assert.doesNotMatch(index, /renderBackpressured/);
  assert.doesNotMatch(index, /\bbridge\s*:/, "an injected bridge would turn the gate off");
});
