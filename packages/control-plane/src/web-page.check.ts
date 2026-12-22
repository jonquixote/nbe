//! A local check of the web page element on real sites (v0.4.46 row 28): the
//! real engine, the real helper (`nbe-page`), the live show's Web page scene.
//! Each site is opened off the air, taken to air, and held there while the
//! engine's own ticks are read: frames dropped, the slowest frame's work, and
//! whether the slate ever covered it. A clip is filled; the helper is killed
//! on the air and must come back where the page was. Not in CI: it needs the
//! internet and a screen. The camera is synthetic, the audio sink null.
//!   NBE_ENGINE_BIN=... NBE_PAGE_BIN=... node --import tsx src/web-page.check.ts [out-dir]

import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { execFileSync, spawn } from "node:child_process";
import { cpSync, mkdirSync, writeFileSync } from "node:fs";
import { connect } from "node:net";
import { join, resolve } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";

const REPO = resolve(import.meta.dirname, "../../..");
const ENGINE = resolve(process.env.NBE_ENGINE_BIN ?? join(REPO, "target/release/nbe-engine"));
const PAGE = resolve(process.env.NBE_PAGE_BIN ?? join(REPO, "apps/nbe-macos/.build/debug/nbe-page"));
const VIEW_PORT = Number(process.env.NBE_VIEW_PORT ?? 19472);
const OUT = process.argv[2];
const SITES = (process.env.NBE_CHECK_SITES ?? "https://apnews.com https://www.bbc.com/news https://www.youtube.com/watch?v=aqz-KE-bpKQ").split(" ");
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
type Row = Record<string, unknown>;

async function main(): Promise<void> {
  const pkg = join(tempDir("nbe-web-page-check-"), "live_show");
  cpSync(join(REPO, "shows/live_show"), pkg, { recursive: true });
  if (OUT) mkdirSync(OUT, { recursive: true });
  const state = new ControlPlaneState();
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { admin: "admin", render: "render" } },
    audit: new AuditLog(join(tempDir("nbe-web-page-audit-"), "audit.jsonl")),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
  });
  const log: string[] = [];
  const engine = spawn(ENGINE, [], {
    env: {
      ...process.env, NBE_CP_URL: `ws://127.0.0.1:${server.port}/nbe/v0.3`, NBE_RENDER_TOKEN: "render", NBE_AUDIO_SINK: "null",
      NBE_HOUSE_RATE: "30", NBE_CAMERAS: "main=synthetic", NBE_PAGE_BIN: PAGE, NBE_VIEW_THUMBS: String(VIEW_PORT), RUST_LOG: "info",
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  for (const s of [engine.stdout, engine.stderr]) s.on("data", (b: Buffer) => log.push(b.toString()));
  let failed = 0;
  const note = (ok: boolean, line: string): void => {
    if (!ok) failed += 1;
    console.log(ok ? line : `${line}  <-- FAIL`);
  };
  try {
    for (let i = 0; server.wsBridge.renderNodeCount() === 0; i++) {
      if (engine.exitCode !== null || i > 300) throw new Error(`the engine never registered:\n${log.join("")}`);
      await sleep(100);
    }
    const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: "Bearer admin", "x-nbe-role": "admin" } });
    let ticks: Row[] = [];
    const answers = new Map<string, (r: Row) => void>();
    ws.on("message", (raw: Buffer) => {
      const f = JSON.parse(raw.toString()) as Row;
      if (f["kind"] === "telemetry") ticks.push(f["data"] as Row);
      else answers.get(String(f["requestId"]))?.(f);
    });
    await new Promise<void>((res, rej) => (ws.once("open", () => res()), ws.once("error", rej)));
    const run = async (command: string, payload: Row = {}): Promise<void> => {
      const id = randomUUID();
      const r = await new Promise<Row>((res) => (answers.set(id, res), ws.send(JSON.stringify({ v: "0.3", id, command, payload }))));
      assert.equal(r["status"], "ok", `${command}: ${JSON.stringify(r)}`);
      assert.ok(await server.awaitApplied(Number(r["stateVersion"]), 30_000), `the engine applied ${command}`);
    };

    const page = (): Row => ((ticks.at(-1)?.["browsers"] as Row[] | undefined) ?? [])[0] ?? {};
    const until = async (what: string, met: () => boolean, s = 30): Promise<boolean> => {
      for (let i = 0; i < s * 10; i++) {
        if (met()) return true;
        await sleep(100);
      }
      note(false, `waited ${s} s for ${what}: ${JSON.stringify(page())}`);
      return false;
    };
    const shot = async (name: string): Promise<void> => {
      if (!OUT) return;
      // A picture of the View, as the board gets it (`thumbs.rs`): the third
      // one, since the first is from before this connection.
      const one = 32 + 1920 * 1080 * 4;
      const got: Buffer[] = [];
      let bytes = 0;
      await new Promise<void>((res) => {
        const c = connect(VIEW_PORT, "127.0.0.1");
        const end = () => (c.destroy(), res());
        c.on("data", (b: Buffer) => (got.push(b), (bytes += b.length) >= 3 * one && end())).on("error", end).setTimeout(5000, end);
      });
      if (bytes < 3 * one) return note(false, `${name}: no picture of the View`);
      execFileSync(process.env.NBE_FFMPEG ?? "ffmpeg", ["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", "1920x1080", "-i", "-", "-frames:v", "1", "-q:v", "4", join(OUT, `${name}.jpg`)], {
        input: Buffer.concat(got).subarray(2 * one + 32, 3 * one),
        stdio: ["pipe", "ignore", "ignore"],
      });
    };
    /** `s` seconds on the air, in the engine's words. */
    const hold = async (name: string, s: number): Promise<void> => {
      const before = Number(ticks.at(-1)?.["droppedFramesTotal"] ?? 0);
      ticks = [];
      await sleep(s * 1000);
      const drops = Number(ticks.at(-1)?.["droppedFramesTotal"] ?? 0) - before;
      const work = Math.max(...ticks.map((t) => Number(t["frameWorkMsMax"] ?? -1)));
      const slate = ticks.some((t) => t["fallbackActive"] === true);
      const helper = execFileSync("/bin/ps", ["-axo", "%cpu,comm"]).toString().split("\n").filter((l) => /nbe-page|WebKit/.test(l)).reduce((n, l) => n + Number(l.trim().split(/\s+/)[0]), 0);
      note(drops === 0 && !slate, `${name}: ${s} s on air, ${drops} frames dropped, slowest frame ${work.toFixed(1)} ms, engine ${ticks.at(-1)?.["engineCpuPercent"]}% of a core, page about ${helper.toFixed(0)}%, slate ${slate}`);
      await shot(name.replace(/\W+/g, "-"));
    };

    const subscribed = randomUUID();
    ws.send(JSON.stringify({ v: "0.3", id: subscribed, command: "system.telemetry.subscribe", payload: { intervalMs: 500 } }));
    const take = async (itemRef: string): Promise<void> => (await run("preview.set", { itemRef }), await run("view.take", { transition: "mix", durationFrames: 15 }));
    await run("show.load", { packagePath: pkg });
    await run("show.start", { startClock: true });
    await take("A2");
    await hold("baseline, the host camera", 15);
    for (const url of SITES) {
      const t0 = Date.now();
      await run("browser.open", { browserId: "web", url });
      const site = new URL(url).hostname.replace("www.", "");
      await until(`${url} to open`, () => page()["state"] === "open" && page()["loading"] === false && String(page()["url"] ?? "").includes(site) && String(page()["title"] ?? "") !== "");
      console.log(`${url}: ready in ${((Date.now() - t0) / 1000).toFixed(1)} s as "${String(page()["title"])}"${page()["error"] ? `, ${String(page()["error"])}` : ""}`);
      await take("B4");
      await hold(new URL(url).hostname, 20);
      if (url.includes("youtube")) {
        await run("browser.control", { browserId: "web", action: "fill" });
        await until("the clip to fill", () => page()["filled"] === true, 10);
        await hold("the clip, filled", 30);
        const pid = execFileSync("/usr/bin/pgrep", ["-P", String(engine.pid), "nbe-page"]).toString().trim();
        process.kill(Number(pid), "SIGKILL");
        await until("the helper to come back", () => Number(page()["restarts"] ?? 0) >= 1 && page()["state"] === "open", 20);
        await until("the page again", () => String(page()["url"]).includes("youtube.com"));
        console.log(`the helper was killed on the air and came back at ${String(page()["url"])}`);
        await hold("after the restart", 10);
      }
      await take("A2");
    }
    await run("show.stop", { force: true }).catch((e: unknown) => note(false, String(e)));
    ws.close();
  } finally {
    engine.kill("SIGTERM");
    await sleep(1500);
    await server.close();
    if (OUT) writeFileSync(join(OUT, "engine.log"), log.join(""));
  }
  const left = execFileSync("/bin/ps", ["-axo", "comm"]).toString().split("\n").filter((l) => l.endsWith("nbe-page")).length;
  note(left === 0, `helpers left running: ${left}`);
  console.log(failed === 0 ? "web page check: PASS" : `web page check: ${failed} FAILED`);
  process.exit(failed === 0 ? 0 : 1);
}

void main();
