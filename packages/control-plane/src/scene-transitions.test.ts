//! SPEC v0.4.46 row 10 (principle 5; sheet 1 C2, C5): a scene carries how it
//! comes on air. `transitionIn` names the preset it comes in by when the
//! operator presses no switch for it; `transitionFrom` names pair presets by
//! the on-air item. The control plane indexes both from the manifest and
//! hands them to the board with the rundown; the board resolves which one a
//! go uses and sends the take by that preset.
import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { indexPackage } from "./package.js";
import { ControlPlaneState } from "./state.js";

function writePackage(): string {
  const dir = mkdtempSync(join(tmpdir(), "nbe-scene-transitions-"));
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
      transitions: [
        { id: "MIX", kind: "mix", durationFrames: 15 },
        { id: "WIPE", kind: "wipe", durationFrames: 20 },
        // v0.4.46 row 20: a slide's travel and easing, a dip's colour.
        { id: "SLIDE_UP", kind: "slide", durationFrames: 20, direction: "up", easing: "linear" },
        { id: "DIP_WHITE", kind: "dip", durationFrames: 30, color: "#ffffff" },
      ],
      rundown: {
        id: "R",
        items: [
          { id: "A1", kind: "sceneRef", sceneRef: "SCN" },
          { id: "A2", kind: "sceneRef", sceneRef: "SCN", transitionIn: "WIPE", transitionFrom: { A1: "MIX" } },
        ],
      },
      control: { bindings: [] },
    }),
  );
  return dir;
}

test("a scene's own transition and its pairs are indexed from the manifest and handed to the board with the rundown", () => {
  const pkg = indexPackage(writePackage());
  assert.equal(pkg.items.get("A2")?.transitionIn, "WIPE");
  assert.deepEqual(pkg.items.get("A2")?.transitionFrom, { A1: "MIX" });
  assert.equal(pkg.items.get("A1")?.transitionIn, undefined);

  const state = new ControlPlaneState();
  state.loadPackage(pkg);
  const items = (state.showStateView()["rundown"] as {
    items: Array<{ id: string; transitionIn: string | null; transitionFrom: Record<string, string> | null }>;
  }).items;
  assert.deepEqual(
    items.map((i) => [i.id, i.transitionIn, i.transitionFrom]),
    [
      ["A1", null, null],
      ["A2", "WIPE", { A1: "MIX" }],
    ],
    "a scene without its own says null, as an older control plane says nothing",
  );
});

test("a slide's travel and easing and a dip's colour are indexed from the manifest with the preset (v0.4.46 row 20)", () => {
  const pkg = indexPackage(writePackage());
  assert.deepEqual(pkg.transitionPresets.get("SLIDE_UP"), { kind: "slide", durationFrames: 20, easing: "linear", direction: "up" });
  assert.deepEqual(
    pkg.transitionPresets.get("DIP_WHITE"),
    { kind: "dip", durationFrames: 30, color: "#ffffff" },
    "a dip through white names white: a take by this preset goes through it, not black",
  );
  assert.deepEqual(pkg.transitionPresets.get("MIX"), { kind: "mix", durationFrames: 15 }, "a field the manifest leaves out is not invented");
});
