//! SPEC v0.4.46 row 36: a clip or a picture put into the running show.
//!
//! The board puts the file in the show's media folder; `rundown.add` names it
//! there. It is a scene of its own from that moment, and can go on air once the
//! render node says it is ready. The render node's half is
//! `crates/nbe-engine/tests/dropped_media.rs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { lstatSync, mkdirSync, mkdtempSync, readdirSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { WebSocket } from "ws";

import { IDLE_PNG } from "./armed-png.js";
import { AuditLog } from "./audit.js";
import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { mediaFolder, openFolder } from "./media.js";
import { StatePersistence } from "./persistence.js";
import type { MediaReport } from "./protocol.js";
import { MockRenderBridge } from "./render-bridge.js";
import { PICTURES_MAX, RundownPlanSchema, VIDEOS_MAX } from "./rundown.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState, type PackageInfo, type PackageItem } from "./state.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };
const code = (c: string, says = /./) => (e: unknown) => (e as { code?: string }).code === c && says.test((e as Error).message);

function show(more: Partial<PackageInfo> = {}): PackageInfo {
  const items: PackageItem[] = [
    { id: "A", kind: "sceneRef", sceneRef: "OPEN", durationFrames: 150, autoFollow: true },
    { id: "B", kind: "sceneRef", sceneRef: "HOST" },
  ];
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: undefined,
    items: new Map(items.map((i) => [i.id, i])),
    sequences: new Set(["R"]),
    scenes: new Map(["OPEN", "HOST"].map((id) => [id, { elements: [] }])),
    elements: new Map(),
    overlays: new Set(),
    templates: new Set(["NAME"]),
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
    ...more,
  } as unknown as PackageInfo;
}

/** A loaded show with files in its media folder. */
function board(files: string[] = ["storm-1.mp4", "map-1.png"], pkg = show()) {
  const root = mkdtempSync(join(tmpdir(), "nbe-media-"));
  const folder = mediaFolder(root, "show-1");
  mkdirSync(folder, { recursive: true });
  for (const f of files) writeFileSync(join(folder, f), "x");
  const state = new ControlPlaneState();
  state.mediaRoot = root;
  state.loadPackage(pkg);
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: noPersist };
  const run = async (command: string, payload: Record<string, unknown> = {}, role = "operator") =>
    (
      await dispatch(deps, buildRegistry(deps), {
        connectionId: "c1",
        role: role as never,
        envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
      })
    ).data as { itemId: string };
  const drop = (file: string, name: string, beforeItemId: string | null = null) => run("rundown.add", { file, name, beforeItemId });
  const sent = () => bridge.drain().map((d) => ({ command: d.command, payload: d.payload }));
  return { state, run, drop, sent, folder, root };
}

const ready = (id: string, more: Partial<MediaReport> = {}): MediaReport => ({
  id,
  state: "ready",
  transform: { x: 0.34, y: 0, w: 0.32, h: 1 },
  durationFrames: 74,
  hasAudio: true,
  ...more,
});
type Item = { id: string; clip: boolean; added: boolean; durationFrames: number | null; sceneRef: string; media: unknown };
const view = (s: ControlPlaneState) =>
  s.showStateView() as { mediaFolder: string | null; rundown: { items: Item[]; undo: unknown }; scenes: Array<{ id: string; name: string | null; elements: Array<{ id: string; box: unknown; boxFixed: boolean }> }> };
const item = (s: ControlPlaneState, id: string) => view(s).rundown.items.find((i) => i.id === id)!;

test("a clip dropped is a scene of its own at once, and the render node gets the file", async () => {
  const { state, drop, sent, folder } = board();
  assert.equal(view(state).mediaFolder, folder);
  assert.equal(item(state, "A").media, null, "the package's own");
  const { itemId } = await drop("storm-1.mp4", "Storm clip (1).MP4", "B");
  assert.equal(itemId, "media-storm-clip-1-mp4-2");
  const id = "media-storm-clip-1-mp4";
  assert.deepEqual([...state.pkg!.items.keys()], ["A", itemId, "B"]);
  assert.deepEqual(sent(), [
    {
      command: "rundown.items",
      payload: { added: [{ id: itemId, of: null, sceneRef: id }], graphics: [], media: [{ id, file: join(folder, "storm-1.mp4"), kind: "video" }], scenes: [] },
    },
  ]);
  assert.deepEqual(item(state, itemId).media, { id, name: "Storm clip (1).MP4", file: "storm-1.mp4", state: "loading", reason: null });
  assert.equal(item(state, itemId).clip, true, "the Preview can play it");
  assert.equal(view(state).scenes.at(-1)!.name, "Storm clip (1).MP4");

  // The render node has it: its length and its place in the picture are known.
  assert.equal(state.noteMedia([ready(id)]), true);
  assert.equal(state.noteMedia([ready(id)]), false, "nothing new");
  assert.equal(item(state, itemId).durationFrames, 74);
  assert.deepEqual(view(state).scenes.at(-1)!.elements.map((e) => [e.id, e.box, e.boxFixed]), [[id, { x: 0.34, y: 0, w: 0.32, h: 1 }, false]]);

  // A picture has no length and nothing to play.
  const map = await drop("map-1.png", "Map");
  state.noteMedia([ready(id), ready("media-map", { durationFrames: undefined, hasAudio: false })]);
  assert.deepEqual([item(state, map.itemId).clip, item(state, map.itemId).durationFrames], [false, null]);
  assert.deepEqual((sent().at(-1)!.payload as { media: Array<{ kind: string }> }).media.map((m) => m.kind), ["video", "image"]);
});

test("it can wait in the Preview, and goes on air only once it is ready", async () => {
  const { state, run, drop, sent } = board();
  const { itemId } = await drop("storm-1.mp4", "Storm");
  await assert.rejects(run("view.cut", { itemRef: itemId }), code("E_FORBIDDEN_STATE"));
  assert.equal(state.itemStateOf(itemId), "READY", "a cut that is refused has not armed it");
  await run("preview.set", { itemRef: itemId });
  sent();
  for (const [command, payload] of [["view.take", {}], ["view.cut", { itemRef: itemId }], ["view.tbar", { position: 0.1 }]] as const) {
    await assert.rejects(run(command, payload), /Storm is still getting ready/, command);
  }
  assert.deepEqual([state.viewItem, state.previewItem, state.tbar, sent()], [null, itemId, null, []], "nothing moved");
  state.noteMedia([{ id: "media-storm", state: "failed", hasAudio: false, reason: "This video cannot be played." }]);
  await assert.rejects(run("view.take"), (e) => code("E_ASSET_MISSING")(e) && /Storm cannot be shown. This video cannot be played./.test((e as Error).message));
  state.noteMedia([ready("media-storm")]);
  await run("view.take");
  assert.equal(state.itemStateOf(itemId), "PLAYING", "a clip ends by itself");
  assert.equal((sent()[0]!.payload as { itemDurationFrames: number }).itemDurationFrames, 74);
  // On air and the render node starts again: a cut to it says it is there.
  state.noteMedia([{ id: "media-storm", state: "loading", hasAudio: false }]);
  assert.deepEqual(await run("view.cut", { itemRef: itemId }), { item: itemId, state: "PLAYING" });
  assert.equal(item(state, itemId).durationFrames, 74, "and it ends where it did");
});

test("the show does not go on by itself to a file that is not ready", async () => {
  const { state, drop } = board();
  const { itemId } = await drop("storm-1.mp4", "Storm", "B");
  assert.equal(state.itemAfter("A"), "B");
  state.noteMedia([ready("media-storm")]);
  assert.equal(state.itemAfter("A"), itemId);
  state.noteMedia([{ id: "media-storm", state: "failed", hasAudio: false, reason: "x" }]);
  assert.equal(state.itemAfter("A"), "B");
});

test("the same file twice is one scene; it leaves the show with the last item that plays it, and undo brings it back", async () => {
  const { state, run, drop, sent } = board();
  const first = await drop("storm-1.mp4", "Storm");
  const second = await drop("storm-1.mp4", "Storm again");
  const copy = await run("rundown.add", { itemId: first.itemId, beforeItemId: "A" });
  assert.deepEqual([first, second, copy].map((r) => r.itemId), ["media-storm-2", "media-storm-3", "media-storm-4"]);
  assert.equal(state.addedMedia().length, 1);
  await run("rundown.remove", { itemId: first.itemId });
  await run("rundown.remove", { itemId: second.itemId });
  assert.equal(state.addedMedia().length, 1, "one still plays it");
  sent();
  await run("rundown.remove", { itemId: copy.itemId });
  assert.deepEqual(sent(), [{ command: "rundown.items", payload: { added: [], graphics: [], media: [], scenes: [] } }]);
  assert.equal(state.pkg!.scenes.has("media-storm"), false);
  assert.equal(state.pkg!.elements.has("media-storm") || state.pkg!.assets.has("media-storm"), false);
  await run("edit.undo");
  assert.deepEqual(state.addedMedia().map((m) => m.id), ["media-storm"]);
  assert.equal(state.pkg!.scenes.has("media-storm"), true);
  // One drop is one step back.
  const fresh = board();
  await fresh.drop("map-1.png", "Map");
  await fresh.run("edit.undo");
  assert.deepEqual([fresh.state.addedItems(), fresh.state.addedMedia()], [[], []]);
});

test("a name takes no id the package has, and any name makes one", async () => {
  const files = ["a.mp4", "b.mov", "c.png", "d.m4v", "e.mp4"];
  const pkg = show({
    scenes: new Map([["media-storm", { elements: [] }], ["OPEN", { elements: [] }], ["HOST", { elements: [] }]]),
    elements: new Map([["media-storm-2", { id: "media-storm-2", kind: "clip" }]]),
    assets: new Map([["media-storm-3", "x.mp4"]]),
  });
  const { state, drop } = board(files, pkg);
  for (const [i, name] of ["Storm", "Café über", "日本", "x".repeat(200), "Storm"].entries()) await drop(files[i]!, name);
  assert.deepEqual(state.addedMedia().map((m) => m.id), ["media-storm-4", "media-cafe-uber", "media-image", `media-${"x".repeat(80)}`, "media-storm-5"]);
  assert.ok([...state.pkg!.items.keys()].every((id) => id.length <= 128));
  assert.deepEqual(state.pkg!.scenes.get("media-storm"), { elements: [] }, "the package's own is as it was");
});

test("only a file in the show's own folder can be named", async () => {
  const { state, run, drop, folder, root, sent } = board();
  writeFileSync(join(root, "outside.mp4"), "x");
  symlinkSync(join(root, "outside.mp4"), join(folder, "link.mp4"));
  mkdirSync(join(folder, "dir.mp4"));
  for (const file of ["../outside.mp4", "/etc/hosts", "a/b.mp4", ".mp4", "..mp4", "notes.txt", "storm-1.mp4\n", "-x.mp4", ""]) {
    await assert.rejects(drop(file, "x"), code("E_BAD_PAYLOAD"), file);
  }
  for (const file of ["link.mp4", "dir.mp4", "none.mp4"]) await assert.rejects(drop(file, "x"), code("E_NOT_FOUND"), file);
  for (const payload of [{ file: "storm-1.mp4" }, { file: "storm-1.mp4", name: "x", itemId: "A" }, { itemId: "A", name: "x" }, { file: "storm-1.mp4", name: " " }]) {
    await assert.rejects(run("rundown.add", { beforeItemId: null, ...payload }), code("E_BAD_PAYLOAD"));
  }
  assert.deepEqual([state.addedMedia(), sent()], [[], []]);
  state.mediaRoot = null;
  await assert.rejects(drop("storm-1.mp4", "x"), code("E_FORBIDDEN_STATE"));
  // The folder is there once the show is loaded.
  const fresh = new ControlPlaneState();
  fresh.mediaRoot = join(root, "not", "yet");
  fresh.loadPackage(show());
  assert.equal(lstatSync(mediaFolder(fresh.mediaRoot, "show-1")).isDirectory(), true);
  // A show's id is any text, and its folder is always one folder of the root's.
  for (const id of ["..", "a/b", "../../x", "."]) {
    const at = mediaFolder("/media", id);
    assert.equal(join(at, ".."), "/media", id);
    assert.notEqual(at, "/media", id);
  }
});

test("a show takes so many files and no more", async () => {
  const { state, run, drop } = board(["storm-1.mp4", "rain-1.mp4", "map-1.png"]);
  const has = (kind: "video" | "image", length: number) => Array.from({ length }, (_, n) => ({ id: `media-${kind}-${n}`, file: `${n}.${kind === "image" ? "png" : "mp4"}`, name: `${n}`, kind }));
  state.setRundownPlan({ ...state.rundownPlan()!, media: [...has("video", VIDEOS_MAX - 1), ...has("image", PICTURES_MAX)] });
  await drop("storm-1.mp4", "Storm");
  await assert.rejects(drop("rain-1.mp4", "Rain"), code("E_FORBIDDEN_STATE", /40 videos/));
  await assert.rejects(drop("map-1.png", "Map"), code("E_FORBIDDEN_STATE", /150 pictures/), "a slideshow of them takes no video's place");
  await run("rundown.add", { file: "storm-1.mp4", name: "Storm", beforeItemId: null });
  assert.equal(state.addedMedia().length, VIDEOS_MAX + PICTURES_MAX, "one it has is no other");
});

test("the load itself tells the render node of them", async (t) => {
  const { state, run, drop, sent, folder } = board();
  await drop("storm-1.mp4", "Storm");
  const plan = state.rundownPlan()!;
  const packagePath = mkdtempSync(join(tmpdir(), "nbe-media-package-"));
  writeFileSync(join(packagePath, "slate.png"), IDLE_PNG);
  writeFileSync(join(packagePath, "manifest.json"), JSON.stringify({
    manifestVersion: "0.4",
    network: { id: "nbe", name: "NBE" },
    show: {
      id: "show-1",
      title: "T",
      fallbackAssetId: "slate",
      video: { width: 1920, height: 1080, frameRate: 30, colorSpace: "rec709" },
      audio: { sampleRate: 48000, loudnessTargetLufs: -16, truePeakDbtp: -1.5 },
    },
    assets: [{ id: "slate", kind: "image", source: "slate.png" }],
    scenes: [{ id: "OPEN", elements: [] }, { id: "HOST", elements: [] }],
    control: { bindings: [] },
    rundown: { id: "R", items: [{ id: "A", kind: "sceneRef", sceneRef: "OPEN" }, { id: "B", kind: "sceneRef", sceneRef: "HOST" }] },
  }));
  state.unloadPackage();
  state.rundownPlans.set("show-1", plan);
  sent();
  try {
    await run("show.load", { packagePath }, "admin");
  } catch (e) {
    if (code("E_ENGINE")(e)) return t.skip("nbe-preflight binary not available");
    throw e;
  }
  const load = sent().find((d) => d.command === "show.load")!.payload as Record<string, unknown>;
  assert.deepEqual(load.addedMedia, [{ id: "media-storm", file: join(folder, "storm-1.mp4"), kind: "video" }]);
  assert.deepEqual(load.addedItems, [{ id: "media-storm-2", of: null, sceneRef: "media-storm" }]);
});

test("a copy no scene plays goes after a week, and nothing else does", () => {
  const { folder } = board(["used.mp4", "unused.mp4", "unused.png", ".half-made.mp4", "notes.txt"]);
  mkdirSync(join(folder, "folder.mp4"));
  const day = 24 * 3600 * 1000;
  openFolder(folder, new Set(["used.mp4"]), Date.now() + 6 * day);
  assert.equal(readdirSync(folder).length, 6, "not before");
  openFolder(folder, new Set(["used.mp4"]), Date.now() + 8 * day);
  assert.deepEqual(readdirSync(folder).sort(), ["folder.mp4", "notes.txt", "used.mp4"]);
});

test("a show keeps its files from run to run, and a package that has taken a name since wins", async () => {
  const { state, drop, root, folder } = board();
  const path = join(mkdtempSync(join(tmpdir(), "nbe-media-journal-")), "state.json");
  const kept = new StatePersistence(state, path);
  await drop("storm-1.mp4", "Storm");
  state.noteMedia([ready("media-storm")]);
  await kept.onCommitted("rundown.add");
  const again = new ControlPlaneState();
  new StatePersistence(again, path).restore();
  again.mediaRoot = root;
  again.loadPackage(show());
  assert.deepEqual(again.addedMedia(), [{ id: "media-storm", file: join(folder, "storm-1.mp4"), kind: "video" }]);
  assert.equal((item(again, "media-storm-2").media as { state: string }).state, "loading", "what the last render node said is not kept");
  assert.deepEqual(again.resyncSnapshot(0).addedMedia, again.addedMedia());
  // Loaded once more: laid over the package as it is, not over itself.
  again.loadPackage(show());
  assert.equal(again.pkg!.scenes.size, 3);
  again.loadPackage(show({ scenes: new Map([["media-storm", { elements: [] }], ["OPEN", { elements: [] }], ["HOST", { elements: [] }]]) }));
  assert.deepEqual(again.addedMedia(), []);
  // A plan kept by an earlier build has no files, and a doctored one does not read.
  const old = { order: ["A"], skipped: [], added: [] };
  assert.deepEqual(RundownPlanSchema.parse(old).media, []);
  assert.equal(RundownPlanSchema.safeParse({ ...old, media: [{ id: "x", file: "../x.mp4", name: "x", kind: "video" }] }).success, false);
});

test("the render node's report reaches the boards, and no one else's does", { timeout: 20_000 }, async (t) => {
  const { state, drop, root } = board();
  await drop("storm-1.mp4", "Storm");
  const ADMIN = "a".repeat(32);
  const RENDER = "r".repeat(32);
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render" } },
    audit: new AuditLog(join(mkdtempSync(join(tmpdir(), "nbe-media-audit-")), "audit.jsonl")),
    state,
    persistence: noPersist,
    mediaDir: root,
    warn: () => {},
  });
  t.after(() => server.close());
  const connect = async (role: string, token: string) => {
    const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${token}`, "x-nbe-role": role } });
    await new Promise((ok, no) => ws.once("open", ok).once("error", no));
    t.after(() => ws.terminate());
    return ws;
  };
  const report = JSON.stringify({ v: "0.3", kind: "media", media: [ready("media-storm")] });
  const op = await connect("admin", ADMIN);
  op.send(report);
  await new Promise((r) => setTimeout(r, 200));
  assert.equal((item(state, "media-storm-2").media as { state: string }).state, "loading");
  const before = state.stateVersion;
  const engine = await connect("render", RENDER);
  const changes: string[][] = [];
  op.on("message", (m: Buffer) => {
    const f = JSON.parse(m.toString("utf8")) as { kind?: string; changed?: string[] };
    if (f.kind === "stateChange") changes.push(f.changed!);
  });
  engine.send(report);
  for (let i = 0; i < 100 && (item(state, "media-storm-2").media as { state: string }).state !== "ready"; i++) await new Promise((r) => setTimeout(r, 20));
  assert.equal((item(state, "media-storm-2").media as { state: string }).state, "ready");
  assert.equal(state.stateVersion, before + 1, "the boards read the show again");
  engine.send(report);
  await new Promise((r) => setTimeout(r, 200));
  assert.equal(state.stateVersion, before + 1, "the same again is no news");
  assert.deepEqual(changes, [["rundown"]]);
});
