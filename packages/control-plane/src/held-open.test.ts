//! SPEC v0.4.46 row 52, §16.8: a hand holds open what was muted (`held`). When
//! the connection it is on closes, or this process does, it is muted again: a
//! lost release leaves no microphone open.

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { join } from "node:path";
import WebSocket from "ws";

import { AuditLog } from "./audit.js";
import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { journalOf } from "./persistence.js";
import { MockRenderBridge } from "./render-bridge.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };
const MIC = { bus: "mic" };
const HELD = { ...MIC, muted: false, held: true };
const GUEST = { guestId: "G", whipUrl: "http://127.0.0.1:8889/G/whip" };

function desk() {
  const state = new ControlPlaneState();
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: noPersist };
  const run = (command: string, payload: Record<string, unknown>, connectionId = "c1", byRule = false) =>
    dispatch(deps, buildRegistry(deps), {
      connectionId,
      role: "admin",
      envelope: { v: "0.3", id: randomUUID(), command, payload },
      ...(byRule && { byRule: true }),
    });
  return { state, bridge, run };
}

test("what a hand opens is held by its connection, until any later word on that mute", async () => {
  const { state, run } = desk();
  await run("audio.bus.set", { ...MIC, muted: true });
  await run("audio.bus.set", HELD);
  assert.equal(state.audioBuses.get("mic")?.muted, false, "it is open");
  assert.equal(state.heldOpen.get("mic")?.by, "c1");
  await run("audio.bus.set", { ...MIC, gainDb: -6 });
  assert.ok(state.heldOpen.has("mic"), "a fader is no word on it");
  await run("audio.bus.set", { ...MIC, muted: false }, "c2");
  assert.equal(state.heldOpen.size, 0, "opened to stay");
  await run("audio.bus.set", HELD);
  assert.equal(state.heldOpen.size, 0, "open already: nobody's to shut");
});

test("a restart finds it muted", async () => {
  const { state, run } = desk();
  await run("guest.connect", GUEST);
  await run("guest.mute", { guestId: "G", muted: true });
  await run("guest.mute", { guestId: "G", muted: false, held: true });
  await run("audio.bus.set", { ...MIC, muted: true, gainDb: -3 });
  await run("audio.bus.set", HELD);
  const kept = JSON.parse(JSON.stringify(journalOf(state))) as { audioBuses: Record<string, unknown>; guests: Record<string, { muted: boolean }> };
  assert.deepEqual(kept.audioBuses["mic"], { muted: true, gainDb: -3 });
  assert.equal(kept.guests["G"]?.muted, true);
  assert.equal(state.audioBuses.get("mic")?.muted, false, "and until then it is open");
  await run("guest.disconnect", { guestId: "G" });
  assert.deepEqual([...state.heldOpen.keys()], ["mic"], "a guest who left is held by nobody");
});

test("a mute is not held, and a rule holds nothing", async () => {
  const { state, run } = desk();
  await assert.rejects(run("audio.bus.set", { ...MIC, muted: true, held: true }), /only what is opened/);
  await run("audio.bus.set", { ...MIC, muted: true });
  await assert.rejects(run("audio.bus.set", HELD, "rule", true), /no hand/);
  assert.equal(state.audioBuses.get("mic")?.muted, true, "refused before anything changed");
  await run("guest.connect", GUEST);
  await run("guest.mute", { guestId: "G", muted: true });
  await assert.rejects(run("guest.mute", { guestId: "G", muted: false, held: true }, "rule", true), /no hand/);
  assert.equal(state.guests.get("G")?.muted, true);
});

// -- End to end: the board goes away with its hand on the key -----------------

const ADMIN = "admin-token";
const RENDER = "render-token";

async function served(t: { after(f: () => unknown): void }, bridge?: MockRenderBridge) {
  const state = new ControlPlaneState();
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render" } },
    audit: new AuditLog(join(tempDir("nbe-held-open-"), "audit.jsonl")),
    state,
    persistence: noPersist,
    ...(bridge && { bridge }),
    warn: () => {},
  });
  t.after(() => server.close());
  const open = async (role: "admin" | "render" = "admin"): Promise<WebSocket> => {
    const token = role === "admin" ? ADMIN : RENDER;
    const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${token}`, "x-nbe-role": role } });
    t.after(() => ws.close());
    await new Promise<void>((resolve, reject) => {
      ws.once("open", () => resolve());
      ws.once("error", reject);
    });
    return ws;
  };
  return { state, server, open };
}

function send(ws: WebSocket, command: string, payload: Record<string, unknown>): Promise<unknown> {
  const id = randomUUID();
  return new Promise((resolve) => {
    const onMsg = (buf: Buffer) => {
      const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
      if (msg["requestId"] !== id) return;
      ws.off("message", onMsg);
      resolve(msg["status"]);
    };
    ws.on("message", onMsg);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

async function until(check: () => boolean, ms = 3000): Promise<boolean> {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline && !check()) await new Promise((r) => setTimeout(r, 10));
  return check();
}

test("end to end: the board that held it open goes away, and it is muted; another board going away changes nothing", async (t) => {
  const bridge = new MockRenderBridge();
  const { state, open } = await served(t, bridge);
  const board = await open();
  const other = await open();
  assert.equal(await send(board, "guest.connect", GUEST), "ok");
  for (const [command, whose] of [["audio.bus.set", MIC], ["guest.mute", { guestId: "G" }]] as const) {
    assert.equal(await send(board, command, { ...whose, muted: true }), "ok");
    assert.equal(await send(board, command, { ...whose, muted: false, held: true }), "ok");
  }
  bridge.drain();
  other.close();
  await new Promise((r) => setTimeout(r, 200));
  assert.equal(state.audioBuses.get("mic")?.muted, false, "the hand is still on it");
  board.close();
  assert.ok(await until(() => state.heldOpen.size === 0), "nobody holds it");
  assert.equal(state.audioBuses.get("mic")?.muted, true);
  assert.equal(state.guests.get("G")?.muted, true);
  assert.deepEqual(
    bridge.drain().map((d) => [d.command, d.payload]),
    [["audio.bus.set", { ...MIC, muted: true }], ["guest.mute", { guestId: "G", muted: true }]],
    "and the engine is told",
  );
});

test("end to end: with no engine to tell, the next one is told that it is muted", async (t) => {
  const { state, server, open } = await served(t);
  const engine = await open("render");
  assert.ok(await until(() => server.wsBridge.renderNodeCount() === 1));
  const board = await open();
  assert.equal(await send(board, "audio.bus.set", { ...MIC, muted: true }), "ok");
  assert.equal(await send(board, "audio.bus.set", HELD), "ok");
  engine.close();
  assert.ok(await until(() => server.wsBridge.renderNodeCount() === 0));
  assert.equal(state.audioBuses.get("mic")?.muted, false, "the hand is still on it");
  board.close();
  assert.ok(await until(() => state.heldOpen.size === 0));
  const told = state.resyncSnapshot() as { audioBuses: Record<string, { muted: boolean }> };
  assert.equal(told.audioBuses["mic"]?.muted, true);
});

test("an opening that is undone is muted though its fader has moved since", async () => {
  const { state, run } = desk();
  await run("audio.bus.set", { ...MIC, muted: true });
  const before = state.captureOnAir();
  await run("audio.bus.set", HELD, "c1");
  const after = state.captureOnAir();
  await run("audio.bus.set", { ...MIC, gainDb: -12 });
  assert.deepEqual(state.restoreOnAir(before, after), { restored: ["heldOpen[mic]"], conflicted: ["audioBuses[mic]"] });
  assert.deepEqual(state.audioBuses.get("mic"), { muted: true, gainDb: -12 });
  assert.equal(state.heldOpen.size, 0);
});

interface Resync {
  audioBuses: Record<string, { muted: boolean }>;
  guestLevels: Record<string, { muted: boolean; return?: { muted: boolean } }>;
}
/** When a stand-in engine refuses a mute: at once, while its reply waits, or after the reply has gone. */
const REFUSED = { now: 0, soon: 150, late: 600 };

/** One that takes everything until `refuse`, and then no mute. */
function engineOn(ws: WebSocket) {
  const engine = { refuse: null as keyof typeof REFUSED | null, resyncs: [] as Resync[], refused: 0 };
  ws.on("message", (buf: Buffer) => {
    const d = JSON.parse(buf.toString("utf8")) as { kind?: string; command: string; stateVersion: number; payload: Record<string, unknown> };
    if (d.kind !== "directive") return;
    if (d.command === "show.resync") engine.resyncs.push(d.payload as unknown as Resync);
    const say = (frame: Record<string, unknown>) => ws.send(JSON.stringify({ v: "0.3", stateVersion: d.stateVersion, ...frame }));
    if (engine.refuse === null || d.payload["muted"] !== true) return say({ kind: "appliedStateVersion" });
    engine.refused += 1;
    setTimeout(() => say({ kind: "directiveRefused", command: d.command, code: "E_ENGINE", reason: "it will not" }), REFUSED[engine.refuse]);
  });
  return engine;
}

const RETURN = { bus: "guestReturn", guestId: "G" };
const WHOSE: Array<[string, string, Record<string, unknown>, (r: Resync) => boolean | undefined]> = [
  ["the host", "audio.bus.set", MIC, (r) => r.audioBuses["mic"]?.muted],
  ["a guest", "guest.mute", { guestId: "G" }, (r) => r.guestLevels["G"]?.muted],
  ["what a guest hears", "audio.bus.set", RETURN, (r) => r.guestLevels["G"]?.return?.muted],
];
for (const [name, command, whose, muted] of WHOSE) {
  for (const when of ["now", "late"] as const) {
    test(`end to end: ${name}, and an engine that refuses the mute (${when}) is resynced with it muted`, async (t) => {
      const { state, server, open } = await served(t);
      const engine = engineOn(await open("render"));
      assert.ok(await until(() => server.wsBridge.renderNodeCount() === 1));
      const board = await open();
      assert.equal(await send(board, "guest.connect", GUEST), "ok");
      assert.equal(await send(board, command, { ...whose, muted: true }), "ok");
      assert.equal(await send(board, command, { ...whose, muted: false, held: true }), "ok");
      const before = engine.resyncs.length;
      engine.refuse = when;
      // The hand lets go, and it is refused: still open, and still held.
      assert.equal(await send(board, command, { ...whose, muted: true }), when === "now" ? "error" : "ok");
      assert.ok(await until(() => muted(state.resyncSnapshot() as unknown as Resync) === false && state.heldOpen.size === 1));
      board.close();
      assert.ok(await until(() => engine.refused === 2), "the mute is tried once more as the board goes");
      assert.ok(await until(() => engine.resyncs.length > before), "and then the engine is resynced");
      assert.equal(muted(engine.resyncs.at(-1)!), true);
      assert.equal(state.heldOpen.size, 0);
    });
  }
}

test("end to end: whoever's mute is refused, what a board that is gone held open is muted", async (t) => {
  const { state, server, open } = await served(t);
  const engine = engineOn(await open("render"));
  assert.ok(await until(() => server.wsBridge.renderNodeCount() === 1));
  const [board, other] = [await open(), await open()];
  assert.equal(await send(board, "audio.bus.set", { ...MIC, muted: true }), "ok");
  assert.equal(await send(board, "audio.bus.set", HELD), "ok");
  const before = engine.resyncs.length;
  engine.refuse = "soon";
  // The other's mute waits for the engine's word while the board goes.
  const reply = send(other, "audio.bus.set", { ...MIC, muted: true });
  assert.ok(await until(() => engine.refused === 1));
  board.close();
  assert.equal(await reply, "error");
  assert.ok(await until(() => engine.resyncs.length > before), "the engine is resynced");
  assert.equal(engine.resyncs.at(-1)!.audioBuses["mic"]?.muted, true);
  assert.equal(state.audioBuses.get("mic")?.muted, true);
  assert.equal(state.heldOpen.size, 0);
});
