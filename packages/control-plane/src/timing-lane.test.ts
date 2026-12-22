//! SPEC v0.4.46 row 21 (sheet 4 C3, sheet 3 A6): the board's timing lane
//! counts back from the show's planned length. The manifest may give the
//! rundown a length (`lengthFrames`) and a live item its planned length
//! (`plannedFrames`); the operator may set the show's length as it runs
//! (`show.length.set`). The control plane indexes, keeps and hands both to
//! the board with the rundown; the engine never reads them.
import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { indexPackage } from "./package.js";
import { journalOf } from "./persistence.js";
import { MockRenderBridge } from "./render-bridge.js";
import { ControlPlaneState } from "./state.js";

function writePackage(lengthFrames?: number): string {
  const dir = mkdtempSync(join(tmpdir(), "nbe-timing-lane-"));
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
      rundown: {
        id: "R",
        ...(lengthFrames === undefined ? {} : { lengthFrames }),
        items: [
          { id: "A1", kind: "sceneRef", sceneRef: "SCN", plannedFrames: 900 },
          { id: "A2", kind: "sceneRef", sceneRef: "SCN" },
        ],
      },
      control: { bindings: [] },
    }),
  );
  return dir;
}

type Rundown = { lengthFrames: number | null; items: Array<{ id: string; plannedFrames: number | null }> };
const rundownOf = (state: ControlPlaneState): Rundown => state.showStateView()["rundown"] as Rundown;

const noPersist = { onDirty: () => {}, flushNow: () => {} };

function loaded(lengthFrames?: number): { deps: DispatchDeps; state: ControlPlaneState; bridge: MockRenderBridge } {
  const state = new ControlPlaneState();
  state.loadPackage(indexPackage(writePackage(lengthFrames)));
  const bridge = new MockRenderBridge();
  return { deps: { state, bridge, persistence: noPersist }, state, bridge };
}

async function run(d: DispatchDeps, command: string, payload: Record<string, unknown>, role = "operator") {
  try {
    const r = await dispatch(d, buildRegistry(d), {
      connectionId: "c1",
      role: role as never,
      envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
    });
    return { ok: true as const, data: r.data };
  } catch (e) {
    return { ok: false as const, code: (e as { code?: string }).code, message: (e as Error).message };
  }
}

test("the show's length and a live item's planned length are indexed from the manifest and handed to the board with the rundown", () => {
  const pkg = indexPackage(writePackage(54000));
  assert.equal(pkg.lengthFrames, 54000);
  assert.equal(pkg.items.get("A1")?.plannedFrames, 900);
  assert.equal(pkg.items.get("A2")?.plannedFrames, undefined);

  const state = new ControlPlaneState();
  state.loadPackage(pkg);
  const rundown = rundownOf(state);
  assert.equal(rundown.lengthFrames, 54000);
  assert.deepEqual(
    rundown.items.map((i) => [i.id, i.plannedFrames]),
    [
      ["A1", 900],
      ["A2", null],
    ],
    "an item without a plan says null, as an older control plane says nothing",
  );

  const bare = new ControlPlaneState();
  bare.loadPackage(indexPackage(writePackage()));
  assert.equal(rundownOf(bare).lengthFrames, null, "a manifest without a length has none");
});

test("show.length.set: the operator's length is the board's until it is cleared or a show is loaded; the engine is sent nothing", async () => {
  const { deps, state, bridge } = loaded(54000);

  const set = await run(deps, "show.length.set", { lengthFrames: 63000 });
  assert.deepEqual(set, { ok: true, data: { lengthFrames: 63000 } });
  assert.equal(rundownOf(state).lengthFrames, 63000, "the operator's over the manifest's");
  assert.equal(bridge.drain().length, 0, "the engine never reads the length");
  assert.equal(journalOf(state)["showLength"], 63000, "kept across a restart of the control plane");

  const cleared = await run(deps, "show.length.set", { lengthFrames: null });
  assert.deepEqual(cleared, { ok: true, data: { lengthFrames: 54000 } }, "null: back to the manifest's");
  assert.equal(rundownOf(state).lengthFrames, 54000);

  for (const [why, payload] of [
    ["no show is 0 frames long", { lengthFrames: 0 }],
    ["frames are whole", { lengthFrames: 1.5 }],
    ["the length is required (null clears)", {}],
  ] as const) {
    const r = await run(deps, "show.length.set", payload);
    assert.equal(r.ok ? "ok" : r.code, "E_BAD_PAYLOAD", why);
  }

  assert.equal((await run(deps, "show.length.set", { lengthFrames: 60000 }, "producer")).ok, true, "a producer prepares it");
  const monitor = await run(deps, "show.length.set", { lengthFrames: 1 }, "monitor");
  assert.equal(monitor.ok ? "ok" : monitor.code, "E_AUTH", "a monitor watches the lane, it does not set it");
  assert.equal(rundownOf(state).lengthFrames, 60000, "a refusal changes nothing");

  state.loadPackage(state.pkg!);
  assert.equal(rundownOf(state).lengthFrames, 54000, "a load starts from the manifest's length");
});

test("show.length.set with no show loaded is refused by name", async () => {
  const state = new ControlPlaneState();
  const r = await run({ state, bridge: new MockRenderBridge(), persistence: noPersist }, "show.length.set", { lengthFrames: 54000 });
  assert.deepEqual(r, { ok: false, code: "E_FORBIDDEN_STATE", message: "show.length.set: no show is loaded" });
});
