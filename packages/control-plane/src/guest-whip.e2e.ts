//! PR D (sprint 2026-11-12) — a WHIP guest, end to end, on the spike's
//! design: MediaMTX (started here, on its own ports), an ffmpeg WHIP client
//! as the guest (a test pattern and a 1 kHz tone at -20 dBFS), the real
//! control plane and the real `nbe-engine` binary, whose guest session pulls
//! the guest over RTSP and publishes the guest's mix-minus return as Opus.
//!
//! What is asserted, on the wire and in the engine's own recording:
//! - the guest's picture is on air (decoded from the take, it moves);
//! - the guest's tone is in the program (the take's audio), next to the
//!   program's own 440 Hz (the synthetic camera's mic, `NBE_MICS`);
//! - the guest's return (read back from the media server over RTSP) carries
//!   the program's 440 Hz and not the guest's own 1 kHz (AC-18's mix-minus,
//!   at most -80 dBFS);
//! - when the guest leaves, the guest layer on the View is a lost live
//!   source: the fallback slate.
//!
//! Needs ffmpeg with its WHIP muxer, MediaMTX (`NBE_MEDIAMTX_BIN`), the engine
//! binary and a hardware H.264 encoder. Locally:
//!   NBE_MEDIAMTX_BIN=/path/to/mediamtx node --import tsx --test src/guest-whip.e2e.ts

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { createControlPlaneServer, type ControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { assertTakeTracks } from "./take-tracks.harness.js";
import { tempDir } from "./test-tmp.js";

const ADMIN = "admin-token";
const RENDER = "render-token";
const REPO = resolve(import.meta.dirname, "../../..");
const ENGINE_BIN = resolve(process.env.NBE_ENGINE_BIN ?? join(REPO, "target/release/nbe-engine"));
const FFMPEG = process.env.NBE_FFMPEG ?? "ffmpeg";
const MEDIAMTX = process.env.NBE_MEDIAMTX_BIN ?? "mediamtx";
const RTSP_PORT = 18554;
const WEBRTC_PORT = 18889;
/** The media server's API, where a dropped guest's call is ended (v0.4.46 row 81). */
const API_PORT = 18997;
const WHIP_URL = `http://127.0.0.1:${WEBRTC_PORT}/g1/whip`;
const APPLY_MS = 20_000;

/**
 * The shipped MediaMTX config with the named top-level keys set to these
 * values; every key named must be in the file, so a renamed listener fails
 * here rather than silently keeping its shipped port.
 */
function moveListeners(text: string, values: Record<string, string>): string {
  let out = text;
  for (const [k, v] of Object.entries(values)) {
    const re = new RegExp(`^${k}:.*$`, "m");
    if (!re.test(out)) throw new Error(`scripts/mediamtx-first-show.yml has no top-level ${k}`);
    out = out.replace(re, `${k}: ${v}`);
  }
  return out;
}
const W = 480;
const H = 270;

let server: ControlPlaneServer;
let state: ControlPlaneState;
let engine: ChildProcess;
let mediamtx: ChildProcess;
let guest: ChildProcess | null = null;
/** The guest's link (SPEC §9.6.1): its WHIP publish is admitted with it. */
let guestToken = "";
const engineLog: string[] = [];
const mtxLog: string[] = [];
const pubLog: string[] = [];
let ws: WebSocket;
const ticks: Array<{ at: number; data: Record<string, unknown> }> = [];
let recordDir = "";
let recording = "";
let returnPcm: Float32Array = new Float32Array(0);
/** When the soundboard stab was played (item 7): the meter is read before it. */
let stabAt = 0;
/** The soundboard stab's tone (item 7 of the ruling of 2026-11-15 17:30). */
const STAB_HZ = 2500;
let lostAfterLeave: boolean | null = null;
/** Item 7a: the engine's children after the guest joined and left again and again. */
let childrenAfterLeaves: Array<{ pid: number; stat: string; command: string }> | null = null;
/** Item 7c: the guest's ffmpeg children at the kill -9, and those still running after it. */
let killed: { children: number[]; survivors: number[]; goneMs: number } | null = null;
/** Row 81: a dropped guest who goes on sending, and the name waited for again: the frames that came in then. */
let framesOfTheDropped: { before: number; first: number; last: number; ticks: number; stillSending: boolean } | null = null;
/** Row 90: what the engine says of a guest who sends no picture. */
let heardAlone: { ageMs: number; level: number | null; said: boolean; name: string | undefined } | null = null;
/** Row 92: what the operator is told of a guest who joined while the host was on the View: the sound that arrives, and the sound the viewers have. */
let backstage: { arriving: number | null; heard: number | null } | null = null;
/** Row 94: the guest's own file beside the take, and what the engine said of it meanwhile. */
let ownFile = "";
let ownFileSaid: unknown = null;
/** Row 94: a take, and the guest's own file, of a time that they were backstage all through. */
let unheard: { take: string; own: string } | null = null;
let dropsAtStart = 0;
let dropsAtEnd = 0;
/** The take's window on the wall clock (ms), for the engine's dropped-frame lines in it. */
let dropsFromMs = 0;
let dropsToMs = 0;
let skipReason: string | null = null;

const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

/** The dress rehearsal's rule: a level or cadence claim about the reference
 *  machine, logged and skipped on a GitHub Actions runner. */
function normativeOnly(what: string, check: () => void): void {
  const ci = process.env["CI"] ?? "";
  const actions = process.env["GITHUB_ACTIONS"] ?? "";
  if (ci === "" && actions === "") return check();
  if (actions === "true") {
    console.log(`SKIP normative: ${what} — a GitHub Actions runner, not the reference machine (SPEC §0.3)`);
    return;
  }
  assert.fail(`refusing to skip "${what}" on an unidentified machine (CI=${ci}, GITHUB_ACTIONS=${actions})`);
}

function send(command: string, payload: Record<string, unknown> = {}): Promise<Record<string, unknown>> {
  const id = randomUUID();
  return new Promise((res, rej) => {
    const timer = setTimeout(() => rej(new Error(`no response to ${command}`)), 120_000);
    const onMsg = (buf: Buffer) => {
      const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
      if (msg.requestId !== id) return;
      clearTimeout(timer);
      ws.off("message", onMsg);
      res(msg);
    };
    ws.on("message", onMsg);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

async function applied(command: string, payload: Record<string, unknown> = {}): Promise<void> {
  const r = await send(command, payload);
  assert.equal(r.status, "ok", `${command}: ${JSON.stringify(r)}`);
  assert.ok(await server.awaitApplied((r["stateVersion"] ?? 0) as number, APPLY_MS), `the engine must apply ${command}`);
}

/** Wait until the latest fresh engine report satisfies `want`. */
async function until(what: string, ms: number, want: (d: Record<string, unknown>) => boolean): Promise<Record<string, unknown>> {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    const d = ticks.at(-1)?.data;
    if (d && d["engineConnected"] === true && want(d)) return d;
    await sleep(100);
  }
  guestContext(what);
  throw new Error(`timed out waiting for ${what}; last tick: ${JSON.stringify(ticks.at(-1)?.data?.["liveInputs"])}`);
}

/**
 * When the guest never arrives, what each side of the WHIP -> MediaMTX ->
 * RTSP -> engine chain said: the publisher's stderr and exit, MediaMTX's
 * log, and the engine's guest lines. Printed, never asserted.
 */
function guestContext(what: string): void {
  const strip = (t: string): string[] => t.replace(/\x1b\[[0-9;]*m/g, "").split("\n").filter((l) => l.trim() !== "");
  const eng = strip(engineLog.join("")).filter((l) => /guest|g1|rtsp|whip|18554|ffmpeg|live_input|live input/i.test(l));
  console.log(
    [
      `guest context (${what}):`,
      `publisher: pid ${guest?.pid ?? "-"}, exit ${guest?.exitCode ?? "running"}, signal ${guest?.signalCode ?? "-"}`,
      `publisher stderr (last 20):`,
      ...strip(pubLog.join("")).slice(-20),
      `MediaMTX WebRTC lines (last 20):`,
      ...strip(mtxLog.join("")).filter((l) => l.includes("[WebRTC]")).slice(-20),
      `MediaMTX (last 30):`,
      ...strip(mtxLog.join("")).slice(-30),
      `engine guest lines (${eng.length}, last 40):`,
      ...eng.slice(-40),
    ].join("\n"),
  );
}

function guestLine(d: Record<string, unknown>): Record<string, unknown> | undefined {
  return (d["liveInputs"] as Array<Record<string, unknown>> | undefined)?.find((l) => l["source"] === "guest:g1");
}

/** A WHIP publisher, as the guest's browser would be: a test pattern and a 1 kHz tone, or the tone alone. */
function publisher(seen = true): ChildProcess {
  const p = spawn(
    FFMPEG,
    [
      "-v", "error", "-re",
      ...(seen ? ["-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=30"] : []),
      "-f", "lavfi", "-i", "aevalsrc=0.1*sin(2*PI*1000*t):s=48000:c=stereo",
      "-t", "60",
      ...(seen ? ["-c:v", "libx264", "-profile:v", "baseline", "-tune", "zerolatency", "-bf", "0", "-g", "30", "-pix_fmt", "yuv420p", "-b:v", "2500k"] : []),
      "-c:a", "libopus", "-ar", "48000", "-ac", "2", "-b:a", "128k",
      "-authorization", guestToken,
      "-f", "whip", WHIP_URL,
    ],
    { stdio: ["ignore", "ignore", "pipe"] },
  );
  p.stderr?.on("data", (b: Buffer) => pubLog.push(b.toString()));
  return p;
}

/** How often the media server has said that g1 is sending. */
const callsIn = (): number => mtxLog.join("").split("is publishing to path 'g1'").length - 1;

/** The guest on a fresh invite, their call at the media server; the last one's page is closed. */
async function newCaller(seen = true): Promise<void> {
  guest?.kill("SIGKILL");
  guestToken = ((await send("guest.link", { guestId: "g1", maxUses: 1 }))["data"] as { token: string }).token;
  const before = callsIn();
  guest = publisher(seen);
  const by = Date.now() + 20_000;
  while (callsIn() === before) {
    if (Date.now() > by) {
      guestContext("the guest's call");
      throw new Error("the guest's call never reached the media server");
    }
    await sleep(50);
  }
}

/** The engine's direct children: pid, state, command line. */
function engineChildren(): Array<{ pid: number; stat: string; command: string }> {
  const out = spawnSync("ps", ["-A", "-o", "pid=,ppid=,stat=,command="]).stdout?.toString() ?? "";
  return out
    .split("\n")
    .map((l) => /^\s*(\d+)\s+(\d+)\s+(\S+)\s+(.*)$/.exec(l))
    .filter((m): m is RegExpExecArray => m !== null && Number(m[2]) === engine.pid)
    .map((m) => ({ pid: Number(m[1]), stat: m[3]!, command: m[4]! }));
}

/** Whether a pid is still running (signal 0). */
function alive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

function droppedNow(): number {
  return (ticks.at(-1)?.data["droppedFramesTotal"] ?? 0) as number;
}

function writePackage(): string {
  const dir = tempDir("nbe-guest-pkg-");
  mkdirSync(join(dir, "media"), { recursive: true });
  recordDir = join(dir, "record-out");
  mkdirSync(recordDir, { recursive: true });
  copyFileSync(join(REPO, "tests/fixtures/dress_show/media/fallback.png"), join(dir, "media", "fallback.png"));
  // A soundboard stab (item 7b): a 5 s tone at STAB_HZ, long enough to span
  // the 4 s the return is read for.
  const stab = spawnSync(FFMPEG, [
    "-v", "error", "-y", "-f", "lavfi", "-i", `sine=frequency=${STAB_HZ}:duration=5:sample_rate=48000`,
    "-ac", "2", join(dir, "media", "stab.wav"),
  ]);
  assert.equal(stab.status, 0, `the stab: ${stab.stderr?.toString()}`);
  writeFileSync(
    join(dir, "manifest.json"),
    JSON.stringify({
      manifestVersion: "0.4",
      network: { id: "nbe", name: "Guest" },
      show: {
        id: "show-guest",
        title: "WHIP guest",
        video: { width: 1920, height: 1080, frameRate: 30, colorSpace: "rec709" },
        audio: { sampleRate: 48000, loudnessTargetLufs: -16, truePeakDbtp: -1.5 },
        fallbackAssetId: "fallback",
        outputs: { record: { directory: recordDir } },
      },
      qualityProfile: "consumer",
      assets: [
        { id: "fallback", kind: "image", source: "media/fallback.png" },
        { id: "stab", kind: "audio", source: "media/stab.wav" },
      ],
      scenes: [
        {
          id: "SCN_G",
          elements: [
            { id: "guest", kind: "guest", z: 1, guestId: "g1" },
            // The program's own sound: the synthetic camera's mic (440 Hz).
            { id: "cam", kind: "camera", z: 2, cameraId: "main", transform: { x: 0.78, y: 0.04, w: 0.2, h: 0.2 } },
          ],
        },
        { id: "SCN_HOST", elements: [{ id: "alone", kind: "camera", z: 1, cameraId: "main" }] },
      ],
      rundown: { id: "R", items: [{ id: "G1", kind: "sceneRef", sceneRef: "SCN_G" }, { id: "HOST", kind: "sceneRef", sceneRef: "SCN_HOST" }] },
      control: { bindings: [] },
    }),
  );
  return dir;
}

function framesFrom(t: number, n: number, file = recording): Buffer[] {
  const r = spawnSync(
    FFMPEG,
    ["-v", "error", "-ss", t.toFixed(3), "-i", file, "-frames:v", String(n), "-vf", `fps=30,scale=${W}:${H}`, "-f", "rawvideo", "-pix_fmt", "rgb24", "-"],
    { maxBuffer: W * H * 3 * (n + 2) },
  );
  assert.equal(r.status, 0, `ffmpeg decode: ${r.stderr?.toString()}`);
  const size = W * H * 3;
  const out: Buffer[] = [];
  for (let i = 0; i + size <= r.stdout.length; i += size) out.push(r.stdout.subarray(i, i + size));
  return out;
}

/** The take that has come since `before`, and the file of the one guest who was there, called `name`. */
function newFiles(before: string[], name: string): { take: string; own: string } {
  const mp4s = readdirSync(recordDir).filter((f) => f.endsWith(".mp4") && !before.includes(f)).sort();
  const take = mp4s[0]?.replace(/\.mp4$/, "");
  assert.deepEqual(mp4s, [`${take}.mp4`, `${take}_${name}.mp4`], "one recording, and one of the guest");
  return { take: join(recordDir, mp4s[0]!), own: join(recordDir, mp4s[1]!) };
}

/** What ffprobe reads of a file's tracks. */
function streamsOf(file: string): Array<Record<string, unknown>> {
  const r = spawnSync(join(dirname(FFMPEG), "ffprobe"), ["-v", "error", "-show_streams", "-of", "json", file], { encoding: "utf8" });
  assert.equal(r.status, 0, `ffprobe: ${r.stderr}`);
  return (JSON.parse(r.stdout) as { streams: Array<Record<string, unknown>> }).streams;
}

/** Left-channel PCM, 48 kHz float, from a file or URL with extra input args: of a take the whole show's sound, or another of its tracks. */
function pcm(inputArgs: string[], extra: string[] = [], track = 0): Float32Array {
  const r = spawnSync(
    FFMPEG,
    ["-v", "error", ...inputArgs, ...extra, "-map", `0:a:${track}`, "-af", "pan=mono|c0=c0", "-ar", "48000", "-f", "f32le", "-"],
    { maxBuffer: 48_000 * 4 * 30, timeout: 30_000 },
  );
  assert.equal(r.status, 0, `ffmpeg audio: ${r.stderr?.toString()}`);
  return new Float32Array(r.stdout.buffer, r.stdout.byteOffset, Math.floor(r.stdout.length / 4));
}

/**
 * `pcm` without blocking, for a read through MediaMTX: MediaMTX asks this
 * process's control plane about every read (its auth hook, SPEC §9.6.1), so
 * a spawnSync here starves the hook it waits on and the read is refused 401.
 */
function pcmAsync(inputArgs: string[], extra: string[] = []): Promise<Float32Array> {
  return new Promise((res, rej) => {
    const p = spawn(
      FFMPEG,
      ["-v", "error", ...inputArgs, ...extra, "-map", "0:a", "-af", "pan=mono|c0=c0", "-ar", "48000", "-f", "f32le", "-"],
      { stdio: ["ignore", "pipe", "pipe"] },
    );
    const out: Buffer[] = [];
    let err = "";
    p.stdout.on("data", (b: Buffer) => out.push(b));
    p.stderr.on("data", (b: Buffer) => (err += b.toString()));
    const timer = setTimeout(() => p.kill("SIGKILL"), 30_000);
    p.on("close", (code) => {
      clearTimeout(timer);
      if (code !== 0) return rej(new Error(`ffmpeg audio: ${err}`));
      const buf = Buffer.concat(out);
      const n = Math.floor(buf.length / 4);
      res(new Float32Array(buf.buffer.slice(buf.byteOffset, buf.byteOffset + n * 4)));
    });
  });
}

function toneDbfs(x: Float32Array, f: number): number {
  const k = 2 * Math.cos((2 * Math.PI * f) / 48_000);
  let s1 = 0, s2 = 0;
  for (const v of x) {
    const s0 = v + k * s1 - s2;
    s2 = s1;
    s1 = s0;
  }
  const amp = (2 * Math.sqrt(Math.max(s1 * s1 + s2 * s2 - k * s1 * s2, 0))) / Math.max(x.length, 1);
  return amp > 0 ? 20 * Math.log10(amp) : -Infinity;
}

/** Pixels whose RGB moved by more than 60 between two frames, in the guest's part of the picture. */
function changedInGuest(a: Buffer, b: Buffer): number {
  let n = 0;
  for (let y = Math.floor(0.3 * H); y < Math.floor(0.95 * H); y++) {
    for (let x = 0; x < Math.floor(0.7 * W); x++) {
      const i = (y * W + x) * 3;
      if (Math.abs(a[i]! - b[i]!) + Math.abs(a[i + 1]! - b[i + 1]!) + Math.abs(a[i + 2]! - b[i + 2]!) > 60) n++;
    }
  }
  return n;
}

before(async () => {
  assert.ok(existsSync(ENGINE_BIN), `the engine binary must be built: ${ENGINE_BIN}`);
  assert.equal(spawnSync(FFMPEG, ["-version"]).status, 0, `ffmpeg must be on PATH (or NBE_FFMPEG)`);
  const muxers = spawnSync(FFMPEG, ["-hide_banner", "-muxers"]).stdout?.toString() ?? "";
  assert.ok(/\bwhip\b/.test(muxers), "this ffmpeg must have its WHIP muxer");
  assert.equal(spawnSync(MEDIAMTX, ["--version"]).status, 0, `MediaMTX must run: ${MEDIAMTX} (NBE_MEDIAMTX_BIN)`);

  // The control plane first: MediaMTX asks it about every publish and
  // read (its auth hook, `/nbe/v0.3/media/auth`; SPEC §9.6.1).
  state = new ControlPlaneState();
  server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render" } },
    audit: new AuditLog(join(tempDir("nbe-guest-audit-"), "audit.jsonl")),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
    mediaApi: `http://127.0.0.1:${API_PORT}`,
  });

  // MediaMTX runs the launcher's own config (scripts/mediamtx-first-show.yml;
  // build order B0, 2026-12-09) with only its listeners moved to this
  // test's ports, so this end-to-end proves the shipped file carries a
  // guest: RTSP over TCP, WebRTC, every listener on 127.0.0.1. The auth hook
  // and the four listeners scripts/nbe moves are moved the way it moves
  // them, as MTX_ overrides of the file, so this run also proves the
  // MediaMTX in use takes them (a hook left on the file's 8462 refuses the
  // guest; an RTSP address left on 8554 starves the engine). Loopback
  // matters here too: with every interface offered, the publisher's DTLS
  // handshake timed out in 8 of 47 local runs (2026-12-01); a non-loopback
  // candidate taken first is the suspected cause, not a confirmed one.
  const mtxDir = tempDir("nbe-mediamtx-");
  const conf = join(mtxDir, "mediamtx.yml");
  writeFileSync(
    conf,
    moveListeners(readFileSync(join(REPO, "scripts/mediamtx-first-show.yml"), "utf8"), {
      rtpAddress: "127.0.0.1:18000",
      rtcpAddress: "127.0.0.1:18001",
      webrtcLocalUDPAddress: "127.0.0.1:18189",
    }),
  );
  mediamtx = spawn(MEDIAMTX, [conf], {
    stdio: ["ignore", "pipe", "pipe"],
    env: {
      ...process.env,
      // scripts/nbe's set, in its form.
      MTX_AUTHHTTPADDRESS: `http://127.0.0.1:${server.port}/nbe/v0.3/media/auth`,
      MTX_RTMPADDRESS: "127.0.0.1:19351",
      MTX_RTSPADDRESS: `127.0.0.1:${RTSP_PORT}`,
      MTX_WEBRTCADDRESS: `127.0.0.1:${WEBRTC_PORT}`,
      MTX_WEBRTCALLOWORIGINS: `http://127.0.0.1:${WEBRTC_PORT}`,
      MTX_API: "yes",
      MTX_APIADDRESS: `127.0.0.1:${API_PORT}`,
    },
  });
  mediamtx.stdout?.on("data", (b: Buffer) => mtxLog.push(b.toString()));
  mediamtx.stderr?.on("data", (b: Buffer) => mtxLog.push(b.toString()));
  const mtxDeadline = Date.now() + 15_000;
  while (!mtxLog.join("").includes("[WebRTC] started")) {
    if (mediamtx.exitCode !== null || Date.now() > mtxDeadline) throw new Error(`MediaMTX did not start:\n${mtxLog.join("")}`);
    await sleep(100);
  }

  engine = spawn(ENGINE_BIN, [], {
    env: {
      ...process.env,
      NBE_CP_URL: `ws://127.0.0.1:${server.port}/nbe/v0.3`,
      NBE_RENDER_TOKEN: RENDER,
      NBE_AUDIO_SINK: process.env.NBE_AUDIO_SINK ?? "null",
      NBE_HOUSE_RATE: "30",
      NBE_CAMERAS: "main=synthetic",
      NBE_MICS: "main=synthetic:440",
      NBE_MEDIA_SERVER: "127.0.0.1",
      NBE_MEDIA_RTSP_PORT: String(RTSP_PORT),
      NBE_FFMPEG: FFMPEG,
      RUST_LOG: process.env.RUST_LOG ?? "info",
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  engine.stdout?.on("data", (b: Buffer) => engineLog.push(b.toString()));
  engine.stderr?.on("data", (b: Buffer) => engineLog.push(b.toString()));
  const deadline = Date.now() + 30_000;
  while (server.wsBridge.renderNodeCount() === 0) {
    if (engine.exitCode !== null || Date.now() > deadline) throw new Error(`engine never registered:\n${engineLog.join("")}`);
    await sleep(100);
  }
  ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, {
    headers: { authorization: `Bearer ${ADMIN}`, "x-nbe-role": "admin" },
  });
  ws.on("message", (raw: Buffer) => {
    const frame = JSON.parse(raw.toString()) as Record<string, unknown>;
    if (frame["kind"] === "telemetry") ticks.push({ at: Date.now(), data: frame["data"] as Record<string, unknown> });
  });
  await new Promise<void>((res, rej) => {
    ws.once("open", () => res());
    ws.once("error", rej);
  });
  assert.equal((await send("system.telemetry.subscribe", { intervalMs: 250 })).status, "ok");

  // The guest's link (SPEC §9.6.1, B0): the media server admits a WHIP
  // publish only with it. A publish with no token, or with a revoked link,
  // is refused 401 before any media flows.
  const whipStatus = (token: string | null): Promise<number> =>
    fetch(WHIP_URL, {
      method: "POST",
      headers: { "content-type": "application/sdp", ...(token === null ? {} : { authorization: `Bearer ${token}` }) },
      body: "v=0\r\n",
    }).then((r) => r.status);
  const revoked = (await send("guest.link", { guestId: "g1" }))["data"] as { jti: string; token: string };
  assert.equal((await send("guest.revokeLink", { jti: revoked.jti }))["status"], "ok");
  assert.equal(await whipStatus(null), 401, "a WHIP publish with no link is refused");
  assert.equal(await whipStatus(revoked.token), 401, "a revoked link is refused");
  // A browser on the media server's own publish page has no Bearer header:
  // it signs in with a user name and the link as its password (v0.4.45 row
  // 5). Admitted, it is refused only for this probe's junk offer (not 401); a
  // password that is no link is 401. Its own one-use link: an admission
  // spends a use.
  const basicStatus = (password: string): Promise<number> =>
    fetch(WHIP_URL, {
      method: "POST",
      headers: { "content-type": "application/sdp", authorization: `Basic ${Buffer.from(`guest:${password}`).toString("base64")}` },
      body: "v=0\r\n",
    }).then((r) => r.status);
  const asPassword = (await send("guest.link", { guestId: "g1", maxUses: 1 }))["data"] as { token: string };
  assert.equal(await basicStatus("not-a-link"), 401, "a password that is not a link is refused");
  assert.notEqual(await basicStatus(asPassword.token), 401, "the link as the publish page's password is admitted");
  // The publish page itself, as a browser loads it: with no credentials the
  // media server asks for them (the browser's sign-in prompt); with the link
  // as the password it serves the page. Every page load spends a use, as the
  // offer does: the operating board mints its links with LINK_USES_MAX.
  {
    const page = WHIP_URL.replace(/whip$/, "publish");
    const two = (await send("guest.link", { guestId: "g1", maxUses: 2 }))["data"] as { token: string };
    const basic = `Basic ${Buffer.from(`guest:${two.token}`).toString("base64")}`;
    const bare = await fetch(page);
    await bare.text();
    assert.equal(bare.status, 401, "no credentials: the page is refused");
    assert.match(bare.headers.get("www-authenticate") ?? "", /^Basic /, "and the browser is asked to sign in");
    for (const n of [1, 2]) {
      const r = await fetch(page, { headers: { authorization: basic } });
      assert.equal(r.status, 200, `page load ${n} with the link as the password`);
      assert.match(await r.text(), /whip/i, "the publish page");
    }
    const third = await fetch(page, { headers: { authorization: basic } });
    await third.text();
    assert.equal(third.status, 401, "a two-use link admits two page loads, not three");
  }
  const link = await send("guest.link", { guestId: "g1", maxUses: 10 });
  assert.equal(link["status"], "ok", JSON.stringify(link));
  guestToken = (link["data"] as { token: string }).token;

  // The guest: a WHIP publisher, as the browser would be.
  guest = publisher();

  await applied("show.load", { packagePath: writePackage() });
  await applied("show.start", { startClock: true });
  await applied("guest.connect", { guestId: "g1", whipUrl: WHIP_URL });
  await applied("preview.set", { itemRef: "G1" });
  // On air before the first picture, as this file has always measured it. The
  // scene is the guest alone, so v0.4.46 row 73 asks whether that is meant.
  await applied("view.take", { transition: "cut", anyway: true });
  await until("the guest's frames", 20_000, (d) => ((guestLine(d)?.["framesIn"] as number) ?? 0) > 60);
  await sleep(500);

  const rec = await send("record.start", {});
  assert.equal(rec.status, "ok");
  if (!(await server.awaitApplied((rec["stateVersion"] ?? 0) as number, APPLY_MS))) {
    assert.ok(engineLog.some((l) => l.includes("E_NO_HARDWARE_ENCODER")), "record.start: no ack and no encoder refusal");
    skipReason = "no hardware H.264 encoder on this machine";
    return;
  }
  dropsAtStart = droppedNow();
  dropsFromMs = Date.now();
  // The guest's return, read back from the media server while the take runs.
  // A return that never reaches the server fails the AC-18 test, not the file.
  // Item 7b: a soundboard stab on the program's sfx bus, played just before
  // the return is read, so the 4 s read spans it. The meter is read from the
  // ticks before it (item 7a).
  stabAt = Date.now();
  await applied("soundboard.play", { assetId: "stab" });
  try {
    returnPcm = await pcmAsync(["-rtsp_transport", "tcp", "-i", `rtsp://127.0.0.1:${RTSP_PORT}/g1-return`], ["-t", "4"]);
  } catch (e) {
    console.log(`guest e2e: the return could not be read: ${String(e).slice(0, 300)}`);
  }
  await sleep(1000);
  ownFileSaid = ticks.at(-1)!.data["recordTake"];
  dropsAtEnd = droppedNow();
  dropsToMs = Date.now();

  // The guest leaves.
  guest.kill("SIGKILL");
  guest = null;
  // The slate, AND the engine's own line saying the guest's layer is what
  // was lost: a slate engaged by anything else (the watchdog under load)
  // must not pass for the guest's loss.
  const ANSI = /\x1b\[[0-9;]*m/g;
  const lostLine = () =>
    engineLog
      .join("")
      .replace(ANSI, "")
      .split("\n")
      .some((l) => l.includes("live source lost on the View") && l.includes("guest:g1"));
  try {
    await until("the slate after the guest left", 8_000, (d) => d["fallbackActive"] === true && lostLine());
    lostAfterLeave = true;
  } catch {
    lostAfterLeave = false;
  }
  await sleep(500);
  const stop = await send("record.stop", {});
  assert.equal(stop.status, "ok");
  assert.ok(await server.awaitApplied((stop["stateVersion"] ?? 0) as number, 60_000), "record.stop applied");
  await applied("guest.disconnect", { guestId: "g1" });
  const { take, own } = newFiles([], "Guest");
  recording = take;
  ownFile = own;
  const keep = process.env.NBE_GUEST_E2E_KEEP;
  if (keep) copyFileSync(recording, keep);
  console.log(`guest e2e: View drops during the take ${dropsAtStart} -> ${dropsAtEnd}; guest line ${JSON.stringify(guestLine(ticks.at(-1)?.data ?? {}))}`);

  // Row 81: the guest is dropped, and goes on sending: this caller never
  // notices that its call was ended, as a page that ignores it would not.
  // Then the name is waited for again, on an invite nobody has used.
  await newCaller();
  await applied("guest.connect", { guestId: "g1", whipUrl: WHIP_URL });
  await until("the frames of a guest who is dropped next", 20_000, (d) => ((guestLine(d)?.["framesIn"] as number) ?? 0) > 30);
  const before = guestLine(ticks.at(-1)!.data)!["framesIn"] as number;
  await applied("guest.disconnect", { guestId: "g1" });
  await sleep(1000);
  await applied("guest.connect", { guestId: "g1", whipUrl: WHIP_URL });
  await sleep(500);
  const from = ticks.length;
  await sleep(4000);
  const seen = ticks.slice(from).map((k) => (guestLine(k.data)?.["framesIn"] as number | undefined) ?? 0);
  const caller = guest as ChildProcess | null;
  framesOfTheDropped = { before, first: seen[0] ?? -1, last: seen.at(-1) ?? -1, ticks: seen.length, stillSending: caller?.exitCode === null && caller.signalCode === null };
  console.log(`guest e2e: a dropped guest who goes on sending: ${JSON.stringify(framesOfTheDropped)}`);
  await applied("guest.disconnect", { guestId: "g1" });

  // Row 90: a guest with no camera sends their sound alone, and is here all
  // the same, by their name, which may change meanwhile.
  const level = (d: Record<string, unknown>, bus: string) => ((d["busPeakDbfs"] as Record<string, number | null> | undefined) ?? {})[bus] ?? null;
  await applied("view.cut", { itemRef: "HOST" });
  const filesBefore = readdirSync(recordDir);
  await applied("record.start", {});
  await newCaller(false);
  await applied("guest.connect", { guestId: "g1", whipUrl: WHIP_URL, displayName: "Ana" });
  await until("a guest who sends sound alone", 30_000, (d) => ((guestLine(d)?.["framesIn"] as number) ?? 0) > 20);
  // Row 92: until the viewers see them, nobody hears them but the operator is
  // told that they arrive.
  await until("a guest backstage, whose voice arrives", 10_000, (d) => (level(d, "guestIn:g1") ?? -120) > -40);
  backstage = { arriving: level(ticks.at(-1)!.data, "guestIn:g1"), heard: level(ticks.at(-1)!.data, "guest:g1") };
  console.log(`guest e2e: a guest backstage: ${JSON.stringify(backstage)}`);
  await sleep(2000);
  await applied("record.stop", {});
  unheard = newFiles(filesBefore, "Ana");
  await applied("view.cut", { itemRef: "G1" });
  await until("a guest who is on the View and heard", 10_000, (d) => (level(d, "guest:g1") ?? -120) > -40 && level(d, "guestIn:g1") === null);
  await applied("guest.placeholder", { guestId: "g1", name: "Ana Ruiz" });
  const line = guestLine(ticks.at(-1)!.data)!;
  heardAlone = {
    ageMs: line["ageMs"] as number,
    level: level(ticks.at(-1)!.data, "guest:g1"),
    said: engineLog.join("").includes("guest sends sound alone"),
    name: state.guests.get("g1")?.displayName,
  };
  console.log(`guest e2e: a guest with no camera: ${JSON.stringify(heardAlone)}`);
  await applied("guest.disconnect", { guestId: "g1" });

  // Item 7a (the user's ruling of 2026-11-14 22:20): the guest joins and
  // leaves again and again; then the engine has no ffmpeg child left, running
  // or defunct. Each time on a new invite and sending before they are waited
  // for: leaving ends the call (v0.4.46 row 81), and coming in early does not.
  for (let i = 0; i < 5; i++) {
    await newCaller();
    await applied("guest.connect", { guestId: "g1", whipUrl: WHIP_URL });
    await sleep(300 + 250 * i);
    await applied("guest.disconnect", { guestId: "g1" });
  }
  await sleep(1000);
  childrenAfterLeaves = engineChildren();

  // Item 7c: a guest connected, its frames flowing, and the engine killed
  // with SIGKILL (no drop runs): none of its ffmpeg children may outlive it.
  await newCaller();
  await applied("guest.connect", { guestId: "g1", whipUrl: WHIP_URL });
  const since = ticks.length;
  await until("the guest's frames after the rejoin", 20_000, (d) => ticks.length > since + 2 && ((guestLine(d)?.["framesIn"] as number) ?? 0) > 30);
  const children = engineChildren()
    .filter((c) => c.command.includes("ffmpeg"))
    .map((c) => c.pid);
  const killedAt = Date.now();
  engine.kill("SIGKILL");
  let survivors = children;
  while (survivors.length > 0 && Date.now() - killedAt < 15_000) {
    await sleep(100);
    survivors = survivors.filter(alive);
  }
  killed = { children, survivors, goneMs: Date.now() - killedAt };
  for (const pid of survivors) {
    try {
      process.kill(pid, "SIGKILL");
    } catch {
      /* gone */
    }
  }
  console.log(`guest e2e: after the joins and leaves the engine's children were ${JSON.stringify(childrenAfterLeaves)}; at the kill -9, ffmpeg children ${JSON.stringify(children)}, still running after ${killed.goneMs} ms: ${JSON.stringify(survivors)}`);
});

after(async () => {
  guest?.kill("SIGKILL");
  engine?.kill("SIGKILL");
  mediamtx?.kill("SIGKILL");
  // 2026-12-06: the engine's whole log, kept for CI's artifact. A failure on
  // main (6deb1a9) froze the take with the View dropping 121 frames, and no
  // engine log was left to say why.
  try {
    const dir = join(REPO, "target/guest-e2e");
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "engine.log"), engineLog.join(""));
  } catch (e) {
    console.log(`guest e2e: the engine log could not be kept: ${String(e)}`);
  }
  ws?.close();
  if (server) await server.close();
});

/** A log line's leading RFC 3339 timestamp, in ms, or null. */
function lineTime(l: string): number | null {
  const m = /^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z)/.exec(l.trim());
  if (!m) return null;
  const t = Date.parse(m[1]!);
  return Number.isFinite(t) ? t : null;
}

/** Each upload stall of at least `minMs`: the window from its start (end minus gap) to its end. */
function stallWindows(slow: readonly string[], minMs: number): Array<{ from: number; to: number; gapMs: number }> {
  const out: Array<{ from: number; to: number; gapMs: number }> = [];
  for (const l of slow) {
    const gap = Number(/gap_ms=([0-9.]+)/.exec(l)?.[1] ?? NaN);
    const to = lineTime(l);
    if (!Number.isFinite(gap) || gap < minMs || to === null) continue;
    const w = { from: to - gap, to, gapMs: gap };
    // Two sources stalling together are one window.
    const same = out.find((o) => w.from <= o.to + 200 && w.to >= o.from - 200);
    if (same) {
      same.from = Math.min(same.from, w.from);
      same.to = Math.max(same.to, w.to);
      same.gapMs = Math.max(same.gapMs, w.gapMs);
    } else {
      out.push(w);
    }
  }
  return out;
}

test("[D] the guest's picture is on air: it moves in the recorded take", (t) => {
  if (skipReason) return t.skip(skipReason);
  const [a, b] = [framesFrom(1.0, 1)[0]!, framesFrom(1.5, 1)[0]!];
  const moved = changedInGuest(a, b);
  console.log(`guest picture: ${moved} pixels moved in 0.5 s in the guest's part of the View`);
  const lines = engineLog.join("").replace(/\x1b\[[0-9;]*m/g, "").split("\n");
  const slow = lines.filter((l) => l.includes("live upload: slow"));
  const gaps = slow.map((l) => Number(/gap_ms=([0-9.]+)/.exec(l)?.[1] ?? NaN)).filter((g) => Number.isFinite(g));
  console.log(`guest upload stalls: ${slow.length} lines, longest gap ${gaps.length ? Math.max(...gaps).toFixed(1) : "-"} ms`);
  // 2026-11-30, sighting 5 (PR #256): both live upload threads (camera and
  // guest) sat in write_texture for ~4.1 s at once, on ~2 ms of CPU, while the
  // render thread kept drawing. What held them is in the engine's other lines
  // of that window (the lock probe's `nbe_lock` waits, NBE_LOCK_TIMING=1 on
  // CI; R21/R33; anything else): print them for any stall of 1 s or more.
  for (const window of stallWindows(slow, 1000)) {
    const near = lines.filter((l) => {
      const t = lineTime(l);
      return t !== null && t >= window.from - 200 && t <= window.to + 200 && !l.includes("live upload: slow");
    });
    const locks = near.filter((l) => l.includes("nbe_lock"));
    console.log(
      `guest upload stall ${window.gapMs.toFixed(1)} ms ending ${new Date(window.to).toISOString()}: ${near.length} other engine lines in it, ${locks.length} lock-probe lines:\n${near.slice(0, 40).join("\n")}`,
    );
  }
  if (moved <= 2000) {
    // 2026-11-29: four CI failures in 161 runs, each with the guest's upload
    // thread far behind (91-165 frames overwritten). Say where the take froze,
    // and what the upload thread logged about its stalls.
    const frames = framesFrom(0.5, 60);
    const steps = frames.slice(1).map((f, i) => changedInGuest(frames[i]!, f));
    console.log(`guest picture by frame from 0.5 s (pixels changed from the frame before): ${JSON.stringify(steps)}`);
    console.log(`guest upload stall lines:\n${slow.slice(0, 20).join("\n")}`);
    // 2026-12-06 (main 6deb1a9, and #261's 91eea8d on 12-01): the take froze
    // with the guest's uploads keeping up and the View dropping 100+ frames.
    // The engine's own dropped-frame lines (R21 and the like) in the take.
    const dropped = lines.filter((l) => {
      const at = lineTime(l);
      return at !== null && at >= dropsFromMs - 500 && at <= dropsToMs + 500 && /R21|dropped|late|watchdog/i.test(l) && !l.includes("live upload: slow");
    });
    console.log(`guest e2e: engine dropped-frame lines in the take (View drops ${dropsAtStart} -> ${dropsAtEnd}): ${dropped.length}, first 40:\n${dropped.slice(0, 40).join("\n")}`);
  }
  assert.ok(moved > 2000, `the guest's test pattern moves on air (${moved})`);
});

test("[D] the guest's 1 kHz is in the program next to the program's own 440 Hz", (t) => {
  if (skipReason) return t.skip(skipReason);
  const x = pcm(["-ss", "1.0", "-t", "2", "-i", recording]);
  const g = toneDbfs(x, 1000);
  const p = toneDbfs(x, 440);
  console.log(`program (the take): guest 1 kHz ${g.toFixed(2)} dBFS, program 440 Hz ${p.toFixed(2)} dBFS`);
  assert.ok(g > -60, `the guest is heard in the program (${g.toFixed(2)})`);
  assert.ok(p > -60, `the program's mic is there too (${p.toFixed(2)})`);
  normativeOnly("both tones at -20 dBFS within 3 dB (no gaps)", () => {
    assert.ok(g > -23 && g < -17, `the guest's level (${g.toFixed(2)})`);
    assert.ok(p > -23 && p < -17, `the program mic's level (${p.toFixed(2)})`);
  });
});

test("[91] the take has the guest and the microphone each on a track of its own, by name", (t) => {
  if (skipReason) return t.skip(skipReason);
  assertTakeTracks(streamsOf(recording), ["Guest g1", "Other guests"]);
  const at = ["-ss", "1.0", "-t", "2", "-i", recording];
  const [mic, guestsOwn, others] = [1, 5, 6].map((track) => pcm(at, [], track));
  const tones = (x: Float32Array) => ({ guest: toneDbfs(x, 1000), program: toneDbfs(x, 440) });
  console.log(`the take's tracks: microphone ${JSON.stringify(tones(mic!))}, guest ${JSON.stringify(tones(guestsOwn!))}, other guests ${JSON.stringify(tones(others!))}`);
  assert.ok(tones(mic!).program > -60 && tones(mic!).guest < -80, "the microphone alone");
  assert.ok(tones(guestsOwn!).guest > -60 && tones(guestsOwn!).program < -80, "the guest alone");
  assert.ok(tones(others!).guest < -80 && tones(others!).program < -80, "and nobody on the others'");
});

test("[94] a guest has a file of their own beside the take: as long, their picture and their voice alone, and backstage too", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.deepEqual(ownFileSaid, { state: "recording", reason: null, guests: [{ guestId: "g1", ended: null }] });
  assert.ok(unheard !== null, "the second take ran");
  const seconds = (file: string) => streamsOf(file).map((s) => Number(s["duration"]));
  for (const [take, own] of [[recording, ownFile], [unheard.take, unheard.own]] as const) {
    const [whole, theirs] = [seconds(take)[0]!, seconds(own)];
    console.log(`the take ${whole} s, the guest's own file ${JSON.stringify(theirs)}`);
    assert.equal(theirs.length, 2, "a picture and a voice");
    for (const s of theirs) assert.ok(Math.abs(s - whole) < 0.1, `as long as the take: ${s} of ${whole}`);
  }
  const at = ["-ss", "1.0", "-t", "2", "-i"];
  const own = pcm([...at, ownFile]);
  assert.ok(toneDbfs(own, 1000) > -60 && toneDbfs(own, 440) < -80, "their voice, and nothing of the show");
  const [a, b] = [framesFrom(1.0, 1, ownFile)[0]!, framesFrom(1.5, 1, ownFile)[0]!];
  assert.ok(changedInGuest(a, b) > 2000, "their picture moves");
  // The same moment is at the same time in both, but for the few frames that
  // a guest's picture takes from its arrival to the View.
  const seen = framesFrom(1.5, 1)[0]!;
  const unlike = framesFrom(1.5 - 6 / 30, 13, ownFile).map((f) => changedInGuest(f, seen));
  const late = 6 - unlike.indexOf(Math.min(...unlike));
  console.log(`the View shows the guest ${late} frames after their own file: ${JSON.stringify(unlike)}`);
  normativeOnly("the View is at most 4 frames behind the guest's own file", () => assert.ok(late >= 0 && late <= 4, `${late} frames`));
  // They came while the second was made; its last two seconds have them.
  const last = ["-sseof", "-1.5", "-t", "1", "-i"];
  const [show, them] = [pcm([...last, unheard.take]), pcm([...last, unheard.own])];
  assert.ok(toneDbfs(show, 1000) < -80, "the viewers' recording has nobody who was backstage");
  assert.ok(toneDbfs(them, 1000) > -60, "their own has them");
});

test("[D] AC-18: the guest's return carries the program and not the guest (1 kHz at most -80 dBFS)", (t) => {
  if (skipReason) return t.skip(skipReason);
  const x = returnPcm.subarray(Math.min(returnPcm.length, 24_000));
  const p = toneDbfs(x, 440);
  const g = toneDbfs(x, 1000);
  console.log(`return (read back over RTSP, ${(x.length / 48_000).toFixed(2)} s): program 440 Hz ${p.toFixed(2)} dBFS, guest 1 kHz ${g.toFixed(2)} dBFS`);
  assert.ok(x.length > 48_000, `at least a second of return audio arrived (${x.length} samples)`);
  assert.ok(p > -60, `the program is in the return (${p.toFixed(2)})`);
  // AC-18 holds on every machine: the exclusion is structural, not timing.
  assert.ok(g <= -80, `mix-minus: the guest's own tone is not (${g.toFixed(2)} dBFS)`);
  normativeOnly("the program in the return at -20 dBFS within 3 dB", () =>
    assert.ok(p > -23 && p < -17, `the program's level in the return (${p.toFixed(2)})`),
  );
});

test("[GR-b] the guest's return carries a soundboard stab, read back over RTSP", (t) => {
  if (skipReason) return t.skip(skipReason);
  const x = returnPcm.subarray(Math.min(returnPcm.length, 24_000));
  const stab = toneDbfs(x, STAB_HZ);
  const g = toneDbfs(x, 1000);
  console.log(`return during the stab: stab ${STAB_HZ} Hz ${stab.toFixed(2)} dBFS, guest 1 kHz ${g.toFixed(2)} dBFS`);
  assert.ok(x.length > 48_000, `at least a second of return audio arrived (${x.length} samples)`);
  assert.ok(stab > -40, `the stab is in the guest's return (${stab.toFixed(2)} dBFS)`);
  assert.ok(g <= -80, `and the guest's own tone still is not (${g.toFixed(2)} dBFS)`);
});

test("[GR-a] the guest's return is metered: guestReturn:g1 within 1 dB of the host mic's tone", (t) => {
  if (skipReason) return t.skip(skipReason);
  // The last ticks before the stab, with the return running: the return then
  // carries the program, whose sound is the host mic's tone alone.
  const before = ticks
    .filter((k) => k.at < stabAt)
    .map((k) => (k.data["busPeakDbfs"] ?? {}) as Record<string, number>)
    .filter((b) => Number.isFinite(b["guestReturn:g1"]) && Number.isFinite(b["mic"]))
    .slice(-3);
  assert.ok(before.length > 0, "telemetry reported guestReturn:g1 before the stab");
  for (const b of before) {
    const ret = b["guestReturn:g1"]!;
    const mic = b["mic"]!;
    console.log(`meter: guestReturn:g1 ${ret.toFixed(2)} dBFS, guestReturn ${b["guestReturn"]?.toFixed(2)}, mic ${mic.toFixed(2)} dBFS`);
    assert.ok(Math.abs(ret - mic) <= 1, `the return's meter reads the host mic's tone within 1 dB (${ret.toFixed(2)} vs ${mic.toFixed(2)})`);
    assert.equal(b["guestReturn"], ret, "guestReturn is the loudest return: the only one here");
  }
});

test("[81] a dropped guest's call is over: they go on sending, and are not in the show when somebody is next waited for by that name", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.ok(framesOfTheDropped !== null, "the drop ran");
  assert.ok(framesOfTheDropped.before > 30, "they were in the show before");
  assert.equal(framesOfTheDropped.stillSending, true, "their own side did not hang up: the media server ended the call");
  assert.ok(framesOfTheDropped.ticks >= 8, `the engine reported meanwhile: ${JSON.stringify(framesOfTheDropped)}`);
  assert.deepEqual([framesOfTheDropped.first, framesOfTheDropped.last], [0, 0], "not one frame of theirs came in");
});

test("[92] a guest who joins while the host is on the View is heard by nobody, and by everybody once the View shows them", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.ok(backstage !== null, "they joined");
  assert.ok(backstage.arriving !== null && Math.abs(backstage.arriving + 20) < 3, `their voice arrives: ${JSON.stringify(backstage)}`);
  assert.ok((backstage.heard ?? -120) < -80, `and no viewer has it: ${JSON.stringify(backstage)}`);
  assert.ok(heardAlone !== null, "then the View showed them");
  assert.ok(heardAlone.level !== null && heardAlone.level > -30, `and they were heard: ${JSON.stringify(heardAlone)}`);
});

test("[90] a guest with no camera is here by their voice, and the viewers see their name", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.ok(heardAlone !== null, "they were waited for");
  assert.equal(heardAlone.said, true, "the engine knows that no picture is to come");
  assert.ok(heardAlone.ageMs < 1000, `what stands for them goes on: ${JSON.stringify(heardAlone)}`);
  assert.ok(heardAlone.level !== null && Math.abs(heardAlone.level + 20) < 3, `and they are heard: ${JSON.stringify(heardAlone)}`);
  assert.equal(heardAlone.name, "Ana Ruiz");
});

test("[7a] a guest that joins and leaves again and again leaves the engine no ffmpeg child, running or defunct", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.ok(childrenAfterLeaves !== null, "the joins and leaves ran");
  const left = childrenAfterLeaves.filter((c) => c.command.includes("ffmpeg") || c.stat.includes("Z"));
  assert.deepEqual(left, [], `children left behind: ${JSON.stringify(left)}`);
});

test("[7c] kill -9 of the engine with a guest connected: none of its ffmpeg children outlives it", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.ok(killed !== null, "the kill ran");
  assert.ok(killed.children.length >= 3, `the connected guest's children were running at the kill (video, audio, return): ${JSON.stringify(killed.children)}`);
  assert.deepEqual(killed.survivors, [], `ffmpeg children still running 15 s after the engine was killed: ${JSON.stringify(killed.survivors)}`);
});

test("[D] when the guest leaves, the guest on the View is a lost live source: the slate", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.equal(lostAfterLeave, true, "the engine put the slate up because the guest's layer lost its frames (its own log line names guest:g1)");
});
