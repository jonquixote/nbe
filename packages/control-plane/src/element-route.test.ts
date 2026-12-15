//! SPEC v0.4.44 row 5: `element.toggle` and `element.set` change what airs.
//!
//! Refused unbuilt by row 1 (the render node had no route for either), they
//! now patch the element on the control plane and send the engine the patch
//! resolved: a toggle carries the `visible` decided here, so a replay or a
//! resync never flips it twice. `show.resync` carries the whole set, the
//! journal keeps it for an adopting control plane, and a load or an unload
//! starts from the manifest. What is still unbuilt is refused, changing
//! nothing: a `scope`, `chromaKey`, `transform.crop`, and the box of a
//! graphic, ticker or clock. The engine's half, in pixels, is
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

/** A loaded show: PIC a picture, CARD a graphic, HIDDEN a picture declared hidden. */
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
    scenes: new Map(),
    elements: new Map([
      ["PIC", { id: "PIC", kind: "clip", visible: true, boxFixed: false }],
      ["CARD", { id: "CARD", kind: "graphic", visible: true, boxFixed: true }],
      ["HIDDEN", { id: "HIDDEN", kind: "clip", visible: false, boxFixed: false }],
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

const REFUSED: Array<[string, Record<string, unknown>, string, RegExp]> = [
  ["element.toggle", { elementId: "PIC", scope: "A" }, "E_UNSUPPORTED_FEATURE", /scoped toggle is not built/],
  ["element.set", { elementId: "PIC", patch: { visible: false, chromaKey: { enabled: true } } }, "E_UNSUPPORTED_FEATURE", /no keyer/],
  ["element.set", { elementId: "PIC", patch: { visible: false, transform: { crop: { u: 0.1 } } } }, "E_UNSUPPORTED_FEATURE", /nothing draws a crop/],
  ["element.set", { elementId: "CARD", patch: { visible: false, transform: { x: 0.5 } } }, "E_UNSUPPORTED_FEATURE", /is a graphic, whose box cannot move/],
  ["element.set", { elementId: "PIC", patch: { opacity: 2 } }, "E_BAD_PAYLOAD", /./],
  ["element.set", { elementId: "PIC", patch: { visible: false, transform: { x: 9 } } }, "E_BAD_PAYLOAD", /transform\.x/],
  ["element.set", { elementId: "PIC", patch: { visible: false, transform: { w: -1 } } }, "E_BAD_PAYLOAD", /transform\.w/],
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

test("the resync snapshot carries the whole set, and a load or an unload starts from the manifest", async () => {
  const { deps, state } = makeDeps();
  assert.deepEqual(state.resyncSnapshot().elementPatches, {}, "present and empty: the engine holds none");
  await run(deps, "element.toggle", { elementId: "PIC" });
  await run(deps, "element.set", { elementId: "HIDDEN", patch: { visible: true, opacity: 0.5 } });
  assert.deepEqual(state.resyncSnapshot().elementPatches, {
    PIC: { visible: false },
    HIDDEN: { visible: true, opacity: 0.5 },
  });
  const pkg = state.requirePackage();
  state.loadPackage(pkg);
  assert.deepEqual(state.resyncSnapshot().elementPatches, {}, "a load clears them");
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
