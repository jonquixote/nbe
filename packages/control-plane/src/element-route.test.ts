//! SPEC v0.4.44 row 5: `element.toggle` and `element.set` change what airs.
//!
//! Refused unbuilt by row 1 (the render node had no route for either), they
//! now patch the element on the control plane and send the engine the patch
//! resolved: a toggle carries the `visible` decided here, so a replay or a
//! resync never flips it twice. `show.resync` carries the whole set, the
//! journal keeps it for an adopting control plane, and a load or an unload
//! starts from the manifest. A `scope` (v0.4.46 row 22) is a scene: the
//! change is that scene's own, keyed `<scene>/<element>`, and a change to
//! every element with the id is the last word on what it changes. What is
//! still unbuilt is refused, changing nothing: the box of a graphic, ticker
//! or clock, which has no picture for `chromaKey` (row 57) or
//! `transform.crop` (row 58) either. The engine's half, in pixels, is
//! `crates/nbe-engine/tests/element_route.rs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { ControlPlaneState, type PackageInfo } from "./state.js";
import { MockRenderBridge } from "./render-bridge.js";
import { indexPackage } from "./package.js";
import { journalOf } from "./persistence.js";
import { PROTOCOL_VERSION } from "./protocol.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };

/**
 * A loaded show: PIC a picture, CARD a graphic, HIDDEN a picture declared
 * hidden. Scene S declares all three; scene S2 declares PIC (declared hidden
 * there) and CARD.
 */
function makeDeps(): { deps: DispatchDeps; bridge: MockRenderBridge; state: ControlPlaneState } {
  const state = new ControlPlaneState();
  const pkg: PackageInfo = {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: undefined,
    items: new Map([["A", { id: "A", kind: "sceneRef", sceneRef: "S" }]]),
    sequences: new Set(["R"]),
    scenes: new Map([
      ["S", { elements: [
        { id: "PIC", kind: "clip", visible: true },
        { id: "CARD", kind: "graphic", visible: true },
        { id: "HIDDEN", kind: "clip", visible: false },
        { id: "MIXED", kind: "graphic" },
      ] }],
      ["S2", { elements: [
        { id: "PIC", kind: "clip", visible: false },
        { id: "CARD", kind: "graphic" },
        { id: "MIXED", kind: "clip" },
      ] }],
    ]),
    elements: new Map([
      ["PIC", { id: "PIC", kind: "clip", visible: true, boxFixed: false }],
      ["CARD", { id: "CARD", kind: "graphic", visible: true, boxFixed: true }],
      ["HIDDEN", { id: "HIDDEN", kind: "clip", visible: false, boxFixed: false }],
      // A graphic in S, a picture in S2: its box is fixed everywhere, not in S2.
      ["MIXED", { id: "MIXED", kind: "graphic", visible: true, boxFixed: true }],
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
    fallbackAssetId: undefined,
  } as unknown as PackageInfo;
  state.loadPackage(pkg);
  const bridge = new MockRenderBridge();
  return { deps: { state, bridge, persistence: noPersist }, bridge, state };
}

async function run(d: DispatchDeps, command: string, payload: Record<string, unknown>) {
  return dispatch(d, buildRegistry(d), {
    connectionId: "c1",
    role: "operator" as never,
    envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
  });
}

const sent = (bridge: MockRenderBridge) => bridge.drain().map((d) => ({ command: d.command, payload: d.payload }));

test("a toggle flips what airs, and the engine is sent the visible it decided", async () => {
  const { deps, bridge, state } = makeDeps();
  const before = state.stateVersion;
  const res = await run(deps, "element.toggle", { elementId: "PIC" });
  assert.deepEqual(res.data, { elementId: "PIC", visible: false });
  assert.equal(res.stateVersion, before + 1, "one bump");
  assert.deepEqual(sent(bridge), [{ command: "element.toggle", payload: { elementId: "PIC", visible: false } }]);

  await run(deps, "element.toggle", { elementId: "PIC" });
  assert.deepEqual(sent(bridge), [{ command: "element.toggle", payload: { elementId: "PIC", visible: true } }], "flipped back");

  // An explicit `visible` is idempotent: twice is still hidden.
  for (let i = 0; i < 2; i++) {
    await run(deps, "element.toggle", { elementId: "PIC", visible: false });
    assert.deepEqual(sent(bridge), [{ command: "element.toggle", payload: { elementId: "PIC", visible: false } }]);
  }
  assert.deepEqual(state.elementPatches.get("PIC"), { visible: false });

  // An element declared hidden toggles to shown.
  const shown = await run(deps, "element.toggle", { elementId: "HIDDEN" });
  assert.deepEqual(shown.data, { elementId: "HIDDEN", visible: true });
});

test("element.set lays each patch over the last and sends the patch it kept", async () => {
  const { deps, bridge, state } = makeDeps();
  await run(deps, "element.set", { elementId: "PIC", patch: { opacity: 0.5 } });
  assert.deepEqual(sent(bridge), [{ command: "element.set", payload: { elementId: "PIC", patch: { opacity: 0.5 } } }]);
  await run(deps, "element.set", { elementId: "PIC", patch: { transform: { x: 0.5, w: 0.5 } } });
  await run(deps, "element.toggle", { elementId: "PIC" });
  assert.deepEqual(state.elementPatches.get("PIC"), { opacity: 0.5, transform: { x: 0.5, w: 0.5 }, visible: false });
  // A graphic's opacity and visibility change; only its box is fixed.
  await run(deps, "element.set", { elementId: "CARD", patch: { opacity: 0.25, visible: false } });
  assert.deepEqual(state.elementPatches.get("CARD"), { opacity: 0.25, visible: false });
});

/** Its background and the part of it, as the board is told of `PIC` in scene S. */
const seen = (state: ControlPlaneState) => {
  const e = state.sceneElementsView("S").find((x) => x.id === "PIC")!;
  return { box: e.box, crop: e.crop, wall: e.wall };
};
const WHOLE = { u: 0, v: 0, w: 1, h: 1 };

test("v0.4.46 row 57: a wall is taken out of a picture's background, each part of how by itself", async () => {
  const { deps, bridge, state } = makeDeps();
  const set = (chromaKey: Record<string, unknown>, scope?: string) =>
    run(deps, "element.set", { elementId: "PIC", ...(scope && { scope }), patch: { chromaKey } });
  assert.equal(seen(state).wall, null);
  await set({ color: "green" });
  assert.deepEqual(sent(bridge), [{ command: "element.set", payload: { elementId: "PIC", patch: { chromaKey: { color: "green", enabled: true } } } }]);
  assert.deepEqual(seen(state).wall, { color: "green", tolerance: 0.3 });
  // The whole of it is sent and kept, whatever was named.
  await set({ tolerance: 0.45 }, "S");
  const own = { color: "green", enabled: true, tolerance: 0.45 };
  assert.deepEqual(sent(bridge), [{ command: "element.set", payload: { elementId: "PIC", scope: "S", patch: { chromaKey: own } } }]);
  assert.deepEqual(state.resyncSnapshot().elementPatches, { PIC: { chromaKey: { color: "green", enabled: true } }, "S/PIC": { chromaKey: own } });
  await set({ enabled: false }, "S");
  assert.equal(seen(state).wall, null);
  await set({ tolerance: 0.5 }, "S");
  assert.equal(seen(state).wall, null, "how much of it is not whether");
  await set({ enabled: true, customColorHex: "#000000" }, "S");
  assert.deepEqual(seen(state).wall, { color: "#000000", tolerance: 0.5 });
  await set({ color: "blue" }, "S");
  assert.deepEqual(seen(state).wall, { color: "blue", tolerance: 0.5 });
});

test("v0.4.46 row 58: a part of a picture is shown; a move leaves the part, and the part the place", async () => {
  const { deps, bridge, state } = makeDeps();
  const set = (transform: Record<string, unknown>) => run(deps, "element.set", { elementId: "PIC", scope: "S", patch: { transform } });
  assert.deepEqual(seen(state).crop, WHOLE);
  await set({ x: 0.5, w: 0.5 });
  bridge.drain();
  await set({ crop: { u: 0.25 } });
  const crop = { u: 0.25, v: 0, w: 0.75, h: 1 };
  assert.deepEqual(sent(bridge), [{ command: "element.set", payload: { elementId: "PIC", scope: "S", patch: { crop } } }], "all of what is left of it");
  assert.deepEqual(seen(state), { box: { x: 0.5, y: 0, w: 0.5, h: 1 }, crop, wall: null });
  await set({ x: 0.1 });
  assert.deepEqual(seen(state).crop, crop);
  await set({ x: 0, y: 0, w: 0.4, h: 0.4, crop: { u: 0.5, v: 0.5, w: 0.9, h: 0.25 } });
  assert.deepEqual(seen(state), { box: { x: 0, y: 0, w: 0.4, h: 0.4 }, crop: { u: 0.5, v: 0.5, w: 0.5, h: 0.25 }, wall: null }, "no part is outside of it");
});

test("a wall and a part made by hand are kept with the show, undone by their name, and gone when they are as written", async () => {
  const { deps, state } = makeDeps();
  const set = (patch: Record<string, unknown>) => run(deps, "element.set", { elementId: "PIC", scope: "S", patch });
  const kept = () => (state as unknown as { rundownPlan(): { patches: object } }).rundownPlan().patches;
  const undo = () => (state.showStateView().rundown as { undo: { did: string } | null }).undo?.did;
  await set({ chromaKey: { color: "green" } });
  assert.equal(undo(), "wall");
  assert.deepEqual(kept(), { "S/PIC": { chromaKey: { color: "green", enabled: true } } });
  await set({ transform: { x: 0, w: 0.5, crop: { w: 0.5 } } });
  assert.equal(undo(), "crop");
  await run(deps, "edit.undo", {});
  await set({ chromaKey: { enabled: false } });
  assert.deepEqual(kept(), {});
});

test("v0.4.46 row 65: how it comes and goes, each part by itself; kept with the show and undone by its name", async () => {
  const { deps, bridge, state } = makeDeps();
  state.pkg!.scenes.set("S3", { elements: [
    { id: "PIC", kind: "clip", entrance: { kind: "cut" } },
    { id: "SAYS", kind: "clip", entrance: { kind: "slide", durationFrames: 12 } },
    { id: "OLD", kind: "clip", enterAnimation: { durationFrames: 20 } },
  ] });
  const view = (scene: string, id: string) => state.sceneElementsView(scene).find((x) => x.id === id)!.entrance;
  const kept = () => (state as unknown as { rundownPlan(): { patches: object } }).rundownPlan().patches;
  const undo = () => (state.showStateView().rundown as { undo: { did: string } | null }).undo?.did;
  assert.deepEqual(view("S", "PIC"), { kind: "fade", durationFrames: 9 }, "0.3 s, when nothing is said of it");
  assert.deepEqual(["PIC", "SAYS", "OLD"].map((id) => view("S3", id)), [
    { kind: "cut", durationFrames: 9 }, { kind: "slide", durationFrames: 12 }, { kind: "fade", durationFrames: 20 },
  ]);
  const set = (entrance: Record<string, unknown>, scope?: string) =>
    run(deps, "element.set", { elementId: "PIC", ...(scope && { scope }), patch: { entrance } });
  await set({ kind: "grow" }, "S");
  await set({ durationFrames: 15 }, "S");
  const own = { kind: "grow", durationFrames: 15 };
  assert.deepEqual(sent(bridge).at(-1), { command: "element.set", payload: { elementId: "PIC", scope: "S", patch: { entrance: own } } }, "the whole of it");
  assert.deepEqual([view("S", "PIC"), view("S2", "PIC").kind, undo()], [own, "fade", "entrance"]);
  assert.deepEqual(kept(), { "S/PIC": { entrance: own } });
  assert.deepEqual(state.resyncSnapshot().elementPatches, { "S/PIC": { entrance: own } });
  // Everywhere: the last word, over what the scenes have of their own.
  await set({ kind: "slide" });
  assert.deepEqual(["S", "S2", "S3"].map((id) => view(id, "PIC").kind), ["slide", "slide", "slide"]);
  await run(deps, "edit.undo", {});
  assert.deepEqual(view("S", "PIC"), own);
  // As it was written, it is not changed.
  await set({ kind: "fade", durationFrames: 9 }, "S");
  assert.deepEqual(kept(), {});
});

test("v0.4.46 row 65: the way to its new place takes as long as it is told, and is nothing of the element's", async () => {
  const { deps, bridge, state } = makeDeps();
  const patch = { transform: { x: 0.5, w: 0.5 } };
  await run(deps, "element.set", { elementId: "PIC", scope: "S", patch, overFrames: 9 });
  assert.deepEqual(sent(bridge), [{ command: "element.set", payload: { elementId: "PIC", scope: "S", patch, overFrames: 9 } }]);
  assert.deepEqual(state.resyncSnapshot().elementPatches, { "S/PIC": patch });
});

const REFUSED: Array<[string, Record<string, unknown>, string, RegExp]> = [
  // v0.4.46 row 22: a scope names a scene of the show that declares the
  // element; an item's id is no scene.
  ["element.toggle", { elementId: "PIC", scope: "A" }, "E_NOT_FOUND", /no scene A .*a scope names a scene/],
  ["element.toggle", { elementId: "HIDDEN", scope: "S2" }, "E_NOT_FOUND", /scene S2 declares no element HIDDEN/],
  ["element.set", { elementId: "HIDDEN", scope: "S2", patch: { opacity: 0.5 } }, "E_NOT_FOUND", /scene S2 declares no element HIDDEN/],
  ["element.set", { elementId: "CARD", scope: "S2", patch: { transform: { x: 0.5 } } }, "E_UNSUPPORTED_FEATURE", /is a graphic, whose box cannot move/],
  ["element.toggle", { elementId: "NOPE", scope: "S" }, "E_NOT_FOUND", /no such element/],
  // v0.4.46 rows 57 and 58: a picture's, and no graphic's.
  ["element.set", { elementId: "CARD", patch: { visible: false, chromaKey: { enabled: true } } }, "E_UNSUPPORTED_FEATURE", /is a graphic: it is no picture/],
  ["element.set", { elementId: "CARD", patch: { visible: false, transform: { crop: { u: 0.1 } } } }, "E_UNSUPPORTED_FEATURE", /is a graphic: it is no picture/],
  ["element.set", { elementId: "PIC", patch: { visible: false, chromaKey: { color: "custom" } } }, "E_BAD_PAYLOAD", /needs customColorHex/],
  ["element.set", { elementId: "PIC", patch: { visible: false, transform: { crop: { w: 0 } } } }, "E_BAD_PAYLOAD", /crop\.w/],
  ["element.set", { elementId: "CARD", patch: { visible: false, transform: { x: 0.5 } } }, "E_UNSUPPORTED_FEATURE", /is a graphic, whose box cannot move/],
  ["element.set", { elementId: "PIC", patch: { opacity: 2 } }, "E_BAD_PAYLOAD", /./],
  ["element.set", { elementId: "PIC", patch: { visible: false, transform: { x: 101 } } }, "E_BAD_PAYLOAD", /transform\.x/],
  ["element.set", { elementId: "PIC", patch: { visible: false, transform: { w: -1 } } }, "E_BAD_PAYLOAD", /transform\.w/],
  ["element.set", { elementId: "PIC", patch: { visible: false, entrance: { kind: "spin" } } }, "E_BAD_PAYLOAD", /./],
  ["element.set", { elementId: "PIC", patch: { visible: false, entrance: { durationFrames: 0 } } }, "E_BAD_PAYLOAD", /./],
  ["element.set", { elementId: "PIC", patch: { visible: false }, overFrames: 601 }, "E_BAD_PAYLOAD", /./],
  ["element.toggle", { elementId: "NOPE" }, "E_NOT_FOUND", /no such element/],
  ["element.set", { elementId: "NOPE", patch: { chromaKey: { enabled: true } } }, "E_NOT_FOUND", /no such element/],
];

for (const [command, payload, code, words] of REFUSED) {
  test(`${command} ${JSON.stringify(payload)} is refused ${code}, changes nothing and sends nothing`, async () => {
    const { deps, bridge, state } = makeDeps();
    const before = state.stateVersion;
    await assert.rejects(run(deps, command, payload), (e: unknown) => {
      const err = e as { code?: string; message?: string };
      return err.code === code && words.test(String(err.message));
    });
    assert.equal(state.stateVersion, before, "no bump");
    assert.deepEqual(bridge.drain(), [], "no directive");
    assert.equal(state.elementPatches.size, 0, "no patch kept, not even its readable part");
  });
}

test("the resync snapshot carries the whole set; the show opens with what a hand changed, and what a rule did starts from the manifest", async () => {
  const { deps, state } = makeDeps();
  assert.deepEqual(state.resyncSnapshot().elementPatches, {}, "present and empty: the engine holds none");
  await run(deps, "element.toggle", { elementId: "PIC" });
  await run(deps, "element.set", { elementId: "HIDDEN", patch: { visible: true, opacity: 0.5 } });
  assert.deepEqual(state.resyncSnapshot().elementPatches, {
    PIC: { visible: false },
    HIDDEN: { visible: true, opacity: 0.5 },
  });
  const pkg = state.requirePackage();
  state.patchElement("CARD", { opacity: 0.25 });
  state.loadPackage(pkg);
  // v0.4.46 row 37: by a hand, a change is the show's; by a rule, the night's.
  assert.deepEqual(state.resyncSnapshot().elementPatches, { PIC: { visible: false }, HIDDEN: { visible: true, opacity: 0.5 } });
  await run(deps, "rundown.restore", {});
  assert.deepEqual(state.resyncSnapshot().elementPatches, {}, "the show as written has them as written");
  state.loadPackage(pkg);
  assert.deepEqual(state.resyncSnapshot().elementPatches, {});
  await run(deps, "element.toggle", { elementId: "PIC" });
  state.unloadPackage();
  assert.equal(state.elementPatches.size, 0, "an unload clears them");
});

test("the journal keeps them, and adoption restores the readable, declared ones", async () => {
  const { deps, state } = makeDeps();
  await run(deps, "element.toggle", { elementId: "PIC" });
  const journal = journalOf(state);
  assert.deepEqual(journal.elementPatches, { PIC: { visible: false } });

  const adopted = new ControlPlaneState();
  const hello = {
    v: PROTOCOL_VERSION,
    kind: "engineHello",
    engineInstanceId: "engine-1",
    startedAtMs: Date.now() - 60_000,
    showRunning: true,
    masterFrame: 400,
    lastAppliedStateVersion: 44,
    package: { path: "/tmp/none", loadStateVersion: 5 },
    viewItem: null,
    viewItemStartFrame: null,
    previewItem: null,
    visibleOverlays: [],
    fallbackActive: false,
    recording: false,
    streamTransportState: "none",
  };
  adopted.adopt(
    state.requirePackage(),
    hello as never,
    {
      ...journal,
      elementPatches: { PIC: { visible: false }, GONE: { visible: false }, CARD: { opacity: 7 } },
    },
    Date.now(),
  );
  assert.deepEqual(Object.fromEntries(adopted.elementPatches), { PIC: { visible: false } });
  assert.deepEqual(adopted.resyncSnapshot().elementPatches, { PIC: { visible: false } }, "the adopting resync sends them");
});

test("the index knows each element's declared visibility, and a box is fixed if any element with the id is a graphic", () => {
  const dir = mkdtempSync(join(tmpdir(), "nbe-element-pkg-"));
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
      scenes: [
        {
          id: "S1",
          elements: [
            { id: "pic", kind: "clip", z: 1, assetId: "slate" },
            { id: "shared", kind: "graphic", z: 2, templateId: "t" },
          ],
        },
        { id: "S2", elements: [{ id: "shared", kind: "clip", z: 1, assetId: "slate" }] },
      ],
      overlays: [{ id: "o", elements: [{ id: "bug", kind: "clip", z: 5, assetId: "slate", visible: false }] }],
      rundown: { id: "R", items: [{ id: "A", kind: "sceneRef", sceneRef: "S1" }] },
      control: { bindings: [] },
    }),
  );
  const pkg = indexPackage(dir);
  assert.deepEqual(pkg.elements.get("pic"), { id: "pic", kind: "clip", visible: true, boxFixed: false });
  assert.deepEqual(pkg.elements.get("bug"), { id: "bug", kind: "clip", visible: false, boxFixed: false });
  assert.equal(pkg.elements.get("shared")!.boxFixed, true, "declared a graphic in S1, though a clip in S2 comes last");
});

test("v0.4.46 row 22: a scoped change is the scene's own, and the engine is sent its scope", async () => {
  const { deps, bridge, state } = makeDeps();
  // PIC is declared hidden in S2: a toggle there shows it, there only.
  const res = await run(deps, "element.toggle", { elementId: "PIC", scope: "S2" });
  assert.deepEqual(res.data, { elementId: "PIC", scope: "S2", visible: true });
  assert.deepEqual(sent(bridge), [{ command: "element.toggle", payload: { elementId: "PIC", scope: "S2", visible: true } }]);
  assert.deepEqual(Object.fromEntries(state.elementPatches), { "S2/PIC": { visible: true } });
  assert.equal(state.elementVisible("PIC"), true, "every PIC as declared: shown");
  assert.equal(state.elementVisible("PIC", "S2"), true);
  assert.equal(state.elementVisible("PIC", "S"), true);

  await run(deps, "element.set", { elementId: "PIC", scope: "S", patch: { opacity: 0.5, transform: { x: 0.5 } } });
  assert.deepEqual(sent(bridge), [
    { command: "element.set", payload: { elementId: "PIC", scope: "S", patch: { opacity: 0.5, transform: { x: 0.5 } } } },
  ]);
  // A graphic's opacity changes in one scene; only its box is fixed.
  await run(deps, "element.set", { elementId: "CARD", scope: "S2", patch: { opacity: 0.25 } });
  assert.deepEqual(Object.fromEntries(state.elementPatches), {
    "S2/PIC": { visible: true },
    "S/PIC": { opacity: 0.5, transform: { x: 0.5 } },
    "S2/CARD": { opacity: 0.25 },
  });
});

test("v0.4.46 row 22: a scoped toggle flips what the scene shows now, the change to every element counted", async () => {
  const { deps, state } = makeDeps();
  await run(deps, "element.toggle", { elementId: "PIC", visible: false });
  assert.equal(state.elementVisible("PIC", "S"), false, "hidden everywhere, so in S");
  const res = await run(deps, "element.toggle", { elementId: "PIC", scope: "S" });
  assert.deepEqual(res.data, { elementId: "PIC", scope: "S", visible: true }, "shown in S, over every PIC's change");
  assert.equal(state.elementVisible("PIC", "S"), true);
  assert.equal(state.elementVisible("PIC", "S2"), false);
});

test("v0.4.46 row 22: a change to every element with the id is the last word on what it changes", async () => {
  const { deps, state } = makeDeps();
  await run(deps, "element.set", { elementId: "PIC", scope: "S2", patch: { visible: false, opacity: 0.5 } });
  await run(deps, "element.set", { elementId: "PIC", scope: "S", patch: { opacity: 0.25 } });
  await run(deps, "element.set", { elementId: "PIC", patch: { opacity: 1 } });
  assert.deepEqual(
    Object.fromEntries(state.elementPatches),
    { "S2/PIC": { visible: false }, PIC: { opacity: 1 } },
    "each scene's own opacity gave way, its visibility stands, and S's own, left changing nothing, is gone",
  );
  await run(deps, "element.toggle", { elementId: "PIC", visible: true });
  assert.deepEqual(Object.fromEntries(state.elementPatches), { PIC: { opacity: 1, visible: true } });
  // Another element's own change is not touched.
  await run(deps, "element.toggle", { elementId: "CARD", scope: "S2", visible: false });
  await run(deps, "element.toggle", { elementId: "PIC", visible: false });
  assert.deepEqual(state.elementPatches.get("S2/CARD"), { visible: false });
});

test("v0.4.46 row 22: a refused change to every element gives each scene's own change back", () => {
  const { state } = makeDeps();
  state.patchElement("PIC", { visible: false }, "S2");
  const before = state.captureOnAir();
  state.patchElement("PIC", { visible: true });
  const after = state.captureOnAir();
  assert.equal(state.elementPatches.has("S2/PIC"), false);
  const { restored } = state.restoreOnAir(before, after);
  assert.deepEqual(Object.fromEntries(state.elementPatches), { "S2/PIC": { visible: false } });
  assert.deepEqual(restored.sort(), ["elementPatches[PIC]", "elementPatches[S2/PIC]"]);
});

test("v0.4.46 row 22: the resync, the journal and adoption carry a scene's own change", async () => {
  const { deps, state } = makeDeps();
  await run(deps, "element.toggle", { elementId: "PIC", scope: "S2" });
  assert.deepEqual(state.resyncSnapshot().elementPatches, { "S2/PIC": { visible: true } });
  const journal = journalOf(state);
  assert.deepEqual(journal.elementPatches, { "S2/PIC": { visible: true } });

  const adopted = new ControlPlaneState();
  const hello = {
    v: PROTOCOL_VERSION,
    kind: "engineHello",
    engineInstanceId: "engine-1",
    startedAtMs: Date.now() - 60_000,
    showRunning: true,
    masterFrame: 400,
    lastAppliedStateVersion: 44,
    package: { path: "/tmp/none", loadStateVersion: 5 },
    viewItem: null,
    viewItemStartFrame: null,
    previewItem: null,
    visibleOverlays: [],
    fallbackActive: false,
    recording: false,
    streamTransportState: "none",
  };
  adopted.adopt(
    state.requirePackage(),
    hello as never,
    {
      ...journal,
      elementPatches: {
        "S2/PIC": { visible: true },
        "S2/HIDDEN": { visible: true }, // S2 declares no HIDDEN
        "S9/PIC": { visible: true }, // no scene S9
        "S/CARD": { opacity: 7 }, // does not read
      },
    },
    Date.now(),
  );
  assert.deepEqual(Object.fromEntries(adopted.elementPatches), { "S2/PIC": { visible: true } });
  assert.deepEqual(adopted.resyncSnapshot().elementPatches, { "S2/PIC": { visible: true } });
});

test("v0.4.46 row 22: a scoped box is checked against the scene's own element", async () => {
  const { deps, state } = makeDeps();
  await assert.rejects(run(deps, "element.set", { elementId: "MIXED", patch: { transform: { x: 0.5 } } }), (e: unknown) =>
    (e as { code?: string }).code === "E_UNSUPPORTED_FEATURE");
  await assert.rejects(run(deps, "element.set", { elementId: "MIXED", scope: "S", patch: { transform: { x: 0.5 } } }), (e: unknown) =>
    (e as { code?: string }).code === "E_UNSUPPORTED_FEATURE");
  await run(deps, "element.set", { elementId: "MIXED", scope: "S2", patch: { transform: { x: 0.5 } } });
  assert.deepEqual(Object.fromEntries(state.elementPatches), { "S2/MIXED": { transform: { x: 0.5 } } }, "a picture in S2 moves there");
});
