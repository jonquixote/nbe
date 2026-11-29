//! The deck's stop guard (2026-11-29). record.stop and stream.stop from a
//! deck key need a second press of the same key, at least
//! CONFIRM_MIN_MS and at most CONFIRM_MAX_MS after the first. Anything else
//! sends on the first press.
//!
//! No control plane runs here. A press that passes the guard goes on to send,
//! and the bridge, with nothing connected, answers BRIDGE_NOT_CONNECTED; a
//! press the guard holds never reaches the send.

import { test } from "node:test";
import assert from "node:assert/strict";

import { CONFIRM_MAX_MS, CONFIRM_MIN_MS, startCompanionBridge, type PressResult } from "./companion-bridge.js";

async function guardedBridge(t: { after: (fn: () => void | Promise<void>) => void }) {
  let clock = 1_000_000;
  const bridge = await startCompanionBridge({
    port: 0,
    cpUrl: "ws://127.0.0.1:1/nbe/v0.3",
    token: "unused",
    requestTimeoutMs: 200,
    log: () => {},
    now: () => clock,
  });
  t.after(() => bridge.close());
  const press = (key: string): Promise<PressResult> => bridge.press({ page: 0, bank: 1, key });
  const code = (r: PressResult) => (r.body["error"] as { code: string } | undefined)?.code;
  return { press, code, advance: (ms: number) => (clock += ms) };
}

test("a guarded key's first press sends nothing; a second press in the window sends it", async (t) => {
  const g = await guardedBridge(t);
  for (const key of ["rec-stop", "stream-stop"]) {
    const first = await g.press(key);
    assert.equal(first.httpStatus, 409, key);
    assert.equal(g.code(first), "BRIDGE_CONFIRM", `${key}: the first press only arms`);
    g.advance(CONFIRM_MIN_MS + 100);
    const second = await g.press(key);
    assert.equal(g.code(second), "BRIDGE_NOT_CONNECTED", `${key}: the confirmed press goes on to send`);
    g.advance(CONFIRM_MAX_MS * 2);
  }
});

test("a second press faster than the floor (a double fire) does not confirm, and a later one in the window still does", async (t) => {
  const g = await guardedBridge(t);
  assert.equal(g.code(await g.press("rec-stop")), "BRIDGE_CONFIRM");
  g.advance(150);
  assert.equal(g.code(await g.press("rec-stop")), "BRIDGE_CONFIRM_TOO_FAST", "150 ms apart, the 22:32 double fire's spacing");
  g.advance(CONFIRM_MIN_MS);
  assert.equal(g.code(await g.press("rec-stop")), "BRIDGE_NOT_CONNECTED", "a press inside the window, counted from the first");
});

test("a second press after the window re-arms instead of sending, and one key's arming does not confirm another", async (t) => {
  const g = await guardedBridge(t);
  assert.equal(g.code(await g.press("stream-stop")), "BRIDGE_CONFIRM");
  g.advance(CONFIRM_MAX_MS + 1);
  assert.equal(g.code(await g.press("stream-stop")), "BRIDGE_CONFIRM", "late: armed again, nothing sent");
  g.advance(CONFIRM_MIN_MS + 100);
  assert.equal(g.code(await g.press("rec-stop")), "BRIDGE_CONFIRM", "another key starts its own arming");
});

test("an unguarded key sends on its first press, the fallback (the escape hatch) among them", async (t) => {
  const g = await guardedBridge(t);
  for (const key of ["fallback", "take", "rec-start", "stream-start", "next"]) {
    assert.equal(g.code(await g.press(key)), "BRIDGE_NOT_CONNECTED", key);
  }
});
