//! SPEC §9.6.4, AC-20 (v0.4.42 row 6; build order B3b): the Preview over
//! WHEP behind a controller token, end to end, from the real engine.
//!
//! - The real engine runs with `NBE_PREVIEW_PUBLISH` naming MediaMTX's RTMP
//!   listener (`nbe/preview`), as `scripts/nbe up --lan` sets it. It starts
//!   before MediaMTX does, so its publisher's redial is on the path too.
//! - MediaMTX runs the launcher's own config (`scripts/mediamtx-first-show.yml`)
//!   with its listeners moved to this test's ports, and its auth hook on the
//!   real control plane, as `scripts/nbe` runs it.
//! - A second MediaMTX plays the remote viewer: its path `viewer` pulls
//!   `whep://<control plane's WHEP-only listener>/nbe/v0.3/whep/preview` with
//!   a monitor's token. Frames read back from it over RTSP crossed the whole
//!   path: the engine's Preview, VideoToolbox, RTMP, MediaMTX, the control
//!   plane's token check, WebRTC.
//!
//! Asserted: the engine opened the publish; MediaMTX took it on the Preview's
//! path; the viewer's frames arrive, H.264 at the Preview's size (960x540), at
//! least 2 s of them, with no audio track; the control plane audited a
//! session on `/whep/preview` opened by the monitor's role.
//! Reported: `PREVIEW_WHEP_STARTUP_MS`.
//!
//! Needs the engine (`NBE_ENGINE_BIN`, default target/release/nbe-engine),
//! MediaMTX (`NBE_MEDIAMTX_BIN`) and ffmpeg. Locally:
//!   NBE_MEDIAMTX_BIN=/path/to/mediamtx node --import tsx --test src/whep-preview.e2e.ts

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

import { stack } from "./show-stop.harness.js";
import { tempDir } from "./test-tmp.js";

const REPO = resolve(import.meta.dirname, "../../..");
const FFMPEG = process.env.NBE_FFMPEG ?? "ffmpeg";
const MEDIAMTX = process.env.NBE_MEDIAMTX_BIN ?? "mediamtx";
const MONITOR = "monitor-token";
// The launcher's MediaMTX, moved off the shipped ports and off the program
// and guest end-to-ends' (the steps share a runner).
const A_RTMP = 29451;
const A_RTSP = 28654;
const A_WEBRTC = 28989;
// The viewer's MediaMTX: RTSP only, to read the pulled Preview back.
const B_RTSP = 38654;
const PREVIEW_PATH = "nbe/preview";

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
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

async function waitFor(what: string, ms: number, pred: () => boolean, detail: () => string): Promise<number> {
  const t0 = Date.now();
  while (!pred()) {
    if (Date.now() - t0 > ms) throw new Error(`${what}:\n${detail()}`);
    await sleep(50);
  }
  return Date.now() - t0;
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

test("a remote viewer with a monitor's token pulls the engine's Preview over WHEP through the control plane: video only, at the Preview's size", async (t) => {
  assert.equal(spawnSync(MEDIAMTX, ["--version"]).status, 0, `MediaMTX must run: ${MEDIAMTX} (NBE_MEDIAMTX_BIN)`);
  assert.equal(spawnSync(FFMPEG, ["-hide_banner", "-version"]).status, 0, `ffmpeg must run: ${FFMPEG}`);

  const s = await stack(
    { NBE_PREVIEW_PUBLISH: `rtmp://127.0.0.1:${A_RTMP}/${PREVIEW_PATH}` },
    {
      tokens: { [MONITOR]: "monitor" },
      whep: { mediaBase: `http://127.0.0.1:${A_WEBRTC}`, programPath: null, previewPath: PREVIEW_PATH },
      // The LAN's way in, on loopback here.
      whepListen: { host: "127.0.0.1", port: 0 },
    },
  );
  t.after(async () => {
    for (const p of procs) if (p.exitCode === null) p.kill("SIGTERM");
    await sleep(300);
    for (const p of procs) if (p.exitCode === null) p.kill("SIGKILL");
    await s.close();
  });
  const engineLog = () => s.log.join("\n");
  await waitFor("the engine never opened the Preview publish", 10_000, () => /preview publish ON/.test(engineLog()), engineLog);
  assert.ok(!/preview publish did not open/.test(engineLog()), engineLog());

  const conf = join(tempDir("nbe-whep-preview-mediamtx-"), "mediamtx.yml");
  writeFileSync(
    conf,
    moveListeners(readFileSync(join(REPO, "scripts/mediamtx-first-show.yml"), "utf8"), {
      rtpAddress: "127.0.0.1:28100",
      rtcpAddress: "127.0.0.1:28101",
      webrtcLocalUDPAddress: "127.0.0.1:28289",
    }),
  );
  const a = run(MEDIAMTX, [conf], {
    // scripts/nbe's set, in its form.
    MTX_AUTHHTTPADDRESS: `http://127.0.0.1:${s.server.port}/nbe/v0.3/media/auth`,
    MTX_RTMPADDRESS: `127.0.0.1:${A_RTMP}`,
    MTX_RTSPADDRESS: `127.0.0.1:${A_RTSP}`,
    MTX_WEBRTCADDRESS: `127.0.0.1:${A_WEBRTC}`,
    MTX_WEBRTCALLOWORIGINS: `http://127.0.0.1:${A_WEBRTC}`,
  });
  const aLog = () => logs.get(a)!.join("");
  // The engine dialed before MediaMTX listened: its publisher redials (at
  // worst once a second) and MediaMTX's hook admits an RTMP publish from here.
  await waitFor(
    "the engine's Preview never published to MediaMTX",
    20_000,
    () => new RegExp(`is publishing to path '${PREVIEW_PATH.replace("/", "\\/")}'`).test(aLog()),
    () => `${aLog()}\n--- engine ---\n${engineLog()}`,
  );

  const vconf = join(tempDir("nbe-whep-preview-viewer-"), "viewer.yml");
  writeFileSync(
    vconf,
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
      `rtspAddress: 127.0.0.1:${B_RTSP}`,
      `rtpAddress: 127.0.0.1:${B_RTSP + 2}`,
      `rtcpAddress: 127.0.0.1:${B_RTSP + 3}`,
      "paths:",
      "  viewer:",
      `    source: whep://127.0.0.1:${s.server.whepPort}/nbe/v0.3/whep/preview`,
      `    whepBearerToken: "${MONITOR}"`,
      "",
    ].join("\n"),
  );
  const t0 = Date.now();
  const v = run(MEDIAMTX, [vconf]);
  await waitFor(
    "the viewer's WHEP source never became ready",
    20_000,
    () => /\[path viewer\] stream is available and online/.test(logs.get(v)!.join("")),
    () => `${logs.get(v)!.join("")}\n--- media server ---\n${aLog()}`,
  );
  const startupMs = Date.now() - t0;
  console.log(`PREVIEW_WHEP_STARTUP_MS=${startupMs} (viewer start to source ready, loopback)`);

  // Two seconds of the Preview, read back from the viewer: decoded, counted.
  const read = spawnSync(
    FFMPEG,
    ["-hide_banner", "-rtsp_transport", "tcp", "-i", `rtsp://127.0.0.1:${B_RTSP}/viewer`, "-t", "2", "-f", "framemd5", "-"],
    { timeout: 20_000 },
  );
  const out = read.stdout?.toString() ?? "";
  const err = read.stderr?.toString() ?? "";
  const frames = out.split("\n").filter((l) => /^\d+,/.test(l)).length;
  assert.ok(frames >= 30, `expected at least 30 decoded frames, got ${frames}\n${err.slice(-2000)}`);
  assert.match(err, /Video: h264.*960x540/, "H.264 at the Preview's size");
  assert.ok(!/Audio:/.test(err), `video only: no audio track\n${err.slice(-2000)}`);

  const rows = readFileSync(s.auditPath, "utf8")
    .split("\n")
    .filter((l) => l.length > 0)
    .map((l) => JSON.parse(l) as Record<string, unknown>)
    .filter((r) => r["event"] === "whep.session");
  const opened = rows.filter(
    (r) => r["outcome"] === "ok" && r["reason"] === "session opened" && (r["detail"] as Record<string, unknown>)["path"] === "/nbe/v0.3/whep/preview",
  );
  assert.ok(opened.length >= 1, JSON.stringify(rows));
  assert.equal(opened[0]!["role"], "monitor");
  assert.ok(!readFileSync(s.auditPath, "utf8").includes(MONITOR), "no token in the audit log");
});
