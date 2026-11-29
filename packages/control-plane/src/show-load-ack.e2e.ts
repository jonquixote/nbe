//! show.load is acknowledged only once its package is renderable (2026-11-29).
//!
//! The same class as the failover drill's late acks (#245). The engine's
//! directive reader shares the render thread. A load ran on the blocking pool
//! and was acknowledged at once; the render loop's next frame then synced the
//! package (every clip and loop ring uploaded, 2.2 s on CI in the drill), and
//! a command that reached the engine during that frame waited for it.
//!
//! An operator's next command after a load is the case: the control plane
//! sends it once the load is applied. This test does what the operator does
//! (show.load, wait for it to apply, a moment, then show.start) and bounds
//! how long the engine takes to apply show.start once its directive is on the
//! wire.
//!
//! Not in `npm test`: it needs the engine binary. Run locally:
//!   node --import tsx --test src/show-load-ack.e2e.ts
//! (engine: $NBE_ENGINE_BIN, default target/release/nbe-engine;
//! preflight: $NBE_PREFLIGHT_BIN).

import { test } from "node:test";
import assert from "node:assert/strict";
import { cpSync } from "node:fs";
import { join, resolve } from "node:path";

import { send, stack, type Stack, type TapFrame } from "./show-stop.harness.js";
import { tempDir } from "./test-tmp.js";

const REPO = resolve(import.meta.dirname, "../../..");
const DRESS = join(REPO, "tests/fixtures/dress_show");
/** The drill's bound for a command after a resync (#245). Locally the
 * post-load sync of the dress package took ~900 ms; a command that does not
 * wait for it applies in a few ms. */
const APPLY_BOUND_MS = 500;
/** Loads per run: each one is a fresh chance to land in the sync frame. */
const LOADS = 2;
/** The next command goes this long after the load is applied: a person's
 * next press is never sooner, and by then the render loop's next frame (the
 * one that syncs the package) has begun. Sent at once, the command reaches
 * the reader before that frame starts and applies in 0 ms (first local run,
 * 2026-11-29), which says nothing. */
const NEXT_COMMAND_AFTER_MS = 100;

async function ok(s: Stack, command: string, payload: Record<string, unknown> = {}): Promise<number> {
  const r = await send(s.ws, command, payload);
  assert.equal(r["status"], "ok", `${command}: ${JSON.stringify(r)}`);
  return r["stateVersion"] as number;
}

test("[show.load ack] the command after a load applies promptly: the load's ack waits for its package to be renderable", async (t) => {
  const s = await stack();
  t.after(() => s.close());
  const lags: number[] = [];
  for (let i = 0; i < LOADS; i++) {
    const pkg = join(tempDir("nbe-show-load-ack-"), "dress_show");
    cpSync(DRESS, pkg, { recursive: true });
    const mark = s.tap.frames.length;
    const logMark = s.log.length;
    const loadSv = await ok(s, "show.load", i === 0 ? { packagePath: pkg } : { packagePath: pkg, mode: "reload" });
    assert.ok(await s.server.awaitApplied(loadSv, 20_000), `load ${i + 1}: show.load applied`);
    await new Promise((r) => setTimeout(r, NEXT_COMMAND_AFTER_MS));
    const startSv = await ok(s, "show.start", { startClock: true });
    assert.ok(await s.server.awaitApplied(startSv, 20_000), `load ${i + 1}: show.start applied`);
    const wire: TapFrame[] = s.tap.frames.slice(mark);
    const sent = wire.find((f) => f.dir === "down" && f.msg["kind"] === "directive" && f.msg["stateVersion"] === startSv);
    const applied = wire.find((f) => f.dir === "up" && f.msg["kind"] === "appliedStateVersion" && (f.msg["stateVersion"] as number) >= startSv);
    assert.ok(sent && applied, `load ${i + 1}: show.start's directive and its ack are on the wire`);
    const lag = applied.t - sent.t;
    lags.push(Math.round(lag));
    const between = s.log.slice(logMark).filter((l) => /R21|settle_ms|resident|package sync|show\.load/.test(l));
    console.log(`SHOW_LOAD_ACK ${JSON.stringify({ load: i + 1, showStartApplyMs: Math.round(lag) })}`);
    assert.ok(
      lag <= APPLY_BOUND_MS,
      `load ${i + 1}: show.start applied ${Math.round(lag)} ms after its directive reached the engine (bound ${APPLY_BOUND_MS} ms); engine lines since the load: ${JSON.stringify(between.slice(-8))}`,
    );
    if (i + 1 < LOADS) {
      assert.ok(await s.server.awaitApplied(await ok(s, "show.stop", {}), 20_000), `load ${i + 1}: show.stop applied`);
    }
  }
  console.log(`SHOW_LOAD_ACK lags=${JSON.stringify(lags)}`);
});
