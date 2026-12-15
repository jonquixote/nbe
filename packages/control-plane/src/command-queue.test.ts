//! SPEC v0.4.44 row 8 (split-brain finding C5): one command at a time, across
//! every connection, first come first served; a command gives up its turn
//! before its reply waits on the render node (row 7).

import { test, afterEach } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { CommandQueue } from "./command-queue.js";
import { ControlPlaneState } from "./state.js";
import { createControlPlaneServer, type ControlPlaneServer, type ServerOptions } from "./server.js";
import { NO_PREFLIGHT } from "./test-preflight.js";
import { tempDir } from "./test-tmp.js";

const ADMIN = "admin-token-c5-queue";
const OPERATOR = "operator-token-c5-queue";
const RENDER = "render-token-c5-queue";

process.env.NBE_PREFLIGHT_TIMEOUT_MS ??= "5000";

let server: ControlPlaneServer | null = null;
let state: ControlPlaneState;
const sockets: WebSocket[] = [];

afterEach(async () => {
  for (const s of sockets.splice(0)) s.close();
  if (server) await server.close();
  server = null;
});

function makePackage(): string {
  const dir = tempDir("nbe-queue-");
  mkdirSync(join(dir, "media"), { recursive: true });
  for (const f of ["fallback", "A1", "B1"]) writeFileSync(join(dir, "media", `${f}.png`), "png");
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
        { id: "A1_still", kind: "image", source: "media/A1.png" },
        { id: "B1_still", kind: "image", source: "media/B1.png" },
      ],
      scenes: [
        { id: "SCN_A1", elements: [{ id: "a", kind: "clip", z: 1, assetId: "A1_still" }] },
        { id: "SCN_B1", elements: [{ id: "b", kind: "clip", z: 1, assetId: "B1_still" }] },
      ],
      rundown: {
        id: "R",
        items: [
          { id: "A1", kind: "sceneRef", sceneRef: "SCN_A1" },
          { id: "B1", kind: "sceneRef", sceneRef: "SCN_B1" },
        ],
      },
      control: { bindings: [] },
    }),
  );
  return dir;
}

async function start(extra: Partial<ServerOptions> = {}): Promise<void> {
  state = new ControlPlaneState();
  server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [OPERATOR]: "operator", [RENDER]: "render" } },
    audit: new AuditLog(join(tempDir("nbe-queue-audit-"), "audit.jsonl")),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
    ...extra,
  });
}

async function open(role: "admin" | "operator" | "render", token: string): Promise<WebSocket> {
  const ws = new WebSocket(`ws://127.0.0.1:${server!.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${token}`, "x-nbe-role": role } });
  sockets.push(ws);
  await new Promise<void>((res, rej) => {
    ws.once("open", () => res());
    ws.once("error", rej);
  });
  return ws;
}

type Reply = Record<string, unknown> & { status?: string; stateVersion?: number; data?: Record<string, unknown>; error?: { code: string; message: string } };

/** A command's reply, and when it came (performance.now()). */
function send(ws: WebSocket, command: string, payload: Record<string, unknown> = {}): Promise<Reply & { at: number }> {
  const id = randomUUID();
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`no response to ${command}`)), 15_000);
    const onMsg = (buf: Buffer) => {
      const msg = JSON.parse(buf.toString("utf8")) as Reply;
      if (msg["requestId"] !== id) return;
      clearTimeout(timer);
      ws.off("message", onMsg);
      resolve({ ...msg, at: performance.now() });
    };
    ws.on("message", onMsg);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

test("the queue: holders take turns in the order they asked, and a second release opens no later turn", async () => {
  const q = new CommandQueue();
  const order: string[] = [];
  const first = await q.acquire();
  const second = q.acquire().then((release) => {
    order.push("second");
    return release;
  });
  const third = q.acquire().then((release) => {
    order.push("third");
    return release;
  });
  await new Promise((r) => setTimeout(r, 10));
  assert.deepEqual(order, [], "nobody runs while the first holds its turn");
  first();
  const releaseSecond = await second;
  first(); // the first holder releasing again
  await new Promise((r) => setTimeout(r, 10));
  assert.deepEqual(order, ["second"], "the second holds its turn; the first's second release did not open the third's");
  releaseSecond();
  (await third)();
  assert.deepEqual(order, ["second", "third"]);
});

test("two connections' show.load at once: the second finds the first's package loaded, and a refusal gives up its turn", { skip: NO_PREFLIGHT }, async () => {
  await start({ acceptCommandsWithoutRenderNode: true });
  const a = await open("admin", ADMIN);
  const b = await open("admin", ADMIN);
  const [ra, rb] = await Promise.all([send(a, "show.load", { packagePath: makePackage() }), send(b, "show.load", { packagePath: makePackage() })]);
  const statuses = [ra.status, rb.status].sort();
  assert.deepEqual(statuses, ["error", "ok"], `one load, one refusal: ${JSON.stringify([ra, rb])}`);
  const refused = ra.status === "error" ? ra : rb;
  assert.equal(refused.error?.code, "E_FORBIDDEN_STATE");
  assert.match(refused.error?.message ?? "", /already loaded/);
  // The refused command gave its turn up: the next one runs.
  assert.equal((await send(b, "show.start", {})).status, "ok");
});

test("a command another connection sends while show.load's preflight runs waits for the load, and runs on the loaded show", { skip: NO_PREFLIGHT }, async () => {
  await start({ acceptCommandsWithoutRenderNode: true });
  const a = await open("admin", ADMIN);
  const b = await open("operator", OPERATOR);
  const load = send(a, "show.load", { packagePath: makePackage() });
  // The load's handler is in its preflight (a subprocess) once this arrives.
  await new Promise((r) => setTimeout(r, 5));
  const preview = send(b, "preview.set", { itemRef: "B1" });
  const [rl, rp] = await Promise.all([load, preview]);
  assert.equal(rl.status, "ok");
  assert.equal(rp.status, "ok", `preview.set ran after the load: ${JSON.stringify(rp)}`);
  assert.ok(rp.stateVersion! > rl.stateVersion!, "and after it, in stateVersion");
  assert.equal(state.previewItem, "B1");
});

test("a command's wait on the render node holds no other connection's turn (row 7's wait is outside the queue)", { skip: NO_PREFLIGHT }, async () => {
  await start({ commandOutcomeWaitMs: 1000 });
  // The render node acknowledges everything but view.ftb, which it never answers.
  const node = await open("render", RENDER);
  node.on("message", (buf: Buffer) => {
    const m = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (m["kind"] !== "directive" || m["command"] === "view.ftb") return;
    node.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: m["stateVersion"] }));
  });
  const a = await open("admin", ADMIN);
  const b = await open("operator", OPERATOR);
  const load = await send(a, "show.load", { packagePath: makePackage() });
  assert.equal(load.status, "ok");
  assert.ok(await server!.awaitApplied(Number(load.stateVersion), 5000), "the render node applied the load");
  assert.equal((await send(a, "show.start", {})).status, "ok");

  const t0 = performance.now();
  const ftb = send(a, "view.ftb", { on: true });
  await new Promise((r) => setTimeout(r, 20));
  const preview = await send(b, "preview.set", { itemRef: "B1" });
  assert.equal(preview.status, "ok");
  assert.equal(preview.data?.["applied"], true);
  assert.ok(preview.at - t0 < 700, `preview.set replied inside view.ftb's 1000 ms wait (${Math.round(preview.at - t0)} ms)`);
  const r = await ftb;
  assert.equal(r.status, "ok");
  assert.equal(r.data?.["applied"], false, "view.ftb went unconfirmed at its bound");
  assert.ok(preview.at < r.at, "and preview.set's reply came first");
});
