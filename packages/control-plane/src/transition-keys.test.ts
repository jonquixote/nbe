//! SPEC v0.4.46 row 61: the board's transition keys, and how each one goes.
//!
//! The drawing is `crates/nbe-engine/tests/wipe_shapes.rs`; preflight's check
//! of a wipe's picture is in `crates/nbe-preflight/tests/unbuilt.rs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { IDLE_PNG } from "./armed-png.js";
import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { mediaFolder } from "./media.js";
import { indexPackage } from "./package.js";
import { StatePersistence } from "./persistence.js";
import { MockRenderBridge } from "./render-bridge.js";
import { ControlPlaneState } from "./state.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };
const code = (c: string, says?: RegExp) => (e: unknown) => (e as { code?: string }).code === c && (says?.test((e as Error).message) ?? true);

const WIPE = { id: "W", kind: "wipe", durationFrames: 40, direction: "left", softness: 0.2 };
const SLIDE = { id: "S", kind: "slide", durationFrames: 24, direction: "up", easing: "linear" };

function packageWith(transitions: unknown[] = [], over: Record<string, unknown> = {}): string {
  const at = mkdtempSync(join(tmpdir(), "nbe-keys-"));
  for (const f of ["slate.png", "ramp.png"]) writeFileSync(join(at, f), IDLE_PNG);
  writeFileSync(join(at, "clip.mp4"), "x");
  const items = ["A", "B"].map((id) => ({ id, kind: "sceneRef", sceneRef: `SCN_${id}` }));
  writeFileSync(join(at, "manifest.json"), JSON.stringify({
    manifestVersion: "0.4",
    network: { id: "nbe", name: "NBE" },
    show: {
      id: "show-1",
      title: "T",
      fallbackAssetId: "slate",
      video: { width: 1920, height: 1080, frameRate: 60, colorSpace: "rec709" },
      audio: { sampleRate: 48000, loudnessTargetLufs: -16, truePeakDbtp: -1.5 },
    },
    assets: [
      { id: "slate", kind: "image", source: "slate.png" },
      { id: "ramp", kind: "image", source: "ramp.png" },
      { id: "gone", kind: "image", source: "gone.png" },
      { id: "clip", kind: "video", source: "clip.mp4" },
    ],
    overlays: [],
    scenes: items.map((i) => ({ id: i.sceneRef, elements: [{ id: "cam", kind: "camera", z: 0, cameraId: "main" }] })),
    transitions,
    control: { bindings: [] },
    rundown: { id: "R", items },
    ...over,
  }));
  return at;
}

function board(at = packageWith([WIPE, SLIDE])) {
  const root = mkdtempSync(join(tmpdir(), "nbe-keys-media-"));
  const folder = mediaFolder(root, "show-1");
  mkdirSync(folder, { recursive: true });
  for (const f of ["leaf-1.png", "storm-1.mp4"]) writeFileSync(join(folder, f), "x");
  const state = new ControlPlaneState();
  state.mediaRoot = root;
  state.loadPackage(indexPackage(at));
  state.preflightPassed = true;
  state.showState = "RUNNING";
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: noPersist };
  const run = async (command: string, payload: Record<string, unknown> = {}, role = "operator") =>
    (
      await dispatch(deps, buildRegistry(deps), {
        connectionId: "c1",
        role: role as never,
        envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
      })
    ).data;
  const sent = () => bridge.drain().map((d) => ({ command: d.command, payload: d.payload as Record<string, unknown> }));
  /** What the engine is told of a take of the Preview by `payload`. */
  const take = async (payload: Record<string, unknown>, command = "view.take") => {
    await run("preview.set", { itemRef: state.viewItem === "A" ? "B" : "A" });
    sent();
    await run(command, payload);
    const { audio: _follows, ...way } = sent().find((d) => d.command === "view.take")!.payload;
    if (command === "view.tbar") await run("view.tbar", { position: 1 });
    return way;
  };
  return { state, run, sent, take, at };
}

type Key = { kind: string; durationFrames?: number; direction?: string; shape?: string; softness?: number; matteAssetId?: string; color?: string; changed: boolean };
const keys = (s: ControlPlaneState) => s.showStateView().switches as Key[];
const key = (s: ControlPlaneState, kind: string) => keys(s).find((k) => k.kind === kind)!;
const pictures = (s: ControlPlaneState) => s.showStateView().pictures as Array<{ id: string; name: string }>;

test("the keys are the same in every show, in the same places, each as long as the show says or as its kind is", () => {
  assert.equal(new ControlPlaneState().showStateView().switches, null, "no show: no keys of one");
  const bare = board(packageWith()).state;
  assert.deepEqual(keys(bare), [
    { kind: "mix", durationFrames: 30, changed: false },
    { kind: "wipe", durationFrames: 40, changed: false },
    { kind: "move", durationFrames: 40, changed: false },
    { kind: "slide", durationFrames: 40, changed: false },
    { kind: "dip", durationFrames: 60, changed: false },
  ], "half a second at this show's sixty frames, two thirds, and one");
  // A kind that is one more of these, and a sting, when the show has them.
  const more = board(packageWith([{ id: "Z", kind: "sting", stingAssetId: "clip", cutPointFrame: 5 }, { id: "Y", kind: "swipe" }, SLIDE, WIPE])).state;
  assert.deepEqual(keys(more).map((k) => k.kind), ["mix", "wipe", "move", "slide", "swipe", "dip", "sting"], "not in the order they were written");
  assert.deepEqual(key(more, "wipe"), { kind: "wipe", durationFrames: 40, direction: "left", softness: 0.2, changed: false });
  assert.deepEqual(key(more, "sting"), { kind: "sting", changed: false }, "its length is its clip's");
  const lost = board(packageWith([{ id: "Z", kind: "sting", stingAssetId: "gone", cutPointFrame: 5 }])).state;
  assert.equal(key(lost, "sting"), undefined, "no key for a clip that is not there");
});

test("a take that names a kind goes the way the show's key of it does, from the board, a deck and the T-bar", async () => {
  const { state, run, take } = board(packageWith([WIPE, SLIDE, { ...WIPE, id: "W2", direction: "up" }, { id: "Z", kind: "sting", stingAssetId: "clip", cutPointFrame: 5 }]));
  const written = { transition: "wipe", durationFrames: 40, direction: "left", softness: 0.2 };
  assert.deepEqual(await take({ transition: "wipe" }), written, "the show's first wipe");
  assert.deepEqual(await take({ transition: "wipe", position: 0.25 }, "view.tbar"), { ...written, handPosition: 0.25 });
  assert.deepEqual(await take({ transition: "slide" }), { transition: "slide", durationFrames: 24, direction: "up", easing: "linear" });
  assert.deepEqual(await take({ transition: "sting" }), { transition: "sting", stingAssetId: "clip", cutPointFrame: 5 });

  await run("transition.set", { kind: "wipe", shape: "circle", softness: 0 });
  const circle = { transition: "wipe", durationFrames: 40, direction: "left", shape: "circle" };
  assert.deepEqual(await take({ transition: "wipe" }), circle);
  assert.deepEqual(await take({ transition: "wipe", position: 0.25 }, "view.tbar"), { ...circle, handPosition: 0.25 });
  // What a take says itself is so, for that take.
  assert.deepEqual(await take({ transition: "wipe", durationFrames: 12, direction: "down", shape: "doors", softness: 0.5 }), { transition: "wipe", durationFrames: 12, direction: "down", shape: "doors", softness: 0.5 });
  assert.deepEqual(await take({ transition: "wipe", matteAssetId: "ramp" }), { ...circle, matteAssetId: "ramp" });
  await assert.rejects(take({ transition: "wipe", matteAssetId: "nope" }), code("E_NOT_FOUND"));
  await assert.rejects(take({ transition: "wipe", matteAssetId: "clip" }), code("E_BAD_PAYLOAD"));
  // One that names a preset is that preset, whatever the key was set to.
  assert.deepEqual(await take({ preset: "W2" }), { transition: "wipe", durationFrames: 40, direction: "up", softness: 0.2 });
  // A kind the show has no preset of is as long as its key says.
  assert.deepEqual(await take({ transition: "mix" }), { transition: "mix", durationFrames: 30 });
  await run("transition.set", { kind: "mix", durationFrames: 30 });
  assert.equal(key(state, "mix").changed, false, "as it went already");
  assert.deepEqual(await take({ transition: "cut" }), { transition: "cut" });
  assert.deepEqual(await take({}), { transition: "cut" });
});

test("what is set of a key is kept beside what is not, and a shape and a picture take each other's place", async () => {
  const { state, run, sent } = board();
  await run("transition.set", { kind: "wipe", durationFrames: 90 });
  assert.deepEqual(key(state, "wipe"), { kind: "wipe", durationFrames: 90, direction: "left", softness: 0.2, changed: true });
  await run("transition.set", { kind: "wipe", shape: "clock", direction: "right" });
  assert.deepEqual(key(state, "wipe"), { kind: "wipe", durationFrames: 90, direction: "right", softness: 0.2, shape: "clock", changed: true });
  await run("transition.set", { kind: "wipe", picture: { assetId: "ramp" } });
  assert.deepEqual(key(state, "wipe"), { kind: "wipe", durationFrames: 90, direction: "right", softness: 0.2, shape: "clock", matteAssetId: "ramp", changed: true });
  await run("transition.set", { kind: "wipe", softness: 0 });
  assert.equal(key(state, "wipe").matteAssetId, "ramp", "its edge is its own matter");
  await run("transition.set", { kind: "wipe", shape: "blinds" });
  assert.equal(key(state, "wipe").matteAssetId, undefined);
  await run("transition.set", { kind: "dip", color: "#ffffff" });
  assert.deepEqual(key(state, "dip"), { kind: "dip", durationFrames: 60, color: "#ffffff", changed: true });
  assert.deepEqual(key(state, "slide"), { kind: "slide", durationFrames: 24, direction: "up", changed: false }, "the others go as they did");

  // The kind alone: as the show was written; and so is one put back by hand.
  await run("transition.set", { kind: "wipe" });
  assert.deepEqual(key(state, "wipe"), { kind: "wipe", durationFrames: 40, direction: "left", softness: 0.2, changed: false });
  await run("transition.set", { kind: "slide", direction: "down" });
  await run("transition.set", { kind: "slide", direction: "up" });
  assert.equal(key(state, "slide").changed, false);
  await run("transition.set", { kind: "wipe", shape: "edge" });
  assert.equal(key(state, "wipe").changed, false, "a straight edge is what a wipe without a shape has");
  assert.deepEqual(sent(), [], "the render node is told how a take goes with the take");

  for (const [payload, says] of [
    [{ kind: "mix", direction: "left" }, /a mix has no direction/],
    [{ kind: "slide", shape: "circle" }, /a slide has no shape/],
    [{ kind: "dip", picture: { assetId: "ramp" } }, /a dip has no picture/],
    [{ kind: "wipe", color: "#ffffff" }, /a wipe has no color/],
    [{ kind: "wipe", shape: "circle", picture: { assetId: "ramp" } }, /not both/],
    [{ kind: "wipe", picture: { assetId: "clip" } }, /not a picture/],
    [{ kind: "wipe", picture: { file: "storm-1.mp4", name: "Storm" } }, /by a picture, and by nothing else/],
    [{ kind: "wipe", picture: { file: "ships-1.csv", name: "Ships" } }, /by a picture, and by nothing else/],
    [{ kind: "wipe", shape: "star" }, /./],
  ] as const) {
    await assert.rejects(run("transition.set", payload), code("E_BAD_PAYLOAD", says), JSON.stringify(payload));
  }
  await assert.rejects(run("transition.set", { kind: "wipe", picture: { assetId: "nope" } }), code("E_NOT_FOUND"));
  assert.equal(key(state, "wipe").changed, false, "what is refused changes nothing");
});

test("a key's way is undone and done again, put back with the show, and kept for the show from one run to the next", async () => {
  const path = join(mkdtempSync(join(tmpdir(), "nbe-keys-state-")), "state.json");
  const { state, run, at } = board();
  const kept = new StatePersistence(state, path);
  const undo = () => (state.showStateView().rundown as { undo: { did: string } | null }).undo;
  await run("transition.set", { kind: "wipe", shape: "circle" });
  await run("rundown.skip", { itemId: "B", skip: true });
  await run("edit.undo");
  assert.equal(key(state, "wipe").shape, "circle", "the skip was undone, not this");
  assert.equal(undo()?.did, "transition");
  await run("edit.undo");
  assert.equal(key(state, "wipe").changed, false);
  await run("edit.redo");
  assert.equal(key(state, "wipe").shape, "circle");
  await run("rundown.restore");
  assert.equal(key(state, "wipe").changed, false, "the show as written has its keys as written");
  await run("edit.undo");
  await run("transition.set", { kind: "mix", durationFrames: 12 }, "producer");
  await kept.onCommitted("transition.set");

  const again = new ControlPlaneState();
  new StatePersistence(again, path).restore();
  again.loadPackage(indexPackage(at));
  assert.deepEqual([key(again, "wipe").shape, key(again, "mix").durationFrames], ["circle", 12]);
  again.loadPackage({ ...indexPackage(at), showId: "show-2" });
  assert.deepEqual([key(again, "wipe").shape, key(again, "mix").durationFrames], [undefined, 30], "another show's keys are its own");
});

test("a wipe goes by a picture of this Mac, which is in the show for as long as it does", async () => {
  const { state, run, sent, take } = board();
  assert.deepEqual(pictures(state), [{ id: "ramp", name: "ramp.png" }], "not the slate, not one that is missing, not a video");
  await run("transition.set", { kind: "wipe", picture: { file: "leaf-1.png", name: "Leaf" } });
  const id = key(state, "wipe").matteAssetId!;
  assert.deepEqual(pictures(state).at(-1), { id, name: "Leaf" });
  const told = sent();
  assert.deepEqual(told.map((d) => d.command), ["rundown.items"]);
  assert.deepEqual((told[0]!.payload.media as Array<{ id: string }>).map((m) => m.id), [id], "the render node gets it ready");
  assert.equal((await take({ transition: "wipe" })).matteAssetId, id);

  // A scene that shows it comes and goes; the wipe has it still.
  const { itemId } = (await run("rundown.add", { file: "leaf-1.png", name: "Leaf", beforeItemId: null })) as { itemId: string };
  await run("rundown.remove", { itemId });
  assert.equal(key(state, "wipe").matteAssetId, id);
  // And the other way round.
  const { itemId: shown } = (await run("rundown.add", { file: "leaf-1.png", name: "Leaf", beforeItemId: null })) as { itemId: string };
  await run("transition.set", { kind: "wipe", shape: "circle" });
  assert.deepEqual(pictures(state).map((p) => p.id), ["ramp", id], "a scene shows it");
  await run("rundown.remove", { itemId: shown });
  assert.deepEqual(pictures(state).map((p) => p.id), ["ramp"], "nothing does");
  assert.equal((await take({ transition: "wipe" })).shape, "circle");
});

test("a wipe whose picture the show is without goes by the shape under it", async () => {
  const lost = board(packageWith([{ ...WIPE, shape: "doors", matteAssetId: "gone" }]));
  assert.deepEqual(key(lost.state, "wipe"), { kind: "wipe", durationFrames: 40, direction: "left", softness: 0.2, shape: "doors", changed: false });
  assert.deepEqual(await lost.take({ transition: "wipe" }), { transition: "wipe", durationFrames: 40, direction: "left", softness: 0.2, shape: "doors" });
  assert.deepEqual(await lost.take({ preset: "W" }), { transition: "wipe", durationFrames: 40, direction: "left", softness: 0.2, shape: "doors" });
  // One the operator chose, in a show that was edited since.
  const { state, run, at } = board();
  await run("transition.set", { kind: "wipe", picture: { assetId: "ramp" } });
  const edited = indexPackage(at);
  state.loadPackage({ ...edited, pictures: ["slate"] });
  assert.equal(key(state, "wipe").matteAssetId, undefined);
});
