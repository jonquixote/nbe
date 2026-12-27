//! SPEC v0.4.46 row 51: the show is a camera in other programs
//! (`webcam.set`).
//!
//! On or off is the operator's word, and this Mac's: another show, a
//! restarted control plane and a restarted render node all have it. How the
//! camera stands is the render node's to say (`devices`). The engine's half is
//! `crates/nbe-engine/tests/webcam.rs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { join } from "node:path";

import { buildRegistry, dispatch, roleAllowed, type DispatchDeps } from "./dispatch.js";
import { StatePersistence, changesOnAirIntent } from "./persistence.js";
import { EngineFrameSchema, PROTOCOL_VERSION, type DevicesFrame } from "./protocol.js";
import { MockRenderBridge } from "./render-bridge.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";

function desk() {
  const state = new ControlPlaneState();
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: { onDirty: () => {}, flushNow: () => {} } };
  const run = (command: string, payload: Record<string, unknown>, role = "operator", byRule = false) =>
    dispatch(deps, buildRegistry(deps), { connectionId: "c1", role: role as never, byRule, envelope: { v: "0.3", id: randomUUID(), command, payload } });
  return { state, bridge, run };
}

test("whoever is shown the show is the operator's to say: no rule's, no producer's", async () => {
  const { state, bridge, run } = desk();
  await assert.rejects(run("webcam.set", { on: true }, "operator", true), { code: "E_AUTH" });
  for (const role of ["producer", "monitor", "render"]) assert.ok(!roleAllowed(role as never, "webcam.set"), role);
  await assert.rejects(run("webcam.set", {}), (e: { code?: string }) => e.code === "E_BAD_PAYLOAD");
  assert.deepEqual([bridge.drain(), state.webcam], [[], false]);
});

test("it stays on for the next show, a restart of this program and one of the engine, until it is turned off", async () => {
  const { state, bridge, run } = desk();
  assert.equal(state.resyncSnapshot().webcam, false, "off to begin with");
  await run("webcam.set", { on: true });
  assert.deepEqual(bridge.drain().map((d) => [d.command, d.payload]), [["webcam.set", { on: true }]]);
  assert.equal(state.resyncSnapshot().webcam, true, "a render node that starts anew");
  state.unloadPackage();
  assert.equal(state.webcam, true, "another show");

  const path = join(tempDir("nbe-webcam-"), "state.json");
  const kept = async (): Promise<boolean> => {
    const journal = new StatePersistence(state, path);
    journal.onDirty();
    journal.flushNow();
    await journal.settled();
    const next = new ControlPlaneState();
    new StatePersistence(next, path).restore();
    return next.webcam;
  };
  assert.ok(changesOnAirIntent("webcam.set"), "written before the reply");
  assert.equal(await kept(), true);
  await run("webcam.set", { on: false });
  assert.equal(await kept(), false);
  assert.equal(state.resyncSnapshot().webcam, false);
});

test("the board is told how the camera stands, in the engine's words", async () => {
  const { state, run } = desk();
  const says = (webcam: DevicesFrame["webcam"]): DevicesFrame => ({ v: PROTOCOL_VERSION, kind: "devices", cameras: [], microphones: [], inputs: [], webcam });
  const seen = async () => ((await run("show.getState", {})).data as { devices: { webcam: unknown } }).devices.webcam;
  await run("webcam.set", { on: true });
  assert.ok(EngineFrameSchema.safeParse(says({ state: "missing" })).success);
  assert.ok(state.noteDevices(says({ state: "missing" })), "news");
  assert.ok(!state.noteDevices(says({ state: "missing" })), "the same again");
  assert.deepEqual(await seen(), { on: true, state: "missing", reason: null });
  assert.ok(state.noteDevices(says({ state: "failed", reason: "the camera has stopped taking the picture" })));
  assert.deepEqual(await seen(), { on: true, state: "failed", reason: "the camera has stopped taking the picture" });
});
