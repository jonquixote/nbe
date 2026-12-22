//! SPEC v0.4.46 row 26: the engine's `audioLevels`, handed on as `levels` to
//! the clients that asked for them, and to no one else.

import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { test } from "node:test";
import { WebSocket } from "ws";
import { AuditLog } from "./audit.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";

const ADMIN = `admin-${randomUUID()}`;
const RENDER = `render-${randomUUID()}`;
const MONITOR = `monitor-${randomUUID()}`;

type Frame = Record<string, unknown>;

test("audioLevels reach the clients that asked, as they arrive, and no one else", { timeout: 20_000 }, async (t) => {
  const state = new ControlPlaneState();
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render", [MONITOR]: "monitor" } },
    audit: new AuditLog(join(tempDir("nbe-levels-"), "audit.jsonl")),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
  });
  t.after(() => server.close());
  const open = async (role: string, token: string): Promise<{ ws: WebSocket; levels: Frame[]; send: (command: string, payload: Frame) => Promise<Frame> }> => {
    const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, {
      headers: { authorization: `Bearer ${token}`, "x-nbe-role": role },
    });
    t.after(() => ws.terminate());
    const levels: Frame[] = [];
    const waiting = new Map<string, (f: Frame) => void>();
    ws.on("message", (buf: Buffer) => {
      const m = JSON.parse(buf.toString("utf8")) as Frame;
      if (m.kind === "levels") levels.push(m);
      if (typeof m.requestId === "string") waiting.get(m.requestId)?.(m);
    });
    await new Promise<void>((res, rej) => {
      ws.once("open", () => res());
      ws.once("error", rej);
    });
    const send = (command: string, payload: Frame): Promise<Frame> =>
      new Promise((res) => {
        const id = randomUUID();
        waiting.set(id, res);
        ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
      });
    return { ws, levels, send };
  };
  const engine = await open("render", RENDER);
  const asked = await open("admin", ADMIN);
  const ticksOnly = await open("monitor", MONITOR);
  assert.equal((await asked.send("system.telemetry.subscribe", { intervalMs: 60_000, levels: true })).status, "ok");
  assert.equal((await ticksOnly.send("system.telemetry.subscribe", { intervalMs: 60_000 })).status, "ok");

  // Each frame is handed on before the engine connection's next message is
  // answered, and each client's next answer comes after it: no waiting.
  const say = async (frame: Frame): Promise<void> => {
    const before = state.stateVersion;
    engine.ws.send(JSON.stringify(frame));
    assert.equal((await engine.send("system.status", {})).status, "error", "a render node commands nothing");
    assert.equal(state.stateVersion, before, "a level is no change of state");
    await asked.send("system.status", {});
    await ticksOnly.send("system.status", {});
  };
  await say({ v: "0.3", kind: "audioLevels", busPeakDbfs: { mic: -18.5, "guest:g1": -30 } });
  assert.deepEqual(asked.levels, [{ v: "0.3", kind: "levels", busPeakDbfs: { mic: -18.5, "guest:g1": -30 } }]);
  const masterSpectrumDb = Array.from({ length: 30 }, (_, i) => -60 + i);
  await say({ v: "0.3", kind: "audioLevels", busPeakDbfs: { mic: -18.5 }, masterSpectrumDb });
  assert.deepEqual(asked.levels.pop(), { v: "0.3", kind: "levels", busPeakDbfs: { mic: -18.5 }, masterSpectrumDb }, "and the spectrum, while there is one");
  assert.deepEqual(ticksOnly.levels, [], "a subscriber to the ticks alone gets the ticks alone");

  // From the render node only.
  asked.ws.send(JSON.stringify({ v: "0.3", kind: "audioLevels", busPeakDbfs: { mic: 0 } }));
  await asked.send("system.status", {});
  assert.equal(asked.levels.length, 1, "a client cannot put a level on the board");

  // Subscribed again without them, or not at all: they stop.
  assert.equal((await asked.send("system.telemetry.subscribe", { intervalMs: 60_000 })).status, "ok");
  await say({ v: "0.3", kind: "audioLevels", busPeakDbfs: { mic: -3 } });
  assert.equal(asked.levels.length, 1);
  assert.equal((await asked.send("system.telemetry.subscribe", { intervalMs: 60_000, levels: true })).status, "ok");
  assert.equal((await asked.send("system.telemetry.unsubscribe", {})).status, "ok");
  await say({ v: "0.3", kind: "audioLevels", busPeakDbfs: { mic: -3 } });
  assert.equal(asked.levels.length, 1);
});
