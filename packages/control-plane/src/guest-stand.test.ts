//! SPEC v0.4.46 row 93, §9.6.1: a guest's page says where they stand (seen,
//! next, heard, muted by the show, talked to) and what the operator wrote to
//! them. It asks, and is answered when that changes.

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { createContext, runInContext } from "node:vm";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { StandWatch, type Stand } from "./guest-stand.js";
import type { RecordTakeLine } from "./protocol.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState, type PackageInfo } from "./state.js";
import { tempDir } from "./test-tmp.js";

const NOWHERE: Stand = { air: false, next: false, heard: false, muted: false, talk: false, recorded: false, message: null };

/** HOST has nobody but the host; TWO has g1 beside them. */
function show(): PackageInfo {
  const host = { id: "cam", kind: "camera", cameraId: "main", z: 0 };
  const g1 = { id: "g", kind: "guest", guestId: "g1", z: 1, transform: { x: 0.5, y: 0.2, w: 0.45, h: 0.45 } };
  const scenes = new Map([
    ["S_HOST", { elements: [host] }],
    ["S_TWO", { elements: [host, g1] }],
  ]);
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: undefined,
    items: new Map(["HOST", "TWO"].map((id) => [id, { id, kind: "sceneRef", sceneRef: `S_${id}` }])),
    sequences: new Set(["R"]),
    scenes,
    elements: new Map<string, object>([[host.id, host], [g1.id, g1]]),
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
    transitionPresets: new Map(),
    fallbackAssetId: undefined,
  } as unknown as PackageInfo;
}

async function desk(t: { after: (fn: () => unknown) => void }) {
  const state = new ControlPlaneState();
  state.loadPackage(show());
  const ADMIN = `a-${randomUUID()}`;
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin" } },
    audit: new AuditLog(join(tempDir("nbe-stand-audit-"), "audit.jsonl")),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    acceptCommandsWithoutRenderNode: true,
    guestListen: { host: "127.0.0.1", port: 0 },
  });
  const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${ADMIN}`, "x-nbe-role": "admin" } });
  await new Promise<void>((r, j) => {
    ws.once("open", () => r());
    ws.once("error", j);
  });
  t.after(async () => {
    ws.terminate();
    await server.close();
  });
  const run = async (command: string, payload: Record<string, unknown> = {}): Promise<Record<string, unknown>> => {
    const id = randomUUID();
    const reply = new Promise<Record<string, unknown>>((resolve) => {
      const on = (raw: Buffer): void => {
        const msg = JSON.parse(raw.toString("utf8")) as Record<string, unknown>;
        if (msg["requestId"] !== id) return;
        ws.off("message", on);
        resolve(msg);
      };
      ws.on("message", on);
    });
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
    const r = await reply;
    assert.equal(r["status"], "ok", `${command}: ${JSON.stringify(r)}`);
    return (r["data"] ?? {}) as Record<string, unknown>;
  };
  const ask = (token: string | null, was?: string, guestId = "g1") =>
    fetch(`http://127.0.0.1:${server.guestPort}/nbe/v0.3/guest/${guestId}/stand${was === undefined ? "" : `?was=${was}`}`, {
      headers: token === null ? {} : { authorization: `Bearer ${token}` },
    });
  /** An invite, and the media server's word that its guest has called with it. */
  const invited = async (guestId = "g1"): Promise<string> => {
    await run("guest.connect", { guestId, whipUrl: `http://127.0.0.1:8889/${guestId}/whip`, displayName: "Ana" });
    const { token } = await run("guest.link", { guestId });
    return token as string;
  };
  const calls = (token: string, guestId = "g1", ip = "127.0.0.1") => assert.equal(state.guestLinks.admit(token, guestId, ip, randomUUID()).ok, true);
  const status = async () => (await fetch(`http://127.0.0.1:${server.port}/nbe/v0.3/status`)).text();
  return { state, run, ask, invited, calls, status };
}

type Told = Stand & { tag: string };

test("a guest's page hears it when they are next, on the air, muted, talked to and written to", async (t) => {
  const { state, run, ask, invited, calls, status } = await desk(t);
  await run("view.cut", { itemRef: "HOST" });
  const token = await invited();
  calls(token);
  let now = (await (await ask(token)).json()) as Told;
  const says = (over: Partial<Stand>) => {
    const { tag: _, ...stand } = now;
    assert.deepEqual(stand, { ...NOWHERE, ...over });
  };
  says({});
  /** What a page that knows `now` is told after `change`. */
  const after = async (change: () => Promise<unknown>) => {
    const answer = ask(token, now.tag);
    assert.equal(await Promise.race([answer.then(() => "answered"), sleep(60, "waits")]), "waits", "nothing has changed yet");
    await change();
    now = (await (await answer).json()) as Told;
  };
  await after(() => run("preview.set", { itemRef: "TWO" }));
  says({ next: true });
  await after(() => run("view.take", { transition: "cut" }));
  says({ air: true, heard: true });
  await after(() => run("guest.mute", { guestId: "g1", muted: true }));
  says({ air: true, muted: true });
  await after(() => run("guest.mute", { guestId: "g1", muted: false }));
  await after(() => run("audio.talkback", { on: true, guestId: "g1" }));
  says({ air: true, heard: true, talk: true });
  await after(() => run("audio.talkback", { on: false }));
  await after(() => run("guest.message", { guestId: "g1", text: "  Wrap up,\nplease " }));
  says({ air: true, heard: true, message: "Wrap up, please" });
  assert.equal((state.statusSnapshot()["guests"] as Array<{ message: string | null }>)[0]!.message, "Wrap up, please", "the board says it too");
  assert.match(await status(), /"guestId":"g1"/);
  assert.doesNotMatch(await status(), /Wrap up/, "what anybody on this Mac may read does not");
  await after(() => run("guest.message", { guestId: "g1", text: "" }));
  says({ air: true, heard: true });
  await after(() => run("view.cut", { itemRef: "HOST" }));
  says({ heard: true });
  await after(() => run("audio.bus.set", { bus: "master", muted: true }));
  says({ muted: true });
});

test("the slate and black hide a guest, whose voice goes on", async (t) => {
  const { state, run } = await desk(t);
  await run("guest.connect", { guestId: "g1", whipUrl: "http://127.0.0.1:8889/g1/whip" });
  await run("view.cut", { itemRef: "TWO" });
  assert.deepEqual(state.guestStand("g1"), { ...NOWHERE, air: true, heard: true });
  state.fallbackActive = true;
  assert.deepEqual(state.guestStand("g1"), { ...NOWHERE, heard: true });
  state.fallbackActive = false;
  state.ftbActive = true;
  assert.deepEqual(state.guestStand("g1"), { ...NOWHERE, heard: true });
  assert.deepEqual(state.guestStand("nobody"), NOWHERE);
});

test("a guest is told while a recording has them, backstage too", async (t) => {
  const { state, run, ask, invited, calls } = await desk(t);
  await run("view.cut", { itemRef: "HOST" });
  const token = await invited();
  calls(token);
  const recorded = () => state.guestStand("g1").recorded;
  assert.equal(recorded(), false);
  const answer = (await ask(token)).json() as Promise<Told>;
  const waits = ask(token, (await answer).tag);
  state.recordState = "recording";
  assert.equal(recorded(), true, "before the engine has said whose files it writes");
  assert.equal(state.guestStand("nobody").recorded, false);
  let take: RecordTakeLine = { state: "recording", reason: null, guests: [{ guestId: "g1", ended: null }] };
  state.engineStatus = () => ({ connected: true, applied: 1, outputs: { streamTransportState: "none", recordTake: take } });
  assert.equal(recorded(), true);
  // The change of anything wakes the page that waits.
  await run("preview.set", { itemRef: "TWO" });
  assert.equal(((await (await waits).json()) as Told).recorded, true);
  take = { ...take, guests: [{ guestId: "g1", ended: "the disk is short" }] };
  assert.equal(recorded(), false, "backstage, and no file of their own");
  await run("guest.backstage", { guestId: "g1", backstage: false });
  assert.equal(recorded(), true, "in the show, whose recording goes on");
  take = { state: "failed", reason: "gone", guests: take.guests! };
  assert.equal(recorded(), false);
});

test("it is told to who is in the show by their own invite, and a dropped guest is told that it is over", async (t) => {
  const { run, ask, invited, calls } = await desk(t);
  const token = await invited();
  const other = await invited("g2");
  assert.equal((await ask(null)).status, 401);
  assert.equal((await ask("junk")).status, 401);
  assert.equal((await ask(token)).status, 401, "an invite nobody has joined with");
  calls(token);
  calls(other, "g2");
  assert.equal((await ask(other)).status, 401, "another guest's");
  const elsewhere = await invited("g3");
  calls(elsewhere, "g3", "203.0.113.5");
  assert.equal((await ask(elsewhere, undefined, "g3")).status, 401, "a copy of an invite that is in use from another address");
  assert.equal((await ask(token, undefined, "nobody")).status, 404);
  const { tag } = (await (await ask(token)).json()) as Told;
  const waits = ask(token, tag);
  await sleep(60);
  const began = Date.now();
  await run("guest.disconnect", { guestId: "g1" });
  assert.equal((await waits).status, 410, "they need not find out by a call that breaks off");
  assert.ok(Date.now() - began < 5000, "at once, not when the question has waited itself out");
  assert.equal((await ask(token)).status, 410);
  assert.equal((await ask(other, undefined, "g2")).status, 200, "the other guest stays");
  // An invite withdrawn by itself: g2 stands where they stood, and is told as soon.
  const { tag: theirs } = (await (await ask(other, undefined, "g2")).json()) as Told;
  const held = ask(other, theirs, "g2");
  await sleep(60);
  const { jti } = JSON.parse(Buffer.from(other.split(".")[1]!, "base64url").toString("utf8")) as { jti: string };
  const withdrawn = Date.now();
  await run("guest.revokeLink", { jti });
  assert.equal((await held).status, 410);
  assert.ok(Date.now() - withdrawn < 5000);
});

test("a question is held until it is stale, somebody else's change leaves it, and few are held at once", async (t) => {
  // A held question's own timer keeps no process up, and here there is no server that does.
  const awake = setInterval(() => {}, 1000);
  t.after(() => clearInterval(awake));
  const stands: Record<string, Stand> = { a: { ...NOWHERE }, b: { ...NOWHERE } };
  const watch = new StandWatch((id) => stands[id]!, 40);
  const stay = () => {};
  const { tag } = await watch.ask("a", null, stay);
  const began = Date.now();
  assert.equal((await watch.ask("a", tag, stay)).tag, tag, "after a while it is answered as it is");
  assert.ok(Date.now() - began >= 38);

  const long = new StandWatch((id) => stands[id]!, 60_000);
  let answered = 0;
  const count = (p: Promise<unknown>) => void p.then(() => (answered += 1));
  count(long.ask("a", tag, stay));
  stands["b"] = { ...NOWHERE, air: true };
  long.changed();
  await sleep(5);
  assert.equal(answered, 0);
  for (let i = 0; i < 4; i++) count(long.ask("a", tag, stay));
  await sleep(5);
  assert.equal(answered, 1, "the oldest gives way");
  let leave = (): void => {};
  count(long.ask("a", tag, (then) => (leave = then)));
  leave();
  await sleep(5);
  assert.equal(answered, 3, "the next oldest, and the one who left");
  stands["a"] = { ...NOWHERE, next: true };
  long.changed();
  await sleep(5);
  assert.equal(answered, 6);
});

/** The page's own words, as the guest reads them. */
function words(): (stand: Partial<Stand>, own?: { mic?: boolean; camera?: boolean }) => { title: string; text: string; talk: string; kind: string } {
  const page = createContext({ location: { hash: "" }, sessionStorage: { getItem: () => null }, URLSearchParams, document: { getElementById: () => ({}) } });
  runInContext(readFileSync(new URL("./guest-portal/portal.js", import.meta.url), "utf8"), page);
  const say = (page as { standWords: (s: Stand, mic: boolean, camera: boolean) => { title: string; text: string; talk: string; kind: string } }).standWords;
  return (stand, { mic = true, camera = true } = {}) => say({ ...NOWHERE, ...stand }, mic, camera);
}

test("the page says whether anybody sees or hears them, never less than is so", () => {
  const say = words();
  const brief = (...of: Parameters<typeof say>) => {
    const { title, text } = say(...of);
    return `${title}: ${text}`;
  };
  assert.equal(brief({}), "BACKSTAGE: Nobody hears you yet. You hear the show.");
  assert.equal(brief({ next: true }), "STAND BY: You may be next. Nobody hears you yet.");
  assert.equal(brief({ air: true, heard: true }), "YOU ARE ON THE AIR: The viewers see and hear you.");
  assert.equal(brief({ air: true, heard: true }, { camera: false }), "YOU ARE ON THE AIR: The viewers see your name and hear you.");
  assert.equal(brief({ air: true, muted: true }), "YOU ARE ON THE AIR: The viewers see you. The show has muted you: they do not hear you.");
  assert.equal(brief({ air: true, heard: true }, { mic: false }), "YOU ARE ON THE AIR: The viewers see you. You have muted yourself: they do not hear you.");
  assert.equal(brief({ heard: true }), "THE VIEWERS HEAR YOU: They do not see you now.");
  assert.equal(brief({ heard: true, next: true }), "THE VIEWERS HEAR YOU: They do not see you yet: you may be next.");
  assert.equal(brief({ heard: true }, { mic: false }), "YOU ARE IN THE SHOW: You have muted yourself: nobody hears you.");
  assert.equal(brief({ muted: true }), "BACKSTAGE: Nobody hears you. You hear the show.");
  // Who answers the operator aloud must know who else hears it.
  assert.equal(say({}).talk, "");
  assert.equal(say({ talk: true }).talk, "The show is talking to you alone. Only the show hears your answer.");
  assert.equal(say({ talk: true, air: true, heard: true }).talk, "The show is talking to you alone. The viewers still hear what you say.");
  assert.equal(say({ talk: true, heard: true }, { mic: false }).talk, "The show is talking to you alone. You have muted yourself: unmute to answer.");
  assert.deepEqual([say({}), say({ next: true }), say({ heard: true }), say({ air: true })].map((w) => w.kind), ["", "next", "air", "air"]);
});

/** The page's own script through a call, on as much of a browser as it asks for. */
function pageOf(answers: (path: string) => Promise<{ status: number; body?: unknown }>) {
  type El = { hidden: boolean; textContent: string; className: string; press: () => void; [k: string]: unknown };
  const els = new Map<string, El>();
  const element = (hidden: boolean): El => {
    const on: Array<() => void> = [];
    return {
      hidden, textContent: "", className: "", value: "", options: [], style: {},
      classList: { add() {}, remove() {} }, append() {}, replaceChildren() {}, querySelector: () => element(false),
      addEventListener: (_: string, f: () => void) => on.push(f), press: () => on.forEach((f) => f()),
    };
  };
  const html = readFileSync(new URL("./guest-portal/index.html", import.meta.url), "utf8");
  for (const [tag, id] of html.matchAll(/<\w+ id="(\w+)"[^>]*>/g)) els.set(id!, element(/ hidden>/.test(tag)));
  const track = { kind: "audio", stopped: false, getSettings: () => ({}), stop() { this.stopped = true; } };
  const stream = { getTracks: () => [track], getAudioTracks: () => [track], getVideoTracks: () => [{}] };
  class Call extends EventTarget {
    connectionState = "new";
    iceGatheringState = "complete";
    localDescription = { sdp: "v=0" };
    addTransceiver() { return {}; }
    async createOffer() {}
    async setLocalDescription() {}
    async setRemoteDescription() {
      this.connectionState = "connected";
      this.dispatchEvent(new Event("connectionstatechange"));
    }
    close() {}
  }
  class Sound {
    state = "running";
    createAnalyser() { return { getFloatTimeDomainData() {} }; }
    createMediaStreamSource() { return { connect() {} }; }
    close() {}
  }
  const document = { getElementById: (id: string) => els.get(id), createElement: () => element(false), addEventListener() {}, visibilityState: "visible", title: "" };
  runInContext(readFileSync(new URL("./guest-portal/portal.js", import.meta.url), "utf8"), createContext({
    document, URLSearchParams, setTimeout, Event, Float32Array, RTCPeerConnection: Call, RTCRtpSender: {}, AudioContext: Sound, requestAnimationFrame() {},
    window: { isSecureContext: true, addEventListener() {} }, location: { hash: "#g=g1&t=link", pathname: "/guest" }, history: { replaceState() {} },
    sessionStorage: { getItem: () => JSON.stringify({ g: "g1", t: "link" }), setItem() {}, removeItem() {} },
    navigator: { mediaDevices: { enumerateDevices: async () => [], getUserMedia: async () => stream } },
    fetch: async (url: string) => {
      const { status, body } = await answers(url);
      return { status, ok: status < 300, headers: new Headers(), json: async () => body, text: async () => "v=0" };
    },
  }));
  const kept = /id="kept"[^>]*>([^<]+)</.exec(html)![1]!;
  els.get("kept")!.textContent = kept;
  /** What the guest can read: every line with words that is not hidden. */
  const reads = () => ["title", "status", ...(els.get("stand")!.hidden ? [] : ["where", "why"]), "kept", ...(els.get("message")!.hidden ? [] : ["words"])]
    .map((id) => els.get(id)!).filter((e) => !e.hidden && e.textContent !== "").map((e) => e.textContent);
  return { document, els, track, reads };
}

test("the page of a guest who is dropped says so, and shuts their camera", async () => {
  const stands: Array<(a: { status: number; body?: unknown }) => void> = [];
  const page = pageOf((path) => /\/stand/.test(path) ? new Promise((r) => stands.push(r)) : Promise.resolve(/\/config$/.test(path) ? { status: 200, body: { iceServers: [] } } : { status: 201 }));
  await sleep(20);
  assert.deepEqual(page.reads(), ["Check your picture and your sound, then press JOIN."]);
  page.els.get("join")!.press();
  await sleep(20);
  assert.deepEqual(page.reads(), ["You are connected."]);
  stands.shift()!({ status: 200, body: { ...NOWHERE, air: true, heard: true, recorded: true, message: "Wrap up, please", tag: "a" } });
  await sleep(20);
  assert.deepEqual(page.reads(), ["YOU ARE ON THE AIR", "The viewers see and hear you.", "You are being recorded.", "Wrap up, please"], "their stand in place of the call's own line");
  assert.deepEqual([page.document.title, page.track.stopped], ["YOU ARE ON THE AIR", false]);
  stands.shift()!({ status: 410 });
  await sleep(20);
  assert.deepEqual(page.reads(), ["Your call is over. To come back, ask the show for a new link."]);
  assert.deepEqual([page.document.title, page.track.stopped, page.els.get("title")!.hidden], ["Your call is over", true, true]);
});
