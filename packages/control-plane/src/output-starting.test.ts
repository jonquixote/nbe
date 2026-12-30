//! STREAM and REC are not shown live until the engine reports it (2026-12-01,
//! the user's ruling: "STREAM and REC must not show live until the engine
//! reports it is actually publishing or writing. Use STARTING, then LIVE,
//! and FAILED with a reason on timeout or error, as with LOADING").
//!
//! Before, stream.start set the stream "live" and record.start set the
//! record "recording" the moment the control plane accepted them, and the
//! operator's views said so: with nothing listening on the stream's port the
//! control plane read live for at least 3 s ([local], #264's falsification
//! run). Now the views derive from the engine's own report: the stream is
//! LIVE only once the engine has applied stream.start and its transport
//! reports "live"; the record is RECORDING only once the engine reports its
//! take recording. Until then STARTING; past the start timeout, FAILED with
//! the reason. The commanded belief stays beside them (commanded*State).
//!
//! The fake engine here acks what it is told to and reports the transport
//! and the take the test sets.

import { test, beforeEach, afterEach } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { ControlPlaneState } from "./state.js";
import { createControlPlaneServer, type ControlPlaneServer } from "./server.js";
import { NO_PREFLIGHT } from "./test-preflight.js";
import { readFileSync } from "node:fs";
import { RECORD_GUEST_BITS_PER_SECOND, RECORD_GUEST_STOP_FREE_MIB, RECORD_STOP_FREE_MIB, RECORD_TAKE_BITS_PER_SECOND, RECORD_WARN_FREE_MIB, recordMinutesLeft } from "./alerts.js";
import { tempDir } from "./test-tmp.js";

const ADMIN = "admin-token";
const RENDER = "render-token";

process.env.NBE_PREFLIGHT_TIMEOUT_MS ??= "5000";

let server: ControlPlaneServer;
let state: ControlPlaneState;
const sockets: WebSocket[] = [];
let auditPath = "";
const warnings: string[] = [];

function makePackage(): string {
  const dir = tempDir("nbe-output-start-");
  mkdirSync(join(dir, "media"), { recursive: true });
  writeFileSync(join(dir, "media", "fallback.png"), "png");
  writeFileSync(join(dir, "media", "A1.png"), "png");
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
        { id: "A1_clip", kind: "image", source: "media/A1.png" },
      ],
      scenes: [{ id: "SCN_A1", elements: [{ id: "main", kind: "clip", z: 1, assetId: "A1_clip" }] }],
      rundown: { id: "R", items: [{ id: "A1", kind: "sceneRef", sceneRef: "SCN_A1" }] },
      control: { bindings: [] },
    }),
  );
  return dir;
}

beforeEach(async () => {
  state = new ControlPlaneState();
  server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render" } },
    audit: new AuditLog((auditPath = join(tempDir("nbe-output-start-audit-"), "audit.jsonl"))),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: (m: string) => void warnings.push(m),
  });
});

afterEach(async () => {
  for (const s of sockets.splice(0)) s.close();
  if (server) await server.close();
});

async function open(role: "admin" | "render", token: string): Promise<WebSocket> {
  const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${token}`, "x-nbe-role": role } });
  sockets.push(ws);
  await new Promise<void>((res, rej) => {
    ws.once("open", () => res());
    ws.once("error", rej);
  });
  return ws;
}

function send(ws: WebSocket, command: string, payload: Record<string, unknown> = {}): Promise<Record<string, unknown>> {
  const id = randomUUID();
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`no response to ${command}`)), 15_000);
    const onMsg = (buf: Buffer) => {
      const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
      if (msg["requestId"] !== id) return;
      clearTimeout(timer);
      ws.off("message", onMsg);
      resolve(msg);
    };
    ws.on("message", onMsg);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

async function status(): Promise<Record<string, unknown>> {
  const res = await fetch(`http://127.0.0.1:${server.port}/nbe/v0.3/status`);
  return (await res.json()) as Record<string, unknown>;
}

async function eventually(check: () => boolean | Promise<boolean>, reads = 300): Promise<boolean> {
  for (let i = 0; i < reads; i++) {
    if (await check()) return true;
    await new Promise((r) => setTimeout(r, 10));
  }
  return check();
}


type Take = { state: string; reason: string | null };

/** A fake engine: acks every directive except those in `refuse`, and reports `transport` and `take` every 50 ms. */
async function engine(refuse: string[] = []): Promise<{ set: (t: { transport?: string; take?: Take; spaceMib?: number }) => void }> {
  const ws = await open("render", RENDER);
  let transport = "none";
  let take: Take = { state: "none", reason: null };
  let spaceMib = 50_000;
  const ack = (sv: unknown) => ws.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: sv }));
  ws.on("message", (buf: Buffer) => {
    const m = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (m["kind"] !== "directive" || refuse.includes(String(m["command"]))) return;
    ack(m["stateVersion"]);
  });
  ack(state.stateVersion);
  const report = () =>
    ws.readyState === WebSocket.OPEN &&
    ws.send(
      JSON.stringify({
        v: "0.3",
        kind: "engineTelemetry",
        ts: Date.now(),
        masterClockFrame: 10,
        droppedFramesTotal: 0,
        renderGpuTimeMs: 1,
        decodeSessions: 0,
        vramUsedMib: 0,
        textureCacheUsedMib: 0,
        streamBufferMs: -1,
        recordSpaceMib: spaceMib,
        masterClockDriftMs: 0,
        fallbackActive: false,
        degradationRung: 0,
        streamTransportState: transport,
        recordTake: take,
      }),
    );
  report();
  const timer = setInterval(report, 50);
  ws.on("close", () => clearInterval(timer));
  return {
    set: (t) => {
      if (t.transport !== undefined) transport = t.transport;
      if (t.take !== undefined) take = t.take;
      if (t.spaceMib !== undefined) spaceMib = t.spaceMib;
    },
  };
}

/** A running show, its load applied by whatever engine is connected. */
async function running(admin: WebSocket): Promise<void> {
  const load = await send(admin, "show.load", { packagePath: makePackage() });
  assert.equal(load["status"], "ok", JSON.stringify(load));
  if (server.wsBridge.renderNodeCount() > 0) assert.ok(await server.awaitApplied(Number(load["stateVersion"]), 3000));
  assert.equal((await send(admin, "show.start", {}))["status"], "ok");
}

const out = async (): Promise<{ stream: string; record: string; streamFailure: unknown; recordFailure: unknown; commandedStream: unknown; commandedRecord: unknown }> => {
  const s = await status();
  return {
    stream: String(s["streamState"]),
    record: String(s["recordState"]),
    streamFailure: s["streamFailure"],
    recordFailure: s["recordFailure"],
    commandedStream: s["commandedStreamState"],
    commandedRecord: s["commandedRecordState"],
  };
};

test("the stream: STARTING while the engine's publisher dials, LIVE once it reports live; the commanded belief beside it", { skip: NO_PREFLIGHT }, async () => {
  const e = await engine();
  const admin = await open("admin", ADMIN);
  await running(admin);
  // The publisher dials from here, as stream.start goes out. Reported before
  // the show runs, it is a stream the control plane did not start, which the
  // belief correction (§10.1.4) adopts as live after its 2 s window: under a
  // loaded suite the load and start outlast it and stream.start is refused.
  e.set({ transport: "reconnecting" });
  assert.equal((await send(admin, "stream.start", {}))["status"], "ok");
  await new Promise((r) => setTimeout(r, 300)); // applied, and several reports of a publisher still dialling
  const o = await out();
  assert.equal(o.stream, "starting", "not live while nothing is publishing");
  assert.equal(o.commandedStream, "live", "the commanded belief is unchanged");
  assert.equal(o.streamFailure, null);
  // The telemetry tick says the same.
  const ticks: Array<Record<string, unknown>> = [];
  admin.on("message", (buf: Buffer) => {
    const m = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (m["kind"] === "telemetry") ticks.push(m["data"] as Record<string, unknown>);
  });
  assert.equal((await send(admin, "system.telemetry.subscribe", { intervalMs: 100 }))["status"], "ok");
  assert.ok(await eventually(() => ticks.some((t) => t["streamState"] === "starting" && t["commandedStreamState"] === "live")), "a tick says starting");
  e.set({ transport: "live" });
  assert.ok(await eventually(async () => (await out()).stream === "live"), "LIVE once the engine reports its publisher live");
  assert.ok(await eventually(() => ticks.some((t) => t["streamState"] === "live" && t["streamFailure"] === null)), "a tick says live");
  // A live stream whose transport redials is shown reconnecting, not live.
  e.set({ transport: "reconnecting" });
  assert.ok(await eventually(async () => (await out()).stream === "reconnecting"));
  e.set({ transport: "live" });
  assert.ok(await eventually(async () => (await out()).stream === "live"));
  assert.equal((await send(admin, "stream.stop", {}))["status"], "ok");
  assert.equal((await out()).stream, "idle");
});

test("the stream: FAILED with the reason when the publisher is not live by the start timeout (nothing listening)", { skip: NO_PREFLIGHT }, async () => {
  state.outputStartTimeoutMs = 400;
  const e = await engine();
  const admin = await open("admin", ADMIN);
  await running(admin);
  // The publisher dials from here, as stream.start goes out. Reported before
  // the show runs, it is a stream the control plane did not start, which the
  // belief correction (§10.1.4) adopts as live after its 2 s window: under a
  // loaded suite the load and start outlast it and stream.start is refused.
  e.set({ transport: "reconnecting" });
  assert.equal((await send(admin, "stream.start", {}))["status"], "ok");
  assert.equal((await out()).stream, "starting");
  assert.ok(await eventually(async () => (await out()).stream === "failed"), "FAILED past the timeout");
  const o = await out();
  assert.match(String(o.streamFailure), /the engine applied stream\.start but its publisher is not live after 0 s \(transport: reconnecting\)/);
  // A publisher that connects late is shown live: the view follows the engine.
  e.set({ transport: "live" });
  assert.ok(await eventually(async () => (await out()).stream === "live"));
  assert.equal((await out()).streamFailure, null);
});

test("the record: STARTING until the engine reports its take recording, then RECORDING; FAILED with the engine's reason when the take ends", { skip: NO_PREFLIGHT }, async () => {
  const e = await engine();
  const admin = await open("admin", ADMIN);
  await running(admin);
  assert.equal((await send(admin, "record.start", {}))["status"], "ok");
  await new Promise((r) => setTimeout(r, 300));
  let o = await out();
  assert.equal(o.record, "starting", "not recording while the engine reports no take");
  assert.equal(o.commandedRecord, "recording");
  e.set({ take: { state: "recording", reason: null } });
  assert.ok(await eventually(async () => (await out()).record === "recording"), "RECORDING once the engine reports its take");
  e.set({ take: { state: "failed", reason: "the encoder refused a frame" } });
  assert.ok(await eventually(async () => (await out()).record === "failed"));
  o = await out();
  assert.equal(o.recordFailure, "the engine's take ended: the encoder refused a frame");
});

test("the record: an engine that never applies record.start (it refused) is FAILED by the timeout, with why", { skip: NO_PREFLIGHT }, async () => {
  state.outputStartTimeoutMs = 400;
  await engine(["record.start"]);
  const admin = await open("admin", ADMIN);
  await running(admin);
  assert.equal((await send(admin, "record.start", {}))["status"], "ok");
  assert.equal((await out()).record, "starting");
  assert.ok(await eventually(async () => (await out()).record === "failed"));
  assert.match(String((await out()).recordFailure), /the engine has not applied record\.start \(stateVersion \d+\) after 0 s; it refused or is stuck/);
});

// SPEC v0.4.44 row 2 (split-brain finding C2): with no render node connected
// a start is refused at once, naming why, where it was accepted and shown
// STARTING until the timeout said so (~~"no engine connected: the outputs are
// never shown live; FAILED by the timeout"~~). The timeout's "no engine is
// connected" reason stays, for a node that leaves after the start was sent.
test("no engine connected: a start is refused at once, naming why, and changes nothing; a node that leaves after the start is FAILED by the timeout", { skip: NO_PREFLIGHT }, async () => {
  state.outputStartTimeoutMs = 400;
  const admin = await open("admin", ADMIN);
  await running(admin);
  const before = await out();
  for (const command of ["stream.start", "record.start"]) {
    const reply = await send(admin, command, {});
    assert.equal(reply["status"], "error", `${command}: refused`);
    const error = reply["error"] as { code: string; message: string; details?: Record<string, unknown> };
    assert.equal(error.code, "E_ENGINE", command);
    assert.deepEqual(error.details, { reason: "noRenderNode" }, command);
    assert.match(error.message, new RegExp(`no render node is connected: ${command.replace(".", "\\.")} would reach nothing on air`));
  }
  assert.deepEqual(await out(), before, "no output moved, and neither belief");

  // A node connected at the start, gone before it was applied.
  const node = await open("render", RENDER);
  assert.ok(await eventually(() => server.wsBridge.renderNodeCount() === 1));
  assert.equal((await send(admin, "stream.start", {}))["status"], "ok");
  assert.equal((await send(admin, "record.start", {}))["status"], "ok");
  node.close();
  assert.ok(await eventually(async () => (await out()).stream === "failed" && (await out()).record === "failed"));
  const o = await out();
  assert.match(String(o.streamFailure), /no engine is connected to publish the stream/);
  assert.match(String(o.recordFailure), /no engine is connected to record/);
});

// 2026-12-02: space running out mid-take. A second warning under 1 GiB while
// recording, with the minutes left; the engine stops and finalises the take
// itself under 256 MiB (its own test, prompt09_feed), and that reason reaches
// REC's FAILED and record.failed.

test("the low-space lines and the take's rate are the engine's", () => {
  const thread = readFileSync(join(import.meta.dirname, "../../../crates/nbe-engine/src/record/thread.rs"), "utf8");
  const aac = readFileSync(join(import.meta.dirname, "../../../crates/nbe-decode/src/aac.rs"), "utf8");
  const own = readFileSync(join(import.meta.dirname, "../../../crates/nbe-engine/src/record/own.rs"), "utf8");
  const num = (src: string, re: RegExp): number => Number((re.exec(src)?.[1] ?? "NaN").replace(/_/g, ""));
  assert.equal(num(thread, /pub const RECORD_WARN_FREE_MIB: f64 = ([\d_.]+);/), RECORD_WARN_FREE_MIB);
  assert.equal(num(thread, /pub const RECORD_STOP_FREE_MIB: f64 = ([\d_.]+);/), RECORD_STOP_FREE_MIB);
  const video = num(thread, /const RECORD_BITRATE: u32 = ([\d_]+);/);
  const audio = num(aac, /const ENCODE_BIT_RATE: u32 = ([\d_]+);/);
  assert.equal(RECORD_TAKE_BITS_PER_SECOND, video + 6 * audio);
  assert.equal(num(own, /pub const STOP_FREE_MIB: f64 = ([\d_.]+);/), RECORD_GUEST_STOP_FREE_MIB);
  assert.equal(RECORD_GUEST_BITS_PER_SECOND, num(own, /const BITRATE: u32 = ([\d_]+);/) + audio);
  // ~65.5 MiB a minute: 1 GiB is 11 minutes before the stop floor, 2 GiB 27.
  assert.equal(recordMinutesLeft(1024), 11);
  assert.equal(recordMinutesLeft(2048), 27);
  assert.equal(recordMinutesLeft(200), 0);
  // Two guests' own files take 60 MiB a minute more, and end at 2 GiB.
  assert.equal(recordMinutesLeft(1024, 2), 11);
  assert.equal(recordMinutesLeft(12_288), 183);
  assert.equal(recordMinutesLeft(12_288, 2), 109);
});

test("recording with under 1 GiB free raises record.lowSpace with the minutes left; it clears with space back or the take stopped", { skip: NO_PREFLIGHT }, async () => {
  const e = await engine();
  e.set({ take: { state: "recording", reason: null }, spaceMib: 5000 });
  const admin = await open("admin", ADMIN);
  await running(admin);
  assert.equal((await send(admin, "record.start", {}))["status"], "ok");
  const low = async () => ((await status())["alerts"] as Array<{ id: string; severity: string; reason: string }>).find((a) => a.id === "record.lowSpace");
  await new Promise((r) => setTimeout(r, 600));
  assert.equal(await low(), undefined, "plenty of space: no alert");
  e.set({ spaceMib: 800 });
  assert.ok(await eventually(async () => (await low()) !== undefined), "under 1 GiB: the alert");
  const a = (await low())!;
  assert.equal(a.severity, "warning");
  assert.equal(a.reason, "800 MiB free on the record volume, about 8 min at the take's rate; the engine stops and finalises the take itself under 256 MiB");
  e.set({ spaceMib: 2000 });
  assert.ok(await eventually(async () => (await low()) === undefined), "space back: cleared");
  e.set({ spaceMib: 700 });
  assert.ok(await eventually(async () => (await low()) !== undefined));
  assert.equal((await send(admin, "record.stop", {}))["status"], "ok");
  assert.ok(await eventually(async () => (await low()) === undefined), "the take stopped: cleared");
});

test("the engine's own low-space stop reaches REC's FAILED with its reason", { skip: NO_PREFLIGHT }, async () => {
  const e = await engine();
  e.set({ take: { state: "recording", reason: null } });
  const admin = await open("admin", ADMIN);
  await running(admin);
  assert.equal((await send(admin, "record.start", {}))["status"], "ok");
  assert.ok(await eventually(async () => (await out()).record === "recording"));
  const why = "stopped before the disk filled: 200 MiB free on the record volume (a take stops itself under 256 MiB); /rec/take.mp4 finalised";
  e.set({ take: { state: "failed", reason: why }, spaceMib: 200 });
  assert.ok(await eventually(async () => (await out()).record === "failed"));
  assert.equal((await out()).recordFailure, `the engine's take ended: ${why}`);
});

// 2026-12-02: the engine's refusal reason comes back (directiveRefused), is
// logged, and is what FAILED says; an engine or a control plane that predates
// the frame still works.

test("a refused record.start is FAILED at once with the engine's own reason, audited, and shown", { skip: NO_PREFLIGHT }, async () => {
  const ws = await open("render", RENDER);
  const ack = (sv: unknown) => ws.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: sv }));
  ws.on("message", (buf: Buffer) => {
    const m = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (m["kind"] !== "directive") return;
    if (m["command"] === "record.start") {
      ws.send(
        JSON.stringify({
          v: "0.3",
          kind: "directiveRefused",
          stateVersion: m["stateVersion"],
          command: "record.start",
          code: "E_DISK",
          reason: "record directory's parent /Volumes/Show does not exist: create it, or mount its volume",
        }),
      );
      return;
    }
    ack(m["stateVersion"]);
  });
  ack(state.stateVersion);
  const admin = await open("admin", ADMIN);
  await running(admin);
  const r = await send(admin, "record.start", {});
  assert.equal(r["status"], "ok");
  assert.ok(await eventually(async () => (await out()).record === "failed"), "FAILED as soon as the refusal arrives (no 10 s wait)");
  const o = await out();
  assert.equal(o.recordFailure, "the engine refused record.start: E_DISK: record directory's parent /Volumes/Show does not exist: create it, or mount its volume");
  const s = await status();
  assert.deepEqual(
    { ...(s["engineRefusal"] as Record<string, unknown>), at: 0 },
    { command: "record.start", stateVersion: r["stateVersion"], code: "E_DISK", reason: "record directory's parent /Volumes/Show does not exist: create it, or mount its volume", at: 0 },
    "status carries the last refusal",
  );
  // A refusal of another command does not change the record's reason.
  state.noteEngineRefusal({ command: "overlay.show", stateVersion: 999, code: "E_BAD_PAYLOAD", reason: "x", at: Date.now() });
  assert.match(String((await out()).recordFailure), /refused record\.start: E_DISK/);
});

test("an engine refusal that quotes a stream URL reaches no view, audit row or log line with the URL's key", { skip: NO_PREFLIGHT }, async () => {
  // The engine refuses a malformed publish target naming it in full
  // (directive.rs, parse_rtmp_url), key included.
  const KEY = "sk_live_k3y";
  const engineReason = `stream.start url is not a complete rtmp://host[:port]/app/key publish target (rtmp URL has a bad port: rtmp://live.example:x/app/${KEY})`;
  const ws = await open("render", RENDER);
  const ack = (sv: unknown) => ws.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: sv }));
  ws.on("message", (buf: Buffer) => {
    const m = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (m["kind"] !== "directive") return;
    if (m["command"] === "stream.start") {
      ws.send(JSON.stringify({ v: "0.3", kind: "directiveRefused", stateVersion: m["stateVersion"], command: "stream.start", code: "E_BAD_PAYLOAD", reason: engineReason }));
      return;
    }
    ack(m["stateVersion"]);
  });
  ack(state.stateVersion);
  warnings.length = 0;
  const admin = await open("admin", ADMIN);
  await running(admin);
  assert.equal((await send(admin, "stream.start", {}))["status"], "ok");
  assert.ok(await eventually(async () => (await out()).stream === "failed"));
  const o = await out();
  const s = await status();
  const seen = [String(o.streamFailure), JSON.stringify(s["engineRefusal"]), JSON.stringify(s), readFileSync(auditPath, "utf8"), warnings.join("\n")];
  for (const text of seen) assert.ok(!text.includes(KEY), `the key leaked: ${text.slice(0, 300)}`);
  // The reason still says what is wrong and where.
  assert.match(String(o.streamFailure), /E_BAD_PAYLOAD: stream\.start url is not a complete .*rtmp:\/\/live\.example:x\/<redacted>/);
  assert.ok(warnings.some((w) => /the engine refused stream\.start .*rtmp:\/\/live\.example:x\/<redacted>/.test(w)), warnings.join("\n"));
});

test("compatibility: an engine frame kind this control plane does not know leaves the connection and the show alone", { skip: NO_PREFLIGHT }, async () => {
  // What a control plane older than directiveRefused does with it: the frame
  // is not an engine frame it knows, so it answers "invalid envelope", and
  // the engine logs that and carries on. Shown here with a kind this one
  // does not know either.
  const e = await engine();
  const admin = await open("admin", ADMIN);
  await running(admin);
  const render = sockets.find((s) => s !== admin)!;
  const replies: Array<Record<string, unknown>> = [];
  render.on("message", (b: Buffer) => replies.push(JSON.parse(b.toString("utf8")) as Record<string, unknown>));
  render.send(JSON.stringify({ v: "0.3", kind: "someFutureFrame", stateVersion: 1, detail: "x" }));
  assert.ok(await eventually(() => replies.some((m) => (m["error"] as { code?: string } | undefined)?.code === "E_BAD_PAYLOAD")), "answered as an invalid envelope");
  assert.equal(render.readyState, WebSocket.OPEN, "the engine's connection stands");
  e.set({ transport: "live" });
  assert.equal((await send(admin, "stream.start", {}))["status"], "ok");
  assert.ok(await eventually(async () => (await out()).stream === "live"), "the show goes on");
});

// SPEC v0.4.40 row 5 (the operator's ruling of 2026-12-08): START on an
// output the operator is shown FAILED is a fresh start. A START while the
// output is starting, live or recording is still refused by name.
test("START on a FAILED stream is a fresh start; START while starting or live is refused", { skip: NO_PREFLIGHT }, async () => {
  state.outputStartTimeoutMs = 400;
  const e = await engine();
  const admin = await open("admin", ADMIN);
  await running(admin);
  // The publisher dials from here, as stream.start goes out. Reported before
  // the show runs, it is a stream the control plane did not start, which the
  // belief correction (§10.1.4) adopts as live after its 2 s window: under a
  // loaded suite the load and start outlast it and stream.start is refused.
  e.set({ transport: "reconnecting" });
  assert.equal((await send(admin, "stream.start", {}))["status"], "ok");
  const whileStarting = await send(admin, "stream.start", {});
  assert.equal(whileStarting["status"], "error", "refused while starting");
  assert.match(JSON.stringify(whileStarting), /stream already live/);
  assert.ok(await eventually(async () => (await out()).stream === "failed"), "FAILED past the timeout");
  const before = state.streamStart?.version;
  const fresh = await send(admin, "stream.start", {});
  assert.equal(fresh["status"], "ok", JSON.stringify(fresh));
  assert.ok(state.streamStart !== null && state.streamStart.version > (before ?? 0), "the start is measured from the new command");
  assert.equal((await out()).stream, "starting", "a fresh start is STARTING again, not FAILED");
  e.set({ transport: "live" });
  assert.ok(await eventually(async () => (await out()).stream === "live"));
  const whileLive = await send(admin, "stream.start", {});
  assert.equal(whileLive["status"], "error", "refused while live");
  assert.match(JSON.stringify(whileLive), /stream already live/);
});

test("START on a FAILED record is a fresh start; START while starting or recording is refused", { skip: NO_PREFLIGHT }, async () => {
  const e = await engine();
  const admin = await open("admin", ADMIN);
  await running(admin);
  assert.equal((await send(admin, "record.start", {}))["status"], "ok");
  const whileStarting = await send(admin, "record.start", {});
  assert.equal(whileStarting["status"], "error");
  assert.match(JSON.stringify(whileStarting), /already recording/);
  e.set({ take: { state: "failed", reason: "the disk filled" } });
  assert.ok(await eventually(async () => (await out()).record === "failed"));
  // The engine reports the ended take "failed" until a start clears it
  // (`record::feed::clear_ended_take`); the fresh start is accepted from
  // FAILED, and the engine's new take then reads recording.
  const fresh = await send(admin, "record.start", {});
  assert.equal(fresh["status"], "ok", JSON.stringify(fresh));
  e.set({ take: { state: "recording", reason: null } });
  assert.ok(await eventually(async () => (await out()).record === "recording"));
  const whileRecording = await send(admin, "record.start", {});
  assert.equal(whileRecording["status"], "error");
  assert.match(JSON.stringify(whileRecording), /already recording/);
});
