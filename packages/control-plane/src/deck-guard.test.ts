//! The deck's stop guard (2026-11-29). record.stop and stream.stop from a
//! deck key need a second press of the same key, at least the floor and at
//! most the window after the first. Since 2026-12-03 the floor is a bounce /
//! double-fire threshold (`BOUNCE_MS`, 15 ms), not a "too fast" window: a
//! normal deliberate double press (the board's 120 ms and 180 ms) confirms.
//! Anything else sends on the first press, with no debounce. Every press is
//! recorded with its decision.
//!
//! No control plane runs here. A press that passes the guard goes on to send,
//! and the bridge, with nothing connected, answers BRIDGE_NOT_CONNECTED; a
//! press the guard holds never reaches the send. All time is a fake clock.

import { test } from "node:test";
import assert from "node:assert/strict";
import { request } from "node:http";
import WebSocket from "ws";

import { ARMED_PNG, IDLE_PNG } from "./armed-png.js";
import { startCompanionBridge, type BridgeOptions, type PressResult } from "./companion-bridge.js";
import {
  BOUNCE_MS,
  CONFIRM_MAX_MS,
  DeckGuard,
  formatGuardRecord,
  GUARD_ENV,
  guardTimingFromEnv,
  validateGuardTiming,
  type GuardClock,
  type GuardEvent,
  type GuardRecord,
} from "./deck-guard.js";

const WALL0 = Date.UTC(2026, 10, 29, 12, 0, 0);

/** Monotonic and wall time move together; timers run only as time is advanced. */
function fakeClock() {
  const start = 1_000_000;
  let t = start;
  let timers: { due: number; fn: () => void; id: number }[] = [];
  let ids = 0;
  const clock: GuardClock = {
    now: () => t,
    wallNow: () => WALL0 + (t - start),
    setTimer: (fn, ms) => {
      ids += 1;
      timers.push({ due: t + ms, fn, id: ids });
      return ids;
    },
    clearTimer: (h) => {
      timers = timers.filter((x) => x.id !== h);
    },
  };
  return {
    clock,
    /** Move time on, running each timer that falls due on the way. */
    advance(ms: number) {
      const end = t + ms;
      for (;;) {
        timers.sort((a, b) => a.due - b.due);
        const n = timers[0];
        if (!n || n.due > end) break;
        timers.shift();
        t = n.due;
        n.fn();
      }
      t = end;
    },
    /** Move time on without running timers: a busy event loop. */
    skip(ms: number) {
      t += ms;
    },
    pending: () => timers.length,
  };
}

function guardUnderTest(timing = { confirmMinMs: BOUNCE_MS, confirmMaxMs: CONFIRM_MAX_MS }) {
  const fc = fakeClock();
  const records: GuardRecord[] = [];
  const events: GuardEvent[] = [];
  const guard = new DeckGuard(timing, fc.clock, (r) => records.push(r), (e) => events.push(e));
  return { guard, records, events, ...fc };
}

// ---------------------------------------------------------------------------
// The guard alone
// ---------------------------------------------------------------------------

test("each press is recorded with its time, key, command, the gap since that key's last press, and the decision", () => {
  const g = guardUnderTest();
  g.guard.press("0/1/rec-stop", "record.stop");
  g.advance(812);
  g.guard.press("0/1/next", "preview.set");
  g.advance(188);
  g.guard.press("0/1/rec-stop", "record.stop");
  assert.deepEqual(g.records, [
    { atMs: WALL0, key: "0/1/rec-stop", command: "record.stop", gapMs: null, decision: "armed" },
    { atMs: WALL0 + 812, key: "0/1/next", command: "preview.set", gapMs: null, decision: "sent" },
    { atMs: WALL0 + 1000, key: "0/1/rec-stop", command: "record.stop", gapMs: 1000, decision: "confirmed", sinceArmMs: 1000 },
  ]);
  assert.equal(
    formatGuardRecord(g.records[2]!),
    "press 2026-11-29T12:00:01.000Z 0/1/rec-stop record.stop gap=1000ms decision=confirmed sinceArm=1000ms",
  );
  assert.equal(formatGuardRecord(g.records[0]!), "press 2026-11-29T12:00:00.000Z 0/1/rec-stop record.stop gap=- decision=armed");
});

test("a normal key is never debounced: two presses 10 ms apart both send, and the gap is recorded", () => {
  const g = guardUnderTest();
  g.guard.press("0/1/next", "preview.set");
  g.advance(10);
  g.guard.press("0/1/next", "preview.set");
  g.guard.press("0/1/fallback", "view.fallback");
  assert.deepEqual(
    g.records.map((r) => [r.key, r.decision, r.gapMs]),
    [
      ["0/1/next", "sent", null],
      ["0/1/next", "sent", 10],
      ["0/1/fallback", "sent", null],
    ],
  );
  assert.equal(g.pending(), 0, "no key but a guarded one ever arms");
});

test("the floor is a bounce threshold under 30 ms, and the window is still 3000 ms", () => {
  assert.ok(Number.isInteger(BOUNCE_MS) && BOUNCE_MS > 0 && BOUNCE_MS < 30, `BOUNCE_MS=${BOUNCE_MS}`);
  assert.ok(BOUNCE_MS < 120, "under the board's fastest deliberate double press");
  assert.equal(CONFIRM_MAX_MS, 3000);
});

const STOPS = [
  ["0/1/rec-stop", "record.stop"],
  ["0/1/stream-stop", "stream.stop"],
] as const;

test("bounce boundary, for both stops: threshold-1 is rejected, the threshold and threshold+1 confirm", () => {
  for (const [key, command] of STOPS) {
    for (const [gap, want] of [
      [BOUNCE_MS - 1, "rejected-too-fast"],
      [BOUNCE_MS, "confirmed"],
      [BOUNCE_MS + 1, "confirmed"],
    ] as const) {
      const g = guardUnderTest();
      assert.equal(g.guard.press(key, command).decision, "armed");
      g.advance(gap);
      const r = g.guard.press(key, command);
      assert.equal(r.decision, want, `${command} ${gap} ms`);
      assert.equal(r.sinceArmMs, gap);
    }
  }
});

test("regression (board 2026-12-03): a deliberate double press 120 ms or 180 ms apart confirms, for both stops", () => {
  for (const [key, command] of STOPS) {
    for (const gap of [120, 180]) {
      const g = guardUnderTest();
      g.guard.press(key, command);
      g.advance(gap);
      const r = g.guard.press(key, command);
      assert.equal(r.decision, "confirmed", `${command} ${gap} ms`);
      assert.equal(formatGuardRecord(r), `press ${new Date(WALL0 + gap).toISOString()} ${key} ${command} gap=${gap}ms decision=confirmed sinceArm=${gap}ms`);
      assert.deepEqual(g.guard.armed(), []);
    }
  }
});

test("a bounce is rejected and the key stays armed from its first press; a later press in the window confirms", () => {
  for (const [key, command] of STOPS) {
    const g = guardUnderTest();
    g.guard.press(key, command);
    g.advance(3);
    const bounce = g.guard.press(key, command);
    assert.equal(bounce.decision, "rejected-too-fast", `${command}: 3 ms is a bounce`);
    assert.equal(bounce.sinceArmMs, 3);
    assert.equal(g.guard.armed().length, 1, "still armed");
    g.advance(117);
    const ok = g.guard.press(key, command);
    assert.equal(ok.decision, "confirmed", "the floor is counted from the arming press, not the rejected one");
    assert.equal(ok.sinceArmMs, 120);
    assert.equal(ok.gapMs, 117);
  }
});

test("a lone press of either stop never sends: it arms, then expires at 3000 ms", () => {
  for (const [key, command] of STOPS) {
    const g = guardUnderTest();
    assert.equal(g.guard.press(key, command).decision, "armed");
    g.advance(CONFIRM_MAX_MS - 1);
    assert.equal(g.guard.armed().length, 1, `${command}: still armed at 2999 ms`);
    g.advance(2);
    assert.deepEqual(
      g.records.map((r) => [r.decision, r.sinceArmMs]),
      [
        ["armed", undefined],
        ["expired", CONFIRM_MAX_MS],
      ],
      command,
    );
    assert.equal(formatGuardRecord(g.records[1]!), `guard ${new Date(WALL0 + CONFIRM_MAX_MS).toISOString()} ${key} ${command} gap=- decision=expired sinceArm=3000ms`);
  }
});

test("a second press 3001 ms after the first arms again instead of confirming, for both stops", () => {
  for (const [key, command] of STOPS) {
    const g = guardUnderTest();
    g.guard.press(key, command);
    g.advance(CONFIRM_MAX_MS + 1);
    assert.equal(g.guard.press(key, command).decision, "armed", command);
    assert.deepEqual(g.records.map((r) => r.decision), ["armed", "expired", "armed"]);
  }
});

test("cross-key: one stop key's arming never confirms the other, at any gap", () => {
  for (const gap of [BOUNCE_MS - 1, BOUNCE_MS + 1, 120, 180, 1000]) {
    for (const [[k1, c1], [k2, c2]] of [STOPS, [STOPS[1], STOPS[0]]] as const) {
      const g = guardUnderTest();
      g.guard.press(k1, c1);
      g.advance(gap);
      const other = g.guard.press(k2, c2);
      assert.equal(other.decision, "armed", `${c1} then ${c2} ${gap} ms later`);
      assert.equal(other.gapMs, null, "the gap is per key");
      assert.deepEqual(g.guard.armed().map((a) => a.key).sort(), [k1, k2].sort(), "both armed, neither sent");
    }
  }
});

test("an armed key that is never confirmed expires when its window closes, as a record and as a change", () => {
  const g = guardUnderTest();
  g.guard.press("0/1/stream-stop", "stream.stop");
  assert.deepEqual(g.guard.armed(), [{ key: "0/1/stream-stop", command: "stream.stop", armedAtMs: WALL0, remainingMs: CONFIRM_MAX_MS }]);
  g.advance(1000);
  assert.equal(g.guard.armed()[0]?.remainingMs, CONFIRM_MAX_MS - 1000);
  g.advance(CONFIRM_MAX_MS);
  assert.deepEqual(g.guard.armed(), []);
  assert.deepEqual(g.records.at(-1), {
    atMs: WALL0 + CONFIRM_MAX_MS,
    key: "0/1/stream-stop",
    command: "stream.stop",
    gapMs: null,
    decision: "expired",
    sinceArmMs: CONFIRM_MAX_MS,
  });
  assert.equal(formatGuardRecord(g.records.at(-1)!), "guard 2026-11-29T12:00:03.000Z 0/1/stream-stop stream.stop gap=- decision=expired sinceArm=3000ms");
  assert.deepEqual(g.events, [
    { state: "armed", key: "0/1/stream-stop", command: "stream.stop", remainingMs: CONFIRM_MAX_MS },
    { state: "disarmed", key: "0/1/stream-stop", command: "stream.stop", reason: "expired" },
  ]);
  g.advance(500);
  assert.equal(g.guard.press("0/1/stream-stop", "stream.stop").decision, "armed", "after expiry a press arms again");
});

test("a press after the window arms again even when the expiry timer has not run yet", () => {
  const g = guardUnderTest();
  g.guard.press("0/1/rec-stop", "record.stop");
  g.skip(CONFIRM_MAX_MS + 1);
  const late = g.guard.press("0/1/rec-stop", "record.stop");
  assert.equal(late.decision, "armed");
  assert.deepEqual(
    g.records.map((r) => r.decision),
    ["armed", "expired", "armed"],
    "the closed window is recorded before the new arming",
  );
  assert.equal(g.pending(), 1, "the stale timer is cleared, one for the new arming remains");
});

test("a confirmation clears the key and says so", () => {
  const g = guardUnderTest();
  g.guard.press("0/1/rec-stop", "record.stop");
  g.advance(1000);
  g.guard.press("0/1/rec-stop", "record.stop");
  assert.deepEqual(g.guard.armed(), []);
  assert.deepEqual(g.events.at(-1), { state: "disarmed", key: "0/1/rec-stop", command: "record.stop", reason: "confirmed" });
  assert.equal(g.pending(), 0);
  g.advance(CONFIRM_MAX_MS * 2);
  assert.equal(g.records.filter((r) => r.decision === "expired").length, 0, "a confirmed key never expires");
});

test("the floor and window are tunable, and a press is judged against the tuned values", () => {
  const g = guardUnderTest({ confirmMinMs: 150, confirmMaxMs: 1000 });
  g.guard.press("0/1/rec-stop", "record.stop");
  g.advance(160);
  assert.equal(g.guard.press("0/1/rec-stop", "record.stop").decision, "confirmed", "160 ms clears a 150 ms floor");
  g.guard.press("0/1/rec-stop", "record.stop");
  g.advance(1001);
  assert.equal(g.records.at(-1)?.decision, "expired", "a 1 s window closes at 1 s");
});

test("timing comes from the environment, falls back per value, and refuses nonsense", () => {
  assert.deepEqual(guardTimingFromEnv({}), { confirmMinMs: BOUNCE_MS, confirmMaxMs: 3000 });
  assert.deepEqual(guardTimingFromEnv({ [GUARD_ENV.confirmMinMs]: "250" }), { confirmMinMs: 250, confirmMaxMs: 3000 });
  assert.deepEqual(guardTimingFromEnv({ [GUARD_ENV.confirmMinMs]: "0", [GUARD_ENV.confirmMaxMs]: " 2000 " }), { confirmMinMs: 0, confirmMaxMs: 2000 });
  assert.deepEqual(guardTimingFromEnv({ [GUARD_ENV.confirmMaxMs]: "" }), { confirmMinMs: BOUNCE_MS, confirmMaxMs: 3000 }, "empty means unset");
  for (const [min, max] of [["-1", "3000"], ["1.5", "3000"], ["abc", "3000"], ["400", "400"], ["500", "400"], ["400", "10001"]] as const) {
    assert.throws(() => guardTimingFromEnv({ [GUARD_ENV.confirmMinMs]: min, [GUARD_ENV.confirmMaxMs]: max }), Error, `${min}/${max}`);
  }
  assert.throws(() => validateGuardTiming({ confirmMinMs: 400, confirmMaxMs: 300 }));
});

// ---------------------------------------------------------------------------
// Through the bridge
// ---------------------------------------------------------------------------

async function guardedBridge(t: { after: (fn: () => void | Promise<void>) => void }, extra: Partial<BridgeOptions> = {}) {
  const fc = fakeClock();
  const lines: string[] = [];
  const bridge = await startCompanionBridge({
    port: 0,
    cpUrl: "ws://127.0.0.1:1/nbe/v0.3",
    token: "unused",
    requestTimeoutMs: 200,
    log: (l) => lines.push(l),
    clock: fc.clock,
    ...extra,
  });
  t.after(() => bridge.close());
  const press = (key: string): Promise<PressResult> => bridge.press({ page: 0, bank: 1, key });
  const code = (r: PressResult) => (r.body["error"] as { code: string } | undefined)?.code;
  return { bridge, press, code, lines, ...fc };
}

function get(port: number, path: string): Promise<{ status: number; body: Record<string, unknown> }> {
  return new Promise((resolve, reject) => {
    const req = request({ host: "127.0.0.1", port, path, method: "GET" }, (res) => {
      let text = "";
      res.setEncoding("utf8");
      res.on("data", (c: string) => (text += c));
      res.on("end", () => resolve({ status: res.statusCode ?? 0, body: JSON.parse(text) as Record<string, unknown> }));
    });
    req.on("error", reject);
    req.end();
  });
}

test("a guarded key's first press sends nothing; a second press in the window sends it", async (t) => {
  const g = await guardedBridge(t);
  for (const key of ["rec-stop", "stream-stop"]) {
    const first = await g.press(key);
    assert.equal(first.httpStatus, 409, key);
    assert.equal(g.code(first), "BRIDGE_CONFIRM", `${key}: the first press only arms`);
    g.advance(120);
    const second = await g.press(key);
    assert.equal(g.code(second), "BRIDGE_NOT_CONNECTED", `${key}: the confirmed press goes on to send`);
    g.advance(CONFIRM_MAX_MS * 2);
  }
});

test("through the bridge, for both stops: a bounce does not confirm, and a press 120 ms after the first does", async (t) => {
  const g = await guardedBridge(t);
  for (const key of ["rec-stop", "stream-stop"]) {
    assert.equal(g.code(await g.press(key)), "BRIDGE_CONFIRM");
    g.advance(BOUNCE_MS - 1);
    const bounce = await g.press(key);
    assert.equal(g.code(bounce), "BRIDGE_CONFIRM_TOO_FAST", `${key}: a bounce`);
    assert.match((bounce.body["error"] as { message: string }).message, new RegExp(`under the ${BOUNCE_MS} ms bounce threshold; press again within 3000 ms of the first`));
    g.advance(120 - (BOUNCE_MS - 1));
    assert.equal(g.code(await g.press(key)), "BRIDGE_NOT_CONNECTED", `${key}: 120 ms after the first goes on to send`);
    g.advance(CONFIRM_MAX_MS * 2);
  }
});

test("through the bridge, for both stops: 120 ms and 180 ms double presses send (the board's 2026-12-03 presses)", async (t) => {
  const g = await guardedBridge(t);
  for (const key of ["rec-stop", "stream-stop"]) {
    for (const gap of [120, 180]) {
      assert.equal(g.code(await g.press(key)), "BRIDGE_CONFIRM");
      g.advance(gap);
      assert.equal(g.code(await g.press(key)), "BRIDGE_NOT_CONNECTED", `${key} ${gap} ms`);
      g.advance(CONFIRM_MAX_MS * 2);
    }
  }
});

test("a second press after the window re-arms instead of sending, and one key's arming does not confirm another", async (t) => {
  const g = await guardedBridge(t);
  assert.equal(g.code(await g.press("stream-stop")), "BRIDGE_CONFIRM");
  g.advance(CONFIRM_MAX_MS + 1);
  assert.equal(g.code(await g.press("stream-stop")), "BRIDGE_CONFIRM", "late: armed again, nothing sent");
  g.advance(120);
  assert.equal(g.code(await g.press("rec-stop")), "BRIDGE_CONFIRM", "another key starts its own arming");
});

test("an unguarded key sends on its first press, the fallback (the escape hatch) among them", async (t) => {
  const g = await guardedBridge(t);
  for (const key of ["fallback", "take", "rec-start", "stream-start", "next"]) {
    assert.equal(g.code(await g.press(key)), "BRIDGE_NOT_CONNECTED", key);
  }
});

test("the bridge takes a tuned floor and window from its options", async (t) => {
  const g = await guardedBridge(t, { confirmMinMs: 150, confirmMaxMs: 1000 });
  assert.equal(g.code(await g.press("rec-stop")), "BRIDGE_CONFIRM");
  g.advance(160);
  assert.equal(g.code(await g.press("rec-stop")), "BRIDGE_NOT_CONNECTED", "160 ms clears a 150 ms floor");
  assert.ok(
    g.lines.includes("deck guard: record.stop, stream.stop, rundown.resetPlayed need a second press of the same key within 1000 ms of the first; a second press under 150 ms is a bounce or double fire and does not confirm"),
    "the startup line names the tuned values",
  );
  await assert.rejects(startCompanionBridge({ port: 0, cpUrl: "ws://127.0.0.1:1/nbe/v0.3", token: "unused", log: () => {}, confirmMinMs: 500, confirmMaxMs: 400 }));
});

test("the bridge logs every press with its decision, then the send's result", async (t) => {
  const g = await guardedBridge(t);
  await g.press("rec-stop");
  g.advance(10);
  await g.press("rec-stop");
  g.advance(990);
  await g.press("rec-stop");
  await g.press("nope");
  const presses = g.lines.filter((l) => /^(press|guard|result) /.test(l));
  assert.deepEqual(presses, [
    "press 2026-11-29T12:00:00.000Z 0/1/rec-stop record.stop gap=- decision=armed",
    "press 2026-11-29T12:00:00.010Z 0/1/rec-stop record.stop gap=10ms decision=rejected-too-fast sinceArm=10ms",
    "press 2026-11-29T12:00:01.000Z 0/1/rec-stop record.stop gap=990ms decision=confirmed sinceArm=1000ms",
    presses[3]!,
    "press 2026-11-29T12:00:01.000Z 0/1/nope - gap=- decision=no-button",
  ]);
  assert.match(presses[3]!, /^result 2026-11-29T12:00:01\.000Z 0\/1\/rec-stop record\.stop failed code=BRIDGE_NOT_CONNECTED: /);
});

test("GET /armed shows what is armed, per key with a CONFIRM text, and clears when the window closes", async (t) => {
  const g = await guardedBridge(t);
  const port = g.bridge.port;
  assert.deepEqual((await get(port, "/armed")).body, { ok: true, confirmMinMs: BOUNCE_MS, confirmMaxMs: 3000, armed: [] });
  await g.press("rec-stop");
  g.advance(1000);
  const all = await get(port, "/armed");
  assert.deepEqual(all.body["armed"], [{ key: "0/1/rec-stop", command: "record.stop", armedAtMs: WALL0, remainingMs: 2000 }]);
  assert.deepEqual((await get(port, "/armed/0/1/rec-stop")).body, {
    ok: true,
    armed: true,
    text: "CONFIRM",
    key: "0/1/rec-stop",
    command: "record.stop",
    armedAtMs: WALL0,
    remainingMs: 2000,
  });
  assert.deepEqual((await get(port, "/armed/0/1/stream-stop")).body, { ok: true, armed: false, text: "", key: "0/1/stream-stop" });
  assert.equal((await get(port, "/armed/x/1/rec-stop")).status, 400);
  g.advance(CONFIRM_MAX_MS);
  assert.deepEqual((await get(port, "/armed/0/1/rec-stop")).body["armed"], false);
});

test("GET /armed/<p>/<b>/<k>.png: the amber CONFIRM picture while armed, a transparent pixel otherwise", async (t) => {
  const g = await guardedBridge(t);
  const png = async (key: string): Promise<{ status: number; type: string | null; cache: string | null; body: Buffer }> => {
    const r = await fetch(`http://127.0.0.1:${g.bridge.port}/armed/0/1/${key}.png`);
    return { status: r.status, type: r.headers.get("content-type"), cache: r.headers.get("cache-control"), body: Buffer.from(await r.arrayBuffer()) };
  };
  const idle = await png("rec-stop");
  assert.equal(idle.status, 200);
  assert.equal(idle.type, "image/png");
  assert.equal(idle.cache, "no-store");
  assert.ok(idle.body.equals(IDLE_PNG));
  await g.press("rec-stop");
  g.advance(500);
  assert.ok((await png("rec-stop")).body.equals(ARMED_PNG), "armed: the CONFIRM picture");
  assert.ok((await png("stream-stop")).body.equals(IDLE_PNG), "another key stays idle");
  assert.equal((await png("x")).status, 200, "an unknown key is simply not armed");
  assert.equal((await fetch(`http://127.0.0.1:${g.bridge.port}/armed/x/1/rec-stop.png`)).status, 400);
  g.advance(CONFIRM_MAX_MS);
  assert.ok((await png("rec-stop")).body.equals(IDLE_PNG), "cleared when the window closes");
});

test("a bridge WebSocket client is told when a key arms and when it clears", async (t) => {
  const g = await guardedBridge(t);
  const ws = new WebSocket(`ws://127.0.0.1:${g.bridge.port}/ws`);
  t.after(() => ws.terminate());
  await new Promise<void>((resolve, reject) => {
    ws.once("open", () => resolve());
    ws.once("error", reject);
  });
  const got: Record<string, unknown>[] = [];
  ws.on("message", (b: Buffer) => got.push(JSON.parse(b.toString("utf8")) as Record<string, unknown>));
  const until = async (n: number) => {
    for (let i = 0; i < 200 && got.length < n; i++) await new Promise((r) => setTimeout(r, 5));
  };
  await g.press("stream-stop");
  await until(1);
  g.advance(CONFIRM_MAX_MS + 1);
  await until(2);
  assert.deepEqual(got, [
    { event: "guard", state: "armed", key: "0/1/stream-stop", command: "stream.stop", remainingMs: CONFIRM_MAX_MS },
    { event: "guard", state: "disarmed", key: "0/1/stream-stop", command: "stream.stop", reason: "expired" },
  ]);
});
