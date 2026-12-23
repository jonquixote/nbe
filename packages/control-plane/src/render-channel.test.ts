//! Prompt 02c: SPEC v0.3.2 conformance for the render channel and push frames.
//! §5.4.1 stateChange, §5.9.4 show.resync, §5.9.5 appliedStateVersion and the
//! show.stop grace window, §16.0 authorization, §16.4 item.reset,
//! §16 E_RATE_LIMITED, §10.4 status completeness.
//!
//! Every test here fails if its behaviour is removed — that is the point of
//! writing them: the previous round shipped a directive path that delivered
//! nothing and a grace window that waited for nothing, and both suites passed.

import { test, beforeEach, afterEach } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { ControlPlaneState } from "./state.js";
import { createControlPlaneServer, RateLimiter, type ControlPlaneServer } from "./server.js";
import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { MockRenderBridge } from "./render-bridge.js";
import { CpError, RESYNC_COMMAND } from "./protocol.js";
import { NO_PREFLIGHT } from "./test-preflight.js";
import { tempDir } from "./test-tmp.js";

const ADMIN = "admin-token";
const RENDER = "render-token";
const OPERATOR = "operator-token";
const MONITOR = "monitor-token";

// A wedged `nbe-preflight` used to hang this whole suite: `show.load` never
// answered, and the unbounded child process kept Node's event loop open, so the
// suite reported its results and never exited. The bound lives in
// `runPreflight` now; this keeps the suite's share of it short, well inside
// `send()`'s own 15 s deadline, so a wedged binary produces named failures in
// seconds instead of minutes.
process.env.NBE_PREFLIGHT_TIMEOUT_MS ??= "5000";

let server: ControlPlaneServer;
let state: ControlPlaneState;
let pkgPath: string;
let warnings: string[];

function makePackage(): string {
  const dir = tempDir("nbe-02c-");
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
        // An image, not video: these packages exercise the command bus, not
        // media. Prompt 05 gave preflight real decode, so a placeholder file
        // declared as video is now correctly rejected.
        { id: "A1_clip", kind: "image", source: "media/A1.png" },
      ],
      scenes: [{ id: "SCN_A1", elements: [{ id: "main", kind: "clip", z: 1, assetId: "A1_clip" }] }],
      rundown: { id: "R", items: [{ id: "A1", kind: "sceneRef", sceneRef: "SCN_A1" }] },
      control: { bindings: [] },
    }),
  );
  return dir;
}

/** show.load shells out to nbe-preflight; skip cleanly when it is not built. */

function conn(role: string, token: string): WebSocket {
  return new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, {
    headers: { authorization: `Bearer ${token}`, "x-nbe-role": role },
  });
}

function connect(ws: WebSocket): Promise<void> {
  return new Promise((resolve, reject) => {
    ws.once("open", () => resolve());
    ws.once("error", reject);
  });
}

/**
 * A command, with a deadline.
 *
 * This had no timeout while its sibling `until()` did, and the asymmetry cost a
 * whole CI run: when the `nbe-preflight` binary is not resolvable, `show.load`
 * never answers, this promise never settles, every test still reports `ok` and
 * the process never exits — so CI hits a wall-clock limit instead of reporting
 * a failure. A suite that hangs tells you less than a suite that fails, because
 * the failure names the cause.
 */
function send(
  ws: WebSocket,
  command: string,
  payload: Record<string, unknown> = {},
  timeoutMs = 15_000,
): Promise<Record<string, unknown>> {
  const id = randomUUID();
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      ws.off("message", onMsg);
      reject(
        new Error(
          `no response to "${command}" within ${timeoutMs} ms — if this is ` +
            `show.load, the nbe-preflight binary is probably not resolvable`,
        ),
      );
    }, timeoutMs);
    const onMsg = (buf: Buffer) => {
      const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
      if (msg.requestId === id) {
        clearTimeout(timer);
        ws.off("message", onMsg);
        resolve(msg);
      }
    };
    ws.on("message", onMsg);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

/** Collects every frame of one `kind` as it arrives. */
function collect(ws: WebSocket, kind: string): Record<string, unknown>[] {
  const out: Record<string, unknown>[] = [];
  ws.on("message", (buf: Buffer) => {
    const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (msg.kind === kind) out.push(msg);
  });
  return out;
}

async function until(check: () => boolean, ms = 1000): Promise<void> {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    if (check()) return;
    await new Promise((r) => setTimeout(r, 5));
  }
  throw new Error("condition never became true");
}

beforeEach(async () => {
  pkgPath = makePackage();
  state = new ControlPlaneState();
  warnings = [];
  const tmp = tempDir("nbe-audit-");
  server = await createControlPlaneServer({
    // These tests are of other things than delivery: commands run with no
    // render node connected, as before SPEC v0.4.44 row 2.
    acceptCommandsWithoutRenderNode: true,
    port: 0,
    auth: {
      tokens: { [ADMIN]: "admin", [RENDER]: "render", [OPERATOR]: "operator", [MONITOR]: "monitor" },
    },
    audit: new AuditLog(join(tmp, "audit.jsonl")),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    showStopGraceMs: 150,
    warn: (m) => warnings.push(m),
  });
});

afterEach(async () => {
  if (server) await server.close();
});

// ---------------------------------------------------------------------------
// §5.4.1 server-push frames
// ---------------------------------------------------------------------------

test("stateChange: one frame per accepted command, carrying the response stateVersion", async () => {
  const ws = conn("admin", ADMIN);
  await connect(ws);
  const frames = collect(ws, "stateChange");

  const r = await send(ws, "automation.hold", { hold: true });
  assert.equal(r.status, "ok");
  await until(() => frames.length === 1);
  assert.equal(frames.length, 1, "exactly one stateChange per accepted command");
  assert.equal(frames[0]!.stateVersion, r.stateVersion, "frame carries the response's stateVersion");
  assert.deepEqual(frames[0]!.changed, ["automationHold"], "the state's key that changed, and no other");
  ws.close();
});

test("stateChange: a rejected command emits no frame", async () => {
  const ws = conn("admin", ADMIN);
  await connect(ws);
  const frames = collect(ws, "stateChange");

  const r = await send(ws, "preview.set", { itemRef: "nope" });
  assert.equal(r.status, "error");
  await new Promise((res) => setTimeout(res, 60));
  assert.equal(frames.length, 0, "a rejection must not announce a state change");
  ws.close();
});

test("stateChange frames do not go to render sessions", async () => {
  const render = conn("render", RENDER);
  await connect(render);
  const stateFrames = collect(render, "stateChange");
  const admin = conn("admin", ADMIN);
  await connect(admin);
  await send(admin, "automation.hold", { hold: true });
  await new Promise((res) => setTimeout(res, 60));
  assert.equal(stateFrames.length, 0, "render nodes receive directives, not state frames");
  admin.close();
  render.close();
});

// ---------------------------------------------------------------------------
// ZERO-COPY Phase 2: the record tap's path choice reaches an operator.
test("an engineTelemetry tick carrying recordTapPath parses and the field is readable", async () => {
  // The claim these fields exist for is OPERATOR VISIBILITY, so tolerating them
  // is not enough — they have to arrive readable. The schema is `.strict()`, so
  // before the fields were added a tick carrying them was rejected WHOLE:
  // `unrecognized_keys ["recordTapPath","recordTapReason"]`. Not the field
  // dropped — the entire §10.1 tick refused, every tick, from the moment Phase 3
  // started populating it.
  const ws = conn("admin", ADMIN);
  await connect(ws);
  const ticks = collect(ws, "telemetry");
  const sub = await send(ws, "system.telemetry.subscribe", { intervalMs: 100 });
  assert.equal(sub.status, "ok");

  // §10.1.1 on the control plane's own tick: present BEFORE any engine frame,
  // stubbed rather than missing. Without this the wait below could settle on a
  // tick that simply lacks the key and the test would still read green.
  await until(() => ticks.length >= 1, 3000);
  const first = ticks.at(-1)!.data as Record<string, unknown>;
  assert.equal(
    first.recordTapPath,
    "none",
    "§10.1.1: the field is stubbed before any take, never absent",
  );
  assert.equal(first.recordTapReason, "none");

  const render = conn("render", RENDER);
  await connect(render);
  render.send(
    JSON.stringify({
      v: "0.3",
      kind: "engineTelemetry",
      ts: Date.now(),
      masterClockFrame: 10,
      droppedFramesTotal: 0,
      renderGpuTimeMs: 4.2,
      decodeSessions: 0,
      vramUsedMib: 100,
      textureCacheUsedMib: 0,
      streamBufferMs: -1,
      recordSpaceMib: 0,
      masterClockDriftMs: 0,
      fallbackActive: false,
      degradationRung: 0,
      recordTapPath: "cpuReadback",
      recordTapReason: "ProbeUnavailable",
    }),
  );
  // `!== undefined` was the predicate here until the stub landed; it is now
  // satisfied by the very first tick, so the wait would return before the
  // engine frame arrived and the assertion below would read `"none"`. Wait for
  // the VALUE the engine sent.
  await until(
    () =>
      ticks.length >= 1 &&
      (ticks.at(-1)!.data as Record<string, unknown>).recordTapPath === "cpuReadback",
    3000,
  );
  const data = ticks.at(-1)!.data as Record<string, unknown>;
  assert.equal(
    data.recordTapPath,
    "cpuReadback",
    "the path must be readable by an operator, not merely accepted",
  );
  assert.equal(
    data.recordTapReason,
    "ProbeUnavailable",
    "a fallback is only visible if its reason survives the wire",
  );
});

// SPEC §10.1, ratified v0.4.6: the stream transport's own state reaches an
// operator. The same claim as the recordTapPath test above — visibility, not
// tolerance — for the one wire field that can show a redial: `streamState` is
// the commanded one and stays "live" through it (§9.5).
test("an engineTelemetry tick carrying streamTransportState parses and the field is readable", async () => {
  const ws = conn("admin", ADMIN);
  await connect(ws);
  const ticks = collect(ws, "telemetry");
  const sub = await send(ws, "system.telemetry.subscribe", { intervalMs: 100 });
  assert.equal(sub.status, "ok");

  // §10.1.1: present before any engine frame, stubbed rather than missing.
  await until(() => ticks.length >= 1, 3000);
  const first = ticks.at(-1)!.data as Record<string, unknown>;
  assert.equal(
    first.streamTransportState,
    "none",
    "§10.1.1: the field is stubbed before any stream, never absent",
  );

  const render = conn("render", RENDER);
  await connect(render);
  render.send(
    JSON.stringify({
      v: "0.3",
      kind: "engineTelemetry",
      ts: Date.now(),
      masterClockFrame: 4242,
      droppedFramesTotal: 0,
      renderGpuTimeMs: 4.2,
      decodeSessions: 0,
      vramUsedMib: 100,
      textureCacheUsedMib: 0,
      streamBufferMs: 0,
      recordSpaceMib: 0,
      masterClockDriftMs: 0,
      fallbackActive: false,
      degradationRung: 0,
      streamTransportState: "reconnecting",
    }),
  );
  // Wait for proof THIS engine frame was merged — its distinctive
  // masterClockFrame — never for mere presence of the field, which the stub
  // satisfies from the first tick (the recordTapPath lesson above). Waiting on
  // a sibling rather than on the field itself means a dropped forward fails on
  // the readable assertion below, not on a timeout.
  await until(
    () =>
      ticks.length >= 1 &&
      (ticks.at(-1)!.data as Record<string, unknown>).masterClockFrame === 4242,
    3000,
  );
  const data = ticks.at(-1)!.data as Record<string, unknown>;
  assert.equal(
    data.streamTransportState,
    "reconnecting",
    "a redial must be readable by an operator, not merely accepted",
  );
  render.close();
  ws.close();
});

// SPEC v0.4.7 candidate B1: the engine's audioLevelCrossing reaches the
// control plane's consumer — parsed by the `.strict()` schema, handed over
// intact, from a render session only, and a malformed one is refused whole.
test("an audioLevelCrossing frame from the render node reaches the engine-event consumer intact", async () => {
  const got: Record<string, unknown>[] = [];
  const off = server.onEngineEvent((f) => got.push(f as unknown as Record<string, unknown>));
  try {
    const frame = {
      v: "0.3",
      kind: "audioLevelCrossing",
      ts: 1768000000123.25,
      bus: "mic",
      thresholdDbfs: -12,
      direction: "rising",
      levelDbfs: -3.5,
      masterFrame: 54012,
    };
    // Not from a monitor session: engine frames are render-role only (§5.9.3).
    const monitor = conn("monitor", MONITOR);
    await connect(monitor);
    monitor.send(JSON.stringify(frame));
    // Malformed: no bus. `.strict()` with every field required — refused whole.
    const render = conn("render", RENDER);
    await connect(render);
    const { bus: _noBus, ...noBus } = frame;
    render.send(JSON.stringify(noBus));
    render.send(JSON.stringify(frame));
    // Wait on the SERVER having processed the three frames, not on the
    // consumer, so a dropped hand-off fails on the assertion below instead of
    // on a timeout: a later message on the render connection is answered only
    // after them (per-connection order). A render session may not command, so
    // the answer is E_AUTH — its arrival is the ordering proof.
    const reply = await send(render, "system.status", {});
    assert.equal(reply.status, "error");
    assert.equal(got.length, 1, "exactly the well-formed render-session frame is consumed");
    assert.deepEqual(got[0], frame, "the crossing reaches its consumer with every field intact");
    monitor.close();
    render.close();
  } finally {
    off();
  }
});

// §5.9.4 show.resync
// ---------------------------------------------------------------------------

test("show.resync is the first directive on a render connection", async () => {
  const render = conn("render", RENDER);
  const directives = collect(render, "directive");
  await connect(render);
  await until(() => directives.length >= 1);
  assert.equal(directives[0]!.command, RESYNC_COMMAND, "resync must precede every other directive");
  const payload = directives[0]!.payload as Record<string, unknown>;
  for (const key of ["showState", "viewItem", "previewItem", "itemStates", "sceneStates", "visibleOverlays", "automationHold", "stateVersion"]) {
    assert.ok(key in payload, `resync snapshot missing ${key}`);
  }
  render.close();
});

test("a render node connecting mid-show is resynced, and its seq starts at 0", async () => {
  const admin = conn("admin", ADMIN);
  await connect(admin);
  await send(admin, "automation.hold", { hold: true });
  const versionAtJoin = state.stateVersion;

  // Node joins after the state has already moved.
  const render = conn("render", RENDER);
  const directives = collect(render, "directive");
  await connect(render);
  await until(() => directives.length >= 1);

  assert.equal(directives[0]!.command, RESYNC_COMMAND);
  assert.equal(directives[0]!.seq, 0, "a fresh connection starts at seq 0 (§5.9.2)");
  const payload = directives[0]!.payload as Record<string, unknown>;
  assert.equal(payload.stateVersion, versionAtJoin, "snapshot carries the current version");
  assert.equal(payload.automationHold, true, "snapshot reflects state the node never saw");
  admin.close();
  render.close();
});

test("resyncRequest gets a fresh snapshot on that connection", async () => {
  const render = conn("render", RENDER);
  const directives = collect(render, "directive");
  await connect(render);
  await until(() => directives.length >= 1);

  render.send(JSON.stringify({ v: "0.3", kind: "resyncRequest", reason: "seqGap" }));
  await until(() => directives.length >= 2);
  assert.equal(directives[1]!.command, RESYNC_COMMAND);
  render.close();
});

// ---------------------------------------------------------------------------
// §5.9.5 appliedStateVersion and the show.stop grace window
// ---------------------------------------------------------------------------
//
// v0.4.8 row 6 (the (C) fix, 2026-10-14): `show.stop` is the only directive,
// and the control plane learns the outputs' state from ITS acknowledgement —
// the exact version, never a later one, and never at send.

// The exact strings (`dispatch.ts`). ~~"show.stop: graceful output shutdown
// exceeded 2 s; force-stopping outputs"~~ (§2c, 2026-10-14): one text named
// both outcomes, and the control plane no longer force-stops anything.
const HELD_WARNING = "show.stop: no acknowledgement within 2 s; outputs held until an explicit record.stop / stream.stop";
const FORCE_WARNING = "show.stop: force: outputs abandoned without a graceful shutdown";

/** Acks every directive of `command` on `render`, after `delayMs`, as the engine does once applied. */
function ackOn(render: WebSocket, command: string, delayMs = 0, onDirective?: (sv: number) => void): void {
  render.on("message", (buf: Buffer) => {
    const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (msg.kind !== "directive" || msg.command !== command) return;
    onDirective?.(msg.stateVersion as number);
    setTimeout(
      () => render.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: msg.stateVersion })),
      delayMs,
    );
  });
}

test("show.stop: acknowledged within the window is graceful; the outputs go idle on the ack, not at send", { skip: NO_PREFLIGHT }, async () => {
  const admin = conn("admin", ADMIN);
  await connect(admin);
  const render = conn("render", RENDER);
  const directives = collect(render, "directive");
  await connect(render);
  ackOn(render, "show.load"); // an engine acks the load before show.start is accepted (state.engineNotLoaded)

  assert.ok(await server.awaitApplied(Number((await send(admin, "show.load", { packagePath: pkgPath })).stateVersion), 2000), "the engine applied the load");
  await send(admin, "show.start", {});
  state.recordState = "recording"; // active outputs to quiesce
  state.streamState = "live";

  // The engine sees show.stop, quiesces (60 ms here), then acknowledges it.
  // Between the send and the ack the control plane must still hold the
  // outputs' prior state: it cannot know them yet.
  let atSend: [string, string] | null = null;
  ackOn(render, "show.stop", 60, () => {
    atSend = [state.recordState, state.streamState];
  });

  const r = await send(admin, "show.stop", { quiesceOutputs: true, force: false });
  assert.equal(r.status, "ok");
  assert.deepEqual(atSend, ["recording", "live"], "between the send and the ack the outputs are held, not idle");
  assert.equal(state.showState, "STOPPED");
  assert.equal(state.recordState, "idle", "idle once the ack arrived");
  assert.equal(state.streamState, "idle", "idle once the ack arrived");
  assert.deepEqual(warnings, [], "an acknowledged stop logs no force warning");
  const after = directives.filter((d) => (d.stateVersion as number) >= (r.stateVersion as number));
  assert.deepEqual(
    after.map((d) => [d.command, d.stateVersion]),
    [["show.stop", r.stateVersion]],
    "show.stop is the only directive, at the dispatcher's version: no record.stop / stream.stop bundle",
  );
  admin.close();
  render.close();
});

test("show.stop: unacknowledged times out, logs the exact warning, and HOLDS the outputs", { skip: NO_PREFLIGHT }, async () => {
  const admin = conn("admin", ADMIN);
  await connect(admin);
  // Connected but silent: a timeout, or an ack the engine withheld because a
  // quiesce failed — the control plane cannot tell the two apart.
  const render = conn("render", RENDER);
  await connect(render);
  ackOn(render, "show.load"); // an engine acks the load before show.start is accepted (state.engineNotLoaded)

  assert.ok(await server.awaitApplied(Number((await send(admin, "show.load", { packagePath: pkgPath })).stateVersion), 2000), "the engine applied the load");
  await send(admin, "show.start", {});
  state.recordState = "recording";
  state.streamState = "live";

  const r = await send(admin, "show.stop", { quiesceOutputs: true, force: false });
  assert.equal(r.status, "ok");
  assert.deepEqual(warnings, [HELD_WARNING], "the timeout branch must be reachable in production, with the exact string");
  assert.equal(state.showState, "STOPPED");
  assert.equal(state.recordState, "recording", "not acknowledged: the control plane cannot know, so it holds");
  // ~~"live"~~ (§2c, v0.4.8 row 11): a live stream's belief becomes `held`,
  // §5.9.5's limbo, at the window's expiry; the recording stays `recording`.
  assert.equal(state.streamState, "held", "not acknowledged: the control plane cannot know, so it holds");
  admin.close();
  render.close();
});

test("show.stop: a later directive's acknowledgement does not stand in for the stop's own", { skip: NO_PREFLIGHT }, async () => {
  // A window long enough to hold a tick of the ticker's once-a-second expiry.
  await server.close();
  server = await createControlPlaneServer({
    acceptCommandsWithoutRenderNode: true,
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render", [OPERATOR]: "operator", [MONITOR]: "monitor" } },
    audit: new AuditLog(join(tempDir("nbe-audit-"), "audit.jsonl")),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    showStopGraceMs: 2500,
    warn: (m) => warnings.push(m),
  });
  const admin = conn("admin", ADMIN);
  await connect(admin);
  const render = conn("render", RENDER);
  await connect(render);
  ackOn(render, "show.load"); // an engine acks the load before show.start is accepted (state.engineNotLoaded)

  assert.ok(await server.awaitApplied(Number((await send(admin, "show.load", { packagePath: pkgPath })).stateVersion), 2000), "the engine applied the load");
  await send(admin, "show.start", {});
  state.recordState = "recording";

  // The engine never acknowledges show.stop (its quiesce failed), but a
  // directive the control plane sends inside the window IS acknowledged, at
  // a higher version. An "at or above" wait would take that as the stop's.
  // ~~A second operator's command~~ (v0.4.44 row 8: a command waits for the
  // stop's turn); the control plane's own directives still go out inside it:
  // here the ticker's expiry, which bumps and sends ticker.override.
  let laterVersion: number | null = null;
  ackOn(render, "ticker.override", 0, (sv) => {
    laterVersion = sv;
  });
  let fired = false;
  render.on("message", (buf: Buffer) => {
    const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (fired || msg.kind !== "directive" || msg.command !== "show.stop") return;
    fired = true;
    state.tickerItems = [{ text: "expired", priority: 1, expiresAtMs: Date.now() - 1 }];
  });

  const r = await send(admin, "show.stop", { quiesceOutputs: true, force: false });
  assert.equal(r.status, "ok");
  assert.ok(fired, "the expiring item was planted inside the window");
  assert.ok(
    laterVersion !== null && laterVersion > (r.stateVersion as number),
    `the ticker's expiry was acknowledged inside the window, above the stop's version (${laterVersion} > ${r.stateVersion})`,
  );
  assert.deepEqual(warnings, [HELD_WARNING], "the stop was never acknowledged: warned");
  assert.equal(state.recordState, "recording", "held: a later ack is not the stop's outcome");
  admin.close();
  render.close();
});

test("show.stop holds its turn through its wait: another connection's command sent inside it runs after the stop replies (v0.4.44 row 8)", { skip: NO_PREFLIGHT }, async () => {
  const admin = conn("admin", ADMIN);
  await connect(admin);
  const second = conn("admin", ADMIN);
  await connect(second);
  const render = conn("render", RENDER);
  await connect(render);
  ackOn(render, "show.load");

  assert.ok(await server.awaitApplied(Number((await send(admin, "show.load", { packagePath: pkgPath })).stateVersion), 2000), "the engine applied the load");
  await send(admin, "show.start", {});
  state.recordState = "recording";

  // The engine never acknowledges show.stop; a second operator's command is
  // sent the moment the stop's directive reaches it, inside the window.
  let ftbVersion: number | null = null;
  ackOn(render, "view.ftb", 0, (sv) => {
    ftbVersion = sv;
  });
  const order: string[] = [];
  let later: Promise<Record<string, unknown>> | null = null;
  render.on("message", (buf: Buffer) => {
    const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (later || msg.kind !== "directive" || msg.command !== "show.stop") return;
    later = send(second, "view.ftb", { on: false }).then((reply) => {
      order.push("view.ftb");
      return reply;
    });
  });

  const r = await send(admin, "show.stop", { quiesceOutputs: true, force: false });
  order.push("show.stop");
  assert.ok(later, "the second command was sent inside the window");
  const l = await later!;
  assert.deepEqual(order, ["show.stop", "view.ftb"], "the second command waited for the stop's turn");
  assert.equal(r.status, "ok");
  assert.equal(l["status"], "ok");
  assert.ok((l["stateVersion"] as number) > (r.stateVersion as number), "and ran after it, in stateVersion");
  assert.ok(ftbVersion !== null && ftbVersion > (r.stateVersion as number), "view.ftb ran after the stop, at a later version");
  assert.deepEqual(warnings, [HELD_WARNING], "the stop was never acknowledged: warned");
  assert.equal(state.recordState, "recording", "held");
  admin.close();
  second.close();
  render.close();
});

test("show.stop: a reconnect's resync at the stop's own version does not stand in for the stop's acknowledgement", { skip: NO_PREFLIGHT }, async () => {
  const admin = conn("admin", ADMIN);
  await connect(admin);
  const first = conn("render", RENDER);
  await connect(first);
  ackOn(first, "show.load"); // an engine acks the load before show.start is accepted (state.engineNotLoaded)

  assert.ok(await server.awaitApplied(Number((await send(admin, "show.load", { packagePath: pkgPath })).stateVersion), 2000), "the engine applied the load");
  await send(admin, "show.start", {});
  state.streamState = "live";

  // The stop reaches the first render connection, which drops before applying
  // it. The engine reconnects inside the window, and its resync is stamped
  // with the control plane's version — during the wait, the stop's own. The
  // resync carries no output state, so its acknowledgement is not the stop's.
  let resyncVersion: number | null = null;
  first.on("message", (buf: Buffer) => {
    const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (msg.kind !== "directive" || msg.command !== "show.stop") return;
    first.close();
    const second = conn("render", RENDER);
    second.on("message", (b: Buffer) => {
      const m = JSON.parse(b.toString("utf8")) as Record<string, unknown>;
      if (m.kind === "directive" && m.command === RESYNC_COMMAND) {
        resyncVersion = m.stateVersion as number;
        second.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: m.stateVersion }));
      }
    });
  });

  const r = await send(admin, "show.stop", { quiesceOutputs: true, force: false });
  assert.equal(r.status, "ok");
  assert.equal(resyncVersion, r.stateVersion, "the reconnect's resync was acknowledged at the stop's own version");
  assert.deepEqual(warnings, [HELD_WARNING], "the stop itself was never acknowledged");
  // ~~"live"~~ (§2c, v0.4.8 row 11): `held`, §5.9.5's limbo.
  assert.equal(state.streamState, "held", "held: a resync's acknowledgement says nothing about the stop");
  admin.close();
});

test("show.stop: a resync requested on the same connection inside the window does not stand in either", { skip: NO_PREFLIGHT }, async () => {
  const admin = conn("admin", ADMIN);
  await connect(admin);
  const render = conn("render", RENDER);
  await connect(render);
  ackOn(render, "show.load"); // an engine acks the load before show.start is accepted (state.engineNotLoaded)

  assert.ok(await server.awaitApplied(Number((await send(admin, "show.load", { packagePath: pkgPath })).stateVersion), 2000), "the engine applied the load");
  await send(admin, "show.start", {});
  state.recordState = "recording";

  // The engine meets a gap on the stop itself (an earlier directive was
  // dropped on the way), so it does not apply it: it asks for a resync, and
  // acknowledges that, at the stop's version.
  let resyncVersion: number | null = null;
  render.on("message", (buf: Buffer) => {
    const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (msg.kind !== "directive") return;
    if (msg.command === "show.stop") {
      render.send(JSON.stringify({ v: "0.3", kind: "resyncRequest", reason: "seqGap" }));
    } else if (msg.command === RESYNC_COMMAND && resyncVersion === null && state.showState === "STOPPED") {
      resyncVersion = msg.stateVersion as number;
      render.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: msg.stateVersion }));
    }
  });

  const r = await send(admin, "show.stop", { quiesceOutputs: true, force: false });
  assert.equal(r.status, "ok");
  assert.equal(resyncVersion, r.stateVersion, "the requested resync was acknowledged at the stop's own version");
  assert.deepEqual(warnings, [HELD_WARNING]);
  assert.equal(state.recordState, "recording", "held");
  admin.close();
  render.close();
});

test("show.stop force: the control plane still waits for the ack, warns, and goes idle on it", { skip: NO_PREFLIGHT }, async () => {
  const admin = conn("admin", ADMIN);
  await connect(admin);
  const render = conn("render", RENDER);
  await connect(render);
  ackOn(render, "show.load"); // an engine acks the load before show.start is accepted (state.engineNotLoaded)

  assert.ok(await server.awaitApplied(Number((await send(admin, "show.load", { packagePath: pkgPath })).stateVersion), 2000), "the engine applied the load");
  await send(admin, "show.start", {});
  state.streamState = "live";
  let atSend: string | null = null;
  ackOn(render, "show.stop", 30, () => {
    atSend = state.streamState;
  });

  const r = await send(admin, "show.stop", { quiesceOutputs: false, force: true });
  assert.equal(r.status, "ok");
  assert.equal(atSend, "live", "held until the engine acknowledges the abandon");
  assert.equal(state.streamState, "idle");
  assert.deepEqual(warnings, [FORCE_WARNING], "force, acknowledged: the force warning (§16.1's truth table: warning logged)");
  admin.close();
  render.close();
});

test("show.stop with no active output: forwarded, no wait, no warning", { skip: NO_PREFLIGHT }, async () => {
  const admin = conn("admin", ADMIN);
  await connect(admin);
  const render = conn("render", RENDER); // silent: nothing to wait for
  const directives = collect(render, "directive");
  await connect(render);
  ackOn(render, "show.load"); // an engine acks the load before show.start is accepted (state.engineNotLoaded)

  assert.ok(await server.awaitApplied(Number((await send(admin, "show.load", { packagePath: pkgPath })).stateVersion), 2000), "the engine applied the load");
  await send(admin, "show.start", {});
  const t0 = Date.now();
  const r = await send(admin, "show.stop", {});
  assert.equal(r.status, "ok");
  assert.ok(Date.now() - t0 < 150, `no wait without an active output (took ${Date.now() - t0} ms; the test window is 150)`);
  assert.deepEqual(warnings, []);
  await until(() => directives.some((d) => d.command === "show.stop"));
  admin.close();
  render.close();
});

test("appliedStateVersion: recorded per session; a stale value is ignored", async () => {
  const render = conn("render", RENDER);
  await connect(render);
  ackOn(render, "show.load"); // an engine acks the load before show.start is accepted (state.engineNotLoaded)
  await new Promise((r) => setTimeout(r, 30));

  render.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: 10 }));
  await new Promise((r) => setTimeout(r, 30));
  const statusAfter10 = await fetchStatus();
  assert.equal((statusAfter10.renderNode as Record<string, unknown>).lastAppliedStateVersion, 10);

  render.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: 4 }));
  await new Promise((r) => setTimeout(r, 30));
  const statusAfterStale = await fetchStatus();
  assert.equal(
    (statusAfterStale.renderNode as Record<string, unknown>).lastAppliedStateVersion,
    10,
    "a lower stateVersion must not move the applied marker backwards",
  );
  render.close();
});

async function fetchStatus(): Promise<Record<string, unknown>> {
  const res = await fetch(`http://127.0.0.1:${server.port}/nbe/v0.3/status`);
  return (await res.json()) as Record<string, unknown>;
}

// ---------------------------------------------------------------------------
// §10.1.1 qualityProfile: effective (engine) over requested (manifest)
// ---------------------------------------------------------------------------

test("qualityProfile reports the engine's effective profile, falling back to the manifest's", async () => {
  const ws = conn("admin", ADMIN);
  await connect(ws);
  const ticks = collect(ws, "telemetry");

  // Requested profile, with no engine report yet.
  state.qualityProfile = "pro";
  const sub = await send(ws, "system.telemetry.subscribe", { intervalMs: 100 });
  assert.equal(sub.status, "ok");
  await until(() => ticks.length >= 1, 2000);
  assert.equal(
    (ticks.at(-1)!.data as Record<string, unknown>).qualityProfile,
    "pro",
    "with no engine report the control plane reports what the show asked for",
  );

  // A render node reports a lower effective profile; it wins.
  const render = conn("render", RENDER);
  await connect(render);
  render.send(
    JSON.stringify({
      v: "0.3",
      kind: "engineTelemetry",
      ts: Date.now(),
      masterClockFrame: 10,
      droppedFramesTotal: 0,
      renderGpuTimeMs: 4.2,
      decodeSessions: 0,
      vramUsedMib: 100,
      textureCacheUsedMib: 0,
      streamBufferMs: -1,
      recordSpaceMib: 0,
      masterClockDriftMs: 0,
      fallbackActive: false,
      degradationRung: 0,
      qualityProfile: "consumer",
    }),
  );
  const before = ticks.length;
  await until(
    () =>
      ticks.length > before &&
      (ticks.at(-1)!.data as Record<string, unknown>).qualityProfile === "consumer",
    2000,
  );
  ws.close();
  render.close();
});

// ---------------------------------------------------------------------------
// §10.4 status completeness
// ---------------------------------------------------------------------------

test("GET /status carries all seven Section 10.4 fields", async () => {
  const status = await fetchStatus();
  for (const key of [
    "showState", // show load state
    "masterClockState", // master clock state
    "renderNode", // render node health
    "streamState", // stream health
    "recordState", // recording health
    "preflightPassed", // preflight state
    "lastError", // last error
  ]) {
    assert.ok(key in status, `status is missing the §10.4 field ${key}`);
  }
});

// ---------------------------------------------------------------------------
// §16.0 authorization matrix, §16 E_RATE_LIMITED, §16.4 item.reset
// ---------------------------------------------------------------------------

test("authorization matrix: monitor is read-only, operator is live, plugin.reload is admin-only", async () => {
  const monitor = conn("monitor", MONITOR);
  const operator = conn("operator", OPERATOR);
  await Promise.all([connect(monitor), connect(operator)]);

  const cases: Array<[WebSocket, string, "ok" | "error"]> = [
    [monitor, "system.status", "ok"],
    [monitor, "view.fallback", "error"],
    [monitor, "show.load", "error"],
    [operator, "view.fallback", "ok"],
    [operator, "system.status", "ok"],
    [operator, "show.load", "error"], // producer/admin only
    [operator, "show.start", "error"], // admin only — going to air is not an operator call
    [operator, "plugin.reload", "error"], // admin only — it loads code
  ];
  for (const [ws, command, expected] of cases) {
    const payload =
      command === "show.load" ? { packagePath: pkgPath } : command === "plugin.reload" ? { pluginId: "p" } : {};
    const r = await send(ws, command, payload);
    assert.equal(r.status, expected, `${command} for this role should be ${expected}`);
    if (expected === "error" && command !== "show.load") {
      assert.equal((r.error as Record<string, unknown>).code, "E_AUTH", `${command} must fail with E_AUTH`);
    }
  }
  monitor.close();
  operator.close();
});

test("rate limiting returns E_RATE_LIMITED and does not bump stateVersion", async () => {
  const deps: DispatchDeps = {
    state,
    bridge: new MockRenderBridge(),
    persistence: { onDirty: () => {}, flushNow: () => {} },
    rateLimiter: { allow: () => false },
  };
  const registry = buildRegistry(deps);
  const before = state.stateVersion;
  await assert.rejects(
    () =>
      dispatch(deps, registry, {
        connectionId: "c1",
        role: "admin",
        envelope: { v: "0.3", id: randomUUID(), command: "automation.hold", payload: { hold: true } },
      }),
    (e: unknown) => e instanceof CpError && e.code === "E_RATE_LIMITED",
  );
  assert.equal(state.stateVersion, before, "a rate-limited command mutates nothing");
});

test("a drag is never refused and never costs the next CUT; a flood still is refused (v0.4.46 row 32)", () => {
  for (const held of ["view.tbar", "audio.bus.set", "audio.sceneLevel.set", "element.set"]) {
    let now = 0;
    const limiter = new RateLimiter(undefined, undefined, () => now);
    // Ten seconds under the hand, a value a frame, as the board sends it.
    for (let frame = 0; frame < 300; frame++, now += 1000 / 30) assert.ok(limiter.allow("board", held), `${held}, frame ${frame}`);
    for (const next of ["view.cut", "view.fallback", "audio.duck", "element.toggle"]) assert.ok(limiter.allow("board", next), `${next} after ${held}`);
    let taken = 0;
    for (let i = 0; i < 1000; i++) if (limiter.allow("flood", held)) taken++;
    assert.equal(taken, 60, `${held}: at once, a second's worth and no more`);
  }
  // Every other command keeps its family's burst of 10.
  const limiter = new RateLimiter(undefined, undefined, () => 0);
  let taken = 0;
  for (let i = 0; i < 30; i++) if (limiter.allow("board", i % 2 ? "ticker.override" : "ticker.setSource")) taken++;
  assert.equal(taken, 10);
});

test("what the board reads as the show changes never costs the operator a command (v0.4.46 row 40)", () => {
  let now = 0;
  const limiter = new RateLimiter(undefined, undefined, () => now);
  // An element dragged for three seconds: each move is a change the board
  // reads the show again for.
  for (let frame = 0; frame < 90; frame++, now += 1000 / 30) {
    assert.ok(limiter.allow("board", "element.set"), `the drag, frame ${frame}`);
    assert.ok(limiter.allow("board", "show.getState"), `the board's reading, frame ${frame}`);
  }
  for (const next of ["show.stop", "show.start", "view.fallback"]) assert.ok(limiter.allow("board", next), `${next} after it`);
  let taken = 0;
  for (let i = 0; i < 1000; i++) if (limiter.allow("flood", "show.getState")) taken++;
  assert.equal(taken, 60, "a flood of it is still refused");
});

test("item.reset clears DONE/MISSING/ERROR and refuses anything else", { skip: NO_PREFLIGHT }, async () => {
  const admin = conn("admin", ADMIN);
  await connect(admin);
  await send(admin, "show.load", { packagePath: pkgPath });

  // READY: nothing to reset.
  let r = await send(admin, "item.reset", { itemId: "A1" });
  assert.equal(r.status, "error");
  assert.equal((r.error as Record<string, unknown>).code, "E_FORBIDDEN_STATE");

  // ERROR -> READY.
  state.markError("A1");
  r = await send(admin, "item.reset", { itemId: "A1" });
  assert.equal(r.status, "ok");
  assert.equal(state.itemStateOf("A1"), "READY");

  // Unrecoverable stays ERROR (Section 17.3's terminal row).
  state.markError("A1");
  state.unrecoverableItems.add("A1");
  r = await send(admin, "item.reset", { itemId: "A1" });
  assert.equal(r.status, "error");
  assert.equal(state.itemStateOf("A1"), "ERROR");
  admin.close();
});

// ---------------------------------------------------------------------------
// §16.1 show.start warnings policy
// ---------------------------------------------------------------------------

test("show.start refuses a warnings-only package unless allowWarnings is passed", async () => {
  // Drive the state directly: this is the policy gate, not the preflight run.
  state.showState = "LOADED";
  state.preflightPassed = false;
  state.preflightWarnings = ["loudness -15.2 LUFS approaching tolerance"];
  const admin = conn("admin", ADMIN);
  await connect(admin);

  let r = await send(admin, "show.start", {});
  assert.equal(r.status, "error");
  assert.equal((r.error as Record<string, unknown>).code, "E_FORBIDDEN_STATE");
  assert.match(String((r.error as Record<string, unknown>).message), /allowWarnings/);
  assert.equal(state.showState, "LOADED", "a refused start must not change the show state");

  r = await send(admin, "show.start", { allowWarnings: true });
  assert.equal(r.status, "ok");
  assert.equal(state.showState, "RUNNING");
  admin.close();
});

// ---------------------------------------------------------------------------
// Per-subscriber deprecation cursors
// ---------------------------------------------------------------------------

test("every telemetry subscriber sees the deprecation warning, not just the first", async () => {
  const a = conn("admin", ADMIN);
  const b = conn("admin", ADMIN);
  await Promise.all([connect(a), connect(b)]);
  const ticksA = collect(a, "telemetry");
  const ticksB = collect(b, "telemetry");

  // Assert the subscriptions took: an unchecked E_BAD_PAYLOAD here (the
  // schema floor is 100 ms) silently turns the rest of this test into a
  // three-second wait for ticks that were never going to arrive.
  for (const ws of [a, b]) {
    const sub = await send(ws, "system.telemetry.subscribe", { intervalMs: 100 });
    assert.equal(sub.status, "ok");
  }
  // `program.fallback` is a deprecated alias that succeeds unconditionally —
  // the warning only rides the tick when the aliased command was accepted.
  const r = await send(a, "program.fallback", {});
  assert.equal(r.status, "ok");

  const sawWarning = (ticks: Record<string, unknown>[]) =>
    ticks.some((t) => {
      const data = t.data as { deprecationWarnings?: Array<{ command: string }> };
      return (data.deprecationWarnings ?? []).some((w) => w.command === "program.fallback");
    });

  await until(() => sawWarning(ticksA) && sawWarning(ticksB), 3000);
  a.close();
  b.close();
});
