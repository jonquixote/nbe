//! SPEC v0.4.46 row 55: music goes down by itself while somebody speaks. How far
//! is the operator's, for this show and the next, and is told a render node that
//! comes back. The graph's side is `under_voice.rs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { join } from "node:path";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { StatePersistence } from "./persistence.js";
import { MockRenderBridge } from "./render-bridge.js";
import { ControlPlaneState, UNDER_VOICE_DB } from "./state.js";
import { tempDir } from "./test-tmp.js";

function board() {
  const state = new ControlPlaneState();
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: { onDirty: () => {}, flushNow: () => {} } };
  const duck = (payload: Record<string, unknown>) =>
    dispatch(deps, buildRegistry(deps), {
      connectionId: "c1",
      role: "operator" as never,
      envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command: "audio.duck", payload: { bus: "music", ...payload } },
    });
  const told = () => (state.resyncSnapshot(0) as { ducking?: unknown }).ducking;
  return { state, bridge, duck, told };
}

test("how far music goes down under a voice is set apart from the hand's own", async () => {
  const { state, bridge, duck, told } = board();
  assert.equal(state.ducking.underVoiceDb, UNDER_VOICE_DB, "on, unless the operator says otherwise");
  const asked = { bus: "music", trigger: "voice", enabled: true, depthDb: -8 };
  await duck(asked);
  assert.deepEqual(bridge.drain().at(-1)?.payload, asked, "the render node is told as it was asked");
  assert.deepEqual(state.ducking, { enabled: false, depthDb: -6, attackMs: 10, releaseMs: 250, underVoiceDb: -8 });

  await duck({ enabled: true, depthDb: -20 });
  assert.deepEqual(told(), { enabled: true, depthDb: -20, attackMs: 10, releaseMs: 250, underVoiceDb: -8 }, "by hand, beside it");

  await duck({ trigger: "voice", enabled: false });
  assert.deepEqual(told(), { enabled: true, depthDb: -20, attackMs: 10, releaseMs: 250, underVoiceDb: 0 }, "off is 0");
  await duck({ trigger: "voice", enabled: true });
  assert.equal(state.ducking.underVoiceDb, UNDER_VOICE_DB, "on with no depth is the depth it begins with");
});

test("under a voice music has no times of its own, and only goes down", async () => {
  const { state, duck } = board();
  for (const wrong of [{ attackMs: 5 }, { releaseMs: 5 }, { depthDb: 0 }, { depthDb: 3 }, { depthDb: -61 }]) {
    await assert.rejects(duck({ trigger: "voice", enabled: true, ...wrong }), { code: "E_BAD_PAYLOAD" }, JSON.stringify(wrong));
  }
  await assert.rejects(duck({ trigger: "noise", enabled: true }), { code: "E_BAD_PAYLOAD" }, "nothing else sets it off");
  assert.equal(state.ducking.underVoiceDb, UNDER_VOICE_DB);
});

test("the operator's depth holds for the next show and the next control plane", async () => {
  const path = join(tempDir("nbe-under-voice-"), "control-plane-state.json");
  const kept = async (underVoiceDb: number) => {
    const before = new ControlPlaneState();
    before.ducking = { ...before.ducking, enabled: true, underVoiceDb };
    before.bump();
    await new StatePersistence(before, path).onCommitted("view.take");
    const after = new ControlPlaneState();
    new StatePersistence(after, path).restore();
    return after.ducking;
  };
  assert.deepEqual(await kept(-20), { enabled: false, depthDb: -6, attackMs: 10, releaseMs: 250, underVoiceDb: -20 }, "what the hand did is over");
  assert.equal((await kept(0)).underVoiceDb, 0, "off stays off");
  assert.equal((await kept(5)).underVoiceDb, UNDER_VOICE_DB, "never louder");
});
