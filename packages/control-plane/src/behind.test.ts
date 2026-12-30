//! SPEC v0.4.46 row 86: what is put behind somebody whose wall is taken out.
//! It covers the whole View, whatever its shape (`placed_in` in
//! `crates/nbe-engine/src/scene.rs`), and a video goes round without a sound.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { mediaFolder } from "./media.js";
import { MockRenderBridge } from "./render-bridge.js";
import { ControlPlaneState, type ElementBox, type OwnMedia, type PackageElement, type PackageInfo, type PackageItem, type SceneElementView } from "./state.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };
const code = (c: string, says = /./) => (e: unknown) => (e as { code?: string }).code === c && says.test((e as Error).message);
const VIEW = { x: 0, y: 0, w: 1, h: 1 };
/** A picture three quarters as wide as the View, and one that is half as high. */
const NARROW = { x: 0.125, y: 0, w: 0.75, h: 1 };
const LOW = { x: 0, y: 0.25, w: 1, h: 0.5 };

const SCENES: Record<string, PackageElement[]> = { HOST: [{ id: "cam", kind: "camera", cameraId: "main", z: 1 }] };

function show(): PackageInfo {
  const items: PackageItem[] = [{ id: "H", kind: "sceneRef", sceneRef: "HOST" }];
  const own = (is: OwnMedia["is"], shape?: ElementBox) => ({ is, ...(shape && { shape }) });
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    items: new Map(items.map((i) => [i.id, i])),
    sequences: new Set(["R"]),
    scenes: new Map(Object.entries(SCENES).map(([id, elements]) => [id, { name: id, elements }])),
    elements: new Map(Object.values(SCENES).flat().map((e) => [e.id, { id: e.id, kind: e.kind, visible: true }])),
    overlays: new Set(),
    overlayFiles: new Map(),
    overlayElements: new Map(),
    overlayScenes: new Map(),
    templates: new Set(),
    breakingTemplates: new Set(),
    tickerExists: false,
    clockElements: new Set(),
    plugins: new Set(),
    automationRules: new Set(),
    automation: [],
    bindings: new Map(),
    assets: new Map([["city", "city.mp4"], ["globe", "globe.mp4"], ["beach", "beach.png"], ["world", "world.json"]]),
    media: new Map([["city", own("clip")], ["globe", own("loop")], ["beach", own("still", NARROW)], ["world", own("chart")]]),
    pictures: ["beach"],
    videoClips: new Set(["city"]),
    transitionPresets: new Map(),
    fallbackAssetId: "beach",
  } as unknown as PackageInfo;
}

function board() {
  const state = new ControlPlaneState();
  const root = mkdtempSync(join(tmpdir(), "nbe-behind-"));
  mkdirSync(mediaFolder(root, "show-1"), { recursive: true });
  for (const file of ["rain-1.mp4", "wall-1.png"]) writeFileSync(join(mediaFolder(root, "show-1"), file), "x");
  state.mediaRoot = root;
  state.loadPackage(show());
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: noPersist };
  const run = async (command: string, payload: Record<string, unknown> = {}) =>
    (
      await dispatch(deps, buildRegistry(deps), {
        connectionId: "c1",
        role: "operator" as never,
        envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
      })
    ).data as { elements: string[] };
  /** `what` behind the camera, and the id it has there. */
  const behind = async (what: Record<string, unknown>) => (await run("scene.set", { sceneId: "HOST", elements: [what, { id: "cam" }] })).elements[0]!;
  const seen = (id: string): SceneElementView => state.sceneElementsView("HOST").find((e) => e.id === id)!;
  /** The scene's elements as the render node was last sent them. */
  const sent = () => {
    const last = bridge.drain().filter((d) => d.command === "rundown.items").at(-1)?.payload as { scenes: Array<{ id: string; elements: PackageElement[] }> } | undefined;
    return last?.scenes.find((s) => s.id === "HOST")?.elements;
  };
  return { state, run, behind, seen, sent };
}

const near = (a: ElementBox, b: ElementBox) => assert.ok((["x", "y", "w", "h"] as const).every((k) => Math.abs(a[k] - b[k]) < 1e-9), `${JSON.stringify(a)} is not ${JSON.stringify(b)}`);
const quietly = { atEnd: "again", audio: { muted: true } };

test("a video behind somebody goes round, makes no sound, and is so as the show has it", async () => {
  const { run, behind, seen, sent } = board();
  const id = await behind({ source: { kind: "media", id: "city" }, fill: true, ...quietly });
  assert.deepEqual([seen(id).atEnd, seen(id).sound, seen(id).box], ["again", { gainDb: 0, muted: true }, VIEW]);
  const [city, cam] = sent()!;
  assert.deepEqual([city!.id, city!.kind, city!.atEnd, city!.audio, city!.fill, cam!.id], [id, "clip", "again", { muted: true }, true, "cam"], "under the camera");

  // Changed by hand, it can be put back: this is what the show has now.
  await run("element.set", { elementId: id, scope: "HOST", patch: { atEnd: "stay" } });
  assert.deepEqual([seen(id).atEnd, seen(id).declared.atEnd], ["stay", "again"]);
  await run("edit.undo");
  await run("edit.undo");
  assert.equal(seen(id), undefined, "one step put it there, and one takes it away");
});

test("a picture of another shape leaves nothing of the View bare", async () => {
  const { state, behind, seen, sent } = board();
  const beach = await behind({ source: { kind: "media", id: "beach" }, fill: true });
  near(seen(beach).box, { x: 0, y: -1 / 6, w: 1, h: 4 / 3 });
  near(sent()![0]!.transform as ElementBox, { x: 0, y: -1 / 6, w: 1, h: 4 / 3 });

  // One that has just come: until its shape is known, all of the View.
  const wall = await behind({ file: "wall-1.png", name: "Wall", fill: true });
  assert.deepEqual(seen(wall).box, VIEW);
  assert.deepEqual([sent()![0]!.fill, sent()], [true, undefined], "the render node measures it itself");
  state.noteMedia([{ id: wall, state: "ready", transform: LOW, durationFrames: 1, hasAudio: false }]);
  near(seen(wall).box, { x: -0.5, y: 0, w: 2, h: 1 });

  // Not asked for, it is whole, as ever.
  near(seen(await behind({ file: "wall-1.png", name: "Wall" })).box, LOW);
});

test("what cannot be behind somebody so is refused, and nothing is changed", async () => {
  const { state, behind, seen } = board();
  const media = (id: string) => ({ source: { kind: "media", id } });
  for (const [what, says] of [
    [{ ...media("beach"), atEnd: "again" }, /only a video/],
    [{ file: "wall-1.png", name: "Wall", atEnd: "again" }, /only a video/],
    [{ ...media("world"), atEnd: "again" }, /only a video/],
    [{ source: { kind: "guest", id: "ana" }, atEnd: "again" }, /only a video/],
    [{ ...media("world"), fill: true }, /covers the whole View/],
    [{ source: { kind: "guest", id: "ana" }, fill: true }, /covers the whole View/],
    [{ ...media("beach"), fill: true, box: { x: 0, y: 0, w: 0.5, h: 0.5 } }, /in no box/],
    [{ ...media("beach"), fill: true, frame: { width: 0.2 } }, /in no box/],
  ] as const) await assert.rejects(behind(what), code("E_BAD_PAYLOAD", says), JSON.stringify(what));
  assert.deepEqual(state.sceneElementsView("HOST").map((e) => e.id), ["cam"]);

  // One the show has as a loop goes round already; a file of the board's may be told to.
  assert.equal(seen(await behind({ ...media("globe"), fill: true, ...quietly })).atEnd, null);
  assert.equal(seen(await behind({ file: "rain-1.mp4", name: "Rain", fill: true, ...quietly })).atEnd, "again");
});

test("it is there the next night", async () => {
  const { state, behind } = board();
  const id = await behind({ source: { kind: "media", id: "beach" }, fill: true });
  const { RundownPlanSchema } = await import("./rundown.js");
  const kept = RundownPlanSchema.parse(JSON.parse(JSON.stringify(state.rundownPlan())));
  assert.deepEqual(kept.scenes[0]!.elements[0], { id, source: { kind: "media", id: "beach", own: "still" }, fill: true });
});
