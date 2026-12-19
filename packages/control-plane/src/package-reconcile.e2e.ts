//! SPEC v0.4.8 row 5, end to end: a resync reconciles the package by load
//! identity. The real control plane, the real `nbe-engine` binary killed and
//! restarted mid-show, and the real protocol between them.
//!
//! The defect it guards: the resync carried `packagePath` and the engine
//! ignored it, and a package loads only at `show.load`. So a restarted engine
//! rejoined holding no package, for the rest of the show, and the manual
//! recovery was a stop-load-start on air. The snapshot now carries the
//! control plane's load generation beside the path; the engine reloads when it
//! differs from the load it applied, and a load that fails is reported
//! (`itemEvent missing`), never fatal.
//!
//! The witness that a restarted engine holds the package is one only a loaded
//! manifest produces: the package declares a record directory, and the
//! engine's report measures `recordSpaceMib` against it (0 with no package).
//! The pixels are asserted in `crates/nbe-engine/tests/package_reconcile.rs`.
//!
//! The engine connects through a TCP proxy, so a test can drop the connection
//! with the engine process still running (a reconnect at the same identity,
//! not a restart). Its `nbe_engine::directive` log runs at `info`, so the
//! engine's own lines count its reloads and its failed load attempts.
//!
//! Not in `npm test`: it needs the engine binary. CI builds it in the
//! control-plane job and runs this file with its own floors. Run locally:
//!   node --import tsx --test src/package-reconcile.e2e.ts
//! (engine: $NBE_ENGINE_BIN, default target/release/nbe-engine).

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { spawn, type ChildProcess } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { createServer, connect, type Server, type Socket } from "node:net";
import { join, resolve } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { createControlPlaneServer, type ControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";
import { awaitHandshakeResync, witnessResyncs, type ResyncWitness } from "./resync-witness.js";

const ADMIN = "admin-token";
const RENDER = "render-token";
const REPO = resolve(import.meta.dirname, "../../..");
const ENGINE_BIN = resolve(process.env.NBE_ENGINE_BIN ?? join(REPO, "target/release/nbe-engine"));
/** A package whose preflight takes about a second: a wide window for the race test. */
const DRESS = join(REPO, "tests/fixtures/dress_show");
/** The longest wait for an engine to (de)register, or for a report to show a change. */
const REPORT_MS = 20_000;
/** How long the connection is watched for a reconnect storm after a failed load. */
const STORM_WATCH_MS = 3000;

let server: ControlPlaneServer;
let state: ControlPlaneState;
/** Every `show.resync` the engine was sent, at the version stamped at send time (R32). */
let resyncs: ResyncWitness;
let engine: ChildProcess | undefined;
const engineLog: string[] = [];
let ws: WebSocket;
/** A second operator connection: its commands are not serialized with `ws`'s. */
let ws2: WebSocket;
let proxy: Server;
let proxyPort = 0;
const proxied = new Set<Socket>();
let auditPath = "";
let pkgDir = "";
/** The stateVersion `show.load` was applied at: the control plane's load generation. */
let loadStateVersion = -1;
const ticks: Array<Record<string, unknown>> = [];

function send(command: string, payload: Record<string, unknown> = {}, on: WebSocket = ws): Promise<Record<string, unknown>> {
  const id = randomUUID();
  return new Promise((res, rej) => {
    const timer = setTimeout(() => rej(new Error(`no response to ${command}`)), 120_000);
    const onMsg = (buf: Buffer) => {
      const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
      if (msg.requestId !== id) return;
      clearTimeout(timer);
      on.off("message", onMsg);
      res(msg);
    };
    on.on("message", onMsg);
    on.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

async function ok(command: string, payload: Record<string, unknown> = {}, on: WebSocket = ws): Promise<Record<string, unknown>> {
  // show.start is refused until the engine has applied the load (state.engineNotLoaded).
  if (command === "show.start" && state.packageLoadStateVersion !== null) {
    assert.ok(await server.awaitApplied(state.packageLoadStateVersion, 30_000), "the engine applied show.load before show.start");
  }
  const r = await send(command, payload, on);
  assert.equal(r.status, "ok", `${command}: ${JSON.stringify(r)}`);
  return r;
}

function auditRecords(): Array<Record<string, unknown>> {
  if (!existsSync(auditPath)) return [];
  return readFileSync(auditPath, "utf8")
    .split("\n")
    .filter((l) => l.length > 0)
    .map((l) => JSON.parse(l) as Record<string, unknown>);
}

/** The engine's own log lines containing `needle` (its `directive` log runs at info). */
function engineLines(needle: string): number {
  return engineLog.join("").split(needle).length - 1;
}
const reloads = () => engineLines("show.resync: the package was reloaded");

/** The engine's last 80 log lines, for a failure's message. */
function engineTail(): string {
  return engineLog.join("").split("\n").slice(-80).join("\n");
}
const failedAttempts = () => engineLines("show.resync: the package did not load");

async function lastApplied(): Promise<number | null> {
  const res = await fetch(`http://127.0.0.1:${server.port}/nbe/v0.3/status`);
  const body = (await res.json()) as { renderNode?: { lastAppliedStateVersion?: number | null } };
  return body.renderNode?.lastAppliedStateVersion ?? null;
}

/**
 * Drop the engine's connection with the engine process still running: a
 * reconnect, so the resync arrives at the identity the engine already holds.
 * Resolves once the engine has registered again and applied that resync.
 *
 * R32: "applied that resync" is read against the version the resync was
 * stamped with at send time, never the control plane's current version. An
 * item end the engine reports moves the current version with no directive to
 * apply (an overdue item ends on the resync's receipt, SPEC v0.4.8 row 3), so
 * a wait for the current version could wait for one no directive carries:
 * sightings 3 to 5 ("sv 13, last applied 12"). `resync-witness.test.ts`
 * reproduces it deterministically.
 */
async function reconnect(): Promise<void> {
  const sentBefore = resyncs.stamped.length;
  for (const s of proxied) s.destroy();
  if ((await until(() => server.wsBridge.renderNodeCount() === 0, REPORT_MS)) === null) {
    throw new Error("the control plane never noticed the connection go");
  }
  if ((await until(() => server.wsBridge.renderNodeCount() === 1, REPORT_MS)) === null) {
    throw new Error(`the engine never reconnected:\n${engineLog.join("")}`);
  }
  // The handshake sends show.resync before the registration is visible
  // (server.ts: register, then sendResync, in one turn), so it is witnessed.
  const r = await awaitHandshakeResync({ witness: resyncs, since: sentBefore, lastApplied, current: () => state.stateVersion });
  if (r.resyncAt === undefined) throw new Error("the engine registered again, and no show.resync was sent to it");
  if (!r.applied) {
    // R32 (c), the user's ruling of 2026-10-26: the next sighting's log
    // carries the answer sighting 2's lacked. The engine's directive log
    // says whether the resync arrived, whether it reloaded the package (and
    // for which identity), and how long the reload's audio phase took.
    throw new Error(
      `the engine never applied its resync (sent at sv ${r.resyncAt}; last applied ${r.last}; ` +
        `the control plane now at sv ${r.current}; ${r.polls} reads); ` +
        `the engine's last log lines:\n${engineTail()}`,
    );
  }
}

/** Render registrations so far: every accepted render-role handshake. */
function renderRegistrations(): number {
  return auditRecords().filter((r) => r["kind"] === "auth" && r["outcome"] === "ok" && r["role"] === "render").length;
}

async function until(pred: () => boolean, ms: number): Promise<number | null> {
  const t0 = Date.now();
  while (Date.now() - t0 < ms) {
    if (pred()) return Date.now() - t0;
    await new Promise((r) => setTimeout(r, 25));
  }
  return null;
}

/** The first fresh engine report after tick `from` satisfying `want`, or the last one seen. */
async function engineReport(want: (d: Record<string, unknown>) => boolean, from: number): Promise<Record<string, unknown>> {
  const deadline = Date.now() + REPORT_MS;
  while (Date.now() < deadline) {
    const hit = ticks
      .slice(from)
      .map((t) => t["data"] as Record<string, unknown>)
      .find((d) => d?.["engineConnected"] === true && want(d));
    if (hit) return hit;
    await new Promise((r) => setTimeout(r, 50));
  }
  return (ticks.at(-1)?.["data"] as Record<string, unknown> | undefined) ?? {};
}

async function startEngine(): Promise<void> {
  engine = spawn(ENGINE_BIN, [], {
    env: {
      ...process.env,
      NBE_CP_URL: `ws://127.0.0.1:${proxyPort}/nbe/v0.3`,
      NBE_RENDER_TOKEN: RENDER,
      // The silent sink unless the environment asks for the device (the
      // device-audio design record, D7): a test never plays through, or
      // re-rates, the machine's speakers. A soak may set `device`.
      NBE_AUDIO_SINK: process.env.NBE_AUDIO_SINK ?? "null",
      NBE_HOUSE_RATE: "30",
      RUST_LOG: "warn,nbe_engine::directive=info",
      NO_COLOR: "1",
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  engine.stdout?.on("data", (b: Buffer) => engineLog.push(b.toString()));
  engine.stderr?.on("data", (b: Buffer) => engineLog.push(b.toString()));
  const registered = await until(() => server.wsBridge.renderNodeCount() === 1, REPORT_MS);
  if (registered === null) throw new Error(`engine never registered:\n${engineLog.join("")}`);
}

async function killEngine(): Promise<void> {
  engine?.kill("SIGKILL");
  const gone = await until(() => server.wsBridge.renderNodeCount() === 0, REPORT_MS);
  if (gone === null) throw new Error("the control plane never noticed the engine go");
}

function writePackage(): string {
  const dir = tempDir("nbe-package-reconcile-pkg-");
  mkdirSync(join(dir, "media"), { recursive: true });
  mkdirSync(join(dir, "rec"), { recursive: true });
  copyFileSync(join(REPO, "tests/fixtures/dress_show/media/fallback.png"), join(dir, "media", "fallback.png"));
  writeFileSync(
    join(dir, "manifest.json"),
    JSON.stringify({
      manifestVersion: "0.4",
      network: { id: "nbe", name: "Package reconcile" },
      show: {
        id: "show-package-reconcile",
        title: "Package reconcile",
        video: { width: 1920, height: 1080, frameRate: 30, colorSpace: "rec709" },
        audio: { sampleRate: 48000, loudnessTargetLufs: -16, truePeakDbtp: -1.5 },
        fallbackAssetId: "fallback",
        // The witness: only an engine that read this manifest measures it.
        outputs: { record: { directory: "rec" } },
      },
      qualityProfile: "consumer",
      assets: [{ id: "fallback", kind: "image", source: "media/fallback.png" }],
      scenes: [{ id: "SCN", elements: [{ id: "main", kind: "clip", z: 1, assetId: "fallback" }] }],
      rundown: { id: "R", items: [{ id: "A1", kind: "sceneRef", sceneRef: "SCN" }] },
      control: { bindings: [] },
    }),
  );
  return dir;
}

before(async () => {
  assert.ok(existsSync(ENGINE_BIN), `the engine binary must be built: ${ENGINE_BIN} (cargo build --release -p nbe-engine)`);
  state = new ControlPlaneState();
  auditPath = join(tempDir("nbe-package-reconcile-audit-"), "audit.jsonl");
  server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render" } },
    audit: new AuditLog(auditPath),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
  });
  resyncs = witnessResyncs(server.wsBridge);
  proxy = createServer((client) => {
    const upstream = connect(server.port, "127.0.0.1");
    proxied.add(client);
    proxied.add(upstream);
    client.pipe(upstream);
    upstream.pipe(client);
    const drop = () => {
      client.destroy();
      upstream.destroy();
      proxied.delete(client);
      proxied.delete(upstream);
    };
    for (const s of [client, upstream]) {
      s.on("error", drop);
      s.on("close", drop);
    }
  });
  await new Promise<void>((r) => proxy.listen(0, "127.0.0.1", () => r()));
  proxyPort = (proxy.address() as { port: number }).port;
  await startEngine();
  ws2 = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, {
    headers: { authorization: `Bearer ${ADMIN}`, "x-nbe-role": "admin" },
  });
  await new Promise<void>((res, rej) => {
    ws2.once("open", () => res());
    ws2.once("error", rej);
  });
  ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, {
    headers: { authorization: `Bearer ${ADMIN}`, "x-nbe-role": "admin" },
  });
  ws.on("message", (raw: Buffer) => {
    const frame = JSON.parse(raw.toString()) as Record<string, unknown>;
    if (frame["kind"] === "telemetry") ticks.push(frame);
  });
  await new Promise<void>((res, rej) => {
    ws.once("open", () => res());
    ws.once("error", rej);
  });
  await ok("system.telemetry.subscribe", { intervalMs: 500 });
  pkgDir = writePackage();
  const loaded = await ok("show.load", { packagePath: pkgDir });
  loadStateVersion = loaded["stateVersion"] as number;
  await ok("show.start", {});
  await ok("view.cut", { itemRef: "A1" });
});

after(async () => {
  engine?.kill("SIGKILL");
  ws?.close();
  ws2?.close();
  for (const s of proxied) s.destroy();
  proxy?.close();
  if (server) await server.close();
});

test("[v0.4.8 row 5] an engine restart mid-show reloads the package: the restarted engine measures the package's record target", async () => {
  // The snapshot names the package and the generation `show.load` applied at.
  const snap = state.resyncSnapshot() as Record<string, unknown>;
  assert.deepEqual(
    { packagePath: snap["packagePath"], packageLoadStateVersion: snap["packageLoadStateVersion"] },
    { packagePath: pkgDir, packageLoadStateVersion: loadStateVersion },
    "the resync carries the package and its load generation",
  );
  let from = ticks.length;
  const before = await engineReport((d) => (d["recordSpaceMib"] as number) > 0, from);
  assert.ok((before["recordSpaceMib"] as number) > 0, `precondition: the loaded engine measures the record target: ${JSON.stringify(before)}`);

  await killEngine();
  await startEngine();
  // Before the fix the restarted engine held no package: its report measured
  // nothing (0), for the rest of the show.
  from = ticks.length;
  const after = await engineReport((d) => (d["recordSpaceMib"] as number) > 0, from);
  assert.deepEqual(
    {
      reloaded: (after["recordSpaceMib"] as number) > 0,
      a1: state.itemStateOf("A1"),
      view: state.viewItem,
      slate: state.fallbackActive,
    },
    { reloaded: true, a1: "LIVE", view: "A1", slate: false },
    `the restarted engine reloaded the package and A1 stays on air: ${JSON.stringify(after)}`,
  );
});

test("[v0.4.8 row 5] a package that cannot load: A1 is reported missing, the slate is up, and the connection stays up", async () => {
  // The package disappears while the engine is away.
  await killEngine();
  const moved = `${pkgDir}.moved`;
  renameSync(pkgDir, moved);
  try {
    const registrationsBefore = renderRegistrations();
    const attemptsBefore = failedAttempts();
    const from = ticks.length;
    await startEngine();
    const missing = await until(() => state.itemStateOf("A1") === "MISSING", REPORT_MS);
    const report = await engineReport((d) => d["fallbackActive"] === true, from);
    // No storm: the connection stays up, and nothing re-registers.
    await new Promise((r) => setTimeout(r, STORM_WATCH_MS));
    assert.deepEqual(
      {
        a1: missing === null ? `never missing: ${state.itemStateOf("A1")}` : state.itemStateOf("A1"),
        controlPlaneSlate: state.fallbackActive,
        engineSlate: report["fallbackActive"],
        audited: auditRecords().some((r) => r["command"] === "engine:missing"),
        connected: server.wsBridge.renderNodeCount(),
        newRegistrations: renderRegistrations() - registrationsBefore,
        // The retry rule makes a load attempt on every resync at a failed
        // identity. One resync came, so one attempt: none between resyncs.
        loadAttempts: failedAttempts() - attemptsBefore,
      },
      { a1: "MISSING", controlPlaneSlate: true, engineSlate: true, audited: true, connected: 1, newRegistrations: 1, loadAttempts: 1 },
      "the failure surfaced as missing and the slate, on one connection that stayed up, with one load attempt",
    );
  } finally {
    renameSync(moved, pkgDir);
  }
});

test("[v0.4.8 row 5] the retry rule: once the path is fixed, a reconnect at the same identity heals it, with no stop/load/start and no engine restart", async () => {
  // Continues from the failure above: the package is back on disk (its
  // `finally`), the engine that failed to load it is still running and holds
  // nothing, and A1 is MISSING with the slate up.
  const pid = engine?.pid;
  let from = ticks.length;
  const holding = await engineReport(() => true, from);
  assert.deepEqual(
    { a1: state.itemStateOf("A1"), recordSpaceMib: holding["recordSpaceMib"] },
    { a1: "MISSING", recordSpaceMib: 0 },
    "precondition: the failed load left the engine holding no package",
  );
  const reloadsBefore = reloads();
  const registrationsBefore = renderRegistrations();
  await reconnect();
  from = ticks.length;
  const after = await engineReport((d) => (d["recordSpaceMib"] as number) > 0, from);
  // The operator's recovery for a MISSING item, with nothing reloaded by hand.
  await ok("item.reset", { itemId: "A1" });
  await ok("view.cut", { itemRef: "A1" });
  from = ticks.length;
  const onAir = await engineReport((d) => d["fallbackActive"] === false, from);
  assert.deepEqual(
    {
      reloadedAtTheSameIdentity: reloads() - reloadsBefore,
      reloaded: (after["recordSpaceMib"] as number) > 0,
      sameEngineProcess: engine?.pid === pid,
      newRegistrations: renderRegistrations() - registrationsBefore,
      generation: state.packageLoadStateVersion,
      a1: state.itemStateOf("A1"),
      controlPlaneSlate: state.fallbackActive,
      engineSlate: onAir["fallbackActive"],
    },
    {
      reloadedAtTheSameIdentity: 1,
      reloaded: true,
      sameEngineProcess: true,
      newRegistrations: 1,
      generation: loadStateVersion,
      a1: "LIVE",
      controlPlaneSlate: false,
      engineSlate: false,
    },
    "healed by one reload on the reconnect, at the identity of the original show.load",
  );
});

test("[v0.4.8 row 5] the generation is the version show.load is forwarded at, even when another connection's command is sent during its preflight", async () => {
  // PR #40's two-key pass: the generation was `ctx.stateVersion`, read before
  // the handler's await. A command on another connection that bumped while
  // the preflight ran left it one behind the forwarded directive's, and the
  // first reconnect after reloaded the package mid-show for nothing. Since
  // v0.4.44 row 8 (one command at a time) such a command waits for the
  // load's turn: nothing lands inside the load, the command runs on the
  // loaded show, and the generation is still the forwarded version.
  await ok("show.stop", {});
  let loaded: Record<string, unknown> = {};
  let sentInside = false;
  for (let attempt = 0; attempt < 3 && !sentInside; attempt++) {
    const versionBefore = state.stateVersion;
    const pending = send("show.load", { packagePath: DRESS, mode: "reload" });
    await new Promise((r) => setTimeout(r, 100));
    // Every accepted command bumps once, so an unchanged version means the
    // load has not made its change: its preflight is still running.
    sentInside = state.stateVersion === versionBefore;
    await ok("automation.hold", { hold: attempt % 2 === 0 }, ws2);
    loaded = await pending;
    assert.equal(loaded["status"], "ok", JSON.stringify(loaded));
  }
  assert.ok(sentInside, "precondition: the second connection's command was sent while the load's preflight ran");
  const rows = auditRecords();
  const loadRow = rows.find((r) => r["command"] === "show.load" && r["stateVersionAfter"] === loaded["stateVersion"]);
  const holdRows = rows.filter((r) => r["command"] === "automation.hold");
  const holdRow = holdRows[holdRows.length - 1];
  assert.deepEqual(
    {
      loadSpans: loadRow === undefined ? "no row" : (loadRow["stateVersionAfter"] as number) - (loadRow["stateVersionBefore"] as number),
      holdRanAfterTheLoad: holdRow !== undefined && (holdRow["stateVersionBefore"] as number) >= (loaded["stateVersion"] as number),
    },
    { loadSpans: 1, holdRanAfterTheLoad: true },
    "the other connection's command waited for the load's turn: nothing landed inside the load, and it ran on the loaded show (v0.4.44 row 8)",
  );
  const generation = state.packageLoadStateVersion;
  await ok("show.start", {});
  await ok("view.cut", { itemRef: "A1" });
  // The engine has applied everything, the forwarded show.load included.
  const deadline = Date.now() + 2 * REPORT_MS;
  while ((await lastApplied()) !== state.stateVersion) {
    assert.ok(Date.now() < deadline, "the engine never applied the load and the cut");
    await new Promise((r) => setTimeout(r, 25));
  }
  const reloadsBefore = reloads();
  await reconnect();
  await new Promise((r) => setTimeout(r, 500));
  assert.deepEqual(
    { generation, reloadsOnTheReconnect: reloads() - reloadsBefore, view: state.viewItem },
    { generation: loaded["stateVersion"], reloadsOnTheReconnect: 0, view: "A1" },
    "the recorded generation is the forwarded directive's, so the reconnect loads nothing",
  );
});
