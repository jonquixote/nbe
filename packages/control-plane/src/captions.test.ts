//! SPEC §16.11 `caption.cue`, §10.6 (v0.4.42 row 2; the operator's ruling 8
//! of 2026-12-08, "captions yes"): a caption cue is one or two lines of at
//! most 42 characters, on screen 0.5 to 15 s (4 s when not given). The
//! control plane checks it, refuses it unless the show runs and a take
//! records (the engine writes it beside the take, and would keep it nowhere
//! else), and forwards it as sent, with the duration filled in.

//!
//! v0.4.42 row 3: a cue accepted while a stream is active is also kept for
//! the live sidecar, stamped with the control plane's estimate of the master
//! frame, and `GET /nbe/v0.3/captions.vtt` serves the stream's cues as WebVTT
//! timed from the stream's first frame (`streamBaseFrame`, the engine's
//! report); 404 while no stream reports one.

import { test } from "node:test";
import assert from "node:assert/strict";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { captionsOutOf, packageCues, pushAiring, renderVtt, vttTimestamp, type Airing, type ItemCaptions } from "./captions.js";
import type { EngineHelloFrame } from "./protocol.js";
import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { ControlPlaneState, type PackageInfo } from "./state.js";
import { journalOf } from "./persistence.js";
import { MockRenderBridge } from "./render-bridge.js";
import { createControlPlaneServer } from "./server.js";
import { indexPackage } from "./package.js";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { tempDir } from "./test-tmp.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };

function pkgInfo(): PackageInfo {
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.3",
    qualityProfile: undefined,
    items: new Map(),
    sequences: new Set(["R"]),
    scenes: new Map(),
    elements: new Map(),
    overlays: new Set(),
    templates: new Set(),
    breakingTemplates: new Set(),
    tickerExists: false,
    clockElements: new Set(),
    plugins: new Set(),
    automationRules: new Set(),
    automation: [],
    bindings: new Map(),
    assets: new Map(),
    transitionPresets: new Map(),
    fallbackAssetId: undefined,
  } as PackageInfo;
}

function makeDeps(): { deps: DispatchDeps; state: ControlPlaneState; bridge: MockRenderBridge } {
  const state = new ControlPlaneState();
  state.loadPackage(pkgInfo());
  const bridge = new MockRenderBridge();
  return { deps: { state, bridge, persistence: noPersist }, state, bridge };
}

async function run(d: DispatchDeps, payload: Record<string, unknown>, role = "operator", command = "caption.cue") {
  return dispatch(d, buildRegistry(d), {
    connectionId: "c1",
    role: role as never,
    envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
  });
}

function recording(): ReturnType<typeof makeDeps> {
  const m = makeDeps();
  m.state.showState = "RUNNING";
  m.state.recordState = "recording";
  return m;
}

test("caption.cue while a take records goes to the engine as sent, its duration filled in", async () => {
  const { deps, bridge } = recording();
  await run(deps, { text: "Good evening\nfrom the newsroom", durationMs: 2500 });
  await run(deps, { text: "  Headlines at the top of the hour  " });
  const sent = bridge.drain().filter((d) => d.command === "caption.cue");
  assert.deepEqual(
    sent.map((d) => d.payload),
    [
      { text: "Good evening\nfrom the newsroom", durationMs: 2500 },
      { text: "  Headlines at the top of the hour  ", durationMs: 4000 },
    ],
  );
});

test("caption.cue is refused unless the show runs and a take records or a stream is live, and nothing is forwarded", async () => {
  const idle = makeDeps();
  await assert.rejects(() => run(idle.deps, { text: "hi" }), /E_FORBIDDEN_STATE.*|show is not running/);
  idle.state.showState = "RUNNING";
  await assert.rejects(() => run(idle.deps, { text: "hi" }), (e: Error) => {
    assert.match(String((e as { code?: string }).code ?? e.message), /E_FORBIDDEN_STATE/);
    assert.match(e.message, /no take is recording and no stream is live/);
    return true;
  });
  assert.equal(idle.bridge.drain().filter((d) => d.command === "caption.cue").length, 0);
  assert.deepEqual(idle.state.liveCaptions, []);
});

test("a cue while a stream is live is kept for the live sidecar on the estimated master frame; a take alone keeps none; a load empties it", async () => {
  const { deps, state, bridge } = makeDeps();
  state.showState = "RUNNING";
  state.noteMasterFrame(900, Date.now()); // a clock that has not advanced: the estimate is the report
  state.recordState = "recording";
  await run(deps, { text: "take only" });
  assert.deepEqual(state.liveCaptions, [], "a take alone: the engine keeps it, not the live sidecar");
  state.recordState = "idle";
  state.streamState = "live";
  await run(deps, { text: "on the stream", durationMs: 1500 });
  state.streamState = "held";
  await run(deps, { text: "still the stream" });
  assert.deepEqual(state.liveCaptions, [
    { frame: 900, text: "on the stream", durationMs: 1500 },
    { frame: 900, text: "still the stream", durationMs: 4000 },
  ]);
  assert.equal(bridge.drain().filter((d) => d.command === "caption.cue").length, 3, "each goes to the engine");
  state.loadPackage(pkgInfo());
  assert.deepEqual(state.liveCaptions, [], "a load starts the show with no cue");
});

/** v0.4.46 row 83: DUMP takes the words too, and speech is in words only after it was said. */
test("what was dumped is in no caption, not in one that comes later either; what was said around it is", async () => {
  const { deps, state } = makeDeps();
  state.showState = "RUNNING";
  state.streamState = "live";
  state.streamDelaySeconds = 10;
  state.noteMasterFrame(1000, Date.now());
  const fps = state.pkg!.houseRate;
  const now = 1000;
  const say = (text: string, ...frames: number[]) =>
    run(deps, { text, durationMs: 500, words: frames.map((frame) => ({ word: "word", frame, frames: 5 })) });
  await say("long before", now - 14 * fps);
  await say("held, and heard already", now - 3 * fps);
  await run(deps, { text: "typed at the press" });
  assert.equal(state.liveCaptions.length, 3);
  await run(deps, {}, "operator", "stream.dump");
  await say("the bad word, heard late", now - fps);
  await say("begun before it, ended in it", now - 12 * fps, now - 5 * fps);
  await say("after it", now + 2 * fps);
  assert.deepEqual(state.liveCaptions.map((c) => c.text), ["long before", "after it"]);
  state.loadPackage(pkgInfo());
  await say("of another show", now - fps).catch(() => undefined);
  state.showState = "RUNNING";
  state.streamState = "live";
  await say("of another show", now - fps);
  assert.deepEqual(state.liveCaptions.map((c) => c.text), ["of another show"], "it was the last one's dump");
});

test("the captions go out in the stream when the operator says so, and it is kept: over a show, in the status, and in what a render node is told", async () => {
  const { deps, state, bridge } = makeDeps();
  const set = (payload: Record<string, unknown>) => run(deps, payload, "operator", "captions.set");
  assert.deepEqual(state.statusSnapshot()["captions"], { on: false, at: "foot", hear: false, hears: "off" });
  await set({ on: true });
  await set({ at: "top" });
  await set({ hear: true });
  assert.deepEqual(
    bridge.drain().filter((d) => d.command === "captions.set").map((d) => d.payload),
    [
      { on: true, at: "foot", hear: false },
      { on: true, at: "top", hear: false },
      { on: true, at: "top", hear: true },
    ],
  );
  state.loadPackage(pkgInfo());
  assert.deepEqual(state.statusSnapshot()["captions"], { on: true, at: "top", hear: true, hears: "off" });
  for (const said of [state.resyncSnapshot()["captions"], captionsOutOf(journalOf(state)["captionsOut"])]) {
    assert.deepEqual(said, { on: true, at: "top", hear: true });
  }
  assert.deepEqual([null, "on", { on: 1, at: "left" }].map(captionsOutOf), Array(3).fill({ on: false, at: "foot", hear: false }), "a journal that does not read");
  await assert.rejects(set({}), /captions.set needs on, at or hear/);
  await assert.rejects(run(deps, { on: false }, "viewer", "captions.set"), (e: Error) => (e as { code?: string }).code === "E_AUTH");
});

test("the live sidecar's document: timed from the stream's base, cut at the next cue, escaped, early cues left out", () => {
  assert.equal(vttTimestamp(0), "00:00:00.000");
  assert.equal(vttTimestamp(3_723_456), "01:02:03.456");
  assert.equal(renderVtt([], 300, 30), "WEBVTT\n", "no cue: a valid empty document");
  assert.equal(
    renderVtt(
      [
        { frame: 360, text: "second\nline <b> & co", durationMs: 500 },
        { frame: 200, text: "before the stream", durationMs: 4000 },
        { frame: 330, text: "gone", durationMs: 4000 },
        { frame: 330, text: "first", durationMs: 4000 },
        { frame: 600, text: "  last  ", durationMs: 1500 },
      ],
      300,
      30,
    ),
    "WEBVTT\n\n1\n00:00:01.000 --> 00:00:02.000\nfirst\n\n2\n00:00:02.000 --> 00:00:02.500\nsecond\nline &lt;b&gt; &amp; co\n\n3\n00:00:10.000 --> 00:00:11.500\nlast\n",
  );
});

test("GET /nbe/v0.3/captions.vtt serves the stream's cues once the engine reports the stream's base frame; 404 before", async () => {
  const state = new ControlPlaneState();
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { admin: "admin", render: "render" } },
    audit: new AuditLog(`${tempDir("nbe-captions-audit-")}/audit.jsonl`),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
  });
  const sockets: WebSocket[] = [];
  const timers: NodeJS.Timeout[] = [];
  try {
    const url = `http://127.0.0.1:${server.port}/nbe/v0.3/captions.vtt`;
    state.loadPackage(pkgInfo());
    state.showState = "RUNNING";
    assert.equal((await fetch(url)).status, 404, "no engine: no stream to time from");

    const open = async (role: string, token: string): Promise<WebSocket> => {
      const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, {
        headers: { authorization: `Bearer ${token}`, "x-nbe-role": role },
      });
      sockets.push(ws);
      await new Promise<void>((res, rej) => {
        ws.once("open", () => res());
        ws.once("error", rej);
      });
      return ws;
    };
    // A fake engine: acks every directive; reports master frame 450 and, once
    // `base` is set, the stream's base frame.
    const engine = await open("render", "render");
    let base: number | undefined;
    const ack = (sv: unknown) => engine.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: sv }));
    engine.on("message", (buf: Buffer) => {
      const m = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
      if (m["kind"] === "directive") ack(m["stateVersion"]);
    });
    ack(state.stateVersion);
    const report = () =>
      engine.readyState === WebSocket.OPEN &&
      engine.send(
        JSON.stringify({
          v: "0.3",
          kind: "engineTelemetry",
          ts: Date.now(),
          masterClockFrame: 450,
          droppedFramesTotal: 0,
          renderGpuTimeMs: 1,
          decodeSessions: 0,
          vramUsedMib: 0,
          textureCacheUsedMib: 0,
          streamBufferMs: 0,
          ...(base === undefined ? {} : { streamBaseFrame: base }),
          recordSpaceMib: 50_000,
          masterClockDriftMs: 0,
          fallbackActive: false,
          degradationRung: 0,
          streamTransportState: base === undefined ? "none" : "live",
          recordTake: { state: "none", reason: null },
        }),
      );
    report();
    timers.push(setInterval(report, 50));
    await new Promise((r) => setTimeout(r, 150));
    assert.equal((await fetch(url)).status, 404, "an engine with no stream base: still nothing to time from");

    base = 300;
    // Not before the engine's own "live" is in: a report sent a moment ago
    // still says there is no stream, and would end this one.
    while (state.engineStatus?.()?.outputs?.streamBaseFrame !== base) await new Promise((r) => setTimeout(r, 5));
    state.streamState = "live";
    const admin = await open("admin", "admin");
    const reply = await new Promise<Record<string, unknown>>((resolve, reject) => {
      const id = "11111111-1111-4111-8111-111111111111";
      const t = setTimeout(() => reject(new Error("no reply to caption.cue")), 10_000);
      admin.on("message", (buf: Buffer) => {
        const m = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
        if (m["requestId"] !== id) return;
        clearTimeout(t);
        resolve(m);
      });
      admin.send(JSON.stringify({ v: "0.3", id, command: "caption.cue", payload: { text: "Live from the desk" } }));
    });
    assert.equal(reply["status"], "ok", JSON.stringify(reply));

    let res: Response | null = null;
    for (let i = 0; i < 200 && (res === null || res.status !== 200); i++) {
      await new Promise((r) => setTimeout(r, 10));
      res = await fetch(url);
    }
    assert.equal(res!.status, 200);
    assert.match(res!.headers.get("content-type") ?? "", /^text\/vtt/);
    // Stamped at master frame 450, the stream counting from 300 at 30 fps: 5 s in.
    assert.equal(await res!.text(), "WEBVTT\n\n1\n00:00:05.000 --> 00:00:09.000\nLive from the desk\n");
  } finally {
    for (const t of timers) clearInterval(t);
    for (const s of sockets) s.close();
    await server.close();
  }
});

test("caption.cue refuses text a caption cannot show, and durations out of 0.5-15 s", async () => {
  const { deps, bridge } = recording();
  const fortyTwo = "x".repeat(42);
  const bad: Array<[Record<string, unknown>, RegExp]> = [
    [{ text: "" }, /line is empty/],
    [{ text: "   " }, /line is empty/],
    [{ text: "one\ntwo\nthree" }, /one or two lines/],
    [{ text: "one\n\ntwo" }, /one or two lines/],
    [{ text: "a\n" }, /line is empty/],
    [{ text: `${fortyTwo}y` }, /at most 42 characters/],
    [{ text: `ok\n${fortyTwo}y` }, /at most 42 characters/],
    [{ text: "tab\there" }, /control character/],
    [{ text: "cr\r\nlf" }, /control character/],
    [{ text: "bell\u0007" }, /control character/],
    [{ text: "c1\u0085" }, /control character/],
    [{ text: "ok", durationMs: 499 }, /durationMs|500/],
    [{ text: "ok", durationMs: 15_001 }, /durationMs|15000/],
    [{ text: "ok", durationMs: 1000.5 }, /durationMs|integer/],
    [{ text: "ok", extra: 1 }, /extra|Unrecognized/],
    [{}, /text|Required/],
  ];
  for (const [payload, why] of bad) {
    await assert.rejects(() => run(deps, payload), (e: Error) => {
      assert.match(e.message, why, `${JSON.stringify(payload)}: ${e.message}`);
      return true;
    });
  }
  // The edges are accepted: two lines of exactly 42, emoji counted as one
  // character each, padding trimmed for the count, 0.5 s and 15 s.
  const emoji = "\u{1F4FA}".repeat(42);
  for (const ok of [
    { text: `${fortyTwo}\n${fortyTwo}` },
    { text: emoji },
    { text: `  ${fortyTwo}  ` },
    { text: "ok", durationMs: 500 },
    { text: "ok", durationMs: 15_000 },
  ]) {
    await run(deps, ok);
  }
  assert.equal(bridge.drain().filter((d) => d.command === "caption.cue").length, 5);
});

test("caption.cue is for the operator, producer and admin; a monitor is refused", async () => {
  const { deps } = recording();
  for (const role of ["operator", "producer", "admin"]) await run(deps, { text: "ok" }, role);
  await assert.rejects(() => run(deps, { text: "ok" }, "monitor"), /E_AUTH|role/);
});

// v0.4.42 row 4: package cues. The engine derives the take's the same way
// (`record/captions.rs`); these numbers are its unit test's.

test("package cues follow each airing of their item and end with it, a timed item at its end", () => {
  const captions = new Map<string, ItemCaptions>([
    ["a", { cues: [{ atFrame: 0, text: "a0" }, { atFrame: 60, text: "a60", durationFrames: 15 }, { atFrame: 150, text: "a150" }] }],
    ["timed", { cues: [{ atFrame: 10, text: "t10" }, { atFrame: 40, text: "t40" }], itemDurationFrames: 40 }],
  ]);
  const log: Airing[] = [
    { from: 100, item: "a", start: 100 },
    { from: 200, item: "timed", start: 200 },
    { from: 400, item: "a", start: 400 },
  ];
  const got = packageCues(log, captions, 30, 10_000).map((c) => [c.text, c.frame, c.durationMs, c.untilFrame]);
  assert.deepEqual(got, [
    ["a0", 100, 4000, 200],
    ["a60", 160, 500, 200],
    ["t10", 210, 4000, 240],
    ["a0", 400, 4000, undefined],
    ["a60", 460, 500, undefined],
    ["a150", 550, 4000, undefined],
  ]);
  assert.equal(packageCues(log, captions, 30, 459).at(-1)?.frame, 400, "nothing after now");
  // Put back mid-run on its old timeline: what it missed is skipped.
  const back: Airing[] = [
    { from: 0, item: "a", start: 0 },
    { from: 50, item: null, start: 50 },
    { from: 80, item: "a", start: 0 },
  ];
  assert.deepEqual(
    packageCues(back, new Map([["a", { cues: [{ atFrame: 10, text: "x" }, { atFrame: 100, text: "y" }] }]]), 30, 1000).map((c) => c.frame),
    [10, 100],
  );
  // The airing's end cuts a cue's own length.
  assert.equal(
    renderVtt([{ frame: 30, text: "cut", durationMs: 4000, untilFrame: 60 }], 0, 30),
    "WEBVTT\n\n1\n00:00:01.000 --> 00:00:02.000\ncut\n",
  );
  const l: Airing[] = [];
  pushAiring(l, "a", 10, 10);
  pushAiring(l, "a", 10, 40);
  pushAiring(l, null, 50, 50);
  pushAiring(l, null, 60, 60);
  pushAiring(l, "a", 70, 70);
  assert.deepEqual(l, [
    { from: 10, item: "a", start: 10 },
    { from: 50, item: null, start: 50 },
    { from: 70, item: "a", start: 70 },
  ]);
});

function captionedPkg(): PackageInfo {
  const p = pkgInfo();
  p.items.set("A1", { id: "A1", kind: "sceneRef", captions: [{ atFrame: 0, text: "one" }, { atFrame: 30, text: "two" }] });
  p.items.set("A2", { id: "A2", kind: "clipRef", durationFrames: 60, captions: [{ atFrame: 0, text: "clip" }] });
  return p;
}

test("the View's changes are noted as airings: a take, the fallback, a recall, a stop; an adoption starts with the engine's item; a load starts over", async () => {
  const state = new ControlPlaneState();
  state.loadPackage(captionedPkg());
  state.showState = "RUNNING";
  const deps: DispatchDeps = { state, bridge: new MockRenderBridge(), persistence: noPersist };
  const at = (frame: number) => state.noteMasterFrame(frame, Date.now());
  at(100);
  state.armItem("A1");
  state.take("A1");
  at(130);
  state.saveSnapshot("s1");
  await dispatch(deps, buildRegistry(deps), {
    connectionId: "c1",
    role: "operator" as never,
    envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000001", command: "view.fallback", payload: {} },
  });
  at(160);
  state.armItem("A2");
  state.take("A2");
  at(170);
  state.stopItem("A2");
  at(200);
  state.recallSnapshot("s1");
  assert.deepEqual(state.airings, [
    { from: 100, item: "A1", start: 100 },
    { from: 130, item: null, start: 130 },
    { from: 160, item: "A2", start: 160 },
    { from: 170, item: null, start: 170 },
    { from: 200, item: "A1", start: 200 },
  ]);
  state.loadPackage(captionedPkg());
  assert.deepEqual(state.airings, [], "a load starts the log over");

  const hello = {
    v: "0.3",
    kind: "engineHello",
    engineInstanceId: "e",
    startedAtMs: 0,
    showRunning: true,
    masterFrame: 500,
    lastAppliedStateVersion: 1,
    package: null,
    viewItem: "A1",
    viewItemStartFrame: 450,
    previewItem: null,
    visibleOverlays: [],
    fallbackActive: false,
    recording: false,
    streamTransportState: "idle",
  } as unknown as EngineHelloFrame;
  state.adopt(captionedPkg(), hello, {}, Date.now());
  assert.deepEqual(state.airings, [{ from: 450, item: "A1", start: 450 }], "the engine's item, on its own timeline");
  state.unloadPackage();
  assert.deepEqual(state.airings, []);
});

test("the live sidecar carries the package's cues that aired since the stream's base, cut where their item left", () => {
  const state = new ControlPlaneState();
  state.loadPackage(captionedPkg());
  state.showState = "RUNNING";
  state.engineStatus = () => ({ connected: true, applied: null, outputs: { streamTransportState: "live", recordTake: { state: "idle", reason: null }, streamBaseFrame: 90 } });
  const at = (frame: number) => state.noteMasterFrame(frame, Date.now());
  at(60);
  state.armItem("A1");
  state.take("A1"); // "one" at 60 is before the stream's base: left out
  at(100);
  state.addLiveCaption({ frame: 100, text: "operator", durationMs: 1000 });
  at(105);
  state.armItem("A2");
  state.take("A2"); // A1's "two" at 90 is cut at 105 by the operator's cue at 100 first
  at(400);
  assert.equal(
    state.liveCaptionsVtt(),
    "WEBVTT\n\n1\n00:00:00.000 --> 00:00:00.333\ntwo\n\n2\n00:00:00.333 --> 00:00:00.500\noperator\n\n3\n00:00:00.500 --> 00:00:02.500\nclip\n",
  );
});

test("a package's item captions are indexed with the item", () => {
  const dir = tempDir("nbe-captions-pkg-");
  mkdirSync(join(dir, "media"), { recursive: true });
  writeFileSync(
    join(dir, "manifest.json"),
    JSON.stringify({
      manifestVersion: "0.4",
      network: { id: "n", name: "T" },
      show: {
        id: "s",
        title: "T",
        video: { width: 640, height: 360, frameRate: 30, colorSpace: "rec709" },
        audio: { sampleRate: 48000, loudnessTargetLufs: -16, truePeakDbtp: -1.5 },
        fallbackAssetId: "slate",
      },
      assets: [{ id: "slate", kind: "image", source: "media/slate.png", format: "png" }],
      scenes: [{ id: "SCN", elements: [] }],
      rundown: {
        id: "R",
        items: [
          { id: "A1", kind: "sceneRef", sceneRef: "SCN", captions: [{ atFrame: 0, text: "one" }, { atFrame: 30, text: "two", durationFrames: 45 }] },
          { id: "A2", kind: "sceneRef", sceneRef: "SCN" },
        ],
      },
      control: { bindings: [] },
    }),
  );
  const pkg = indexPackage(dir);
  assert.deepEqual(pkg.items.get("A1")?.captions, [
    { atFrame: 0, text: "one", durationFrames: undefined },
    { atFrame: 30, text: "two", durationFrames: 45 },
  ]);
  assert.equal(pkg.items.get("A2")?.captions, undefined);
});
