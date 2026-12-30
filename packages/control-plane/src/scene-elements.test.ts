//! SPEC v0.4.46 row 23: the board's inspector reads each scene's elements as
//! they air in it. Top first; each with its values as the changes leave them
//! (the scene's own over every element's over the declaration, field by
//! field), its declaration (for "as planned"), its source, and which fields
//! each change holds.

import { test } from "node:test";
import assert from "node:assert/strict";

import { ControlPlaneState, type PackageInfo, type SceneElementView } from "./state.js";

function loaded(): ControlPlaneState {
  const state = new ControlPlaneState();
  const pkg = {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    items: new Map([["A", { id: "A", kind: "sceneRef", sceneRef: "S" }]]),
    sequences: new Set(["R"]),
    scenes: new Map([
      ["S", { name: "Host", elements: [
        { id: "bg", kind: "graphic", z: 0, templateId: "TPL" },
        { id: "cam", kind: "camera", z: 5, cameraId: "main", transform: { x: 0.5, w: 0.5 } },
        { id: "logo", kind: "clip", z: 5, assetId: "logo_png", opacity: 0.8, visible: false },
        { id: "guest", kind: "guest", z: 2, guestId: "g1" },
        { id: "plain", kind: "clip" },
      ] }],
      ["S2", { elements: [{ id: "cam", kind: "camera", z: 1, cameraId: "main" }] }],
    ]),
    elements: new Map([
      ["bg", { id: "bg", kind: "graphic", visible: true, boxFixed: true }],
      ["cam", { id: "cam", kind: "camera", visible: true, boxFixed: false }],
      ["logo", { id: "logo", kind: "clip", visible: false, boxFixed: false }],
      ["guest", { id: "guest", kind: "guest", visible: true, boxFixed: false }],
      ["plain", { id: "plain", kind: "clip", visible: true, boxFixed: false }],
    ]),
    overlays: new Set(),
    templates: new Set(),
    breakingTemplates: new Set(),
    tickerExists: false,
    clockElements: new Set(),
    plugins: new Set(),
    automationRules: new Set(),
    automation: [],
    bindings: new Map(),
    assets: new Map(),
    videoClips: new Set(),
    transitionPresets: new Map(),
  } as unknown as PackageInfo;
  state.loadPackage(pkg);
  return state;
}

/** All of a picture, with what is behind it (v0.4.46 rows 57 and 58), that comes and goes as most do (row 65). */
const AS_SHOT = { crop: { u: 0, v: 0, w: 1, h: 1 }, wall: null, effects: {}, sound: null, frame: null, chart: null, entrance: { kind: "fade", durationFrames: 9 }, atEnd: null };

test("a scene's elements, top first: higher z, and at the same z the later declared", () => {
  const v = loaded().sceneElementsView("S");
  // `plain` has no z (0, as the render node reads it) and is declared after
  // `bg`, so it draws over it: the render node's sort is stable, by z.
  assert.deepEqual(v.map((e) => e.id), ["logo", "cam", "guest", "plain", "bg"]);
  assert.deepEqual(loaded().sceneElementsView("NOPE"), [], "a scene the show does not have: none");
});

test("each says where it comes from, and its declaration with the manifest's defaults", () => {
  const byId = new Map(loaded().sceneElementsView("S").map((e) => [e.id, e]));
  assert.deepEqual(byId.get("cam")!.source, { kind: "camera", id: "main" });
  assert.deepEqual(byId.get("guest")!.source, { kind: "guest", id: "g1" });
  assert.deepEqual(byId.get("logo")!.source, { kind: "asset", id: "logo_png" });
  assert.deepEqual(byId.get("bg")!.source, { kind: "template", id: "TPL" });
  assert.equal(byId.get("plain")!.source, null);
  assert.deepEqual(byId.get("cam")!.declared, { ...AS_SHOT, visible: true, opacity: 1, box: { x: 0.5, y: 0, w: 0.5, h: 1 } });
  assert.deepEqual(byId.get("logo")!.declared, { ...AS_SHOT, sound: { gainDb: 0, muted: false }, atEnd: "stay", visible: false, opacity: 0.8, box: { x: 0, y: 0, w: 1, h: 1 } });
  assert.equal(byId.get("bg")!.boxFixed, true, "a graphic's box is fixed");
  assert.equal(byId.get("cam")!.boxFixed, false);
  const cam = byId.get("cam")!;
  assert.deepEqual([cam.visible, cam.opacity, cam.box, cam.changedHere, cam.changedEverywhere], [
    true, 1, { x: 0.5, y: 0, w: 0.5, h: 1 }, [], [],
  ], "unchanged: as declared");
});

test("the changes lay on field by field: the scene's own over every element's over the declaration", () => {
  const state = loaded();
  state.patchElement("cam", { opacity: 0.5, transform: { x: 0.25 } });
  state.patchElement("cam", { visible: false, transform: { w: 0.3, h: 0.3 } }, "S");
  const cam = state.sceneElementsView("S").find((e) => e.id === "cam")!;
  assert.equal(cam.visible, false, "the scene's own");
  assert.equal(cam.opacity, 0.5, "every element's");
  assert.deepEqual(cam.box, { x: 0, y: 0, w: 0.3, h: 0.3 }, "the scene's own box, whole, its absent keys at the defaults");
  assert.deepEqual(cam.declared, { ...AS_SHOT, visible: true, opacity: 1, box: { x: 0.5, y: 0, w: 0.5, h: 1 } },
    "the declaration is the show's own, whatever is laid on it: AS PLANNED goes back to it");
  assert.deepEqual(cam.changedHere.sort(), ["transform", "visible"]);
  assert.deepEqual(cam.changedEverywhere.sort(), ["opacity", "transform"]);
  const other = state.sceneElementsView("S2")[0]!;
  assert.deepEqual([other.visible, other.opacity, other.box, other.changedHere], [
    true, 0.5, { x: 0.25, y: 0, w: 1, h: 1 }, [],
  ], "S2 sees every element's change and not S's own");
});

test("show.getState hands the board each scene's elements", () => {
  const state = loaded();
  state.patchElement("cam", { visible: false }, "S2");
  const scenes = state.showStateView().scenes as Array<{ id: string; elements: SceneElementView[] }>;
  assert.deepEqual(scenes.map((s) => [s.id, s.elements.length]), [["S", 5], ["S2", 1]]);
  assert.equal(scenes[1]!.elements[0]!.visible, false);
  assert.deepEqual(scenes[1]!.elements[0]!.changedHere, ["visible"]);
});
