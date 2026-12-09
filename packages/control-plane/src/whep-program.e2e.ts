//! SPEC §9.6.4, AC-20 (v0.4.42 row 5; build order B3a): the program over
//! WHEP behind a controller token, end to end, through real media servers.
//!
//! - MediaMTX runs the launcher's own config (`scripts/mediamtx-first-show.yml`)
//!   with its listeners moved to this test's ports, and its auth hook on the
//!   real control plane, as `scripts/nbe` runs it.
//! - ffmpeg publishes a test pattern to `live/first-show`, the stream's path.
//! - A second MediaMTX plays the remote viewer: its path `viewer` pulls
//!   `whep://<control plane's WHEP-only listener>/nbe/v0.3/whep/program` with
//!   a monitor's token (`whepBearerToken`). Its WebRTC client is a real one
//!   (offer, answer, ICE, DTLS, SRTP), so frames read back from it over RTSP
//!   crossed the whole path.
//!
//! Asserted: the viewer's first frames arrive, H.264 at the published size,
//! at least 2 s of them; the control plane audited a session opened by the
//! monitor's role; the same pull with an unknown token never opens one.
//! Reported: `WHEP_STARTUP_MS`, the viewer's start to its source ready (the
//! AC's "local start within 2 s" is the operator's on the LAN, batch 1).
//!
//! Needs MediaMTX (`NBE_MEDIAMTX_BIN`) and ffmpeg with libx264. Locally, from
//! packages/control-plane, run this file with node's test runner
//! (`node --import tsx --test`) and NBE_MEDIAMTX_BIN set to a MediaMTX binary.
//! (The file is not named here: CI's vocabulary check reads every line.)

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

import { AuditLog } from "./audit.js";
import { createControlPlaneServer, type ControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";

const REPO = resolve(import.meta.dirname, "../../..");
const FFMPEG = process.env.NBE_FFMPEG ?? "ffmpeg";
const MEDIAMTX = process.env.NBE_MEDIAMTX_BIN ?? "mediamtx";
const MONITOR = "monitor-token";
// The launcher's MediaMTX, moved off the shipped ports (and off the guest
// end-to-end's, so the two can share a runner).
const A_RTSP = 28554;
const A_WEBRTC = 28889;
// The viewer's MediaMTX: RTSP only, to read the pulled program back.
const B_RTSP = 38554;
const W = 320;
const H = 180;

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

let server: ControlPlaneServer;
let auditPath: string;
const procs: ChildProcess[] = [];
const logs = new Map<ChildProcess, string[]>();

function run(cmd: string, args: string[], env: NodeJS.ProcessEnv = {}): ChildProcess {
  const p = spawn(cmd, args, { stdio: ["ignore", "pipe", "pipe"], env: { ...process.env, ...env } });
  const log: string[] = [];
  p.stdout?.on("data", (b: Buffer) => log.push(b.toString()));
  p.stderr?.on("data", (b: Buffer) => log.push(b.toString()));
  procs.push(p);
  logs.set(p, log);
  return p;
}

async function waitLog(p: ChildProcess, re: RegExp, ms: number, what: string): Promise<number> {
  const t0 = Date.now();
  const deadline = t0 + ms;
  for (;;) {
    if (re.test(logs.get(p)!.join(""))) return Date.now() - t0;
    if (p.exitCode !== null || Date.now() > deadline) throw new Error(`${what} (exit ${p.exitCode}):\n${logs.get(p)!.join("")}`);
    await sleep(50);
  }
}

/** The shipped config with the named top-level keys set; a key not in the file fails here. */
function moveListeners(text: string, values: Record<string, string>): string {
  let out = text;
  for (const [k, v] of Object.entries(values)) {
    const re = new RegExp(`^${k}:.*$`, "m");
    if (!re.test(out)) throw new Error(`scripts/mediamtx-first-show.yml has no top-level ${k}`);
    out = out.replace(re, `${k}: ${v}`);
  }
  return out;
}

/** A viewer MediaMTX pulling the program through the control plane with `token`. */
function viewer(name: string, token: string, rtsp: number): ChildProcess {
  const dir = tempDir(`nbe-whep-viewer-${name}-`);
  const conf = join(dir, "viewer.yml");
  writeFileSync(
    conf,
    [
      "logLevel: info",
      "api: false",
      "metrics: false",
      "pprof: false",
      "playback: false",
      "rtmp: false",
      "hls: false",
      "webrtc: false",
      "srt: false",
      "moq: false",
      "rtsp: true",
      "rtspTransports: [tcp]",
      `rtspAddress: 127.0.0.1:${rtsp}`,
      `rtpAddress: 127.0.0.1:${rtsp + 2}`,
      `rtcpAddress: 127.0.0.1:${rtsp + 3}`,
      "paths:",
      "  viewer:",
      `    source: whep://127.0.0.1:${server.whepPort}/nbe/v0.3/whep/program`,
      `    whepBearerToken: "${token}"`,
      "",
    ].join("\n"),
  );
  return run(MEDIAMTX, [conf]);
}

function whepRows(): Record<string, unknown>[] {
  return readFileSync(auditPath, "utf8")
    .split("\n")
    .filter((l) => l.length > 0)
    .map((l) => JSON.parse(l) as Record<string, unknown>)
    .filter((r) => r["event"] === "whep.session");
}

before(async () => {
  assert.equal(spawnSync(MEDIAMTX, ["--version"]).status, 0, `MediaMTX must run: ${MEDIAMTX} (NBE_MEDIAMTX_BIN)`);
  const enc = spawnSync(FFMPEG, ["-hide_banner", "-encoders"]).stdout?.toString() ?? "";
  assert.ok(/\blibx264\b/.test(enc), `this ffmpeg must have libx264: ${FFMPEG}`);

  auditPath = join(tempDir("nbe-whep-e2e-audit-"), "audit.jsonl");
  server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { "admin-token": "admin", [MONITOR]: "monitor", "render-token": "render" } },
    audit: new AuditLog(auditPath),
    state: new ControlPlaneState(),
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
    whep: { mediaBase: `http://127.0.0.1:${A_WEBRTC}`, programPath: "live/first-show" },
    // The LAN's way in, on loopback here: the viewer reaches the program
    // through the listener that serves nothing else.
    whepListen: { host: "127.0.0.1", port: 0 },
  });

  const mtxDir = tempDir("nbe-whep-mediamtx-");
  const conf = join(mtxDir, "mediamtx.yml");
  writeFileSync(
    conf,
    moveListeners(readFileSync(join(REPO, "scripts/mediamtx-first-show.yml"), "utf8"), {
      rtpAddress: "127.0.0.1:28000",
      rtcpAddress: "127.0.0.1:28001",
      webrtcLocalUDPAddress: "127.0.0.1:28189",
    }),
  );
  const a = run(MEDIAMTX, [conf], {
    // scripts/nbe's set, in its form.
    MTX_AUTHHTTPADDRESS: `http://127.0.0.1:${server.port}/nbe/v0.3/media/auth`,
    MTX_RTMPADDRESS: "127.0.0.1:29351",
    MTX_RTSPADDRESS: `127.0.0.1:${A_RTSP}`,
    MTX_WEBRTCADDRESS: `127.0.0.1:${A_WEBRTC}`,
    MTX_WEBRTCALLOWORIGINS: `http://127.0.0.1:${A_WEBRTC}`,
  });
  await waitLog(a, /\[WebRTC\] listener opened|\[WebRTC\] started/, 15_000, "MediaMTX did not start");

  const pub = run(FFMPEG, [
    "-hide_banner",
    "-loglevel",
    "warning",
    "-re",
    "-f",
    "lavfi",
    "-i",
    `testsrc2=size=${W}x${H}:rate=30`,
    "-c:v",
    "libx264",
    "-preset",
    "ultrafast",
    "-tune",
    "zerolatency",
    "-profile:v",
    "baseline",
    "-pix_fmt",
    "yuv420p",
    "-g",
    "30",
    "-bf",
    "0",
    "-f",
    "rtsp",
    "-rtsp_transport",
    "tcp",
    `rtsp://127.0.0.1:${A_RTSP}/live/first-show`,
  ]);
  await waitLog(a, /is publishing to path 'live\/first-show'/, 15_000, `the test pattern never published (ffmpeg: ${logs.get(pub)!.join("")})`);
});

after(async () => {
  for (const p of procs) if (p.exitCode === null) p.kill("SIGTERM");
  await sleep(300);
  for (const p of procs) if (p.exitCode === null) p.kill("SIGKILL");
  await server?.close();
});

test("a remote viewer with a monitor's token pulls the program over WHEP through the control plane, and frames arrive", async () => {
  const t0 = Date.now();
  const v = viewer("ok", MONITOR, B_RTSP);
  await waitLog(v, /\[path viewer\] stream is available and online/, 20_000, "the viewer's WHEP source never became ready");
  const startupMs = Date.now() - t0;
  console.log(`WHEP_STARTUP_MS=${startupMs} (viewer start to source ready, loopback)`);
  assert.ok(startupMs < 10_000, `startup ${startupMs} ms`);

  // Two seconds of the program, read back from the viewer: decoded, counted.
  const read = spawnSync(
    FFMPEG,
    ["-hide_banner", "-rtsp_transport", "tcp", "-i", `rtsp://127.0.0.1:${B_RTSP}/viewer`, "-t", "2", "-f", "framemd5", "-"],
    { timeout: 20_000 },
  );
  const out = read.stdout?.toString() ?? "";
  const err = read.stderr?.toString() ?? "";
  const frames = out.split("\n").filter((l) => /^\d+,/.test(l)).length;
  assert.ok(frames >= 30, `expected at least 30 decoded frames, got ${frames}\n${err.slice(-2000)}`);
  assert.match(err, new RegExp(`Video: h264.*${W}x${H}`), "H.264 at the published size");

  const opened = whepRows().filter((r) => r["outcome"] === "ok" && r["reason"] === "session opened");
  assert.ok(opened.length >= 1, JSON.stringify(whepRows()));
  assert.equal(opened[0]!["role"], "monitor");
  assert.ok(!readFileSync(auditPath, "utf8").includes(MONITOR), "no token in the audit log");
  v.kill("SIGTERM");
});

test("the same pull with an unknown token is refused and never opens a session", async () => {
  const opened = () => whepRows().filter((r) => r["reason"] === "session opened").length;
  const before = opened();
  const v = viewer("bad", "not-a-token", B_RTSP + 10);
  // The audit row is the fact; MediaMTX's own wording varies by version.
  const deadline = Date.now() + 15_000;
  while (!whepRows().some((r) => r["outcome"] === "rejected" && r["reason"] === "not a controller token")) {
    if (Date.now() > deadline) throw new Error(`no refusal audited:\n${logs.get(v)!.join("")}`);
    await sleep(100);
  }
  await sleep(1000);
  assert.equal(opened(), before, "no session for an unknown token");
  assert.ok(!/\[path viewer\] stream is available and online/.test(logs.get(v)!.join("")), "the viewer never got the program");
  v.kill("SIGTERM");
});
