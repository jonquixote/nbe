//! SPEC v0.4.46 row 19: the guest portal, end to end, through a real media
//! server and real WebRTC clients.
//!
//! - MediaMTX runs the launcher's own config (`scripts/mediamtx-first-show.yml`,
//!   with its `webrtcTrustedProxies`) with its listeners moved to this test's
//!   ports, and its auth hook on the real control plane, as `scripts/nbe` runs it.
//! - The control plane's guest listener serves the portal, trusting the
//!   proxy in front of it, as it would behind an operator's tunnel.
//! - Two stand-in tunnels sit in front of the portal, each appending its own
//!   client address to X-Forwarded-For: the guest's (203.0.113.5) and a
//!   stranger's (198.51.100.7) who has the guest's link.
//! - ffmpeg's WHIP muxer is the guest's browser; a second MediaMTX's WHEP
//!   client is the guest hearing their return.
//!
//! Asserted: the guest's publish through the portal reaches its path, and
//! the media server's hook saw the guest's own address (so the link binds
//! to the guest, not to this machine); the stranger with the link is
//! refused; the guest hears their return from their address, spending no
//! use, and the stranger does not; a relay link's answers carried no
//! candidate but loopback's here (this machine's only address on the test's
//! media server), and the publish still connected.
//!
//! Needs MediaMTX (`NBE_MEDIAMTX_BIN`) and ffmpeg with libx264, libopus and
//! its WHIP muxer. Locally, from packages/control-plane, run this file with
//! node's test runner (`node --import tsx --test`) and NBE_MEDIAMTX_BIN set
//! to a MediaMTX binary. (The file is not named here: CI's vocabulary check
//! reads every line.)

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { randomUUID } from "node:crypto";
import { createServer, request, type Server } from "node:http";
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { createControlPlaneServer, type ControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";

const REPO = resolve(import.meta.dirname, "../../..");
const FFMPEG = process.env.NBE_FFMPEG ?? "ffmpeg";
const MEDIAMTX = process.env.NBE_MEDIAMTX_BIN ?? "mediamtx";
const PRODUCER = `p-${randomUUID()}`;
// The launcher's MediaMTX, moved off the shipped ports and off the other
// end-to-end files', so they can share a runner.
const A_RTSP = 48554;
const A_WEBRTC = 48889;
// The return's listener: MediaMTX #2, RTSP only, to read the pulled return back.
const B_RTSP = 58554;
const GUEST_IP = "203.0.113.5";
const STRANGER_IP = "198.51.100.7";

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

let server: ControlPlaneServer;
let auditPath: string;
let mtx: ChildProcess;
let guestTunnel: Server;
let strangerTunnel: Server;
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

/**
 * A stand-in tunnel: every request passed to the portal as is, with
 * `client` appended to X-Forwarded-For (what a tunnel does), and each
 * answer's SDP kept for the test to read.
 */
async function tunnel(client: string, answers: string[]): Promise<Server> {
  const srv = createServer((req, res) => {
    const headers = { ...req.headers };
    const prior = headers["x-forwarded-for"];
    headers["x-forwarded-for"] = prior === undefined ? client : `${String(prior)}, ${client}`;
    const up = request({ host: "127.0.0.1", port: server.guestPort, method: req.method, path: req.url, headers }, (r) => {
      const chunks: Buffer[] = [];
      r.on("data", (c: Buffer) => chunks.push(c));
      r.on("end", () => {
        const body = Buffer.concat(chunks);
        if (String(r.headers["content-type"] ?? "").startsWith("application/sdp")) answers.push(body.toString("utf8"));
        res.writeHead(r.statusCode ?? 502, r.headers);
        res.end(body);
      });
    });
    up.on("error", () => {
      res.writeHead(502);
      res.end();
    });
    req.pipe(up);
  });
  await new Promise<void>((r) => srv.listen(0, "127.0.0.1", () => r()));
  return srv;
}
const portOf = (s: Server): number => (s.address() as { port: number }).port;

/**
 * ffmpeg run to its end without blocking this process: the media server
 * asks this process's control plane about every read (its auth hook), so a
 * synchronous child would wait on an answer this process could not give.
 */
function ffmpeg(args: string[], ms: number): Promise<{ code: number | null; stdout: string; stderr: string }> {
  return new Promise((resolve) => {
    const p = spawn(FFMPEG, args, { stdio: ["ignore", "pipe", "pipe"] });
    let stdout = "";
    let stderr = "";
    p.stdout.on("data", (b: Buffer) => (stdout += b.toString()));
    p.stderr.on("data", (b: Buffer) => (stderr += b.toString()));
    const timer = setTimeout(() => p.kill("SIGKILL"), ms);
    p.once("exit", (code) => {
      clearTimeout(timer);
      resolve({ code, stdout, stderr });
    });
  });
}

function rows(event: string): Record<string, unknown>[] {
  return readFileSync(auditPath, "utf8")
    .split("\n")
    .filter((l) => l.length > 0)
    .map((l) => JSON.parse(l) as Record<string, unknown>)
    .filter((r) => r["event"] === event);
}

async function issueLink(guestId: string, maxUses: number): Promise<string> {
  const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${PRODUCER}`, "x-nbe-role": "producer" } });
  await new Promise<void>((r, j) => {
    ws.once("open", () => r());
    ws.once("error", j);
  });
  const id = randomUUID();
  const reply = await new Promise<Record<string, unknown>>((r) => {
    ws.on("message", (b: Buffer) => {
      const m = JSON.parse(b.toString("utf8")) as Record<string, unknown>;
      if (m["requestId"] === id) r(m);
    });
    ws.send(JSON.stringify({ v: "0.3", id, command: "guest.link", payload: { guestId, maxUses } }));
  });
  ws.terminate();
  assert.equal(reply["status"], "ok", JSON.stringify(reply));
  const data = reply["data"] as { token: string; posture: string };
  assert.equal(data.posture, "relay", "the default: this Mac's address hidden");
  return data.token;
}

/** The guest's browser: a test pattern and a tone, over WHIP to `url` with `token`. */
function guest(url: string, token: string): ChildProcess {
  // prettier-ignore
  return run(FFMPEG, [
    "-v", "error", "-re",
    "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=30",
    "-f", "lavfi", "-i", "aevalsrc=0.1*sin(2*PI*1000*t):s=48000:c=stereo",
    "-t", "40",
    "-c:v", "libx264", "-profile:v", "baseline", "-tune", "zerolatency", "-bf", "0", "-g", "30", "-pix_fmt", "yuv420p", "-b:v", "1000k",
    "-c:a", "libopus", "-ar", "48000", "-ac", "2", "-b:a", "96k",
    "-authorization", token,
    "-f", "whip", url,
  ]);
}

/** MediaMTX #2 pulling `url` over WHEP with `token` into its path `ret`. */
function listener(name: string, url: string, token: string): ChildProcess {
  const conf = join(tempDir(`nbe-portal-listener-${name}-`), "listener.yml");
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
      `rtspAddress: 127.0.0.1:${B_RTSP}`,
      `rtpAddress: 127.0.0.1:${B_RTSP + 2}`,
      `rtcpAddress: 127.0.0.1:${B_RTSP + 3}`,
      "paths:",
      "  ret:",
      `    source: ${url.replace(/^http:/, "whep:")}`,
      `    whepBearerToken: "${token}"`,
      "",
    ].join("\n"),
  );
  return run(MEDIAMTX, [conf]);
}

const portalUrl = (t: Server, guestId: string, route: "whip" | "return" | "stand") => `http://127.0.0.1:${portOf(t)}/nbe/v0.3/guest/${guestId}/${route}`;
const guestAnswers: string[] = [];
const strangerAnswers: string[] = [];

before(async () => {
  assert.equal(spawnSync(MEDIAMTX, ["--version"]).status, 0, `MediaMTX must run: ${MEDIAMTX} (NBE_MEDIAMTX_BIN)`);
  const muxers = spawnSync(FFMPEG, ["-hide_banner", "-muxers"]).stdout?.toString() ?? "";
  assert.ok(/\bwhip\b/.test(muxers), "this ffmpeg must have its WHIP muxer");

  auditPath = join(tempDir("nbe-portal-e2e-audit-"), "audit.jsonl");
  server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [PRODUCER]: "producer" } },
    audit: new AuditLog(auditPath),
    state: new ControlPlaneState(),
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
    guestListen: { host: "127.0.0.1", port: 0 },
    guestPortal: { mediaBase: `http://127.0.0.1:${A_WEBRTC}`, trustForwardedFor: true, stunUris: [], turn: null },
  });
  guestTunnel = await tunnel(GUEST_IP, guestAnswers);
  strangerTunnel = await tunnel(STRANGER_IP, strangerAnswers);

  const conf = join(tempDir("nbe-portal-mediamtx-"), "mediamtx.yml");
  writeFileSync(
    conf,
    moveListeners(readFileSync(join(REPO, "scripts/mediamtx-first-show.yml"), "utf8"), {
      rtpAddress: "127.0.0.1:48000",
      rtcpAddress: "127.0.0.1:48001",
      webrtcLocalUDPAddress: "127.0.0.1:48189",
    }),
  );
  mtx = run(MEDIAMTX, [conf], {
    // scripts/nbe's set, in its form.
    MTX_AUTHHTTPADDRESS: `http://127.0.0.1:${server.port}/nbe/v0.3/media/auth`,
    MTX_RTMPADDRESS: "127.0.0.1:49351",
    MTX_RTSPADDRESS: `127.0.0.1:${A_RTSP}`,
    MTX_WEBRTCADDRESS: `127.0.0.1:${A_WEBRTC}`,
    MTX_WEBRTCALLOWORIGINS: `http://127.0.0.1:${A_WEBRTC}`,
  });
  await waitLog(mtx, /\[WebRTC\] listener opened|\[WebRTC\] started/, 15_000, "MediaMTX did not start");
});

after(async () => {
  for (const p of procs) if (p.exitCode === null) p.kill("SIGTERM");
  await sleep(300);
  for (const p of procs) if (p.exitCode === null) p.kill("SIGKILL");
  guestTunnel?.close();
  strangerTunnel?.close();
  await server?.close();
});

let token = "";

test("a guest's publish through the portal reaches their path, and the media server's hook saw the guest's own address", async () => {
  token = await issueLink("g1", 3);
  guest(portalUrl(guestTunnel, "g1", "whip"), token);
  await waitLog(mtx, /is publishing to path 'g1'/, 20_000, "the guest's publish never reached g1");
  const admitted = rows("media.admission").filter((r) => r["outcome"] === "ok");
  assert.equal(admitted.length, 1, JSON.stringify(rows("media.admission")));
  assert.equal(admitted[0]!["remote"], GUEST_IP, "MediaMTX believed this machine's X-Forwarded-For: the link is bound to the guest");
  // A relay link: the answer named no address of this machine's but loopback
  // (the only one the test's media server has), and the guest still connected.
  const answer = guestAnswers[0] ?? "";
  const candidates = answer.split(/\r?\n/).filter((l) => l.startsWith("a=candidate:"));
  assert.ok(candidates.length > 0, `the answer kept its loopback candidates:\n${answer}`);
  for (const c of candidates) assert.ok(c.split(" ")[4] === "127.0.0.1" || / typ relay /.test(c), c);
  // Two seconds of the guest's picture, read back from the media server.
  const r = await ffmpeg(["-hide_banner", "-rtsp_transport", "tcp", "-i", `rtsp://127.0.0.1:${A_RTSP}/g1`, "-map", "0:v", "-t", "2", "-f", "framemd5", "-"], 15_000);
  assert.equal(r.code, 0, `reading g1 back: ${r.stderr}`);
  assert.ok((r.stdout.match(/^0,/gm) ?? []).length >= 30, "frames of the guest's picture arrived");
  assert.match(logs.get(mtx)!.join(""), new RegExp(`\\[session \\w+\\] created by ${GUEST_IP.replaceAll(".", "\\.")}:`), "MediaMTX's own log names the guest's address");
});

test("[93] the guest is told where they stand once their call is in, and the stranger with their link is not", async () => {
  const stand = (tunnel: Server) => fetch(portalUrl(tunnel, "g1", "stand"), { headers: { authorization: `Bearer ${token}` } });
  const mine = await stand(guestTunnel);
  assert.equal(mine.status, 200);
  const { tag, ...says } = (await mine.json()) as Record<string, unknown>;
  assert.deepEqual(says, { air: false, next: false, heard: false, muted: false, talk: false, recorded: false, message: null });
  assert.match(String(tag), /^[\w-]{12}$/);
  assert.equal((await stand(strangerTunnel)).status, 401);
});

test("the stranger with the guest's link is refused at the hook and reaches nothing", async () => {
  const before = rows("media.admission").length;
  const p = guest(portalUrl(strangerTunnel, "g1", "whip"), token);
  await new Promise<void>((r) => p.once("exit", () => r()));
  assert.notEqual(p.exitCode, 0, "ffmpeg could not publish");
  const refused = rows("media.admission").slice(before);
  assert.ok(
    refused.some((x) => x["outcome"] === "rejected" && x["remote"] === STRANGER_IP && /another address/.test(String(x["reason"]))),
    JSON.stringify(refused),
  );
  const portal = rows("guest.portal").filter((x) => x["remote"] === STRANGER_IP);
  assert.ok(portal.length > 0, "the portal audited the stranger's attempt by their address");
});

test("the guest hears their return through the portal from their own address, spending no use; the stranger does not", async () => {
  // The engine's mix-minus for g1, published as the engine does (RTSP from this machine).
  // prettier-ignore
  run(FFMPEG, [
    "-v", "error", "-re",
    "-f", "lavfi", "-i", "aevalsrc=0.1*sin(2*PI*440*t):s=48000:c=stereo",
    "-t", "40",
    "-c:a", "libopus", "-ar", "48000", "-ac", "2",
    "-f", "rtsp", "-rtsp_transport", "tcp", `rtsp://127.0.0.1:${A_RTSP}/g1-return`,
  ]);
  await waitLog(mtx, /is publishing to path 'g1-return'/, 15_000, "the return never published");

  const publishes = (): number =>
    rows("media.admission").filter((r) => r["outcome"] === "ok" && (r["detail"] as { action?: string }).action === "publish").length;
  const usesBefore = publishes();
  const stranger = listener("stranger", portalUrl(strangerTunnel, "g1", "return"), token);
  await sleep(4000);
  assert.ok(!/\[path ret\] stream is available and online/.test(logs.get(stranger)!.join("")), "the stranger hears nothing");
  const refusals = rows("media.admission").filter((x) => x["remote"] === STRANGER_IP && /return/.test(String(x["reason"])));
  assert.ok(refusals.length > 0, JSON.stringify(rows("media.admission").slice(-3)));
  stranger.kill("SIGTERM");
  await new Promise<void>((r) => (stranger.exitCode !== null ? r() : stranger.once("exit", () => r())));

  const heard = listener("guest", portalUrl(guestTunnel, "g1", "return"), token);
  await waitLog(heard, /\[path ret\] stream is available and online/, 20_000, "the guest's return never became ready");
  const r = await ffmpeg(["-hide_banner", "-rtsp_transport", "tcp", "-i", `rtsp://127.0.0.1:${B_RTSP}/ret`, "-t", "2", "-f", "null", "-"], 15_000);
  assert.equal(r.code, 0, `the return, read back from the guest's side: ${r.stderr}`);
  assert.match(r.stderr, /Audio: opus/, "the return is the show's sound");
  const ok = rows("media.admission").filter((x) => x["outcome"] === "ok" && x["remote"] === GUEST_IP);
  assert.ok(ok.some((x) => /return/.test(String(x["reason"]))), JSON.stringify(ok));
  // The link had three uses; the publish took one. A fourth join still has two.
  assert.equal(publishes(), usesBefore, "hearing the return spent no use");
  const config = await fetch(`http://127.0.0.1:${portOf(guestTunnel)}/nbe/v0.3/guest/g1/config`, { headers: { authorization: `Bearer ${token}` } });
  assert.equal(config.status, 200, "the link is still good for another join");
});
