//! A local check of shows/first_show against the real engine (2026-12-01):
//! it loads, starts, takes every rundown item, plays every sound, and the
//! stop-sounds key stops the long bed. Then the local output targets: a take
//! recorded into the manifest's temp directory and stopped (the file must
//! grow and stay), and a stream published to MediaMTX on loopback
//! (scripts/mediamtx-first-show.yml, started here) and stopped (MediaMTX must
//! see the publish and its close). Not in CI (it is a show package's smoke
//! test, not a product test); run before a board session:
//!   NBE_MEDIAMTX_BIN=/path/to/mediamtx node --import tsx src/first-show.check.ts
//! (engine: $NBE_ENGINE_BIN, default target/release/nbe-engine; the null
//! audio sink: nothing plays through the speakers.)

import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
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
const MEDIAMTX = process.env.NBE_MEDIAMTX_BIN ?? "mediamtx";
const MTX_CONF = join(REPO, "scripts/mediamtx-first-show.yml");
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** The record directory's files and sizes (the manifest's absolute temp directory). */
function takes(dir: string): Map<string, number> {
  if (!existsSync(dir)) return new Map(); // before record.start, the engine has not made it yet
  return new Map(readdirSync(dir).map((f) => [f, statSync(join(dir, f)).size]));
}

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
  const outputs = (JSON.parse(readFileSync(join(SHOW, "manifest.json"), "utf8")) as { show: { outputs: { record: { directory: string }; stream: { url: string } } } }).show.outputs;
  const recordDir = outputs.record.directory;
  assert.ok(recordDir.startsWith("/tmp/"), `the first show records to a temp directory: ${recordDir}`);
  assert.ok(outputs.stream.url.startsWith("rtmp://127.0.0.1:"), "the first show streams to loopback only");
  // The operator's prep, as at the board: the parent only. The engine makes
  // the final directory itself and never a parent (2026-12-01): a missing
  // parent refuses record.start, and /tmp does not survive a reboot.
  mkdirSync(dirname(recordDir), { recursive: true });
  const mtxLog: string[] = [];
  // The shipped config asks the control plane on its default port (B0b,
  // SPEC §9.6.1); this check's control plane is on a free one, so the hook's
  // address moves with it. Nothing else in the file changes.
  const mtxConf = join(tempDir("nbe-first-show-mtx-"), "mediamtx.yml");
  writeFileSync(
    mtxConf,
    readFileSync(MTX_CONF, "utf8").replace(/^authHTTPAddress:.*$/m, `authHTTPAddress: http://127.0.0.1:${server.port}/nbe/v0.3/media/auth`),
  );
  const mtx: ChildProcess = spawn(MEDIAMTX, [mtxConf], { stdio: ["ignore", "pipe", "pipe"] });
  mtx.stdout?.on("data", (b: Buffer) => mtxLog.push(b.toString()));
  mtx.stderr?.on("data", (b: Buffer) => mtxLog.push(b.toString()));
  const mtxUp = Date.now() + 10_000;
  while (!mtxLog.join("").includes("[RTMP] started")) {
    if (mtx.exitCode !== null || Date.now() > mtxUp) throw (mtx.kill("SIGTERM"), new Error(`MediaMTX did not start (NBE_MEDIAMTX_BIN):\n${mtxLog.join("")}`));
    await sleep(100);
  }
  const log: string[] = [];
  const engine: ChildProcess = spawn(ENGINE_BIN, [], {
    env: { ...process.env, NBE_CP_URL: `ws://127.0.0.1:${server.port}/nbe/v0.3`, NBE_RENDER_TOKEN: RENDER, NBE_AUDIO_SINK: "null", NBE_HOUSE_RATE: "30", RUST_LOG: "warn" },
    stdio: ["ignore", "pipe", "pipe"],
  });
  engine.stdout?.on("data", (b: Buffer) => log.push(b.toString()));
  engine.stderr?.on("data", (b: Buffer) => log.push(b.toString()));
  const results: string[] = [];
  const failures: string[] = [];
  /** A result line; a false `ok` makes the check exit 1 after printing everything. */
  const note = (ok: boolean, line: string): void => {
    results.push(ok ? line : `${line}  <-- FAIL`);
    if (!ok) failures.push(line);
  };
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
      const ok = await server.awaitApplied(Number(r["stateVersion"]), 30_000);
      const refused = state.engineRefusals.get(command);
      assert.ok(ok, `the engine applied ${command}${refused ? ` (it refused: ${refused.code}: ${refused.reason})` : ""}`);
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
      note(on !== null, `take ${item}: ${on ? "on air" : "NOT reported"}`);
    }
    for (const sound of ["sting_news_open", "sting_breaking", "whoosh", "hit_soft", "bed_news"]) {
      await applied("soundboard.play", { assetId: sound });
      const up = await report((d) => sfx(d) > -40);
      note(up !== null, `play ${sound}: sfx bus ${up ? `${sfx(up).toFixed(1)} dBFS` : "SILENT"}`);
      if (sound !== "bed_news") await new Promise((r) => setTimeout(r, 2500));
    }
    await new Promise((r) => setTimeout(r, 2000));
    const bed = await report((d) => sfx(d) > -40, 2000);
    note(bed !== null, `bed_news after 2 s more: ${bed ? `${sfx(bed).toFixed(1)} dBFS (still playing)` : "silent"}`);
    await applied("soundboard.stopAll");
    const down = await report((d) => sfx(d) < -60, 4000);
    note(down !== null, `stopAll: sfx bus ${down ? `${sfx(down).toFixed(1)} dBFS (stopped)` : "STILL PLAYING"}`);

    // START REC / STOP REC: a real take in the temp directory, finalised by the stop.
    const before = takes(recordDir);
    await applied("record.start");
    const recShown = Date.now() + 10_000;
    while (state.publicRecord().state !== "recording" && Date.now() < recShown) await sleep(100);
    note(state.publicRecord().state === "recording", `record shown: ${state.publicRecord().state} (the engine reports its take)`);
    await sleep(3000);
    const during = takes(recordDir);
    const fresh = [...during.keys()].filter((f) => !before.has(f));
    note(fresh.length === 1, `record.start: ${fresh.length} new take(s) in ${recordDir}${fresh.length ? ` (${fresh.map((f) => `${f} ${during.get(f)} B`).join(", ")})` : ""}`);
    await applied("record.stop");
    await sleep(1000);
    const after = takes(recordDir);
    const grown = fresh.filter((f) => (after.get(f) ?? 0) > 0);
    note(state.recordState === "idle" && grown.length === 1, `record.stop: recordState ${state.recordState}; take(s) kept: ${grown.map((f) => `${f} ${after.get(f)} B`).join(", ") || "NONE"}`);
    await sleep(1000);
    const settled = takes(recordDir);
    const still = grown.every((f) => settled.get(f) === after.get(f));
    note(grown.length > 0 && still, `after stop: take ${still ? "no longer growing" : "STILL GROWING"}`);

    // START STREAM / STOP STREAM: a real publish to MediaMTX on loopback, closed by the stop.
    const mark = mtxLog.length;
    await applied("stream.start");
    const pubBy = Date.now() + 10_000;
    while (!mtxLog.slice(mark).join("").includes("is publishing to path 'live/first-show'") && Date.now() < pubBy) await sleep(100);
    const publishing = mtxLog.slice(mark).join("").includes("is publishing to path 'live/first-show'");
    const pubShown = Date.now() + 10_000;
    while (state.publicStream().state !== "live" && Date.now() < pubShown) await sleep(100);
    note(state.publicStream().state === "live", `stream shown: ${state.publicStream().state} (the engine reports its publisher live)`);
    note(publishing && state.streamState === "live", `stream.start: streamState ${state.streamState}; MediaMTX ${publishing ? "sees the publish on live/first-show" : "saw NO publish"}`);
    await sleep(3000);
    const mark2 = mtxLog.length;
    await applied("stream.stop");
    const closeBy = Date.now() + 10_000;
    const closed = () => /\[RTMP\] \[conn [^\]]+\] closed/.test(mtxLog.slice(mark2).join(""));
    while (!closed() && Date.now() < closeBy) await sleep(100);
    note(closed() && state.streamState === "idle", `stream.stop: streamState ${state.streamState}; MediaMTX ${closed() ? "saw the publisher close" : "saw NO close"}`);
    await applied("show.stop", {});
    const warn = log.join("").split("\n").filter((l) => / (WARN|ERROR) /.test(l) && !l.includes("audio runs silent"));
    note(warn.length === 0, `engine warnings/errors: ${warn.length}`);
    for (const w of warn.slice(0, 10)) results.push(`  ${w.replace(/\x1b\[[0-9;]*m/g, "").slice(0, 200)}`);
    ws.close();
  } finally {
    engine.kill("SIGTERM");
    mtx.kill("SIGTERM");
    await server.close();
  }
  for (const r of results) console.log(`first-show: ${r}`);
  if (failures.length > 0) throw new Error(`${failures.length} check(s) failed`);
}

main().then(
  () => process.exit(0),
  (err: unknown) => {
    console.error(`first-show: FAILED: ${String(err)}`);
    process.exit(1);
  },
);
