//! The operator-signal lane on a real server and real sockets (SPEC §10.1.2,
//! v0.4.8 row 8; R17 spine part A), the engine scripted by the test: the lane
//! rides every shared surface, the held alert comes from the real dispatcher
//! path, an unacknowledged start raises after the window and not before, R18's
//! fallback answers a sink that really fails, and nothing a client read before
//! changes meaning.

import { test, beforeEach, afterEach } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { ControlPlaneState } from "./state.js";
import { StatePersistence } from "./persistence.js";
import { createControlPlaneServer, type ControlPlaneServer } from "./server.js";
import { NO_PREFLIGHT } from "./test-preflight.js";
import { tempDir } from "./test-tmp.js";

const ADMIN = "admin-token";
const RENDER = "render-token";
const WINDOW = 150;

let server: ControlPlaneServer;
let state: ControlPlaneState;
let auditPath: string;
let warnings: string[];
let pkgPath: string;

function makePackage(): string {
  const dir = tempDir("nbe-lane-");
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

function send(ws: WebSocket, command: string, payload: Record<string, unknown> = {}): Promise<Record<string, unknown>> {
  const id = randomUUID();
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`no response to ${command}`)), 15_000);
    const onMsg = (buf: Buffer) => {
      const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
      if (msg.requestId !== id) return;
      clearTimeout(timer);
      ws.off("message", onMsg);
      resolve(msg);
    };
    ws.on("message", onMsg);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

function collect(ws: WebSocket, kind: string): Record<string, unknown>[] {
  const out: Record<string, unknown>[] = [];
  ws.on("message", (buf: Buffer) => {
    const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (msg.kind === kind) out.push(msg);
  });
  return out;
}

async function until(check: () => boolean, ms = 2000): Promise<boolean> {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    if (check()) return true;
    await new Promise((r) => setTimeout(r, 10));
  }
  return check();
}

/**
 * A scripted engine: it reports every 100 ms (so its report stays fresh), and
 * acknowledges every directive except the commands in `refuse`.
 */
async function engine(
  t: { after: (fn: () => void) => void },
  transport: () => string,
  refuse: Set<string>,
  extra: () => Record<string, unknown> = () => ({}),
): Promise<{ ws: WebSocket }> {
  const ws = conn("render", RENDER);
  ws.on("message", (buf: Buffer) => {
    const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (msg.kind !== "directive" || refuse.has(msg.command as string)) return;
    ws.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: msg.stateVersion }));
  });
  await connect(ws);
  const report = () =>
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
        recordSpaceMib: 0,
        masterClockDriftMs: 0,
        fallbackActive: false,
        degradationRung: 0,
        streamTransportState: transport(),
        ...extra(),
      }),
    );
  report();
  const timer = setInterval(report, 100);
  t.after(() => {
    clearInterval(timer);
    ws.close();
  });
  return { ws };
}

function rows(): Array<Record<string, unknown>> {
  if (!existsSync(auditPath)) return [];
  return readFileSync(auditPath, "utf8")
    .split("\n")
    .filter((l) => l.length > 0)
    .map((l) => JSON.parse(l) as Record<string, unknown>);
}

function alertRows(): Array<Record<string, unknown>> {
  return rows().filter((r) => r["command"] === "alert");
}

const idsOf = (alerts: unknown): string[] => ((alerts as Array<{ id: string }>) ?? []).map((a) => a.id);

async function httpStatus(): Promise<Record<string, unknown>> {
  return (await (await fetch(`http://127.0.0.1:${server.port}/nbe/v0.3/status`)).json()) as Record<string, unknown>;
}

beforeEach(async () => {
  pkgPath = makePackage();
  state = new ControlPlaneState();
  warnings = [];
  auditPath = join(tempDir("nbe-lane-audit-"), "audit.jsonl");
  server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render" } },
    audit: new AuditLog(auditPath),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    showStopGraceMs: WINDOW,
    warn: (m) => warnings.push(m),
  });
});

afterEach(async () => {
  if (server) await server.close();
});

test("an unacknowledged stream.start raises after the window, not before, on every shared surface alike", { skip: NO_PREFLIGHT }, async (t) => {
  // The engine refuses the start, and the probe command below too, so that no
  // later acknowledgement proves the start processed (that hands (b) to (a)).
  // The probe is a fade-from-black off (a routed command that changes nothing
  // on air here); `automation.hold` forwards nothing since v0.4.44 row 1.
  const refuse = new Set(["stream.start", "view.ftb"]);
  await engine(t, () => "none", refuse);
  const admin = conn("admin", ADMIN);
  t.after(() => admin.close());
  const ticks = collect(admin, "telemetry");
  const changes = collect(admin, "stateChange");
  await connect(admin);
  await send(admin, "system.telemetry.subscribe", { intervalMs: 100 });
  const load = await send(admin, "show.load", { packagePath: pkgPath });
  // show.start waits for a connected engine to have the load (#262): under
  // load its ack can come after the start, which is then refused (LOADING).
  assert.ok(await server.awaitApplied(Number(load.stateVersion), 5000), "the engine applied the load");
  assert.equal((await send(admin, "show.start", {})).status, "ok");
  assert.equal((await send(admin, "stream.start", { url: "rtmp://127.0.0.1:9/live/k" })).status, "ok");
  const before = idsOf(((await send(admin, "system.status")).data as Record<string, unknown>).alerts);
  assert.deepEqual(before, [], "inside the window: nothing");
  assert.ok(await until(() => state.alerts.length > 0, 2000), "the window elapses and the alert raises");
  // Another command, so a stateChange frame is pushed after the raise.
  await send(admin, "view.ftb", { on: false });
  await until(() => ticks.length > 0 && idsOf((ticks.at(-1)!.data as Record<string, unknown>).alerts).length > 0, 1000);
  const surfaces = {
    systemStatus: idsOf(((await send(admin, "system.status")).data as Record<string, unknown>).alerts),
    httpStatus: idsOf((await httpStatus()).alerts),
    stateChange: idsOf((changes.at(-1)!.state as Record<string, unknown>).alerts),
    tick: idsOf((ticks.at(-1)!.data as Record<string, unknown>).alerts),
  };
  assert.deepEqual(surfaces, {
    systemStatus: ["command.unacknowledged.stream"],
    httpStatus: ["command.unacknowledged.stream"],
    stateChange: ["command.unacknowledged.stream"],
    tick: ["command.unacknowledged.stream"],
  });
  const alert = state.alerts[0]!;
  assert.deepEqual(Object.keys(alert).sort(), ["auditEvent", "id", "reason", "severity", "since"], "the alert's shape");
  assert.match(alert.reason, /stream\.start \(stateVersion \d+\) was not acknowledged within 150 ms/);
  assert.deepEqual(
    alertRows().map((r) => [r["event"], (r["detail"] as Record<string, unknown>)["edge"], (r["detail"] as Record<string, unknown>)["alert"]]),
    [["command.unacknowledged", "raised", "command.unacknowledged.stream"]],
    "one audit row, on the raise",
  );
  // ~~assert.equal(state.streamState, "live", "part A changes no belief: the
  // control plane still believes live")~~ (§2c, v0.4.8 row 11: the start's
  // claim expired with its window, so the next fresh report, `none`, corrects
  // the belief to `idle` as a detection transaction, and the (b) alert stands.)
  assert.ok(await until(() => state.streamState === "idle", 2000), "row 11: the expired claim gives way to the fresh report");
  const corrected = rows().filter((r) => r["event"] === "belief.corrected");
  assert.deepEqual(
    corrected.map((r) => r["detail"]),
    [{ field: "streamState", from: "live", to: "idle", report: "none", reportAgeMs: (corrected[0]!["detail"] as Record<string, unknown>)["reportAgeMs"] }],
    "one belief.corrected row",
  );
  assert.deepEqual(idsOf(state.alerts), ["command.unacknowledged.stream"], "the expiry alert stands: a correction clears no alert");
  // ~~The handoff: a later acknowledgement proves the start was processed (a
  // refusal), so (b) clears and (a), the standing contradiction, raises.~~
  // (§2c, v0.4.8 row 11: the belief already follows the report, so there is
  // no contradiction for (a) to take over. A later acknowledgement still
  // proves the start was processed and clears (b), and the lane is empty.
  // The handoff itself stays guarded at unit level, in alerts.test.ts, where
  // the lane runs without corrections.)
  refuse.delete("view.ftb");
  await send(admin, "view.ftb", { on: false });
  assert.ok(await until(() => state.alerts.length === 0), "(b) clears on the later acknowledgement");
  assert.equal(state.streamState, "idle");
});

test("held: a show.stop the engine never acknowledges raises outputs.held with its audit row; the explicit stops clear it", { skip: NO_PREFLIGHT }, async (t) => {
  // On the air from the moment it takes `stream.start`, as the render node is.
  // ~~"live" from the start~~: on a busy machine such a report came before the
  // start, and an engine streaming unasked is a true divergence (2026-12-22).
  let transport = "none";
  const { ws } = await engine(t, () => transport, new Set(["show.stop"]));
  ws.on("message", (buf: Buffer) => {
    if ((JSON.parse(buf.toString("utf8")) as Record<string, unknown>)["command"] === "stream.start") transport = "live";
  });
  const admin = conn("admin", ADMIN);
  t.after(() => admin.close());
  await connect(admin);
  const load = await send(admin, "show.load", { packagePath: pkgPath });
  // show.start waits for a connected engine to have the load (#262): under
  // load its ack can come after the start, which is then refused (LOADING).
  assert.ok(await server.awaitApplied(Number(load.stateVersion), 5000), "the engine applied the load");
  assert.equal((await send(admin, "show.start", {})).status, "ok");
  await send(admin, "record.start", {});
  await send(admin, "stream.start", { url: "rtmp://127.0.0.1:9/live/k" });
  await send(admin, "show.stop", {});
  transport = "closed";
  assert.ok(await until(() => idsOf(state.alerts).includes("outputs.held")), "the held alert raises");
  assert.deepEqual(idsOf(state.alerts), ["outputs.held"], "and only it: live beside closed is the held alert's, not a divergence");
  assert.ok(warnings.some((w) => w.startsWith("show.stop: no acknowledgement")), "the console warn stays as it is");
  await send(admin, "record.stop", {});
  await send(admin, "stream.stop", {});
  // ~~"the heal clears it"~~ (§2c, v0.4.8 row 11, §10.1.2's clearing rule for
  // `outputs.held`): a real acknowledgement clears it, here the operator's
  // `record.stop`, which the engine acknowledges only while it is recording.
  assert.ok(await until(() => state.alerts.length === 0), "a later stop's own acknowledgement clears it (path ii)");
  const held = alertRows().filter((r) => (r["detail"] as Record<string, unknown>)["alert"] === "outputs.held");
  assert.deepEqual(
    held.map((r) => [r["event"], (r["detail"] as Record<string, unknown>)["edge"], (r["detail"] as Record<string, unknown>)["severity"]]),
    [
      ["show.stopHeld", "raised", "warning"],
      ["show.stopHeld", "cleared", "warning"],
    ],
  );
  // ~~"the held outputs were stopped"~~ (§2c, v0.4.8 row 11).
  assert.match(String((held[1]!["detail"] as Record<string, unknown>)["cause"]), /^record\.stop acknowledged \(stateVersion \d+\): the stop is witnessed$/);
});

test("held, path (iv): a control-plane restart clears the held alert, as it clears the whole lane (the lane is not persisted)", { skip: NO_PREFLIGHT }, async (t) => {
  await engine(t, () => "closed", new Set(["show.stop"]));
  const admin = conn("admin", ADMIN);
  t.after(() => admin.close());
  await connect(admin);
  const load = await send(admin, "show.load", { packagePath: pkgPath });
  // show.start waits for a connected engine to have the load (#262): under
  // load its ack can come after the start, which is then refused (LOADING).
  assert.ok(await server.awaitApplied(Number(load.stateVersion), 5000), "the engine applied the load");
  assert.equal((await send(admin, "show.start", {})).status, "ok");
  await send(admin, "record.start", {});
  await send(admin, "stream.start", { url: "rtmp://127.0.0.1:9/live/k" });
  await send(admin, "show.stop", {});
  assert.ok(await until(() => idsOf(state.alerts).includes("outputs.held")), "the held alert raises");
  // The restart, as `index.ts` runs it: a new state, restored from what the
  // first one persisted, under a new server.
  const stateFile = join(tempDir("nbe-lane-state-"), "control-plane-state.json");
  const first = new StatePersistence(state, stateFile);
  first.onDirty();
  // The journal is written asynchronously (review4 step 4): wait for it.
  await first.flush();
  await server.close();
  const restarted = new ControlPlaneState();
  new StatePersistence(restarted, stateFile).restore();
  state = restarted;
  server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render" } },
    audit: new AuditLog(auditPath),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    showStopGraceMs: WINDOW,
    warn: (m) => warnings.push(m),
  });
  await new Promise((r) => setTimeout(r, 600)); // let the evaluator run
  assert.deepEqual(idsOf(state.alerts), [], "the restarted lane is empty");
  assert.deepEqual(idsOf((await httpStatus()).alerts), [], "and every surface says so");
});

test("R18: a sink that really fails raises audit.sinkFailed and the health flag, prints one stderr line, and writes no row for itself", async (t) => {
  const admin = conn("admin", ADMIN);
  t.after(() => admin.close());
  await connect(admin);
  await send(admin, "automation.hold", { hold: true }); // the file exists, written once
  // While the sink is broken a command's reply is R18's recorded E_ENGINE frame
  // under a fresh requestId, so these are sent without awaiting a reply.
  const fire = (hold: boolean) => admin.send(JSON.stringify({ v: "0.3", id: randomUUID(), command: "automation.hold", payload: { hold } }));
  const lines: string[] = [];
  const write = process.stderr.write.bind(process.stderr);
  process.stderr.write = ((chunk: string | Uint8Array, ...rest: unknown[]) => {
    if (String(chunk).startsWith("nbe audit sink failed")) lines.push(String(chunk));
    return (write as (...a: unknown[]) => boolean)(chunk, ...rest);
  }) as typeof process.stderr.write;
  t.after(() => {
    process.stderr.write = write;
    chmodSync(auditPath, 0o644);
  });
  chmodSync(auditPath, 0o444);
  fire(false); // its audit write fails
  fire(true); // and again: still one line per episode
  assert.ok(await until(() => state.alerts.some((a) => a.id === "audit.sinkFailed")), "the alert raises");
  const status = await httpStatus();
  assert.deepEqual(
    { alerts: idsOf(status.alerts), health: status.health, stderr: lines.length },
    { alerts: ["audit.sinkFailed"], health: { auditSinkOk: false }, stderr: 1 },
  );
  chmodSync(auditPath, 0o644);
  await send(admin, "automation.hold", { hold: false }); // the sink accepts a write
  assert.ok(await until(() => state.alerts.length === 0), "it clears when the sink works again");
  assert.deepEqual((await httpStatus()).health, { auditSinkOk: true });
  assert.deepEqual(
    alertRows().filter((r) => (r["detail"] as Record<string, unknown>)["alert"] === "audit.sinkFailed"),
    [],
    "no audit row was ever written for the sink's own failure",
  );
});

test("additive: the snapshot keeps every field it had, with the same meaning; lastError is still preflight's", { skip: NO_PREFLIGHT }, async (t) => {
  const admin = conn("admin", ADMIN);
  t.after(() => admin.close());
  await connect(admin);
  await send(admin, "show.load", { packagePath: pkgPath });
  state.lastError = "a previous error";
  await send(admin, "show.preflight", {});
  const data = (await send(admin, "system.status")).data as Record<string, unknown>;
  assert.deepEqual(
    Object.keys(data).sort(),
    [
      "alerts",
      // 2026-12-04, board v2: the buses' and guests' mutes, the live sources
      // on each bus, the View's start frame.
      "audioBuses",
      "automationHold",
      // v0.4.46 row 83: whether the captions go out in the stream.
      "captions",
      // 2026-12-01: the commanded belief beside the operator's output view.
      "commandedRecordState",
      "commandedStreamState",
      // SPEC v0.4.44 row 2: directives a connected render node did not take.
      "directivesDropped",
      // 2026-12-02: the engine's last refused directive, with its reason.
      "engineRefusal",
      "fallbackActive",
      "guests",
      "health",
      "lastError",
      // v0.4.46 row 17: the library's own level in each item that sets one.
      "libraryLevels",
      "masterClockState",
      "package",
      "preflightPassed",
      "previewItem",
      // v0.4.46 row 4: whether the Preview's clip runs or waits on its cue.
      "previewPlaying",
      "previewSources",
      "qualityProfile",
      "recordFailure",
      "recordState",
      "renderNode",
      "showState",
      "stateVersion",
      // v0.4.46 row 14: how far behind the audience is.
      "streamDelaySeconds",
      "streamFailure",
      "streamState",
      // v0.4.46 row 11: who the mic is talking to, off the air.
      "talkback",
      // v0.4.46 row 9: the take the operator's hand holds on the T-bar.
      "tbar",
      "viewItem",
      "viewItemStartFrame",
      "viewSources",
      "visibleOverlays",
    ],
    "the pre-existing fields, plus alerts and health, and (2026-12-01) the output failures and commanded states",
  );
  assert.equal(data.lastError, null, "preflight still writes lastError (a pass clears it)");
});

test("review4 step 8: a clip the engine gave up on, held on the View, is ERROR without the fallback and raises item.failed until the View moves on", async (t) => {
  const { ws } = await engine(t, () => "none", new Set());
  state.viewItem = "A1";
  ws.send(
    JSON.stringify({
      v: "0.3",
      kind: "itemEvent",
      itemRef: "A1",
      event: "decodeError",
      detail: "held: E_CLIP_DECODE: clip clip stopped decoding at source frame 61; the View holds its last frame",
    }),
  );
  assert.ok(await until(() => idsOf(state.alerts).includes("item.failed")), "item.failed raises");
  const alert = state.alerts.find((a) => a.id === "item.failed")!;
  assert.equal(alert.severity, "critical");
  assert.match(alert.reason, /A1 failed on air: held: E_CLIP_DECODE/);
  assert.equal(state.itemStateOf("A1"), "ERROR");
  assert.equal(state.fallbackActive, false, "held: the slate is not up, so the fallback flag is not set");
  assert.ok(
    rows().some((r) => r["event"] === "item.failed" && (r["detail"] as Record<string, unknown> | undefined)?.["edge"] === "raised"),
    "the raise has its audit row",
  );

  // The View moves on (a take of another item): the alert clears.
  state.viewItem = "A2";
  assert.ok(await until(() => !idsOf(state.alerts).includes("item.failed")), "item.failed clears");

  // A decodeError without the held detail keeps today's meaning: ERROR and the fallback flag.
  ws.send(JSON.stringify({ v: "0.3", kind: "itemEvent", itemRef: "A2", event: "decodeError" }));
  assert.ok(await until(() => state.itemStateOf("A2") === "ERROR"));
  assert.equal(state.fallbackActive, true);
  assert.ok(!idsOf(state.alerts).includes("item.failed"), "no held failure, no item.failed");
});

test("v0.4.39: the loudness target in force is audited when the engine reports it, again when it changes, and its clearing at unload", async (t) => {
  let al: Record<string, unknown> = { enabled: false, source: "default", targetLufs: -16, gainDb: 0, profile: "streaming-16", targetSource: "default" };
  state.showState = "RUNNING";
  await engine(t, () => "none", new Set(), () => ({ audioAutoLevel: al }));
  const targetRows = () => rows().filter((r) => r["event"] === "audio.loudnessTarget");
  assert.ok(await until(() => targetRows().length === 1), "the first report audits the target in force");
  const first = targetRows()[0]!;
  assert.equal(first["command"], "engine:report");
  assert.match(String((first["detail"] as Record<string, unknown>)["reason"]), /^loudness target -16 LUFS \(streaming-16, default, not measured\), was none/);
  al = { ...al, targetLufs: -23, profile: "broadcast-23", targetSource: "profile" };
  assert.ok(await until(() => targetRows().length === 2), "a new target is audited once");
  assert.deepEqual((targetRows()[1]!["detail"] as Record<string, unknown>)["to"], { targetLufs: -23, profile: "broadcast-23", targetSource: "profile" });
  state.showState = "UNLOADED";
  assert.ok(await until(() => targetRows().length === 3), "the unload clears it");
  assert.equal((targetRows()[2]!["detail"] as Record<string, unknown>)["to"], null);
  await new Promise((r) => setTimeout(r, 300));
  assert.equal(targetRows().length, 3, "nothing more while nothing changes");
});
