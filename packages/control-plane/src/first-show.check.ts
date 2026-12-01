//! A local check of shows/first_show against the real engine (2026-12-01):
//! it loads, starts, takes every rundown item, plays every sound, and the
//! stop-sounds key stops the long bed. Not in CI (it is a show package's
//! smoke test, not a product test); run before a board session:
//!   node --import tsx src/first-show.check.ts
//! (engine: $NBE_ENGINE_BIN, default target/release/nbe-engine; the null
//! audio sink: nothing plays through the speakers.)

import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { spawn, type ChildProcess } from "node:child_process";
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";

const ADMIN = "admin-token";
const RENDER = "render-token";
const REPO = resolve(import.meta.dirname, "../../..");
const SHOW = join(REPO, "shows/first_show");
const ENGINE_BIN = resolve(process.env.NBE_ENGINE_BIN ?? join(REPO, "target/release/nbe-engine"));

type Report = Record<string, unknown>;
const sfx = (d: Report): number => ((d["busPeakDbfs"] as Record<string, number> | undefined)?.["sfx"] ?? -120);

async function main(): Promise<void> {
  assert.ok(existsSync(ENGINE_BIN), `the engine binary must be built: ${ENGINE_BIN}`);
  const state = new ControlPlaneState();
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render" } },
    audit: new AuditLog(join(tempDir("nbe-first-show-audit-"), "audit.jsonl")),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
  });
  const log: string[] = [];
  const engine: ChildProcess = spawn(ENGINE_BIN, [], {
    env: { ...process.env, NBE_CP_URL: `ws://127.0.0.1:${server.port}/nbe/v0.3`, NBE_RENDER_TOKEN: RENDER, NBE_AUDIO_SINK: "null", NBE_HOUSE_RATE: "30", RUST_LOG: "warn" },
    stdio: ["ignore", "pipe", "pipe"],
  });
  engine.stdout?.on("data", (b: Buffer) => log.push(b.toString()));
  engine.stderr?.on("data", (b: Buffer) => log.push(b.toString()));
  const results: string[] = [];
  try {
    const deadline = Date.now() + 30_000;
    while (server.wsBridge.renderNodeCount() === 0) {
      if (engine.exitCode !== null || Date.now() > deadline) throw new Error(`engine never registered:\n${log.join("")}`);
      await new Promise((r) => setTimeout(r, 100));
    }
    const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${ADMIN}`, "x-nbe-role": "admin" } });
    const ticks: Report[] = [];
    ws.on("message", (raw: Buffer) => {
      const f = JSON.parse(raw.toString()) as Report;
      if (f["kind"] === "telemetry") ticks.push(f["data"] as Report);
    });
    await new Promise<void>((res, rej) => {
      ws.once("open", () => res());
      ws.once("error", rej);
    });
    const send = (command: string, payload: Report = {}): Promise<Report> =>
      new Promise((res, rej) => {
        const id = randomUUID();
        const t = setTimeout(() => rej(new Error(`no response to ${command}`)), 60_000);
        const on = (raw: Buffer) => {
          const m = JSON.parse(raw.toString()) as Report;
          if (m["requestId"] !== id) return;
          clearTimeout(t);
          ws.off("message", on);
          res(m);
        };
        ws.on("message", on);
        ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
      });
    const applied = async (command: string, payload: Report = {}): Promise<void> => {
      const r = await send(command, payload);
      assert.equal(r["status"], "ok", `${command}: ${JSON.stringify(r)}`);
      assert.ok(await server.awaitApplied(Number(r["stateVersion"]), 30_000), `the engine applied ${command}`);
    };
    const report = async (want: (d: Report) => boolean, ms = 5000): Promise<Report | null> => {
      const from = ticks.length;
      const end = Date.now() + ms;
      while (Date.now() < end) {
        const hit = ticks.slice(from).find((d) => d["engineConnected"] === true && want(d));
        if (hit) return hit;
        await new Promise((r) => setTimeout(r, 50));
      }
      return null;
    };

    assert.equal((await send("system.telemetry.subscribe", { intervalMs: 250 }))["status"], "ok");
    await applied("show.load", { packagePath: SHOW });
    results.push("load: applied by the engine");
    await applied("show.start", { startClock: true });
    for (const item of ["A1", "A2", "A3", "B1", "B2", "B3", "C1"]) {
      await applied("preview.set", { itemRef: item });
      await applied("view.take", { transition: "cut" });
      const on = await report((d) => d["viewItem"] === item || state.viewItem === item);
      results.push(`take ${item}: ${on ? "on air" : "NOT reported"}`);
    }
    for (const sound of ["sting_news_open", "sting_breaking", "whoosh", "hit_soft", "bed_news"]) {
      await applied("soundboard.play", { assetId: sound });
      const up = await report((d) => sfx(d) > -40);
      results.push(`play ${sound}: sfx bus ${up ? `${sfx(up).toFixed(1)} dBFS` : "SILENT"}`);
      if (sound !== "bed_news") await new Promise((r) => setTimeout(r, 2500));
    }
    await new Promise((r) => setTimeout(r, 2000));
    const bed = await report((d) => sfx(d) > -40, 2000);
    results.push(`bed_news after 2 s more: ${bed ? `${sfx(bed).toFixed(1)} dBFS (still playing)` : "silent"}`);
    await applied("soundboard.stopAll");
    const down = await report((d) => sfx(d) < -60, 4000);
    results.push(`stopAll: sfx bus ${down ? `${sfx(down).toFixed(1)} dBFS (stopped)` : "STILL PLAYING"}`);
    await applied("show.stop", {});
    const warn = log.join("").split("\n").filter((l) => / (WARN|ERROR) /.test(l) && !l.includes("audio runs silent"));
    results.push(`engine warnings/errors: ${warn.length}`);
    for (const w of warn.slice(0, 10)) results.push(`  ${w.replace(/\x1b\[[0-9;]*m/g, "").slice(0, 200)}`);
    ws.close();
  } finally {
    engine.kill("SIGTERM");
    await server.close();
  }
  for (const r of results) console.log(`first-show: ${r}`);
}

main().then(
  () => process.exit(0),
  (err: unknown) => {
    console.error(`first-show: FAILED: ${String(err)}`);
    process.exit(1);
  },
);
