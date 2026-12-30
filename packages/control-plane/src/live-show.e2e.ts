//! The operator's show package, run end to end (2026-12-18): shows/live_show
//! loaded into the real control plane and the real `nbe-engine`, with the
//! engine's synthetic camera standing in for the Mac's (NBE_CAMERAS=
//! main=synthetic) and no guest publishing (the guest slot draws its
//! placeholder). The run is what an operator does in a show: every rundown
//! item taken, the three overlays up (the alpha logo loop as the bug, the
//! ticker on a manual override, the clock), both lower thirds and the
//! breaking banner shown and hidden, every sound played, and the whole of it
//! recorded. The recording is then read frame by frame:
//!
//! - every command was accepted and applied by the engine (none refused);
//! - each take put its item on air;
//! - the logo loop is in its corner, on every rundown item;
//! - each lower third and the banner change the picture while shown, against
//!   a frame of the same loop phase with nothing shown (the holding loop
//!   repeats every 30 frames, so the two frames differ only by the graphic);
//! - the ticker scrolls;
//! - macOS was told to stay awake for the show, and only for the show.
//!
//!   node --import tsx --test src/live-show.e2e.ts
//! (engine: $NBE_ENGINE_BIN, default target/release/nbe-engine; set
//! NBE_LIVE_SHOW_EVIDENCE=/dir to keep the take, a PNG of each moment and what
//! the engine said).

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { copyFileSync, cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { join, resolve } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { News } from "./news.js";
import { createControlPlaneServer, type ControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";
import { tickerLine } from "./ticker.js";

const ADMIN = "admin-token";
const RENDER = "render-token";
const REPO = resolve(import.meta.dirname, "../../..");
const SHOW = join(REPO, "shows/live_show");
const ENGINE_BIN = resolve(process.env.NBE_ENGINE_BIN ?? join(REPO, "target/release/nbe-engine"));
const FFMPEG = process.env.NBE_FFMPEG ?? "ffmpeg";
const EVIDENCE = process.env.NBE_LIVE_SHOW_EVIDENCE;
const APPLY_MS = 20_000;
/** How long the engine is frozen near the end of the show (AC-5's record). */
const FREEZE_MS = 400;
/** And with the host's camera on the air: past `LIVE_LOSS_MS` (3000). */
const STILL_MS = 3_300;
const showRecordDir = tempDir("nbe-live-show-records-");
/** Frames are read at half size: 960x540 RGB24. */
const W = 960;
const H = 540;
const LOOP = 30;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

type Report = Record<string, unknown>;
let state: ControlPlaneState;
let server: ControlPlaneServer;
let engine: ChildProcess;
let ws: WebSocket;
const engineLog: string[] = [];
let skipReason: string | null = null;
let recording = "";
let recordAt = 0;
/** Every command of the run that was not accepted and applied. */
const refused: string[] = [];
/** Each take: the item, and whether the control plane reported it on air. */
const takes: { item: string; onAir: boolean }[] = [];
/** A news feed on this Mac (v0.4.46 row 71), and what the ticker said of it. */
let headlines = ["Storm closes the coast road until Friday", "New ferry makes its first crossing"];
const feed = createServer((_, res) => res.end(`<rss><channel><title>The Post</title>${headlines.map((h) => `<item><title>${h}</title></item>`).join("")}</channel></rss>`));
const tickerSaid: string[] = [];
/** The routine that was made of what the operator did, as it was after its run. */
let routineDid: { steps: Array<{ command: string; payload: unknown; afterMs?: number }>; now: unknown; stopped: unknown } | undefined;
/** What the render node said of the slideshow, at each of its pictures. */
const slidesSeen: string[] = [];
/** Moments of the run, ms after the take began recording. */
const marks = new Map<string, number>();
const awake = { during: false, after: true };

/** Whether macOS says that the engine keeps the display on (§11.7). */
function keptAwake(): boolean {
  const said = spawnSync("pmset", ["-g", "assertions"], { encoding: "utf8" });
  assert.equal(said.status, 0, said.stderr);
  return said.stdout.split("\n").some((l) => l.includes(`pid ${engine.pid}(`) && l.includes("PreventUserIdleDisplaySleep"));
}

function send(command: string, payload: Report = {}): Promise<Report> {
  return new Promise((res, rej) => {
    const id = randomUUID();
    const t = setTimeout(() => rej(new Error(`no response to ${command}`)), 60_000);
    const on = (raw: Buffer) => {
      const m = JSON.parse(raw.toString()) as Report;
      if (m["requestId"] !== id) return;
      clearTimeout(t);
      ws.off("message", on);
      res(m);
    };
    ws.on("message", on);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

/** Send, and wait for the engine to apply it; a refusal is noted, not thrown. */
async function run(command: string, payload: Report = {}): Promise<boolean> {
  const r = await send(command, payload);
  if (r["status"] !== "ok") {
    refused.push(`${command}: ${JSON.stringify(r["error"] ?? r)}`);
    return false;
  }
  const version = Number(r["stateVersion"]);
  const ok = await server.awaitApplied(version, APPLY_MS);
  // Of this one: a refusal of an earlier command of the same name stays there.
  const last = state.engineRefusals.get(command);
  const why = last?.stateVersion === version ? last : undefined;
  if (!ok || why) {
    refused.push(`${command}: ${why ? `${why.code}: ${why.reason}` : "never applied"}`);
    return false;
  }
  return true;
}

/** The Preview's clip, running or waiting, at each step of the B2 check. */
const cue: Array<[string, boolean]> = [];

/** The item `rundown.add` made for the breaking news. */
let breakingItem = "";
/** The one it made for a file dropped on the board, and what became of it. */
let droppedItem = "";
let storyItems: string[] = [];
let droppedReady: unknown = null;
/** The one it made for a scene made on the board. */
let madeItem = "";
/** The item of the scene that is a slideshow (row 62). */
let slideshowItem = "";
let shoulderItem = "";
/** The two scenes with the one chart, and the lines the board is told of (row 70). */
let chartItems: string[] = [];
let chartLines: string[] = [];
/** Without two of its files: what START says, what a press of each gets, and what the show has once they are found. */
const without: Record<string, unknown> = {};
/** The inputs' devices during the show, and what a choice of none there is got. */
let devicesThen: unknown[] = [];
let notConnected = "";
/** What a take of a guest who has not joined got. */
let notJoined = "";

const mark = (name: string): void => {
  marks.set(name, Date.now() - recordAt);
};

async function take(item: string, transition: "cut" | "mix" | "wipe" | "move" = "cut", anyway = false): Promise<void> {
  await run("preview.set", { itemRef: item });
  await run("view.take", { transition, ...(transition === "mix" || transition === "move" ? { durationFrames: 15 } : {}), ...(anyway ? { anyway } : {}) });
  const end = Date.now() + 5000;
  while (state.viewItem !== item && Date.now() < end) await sleep(50);
  takes.push({ item, onAir: state.viewItem === item });
}

/** The recording's frame `n` (house frames from the take's start), at W x H RGB24. */
function frame(n: number): Buffer {
  const r = spawnSync(
    FFMPEG,
    ["-v", "error", "-ss", (n / 30).toFixed(4), "-i", recording, "-frames:v", "1", "-vf", `scale=${W}:${H}`, "-f", "rawvideo", "-pix_fmt", "rgb24", "-"],
    { maxBuffer: W * H * 3 + 1024 },
  );
  assert.equal(r.status, 0, `ffmpeg decode of frame ${n}: ${r.stderr?.toString()}`);
  assert.equal(r.stdout.length, W * H * 3, `frame ${n} decoded whole`);
  if (EVIDENCE) {
    spawnSync(FFMPEG, ["-v", "error", "-y", "-ss", (n / 30).toFixed(4), "-i", recording, "-frames:v", "1", join(EVIDENCE, `frame-${String(n).padStart(5, "0")}.png`)]);
  }
  return r.stdout;
}

const px = (f: Buffer, x: number, y: number): [number, number, number] => {
  const i = (y * W + x) * 3;
  return [f[i]!, f[i + 1]!, f[i + 2]!];
};

/** How loud the recording is in the 0.2 s before a mark: RMS in dBFS, -200 for silence. */
function loudBefore(name: string): number {
  const ms = marks.get(name);
  assert.ok(ms !== undefined, `no mark ${name}`);
  const r = spawnSync(FFMPEG, ["-v", "error", "-ss", ((ms - 200) / 1000).toFixed(3), "-t", "0.2", "-i", recording, "-vn", "-ac", "1", "-f", "f32le", "-"], { maxBuffer: 1 << 20 });
  assert.equal(r.status, 0, `ffmpeg decode of the sound at ${name}: ${r.stderr?.toString()}`);
  const n = Math.floor(r.stdout.length / 4);
  assert.ok(n > 0, `the recording has sound at ${name}`);
  let sum = 0;
  for (let i = 0; i < n; i++) sum += r.stdout.readFloatLE(i * 4) ** 2;
  return sum === 0 ? -200 : 10 * Math.log10(sum / n);
}

/** The frame index of a mark, moved later to the same loop phase as `phaseOf`. */
function at(name: string, phaseOf?: number): number {
  const ms = marks.get(name);
  assert.ok(ms !== undefined, `no mark ${name}`);
  const n = Math.round((ms / 1000) * 30);
  return phaseOf === undefined ? n : n + ((((phaseOf - n) % LOOP) + LOOP) % LOOP);
}

/**
 * Pixels whose channels differ by more than 40 in sum, over the picture less
 * the overlays that move on their own: the ticker band (bottom 7.5 %), the
 * clock (top left) and the logo (top right). 40 sees a dark backing on the
 * dark loop (#0b2a4a on #23395b sums 56) and not the encoder's noise. From row
 * `from` down.
 */
function changed(a: Buffer, b: Buffer, from = 0): number {
  let n = 0;
  for (let y = from; y < Math.floor(H * 0.92); y++) {
    for (let x = 0; x < W; x++) {
      if (y < H * 0.12 && (x < W * 0.16 || x > W * 0.8)) continue;
      const i = (y * W + x) * 3;
      if (Math.abs(a[i]! - b[i]!) + Math.abs(a[i + 1]! - b[i + 1]!) + Math.abs(a[i + 2]! - b[i + 2]!) > 40) n++;
    }
  }
  return n;
}

before(async () => {
  assert.ok(existsSync(ENGINE_BIN), `the engine binary must be built: ${ENGINE_BIN} (cargo build --release -p nbe-engine)`);
  assert.equal(spawnSync(FFMPEG, ["-version"]).status, 0, `ffmpeg must be on PATH (or NBE_FFMPEG): ${FFMPEG}`);
  if (EVIDENCE) mkdirSync(EVIDENCE, { recursive: true });
  // A copy of the package: its record directory is relative (`recordings`),
  // so the take lands in the copy and never in the repository.
  const pkg = join(tempDir("nbe-live-show-pkg-"), "live_show");
  cpSync(SHOW, pkg, { recursive: true });
  // v0.4.46 row 44: the closing clip and a sound are not there tonight.
  for (const file of ["close_clip.mp4", "whoosh.m4a"]) rmSync(join(pkg, "media", file));
  const recordDir = join(pkg, (JSON.parse(readFileSync(join(pkg, "manifest.json"), "utf8")) as { show: { outputs: { record: { directory: string } } } }).show.outputs.record.directory);

  await new Promise<void>((up) => feed.listen(0, "127.0.0.1", up));
  state = new ControlPlaneState();
  server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render" } },
    audit: new AuditLog(join(tempDir("nbe-live-show-audit-"), "audit.jsonl")),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
    mediaDir: tempDir("nbe-live-show-media-"),
    news: new News(null, undefined, { everyMs: 300, mostMs: 300, againMs: 100, patienceMs: 2_000 }),
    showRecordDir,
    showRecordLog: (l) => console.log(`live show: record: ${l}`),
  });
  engine = spawn(ENGINE_BIN, [], {
    env: {
      ...process.env,
      NBE_CP_URL: `ws://127.0.0.1:${server.port}/nbe/v0.3`,
      NBE_RENDER_TOKEN: RENDER,
      NBE_AUDIO_SINK: process.env.NBE_AUDIO_SINK ?? "null",
      NBE_HOUSE_RATE: "30",
      NBE_CAMERAS: "main=synthetic",
      RUST_LOG: process.env.RUST_LOG ?? "info",
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  engine.stdout?.on("data", (b: Buffer) => engineLog.push(b.toString()));
  engine.stderr?.on("data", (b: Buffer) => engineLog.push(b.toString()));
  const deadline = Date.now() + 30_000;
  while (server.wsBridge.renderNodeCount() === 0) {
    if (engine.exitCode !== null || Date.now() > deadline) throw new Error(`engine never registered:\n${engineLog.join("")}`);
    await sleep(100);
  }
  ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, {
    headers: { authorization: `Bearer ${ADMIN}`, "x-nbe-role": "admin" },
  });
  await new Promise<void>((res, rej) => {
    ws.once("open", () => res());
    ws.once("error", rej);
  });

  assert.ok(await run("show.load", { packagePath: pkg }), `show.load: ${refused.join("; ")}`);
  const errorOf = (r: Report) => r["error"] as { code: string; message: string } | undefined;
  without["start"] = errorOf(await send("show.start", { startClock: true }));
  await run("show.start", { startClock: true, allowWarnings: true });
  await run("overlay.show", { overlayId: "ol_logo" });
  await run("overlay.show", { overlayId: "ol_clock" });
  await run("ticker.override", { items: [{ text: "First story of the night" }, { text: "Second story, and a long one, so the band has something to carry" }], mode: "replace" });
  await run("overlay.show", { overlayId: "ol_ticker" });

  const rec = await send("record.start", {});
  assert.equal(rec["status"], "ok", `record.start: ${JSON.stringify(rec)}`);
  if (!(await server.awaitApplied(Number(rec["stateVersion"]), APPLY_MS))) {
    assert.ok(engineLog.some((l) => l.includes("E_NO_HARDWARE_ENCODER")), "record.start: no ack and no encoder refusal");
    skipReason = "no hardware H.264 encoder on this machine";
    return;
  }
  recordAt = Date.now();
  await sleep(1500);
  awake.during = keptAwake();

  // The rundown, as an operator runs it.
  await take("A1");
  mark("A1");
  await sleep(1200);
  await take("A2", "mix");
  await sleep(600);
  mark("A2");
  // The whole Mac stands still for longer than a camera may be away
  // (v0.4.46 row 43): the host is there again when it goes on.
  process.kill(engine.pid!, "SIGSTOP");
  await sleep(STILL_MS);
  process.kill(engine.pid!, "SIGCONT");
  await sleep(200);
  mark("afterStill");
  await sleep(600);
  await take("A3", "mix");
  await sleep(600);
  mark("A3");
  await sleep(600);
  // v0.4.46 row 73: the slate goes up by hand and comes off again; the scene
  // under it is there as it was.
  await run("view.fallback", { reason: "operator" });
  await sleep(400);
  mark("slated");
  await sleep(300);
  await run("view.fallback", { on: false });
  await sleep(400);
  mark("unslated");
  await sleep(300);
  // The guest alone, who has not joined: not by one press.
  await run("preview.set", { itemRef: "B1" });
  notJoined = JSON.stringify((await send("view.take", { transition: "cut" }))["error"] ?? "");
  await take("B1", "cut", true);
  await sleep(600);
  mark("B1");
  await sleep(600);
  // v0.4.46 row 4: the field report, staged, waits on its first frame;
  // played, it runs in the Preview; the take stages it again and airs it
  // from the top.
  await run("preview.set", { itemRef: "B2" });
  cue.push(["staged", state.previewPlaying()]);
  await run("preview.play", { playing: true });
  cue.push(["played", state.previewPlaying()]);
  await sleep(300);
  await take("B2", "mix");
  await sleep(600);
  mark("B2");
  await sleep(600);

  // The graphics, over the holding loop (it repeats every 30 frames).
  await take("B3");
  await sleep(1000);
  mark("clean");
  await sleep(500);
  for (const [name, show, hide] of [
    ["name", { templateId: "tpl_name", fields: { name: "Alex Rivera", role: "Studio" } }, "tpl_name"],
    ["headline", { templateId: "tpl_lower_third", fields: { headline: "Tonight's top story", subhead: "What we know so far" } }, "tpl_lower_third"],
  ] as const) {
    await run("graphic.show", show);
    await sleep(500);
    mark(name);
    await sleep(2000);
    await run("graphic.hide", { templateId: hide });
    await sleep(500);
  }
  await run("breaking.show", { headline: "Breaking: the live show is on air", subhead: "More at the top of the hour" });
  await sleep(500);
  mark("breaking");
  await sleep(2000);
  await run("breaking.hide");
  await sleep(1000);
  mark("clean2");
  await sleep(1200);

  // v0.4.46 row 71: a feed by its address. Its headlines go by; what it says
  // next goes on by itself, behind what is on; what is breaking goes alone.
  const followed = await send("ticker.feed.set", { url: `http://127.0.0.1:${(feed.address() as AddressInfo).port}/rss` });
  assert.equal(followed["status"], "ok", `ticker.feed.set: ${JSON.stringify(followed)}`);
  const news = async (lines: number) => {
    for (const end = Date.now() + 5_000; state.tickerNews.length < lines && Date.now() < end; ) await sleep(20);
    await server.awaitApplied(state.stateVersion, APPLY_MS);
  };
  await news(2);
  await run("ticker.setSource", { source: "rss" });
  await sleep(1500);
  headlines = ["Lighthouse open again", ...headlines];
  mark("news");
  await news(3);
  await sleep(1000);
  tickerSaid.push(...tickerLine(state).map((l) => l.text));
  await run("ticker.override", { items: [{ text: "The harbour is shut", breaking: true }], mode: "prepend" });
  await sleep(700);
  mark("tickerBreaking");
  await sleep(300);
  await run("ticker.clearOverride", { only: "breaking" });
  await run("ticker.setSource", { source: "manual" });

  // v0.4.46 row 72: a name goes up and away while the show watches; one press
  // does it again, with the same time between.
  const answered = async (command: string, payload: Record<string, unknown>) => {
    const reply = await send(command, payload);
    assert.equal(reply["status"], "ok", `${command}: ${JSON.stringify(reply)}`);
    return reply["data"] as { routineId?: string };
  };
  await answered("routine.watch", { on: true });
  await run("graphic.show", { templateId: "tpl_name", fields: { name: "One Press", role: "Two things" } });
  await sleep(2200);
  await run("graphic.hide", { templateId: "tpl_name" });
  const { routineId } = await answered("routine.watch", { on: false });
  const routine = () => (state.showStateView() as { routines: { list: Array<NonNullable<typeof routineDid>> } }).routines.list[0]!;
  await sleep(700);
  mark("beforeRoutine");
  await sleep(1200);
  await answered("routine.run", { routineId });
  await sleep(500);
  mark("routine");
  for (const end = Date.now() + 5_000; routine().now !== null && Date.now() < end; ) await sleep(20);
  routineDid = routine();
  await sleep(700);
  mark("afterRoutine");
  await sleep(1200);

  // v0.4.46 rows 34 and 35: breaking news. The holding loop again, next, with
  // the banner its own for two seconds: it comes in with the scene and goes.
  const added = await send("rundown.add", {
    itemId: "B3",
    beforeItemId: "C1",
    graphic: { templateId: "tpl_banner", fields: { headline: "Breaking: a scene of its own" }, seconds: 2 },
  });
  assert.equal(added["status"], "ok", `rundown.add: ${JSON.stringify(added)}`);
  breakingItem = String((added["data"] as { itemId: string }).itemId);
  await take(breakingItem);
  await sleep(400);
  mark("withScene");
  await sleep(2600);
  mark("sceneAlone");
  await sleep(1200);

  // v0.4.46 row 36: a phone's clip dropped on the board. The board puts it in
  // the show's folder; it is a scene at once, and on air once it is ready.
  copyFileSync(join(REPO, "tests/fixtures/media/phone_sideways_720_vfr.mp4"), join(state.mediaFolder()!, "harbour-1.mp4"));
  const dropped = await send("rundown.add", { file: "harbour-1.mp4", name: "Harbour", beforeItemId: "C1" });
  assert.equal(dropped["status"], "ok", `rundown.add of a file: ${JSON.stringify(dropped)}`);
  droppedItem = String((dropped["data"] as { itemId: string }).itemId);
  const media = () => (state.showStateView() as { rundown: { items: Array<{ id: string; media: { state: string } | null; durationFrames: number | null }> } }).rundown.items.find((i) => i.id === droppedItem);
  const sent = Date.now();
  while (media()?.media?.state !== "ready" && Date.now() < sent + 10_000) await sleep(20);
  droppedReady = media();
  console.log(`live show: the dropped clip was ready after ${Date.now() - sent} ms`);
  // v0.4.46 row 67: it comes on with its sound off, and is turned on there.
  const heard = (muted: boolean) => run("element.set", { elementId: "media-harbour", scope: "media-harbour", patch: { audio: { muted } } });
  await heard(true);
  await take(droppedItem);
  await sleep(400);
  mark("hushed");
  // The recording may be a little behind the marks: room before it sounds.
  await sleep(200);
  await heard(false);
  await sleep(500);
  mark("dropped");
  await sleep(900);

  // v0.4.46 row 68: a whole story in one step: the host with the headline, the
  // clip talked over, and the clip heard, with a name under it for a second.
  const clip = { kind: "media", id: "media-harbour" };
  const story = await send("rundown.add", {
    scenes: [
      { sceneId: "SCN_HOST", graphic: { templateId: "tpl_lower_third", fields: { headline: "Quiet at the harbour" } } },
      { name: "Video: Harbour", elements: [{ source: clip, audio: { muted: true } }] },
      { name: "Ana Ruiz: Harbour", elements: [{ source: clip }], graphic: { templateId: "tpl_name", fields: { name: "Ana Ruiz", role: "harbour master" }, seconds: 1 } },
    ],
    beforeItemId: "C1",
  });
  assert.equal(story["status"], "ok", `rundown.add of a story: ${JSON.stringify(story)}`);
  storyItems = (story["data"] as { itemIds: string[] }).itemIds;
  await take(storyItems[0]!);
  await sleep(500);
  mark("readIn");
  await sleep(200);
  await take(storyItems[1]!);
  await sleep(500);
  mark("talkedOver");
  await sleep(200);
  await take(storyItems[2]!);
  await sleep(500);
  mark("speaks");
  await sleep(1300);
  mark("spoken");
  await sleep(300);

  // v0.4.46 row 37: a scene made on the board, of the camera with that clip on
  // its right; then, on the air, the camera put in front of the clip.
  const made = await send("rundown.add", {
    scene: {
      name: "Me and the harbour",
      elements: [{ source: { kind: "camera", id: "main" } }, { source: { kind: "media", id: "media-harbour" }, box: { x: 0.5, y: 0, w: 0.5, h: 1 } }],
    },
    beforeItemId: "C1",
  });
  assert.equal(made["status"], "ok", `rundown.add of a scene: ${JSON.stringify(made)}`);
  madeItem = String((made["data"] as { itemId: string }).itemId);
  // v0.4.46 row 61: it comes in by a circle that opens, as the WIPE key was
  // set to go: the take names no more than the kind.
  // (The render node hears of it with the take.)
  const key = await send("transition.set", { kind: "wipe", shape: "circle", softness: 0.1, durationFrames: 75 });
  assert.equal(key["status"], "ok", `transition.set: ${JSON.stringify(key)}`);
  await take(madeItem, "wipe");
  await sleep(1200);
  mark("wiping");
  await sleep(1700);
  mark("made");
  await sleep(500);
  await run("scene.set", { sceneId: "scene-me-and-the-harbour", elements: [{ id: "media-harbour" }, { id: "cam" }] });
  await sleep(400);
  mark("inFront");
  await sleep(600);

  // v0.4.46 row 39: which device the camera is, and that camera mirrored.
  devicesThen = ((await send("show.getState"))["data"] as { devices: { inputs: unknown[] } }).devices.inputs;
  const nowhere = await send("input.set", { input: "camera:main", device: "no-such-camera" });
  notConnected = (nowhere["error"] as { code?: string } | undefined)?.code ?? "accepted";
  await run("input.set", { input: "camera:main", mirror: true });
  await sleep(400);
  mark("mirrored");
  await sleep(600);
  await run("input.set", { input: "camera:main", mirror: false });

  // v0.4.46 row 65: the camera, which fills the picture, slides off it.
  const cam = { elementId: "cam", scope: "scene-me-and-the-harbour" };
  await run("element.set", { ...cam, patch: { entrance: { kind: "slide", durationFrames: 60 } } });
  await run("element.set", { ...cam, patch: { visible: false } });
  await sleep(1000);
  mark("leaving");
  await sleep(1500);
  mark("left");
  await sleep(500);

  // v0.4.46 row 66: the clip in black and white, with round corners; then as
  // it came.
  const look = (effects: Report) => run("element.set", { elementId: "media-harbour", scope: cam.scope, patch: { effects } });
  await look({ saturation: -1, corners: 1 });
  await sleep(400);
  mark("grey");
  await sleep(400);
  await look({ saturation: 0, corners: 0 });
  await sleep(400);
  mark("itself");
  await sleep(400);

  // v0.4.46 row 62: three pictures dropped together, on the air by hand and
  // then by themselves, to the last one.
  const pictures = (["red", "lime", "blue"] as const).map((colour) => {
    const drawn = spawnSync(FFMPEG, ["-v", "error", "-y", "-f", "lavfi", "-i", `color=c=${colour}:s=320x180,format=rgb24`, "-frames:v", "1", join(state.mediaFolder()!, `${colour}-1.png`)]);
    assert.equal(drawn.status, 0, drawn.stderr?.toString());
    return { file: `${colour}-1.png`, name: colour };
  });
  const trip = await send("rundown.add", { scene: { name: "Trip", elements: [{ slides: { pictures, byHand: true, change: "cut" } }] }, beforeItemId: "C1" });
  assert.equal(trip["status"], "ok", `rundown.add of a slideshow: ${JSON.stringify(trip)}`);
  const slides = () => (state.showStateView() as { slides: Array<{ on: string; sceneId: string; elementId: string; assetId: string }> }).slides;
  const slideIs = async (assetId: string) => {
    const from = Date.now();
    // It was the Preview's before the take, on the same picture.
    while (!slides().some((s) => s.on === "view" && s.assetId === assetId) && Date.now() < from + 5_000) await sleep(20);
    slidesSeen.push(...slides().map((s) => `${s.on} ${s.sceneId} ${s.elementId} ${s.assetId}`));
    await sleep(400);
  };
  const putIn = Date.now();
  while ((state.showStateView() as { files: Array<{ state: string }> }).files.some((f) => f.state !== "ready") && Date.now() < putIn + 10_000) await sleep(20);
  slideshowItem = String((trip["data"] as { itemId: string }).itemId);
  await take(slideshowItem);
  await slideIs("media-red");
  mark("slideOne");
  // A mark is looked up in the recording by the time: the picture stays a while after it.
  await sleep(400);
  await run("slides.step", { elementId: "slideshow", by: 1 });
  await slideIs("media-lime");
  mark("slideTwo");
  await sleep(400);
  await run("scene.set", { sceneId: "scene-trip", elements: [{ id: "slideshow", slides: { byHand: false, seconds: 0.5, loop: false } }] });
  await slideIs("media-blue");
  await sleep(700);
  mark("slideThree");
  await sleep(400);

  // v0.4.46 row 69: a picture over the host's shoulder, in a frame with a
  // headline; then the headline another one, on the air; then all of it over
  // the whole screen.
  const shoulder = await send("rundown.add", {
    scene: {
      name: "Harbour",
      elements: [
        { source: { kind: "camera", id: "main" } },
        {
          source: { kind: "media", id: "media-lime" },
          box: { x: 0.5, y: 0.2, w: 0.4, h: 0.5 },
          frame: { color: "#ff0000", width: 0.3, panel: "#000000", opacity: 1, accent: "#0000ff", heading: "Harbour reopens" },
        },
      ],
    },
    beforeItemId: "C1",
  });
  assert.equal(shoulder["status"], "ok", `rundown.add of a framed picture: ${JSON.stringify(shoulder)}`);
  shoulderItem = String((shoulder["data"] as { itemId: string }).itemId);
  await take(shoulderItem);
  await sleep(500);
  mark("shoulder");
  await sleep(400);
  const framed = { elementId: "media-lime", scope: "scene-harbour" };
  await run("element.set", { ...framed, patch: { frame: { heading: "All ships are in" } } });
  await sleep(500);
  mark("newWords");
  await sleep(400);
  await run("element.set", { ...framed, patch: { transform: { x: 0, y: 0, w: 1, h: 1 } }, overFrames: 15 });
  await sleep(1100);
  mark("allOfIt");
  await sleep(500);

  // v0.4.46 row 70: a table dropped in, over the host's shoulder in panels;
  // then a MOVE to the same chart over the whole screen, its lines together.
  const rows = Array.from({ length: 41 }, (_, i) => `${1980 + i},${20 + i},${(50 - i) * 100}`);
  writeFileSync(join(state.mediaFolder()!, "ships-1.csv"), ["# title: Ships of the harbour", "# label: Made-up numbers", "Year,Calling (ships),Cargo (tons)", ...rows].join("\n"));
  const ships = { file: "ships-1.csv", name: "Ships" };
  const charted = await send("rundown.add", {
    scenes: [
      {
        name: "Ships",
        elements: [
          { source: { kind: "camera", id: "main" } },
          { ...ships, box: { x: 0.5, y: 0.15, w: 0.45, h: 0.6 }, frame: { panel: "#000000", opacity: 1, heading: "Fewer tons" } },
        ],
      },
      { name: "Ships, all", elements: [{ ...ships, chart: { look: "combined" } }] },
    ],
    beforeItemId: "C1",
  });
  assert.equal(charted["status"], "ok", `rundown.add of a chart: ${JSON.stringify(charted)}`);
  chartItems = (charted["data"] as { itemIds: string[] }).itemIds;
  const drawn = Date.now();
  while ((state.showStateView() as { files: Array<{ state: string }> }).files.some((f) => f.state !== "ready") && Date.now() < drawn + 10_000) await sleep(20);
  const known = (state.showStateView() as { media: Array<{ id: string; chart?: { lines: Array<{ name: string }> } }> }).media.find((m) => m.id === "media-ships");
  chartLines = known?.chart?.lines.map((l) => l.name) ?? [];
  await take(chartItems[0]!);
  await sleep(2500);
  mark("panels");
  await sleep(400);
  await take(chartItems[1]!, "move");
  await sleep(1500);
  mark("together");
  await sleep(500);

  // v0.4.46 row 44: found in the middle of the show, both by one press, under
  // names of their own.
  without["clip"] = errorOf(await send("view.cut", { itemRef: "C2" }))?.code;
  without["sound"] = errorOf(await send("soundboard.play", { assetId: "whoosh" }))?.code;
  copyFileSync(join(SHOW, "media/close_clip.mp4"), join(state.mediaFolder()!, "found-1.mp4"));
  copyFileSync(join(SHOW, "media/whoosh.m4a"), join(state.mediaFolder()!, "found-2.m4a"));
  await run("asset.set", { files: [{ assetId: "close_clip", file: "found-1.mp4", name: "Goodbye" }, { assetId: "whoosh", file: "found-2.m4a", name: "Whoosh" }] });
  const looked = Date.now();
  while (state.missingFiles().some((f) => f.state !== "ready") && Date.now() < looked + 10_000) await sleep(20);
  without["found"] = state.missingFiles().map((f) => [f.id, f.found, f.state]);
  console.log(`live show: the found files were ready after ${Date.now() - looked} ms`);

  for (const sound of ["sting_news_open", "sting_breaking", "whoosh", "hit_soft", "bed_news"]) await run("soundboard.play", { assetId: sound });
  await run("soundboard.stopAll");
  await take("C1");
  await sleep(500);
  await take("C2", "mix");
  await sleep(1000);
  mark("C2");
  await sleep(600);

  const stop = await send("record.stop", {});
  assert.equal(stop["status"], "ok");
  assert.ok(await server.awaitApplied(Number(stop["stateVersion"]), 60_000), "record.stop applied");
  // AC-5: an engine frozen for FREEZE_MS drops frames, and the show's
  // dropped-frame record counts them (the freeze-engine.sh method).
  await sleep(1200);
  process.kill(engine.pid!, "SIGSTOP");
  await sleep(FREEZE_MS);
  process.kill(engine.pid!, "SIGCONT");
  await sleep(1500);
  await run("show.stop", {});
  for (let i = 0; i < 40 && keptAwake(); i++) await sleep(250);
  awake.after = keptAwake();
  const mp4s = readdirSync(recordDir).filter((f) => f.endsWith(".mp4"));
  assert.equal(mp4s.length, 1, `one recording: ${JSON.stringify(mp4s)}`);
  recording = join(recordDir, mp4s[0]!);
  if (EVIDENCE) copyFileSync(recording, join(EVIDENCE, "take.mp4"));
  console.log(`live show: marks ${JSON.stringify(Object.fromEntries(marks))}`);
});

after(async () => {
  engine?.kill("SIGKILL");
  if (EVIDENCE) writeFileSync(join(EVIDENCE, "engine.log"), engineLog.join(""));
  ws?.close();
  if (server) await server.close();
  feed.close();
  feed.closeAllConnections();
});

test("every command of the show is accepted and applied by the engine", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.deepEqual(refused, [], `refused or never applied:\n${refused.join("\n")}`);
});

// SPEC v0.4.46 row 47: macOS's own list of who keeps the display on.
test("the Mac stays awake for the show, and may sleep after it", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.deepEqual(awake, { during: true, after: false });
});

// The operating board builds its panels from show.getState (spec v0.4.45
// row 4), so this is the real loader's answer for the real package: the
// guest the two-shot and the guest item name (once, though two scenes
// declare it), a pad per sound, and each template's own fields.
test("show.getState names what the operating board offers: the guest, the sounds, each template's fields", async () => {
  const r = await send("show.getState", {});
  assert.equal(r["status"], "ok", JSON.stringify(r));
  const v = r["data"] as {
    guestIds: string[] | null;
    sounds: string[] | null;
    templates: Array<{ id: string; fields: Array<{ name: string }> }>;
  };
  assert.deepEqual(v.guestIds, ["g1"]);
  for (const sound of ["hit_soft", "bed_news", "sting_breaking"]) assert.ok(v.sounds?.includes(sound), `${sound} in ${JSON.stringify(v.sounds)}`);
  const fields = (id: string) => v.templates.find((t) => t.id === id)?.fields.map((f) => f.name);
  assert.deepEqual(fields("tpl_name"), ["name", "role"]);
  assert.deepEqual(fields("tpl_lower_third"), ["headline", "subhead"]);
  // Board v3: each scene tile carries the scene's own name, and each
  // transition switch its preset's length.
  // v0.4.46 row 23: and the elements the inspector lists, as they air: nothing
  // has been changed yet, so each is as the show declares it.
  type SceneElement = { id: string; kind: string; visible: boolean; opacity: number; box: unknown; crop: unknown; wall: unknown; effects: unknown; sound: unknown; frame: unknown; chart: unknown; entrance: unknown; atEnd: unknown; declared: unknown; changedHere: string[]; changedEverywhere: string[] };
  const scenes = (r["data"] as { scenes: Array<{ id: string; name: string | null; elements: SceneElement[] }> }).scenes;
  const scene = (id: string) => {
    const s = scenes.find((s) => s.id === id);
    for (const { visible, opacity, box, crop, wall, effects, sound, frame, chart, entrance, atEnd, declared, ...e } of s?.elements ?? []) {
      assert.deepEqual({ visible, opacity, box, crop, wall, effects, sound, frame, chart, entrance, atEnd }, declared, `${id}'s ${e.id}`);
      assert.deepEqual([e.changedHere, e.changedEverywhere], [[], []], `${id}'s ${e.id}`);
    }
    return s && { name: s.name, elements: s.elements.map((e) => `${e.kind} ${e.id}`) };
  };
  assert.deepEqual(scene("SCN_HOST"), { name: "Host camera", elements: ["camera cam"] });
  assert.deepEqual(scene("SCN_TWO_SHOT"), { name: "Host and guest", elements: ["guest guest", "camera cam", "videoLoop bg"] }, "the topmost first");
  // v0.4.46 row 4: the items that play a clip (a `clip` element, not a
  // loop or a live input) are the ones whose Preview switch does something.
  const items = (r["data"] as { rundown: { items: Array<{ id: string; clip: boolean }> } }).rundown.items;
  // The clip dropped into the show (row 36) is one of them.
  assert.deepEqual(items.filter((i) => i.clip).map((i) => i.id), ["A1", "B2", droppedItem, ...storyItems.slice(1), madeItem, "C2"]);
  const transitions = (r["data"] as { transitions: Array<{ id: string; kind: string; durationFrames: number }> }).transitions;
  assert.deepEqual(transitions, [
    { id: "mix", kind: "mix", durationFrames: 15 },
    { id: "wipe", kind: "wipe", durationFrames: 20 },
    { id: "move", kind: "move", durationFrames: 20 },
    { id: "slide", kind: "slide", durationFrames: 20 },
    { id: "dip", kind: "dip", durationFrames: 30 },
  ]);
});

test("a clip staged on the Preview waits until played, and the engine applies the switch (v0.4.46 row 4)", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.deepEqual(cue, [
    ["staged", false],
    ["played", true],
  ]);
});

test("each take puts its rundown item on air", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.equal(takes.length, 18, `eighteen takes: ${JSON.stringify(takes)}`);
  assert.deepEqual(takes.filter((k) => !k.onAir), [], `items never reported on air: ${JSON.stringify(takes)}`);
});

/** The logo disc's centre: the 320x180 logo padded to (1920-360, 30), at half size. */
const LOGO_AT: [number, number] = [Math.round((1920 - 40 - 160) / 2), Math.round((30 + 90) / 2)];
const gold = ([r, g, b]: [number, number, number]): boolean => r > 200 && g > 160 && b < 150;

test("the logo loop is in its corner on every rundown item the guest does not fill", (t) => {
  if (skipReason) return t.skip(skipReason);
  for (const m of ["A1", "A2", "A3", "B2", "clean", "C2"]) {
    const c = px(frame(at(m)), ...LOGO_AT);
    assert.ok(gold(c), `${m}: the logo's gold at (${LOGO_AT.join(",")}), got rgb(${c.join(",")})`);
  }
});

test("a Mac that stood still for a moment does not cost the host their picture (v0.4.46 row 43)", (t) => {
  if (skipReason) return t.skip(skipReason);
  const c = px(frame(at("afterStill")), ...LOGO_AT);
  assert.ok(gold(c), `the show, not the slate: the logo's gold at (${LOGO_AT.join(",")}), got rgb(${c.join(",")})`);
});

test("a guest who has not joined: in a box the program stays on air, full frame it is the slate", (t) => {
  if (skipReason) return t.skip(skipReason);
  // A3, the two-shot: the camera's box, the empty guest box, the overlays
  // (v0.4.45 row 1; before it the whole View went to the slate).
  const two = frame(at("A3"));
  assert.ok(gold(px(two, ...LOGO_AT)), "the two-shot keeps its overlays: the logo is up");
  // B1, the guest alone and full frame, with no guest: the fallback slate
  // (its gold bar across the middle, no overlays over it).
  const solo = frame(at("B1"));
  const bar = px(solo, W / 2, H / 2);
  assert.ok(gold(bar) && !gold(px(solo, ...LOGO_AT)), `B1: the slate's bar at the centre, got rgb(${bar.join(",")})`);
});

test("a scene that is only a guest who has not joined goes on air when it is asked for anyway", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.match(notJoined, /is not connected: this would put the slate on air/);
});

test("the slate put up by hand comes off again, and the scene is there as it was", (t) => {
  if (skipReason) return t.skip(skipReason);
  const slate = frame(at("slated"));
  assert.ok(gold(px(slate, W / 2, H / 2)) && !gold(px(slate, ...LOGO_AT)), "the slate");
  const back = frame(at("unslated"));
  assert.ok(gold(px(back, ...LOGO_AT)), "the scene, with its overlays");
  const was = frame(at("A3"));
  // Its boxes are where they were: the pictures in them move.
  assert.deepEqual(px(back, 4, H - 4), px(was, 4, H - 4));
});

for (const name of ["name", "headline", "breaking"]) {
  test(`the ${name === "breaking" ? "breaking banner" : `${name} lower third`} changes the picture while shown`, (t) => {
    if (skipReason) return t.skip(skipReason);
    const clean = at("clean");
    const shown = at(name, clean);
    const n = changed(frame(shown), frame(clean));
    assert.ok(n > 4000, `${name}: ${n} pixels changed between frame ${shown} (shown) and frame ${clean} (clean, same loop phase)`);
  });
}

test("a scene added with a breaking banner airs next with the banner on it, and the banner goes by itself (v0.4.46 rows 34, 35)", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.deepEqual(state.rundownPlan()?.order.slice(-12), [breakingItem, droppedItem, ...storyItems, madeItem, slideshowItem, shoulderItem, ...chartItems, "C1", "C2"], "straight after the scene it broke into");
  // The same loop from its own start, so compared within the one airing.
  const alone = at("sceneAlone");
  const n = changed(frame(at("withScene", alone)), frame(alone));
  assert.ok(n > 4000, `${n} pixels differ between the scene with its banner and the same scene two seconds later`);
  const still = changed(frame(alone + LOOP), frame(alone));
  assert.ok(still < 2000, `once it has gone it stays gone: ${still} pixels differ a loop later`);
});

test("a phone's clip dropped into the running show airs upright, whole, in the middle (v0.4.46 row 36)", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.deepEqual(droppedReady, { ...(droppedReady as Report), durationFrames: 74, media: { id: "media-harbour", name: "Harbour", file: "harbour-1.mp4", state: "ready", reason: null } });
  const f = frame(at("dropped"));
  // 720 by 1280 upright: 304 of the 960 across, black on both sides.
  for (const x of [200, 320, 640, 760]) assert.ok(Math.max(...px(f, x, 270)) < 24, `black beside it at ${x}: ${String(px(f, x, 270))}`);
  const corners = [[345, 40], [614, 40], [345, 480], [614, 480]].map(([x, y]) => px(f, x!, y!));
  for (const [i, a] of corners.entries()) {
    assert.ok(Math.max(...a) > 180, `a colour in corner ${i}: ${String(a)}`);
    for (const b of corners.slice(i + 1)) {
      assert.ok(Math.abs(a[0] - b[0]) + Math.abs(a[1] - b[1]) + Math.abs(a[2] - b[2]) > 150, `four corners, four colours: ${JSON.stringify(corners)}`);
    }
  }
});

test("a video comes on the air unheard, and is turned on there (v0.4.46 row 67)", (t) => {
  if (skipReason) return t.skip(skipReason);
  const [hushed, heard] = [loudBefore("hushed"), loudBefore("dropped")];
  assert.ok(hushed < -70 && heard > -30, `off, then on: ${hushed.toFixed(1)} and ${heard.toFixed(1)} dBFS`);
});

test("a whole story airs: read in with its headline, talked over, then heard with a name under it (v0.4.46 row 68)", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.equal(new Set(storyItems).size, 3);
  const [over, heard] = [loudBefore("talkedOver"), loudBefore("speaks")];
  assert.ok(over < -70 && heard > -30, `its sound is off while the host talks, then on: ${over.toFixed(1)} and ${heard.toFixed(1)} dBFS`);
  // Under the square in its middle, whose grey is the clip's own time, the clip
  // stands still: what differs there between two moments of it is the name,
  // which goes after its second. The host's scene has the headline.
  const [talked, named, alone] = [frame(at("talkedOver")), frame(at("speaks")), frame(at("spoken"))];
  const [name, gone] = [changed(named, talked, 330), changed(alone, talked, 330)];
  assert.ok(name > 4000 && gone < 2000, `${name} pixels are the name's, and ${gone} are left when it has gone`);
  // The headline's letters, white in its box, above the camera's own bar.
  const letters = (f: Buffer) => {
    let n = 0;
    for (let y = 380; y < 428; y++) for (let x = 58; x < 902; x++) if (Math.min(...px(f, x, y)) > 180) n++;
    return n;
  };
  const [read, host] = [letters(frame(at("readIn"))), letters(frame(at("A2")))];
  assert.ok(read > 300 && host < 20, `${read} white pixels where the headline is, and ${host} in the host's scene without one`);
});

test("a scene made on the board airs as it was made, and changes on the air (v0.4.46 row 37)", (t) => {
  if (skipReason) return t.skip(skipReason);
  const light = (f: Buffer, [x, y]: readonly [number, number]) => Math.max(...px(f, x, y));
  // The clip stands whole in the right half, 304 of its 480 across; the
  // camera's dark grey is beside it. (Clear of the camera's own code blocks,
  // y 243 to 291, and its bar, 432 to 486; and of the show's logo.)
  const clip = [[585, 40], [854, 120], [585, 420], [854, 420]] as const;
  const camera = [[500, 100], [940, 100]] as const;
  const made = frame(at("made"));
  assert.deepEqual([clip.map((p) => light(made, p) > 180), camera.map((p) => light(made, p) < 90)], [[true, true, true, true], [true, true]], "the camera, and the clip over it");
  const inFront = frame(at("inFront"));
  assert.deepEqual(clip.map((p) => light(inFront, p) < 90), [true, true, true, true], "the camera is in front of it now");
});

test("a scene comes in by the shape its key was set to (v0.4.46 row 61)", (t) => {
  if (skipReason) return t.skip(skipReason);
  const light = (name: string, [x, y]: readonly [number, number]) => Math.max(...px(frame(at(name)), x, y));
  // Near the middle the clip gives way to the camera; at the side it is still
  // black where the clip of the new scene will be.
  const [middle, side] = [[500, 100], [854, 120]] as const;
  const seen = ["dropped", "wiping", "made"].map((name) => [light(name, middle) > 180, light(name, side) > 180]);
  assert.deepEqual(seen, [[true, false], [false, false], [false, true]], "the old scene, a circle of the new one in it, the new one");
});

test("the board is told which device each input has, and a camera is mirrored on the air (v0.4.46 row 39)", (t) => {
  if (skipReason) return t.skip(skipReason);
  const as = { name: null, reason: null, asked: null, mirror: false };
  // The microphone is off, as this engine was started, and can be chosen.
  assert.deepEqual(devicesThen, [
    { ...as, input: "camera:main", device: "synthetic", state: "on", runs: true },
    { ...as, input: "mic", device: null, state: "off", runs: false, sound: { hissOff: false, tone: "natural", even: "off" } },
  ]);
  assert.equal(notConnected, "E_NOT_FOUND", "a device that is not connected is not taken");
  // The camera writes the number of its frame across its picture, sixteen
  // blocks from the left: mirrored, it reads from the right.
  const number = (f: Buffer, mirrored: boolean) =>
    Array.from({ length: 16 }, (_, i) => W * (0.125 + 0.05 * i)).reduce((n, x) => n * 2 + (px(f, Math.round(mirrored ? W - x : x), 267)[1] > 128 ? 1 : 0), 0);
  const [a, b] = [at("inFront"), at("mirrored")];
  const [there, turned] = [number(frame(a), false), number(frame(b), true)];
  assert.ok(Math.abs(turned - there - (b - a)) < 12, `frame ${there} of the camera, then ${turned}, ${b - a} frames later`);
});

test("what is hidden on the air leaves the way it was told to (v0.4.46 row 65)", (t) => {
  if (skipReason) return t.skip(skipReason);
  // At the left edge of the picture, clear of the show's logo, and in the
  // clip that the camera is in front of.
  const seen = ["inFront", "leaving", "left"].map((name) => {
    const f = frame(at(name));
    return [Math.max(...px(f, 20, 200)) > 24, Math.max(...px(f, 854, 120)) > 180];
  });
  assert.deepEqual(seen, [[true, false], [false, false], [false, true]], "the camera, then its left edge on its way over the clip, then the clip");
});

test("a clip on the air is black and white with round corners, and itself again (v0.4.46 row 66)", (t) => {
  if (skipReason) return t.skip(skipReason);
  // A colour in each corner of it: the first is outside its round corner.
  const seen = (name: string) => [[585, 40], [854, 120], [585, 420], [854, 420]].map(([x, y]) => px(frame(at(name)), x!, y!));
  const [left, grey, itself] = [seen("left"), seen("grey"), seen("itself")];
  const spread = (c: [number, number, number]) => Math.max(...c) - Math.min(...c);
  assert.ok(Math.max(...grey[0]!) < 24, `nothing is there: ${String(grey[0])}`);
  for (const c of grey.slice(1)) assert.ok(spread(c) < 10 && Math.max(...c) > 24, `no colour: ${JSON.stringify(grey)}`);
  assert.ok(left.filter((c) => spread(c) > 100).length >= 3, `coloured before: ${JSON.stringify(left)}`);
  for (const [i, c] of itself.entries()) assert.ok(c.every((v, k) => Math.abs(v - left[i]![k]!) < 16), `as before: ${JSON.stringify([left, itself])}`);
});

test("a slideshow goes on by hand on the air, then by itself, and stays on its last picture (v0.4.46 row 62)", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.deepEqual(slidesSeen, ["red", "lime", "blue"].map((c) => `view scene-trip slideshow media-${c}`), "what the board is told");
  const strongest = ["slideOne", "slideTwo", "slideThree"].map((name) => {
    const seen = px(frame(at(name)), 700, 200);
    return ["red", "green", "blue"][seen.indexOf(Math.max(...seen))];
  });
  assert.deepEqual(strongest, ["red", "green", "blue"]);
});

test("a picture is over the host's shoulder in a frame, its headline changes there, and it goes full screen (v0.4.46 row 69)", (t) => {
  if (skipReason) return t.skip(skipReason);
  const seen = ["shoulder", "newWords", "allOfIt"].map((name) => frame(at(name)));
  /** How much of a part of the recording is of one colour: the picture is lime, its band blue, its edge red. */
  type Part = [number, number, number, number];
  const part = ([x, y, w, h]: Part, is: (x: number, y: number) => boolean) => {
    const [across, down] = [Math.round(w * W), Math.round(h * H)];
    let n = 0;
    for (let j = 0; j < down; j++) {
      for (let i = 0; i < across; i++) if (is(Math.round(x * W) + i, Math.round(y * H) + j)) n++;
    }
    return n / (across * down);
  };
  const much = (f: Buffer, colour: 0 | 1 | 2, of: Part = [0, 0, 1, 1]) => part(of, (x, y) => px(f, x, y).every((v, k) => (k === colour ? v > 170 : v < 90)));
  const box: Part = [0.5, 0.2, 0.4, 0.5];
  for (const f of seen.slice(0, 2)) {
    assert.ok(much(f, 1, box) > 0.4 && much(f, 2, box) > 0.05 && much(f, 0, box) > 0.01, `its picture, its band and its edge: ${([1, 2, 0] as const).map((c) => much(f, c, box)).join()}`);
    assert.equal(much(f, 1, [0, 0.15, 0.48, 0.7]), 0, "the host beside it");
  }
  const words = part(box, (x, y) => px(seen[0]!, x, y).reduce((sum, v, k) => sum + Math.abs(v - px(seen[1]!, x, y)[k]!), 0) > 120);
  assert.ok(words > 0.003 && words < 0.2, `its words are others and no more than they: ${words}`);
  assert.ok(much(seen[2]!, 1) > 0.5 && much(seen[2]!, 1, [0.05, 0.3, 0.4, 0.2]) > 0.9, `all of the screen: ${much(seen[2]!, 1)}`);
});

test("a table dropped in is a chart over the host's shoulder, and a MOVE takes it over the whole screen (v0.4.46 row 70)", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.deepEqual(chartLines, ["Calling", "Cargo"]);
  // Each has a colour of its own in both, the first blue.
  const orange = ([r, g, b]: [number, number, number]) => r > g + 50 && r > b + 80;
  const blue = ([r, g, b]: [number, number, number]) => b > r + 80 && b > g + 40;
  /** How many of the columns from `x` on, `w` wide, have some of a colour in them. */
  const across = (f: Buffer, is: typeof blue, x: number, w: number) => {
    let n = 0;
    for (let i = Math.round(x * W); i < Math.round((x + w) * W); i++) {
      for (let y = Math.round(0.16 * H); y < Math.round(0.74 * H); y++) {
        if (is(px(f, i, y))) {
          n++;
          break;
        }
      }
    }
    return n / Math.round(w * W);
  };
  const [panels, together] = [frame(at("panels")), frame(at("together"))];
  const [left, right] = [across(panels, blue, 0.5, 0.225), across(panels, orange, 0.725, 0.225)];
  assert.ok(left > 0.5 && right > 0.5, `its lines side by side in the box: ${left}, ${right}`);
  assert.ok(across(panels, orange, 0.5, 0.225) + across(panels, blue, 0.725, 0.225) < 0.05, "each in its own panel");
  assert.ok(across(together, orange, 0.1, 0.8) > 0.85 && across(together, blue, 0.1, 0.8) > 0.85, `both over the whole screen: ${[orange, blue].map((c) => across(together, c, 0.1, 0.8)).join()}`);
});

test("a show without two of its files is started all the same, and airs them once they are found (v0.4.46 row 44)", (t) => {
  if (skipReason) return t.skip(skipReason);
  const { start, ...rest } = without as { start?: { code: string; message: string } };
  assert.equal(start?.code, "E_FORBIDDEN_STATE", "START says it first");
  assert.match(start.message, /^close_clip\.mp4 is missing; whoosh\.m4a is missing/);
  assert.deepEqual(rest, {
    clip: "E_ASSET_MISSING",
    sound: "E_ASSET_MISSING",
    found: [["close_clip", "Goodbye", "ready"], ["whoosh", "Whoosh", "ready"]],
  });
  // The closing clip's gold line, across its foot.
  const f = frame(at("C2"));
  for (const x of [100, 480, 860]) assert.ok(gold(px(f, x, 488)), `the clip that was found: ${String(px(f, x, 488))} at ${x}`);
  const before = px(frame(at("inFront")), 480, 488);
  assert.ok(!gold(before), `and nothing else of the show is gold there: ${String(before)}`);
});

test("with every graphic hidden the picture is back to the clean loop", (t) => {
  if (skipReason) return t.skip(skipReason);
  const clean = at("clean");
  const n = changed(frame(at("clean2", clean)), frame(clean));
  assert.ok(n < 2000, `${n} pixels still differ after every hide`);
});

test("the ticker scrolls", (t) => {
  if (skipReason) return t.skip(skipReason);
  const n = at("clean");
  const a = frame(n);
  const b = frame(n + 10);
  let moved = 0;
  for (let y = Math.ceil(H * 0.93); y < H; y++) {
    for (let x = 0; x < W; x++) {
      const i = (y * W + x) * 3;
      if (Math.abs(a[i]! - b[i]!) + Math.abs(a[i + 1]! - b[i + 1]!) + Math.abs(a[i + 2]! - b[i + 2]!) > 90) moved++;
    }
  }
  assert.ok(moved > 300, `the ticker band changed in ${moved} pixels over 10 frames`);
});

test("the ticker reads a feed: what it says next comes on behind what is on, and what is breaking goes alone (v0.4.46 row 71)", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.deepEqual(tickerSaid, ["Lighthouse open again", "Storm closes the coast road until Friday", "New ferry makes its first crossing"]);
  const top = Math.ceil(H * 0.94), end = Math.floor(H * 0.985);
  /** How far the band has gone to the left from `a` to `b`: where the one lies best over the other. */
  const gone = (a: Buffer, b: Buffer, most: number): number => {
    let best = { by: -1, off: Infinity };
    for (let by = 0; by <= most; by++) {
      let off = 0;
      for (let y = top; y < end; y += 2) for (let x = 0; x < W - most; x++) off += Math.abs(a[(y * W + x + by) * 3 + 1]! - b[(y * W + x) * 3 + 1]!);
      if (off < best.off) best = { by, off };
    }
    return best.by;
  };
  // Two of these pixels a frame, over the second in which the headline came:
  // what is breaking comes after it, and goes alone. A frame that did not get
  // out in time is an older one in its place, behind the others by as much as
  // the Mac stood still, and those after it are where they belong. So each is
  // measured from the first; those that are farthest are in time, and there
  // are some of them before the news and after it. Words that began again, or
  // went over some, would be on another line from there on.
  const n = at("news");
  const first = frame(n);
  const off = Array.from({ length: 15 }, (_, i) => (i + 1) * 2).map((k) => gone(first, frame(n + k), k * 2 + 40) - k * 2);
  const inTime = (some: number[]) => some.filter((px) => px >= Math.max(...off) - 2).length;
  const said = `the words go on evenly as the news comes in: ${off.join(" ")} pixels off`;
  t.diagnostic(`live show: ${said}`);
  assert.ok([off.slice(0, 7), off.slice(-7)].every((half) => inTime(half) >= 2), said);
  const red = (f: Buffer) => {
    let is = 0;
    for (let y = top; y < end; y++) for (let x = 0; x < W; x++) { const i = (y * W + x) * 3; if (f[i]! > 170 && f[i + 1]! < 36) is++; }
    return is;
  };
  const [before, breaking] = [red(frame(n)), red(frame(at("tickerBreaking")))];
  assert.ok(before < 100 && breaking > 1000, `the red word is there with what is breaking: ${before}, then ${breaking} pixels`);
});

test("what was done once while the show watched is done again by one press (v0.4.46 row 72)", (t) => {
  if (skipReason) return t.skip(skipReason);
  assert.deepEqual([routineDid?.steps.map(({ command, payload }) => [command, payload]), routineDid?.stopped], [[
    ["graphic.show", { templateId: "tpl_name", fields: { name: "One Press", role: "Two things" } }],
    ["graphic.hide", { templateId: "tpl_name" }],
  ], null]);
  const pause = routineDid!.steps[1]!.afterMs ?? 0;
  assert.ok(pause >= 2000 && pause <= 3000, `it waits as the hand did: ${pause} ms`);
  const clean = at("clean");
  const off = (name: string) => changed(frame(at(name, clean)), frame(clean));
  const [before, during, after] = [off("beforeRoutine"), off("routine"), off("afterRoutine")];
  assert.ok(before < 2000 && after < 2000 && during > 5000, `the name is there while the routine has it up: ${before}, ${during}, ${after} pixels`);
});

test("the show's dropped-frame record (AC-5): closed at show.stop, one engine, and the frozen engine's drops are in it", (t) => {
  if (skipReason) return t.skip(skipReason);
  const files = readdirSync(showRecordDir).filter((f) => f.endsWith(".json"));
  assert.equal(files.length, 1, `one show, one record: ${JSON.stringify(files)}`);
  const rec = JSON.parse(readFileSync(join(showRecordDir, files[0]!), "utf8")) as {
    ended: string | null;
    dropped: number;
    droppedAtStart: number | null;
    droppedAtEnd: number | null;
    engineInstances: unknown[];
    reports: number;
    notProven: string[];
    summary: string;
  };
  assert.equal(rec.ended, "show.stop");
  assert.equal(rec.engineInstances.length, 1, "one engine throughout");
  assert.equal(rec.dropped, rec.droppedAtEnd! - rec.droppedAtStart!);
  // FREEZE_MS at 30 fps is 12 frames the loop never drew; half of them, at least.
  assert.ok(rec.dropped >= 6, `the freeze's drops are counted: ${rec.summary}`);
  assert.ok(rec.reports >= 20, `the engine reported through the show (${rec.reports})`);
  assert.ok(rec.notProven.every((w) => w.startsWith("telemetry-gap")), `nothing but a slow report leaves it unproven: ${rec.summary}`);
});
