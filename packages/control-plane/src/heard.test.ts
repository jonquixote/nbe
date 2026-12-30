//! SPEC v0.4.46 row 85, §10.6: what the operator says becomes captions. That
//! the microphone is written down, and when each word was said, is the render
//! node's (`crates/nbe-engine/src/hear.rs`, `tests/hear.rs`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { join } from "node:path";
import WebSocket from "ws";

import { AuditLog } from "./audit.js";
import { captionsOutOf } from "./captions.js";
import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { Captioner } from "./heard.js";
import { CommandPayloadSchemas, EngineFrameSchema, type HeardFrame, type HeardWord } from "./protocol.js";
import { MockRenderBridge } from "./render-bridge.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";

/** `text`, said at 150 words a minute from frame `from` on, at 30 frames a second. */
const said = (text: string, from = 300): HeardWord[] => text.split(" ").map((word, i) => ({ word, frame: from + i * 12, frames: 9 }));
const texts = (words: HeardWord[], pause = false, by = new Captioner()) => by.hear(words, pause, 30).map((c) => c.text);

test("words are a caption at the end of a sentence, at a pause, and when no more fit", () => {
  assert.deepEqual(texts(said("The harbour is open")), [], "it may go on");
  assert.deepEqual(texts(said("The harbour is open again."), false), ["The harbour is open again."]);
  assert.deepEqual(texts(said("Good evening"), true), ["Good evening"]);
  // Two words are not a caption of their own when more is said at once.
  assert.deepEqual(texts(said("Yes. The harbour is open."), false), ["Yes. The harbour is open."]);
  // 32 letters to a row, two rows.
  const quick = said("Representatives of the transport administration announced international negotiations").map((w, i) => ({ ...w, frame: 300 + i }));
  assert.deepEqual(texts(quick, true), ["Representatives of the transport\nadministration announced", "international negotiations"]);
});

test("one that is long in the making goes out with what it has", () => {
  const by = new Captioner();
  const words = said("we have been told that all of the ships are in");
  assert.deepEqual(texts(words.slice(0, 8), false, by), []);
  const [first] = by.hear(words.slice(8), false, 30);
  assert.equal(first!.text, "we have been told that all of\nthe");
  assert.deepEqual(first!.words, words.slice(0, 8), "with when each of its words was said");
  assert.deepEqual(texts([], true, by), ["ships are in"]);
  assert.deepEqual(texts([], true, by), [], "and nothing twice");
});

test("a word from before the last one begins a caption of its own", () => {
  const by = new Captioner();
  assert.deepEqual(texts([...said("so it was", 9000), ...said("good evening", 30)], true, by), ["so it was", "good evening"]);
});

test("every caption is one that `caption.cue` takes", () => {
  const words = said("One. Two three four five six seven eight nine ten. " + "x".repeat(32) + " " + "y".repeat(32) + " " + "z".repeat(32) + " end");
  const cues = new Captioner().hear(words, true, 30);
  assert.ok(cues.length > 2);
  for (const cue of cues) assert.equal(CommandPayloadSchemas["caption.cue"].safeParse(cue).success, true, JSON.stringify(cue));
  assert.deepEqual(cues.flatMap((c) => c.words), words, "and no word is lost");
});

test("it is off until the operator says so, and off without a take or a stream", () => {
  const state = new ControlPlaneState();
  const heard = (more: Partial<HeardFrame> = {}): HeardFrame => ({ v: "0.3", kind: "heard", hears: "on", words: said("Good evening."), pause: true, ...more });
  assert.deepEqual(EngineFrameSchema.parse(heard()), heard());
  assert.equal(EngineFrameSchema.safeParse(heard({ words: [{ word: "x".repeat(33), frame: 1, frames: 1 }] })).success, false);
  state.showState = "RUNNING";
  state.recordState = "recording";
  assert.equal(state.captionsOut.hear, false);
  assert.deepEqual(state.captionsHeard(heard()), []);
  state.captionsOut = { ...state.captionsOut, hear: true };
  assert.deepEqual(state.captionsHeard(heard()).map((c) => c.text), ["Good evening."]);
  state.recordState = "idle";
  assert.deepEqual(state.captionsHeard(heard()), []);
  state.streamState = "live";
  // What writes it down has ended in the middle of a sentence.
  assert.deepEqual(state.captionsHeard(heard({ words: said("The ships"), pause: false })), []);
  assert.deepEqual(state.captionsHeard(heard({ words: [], pause: false, hears: "stopped" })).map((c) => c.text), ["The ships"]);
  assert.deepEqual([captionsOutOf(undefined).hear, captionsOutOf({ hear: true }).hear, captionsOutOf({ hear: "yes" }).hear], [false, true, false]);
});

test("a show's rule may have captions, and not say that the operator is written down", async () => {
  const state = new ControlPlaneState();
  const deps: DispatchDeps = { state, bridge: new MockRenderBridge(), persistence: { onDirty: () => {}, flushNow: () => {} } };
  const rule = (payload: Record<string, unknown>) =>
    dispatch(deps, buildRegistry(deps), { connectionId: "c1", role: "operator", byRule: true, envelope: { v: "0.3", id: randomUUID(), command: "captions.set", payload } });
  for (const payload of [{ hear: true }, { on: true, hear: true }, { hear: false }]) await assert.rejects(rule(payload), { code: "E_AUTH" });
  assert.deepEqual(state.captionsOut, { on: false, at: "foot", hear: false }, "nor is the rest of it done");
  await rule({ on: true });
  assert.deepEqual(state.captionsOut, { on: true, at: "foot", hear: false });
});

test("what is heard goes out as captions, dumped words not, and is no change of the show", async (t) => {
  const state = new ControlPlaneState();
  state.showState = "RUNNING";
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { op: "operator", mon: "monitor", render: "render" } },
    audit: new AuditLog(join(tempDir("nbe-heard-audit-"), "audit.jsonl")),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
  });
  const sockets: WebSocket[] = [];
  t.after(async () => {
    for (const s of sockets) s.close();
    await server.close();
  });
  const open = async (role: string, token: string): Promise<[WebSocket, Array<Record<string, unknown>>]> => {
    const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${token}`, "x-nbe-role": role } });
    sockets.push(ws);
    const got: Array<Record<string, unknown>> = [];
    ws.on("message", (b: Buffer) => got.push(JSON.parse(b.toString("utf8")) as Record<string, unknown>));
    await new Promise<void>((res, rej) => ws.once("open", res).once("error", rej));
    return [ws, got];
  };
  const until = async (what: string, is: () => boolean): Promise<void> => {
    for (const by = Date.now() + 10_000; !is(); await new Promise((r) => setTimeout(r, 10))) assert.ok(Date.now() < by, what);
  };
  const [engine, told] = await open("render", "render");
  engine.send(
    JSON.stringify({
      v: "0.3",
      kind: "engineHello",
      engineInstanceId: "engine-1",
      startedAtMs: Date.now(),
      showRunning: true,
      masterFrame: 300,
      lastAppliedStateVersion: state.stateVersion,
      package: null,
      viewItem: null,
      viewItemStartFrame: null,
      previewItem: null,
      visibleOverlays: [],
      fallbackActive: false,
      recording: false,
      streamTransportState: "none",
    }),
  );
  await until("the engine is told how it stands", () => told.some((m) => m["command"] === "show.resync"));
  engine.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: state.stateVersion }));
  const [board, seen] = await open("operator", "op");
  const ask = (command: string, payload: Record<string, unknown>) => {
    const id = randomUUID();
    board.send(JSON.stringify({ v: "0.3", id, command, payload }));
    return until(`reply to ${command}`, () => seen.some((m) => m["requestId"] === id));
  };
  await ask("system.telemetry.subscribe", { intervalMs: 60_000, levels: true });
  const [monitor, watched] = await open("monitor", "mon");
  monitor.send(JSON.stringify({ v: "0.3", id: randomUUID(), command: "system.telemetry.subscribe", payload: { intervalMs: 60_000, levels: true } }));
  await until("the monitor's reply", () => watched.some((m) => m["status"] === "ok"));
  state.captionsOut = { on: true, at: "foot", hear: true };
  state.streamState = "live";

  const version = state.stateVersion;
  const words = said("Good evening to you all.", 330);
  engine.send(JSON.stringify({ v: "0.3", kind: "heard", hears: "on", words, pause: false }));
  await until("the caption", () => told.some((m) => m["command"] === "caption.cue"));
  assert.deepEqual(told.filter((m) => m["command"] === "caption.cue").map((m) => m["payload"]), [{ text: "Good evening to you all.", durationMs: 1680, words }]);
  await until("the words themselves, for the board", () => seen.some((m) => m["kind"] === "heard"));
  assert.ok(seen.some((m) => m["kind"] === "stateChange" && (m["state"] as { captions: { hears: string } }).captions.hears === "on"), "and that it hears");
  assert.deepEqual(state.liveCaptions.map((c) => [c.frame, c.text]), [[330, "Good evening to you all."]]);
  assert.equal(state.stateVersion, version, "a key pressed meanwhile is not refused for it");

  // Said, dumped, and only then in words.
  state.estimatedMasterFrame = () => 660;
  state.streamDelaySeconds = 5;
  state.dumpCaptions();
  engine.send(JSON.stringify({ v: "0.3", kind: "heard", hears: "on", words: said("What a mess this is.", 600), pause: true }));
  await until("the second caption", () => told.filter((m) => m["command"] === "caption.cue").length === 2);
  engine.send(JSON.stringify({ v: "0.3", kind: "audioLevels", busPeakDbfs: { mic: -20 } }));
  await until("what is sent after it", () => watched.some((m) => m["kind"] === "levels"));
  assert.ok(!watched.some((m) => m["kind"] === "heard"), "whoever only watches is not read what is said");
  assert.deepEqual(state.liveCaptions.map((c) => c.text), ["Good evening to you all."], "the live file has none of it, and what was on the air before");
});
