//! show.start waits for the engine to have the show (2026-12-01, the user's
//! ruling: "A state that says RUNNING while the engine says STOPPED is a
//! lie the operator would act on").
//!
//! The engine acks show.load only once its render loop has synced the
//! package (#245/#248) and applies directives one at a time, so a show.start
//! accepted before that ack waits behind it: on CI for 1.3-6.4 s, while the
//! control plane already said RUNNING (recall e2e runs 46481813394,
//! 46630890151). Now, with a render node connected, show.start is refused
//! until the node has applied the load, and the operator's views say
//! LOADING meanwhile. With no render node connected nothing changes: a node
//! that joins later is sent the running show by its resync.
//!
//! The fake render node here acks the load late, as a slow package sync
//! does.

import { test, beforeEach, afterEach } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { ControlPlaneState } from "./state.js";
import { createControlPlaneServer, type ControlPlaneServer } from "./server.js";
import { NO_PREFLIGHT } from "./test-preflight.js";
import { tempDir } from "./test-tmp.js";

const ADMIN = "admin-token";
const RENDER = "render-token";

process.env.NBE_PREFLIGHT_TIMEOUT_MS ??= "5000";

let server: ControlPlaneServer;
let state: ControlPlaneState;
const sockets: WebSocket[] = [];

function makePackage(): string {
  const dir = tempDir("nbe-start-gate-");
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

beforeEach(async () => {
  state = new ControlPlaneState();
  server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render" } },
    audit: new AuditLog(join(tempDir("nbe-start-gate-audit-"), "audit.jsonl")),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
  });
});

afterEach(async () => {
  for (const s of sockets.splice(0)) s.close();
  if (server) await server.close();
});

async function open(role: "admin" | "render", token: string): Promise<WebSocket> {
  const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${token}`, "x-nbe-role": role } });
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

/**
 * A fake engine: acks its handshake resync at once, every other directive at
 * once too, except show.load, which it acks only when `release()` is called:
 * the render loop's package sync, as slow as the test wants.
 */
async function slowEngine(): Promise<{ ws: WebSocket; release: () => void; started: () => boolean }> {
  const ws = await open("render", RENDER);
  let held: unknown = null;
  let released = false;
  let start = false;
  const ack = (sv: unknown) => ws.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: sv }));
  ws.on("message", (buf: Buffer) => {
    const m = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (m["kind"] !== "directive") return;
    if (m["command"] === "show.load" && !released) {
      held = m["stateVersion"];
      return;
    }
    if (m["command"] === "show.start") start = true;
    ack(m["stateVersion"]);
  });
  // Applied state before the load, as an engine has after its handshake:
  // the gate compares versions, not "nothing applied yet".
  ack(state.stateVersion);
  assert.ok(await eventually(async () => ((await status())["renderNode"] as { lastAppliedStateVersion: number | null }).lastAppliedStateVersion === state.stateVersion));
  return {
    ws,
    release: () => {
      released = true;
      if (held !== null) ack(held);
    },
    started: () => start,
  };
}

async function status(): Promise<Record<string, unknown>> {
  const res = await fetch(`http://127.0.0.1:${server.port}/nbe/v0.3/status`);
  return (await res.json()) as Record<string, unknown>;
}

async function eventually(check: () => boolean | Promise<boolean>, reads = 300): Promise<boolean> {
  for (let i = 0; i < reads; i++) {
    if (await check()) return true;
    await new Promise((r) => setTimeout(r, 10));
  }
  return check();
}

test("a slow package sync: show.start is refused, and the show reads LOADING, until the engine has the load; then it starts", { skip: NO_PREFLIGHT }, async () => {
  const engine = await slowEngine();
  const admin = await open("admin", ADMIN);
  const load = await send(admin, "show.load", { packagePath: makePackage() });
  assert.equal(load["status"], "ok", JSON.stringify(load));

  const early = await send(admin, "show.start", {});
  assert.equal(early["status"], "error", "refused while the engine is still loading");
  const err = early["error"] as { code: string; message: string };
  assert.equal(err.code, "E_FORBIDDEN_STATE");
  assert.match(err.message, /the engine is still loading the show \(show\.load at stateVersion \d+; the engine has applied/);
  assert.equal(state.showState, "LOADED", "never RUNNING ahead of the engine");
  assert.equal(engine.started(), false, "no show.start reached the engine");
  assert.equal((await status())["showState"], "LOADING", "system.status says LOADING");
  const view = await send(admin, "show.getState", {});
  assert.equal((view["data"] as Record<string, unknown>)["showState"], "LOADING", "show.getState says LOADING");

  engine.release(); // the render loop synced the package
  assert.ok(await eventually(async () => (await status())["showState"] === "LOADED"), "LOADED once the engine has the load");
  const late = await send(admin, "show.start", {});
  assert.equal(late["status"], "ok", JSON.stringify(late));
  assert.equal(state.showState, "RUNNING");
  assert.ok(await eventually(() => engine.started()), "the engine got show.start");
});

test("an engine that acks the load at once: show.start goes through as before", { skip: NO_PREFLIGHT }, async () => {
  const engine = await slowEngine();
  engine.release();
  const admin = await open("admin", ADMIN);
  const load = await send(admin, "show.load", { packagePath: makePackage() });
  assert.ok(await server.awaitApplied(Number(load["stateVersion"]), 2000));
  assert.equal((await send(admin, "show.start", {}))["status"], "ok");
  assert.equal((await status())["showState"], "RUNNING");
});

test("no render node connected: show.start is not gated (a node that joins later is sent the running show by its resync)", { skip: NO_PREFLIGHT }, async () => {
  const admin = await open("admin", ADMIN);
  assert.equal((await send(admin, "show.load", { packagePath: makePackage() }))["status"], "ok");
  assert.equal((await status())["showState"], "LOADED", "nothing is loading: no LOADING without a node");
  assert.equal((await send(admin, "show.start", {}))["status"], "ok");
  assert.equal(state.showState, "RUNNING");
});
