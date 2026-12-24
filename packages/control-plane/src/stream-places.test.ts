//! Where the stream goes (SPEC v0.4.46 row 42): `stream-places.ts`, and
//! `stream.place.set` through the server.

import { test, afterEach } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { Chat } from "./chat.js";
import { buildRegistry, dispatch, roleAllowed, type DispatchDeps } from "./dispatch.js";
import { indexPackage } from "./package.js";
import { MockRenderBridge } from "./render-bridge.js";
import { createControlPlaneServer, type ControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { StreamPlaces } from "./stream-places.js";
import { streamHost } from "./stream-url.js";
import { tempDir } from "./test-tmp.js";

const KEY = "live_123456789_abcdefghijklmnopqrstuvwxyz";
const code = (c: string, says?: RegExp) => (e: { code?: string; message?: string }) => {
  assert.equal(e.code, c, e.message);
  assert.ok(!String(e.message).includes(KEY), "a refusal does not show the key");
  if (says) assert.match(String(e.message), says);
  return true;
};
const kept = (): string => join(tempDir("nbe-stream-places-"), "sub", "places.json");

// ---- the store ----

test("with nothing set there are three places, all off, and the stream goes to none of them", () => {
  const p = new StreamPlaces(kept());
  assert.deepEqual(p.view(), [
    { place: "youtube", on: false, ready: false },
    { place: "twitch", on: false, ready: false },
    { place: "custom", on: false, ready: false },
  ]);
  assert.equal(p.targets(), null);
});

test("each platform's key goes to its own secure server, at the most video that all of them take", () => {
  const p = new StreamPlaces(kept());
  p.set({ place: "youtube", key: ` ${KEY}\n`, on: true });
  assert.deepEqual(p.targets(), { places: [{ id: "youtube", url: `rtmps://a.rtmps.youtube.com:443/live2/${KEY}` }], maxVideoKbps: 51_000 });
  p.set({ place: "twitch", key: "t1", on: true });
  p.set({ place: "custom", url: "rtmp://studio.example:1936/live/", key: "own", on: true });
  assert.deepEqual(p.targets(), {
    places: [
      { id: "youtube", url: `rtmps://a.rtmps.youtube.com:443/live2/${KEY}` },
      { id: "twitch", url: "rtmps://ingest.global-contribute.live-video.net/app/t1" },
      { id: "custom", url: "rtmp://studio.example:1936/live/own" },
    ],
    maxVideoKbps: 6_000,
  });
  p.set({ place: "twitch", on: false });
  assert.equal(p.targets()!.maxVideoKbps, 51_000, "one that is off holds nobody back");
  p.set({ place: "youtube", on: false });
  assert.deepEqual(p.targets(), { places: [{ id: "custom", url: "rtmp://studio.example:1936/live/own" }] }, "its own server has no limit known here");
});

test("what is shown never has a key in it, wherever the operator put it", () => {
  const p = new StreamPlaces(kept());
  p.set({ place: "youtube", key: KEY, on: true });
  p.set({ place: "custom", url: `rtmps://studio.example:443/live/${KEY}`, on: true });
  assert.deepEqual(p.view(), [
    { place: "youtube", on: true, ready: true },
    { place: "twitch", on: false, ready: false },
    { place: "custom", on: true, ready: true, host: "studio.example" },
  ]);
});

test("they are kept for the next run, in a file that only its owner may read", () => {
  const file = kept();
  new StreamPlaces(file).set({ place: "youtube", key: KEY, on: true });
  assert.equal(statSync(file).mode & 0o777, 0o600);
  assert.equal(statSync(join(file, "..")).mode & 0o777, 0o700);
  assert.ok(!existsSync(`${file}.new`));
  chmodSync(file, 0o644);
  const again = new StreamPlaces(file);
  assert.equal(again.targets()!.places[0]!.url, `rtmps://a.rtmps.youtube.com:443/live2/${KEY}`);
  assert.equal(statSync(file).mode & 0o777, 0o600, "shut again");
  again.set({ place: "youtube", on: false });
  assert.deepEqual(new StreamPlaces(file).view()[0], { place: "youtube", on: false, ready: true }, "off, and the key still there");
});

test("a damaged file is said, without what is in it, and does not stop the show", () => {
  const file = join(tempDir("nbe-stream-places-"), "places.json");
  for (const text of [`{"youtube":{"key":"${KEY}"`, "null", `["${KEY}"]`, `{"youtube":7,"twitch":{"key":7,"on":"yes"}}`]) {
    writeFileSync(file, text, { mode: 0o600 });
    const said: string[] = [];
    const p = new StreamPlaces(file, null, (m) => said.push(m));
    assert.equal(p.targets(), null, text);
    assert.ok(said.every((m) => !m.includes(KEY)), text);
  }
});

test("one that cannot be kept is refused, and the ones there stay as they were", () => {
  const file = join(tempDir("nbe-stream-places-"), "a-file");
  writeFileSync(file, "");
  const p = new StreamPlaces(join(file, "places.json"));
  assert.throws(() => p.set({ place: "youtube", key: KEY, on: true }), code("E_DISK"));
  assert.equal(p.targets(), null);
});

test("no key, no stream there: it cannot be on without one, and goes off with it", () => {
  const p = new StreamPlaces(kept());
  assert.throws(() => p.set({ place: "twitch", on: true }), code("E_FORBIDDEN_STATE", /no stream key/));
  assert.throws(() => p.set({ place: "custom", on: true }), code("E_FORBIDDEN_STATE", /no address/));
  p.set({ place: "twitch", key: KEY, on: true });
  p.set({ place: "twitch", key: "" });
  assert.deepEqual(p.view()[1], { place: "twitch", on: false, ready: false });
  p.set({ place: "twitch", key: KEY });
  assert.deepEqual(p.view()[1], { place: "twitch", on: false, ready: true }, "a key alone does not go live");
  p.set({ place: "custom", url: "rtmp://studio.example/live" });
  assert.deepEqual(p.view()[2], { place: "custom", on: false, ready: false, }, "a server and no key yet");
});

test("what is not a key or not an address is refused in plain words", () => {
  const p = new StreamPlaces(kept());
  for (const key of [`${KEY} x`, `rtmp://a.example/live/${KEY}`]) {
    assert.throws(() => p.set({ place: "youtube", key }), code("E_BAD_PAYLOAD", /paste the key alone/));
  }
  assert.throws(() => p.set({ place: "youtube", url: "rtmp://a.example/live" }), code("E_BAD_PAYLOAD"));
  assert.throws(() => p.set({ place: "custom", key: KEY }), code("E_BAD_PAYLOAD", /address of its server/));
  for (const url of [KEY, `https://a.example/live/${KEY}`, "rtmp://a.example", `rtmp://me:${KEY}@a.example/live`, "rtmp://a.example:99999/live", "rtmp://a.example/li ve"]) {
    assert.throws(() => p.set({ place: "custom", url }), code("E_BAD_PAYLOAD"), url);
  }
  assert.equal(p.targets(), null);
});

test("the address the render node would dial, and no other, names a server", () => {
  for (const [target, host] of [
    ["rtmp://a.example/live/k", "a.example"],
    ["RTMPS://a.example:443/live2/k?backup=1", "a.example"],
    ["rtmp://127.0.0.1:1935/live/a/b", "127.0.0.1"],
    ["rtmp://a.example/live", null],
    ["rtmp://a.example/live/", null],
    ["rtmp:///live/k", null],
    ["rtmp://a.example:x/live/k", null],
    ["rtmp://a.example:65536/live/k", null],
    ["rtmp://me@a.example/live/k", null],
    ["http://a.example/live/k", null],
  ] as const) {
    assert.equal(streamHost(target), host, target);
  }
});

test("another address does not get the last one's key", () => {
  const p = new StreamPlaces(kept());
  p.set({ place: "custom", url: "rtmp://mine.example/live", key: KEY, on: true });
  p.set({ place: "custom", url: "rtmp://mine.example/live" });
  assert.equal(p.targets()?.places[0]!.url, `rtmp://mine.example/live/${KEY}`, "the same one keeps it");
  p.set({ place: "custom", url: "rtmp://other.example/live" });
  assert.equal(p.targets(), null, "off until it has its own");
  assert.throws(() => p.set({ place: "custom", on: true }), code("E_FORBIDDEN_STATE"));
  p.set({ place: "custom", url: "rtmp://third.example/live/inside", on: true });
  assert.equal(p.targets()?.places[0]!.url, "rtmp://third.example/live/inside");
  p.set({ place: "custom", url: "rtmp://mine.example/live", key: "new", on: true });
  assert.equal(p.targets()?.places[0]!.url, "rtmp://mine.example/live/new");
});

test("the key file is the custom place, on, until one is set on the board", () => {
  const urlFile = join(tempDir("nbe-stream-url-"), "stream-url");
  const said: string[] = [];
  const file = kept();
  const p = new StreamPlaces(file, urlFile, (m) => said.push(m));
  assert.equal(p.targets(), null);
  p.view();
  assert.equal(said.length, 1, "once, not at every look");
  writeFileSync(urlFile, `rtmps://file.example/app/${KEY}\n`, { mode: 0o600 });
  assert.deepEqual(p.targets(), { places: [{ id: "custom", url: `rtmps://file.example/app/${KEY}` }] }, "read at each start");
  assert.deepEqual(p.view()[2], { place: "custom", on: true, ready: true, host: "file.example" });
  p.set({ place: "custom", on: false });
  assert.equal(p.targets(), null);
  assert.ok(!readFileSync(file, "utf8").includes(KEY), "the file's key is not copied");
  p.set({ place: "custom", url: "rtmp://board.example/live/own", on: true });
  assert.equal(p.targets()!.places[0]!.url, "rtmp://board.example/live/own");
});

test("a stream that runs keeps one place, and says to end it instead", () => {
  const p = new StreamPlaces(kept());
  p.set({ place: "youtube", key: KEY, on: true });
  assert.throws(() => p.set({ place: "youtube", on: false }, { keepOne: true }), code("E_FORBIDDEN_STATE", /end the stream instead/));
  assert.throws(() => p.set({ place: "youtube", key: "" }, { keepOne: true }), code("E_FORBIDDEN_STATE"));
  assert.equal(p.targets()!.places.length, 1);
  p.set({ place: "twitch", key: "t", on: true }, { keepOne: true });
  p.set({ place: "youtube", on: false }, { keepOne: true });
  assert.deepEqual(p.targets()!.places.map((x) => x.id), ["twitch"]);
});

// ---- the command ----

let server: ControlPlaneServer | null = null;
const sockets: WebSocket[] = [];
afterEach(async () => {
  for (const s of sockets.splice(0)) s.terminate();
  await server?.close();
  server = null;
});

type Json = Record<string, unknown>;
interface Desk {
  state: ControlPlaneState;
  places: StreamPlaces;
  auditPath: string;
  journal: () => string;
  send: (ws: WebSocket, command: string, payload?: Json) => Promise<Json & { status?: string; data?: Json; error?: { code: string; message: string } }>;
  board: WebSocket;
  viewer: WebSocket;
  changes: Json[];
  /** How often the chat was told that a stream began. */
  looks: () => number;
  node: () => Promise<{ seen: Json[]; close: () => void }>;
}

async function desk(): Promise<Desk> {
  const state = new ControlPlaneState();
  state.showState = "RUNNING";
  const places = new StreamPlaces(kept());
  const auditPath = join(tempDir("nbe-stream-places-audit-"), "audit.jsonl");
  let looks = 0;
  const chat = new Chat(null, () => ({ close: () => {}, look: () => (looks += 1) }));
  chat.set("youtube", "@somebody", "AKEY");
  server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { o: "operator", v: "monitor", r: "render" } },
    audit: new AuditLog(auditPath),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
    commandOutcomeWaitMs: 300,
    streamPlaces: places,
    chat,
  });
  const open = async (token: string, role: string): Promise<WebSocket> => {
    const ws = new WebSocket(`ws://127.0.0.1:${server!.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${token}`, "x-nbe-role": role } });
    sockets.push(ws);
    await new Promise<void>((res, rej) => (ws.once("open", () => res()), ws.once("error", rej)));
    return ws;
  };
  const board = await open("o", "operator");
  const changes: Json[] = [];
  board.on("message", (b: Buffer) => {
    const m = JSON.parse(b.toString("utf8")) as Json;
    if (m["kind"] === "stateChange") changes.push(m);
  });
  return {
    state,
    places,
    auditPath,
    journal: () => JSON.stringify([state.showStateView(), state.resyncSnapshot(0)]),
    board,
    viewer: await open("v", "monitor"),
    changes,
    looks: () => looks,
    send: (ws, command, payload = {}) => {
      const id = randomUUID();
      return new Promise((resolve) => {
        const on = (b: Buffer): void => {
          const m = JSON.parse(b.toString("utf8")) as Json;
          if (m["requestId"] !== id) return;
          ws.off("message", on);
          resolve(m);
        };
        ws.on("message", on);
        ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
      });
    },
    node: async () => {
      const ws = await open("r", "render");
      const seen: Json[] = [];
      ws.on("message", (b: Buffer) => {
        const d = JSON.parse(b.toString("utf8")) as Json;
        if (d["kind"] !== "directive") return;
        seen.push(d);
        ws.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: d["stateVersion"] }));
      });
      await new Promise((r) => setTimeout(r, 50));
      return { seen, close: () => ws.terminate() };
    },
  };
}
const of = (seen: Json[], command: string): Json[] => seen.filter((d) => d["command"] === command).map((d) => d["payload"] as Json);

test("set before anything runs, then started: the render node is told where, and nobody else is told the key", async () => {
  const d = await desk();
  assert.equal((await d.send(d.board, "stream.place.set", { place: "youtube", key: KEY, on: true })).status, "ok", "with no render node");
  assert.equal(d.state.streamState, "idle", "a key does not go live");
  const node = await d.node();
  assert.equal(d.looks(), 0);
  assert.equal((await d.send(d.board, "stream.start")).status, "ok");
  assert.equal(d.looks(), 1, "with the stream begins YouTube's chat (row 48)");
  assert.deepEqual(of(node.seen, "stream.start").at(-1), {
    places: [{ id: "youtube", url: `rtmps://a.rtmps.youtube.com:443/live2/${KEY}` }],
    maxVideoKbps: 51_000,
  });
  const shown = await d.send(d.board, "show.getState");
  assert.deepEqual((shown.data!["streamPlaces"] as Json[])[0], { place: "youtube", on: true, ready: true });
  assert.equal((await d.send(d.viewer, "show.getState")).data!["streamPlaces"], undefined, "a viewer is not told where");
  for (const [where, text] of [
    ["the board's state", JSON.stringify(shown)],
    ["the state that is kept and sent again", d.journal()],
    ["the audit log", readFileSync(d.auditPath, "utf8")],
    ["the changes", JSON.stringify(d.changes)],
  ] as const) {
    assert.ok(!text.includes(KEY), where);
  }
  assert.ok(readFileSync(d.auditPath, "utf8").includes("stream.place.set"), "that it was set is on record");
});

test("while it runs, a place comes and goes, and what changes nothing says nothing", async () => {
  const d = await desk();
  d.places.set({ place: "youtube", key: "y", on: true });
  d.places.set({ place: "twitch", key: "t" });
  const node = await d.node();
  await d.send(d.board, "stream.start");
  assert.equal((await d.send(d.board, "stream.place.set", { place: "twitch", on: true })).status, "ok");
  assert.deepEqual(of(node.seen, "stream.place.set").at(-1), {
    places: [
      { id: "youtube", url: "rtmps://a.rtmps.youtube.com:443/live2/y" },
      { id: "twitch", url: "rtmps://ingest.global-contribute.live-video.net/app/t" },
    ],
    maxVideoKbps: 6_000,
  });
  await d.send(d.board, "stream.place.set", { place: "youtube", on: false });
  assert.deepEqual((of(node.seen, "stream.place.set").at(-1)!["places"] as Json[]).map((p) => p["id"]), ["twitch"]);
  const said = of(node.seen, "stream.place.set").length;
  await d.send(d.board, "stream.place.set", { place: "youtube", key: "another" });
  await d.send(d.board, "stream.place.set", { place: "twitch", on: true });
  assert.equal(of(node.seen, "stream.place.set").length, said, "neither touches the stream");
  const last = await d.send(d.board, "stream.place.set", { place: "twitch", on: false });
  assert.equal(last.error?.code, "E_FORBIDDEN_STATE");
  assert.ok(d.places.view()[1]!.on);
  await d.send(d.board, "stream.stop");
  assert.equal((await d.send(d.board, "stream.place.set", { place: "twitch", on: false })).status, "ok", "once it is over");
});

test("with no place on, the board can say where the stream would go: the show's own address, by its server alone", async () => {
  const d = await desk();
  const own = async () => (await d.send(d.board, "show.getState")).data!["streamOwn"];
  assert.equal(await own(), null, "no show");
  for (const [url, is] of [
    ["rtmp://127.0.0.1:1935/live/show", { host: "127.0.0.1", thisMac: true }],
    [`rtmps://live.example.com/app/${KEY}`, { host: "live.example.com", thisMac: false }],
    // Blank to the render node, and not here.
    [`\u0085rtmp://live.example.com/app/${KEY}`, { host: "unreadable", thisMac: false }],
    [undefined, null],
    ["  ", null],
  ] as const) {
    const dir = tempDir("nbe-stream-own-");
    mkdirSync(join(dir, "media"));
    writeFileSync(join(dir, "media/slate.png"), "png");
    writeFileSync(
      join(dir, "manifest.json"),
      JSON.stringify({
        manifestVersion: "0.4",
        network: { id: "n", name: "T" },
        show: {
          id: "s",
          title: "T",
          video: { width: 1920, height: 1080, frameRate: 30, colorSpace: "rec709" },
          audio: { sampleRate: 48000, loudnessTargetLufs: -16, truePeakDbtp: -1.5 },
          fallbackAssetId: "slate",
          ...(url !== undefined && { outputs: { stream: { url } } }),
        },
        assets: [{ id: "slate", kind: "image", source: "media/slate.png" }],
        scenes: [{ id: "SCN", elements: [] }],
        rundown: { id: "R", items: [{ id: "A1", kind: "sceneRef", sceneRef: "SCN" }] },
      }),
    );
    d.state.loadPackage(indexPackage(dir));
    assert.deepEqual(await own(), is);
    assert.ok(!JSON.stringify(await d.send(d.board, "show.getState")).includes(KEY));
  }
  assert.equal((await d.send(d.viewer, "show.getState")).data!["streamOwn"], undefined);
});

test("with the render node away, a live stream's places are not changed behind its back", async () => {
  const d = await desk();
  d.places.set({ place: "youtube", key: "y", on: true });
  d.places.set({ place: "twitch", key: "t" });
  const node = await d.node();
  await d.send(d.board, "stream.start");
  node.close();
  await new Promise((r) => setTimeout(r, 50));
  assert.equal((await d.send(d.board, "stream.place.set", { place: "twitch", on: true })).error?.code, "E_ENGINE");
  assert.ok(!d.places.view()[1]!.on, "the board says what is so");
});

test("a show may start the stream, and never says where it goes", async () => {
  // A show can come from anyone, and it brings its rules with it.
  const state = new ControlPlaneState();
  state.showState = "RUNNING";
  const bridge = new MockRenderBridge();
  const streamPlaces = new StreamPlaces(null);
  streamPlaces.set({ place: "youtube", key: "y", on: true });
  const deps: DispatchDeps = { state, bridge, streamPlaces, persistence: { onDirty: () => {}, flushNow: () => {} } };
  const run = (byRule: boolean) => (command: string, payload: Json) =>
    dispatch(deps, buildRegistry(deps), { connectionId: "c1", role: "admin", byRule, envelope: { v: "0.3", id: randomUUID(), command, payload } });
  const [rule, hand] = [run(true), run(false)];
  await assert.rejects(rule("stream.place.set", { place: "custom", url: "rtmp://elsewhere.example/live/k", on: true }), code("E_AUTH"));
  await assert.rejects(rule("stream.start", { url: "rtmp://elsewhere.example/live/k" }), code("E_AUTH"));
  assert.equal(state.streamState, "idle");
  await rule("stream.start", {});
  assert.deepEqual((bridge.drain().at(-1)!.payload["places"] as Json[]).map((p) => p["id"]), ["youtube"], "to the operator's own places");
  // With no place on it would go where the show says: only on this Mac,
  // whoever starts it. The board's own key and one of the show's are alike.
  streamPlaces.set({ place: "youtube", on: false });
  for (const start of [rule, hand]) {
    for (const [streamOwn, goes] of [
      [{ host: "live.example.com", thisMac: false }, false],
      [{ host: "127.0.0.1", thisMac: true }, true],
    ] as const) {
      state.streamState = "idle";
      state.pkg = { streamOwn } as never;
      if (goes) await start("stream.start", {});
      else await assert.rejects(start("stream.start", {}), code("E_FORBIDDEN_STATE", /live\.example\.com.*switch a place on/));
      assert.equal(state.streamState, goes ? "live" : "idle");
    }
  }
  state.streamState = "idle";
  state.pkg = { streamOwn: { host: "live.example.com", thisMac: false } } as never;
  await hand("stream.start", { url: "rtmp://live.example.com/app/k" });
  assert.equal(state.streamState, "live", "the operator may name it");
});

test("only the operator says where the stream goes, and every board hears of it", async () => {
  const d = await desk();
  for (const role of ["monitor", "render"]) assert.ok(!roleAllowed(role as never, "stream.place.set"), role);
  assert.equal((await d.send(d.viewer, "stream.place.set", { place: "twitch", key: KEY })).error?.code, "E_AUTH");
  await d.send(d.board, "stream.place.set", { place: "twitch", key: KEY });
  await new Promise((r) => setTimeout(r, 50));
  assert.ok(JSON.stringify(d.changes).includes("streamPlaces"), JSON.stringify(d.changes));
});
