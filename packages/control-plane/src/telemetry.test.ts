//! Prompt 10 WU6 (SPEC §10.1 + §10.1.1): telemetry conformance for
//! `streamState` (the control plane's, "as commanded") + `streamBufferMs`
//! (the render node's).
//!
//! TDD: written BEFORE any WU6 implementation change (RED first). The
//! control-plane half of the split lives here; the engine half
//! (`streamBufferMs` on every engine tick: idle, live, stopped) lives in
//! `crates/nbe-engine/tests/prompt10_telemetry.rs`. Together they assert the
//! DoD: both fields present in EVERY emitted tick with lawful stubs.
//!
//! Ownership (§10.1's table): `streamState` is control-plane state and MUST
//! survive engine loss — a stale or absent engine report stubs the
//! engine-owned `streamBufferMs` but never moves `streamState`. The tests
//! below assert parsed VALUES equal known inputs (readability — an operator
//! can read them), not mere tolerance.

import { test } from "node:test";
import assert from "node:assert/strict";

import { EngineTelemetryFrameSchema } from "./protocol.js";
import {
  buildTick,
  ingestEngineFrame,
  newWorldTelemetry,
  ENGINE_TELEMETRY_TTL_MS,
  masterClockState,
  PeakCursor,
  STREAM_BUFFER_NO_SESSION_MS,
} from "./telemetry.js";
import { ControlPlaneState } from "./state.js";

/** A complete engine frame; only `streamBufferMs` varies per test. */
function engineFrame(streamBufferMs: number): Record<string, unknown> {
  return {
    v: "0.3",
    kind: "engineTelemetry",
    ts: Date.now(),
    masterClockFrame: 54000,
    droppedFramesTotal: 0,
    renderGpuTimeMs: 4.7,
    decodeSessions: 4,
    vramUsedMib: 1830,
    textureCacheUsedMib: 512,
    streamBufferMs,
    recordSpaceMib: 512000,
    masterClockDriftMs: 0.2,
    fallbackActive: false,
    degradationRung: 0,
  };
}

// ---------------------------------------------------------------------------
// Token stability (the `path_tokens_are_stable` precedent): the ~~three~~
// `streamState` tokens on the control-plane tick are normative wire tokens —
// a rename is a silent wire change with no guard unless pinned here.
// *(§2c, SPEC v0.4.8 row 9: ~~`reconnecting`~~ is struck. No handler ever
// wrote it — it dates from Prompt 02's type — and since v0.4.6 a redial is
// `streamTransportState`'s, while `streamState` stays `live` through it
// (§10.1). The tokens are §13.2's `streamState` domain less `held`, which the
// belief takes once spine B's implementing work lands.)*
// ---------------------------------------------------------------------------

// (§2c, v0.4.8 row 11: this test's name read "idle, live". `held` is now a
// belief the control plane takes, so it is a wire token on the tick too.)
test("stream state tokens are stable: idle, live, held", () => {
  const state = new ControlPlaneState();
  assert.equal(state.streamState, "idle", "a fresh control plane commands idle");

  for (const token of ["idle", "live", "held"] as const) {
    state.streamState = token;
    const tick = buildTick(state, newWorldTelemetry(), Date.now());
    assert.equal(
      tick.streamState,
      token,
      `streamState token "${token}" must reach the tick spelled exactly that way`,
    );
  }
});

// ---------------------------------------------------------------------------
// Parse: the engine schema REQUIRES streamBufferMs (always emitted, §10.1.1)
// and parses a distinctive value — never a stub colliding with the test.
// ---------------------------------------------------------------------------

test("engine telemetry requires streamBufferMs and parses a distinctive value", () => {
  const parsed = EngineTelemetryFrameSchema.safeParse(engineFrame(210));
  assert.equal(parsed.success, true, "a tick carrying streamBufferMs: 210 must parse");
  if (parsed.success) {
    assert.equal(parsed.data.streamBufferMs, 210, "the parsed value must equal the known input");
  }

  const { streamBufferMs: _dropped, ...without } = engineFrame(210);
  const missing = EngineTelemetryFrameSchema.safeParse(without);
  assert.equal(
    missing.success,
    false,
    "a tick WITHOUT streamBufferMs must be rejected whole — the engine always emits it (§10.1.1)",
  );
});

// ---------------------------------------------------------------------------
// Forward + readability: streamState + streamBufferMs present in EVERY
// control-plane tick (idle pre-start, live, stopped/stale) with lawful stubs.
// ---------------------------------------------------------------------------

test("ticks carry streamState and streamBufferMs in every phase, stubbed lawfully", () => {
  // Idle pre-start: no engine report yet. Both keys present — streamState
  // "idle" (as commanded), streamBufferMs -1 (§10.1, v0.4.6: no measurement
  // exists). ~~"streamBufferMs 0 (§10.1: nothing buffered)"~~ — retired §2c.
  {
    const state = new ControlPlaneState();
    const tick = buildTick(state, newWorldTelemetry(), Date.now());
    assert.ok("streamState" in tick, "pre-start tick must carry streamState, never omit it");
    assert.ok("streamBufferMs" in tick, "pre-start tick must carry streamBufferMs, never omit it");
    assert.equal(tick.streamState, "idle");
    assert.equal(STREAM_BUFFER_NO_SESSION_MS, -1, "the sentinel is -1 on the wire");
    assert.equal(tick.streamBufferMs, -1, "no engine report: no measurement exists");
    assert.equal(tick.engineConnected, false);
  }

  // Live: a distinctive engine value (210, not the 0 stub) parses AND forwards,
  // and the commanded state reads back — readable, not merely tolerated.
  {
    const state = new ControlPlaneState();
    state.streamState = "live";
    const world = newWorldTelemetry();
    const now = Date.now();
    const parsed = EngineTelemetryFrameSchema.parse(engineFrame(210));
    ingestEngineFrame(world, parsed, now);
    const tick = buildTick(state, world, now);
    assert.equal(tick.streamState, "live", "the commanded stream state must be readable");
    assert.equal(
      tick.streamBufferMs,
      210,
      "the engine's buffered-ms value must survive the wire intact",
    );
  }

  // Stopped / engine lost: a stale report stubs the engine-owned field but
  // MUST NOT move the control-plane-owned one — "as commanded" outlives the
  // engine that stopped reporting.
  {
    const state = new ControlPlaneState();
    state.streamState = "live";
    const world = newWorldTelemetry();
    const then = Date.now() - ENGINE_TELEMETRY_TTL_MS - 1000;
    // The stale report CARRIES a transport state ("live"), so the assert below
    // discriminates: forwarding stale data would read "live", not the stub.
    ingestEngineFrame(
      world,
      EngineTelemetryFrameSchema.parse({ ...engineFrame(210), streamTransportState: "live" }),
      then,
    );
    const tick = buildTick(state, world, Date.now());
    assert.ok("streamState" in tick && "streamBufferMs" in tick, "stale ticks stay complete");
    assert.equal(tick.streamState, "live", "engine loss must not rewrite the commanded state");
    assert.equal(
      tick.streamBufferMs,
      -1,
      "a stale engine report stubs the buffer to -1: no fresh measurement exists " +
        '(~~"stubs the buffer to 0"~~, retired v0.4.6)',
    );
    assert.equal(tick.engineConnected, false);
    // §10.1 (v0.4.6): with no fresh report the control plane does not know
    // what the socket is doing — "none", never "closed" (and never the stale
    // "live"); engineConnected: false above says why.
    assert.equal(
      tick.streamTransportState,
      "none",
      "a stale report stubs the transport state to none",
    );
  }
});

// ---------------------------------------------------------------------------
// Idle vs drained-live: SPEC v0.4.6 makes the field itself distinguish them.
// An idle engine (no session) reports -1, "no measurement exists"; a
// drained-live session reports 0, "the buffer is empty". streamState on the
// same tick still says which, but it is commanded, not measured — the
// sentinel is what lets the engine field be read alone.
//
// Retired per §2c — the repair round's test, which pinned the opposite:
//
// > test("idle and drained-live both report 0 and differ by streamState")
// > Idle vs drained-live: the law already distinguishes them, on the same
// > tick. streamBufferMs is 0 in both — nothing is buffered in either — and
// > streamState ("as commanded") says which. PR #30 first invented a -1
// > sentinel for this; that changed a ratified field inside a feature PR and
// > is reverted (drafted as an UNRATIFIED candidate in docs/v0.5-outline.md §7).
//
// The user ratified the sentinel in v0.4.6; "the law" that test cited was
// never a §10.1 sentence.
// ---------------------------------------------------------------------------

test("idle reports -1 and drained-live reports 0: the field alone distinguishes them", () => {
  const now = Date.now();

  const idle = new ControlPlaneState();
  const idleWorld = newWorldTelemetry();
  ingestEngineFrame(
    idleWorld,
    EngineTelemetryFrameSchema.parse(engineFrame(STREAM_BUFFER_NO_SESSION_MS)),
    now,
  );
  const idleTick = buildTick(idle, idleWorld, now);

  const live = new ControlPlaneState();
  live.streamState = "live";
  const liveWorld = newWorldTelemetry();
  ingestEngineFrame(liveWorld, EngineTelemetryFrameSchema.parse(engineFrame(0)), now);
  const liveTick = buildTick(live, liveWorld, now);

  assert.equal(idleTick.streamBufferMs, -1, "an idle engine has no measurement: the sentinel forwards");
  assert.equal(liveTick.streamBufferMs, 0, "a drained-live session honestly reports an empty buffer");
  assert.notEqual(
    idleTick.streamBufferMs,
    liveTick.streamBufferMs,
    "no-session and empty-buffer must be distinguishable from streamBufferMs alone",
  );
  assert.equal(idleTick.streamState, "idle");
  assert.equal(liveTick.streamState, "live");
});

// ---------------------------------------------------------------------------
// SPEC §10.3 (v0.4.7; Prompt 11 WU8): the watchdog's fault counter and its
// recoveries are engine-owned, forwarded on the control plane's tick, and
// stubbed 0 when no fresh engine report exists — never a stale count.
// ---------------------------------------------------------------------------

test("the watchdog's trips and clears reach the tick, and a stale report stubs them to 0", () => {
  const state = new ControlPlaneState();
  const frame = EngineTelemetryFrameSchema.parse({ ...engineFrame(-1), watchdogTripsTotal: 3, watchdogClearsTotal: 2 });

  const fresh = newWorldTelemetry();
  ingestEngineFrame(fresh, frame, Date.now());
  const tick = buildTick(state, fresh, Date.now());
  assert.deepEqual([tick.watchdogTripsTotal, tick.watchdogClearsTotal], [3, 2], "forwarded as the engine counted");

  const stale = newWorldTelemetry();
  ingestEngineFrame(stale, frame, Date.now() - ENGINE_TELEMETRY_TTL_MS - 1000);
  const old = buildTick(state, stale, Date.now());
  assert.deepEqual([old.watchdogTripsTotal, old.watchdogClearsTotal], [0, 0], "a stale report is not forwarded");
});

test("the clip read-ahead's misses reach the tick, absent reads 0, and a stale report stubs them to 0 (SPEC §12.8.1, v0.4.8 row 12)", () => {
  const state = new ControlPlaneState();
  const frame = EngineTelemetryFrameSchema.parse({ ...engineFrame(-1), readAheadMissesTotal: 7 });

  const fresh = newWorldTelemetry();
  ingestEngineFrame(fresh, frame, Date.now());
  assert.equal(buildTick(state, fresh, Date.now()).readAheadMissesTotal, 7, "forwarded as the engine counted");

  const older = newWorldTelemetry();
  ingestEngineFrame(older, EngineTelemetryFrameSchema.parse(engineFrame(-1)), Date.now());
  assert.equal(buildTick(state, older, Date.now()).readAheadMissesTotal, 0, "an engine without the field reads 0");

  const stale = newWorldTelemetry();
  ingestEngineFrame(stale, frame, Date.now() - ENGINE_TELEMETRY_TTL_MS - 1000);
  assert.equal(buildTick(state, stale, Date.now()).readAheadMissesTotal, 0, "a stale report is not forwarded");
});

test("decode failures reach the tick, absent reads 0, and a stale report stubs them to 0 (SPEC §10.1, v0.4.14 row 1)", () => {
  const state = new ControlPlaneState();
  const frame = EngineTelemetryFrameSchema.parse({
    ...engineFrame(-1),
    decodeFailuresTotal: 3,
    unattributableDecodeFailuresTotal: 1,
  });
  const read = (w: ReturnType<typeof newWorldTelemetry>): [number, number] => {
    const t = buildTick(state, w, Date.now());
    return [t.decodeFailuresTotal, t.unattributableDecodeFailuresTotal];
  };

  const fresh = newWorldTelemetry();
  ingestEngineFrame(fresh, frame, Date.now());
  assert.deepEqual(read(fresh), [3, 1], "forwarded as the engine counted");

  const older = newWorldTelemetry();
  ingestEngineFrame(older, EngineTelemetryFrameSchema.parse(engineFrame(-1)), Date.now());
  assert.deepEqual(read(older), [0, 0], "an engine without the fields reads 0");

  const stale = newWorldTelemetry();
  ingestEngineFrame(stale, frame, Date.now() - ENGINE_TELEMETRY_TTL_MS - 1000);
  assert.deepEqual(read(stale), [0, 0], "a stale report is not forwarded");
});

test("the master clock state is the render node's own, UNKNOWN without a fresh report, and showState for an engine without the field (SPEC §10.4 item 2, §11.4, v0.4.15 row 1)", () => {
  const state = new ControlPlaneState();
  state.showState = "RUNNING";
  const now = Date.now();

  assert.equal(masterClockState(state, newWorldTelemetry(), now), "UNKNOWN", "no report: unknown");

  // Finding R5's case: the control plane believes RUNNING, and the engine's
  // clock has not started. Before v0.4.15 the wire said RUNNING here.
  const stopped = newWorldTelemetry();
  ingestEngineFrame(stopped, EngineTelemetryFrameSchema.parse({ ...engineFrame(-1), masterClockState: "STOPPED" }), now);
  assert.equal(masterClockState(state, stopped, now), "STOPPED", "the engine's clock, not the control plane's belief");
  assert.equal(buildTick(state, stopped, now).masterClockState, "STOPPED", "and the tick carries the same reading");

  const running = newWorldTelemetry();
  ingestEngineFrame(running, EngineTelemetryFrameSchema.parse({ ...engineFrame(-1), masterClockState: "RUNNING" }), now);
  assert.equal(masterClockState(state, running, now), "RUNNING");

  const stale = newWorldTelemetry();
  ingestEngineFrame(stale, EngineTelemetryFrameSchema.parse({ ...engineFrame(-1), masterClockState: "RUNNING" }), now - ENGINE_TELEMETRY_TTL_MS - 1000);
  assert.equal(masterClockState(state, stale, now), "UNKNOWN", "a stale report says nothing about the clock now");

  const older = newWorldTelemetry();
  ingestEngineFrame(older, EngineTelemetryFrameSchema.parse(engineFrame(-1)), now);
  assert.equal(masterClockState(state, older, now), "RUNNING", "an engine older than the field: showState, as before");
  state.showState = "STOPPED";
  assert.equal(masterClockState(state, older, now), "STOPPED");
});

// ---------------------------------------------------------------------------
// R34 (sighting 2, main's dress at 54c1434, 2026-12-04): the stab played at
// -20.7 dBFS on the sfx bus and no tick carried it. Two engine reports landed
// between two of the subscriber's ticks (master frames 179 -> 239 in one
// tick), and the earlier one, with the stab's window, was overwritten.
// ---------------------------------------------------------------------------

function framePeaks(sfx: number, frame: number) {
  return EngineTelemetryFrameSchema.parse({
    ...engineFrame(-1),
    masterClockFrame: frame,
    busPeakDbfs: { master: sfx, sfx },
  });
}

test("R34: a peak in an engine report overwritten before the next tick still reaches that tick", () => {
  const state = new ControlPlaneState();
  const world = newWorldTelemetry();
  const cursor = new PeakCursor();
  world.peakCursors.add(cursor);
  const t0 = 1_000_000;
  ingestEngineFrame(world, framePeaks(-120, 179), t0);
  assert.equal(buildTick(state, world, t0 + 10, cursor).busPeakDbfs["sfx"], -120);
  // Two reports before the next tick, the stab's first (CI: frames 209, 239).
  ingestEngineFrame(world, framePeaks(-20.74, 209), t0 + 500);
  ingestEngineFrame(world, framePeaks(-120, 239), t0 + 990);
  const tick = buildTick(state, world, t0 + 1010, cursor);
  assert.equal(tick.busPeakDbfs["sfx"], -20.74, "the loudest report since the last tick");
  assert.equal(tick.masterClockFrame, 239, "the rest of the tick is the latest report's");
  // Nothing new since: the meter holds the latest report, as the engine's does.
  assert.equal(buildTick(state, world, t0 + 2010, cursor).busPeakDbfs["sfx"], -120);
  // Without the cursor (the old behaviour) the stab is gone: the control.
  ingestEngineFrame(world, framePeaks(-20.74, 269), t0 + 2500);
  ingestEngineFrame(world, framePeaks(-120, 299), t0 + 2990);
  assert.equal(buildTick(state, world, t0 + 3010).busPeakDbfs["sfx"], -120);
});

test("R34: each subscriber drains its own cursor; a stale engine report gives no peaks", () => {
  const state = new ControlPlaneState();
  const world = newWorldTelemetry();
  const a = new PeakCursor();
  const b = new PeakCursor();
  world.peakCursors.add(a);
  world.peakCursors.add(b);
  const t0 = 2_000_000;
  ingestEngineFrame(world, framePeaks(-18, 10), t0);
  ingestEngineFrame(world, framePeaks(-120, 40), t0 + 900);
  assert.equal(buildTick(state, world, t0 + 950, a).busPeakDbfs["sfx"], -18);
  assert.equal(buildTick(state, world, t0 + 960, b).busPeakDbfs["sfx"], -18, "b's tick is not robbed by a's");
  // An unsubscribed cursor receives nothing.
  world.peakCursors.delete(b);
  ingestEngineFrame(world, framePeaks(-6, 70), t0 + 1900);
  assert.equal(b.take(), null);
  assert.deepEqual(a.take(), { master: -6, sfx: -6 });
  // Stale: no fresh report, no peaks claimed (§10.1.1), whatever the cursor holds.
  ingestEngineFrame(world, framePeaks(-3, 100), t0 + 2900);
  assert.deepEqual(buildTick(state, world, t0 + 2900 + ENGINE_TELEMETRY_TTL_MS + 1, a).busPeakDbfs, {});
});

// ---------------------------------------------------------------------------
// GUI PR 4 (the user's ruling of 2026-12-04): `soundboardVoices`, the
// "sound playing" state. Engine-owned: forwarded while the report is fresh,
// empty with none playing, with no fresh report, or from an older engine.
// ---------------------------------------------------------------------------

test("soundboardVoices: the engine's list forwarded while fresh; empty when stale or absent; a malformed line refused", () => {
  const voices = [
    { playbackId: 4, assetId: "bed_news", elapsedMs: 12133, durationMs: 60000 },
    { playbackId: 5, assetId: "whoosh", elapsedMs: 200, durationMs: 1000 },
  ];
  const parsed = EngineTelemetryFrameSchema.parse({ ...engineFrame(-1), soundboardVoices: voices });
  const state = new ControlPlaneState();
  const world = newWorldTelemetry();
  const now = 1_000_000;
  ingestEngineFrame(world, parsed, now);
  assert.deepEqual(buildTick(state, world, now).soundboardVoices, voices);
  assert.deepEqual(
    buildTick(state, world, now + ENGINE_TELEMETRY_TTL_MS + 1).soundboardVoices,
    [],
    "no fresh report: the control plane does not claim a sound is playing",
  );
  ingestEngineFrame(world, EngineTelemetryFrameSchema.parse(engineFrame(-1)), now);
  assert.deepEqual(buildTick(state, world, now).soundboardVoices, [], "an older engine without the field");
  assert.equal(
    EngineTelemetryFrameSchema.safeParse({ ...engineFrame(-1), soundboardVoices: [{ ...voices[0], extra: 1 }] }).success,
    false,
    "strict: an unknown key in a voice line is refused",
  );
  assert.equal(
    EngineTelemetryFrameSchema.safeParse({ ...engineFrame(-1), soundboardVoices: [{ ...voices[0], elapsedMs: -5 }] }).success,
    false,
  );
});

test("v0.4.35: the strict engine schema takes a frame with the master spectrum (30 bands) and refuses a malformed one", () => {
  const bands = Array.from({ length: 30 }, () => -120);
  const on = EngineTelemetryFrameSchema.safeParse({ ...engineFrame(210), masterSpectrumDb: bands });
  assert.equal(on.success, true, "the analyzer on: the frame is still taken");
  if (on.success) assert.deepEqual(on.data.masterSpectrumDb, bands);
  const off = EngineTelemetryFrameSchema.safeParse(engineFrame(210));
  assert.equal(off.success, true);
  if (off.success) assert.equal(off.data.masterSpectrumDb, undefined, "off: absent");
  const short = EngineTelemetryFrameSchema.safeParse({ ...engineFrame(210), masterSpectrumDb: bands.slice(1) });
  assert.equal(short.success, false, "29 bands is not the engine's line");
});

test("v0.4.46 row 38: the tick says that the item on air has the microphone off, and nothing when the engine is silent", () => {
  const state = new ControlPlaneState();
  const world = newWorldTelemetry();
  assert.equal(buildTick(state, world, 1000).micClosed, null, "no engine report");
  for (const micClosed of [true, undefined]) {
    const parsed = EngineTelemetryFrameSchema.safeParse({ ...engineFrame(210), ...(micClosed && { micClosed }) });
    assert.ok(parsed.success);
    world.last = { receivedAt: 1000, frame: parsed.data };
    assert.equal(buildTick(state, world, 1500).micClosed, micClosed === true);
  }
  assert.equal(buildTick(state, world, 9000).micClosed, null, "a stale report is no report");
});
