//! SPEC v0.4.46 row 4 (the operator's principle 8): a clip staged on the
//! Preview waits on its first frame; `preview.play` runs it or pauses it.
//! The control plane forwards the command as sent, says whether the
//! Preview's clip runs (`previewPlaying`), carries that in the resync, and
//! reads it false once anything is staged again. Each item says whether it
//! plays a clip, so a surface offers the switch only where it does something.

import { test } from "node:test";
import assert from "node:assert/strict";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { ControlPlaneState, type PackageElement, type PackageInfo } from "./state.js";
import { MockRenderBridge } from "./render-bridge.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };

function makeDeps(): { deps: DispatchDeps; state: ControlPlaneState; bridge: MockRenderBridge } {
  const state = new ControlPlaneState();
  const clip: PackageElement = { id: "main", kind: "clip" };
  const loop: PackageElement = { id: "bg", kind: "videoLoop" };
  const camera: PackageElement = { id: "cam", kind: "camera", cameraId: "main" };
  state.loadPackage({
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.3",
    qualityProfile: undefined,
    items: new Map([
      ["C1", { id: "C1", kind: "sceneRef", sceneRef: "SCN_CLIP", durationFrames: 300 }],
      ["L1", { id: "L1", kind: "sceneRef", sceneRef: "SCN_LOOP" }],
      ["H1", { id: "H1", kind: "sceneRef", sceneRef: "SCN_HOST" }],
      ["V1", { id: "V1", kind: "clip", assetId: "vt", durationFrames: 90 }],
      ["S1", { id: "S1", kind: "clip", assetId: "still" }],
    ]),
    sequences: new Set(["R"]),
    scenes: new Map([
      ["SCN_CLIP", { elements: [clip] }],
      ["SCN_LOOP", { elements: [loop] }],
      ["SCN_HOST", { elements: [camera] }],
    ]),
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
    assets: new Map([
      ["vt", "media/vt.mp4"],
      ["still", "media/still.png"],
    ]),
    videoClips: new Set(["vt"]),
    transitionPresets: new Map(),
    fallbackAssetId: undefined,
  } as PackageInfo);
  const bridge = new MockRenderBridge();
  return { deps: { state, bridge, persistence: noPersist }, state, bridge };
}

async function run(d: DispatchDeps, command: string, payload: Record<string, unknown>, role = "operator") {
  return dispatch(d, buildRegistry(d), {
    connectionId: "c1",
    role: role as never,
    envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
  });
}

test("preview.play runs the Preview's clip, forwarded as sent; staging again cues it afresh", async () => {
  const { deps, state, bridge } = makeDeps();
  await run(deps, "preview.set", { itemRef: "C1" });
  assert.equal(state.showStateView()["previewPlaying"], false, "staged, the clip waits on its first frame");
  assert.equal(state.resyncSnapshot()["previewPlaying"], false);
  bridge.drain();

  await run(deps, "preview.play", { playing: true });
  const sent = bridge.drain();
  assert.deepEqual(
    sent.map((d) => [d.command, d.payload]),
    [["preview.play", { playing: true }]],
    "the render node gets the switch as sent",
  );
  assert.equal(state.showStateView()["previewPlaying"], true);
  assert.equal(state.resyncSnapshot()["previewPlaying"], true, "a resynced render node runs it too");
  assert.equal(state.statusSnapshot()["previewPlaying"], true);

  await run(deps, "preview.set", { itemRef: "C1" });
  assert.equal(state.showStateView()["previewPlaying"], false, "staged again, it waits on its first frame again");

  await run(deps, "preview.play", { playing: true });
  await run(deps, "preview.play", { playing: false });
  assert.equal(state.showStateView()["previewPlaying"], false, "paused, it does not run");
});

test("preview.play with nothing on the Preview is refused, and a monitor may not send it", async () => {
  const { deps, bridge } = makeDeps();
  await assert.rejects(() => run(deps, "preview.play", { playing: true }), (e: { code?: string }) => e.code === "E_FORBIDDEN_STATE");
  assert.deepEqual(bridge.drain(), [], "nothing reaches the render node");
  await run(deps, "preview.set", { itemRef: "C1" });
  await assert.rejects(() => run(deps, "preview.play", { playing: true }, "monitor"), /E_AUTH|role/);
  await assert.rejects(() => run(deps, "preview.play", {}), /E_BAD_PAYLOAD|playing/, "`playing` is required");
});

test("each item says whether it plays a clip: a scene's clip or a video asset; not a loop, a camera or a still", () => {
  const { state } = makeDeps();
  const items = (state.showStateView()["rundown"] as { items: { id: string; clip: boolean }[] }).items;
  assert.deepEqual(
    items.map((i) => [i.id, i.clip]),
    [
      ["C1", true],
      ["L1", false],
      ["H1", false],
      ["V1", true],
      ["S1", false],
    ],
  );
});
