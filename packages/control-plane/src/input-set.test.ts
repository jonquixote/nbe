//! SPEC v0.4.46 row 39: which camera and which microphone the show has is
//! chosen on the board (`input.set`).
//!
//! The control plane keeps the choice: it is this Mac's, not the show's, so
//! the next show has it, a restarted control plane still knows it, and a
//! restarted render node is told it. What there is to choose from is the
//! render node's to say (`devices`), and only who may choose is told the
//! names. The engine's half is `crates/nbe-engine/tests/input_devices.rs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import WebSocket from "ws";

import { AuditLog } from "./audit.js";
import { buildRegistry, dispatch, roleAllowed, type DispatchDeps } from "./dispatch.js";
import { StatePersistence, changesOnAirIntent } from "./persistence.js";
import { EngineFrameSchema, PROTOCOL_VERSION, type DevicesFrame } from "./protocol.js";
import { MockRenderBridge } from "./render-bridge.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { NO_PREFLIGHT } from "./test-preflight.js";
import { tempDir } from "./test-tmp.js";

const CAM = "camera:main";

function makeDeps(): { deps: DispatchDeps; bridge: MockRenderBridge; state: ControlPlaneState } {
  const state = new ControlPlaneState();
  const bridge = new MockRenderBridge();
  return { deps: { state, bridge, persistence: { onDirty: () => {}, flushNow: () => {} } }, bridge, state };
}

const run = (d: DispatchDeps, command: string, payload: Record<string, unknown>, role = "operator", byRule = false) =>
  dispatch(d, buildRegistry(d), {
    connectionId: "c1",
    role: role as never,
    byRule,
    envelope: { v: "0.3", id: randomUUID(), command, payload },
  });

const devices = (inputs: DevicesFrame["inputs"] = [], webcam: DevicesFrame["webcam"] = { state: "off" }): DevicesFrame => ({
  v: PROTOCOL_VERSION,
  kind: "devices",
  cameras: [
    { id: "built-in", name: "FaceTime HD Camera" },
    { id: "phone", name: "Ana's iPhone Camera" },
  ],
  microphones: [{ id: "desk", name: "USB desk" }],
  inputs,
  webcam,
});

test("a rule of a show never chooses a camera or a microphone", async () => {
  // A show can come from anyone, and it brings its rules with it.
  const { deps, bridge, state } = makeDeps();
  await assert.rejects(run(deps, "input.set", { input: CAM, device: "phone" }, "operator", true), { code: "E_AUTH" });
  assert.deepEqual(bridge.drain(), [], "nothing is opened");
  assert.equal(state.inputSettings.size, 0, "and nothing is kept");
});

test("the render node is given the whole setting, whichever half of it was changed", async () => {
  const { deps, bridge, state } = makeDeps();
  await run(deps, "input.set", { input: CAM, device: "phone" });
  await run(deps, "input.set", { input: CAM, mirror: true });
  await run(deps, "input.set", { input: CAM, device: "auto" });
  await run(deps, "input.set", { input: "mic", device: "none" });
  assert.deepEqual(
    bridge.drain().map((d) => [d.command, d.payload]),
    [
      ["input.set", { input: CAM, device: "phone", mirror: false }],
      ["input.set", { input: CAM, device: "phone", mirror: true }],
      ["input.set", { input: CAM, device: "auto", mirror: true }],
      ["input.set", { input: "mic", device: "none", mirror: false }],
    ],
  );
  const kept = { [CAM]: { device: "auto", mirror: true }, mic: { device: "none", mirror: false } };
  assert.deepEqual(state.resyncSnapshot().inputs, kept, "a render node that starts anew");
  assert.deepEqual(state.changesForLoad(), { inputs: kept }, "and one that loads a show");
});

test("how the microphone sounds is kept a choice at a time, and said to the board (v0.4.46 row 56)", async () => {
  const { deps, bridge, state } = makeDeps();
  await run(deps, "input.set", { input: "mic", device: "desk" });
  await run(deps, "input.set", { input: "mic", hissOff: true });
  await run(deps, "input.set", { input: "mic", tone: "warm", even: "gentle" });
  await run(deps, "input.set", { input: "mic", hissOff: false });
  const all = { device: "desk", mirror: false, hissOff: false, tone: "warm", even: "gentle" };
  assert.deepEqual(bridge.drain().at(-1)?.payload, { input: "mic", ...all }, "the whole of it");
  assert.deepEqual(state.changesForLoad(), { inputs: { mic: all } }, "and with the next show");
  state.noteDevices(devices([{ input: CAM, state: "on", runs: true }, { input: "mic", state: "on", runs: true }]));
  const said = (state.devicesView() as { inputs: Array<{ input: string; sound?: unknown }> }).inputs;
  assert.deepEqual(said.map((i) => i.sound), [undefined, { hissOff: false, tone: "warm", even: "gentle" }], "a camera has none");
  state.inputSettings.delete("mic");
  const untouched = (state.devicesView() as { inputs: Array<{ sound?: unknown }> }).inputs[1]!.sound;
  assert.deepEqual(untouched, { hissOff: false, tone: "natural", even: "off" }, "as it comes");
});

test("only an input can be set, and only to something", async () => {
  const { deps, bridge, state } = makeDeps();
  for (const payload of [
    { input: CAM },
    { input: "guest:g1", device: "auto" },
    { input: "camera:", device: "auto" },
    { input: "camera:a/b", device: "auto" },
    { input: "mic", mirror: true },
    { input: CAM, hissOff: true },
    { input: CAM, tone: "warm" },
    { input: CAM, even: "off" },
    { input: "mic", tone: "loud" },
    { input: CAM, device: "" },
    { input: CAM, device: "x".repeat(257) },
  ]) {
    await assert.rejects(run(deps, "input.set", payload), (e: { code?: string }) => e.code === "E_BAD_PAYLOAD", JSON.stringify(payload));
  }
  assert.deepEqual([bridge.drain(), state.inputSettings.size], [[], 0]);
});

test("a device's name is told to who may choose it, and to nobody else", async () => {
  const { deps, state } = makeDeps();
  assert.ok(EngineFrameSchema.safeParse(devices()).success);
  assert.ok(state.noteDevices(devices([{ input: CAM, device: "built-in", state: "on", runs: true }])));
  assert.ok(!state.noteDevices(devices([{ input: CAM, device: "built-in", state: "on", runs: true }])), "the same again");
  assert.ok(state.noteDevices(devices([{ input: CAM, device: "phone", name: "Ana's iPhone Camera", state: "failed", reason: "It gives no picture.", runs: true }])));
  await run(deps, "input.set", { input: CAM, device: "phone", mirror: true });
  const view = async (role: string) => ((await run(deps, "show.getState", {}, role)).data as { devices?: unknown }).devices;
  assert.deepEqual(await view("operator"), {
    cameras: devices().cameras,
    microphones: devices().microphones,
    webcam: { on: false, state: "off", reason: null },
    inputs: [
      { input: CAM, device: "phone", name: "Ana's iPhone Camera", state: "failed", reason: "It gives no picture.", runs: true, asked: "phone", mirror: true },
    ],
  });
  for (const role of ["producer", "monitor"]) {
    assert.ok(!roleAllowed(role as never, "input.set"), role);
    assert.equal(await view(role), undefined, role);
  }
  assert.ok(!JSON.stringify([state.statusSnapshot(), state.showStateView()]).includes("Ana's"));
});

test("a restart and another show keep what was chosen", async () => {
  const path = join(tempDir("nbe-inputs-"), "state.json");
  const { deps, state } = makeDeps();
  await run(deps, "input.set", { input: CAM, device: "phone", mirror: true });
  state.inputSettings.set("mic", { device: 7 as never, mirror: false });
  const before = new StatePersistence(state, path);
  before.onDirty();
  before.flushNow();
  await before.settled();
  assert.ok(changesOnAirIntent("input.set"), "written before the reply");
  const next = new ControlPlaneState();
  new StatePersistence(next, path).restore();
  assert.deepEqual([...next.inputSettings], [[CAM, { device: "phone", mirror: true }]], "and what does not read is dropped");
  next.unloadPackage();
  assert.equal(next.inputSettings.size, 1);
});

test("a device the render node refuses is not kept; every board is told when one comes or goes", { skip: NO_PREFLIGHT }, async (t) => {
  const state = new ControlPlaneState();
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { op: "operator", render: "render" } },
    audit: new AuditLog(join(tempDir("nbe-inputs-audit-"), "audit.jsonl")),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
  });
  const sockets: WebSocket[] = [];
  t.after(async () => {
    for (const s of sockets) s.close();
    await server.close();
  });
  const open = async (role: string, token: string): Promise<WebSocket> => {
    const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${token}`, "x-nbe-role": role } });
    sockets.push(ws);
    await new Promise<void>((res, rej) => ws.once("open", res).once("error", rej));
    return ws;
  };
  const board = await open("operator", "op");
  const heard: Array<Record<string, unknown>> = [];
  board.on("message", (b: Buffer) => heard.push(JSON.parse(b.toString("utf8")) as Record<string, unknown>));
  const until = async (what: string, is: (m: Record<string, unknown>) => boolean): Promise<Record<string, unknown>> => {
    for (const by = Date.now() + 10_000; Date.now() < by; await new Promise((r) => setTimeout(r, 10))) {
      const at = heard.findIndex(is);
      if (at >= 0) return heard.splice(at, 1)[0]!;
    }
    throw new Error(`no ${what}: ${JSON.stringify(heard.map((h) => h["kind"] ?? h["status"]))}`);
  };
  const send = async (command: string, payload: Record<string, unknown>, baseStateVersion?: number) => {
    const id = randomUUID();
    board.send(JSON.stringify({ v: "0.3", id, command, payload, baseStateVersion }));
    return until(`reply to ${command}`, (m) => m["requestId"] === id);
  };

  // An engine that has every device but `gone`.
  const engine = await open("render", "render");
  const say = (frame: Record<string, unknown>) => engine.send(JSON.stringify({ v: PROTOCOL_VERSION, ...frame }));
  engine.on("message", (b: Buffer) => {
    const m = JSON.parse(b.toString("utf8")) as { kind?: string; command?: string; stateVersion?: number; payload?: { device?: string } };
    if (m.kind !== "directive") return;
    if (m.payload?.device === "gone") {
      say({ kind: "directiveRefused", stateVersion: m.stateVersion, command: m.command, code: "E_NOT_FOUND", reason: "it is not connected" });
    } else say({ kind: "appliedStateVersion", stateVersion: m.stateVersion });
  });
  say({
    kind: "engineHello",
    engineInstanceId: "engine-1",
    startedAtMs: Date.now(),
    showRunning: false,
    masterFrame: null,
    lastAppliedStateVersion: state.stateVersion,
    package: null,
    viewItem: null,
    viewItemStartFrame: null,
    previewItem: null,
    visibleOverlays: [],
    fallbackActive: false,
    recording: false,
    streamTransportState: "none",
  });
  const says = (m: Record<string, unknown>, key: string) => m["kind"] === "stateChange" && (m["changed"] as string[]).includes(key);
  // The show is not another one because a device came: a key that was pressed
  // on what the operator saw before it is not refused for it.
  const seen = (await send("system.status", {}))["stateVersion"] as number;
  say({ ...devices([{ input: CAM, device: "built-in", state: "on", runs: true }]) });
  const news = await until("news of the devices", (m) => says(m, "devices"));
  assert.equal(news["stateVersion"], seen);

  const ok = await send("input.set", { input: CAM, device: "phone" }, seen);
  assert.equal(ok["status"], "ok", JSON.stringify(ok));
  await until("news of the choice", (m) => says(m, "inputSettings"));
  const refused = await send("input.set", { input: CAM, device: "gone" });
  assert.equal(refused["status"], "error", JSON.stringify(refused));
  assert.deepEqual(state.inputSettings.get(CAM), { device: "phone", mirror: false }, "the one before");
});
