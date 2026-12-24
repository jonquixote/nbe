//! SPEC v0.4.46 row 44: a show opens with some of its files missing, and one
//! press puts a found file in the place of each.
//!
//! The render node's half is `crates/nbe-engine/tests/missing_files.rs`,
//! preflight's `crates/nbe-preflight/tests/integration.rs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { IDLE_PNG } from "./armed-png.js";
import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { mediaFolder } from "./media.js";
import { indexPackage, loadPackage } from "./package.js";
import { StatePersistence, journalOf } from "./persistence.js";
import { PROTOCOL_VERSION, type MediaReport } from "./protocol.js";
import { MockRenderBridge } from "./render-bridge.js";
import { ControlPlaneState } from "./state.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };
const code = (c: string, says?: RegExp) => (e: unknown) => (e as { code?: string }).code === c && (says?.test((e as Error).message) ?? true);

const el = (id: string, assetId: string, kind = "clip") => ({ id, kind, z: 0, assetId, transform: { x: 0, y: 0, w: 1, h: 1 } });

/**
 * A package on disk: OPEN shows a clip, MAP a picture beside a camera, LOOP a
 * loop, HOST nothing but a camera. None of its files are there but `have`.
 */
function packageWith(have: string[] = []): string {
  const at = mkdtempSync(join(tmpdir(), "nbe-missing-package-"));
  writeFileSync(join(at, "slate.png"), IDLE_PNG);
  mkdirSync(join(at, "clips"));
  for (const f of have) writeFileSync(join(at, f), "x");
  const scene = (id: string, ...elements: unknown[]) => ({ id, elements });
  const items = ["OPEN", "MAP", "LOOP", "KEYED", "HOST"].map((id) => ({ id: id.toLowerCase(), kind: "sceneRef", sceneRef: id }));
  writeFileSync(join(at, "manifest.json"), JSON.stringify({
    manifestVersion: "0.4",
    network: { id: "nbe", name: "NBE" },
    show: {
      id: "show-1",
      title: "T",
      fallbackAssetId: "slate",
      video: { width: 1920, height: 1080, frameRate: 30, colorSpace: "rec709" },
      audio: { sampleRate: 48000, loudnessTargetLufs: -16, truePeakDbtp: -1.5 },
    },
    assets: [
      { id: "slate", kind: "image", source: "slate.png" },
      { id: "open", kind: "video", source: "clips/open.mp4" },
      { id: "map", kind: "image", source: "map.png" },
      { id: "bg", kind: "video", source: "bg.mp4" },
      { id: "keyed", kind: "alphaVideo", source: "keyed.mov" },
      { id: "horn", kind: "audio", source: "horn.wav" },
    ],
    overlays: [{ id: "bug", elements: [el("logo", "bg", "videoLoop")] }],
    scenes: [
      scene("OPEN", el("clip", "open")),
      scene("MAP", { id: "cam", kind: "camera", z: 0, cameraId: "main" }, { ...el("map", "map"), z: 1, transform: { x: 0.5, y: 0, w: 0.5, h: 0.5 } }),
      scene("LOOP", el("loop", "bg", "videoLoop")),
      scene("KEYED", el("keyed", "keyed")),
      scene("HOST", { id: "cam", kind: "camera", z: 0, cameraId: "main" }),
    ],
    transitions: [{ id: "HIT", kind: "sting", stingAssetId: "open", cutPointFrame: 5 }],
    control: { bindings: [] },
    rundown: { id: "R", items },
  }));
  return at;
}

const FOUND = ["open-1.mp4", "map-1.png", "bg-1.mp4", "horn-1.wav", "horn-2.wav"];

function board(at = packageWith(), files = FOUND) {
  const root = mkdtempSync(join(tmpdir(), "nbe-missing-"));
  const folder = mediaFolder(root, "show-1");
  mkdirSync(folder, { recursive: true });
  for (const f of files) writeFileSync(join(folder, f), "x");
  const state = new ControlPlaneState();
  state.mediaRoot = root;
  state.loadPackage(indexPackage(at));
  state.preflightPassed = true;
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: noPersist };
  const run = async (command: string, payload: Record<string, unknown> = {}, role = "admin") =>
    (
      await dispatch(deps, buildRegistry(deps), {
        connectionId: "c1",
        role: role as never,
        envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
      })
    ).data as Record<string, unknown>;
  const find = (assetId: string, file: string, name = file) => run("asset.set", { files: [{ assetId, file, name }] });
  const sent = () => bridge.drain().map((d) => ({ command: d.command, payload: d.payload as Record<string, unknown> }));
  return { state, run, find, sent, folder, root, at };
}

const ready = (id: string, more: Partial<MediaReport> = {}): MediaReport => ({ id, state: "ready", transform: { x: 0, y: 0, w: 1, h: 1 }, durationFrames: 74, hasAudio: true, ...more });
type View = {
  warnings: string[];
  missing: Array<{ id: string; kind: string; source: string; found: string | null; state: string; reason: string | null }>;
  rundown: { changed: boolean; undo: unknown; items: Array<{ id: string; media: { name: string; state: string } | null }> };
  scenes: Array<{ id: string; elements: Array<{ id: string; box: unknown }> }>;
};
const view = (s: ControlPlaneState) => s.showStateView() as unknown as View;
const media = (s: ControlPlaneState, id: string) => view(s).rundown.items.find((i) => i.id === id)!.media;

test("a show without some of its files says which, and airs all that has something to show", async () => {
  const { state, run, sent } = board();
  assert.deepEqual(view(state).missing.map((m) => [m.id, m.kind, m.source, m.state, m.found]), [
    ["open", "video", "clips/open.mp4", "missing", null],
    ["map", "image", "map.png", "missing", null],
    ["bg", "video", "bg.mp4", "missing", null],
    ["keyed", "alphaVideo", "keyed.mov", "missing", null],
    ["horn", "audio", "horn.wav", "missing", null],
  ]);
  assert.deepEqual(state.changesForLoad(), { missingAssets: ["open", "map", "bg", "keyed", "horn"] }, "the render node is told with the load");
  assert.deepEqual(state.resyncSnapshot(0).missingAssets, ["open", "map", "bg", "keyed", "horn"], "and again when it comes back");
  assert.equal(view(state).rundown.changed, false, "the show is as it was written");
  assert.deepEqual(media(state, "open"), { id: "open", name: "open.mp4", file: "clips/open.mp4", state: "missing", reason: null });
  assert.equal(media(state, "map"), null, "the camera is there to show");
  assert.equal(media(state, "host"), null);

  await assert.rejects(run("view.cut", { itemRef: "open" }), code("E_ASSET_MISSING", /open\.mp4 is missing/));
  await run("preview.set", { itemRef: "open" });
  await assert.rejects(run("view.take"), code("E_ASSET_MISSING"));
  await assert.rejects(run("view.tbar", { position: 0.1 }), code("E_ASSET_MISSING"));
  await run("view.cut", { itemRef: "map" });
  assert.equal(state.viewItem, "map");
  assert.equal(state.itemAfter("map"), "host", "what plays by itself passes over what has nothing to show");
  await assert.rejects(run("soundboard.play", { assetId: "horn" }), code("E_ASSET_MISSING", /horn\.wav is missing/));
  sent();
  await run("preview.set", { itemRef: "host" });
  await run("view.take", { preset: "HIT" });
  assert.equal(sent().at(-1)!.payload.transition, "cut", "a sting without its clip is the cut under it");
});

test("a found file has the missing one's place, in every scene that shows it", async () => {
  const { state, find, run, sent, folder } = board();
  await find("map", "map-1.png", "Map.PNG");
  assert.deepEqual(sent(), [{
    command: "rundown.items",
    payload: {
      added: [],
      graphics: [],
      media: [{ id: "map", file: join(folder, "map-1.png"), kind: "image" }],
      scenes: [{ id: "MAP", elements: [
        { id: "cam", kind: "camera", z: 0, cameraId: "main" },
        { id: "map", kind: "clip", z: 1, assetId: "map", transform: { x: 0.5, y: 0, w: 0.5, h: 0.5 } },
      ] }],
    },
  }]);
  assert.deepEqual(state.addedMedia().map((m) => m.id), ["map"]);
  const map = () => view(state).missing.find((m) => m.id === "map")!;
  assert.deepEqual([map().state, map().found], ["loading", "Map.PNG"]);
  assert.equal(view(state).rundown.changed, false, "a found file is not a change of the show");
  assert.equal(view(state).scenes.length, 5, "it is no scene of its own");

  // A picture of another shape is whole in the middle of the same box.
  state.noteMedia([ready("map", { transform: { x: 0.25, y: 0, w: 0.5, h: 1 }, durationFrames: undefined, hasAudio: false })]);
  assert.equal(map().state, "ready");
  assert.deepEqual(view(state).scenes.find((s) => s.id === "MAP")!.elements.find((e) => e.id === "map")!.box, { x: 0.625, y: 0, w: 0.25, h: 0.5 });

  // A clip that was all its scene showed: on air when it is ready.
  await find("open", "open-1.mp4");
  await assert.rejects(run("view.cut", { itemRef: "open" }), code("E_FORBIDDEN_STATE", /still getting ready/));
  state.noteMedia([ready("map"), ready("open")]);
  assert.equal(media(state, "open"), null, "nothing to wait for");
  await run("view.cut", { itemRef: "open" });
  assert.equal(state.itemAfter("map"), "host");
  await find("horn", "horn-1.wav");
  state.noteMedia([ready("map"), ready("open"), ready("horn", { transform: undefined, durationFrames: undefined })]);
  await run("soundboard.play", { assetId: "horn" });
  sent();
  await run("preview.set", { itemRef: "host" });
  await run("view.take", { preset: "HIT" });
  assert.equal(sent().at(-1)!.payload.transition, "sting", "and the sting has its clip");
});

test("several are found by one press, and one undo takes them back", async () => {
  const { state, run, sent } = board();
  await run("asset.set", { files: [
    { assetId: "open", file: "open-1.mp4", name: "open.mp4" },
    { assetId: "bg", file: "map-1.png", name: "a picture for a loop" },
    { assetId: "horn", file: "horn-1.wav", name: "horn.wav" },
  ] });
  assert.deepEqual(state.addedMedia().map((m) => [m.id, m.kind]), [["open", "video"], ["bg", "image"], ["horn", "audio"]]);
  assert.deepEqual(state.changedScenes().map((s) => s.id), ["OPEN", "LOOP"]);
  assert.deepEqual(view(state).rundown.undo, { did: "find", itemId: null, elementId: null, sceneId: null });
  // Another file for one of them, and back.
  state.noteMedia([ready("open"), ready("bg"), ready("horn")]);
  await run("asset.set", { files: [{ assetId: "bg", file: "bg-1.mp4", name: "bg.mp4" }] });
  assert.deepEqual(state.addedMedia().map((m) => [m.id, m.kind]), [["open", "video"], ["horn", "audio"], ["bg", "video"]]);
  await run("edit.undo");
  assert.equal(state.addedMedia().find((m) => m.id === "bg")!.kind, "image");
  sent();
  await run("edit.undo");
  assert.deepEqual(state.addedMedia(), []);
  assert.deepEqual(sent().at(-1)!.payload, { added: [], graphics: [], media: [], scenes: [] }, "the scenes are as they were written");
  assert.ok(view(state).missing.every((m) => m.state === "missing"));
  await run("edit.redo");
  assert.equal(state.addedMedia().length, 3);
  // The show as written again is still a show with its files found.
  await run("rundown.skip", { itemId: "host", skip: true });
  await run("rundown.restore");
  assert.equal(state.addedMedia().length, 3);
  assert.equal(view(state).rundown.changed, false);
});

test("a picture with a sting's name is no sting", async () => {
  const { state, find, run, sent } = board();
  await find("open", "map-1.png");
  state.noteMedia([ready("open", { durationFrames: undefined, hasAudio: false })]);
  sent();
  await run("preview.set", { itemRef: "host" });
  await run("view.take", { preset: "HIT" });
  assert.equal(sent().at(-1)!.payload.transition, "cut");
});

test("what the viewers see is not changed under them", async () => {
  const { state, find, run } = board();
  await find("open", "open-1.mp4");
  state.noteMedia([ready("open")]);
  await run("preview.set", { itemRef: "open" });
  await find("open", "bg-1.mp4", "another");
  state.noteMedia([ready("open")]);
  await run("view.take");
  await assert.rejects(find("open", "open-1.mp4"), code("E_FORBIDDEN_STATE", /another is on air/));
  await assert.rejects(run("edit.undo"), code("E_FORBIDDEN_STATE"));
  await run("rundown.skip", { itemId: "host", skip: true });
  // It failed (the engine came back and the file had gone): any other will do.
  state.noteMedia([{ id: "open", state: "failed", hasAudio: false, reason: "This video cannot be played." }]);
  await find("open", "open-1.mp4");
  assert.equal(state.addedMedia()[0]!.file.endsWith("open-1.mp4"), true);
});

test("only a file that is missing can be found, by one of its kind", async () => {
  const { state, find, run, sent } = board();
  await assert.rejects(find("slate", "map-1.png"), code("E_NOT_FOUND"), "the show has it");
  await assert.rejects(find("nope", "map-1.png"), code("E_NOT_FOUND"));
  await assert.rejects(find("map", "none.png"), code("E_NOT_FOUND"), "not in the folder");
  await assert.rejects(find("map", "../map-1.png"), code("E_BAD_PAYLOAD"));
  await assert.rejects(find("horn", "open-1.mp4"), code("E_BAD_PAYLOAD", /choose a sound/));
  await assert.rejects(find("map", "horn-1.wav"), code("E_BAD_PAYLOAD", /choose a video or a picture/));
  await assert.rejects(find("keyed", "open-1.mp4"), code("E_FORBIDDEN_STATE", /keyed\.mov is a see-through video/));
  await assert.rejects(run("asset.set", { files: [
    { assetId: "open", file: "open-1.mp4", name: "x" },
    { assetId: "map", file: "none.png", name: "y" },
  ] }), code("E_NOT_FOUND"), "all of them or none");
  await assert.rejects(run("asset.set", { files: [{ assetId: "open", file: "open-1.mp4", name: "x" }] }, "monitor"), code("E_AUTH"));
  assert.deepEqual([state.addedMedia(), sent()], [[], []]);
});

test("a producer finds what is next, and what is on air is the operator's", async () => {
  const { state, find, run } = board();
  const by = (role: string) => (command: string, payload: Record<string, unknown> = {}) => run(command, payload, role);
  const producer = by("producer");
  const found = (assetId: string, file: string) => producer("asset.set", { files: [{ assetId, file, name: file }] });
  await found("open", "open-1.mp4");
  await producer("edit.undo");
  await producer("edit.redo");
  await run("show.start", { allowWarnings: true });
  await run("view.cut", { itemRef: "map" });
  await assert.rejects(found("map", "map-1.png"), code("E_AUTH"), "the viewers would see it come");
  await find("map", "map-1.png");
  await assert.rejects(producer("edit.undo"), code("E_AUTH"), "nor go");
  await run("edit.undo");
  await assert.rejects(producer("edit.redo"), code("E_AUTH"));
  // A sound may be playing, with nothing on the air that shows it.
  await found("horn", "horn-1.wav");
  await assert.rejects(producer("edit.undo"), code("E_AUTH"));
  await assert.rejects(found("horn", "horn-2.wav"), code("E_AUTH"));
  // Over the scene as in it.
  await run("overlay.show", { overlayId: "bug" });
  await assert.rejects(found("bg", "bg-1.mp4"), code("E_AUTH"));
  await find("bg", "bg-1.mp4", "Logo");
  state.noteMedia([ready("open"), ready("bg")]);
  await assert.rejects(find("bg", "map-1.png"), code("E_FORBIDDEN_STATE", /Logo is on air/));
  await run("overlay.hide", { overlayId: "bug" });
  await find("bg", "map-1.png");
});

test("what preflight said another time opens nothing, and a file that comes or goes is said", async (t) => {
  const at = packageWith();
  const report = join(at, "preflight_report.json");
  const says = (body: Record<string, unknown>) => JSON.stringify({ manifestValid: true, airReady: false, errors: ["x"], warnings: [], canOpen: true, missing: [], ...body });
  const bin = join(mkdtempSync(join(tmpdir(), "nbe-missing-bin-")), "preflight");
  const now = (script: string) => writeFileSync(bin, `#!/bin/sh\n${script}\nexit 2\n`, { mode: 0o755 });
  const was = process.env.NBE_PREFLIGHT_BIN;
  process.env.NBE_PREFLIGHT_BIN = bin;
  t.after(() => {
    if (was === undefined) delete process.env.NBE_PREFLIGHT_BIN;
    else process.env.NBE_PREFLIGHT_BIN = was;
  });
  // One that could write no report, over one that says the show opens.
  now("true");
  writeFileSync(report, says({}));
  await assert.rejects(loadPackage(at), code("E_PREFLIGHT_FAILED"));
  // One where the old report cannot be taken away.
  mkdirSync(report);
  writeFileSync(join(report, "in the way"), "x");
  await assert.rejects(loadPackage(at), code("E_PREFLIGHT_FAILED"));
  rmSync(report, { recursive: true });

  const all = [["open", "clips/open.mp4"], ["map", "map.png"], ["bg", "bg.mp4"], ["keyed", "keyed.mov"], ["horn", "horn.wav"]].map(([id, source]) => ({ id, kind: "video", source }));
  now(`cat > ${report} <<'EOF'\n${says({ missing: all })}\nEOF`);
  assert.deepEqual([(await loadPackage(at)).passed, (await loadPackage(at)).warnings], [true, []], "each is one that the show is known to be without");
  // It came while the show was opening: nobody has looked at it.
  writeFileSync(join(at, "map.png"), "x");
  const opened = await loadPackage(at);
  assert.deepEqual([opened.passed, opened.warnings], [false, ["map.png was not there when it was looked for: open the show again"]]);
  // It went after the show was opened with it.
  const { state, run } = board(at);
  assert.deepEqual((await run("show.preflight")).airReady, false);
  assert.ok(state.startWarnings().includes("map.png was not there when it was looked for: open the show again"));
});

test("it starts when the operator says so, and like any other once all is found", async () => {
  const { state, find, run } = board(packageWith(["clips/open.mp4", "bg.mp4", "keyed.mov", "horn.wav"]));
  state.requireSound("horn");
  assert.deepEqual(view(state).warnings, ["map.png is missing"]);
  assert.equal(state.airReady(), false);
  await assert.rejects(run("show.start"), code("E_FORBIDDEN_STATE", /^map\.png is missing/));
  await find("map", "map-1.png", "Map");
  assert.deepEqual(state.startWarnings(), ["Map is still getting ready"]);
  state.noteMedia([{ id: "map", state: "failed", hasAudio: false, reason: "x" }]);
  assert.deepEqual(state.startWarnings(), ["Map cannot be shown"]);
  state.noteMedia([ready("map")]);
  assert.deepEqual([state.startWarnings(), state.airReady()], [[], true]);
  assert.equal(state.statusSnapshot().preflightPassed, true);
  await run("show.start");
  const without = board();
  await without.run("show.start", { allowWarnings: true });
  assert.equal(without.state.showState, "RUNNING");
});

test("what was found is there the next time, until the file is back where the show has it", async () => {
  const { state, find, root, at, folder } = board();
  const path = join(mkdtempSync(join(tmpdir(), "nbe-missing-journal-")), "state.json");
  const kept = new StatePersistence(state, path);
  await find("open", "open-1.mp4", "Opening");
  await find("map", "map-1.png");
  await kept.onCommitted("asset.set");
  const again = () => {
    const s = new ControlPlaneState();
    new StatePersistence(s, path).restore();
    s.mediaRoot = root;
    s.loadPackage(indexPackage(at));
    return s;
  };
  assert.deepEqual(again().addedMedia().map((m) => m.id), ["open", "map"]);
  assert.equal(view(again()).missing[0]!.found, "Opening");
  renameSync(join(folder, "open-1.mp4"), join(at, "clips", "open.mp4"));
  const back = again();
  assert.deepEqual(back.addedMedia().map((m) => m.id), ["map"]);
  assert.deepEqual(back.missingFiles().map((m) => m.id), ["map", "bg", "keyed", "horn"]);
});

test("a control plane that comes back to a running show takes it as the engine has it", async () => {
  const { state, find, root, at } = board();
  await find("open", "open-1.mp4", "Opening");
  const path = join(mkdtempSync(join(tmpdir(), "nbe-missing-journal-")), "state.json");
  await new StatePersistence(state, path).onCommitted("asset.set");
  // The file is back since: the engine still plays without it.
  writeFileSync(join(at, "map.png"), "x");
  const adopted = new ControlPlaneState();
  new StatePersistence(adopted, path).restore();
  adopted.mediaRoot = root;
  const hello = {
    v: PROTOCOL_VERSION, kind: "engineHello", engineInstanceId: "engine-1", startedAtMs: Date.now() - 60_000,
    showRunning: true, masterFrame: 400, lastAppliedStateVersion: 44, package: { path: at, loadStateVersion: 5 },
    viewItem: null, viewItemStartFrame: null, previewItem: null, visibleOverlays: [], fallbackActive: false,
    recording: false, streamTransportState: "none",
  };
  adopted.adopt(indexPackage(at), hello as never, journalOf(state), Date.now());
  assert.deepEqual(adopted.missingFiles().map((m) => [m.id, m.found]), [["open", "Opening"], ["map", null], ["bg", null], ["keyed", null], ["horn", null]]);
  assert.deepEqual(adopted.resyncSnapshot(0).missingAssets, ["open", "map", "bg", "keyed", "horn"]);
  assert.deepEqual(adopted.addedMedia().map((m) => m.id), ["open"]);
});

test("the load itself opens it, and tells the render node", async (t) => {
  const { state, run, sent, at } = board();
  state.unloadPackage();
  let data: Record<string, unknown>;
  try {
    data = await run("show.load", { packagePath: at });
  } catch (e) {
    if (code("E_ENGINE")(e)) return t.skip("nbe-preflight binary not available");
    throw e;
  }
  assert.equal(data.airReady, false);
  assert.deepEqual((data.warnings as string[]).slice(0, 2), ["open.mp4 is missing", "map.png is missing"]);
  assert.deepEqual(sent().find((d) => d.command === "show.load")!.payload.missingAssets, ["open", "map", "bg", "keyed", "horn"]);
  assert.deepEqual((await run("show.preflight")).airReady, false);
  // Anything else wrong with it still keeps it shut.
  const bad = packageWith();
  writeFileSync(join(bad, "slate.png"), "");
  renameSync(join(bad, "slate.png"), join(bad, "gone.png"));
  await assert.rejects(run("show.load", { packagePath: bad, mode: "reload" }), code("E_PREFLIGHT_FAILED"), "the slate is what the viewers see when all else fails");
});
