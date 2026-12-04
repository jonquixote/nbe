//! R34 through the real server (sighting 2, main's dress at 54c1434 on
//! 2026-12-04): two engine reports land between two of a subscriber's ticks,
//! the first carrying a stab's sfx peak. Every subscriber's next tick carries
//! that peak; before the fix, the second report overwrote it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { ControlPlaneState } from "./state.js";
import { createControlPlaneServer } from "./server.js";
import { tempDir } from "./test-tmp.js";

const ADMIN = `admin-${randomUUID()}`;
const RENDER = `render-${randomUUID()}`;

function report(sfx: number, frame: number): string {
  return JSON.stringify({
    v: "0.3",
    kind: "engineTelemetry",
    ts: Date.now(),
    masterClockFrame: frame,
    droppedFramesTotal: 0,
    renderGpuTimeMs: 1,
    decodeSessions: 0,
    vramUsedMib: 0,
    textureCacheUsedMib: 0,
    streamBufferMs: -1,
    recordSpaceMib: 50_000,
    masterClockDriftMs: 0,
    fallbackActive: false,
    degradationRung: 0,
    busPeakDbfs: { master: sfx, sfx },
  });
}

test("R34: two engine reports between ticks; each subscriber's next tick carries the first one's peak", { timeout: 20_000 }, async (t) => {
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render" } },
    audit: new AuditLog(join(tempDir("nbe-r34-"), "audit.jsonl")),
    state: new ControlPlaneState(),
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
  });
  t.after(() => server.close());
  const open = async (role: string, token: string): Promise<WebSocket> => {
    const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, {
      headers: { authorization: `Bearer ${token}`, "x-nbe-role": role },
    });
    t.after(() => ws.terminate());
    await new Promise<void>((res, rej) => {
      ws.once("open", () => res());
      ws.once("error", rej);
    });
    return ws;
  };
  const engine = await open("render", RENDER);
  engine.send(report(-120, 1));

  // Two subscribers, ticking every 400 ms.
  const ticks: Array<Array<{ frame: number; sfx: number | undefined }>> = [[], []];
  for (const i of [0, 1]) {
    const ws = await open("admin", ADMIN);
    ws.on("message", (buf: Buffer) => {
      const m = JSON.parse(buf.toString("utf8")) as { kind?: string; data?: { masterClockFrame: number; busPeakDbfs: Record<string, number> } };
      if (m.kind === "telemetry" && m.data) ticks[i]!.push({ frame: m.data.masterClockFrame, sfx: m.data.busPeakDbfs["sfx"] });
    });
    ws.send(JSON.stringify({ v: "0.3", id: randomUUID(), command: "system.telemetry.subscribe", payload: { intervalMs: 400 } }));
  }
  const settle = (n: number) => new Promise((r) => setTimeout(r, n));
  // Wait for each subscriber's first tick, then send the pair at once: both
  // land inside one interval.
  for (let i = 0; i < 100 && (ticks[0]!.length === 0 || ticks[1]!.length === 0); i++) await settle(20);
  engine.send(report(-20.74, 209));
  engine.send(report(-120, 239));
  for (let i = 0; i < 100 && !(ticks[0]!.some((x) => x.frame === 239) && ticks[1]!.some((x) => x.frame === 239)); i++) await settle(20);
  for (const i of [0, 1]) {
    // The first tick after the pair (at 239 when both landed inside one
    // interval, as on CI; at 209 if a tick fell between the two sends).
    const first = ticks[i]!.find((x) => x.frame >= 209);
    assert.ok(first, `subscriber ${i} ticked after the pair: ${JSON.stringify(ticks[i])}`);
    assert.equal(first.sfx, -20.74, `subscriber ${i}'s first tick after the pair carries the stab: ${JSON.stringify(ticks[i])}`);
  }
});
