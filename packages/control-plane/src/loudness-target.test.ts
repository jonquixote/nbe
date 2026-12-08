// v0.4.39: the loudness target in force, as the control plane audits it.
import { test } from "node:test";
import assert from "node:assert/strict";
import { describeTarget, LoudnessTargetWatch } from "./loudness-target.js";

const line = (targetLufs: number, profile: string | null, targetSource: string) => ({
  enabled: false,
  source: "default",
  targetLufs,
  gainDb: 0,
  profile,
  targetSource,
});

test("the watch reports a load's target once, a new target on a reload, and its clearing at unload", () => {
  const w = new LoudnessTargetWatch();
  assert.equal(w.observe(false, line(-16, "streaming-16", "default")), null, "no show: nothing in force, nothing changed");
  const loaded = w.observe(true, line(-16, "streaming-16", "default"));
  assert.deepEqual(loaded, { from: null, to: { targetLufs: -16, profile: "streaming-16", targetSource: "default" } });
  assert.equal(w.observe(true, line(-16, "streaming-16", "default")), null, "the same target: once");
  const reloaded = w.observe(true, line(-23, "broadcast-23", "profile"));
  assert.deepEqual(reloaded?.to, { targetLufs: -23, profile: "broadcast-23", targetSource: "profile" });
  assert.deepEqual(reloaded?.from?.targetLufs, -16);
  const overridden = w.observe(true, line(-23, "broadcast-23", "override"));
  assert.equal(overridden?.to?.targetSource, "override", "a change of source alone is a change");
  const unloaded = w.observe(false, line(-23, "broadcast-23", "override"));
  assert.deepEqual(unloaded, { from: { targetLufs: -23, profile: "broadcast-23", targetSource: "override" }, to: null });
});

test("an older engine (no targetSource) and the engine's 'none' line are no target", () => {
  const w = new LoudnessTargetWatch();
  assert.equal(w.observe(true, { enabled: false, source: "default", targetLufs: -16, gainDb: 0 }), null);
  assert.equal(w.observe(true, line(-16, null, "none")), null);
  assert.equal(w.observe(true, undefined), null);
});

test("the target's one line says the default is chosen, not measured", () => {
  assert.equal(describeTarget({ targetLufs: -16, profile: "streaming-16", targetSource: "default" }), "-16 LUFS (streaming-16, default, not measured)");
  assert.equal(describeTarget({ targetLufs: -14, profile: "streaming-14", targetSource: "profile" }), "-14 LUFS (streaming-14, profile)");
  assert.equal(describeTarget({ targetLufs: -18.5, profile: null, targetSource: "override" }), "-18.5 LUFS (override)");
  assert.equal(describeTarget(null), "none (no show loaded)");
});
