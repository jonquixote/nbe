//! PROPOSAL (operator-shell draft, finding 1): `show.getState`, the loaded
//! show as an operator surface draws it. Not in SPEC v0.4 §16.

import { test } from "node:test";
import assert from "node:assert/strict";

import { ControlPlaneState, type PackageInfo } from "./state.js";
import { roleAllowed } from "./dispatch.js";

function pkg(): PackageInfo {
  const items = new Map([
    ["A1", { id: "A1", kind: "clip", durationFrames: 150, autoFollow: true }],
    ["B2", { id: "B2", kind: "scene" }],
    ["B3", { id: "B3", kind: "scene" }],
  ]);
  return {
    packagePath: "/shows/dress",
    showId: "dress",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: "consumer",
    items,
    sequences: new Set(["rundown"]),
    scenes: new Map(),
    elements: new Map([["lt1", { id: "lt1", kind: "lowerThird" }]]),
    overlays: new Set(["lt1"]),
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
  };
}

test("show.getState with no package: no rundown, no elements, the buses empty", () => {
  const v = new ControlPlaneState().showStateView();
  assert.equal(v.rundown, null);
  assert.equal(v.elements, null);
  assert.equal(v.package, null);
  assert.equal(v.viewItem, null);
});

test("show.getState: the rundown in manifest order, each item with its §17.1 state", () => {
  const s = new ControlPlaneState();
  s.loadPackage(pkg());
  s.armItem("B3");
  const v = s.showStateView() as {
    rundown: { id: string; items: { id: string; state: string; durationFrames: number | null; autoFollow: boolean }[] };
    elements: { id: string }[];
  };
  assert.equal(v.rundown.id, "rundown");
  assert.deepEqual(
    v.rundown.items.map((i) => [i.id, i.state]),
    [
      ["A1", "READY"],
      ["B2", "READY"],
      ["B3", "ARMED"],
    ],
  );
  assert.equal(v.rundown.items[0]!.durationFrames, 150);
  assert.equal(v.rundown.items[0]!.autoFollow, true);
  assert.deepEqual(v.elements.map((e) => e.id), ["lt1"]);
});

test("show.getState is read-only, so every role but render may issue it", () => {
  for (const role of ["monitor", "operator", "producer", "admin"] as const) {
    assert.ok(roleAllowed(role, "show.getState"), role);
  }
  assert.equal(roleAllowed("render", "show.getState"), false);
});

test("show.getState names the sounds, the guests and the template fields an operator surface offers", () => {
  const s = new ControlPlaneState();
  assert.equal(s.showStateView().sounds, null, "no package: no sounds");
  assert.equal(s.showStateView().guestIds, null, "no package: no guests");
  const p = pkg();
  p.sounds = ["hit_soft", "bed_news", "sting_breaking"];
  // As the loader builds it: the scenes keep their elements as declared,
  // live sources included; the element index keeps one entry per id and no
  // live source (the live show declares "guest" in two scenes).
  p.scenes = new Map([
    ["SCN_TWO_SHOT", { elements: [{ id: "cam", kind: "camera", cameraId: "main" }, { id: "guest", kind: "guest", guestId: "g1" }] }],
    ["SCN_GUEST", { elements: [{ id: "guest", kind: "guest", guestId: "g1" }] }],
    ["SCN_PANEL", { elements: [{ id: "lt1", kind: "lowerThird" }, { id: "guest_two", kind: "guest", guestId: "g2" }] }],
  ]);
  p.elements = new Map([
    ["lt1", { id: "lt1", kind: "lowerThird" }],
    ["cam", { id: "cam", kind: "camera" }],
    ["guest", { id: "guest", kind: "guest" }],
    ["guest_two", { id: "guest_two", kind: "guest" }],
  ]);
  p.templateKinds = new Map([["tpl_name", "lowerThirdName"]]);
  p.templateFields = new Map([["tpl_name", [{ name: "name", label: "Name" }, { name: "role", label: null }]]]);
  s.loadPackage(p);
  const v = s.showStateView();
  assert.deepEqual(
    v.templates,
    [{ id: "tpl_name", kind: "lowerThirdName", fields: [{ name: "name", label: "Name" }, { name: "role", label: null }] }],
    "a template's fields, so a surface can ask for each",
  );
  assert.deepEqual(v.sounds, ["hit_soft", "bed_news", "sting_breaking"], "the audio assets, in manifest order");
  assert.deepEqual(v.guestIds, ["g1", "g2"], "each guest once, however many elements show it");
});

test("show.getState names each scene and the transition presets (board v3: scenes by what they show, switches with their lengths)", () => {
  const s = new ControlPlaneState();
  assert.equal(s.showStateView().scenes, null, "no package: no scenes");
  assert.equal(s.showStateView().transitions, null, "no package: no transitions");
  const p = pkg();
  p.scenes = new Map([
    ["SCN_HOST", { elements: [], name: "Host camera" }],
    ["SCN_BARE", { elements: [] }],
  ]);
  p.transitionPresets = new Map<string, Record<string, unknown>>([
    ["mix", { kind: "mix", durationFrames: 15 }],
    ["cutp", { kind: "cut" }],
  ]);
  s.loadPackage(p);
  const v = s.showStateView();
  assert.deepEqual(v.scenes, [
    { id: "SCN_HOST", name: "Host camera", elements: [] },
    { id: "SCN_BARE", name: null, elements: [] },
  ]);
  assert.deepEqual(v.transitions, [
    { id: "mix", kind: "mix", durationFrames: 15 },
    { id: "cutp", kind: "cut", durationFrames: null },
  ]);
});
