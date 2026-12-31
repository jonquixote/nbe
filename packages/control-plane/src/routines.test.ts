//! SPEC v0.4.46 row 72, §13.6: a routine is one key that does several things,
//! and may begin by itself. Everything is asked for over the wire and read back
//! as a board reads it, or from the audit log.

import { afterEach, beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { WebSocket } from "ws";

import { AuditLog, type AuditRecord } from "./audit.js";
import { journalOf, StatePersistence } from "./persistence.js";
import { ROUTINES_MAX, Routines, STEPS, emptyDesk, ruleOf, type Routine, type RoutineNow, type RoutineStep } from "./routines.js";
import { createControlPlaneServer, type ControlPlaneServer } from "./server.js";
import { ControlPlaneState, type PackageInfo } from "./state.js";
import { tempDir } from "./test-tmp.js";

type Json = Record<string, unknown>;
interface View {
  list: Array<Routine & { now: RoutineNow | null; stopped: { step: number; why: string } | null }>;
  watching: { routineId: string | null; steps: RoutineStep[] } | null;
  held: boolean;
}

const show = (): PackageInfo => ({
  packagePath: "/tmp/none",
  showId: "show-1",
  houseRate: 30,
  manifestVersion: "0.4",
  qualityProfile: undefined,
  items: new Map(["A", "B", "C"].map((id) => [id, { id, kind: "sceneRef", sceneRef: "S", ...(id === "B" ? { durationFrames: 60 } : {}) }])),
  sequences: new Set(["R"]),
  scenes: new Map([["S", { elements: [{ id: "main", kind: "clip", z: 1, assetId: "pic", still: true }] }]]) as never,
  elements: new Map([["main", { id: "main", kind: "clip" }]]) as never,
  overlays: new Set(["ol_logo"]),
  templates: new Set(["tpl_name"]),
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
});

let server: ControlPlaneServer;
let state: ControlPlaneState;
let auditPath: string;
let board: WebSocket;
const open: WebSocket[] = [];

beforeEach(async () => {
  state = new ControlPlaneState();
  state.loadPackage(show());
  state.preflightPassed = true;
  auditPath = join(tempDir("nbe-routines-"), "audit.jsonl");
  server = await createControlPlaneServer({
    acceptCommandsWithoutRenderNode: true,
    port: 0,
    auth: { tokens: { op: "operator", ad: "admin", pr: "producer", re: "render" } },
    audit: new AuditLog(auditPath),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    showStopGraceMs: 50,
    warn: () => {},
  });
  board = await session("admin", "ad");
});
afterEach(async () => {
  for (const ws of open.splice(0)) ws.close();
  await server.close();
});

async function session(role: string, token: string): Promise<WebSocket> {
  const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${token}`, "x-nbe-role": role } });
  open.push(ws);
  await new Promise<void>((up, no) => ws.once("open", () => up()).once("error", no));
  return ws;
}

function send(command: string, payload: Json = {}, ws = board): Promise<Json> {
  const id = randomUUID();
  return new Promise((done, no) => {
    const late = setTimeout(() => no(new Error(`no answer to ${command}`)), 15_000);
    const on = (raw: Buffer): void => {
      const m = JSON.parse(raw.toString()) as Json;
      if (m["requestId"] !== id) return;
      clearTimeout(late);
      ws.off("message", on);
      done(m);
    };
    ws.on("message", on);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}
async function run(command: string, payload: Json = {}, ws = board): Promise<Json> {
  const r = await send(command, payload, ws);
  assert.equal(r["status"], "ok", `${command}: ${JSON.stringify(r["error"])}`);
  return (r["data"] ?? {}) as Json;
}
async function refused(command: string, payload: Json, code: string, ws = board): Promise<string> {
  const { status, error } = (await send(command, payload, ws)) as { status: string; error?: { code: string; message: string } };
  assert.deepEqual([status, error?.code], ["error", code], `${command}: ${error?.message}`);
  return error!.message;
}

const view = () => state.showStateView()["routines"] as View;
const one = (id: string) => view().list.find((r) => r.id === id)!;
async function until(what: () => boolean, why: string): Promise<void> {
  for (const end = Date.now() + 10_000; !what(); await new Promise((r) => setTimeout(r, 2))) assert.ok(Date.now() < end, why);
}
const over = (id = "1") => until(() => one(id).now === null, `routine ${id} came to its end`);
const audit = (): AuditRecord[] =>
  (existsSync(auditPath) ? readFileSync(auditPath, "utf8") : "").split("\n").filter(Boolean).map((l) => JSON.parse(l) as AuditRecord);
/** What routines did, a word for each step. */
const did = (id = "1") => audit().filter((r) => r.actor === `routine:${id}`).map((r) => `${r.command}${r.outcome === "ok" ? "" : " refused"}`);

const mark = (name: string, afterMs?: number): RoutineStep => ({ command: "marker.add", payload: { name }, ...(afterMs ? { afterMs } : {}) });
const marks = () => (state.markers as Array<{ name: string }>).map((m) => m.name);

test("one key does several things, one after the other, each as the operator does it", async () => {
  await run("show.start");
  const { routineId } = await run("routine.set", {
    name: "Go to B",
    steps: [{ command: "preview.set", payload: { itemRef: "B" } }, { command: "view.take", payload: { transition: "cut" } }, { command: "overlay.show", payload: { overlayId: "ol_logo" } }],
  });
  assert.equal(routineId, "1");
  await run("routine.run", { routineId });
  await over();
  assert.deepEqual([state.viewItem, [...state.visibleOverlays]], ["B", ["ol_logo"]]);
  assert.deepEqual(did(), ["preview.set", "view.take", "overlay.show"]);
  assert.deepEqual([one("1").stopped, audit().find((r) => r.actor === "routine:1")?.role], [null, "operator"]);
});

test("a step waits as long as it says, and the board is told which it is at", async () => {
  await run("show.start");
  await run("routine.set", { steps: [mark("one"), mark("two", 80)] });
  const began = Date.now();
  await run("routine.run", { routineId: "1" });
  await until(() => one("1").now?.step === 1, "it is at its second step");
  const { by, untilMs } = one("1").now!;
  assert.equal(by, "hand");
  assert.ok(untilMs! >= began + 80 && untilMs! <= Date.now() + 80, `due ${untilMs! - began} ms after it began`);
  assert.deepEqual(marks(), ["one"]);
  assert.match(await refused("routine.run", { routineId: "1" }, "E_FORBIDDEN_STATE"), /is running/);
  await over();
  assert.deepEqual(marks(), ["one", "two"]);
  assert.ok(Date.now() - began >= 79);
});

test("a step that is refused ends it: what comes after was meant for the show as that step would have left it", async () => {
  await run("show.start");
  await run("view.cut", { itemRef: "A" });
  await run("preview.set", { itemRef: "C" });
  await run("routine.set", { name: "Go", steps: [{ command: "preview.set", payload: { itemRef: "gone" } }, { command: "view.take", payload: { transition: "cut" } }] });
  await run("routine.run", { routineId: "1" });
  await over();
  assert.equal(state.viewItem, "A", "what was in the Preview by chance is not put on the air");
  assert.deepEqual(did(), ["preview.set refused"]);
  assert.equal(one("1").stopped?.step, 0);
  assert.match(one("1").stopped!.why, /gone/);
  await run("routine.set", { routineId: "1", steps: [mark("now")] });
  await run("routine.run", { routineId: "1" });
  await over();
  assert.equal(one("1").stopped, null, "it went well since");
});

test("it is stopped where it is, by a press or with the show", async () => {
  await run("show.start");
  await run("routine.set", { steps: [mark("one"), mark("two", 600_000)] });
  await run("routine.set", { steps: [mark("three", 600_000)] });
  await run("routine.run", { routineId: "1" });
  await run("routine.run", { routineId: "2" });
  await until(() => one("1").now?.step === 1, "it waits");
  assert.deepEqual(await run("routine.stop", { routineId: "1" }), { ended: true });
  assert.deepEqual([one("1").now, one("2").now?.step], [null, 0]);
  assert.deepEqual(await run("routine.stop", { routineId: "1" }), { ended: false });
  await run("show.stop");
  assert.equal(one("2").now, null);
  assert.deepEqual(marks(), ["one"]);
});

test("nothing it does ends the show, opens anything or needs a hand, and it is told why when it is made", async () => {
  for (const command of ["show.stop", "stream.start", "stream.stop", "record.stop", "stream.dump", "view.fallback", "input.set", "browser.open", "guest.connect", "rundown.remove", "routine.run", "automation.hold", "none"]) {
    assert.ok(!STEPS.has(command), command);
  }
  assert.match(await refused("routine.set", { steps: [mark("a"), { command: "show.stop", payload: {} }] }, "E_BAD_PAYLOAD"), /step 2, show\.stop: a routine does not do that/);
  assert.match(await refused("routine.set", { steps: [{ command: "audio.bus.set", payload: { bus: "mic", muted: false, held: true } }] }, "E_BAD_PAYLOAD"), /no hand/);
  await refused("routine.set", { steps: [{ command: "preview.set", payload: {} }] }, "E_BAD_PAYLOAD");
  assert.match(await refused("routine.set", { steps: [mark("a".repeat(9000))] }, "E_BAD_PAYLOAD"), /says too much/);
  assert.deepEqual(view().list, []);
  await run("routine.set", {});
  assert.match(await refused("routine.run", { routineId: "1" }, "E_FORBIDDEN_STATE"), /nothing to do yet/);
});

test("done once while it is watched, it is a routine", async () => {
  await run("show.start");
  await run("routine.watch", { on: true });
  await run("preview.set", { itemRef: "B" });
  await run("view.take", { transition: "cut" });
  for (const gainDb of [-3, -6, -9]) await run("audio.bus.set", { bus: "music", gainDb });
  await run("audio.bus.set", { bus: "mic", muted: true });
  await run("rundown.skip", { itemId: "C", skip: true }); // not a thing a routine does
  await refused("view.cut", { itemRef: "gone" }, "E_NOT_FOUND"); // nor what was not done
  assert.equal(view().watching?.steps.length, 4, "the board shows them as they are done");
  const { routineId } = await run("routine.watch", { on: false });
  assert.equal(view().watching, null);
  assert.deepEqual(one(String(routineId)).steps, [
    { command: "preview.set", payload: { itemRef: "B" } },
    { command: "view.take", payload: { transition: "cut" } },
    { command: "audio.bus.set", payload: { bus: "music", gainDb: -9 } },
    { command: "audio.bus.set", payload: { bus: "mic", muted: true } },
  ]);
  assert.equal(one("1").name, "Routine 1");
  // More of it, after what it has.
  await run("routine.watch", { on: true, routineId });
  await run("marker.add", { name: "there" });
  assert.deepEqual(await run("routine.watch", { on: false }), { routineId });
  assert.deepEqual(one("1").steps.at(-1), mark("there"));
  // Nothing was done: there is no routine of nothing.
  await run("routine.watch", { on: true });
  assert.deepEqual(await run("routine.watch", { on: false }), { routineId: null });
  assert.equal(view().list.length, 1);
});

test("a pause of a second or more is the routine's, to the half second; what a routine does is not watched", () => {
  let now = 0;
  const desk = emptyDesk();
  const r = new Routines({ desk, now: () => now, changed: () => {}, execute: async () => ({ ok: true, stateVersion: 0 }) });
  r.saw("marker.add", { name: "before" });
  r.watch(null);
  for (const [ms, name] of [[5000, "a"], [900, "b"], [1200, "c"], [3800, "d"]] as const) {
    now += ms;
    r.saw("marker.add", { name });
  }
  assert.deepEqual(r.watched()?.steps, [mark("a"), mark("b"), mark("c", 1000), mark("d", 4000)]);
  // The same thing twice is one only while a hand moves it.
  r.watch(null);
  const mute = (muted: boolean) => ({ bus: "mic", muted });
  r.saw("audio.bus.set", mute(true));
  now += 2000;
  r.saw("audio.bus.set", mute(false));
  r.saw("audio.bus.set", { bus: "clip", muted: true });
  r.saw("audio.bus.set", { bus: "clip", gainDb: -6 });
  assert.equal(r.watched()?.steps.length, 4);
});

const onAir = (itemRef: string) => ({ kind: "onAir", itemRef });

test("it begins by itself with a scene, while the show runs and nothing holds it", async () => {
  await run("routine.set", { steps: [mark("B is on"), mark("still", 600_000)], when: onAir("B") });
  await run("show.start");
  await run("view.cut", { itemRef: "A" });
  await run("view.cut", { itemRef: "B" });
  await until(() => one("1").now?.step === 1, "it began");
  assert.equal(one("1").now?.by, "itself");
  // One press stops what goes by itself, and lets nothing begin; a hand still may.
  await run("automation.hold", { hold: true });
  assert.deepEqual([one("1").now, view().held], [null, true]);
  await run("view.cut", { itemRef: "A" });
  await run("view.cut", { itemRef: "B" });
  await server.automation.settled();
  assert.deepEqual(marks(), ["B is on"]);
  await run("routine.run", { routineId: "1" });
  await until(() => one("1").now?.step === 1, "by hand it goes");
  await run("automation.hold", { hold: false });
  await run("automation.hold", { hold: true });
  assert.equal(one("1").now?.by, "hand", "and a hold is not for what a hand began");
  await run("routine.stop");
  await run("automation.hold", { hold: false });
  // Not now, and kept; then not at all.
  for (const when of [{ ...onAir("B"), off: true }, null]) {
    await run("routine.set", { routineId: "1", when });
    await run("view.cut", { itemRef: "A" });
    await run("view.cut", { itemRef: "B" });
    await server.automation.settled();
    assert.deepEqual([marks().length, one("1").now], [2, null], JSON.stringify(when));
  }
});

test("what a routine does begins no routine: two cannot call one another", async () => {
  await run("show.start");
  const cut = (itemRef: string) => ({ command: "view.cut", payload: { itemRef } });
  await run("routine.set", { steps: [cut("B")], when: onAir("A") });
  await run("routine.set", { steps: [cut("A")], when: onAir("B") });
  await run("view.cut", { itemRef: "A" });
  await until(() => state.viewItem === "B" && one("1").now === null, "the first went");
  await server.automation.settled();
  await new Promise((r) => setTimeout(r, 50));
  assert.deepEqual([state.viewItem, did("1"), did("2")], ["B", ["view.cut"], []]);
  assert.deepEqual(audit().filter((r) => r.event === "automation.suppressedSelfTrigger").map((r) => r.actor), ["automation:routine:2"]);
});

test("it begins after a video, a while after the start, and when a guest joins", async () => {
  const engine = await session("render", "re");
  const guests = async (...here: Array<[string, number]>) => {
    const liveInputs = here.map(([id, ageMs]) => ({
      source: `guest:${id}`, framesIn: 9, framesOverwritten: 0, framesUploaded: 9, drawnSeq: 9, repeats: 0, skips: 0, ageMs, mic: true, micFramesIn: 0, micUnderrunFrames: 0, micTrimmedFrames: 0,
    }));
    engine.send(JSON.stringify({
      v: "0.3", kind: "engineTelemetry", ts: Date.now(), masterClockFrame: 10, droppedFramesTotal: 0, renderGpuTimeMs: 1, decodeSessions: 0, vramUsedMib: 0, textureCacheUsedMib: 0,
      streamBufferMs: -1, recordSpaceMib: 0, masterClockDriftMs: 0, fallbackActive: false, degradationRung: 0, liveInputs,
    }));
    await send("system.status", {}, engine); // answered after every frame before it
    await server.automation.settled();
    await over("1");
  };
  await run("routine.set", { steps: [mark("a guest")], when: { kind: "guest" } });
  await run("routine.set", { steps: [mark("ben")], when: { kind: "guest", guestId: "ben" } });
  await run("routine.set", { steps: [mark("over")], when: { kind: "ended", itemRef: "B" } });
  await run("routine.set", { steps: [mark("a while")], when: { kind: "started", afterMs: 60 } });
  await guests();
  await guests(["ana", 20]);
  assert.deepEqual(marks(), [], "the show does not run");
  await run("show.start");
  await until(() => marks().includes("a while"), "a while after the start");
  await guests(["ana", 4000]);
  await guests(["ana", 20]);
  assert.equal(marks().includes("a guest"), false, "a line that stutters is no arrival");
  await guests(["ana", 20], ["ben", 20]);
  await over("2");
  assert.deepEqual(marks(), ["a while", "a guest", "ben"]);
  await guests(["ben", 20]);
  await guests(["ana", 3000], ["ben", 20]);
  assert.equal(marks().length, 3, "a picture from before is not somebody who is here");
  await new Promise((r) => setTimeout(r, 70)); // a rule fires once a frame at the most
  await guests(["ana", 20], ["ben", 20]);
  assert.deepEqual(marks().slice(3), ["a guest"], "gone and back");
  await run("view.cut", { itemRef: "B" });
  engine.send(JSON.stringify({ v: "0.3", kind: "itemEvent", itemRef: "B", event: "end" }));
  await send("system.status", {}, engine); // answered after every frame before it
  await server.automation.settled();
  await over("3");
  assert.equal(marks().at(-1), "over");
});

test("a time of day is a rule of the evaluator's, and only of a show that runs", () => {
  const r = (when: Routine["when"]) => ruleOf({ id: "4", name: "News", steps: [], when });
  assert.deepEqual(r({ kind: "clock", at: "19:58" }), {
    id: "routine:4", trigger: { kind: "timeOfDay", at: { h: 19, m: 58, s: 0 } }, conditions: [{ field: "showState", equals: "RUNNING" }],
    action: { command: "routine.run", payload: { routineId: "4" } }, enabled: true,
  });
  assert.deepEqual([r(null), r({ kind: "clock", at: "19:58", off: true })], [null, null]);
});

test("routines are kept with the show, and are no change to it", async () => {
  await run("routine.set", { name: "One", steps: [mark("one")] });
  await run("routine.set", { name: "Two", steps: [mark("two", 600_000)] });
  const rundown = () => state.showStateView()["rundown"] as { changed: boolean; undo: Json | null };
  assert.equal(rundown().changed, false);
  await run("rundown.skip", { itemId: "C", skip: true });
  await run("rundown.restore");
  assert.deepEqual(view().list.map((r) => r.name), ["One", "Two"], "the show as written has the operator's tools");
  // Its number is the key's: one that is free is the next one's.
  await run("routine.run", { routineId: "2" });
  await run("routine.remove", { routineId: "1" });
  await run("routine.remove", { routineId: "2" });
  assert.deepEqual([view().list, state.routineDesk.running.size], [[], 0], "one that is gone runs no more");
  assert.equal(rundown().undo?.["did"], "routineOff");
  await run("edit.undo");
  assert.deepEqual(await run("routine.set", { name: "Another" }), { routineId: "1" });
  assert.deepEqual(view().list.map((r) => `${r.id} ${r.name}`), ["1 Another", "2 Two"]);
  await refused("routine.remove", { routineId: "9" }, "E_NOT_FOUND");
  for (let n = view().list.length; n < ROUTINES_MAX; n++) state.changeRundown("routine", {}, { ...state.rundownPlan()!, routines: [...state.rundownPlan()!.routines, { id: String(n + 1), name: "x", steps: [], when: null }] });
  assert.match(await refused("routine.set", { name: "One too many" }, "E_FORBIDDEN_STATE"), /remove some first/);
});

test("they are there again when the control plane is, and none goes on where it was", async () => {
  await run("routine.set", { name: "One", steps: [mark("one", 600_000)], when: { kind: "clock", at: "20:00" } });
  await run("routine.run", { routineId: "1" });
  const path = join(tempDir("nbe-routines-kept-"), "state.json");
  const kept = new StatePersistence(state, path);
  kept.onDirty();
  await kept.flush();
  const again = new ControlPlaneState();
  assert.ok(new StatePersistence(again, path).restore());
  again.loadPackage(show());
  const { list } = again.showStateView()["routines"] as View;
  assert.deepEqual(list, [{ id: "1", name: "One", steps: [mark("one", 600_000)], when: { kind: "clock", at: "20:00" }, now: null, stopped: null }]);
  assert.ok(!JSON.stringify(journalOf(state)).includes("untilMs"));
});

test("a step whose turn comes after the stop is not done", async () => {
  // A command of another connection has the turn while the routine is stopped.
  let turn = (): void => {};
  const did: string[] = [];
  const r = new Routines({
    desk: emptyDesk(),
    changed: () => {},
    execute: async (req) => {
      await new Promise<void>((come) => (turn = come));
      if (!req.wanted!()) return { ok: false, code: "E_FORBIDDEN_STATE", message: "stopped" };
      did.push(req.command);
      return { ok: true, stateVersion: 0 };
    },
  });
  r.begin({ id: "1", name: "One", steps: [mark("a"), mark("b")], when: null }, "hand");
  turn();
  await new Promise((go) => setImmediate(go));
  assert.ok(r.end({ id: "1" }));
  turn();
  await new Promise((go) => setImmediate(go));
  assert.deepEqual(did, ["marker.add"]);
});

test("one that was to begin by itself does not, held before its turn came", async () => {
  await run("show.start");
  await run("routine.set", { steps: [mark("a")], when: onAir("A") });
  server.automation.fire({ kind: "mediaStart", itemRef: "A" }, { chain: [] }, server.automation.now());
  state.automationHold = true;
  await server.automation.settled();
  assert.deepEqual([marks(), one("1").now], [[], null]);
  assert.match(String(audit().find((r) => r.command === "routine.run")?.outcome), /rejected|error/);
});

test("a rule of the show brings no routine back, and what a producer does is no step of one", async () => {
  await run("show.start");
  await run("routine.set", { steps: [mark("a")] });
  await run("routine.remove", { routineId: "1" });
  server.automation.load({ ...show(), automation: [{ id: "back", trigger: { kind: "mediaStart", itemRef: "A" }, conditions: [], action: { command: "edit.undo", payload: {} }, enabled: true }] });
  await run("view.cut", { itemRef: "A" });
  await server.automation.settled();
  assert.deepEqual(view().list, []);
  const producer = await session("producer", "pr");
  await run("routine.watch", { on: true });
  await run("marker.add", { name: "theirs" }, producer);
  await run("marker.add", { name: "mine" });
  assert.deepEqual(view().watching?.steps, [mark("mine")]);
});

test("a routine that a hand begins lets a guest in; one that begins by itself only sends them back (row 92)", async () => {
  await run("show.start");
  await run("guest.connect", { guestId: "ana", whipUrl: "http://127.0.0.1:8889/ana/whip" });
  const door = (backstage: boolean): RoutineStep => ({ command: "guest.backstage", payload: { guestId: "ana", backstage } });
  const heard = (): boolean | undefined => state.guests.get("ana")?.letIn;
  await run("routine.set", { steps: [door(false)] });
  await run("routine.set", { steps: [door(true)] });
  await run("routine.run", { routineId: "1" });
  await until(() => heard() === true, "let in by hand");
  // The same routines, begun by rules that the show brings.
  const begins = (id: string, itemRef: string) => ({ id: `r${id}`, trigger: { kind: "mediaStart" as const, itemRef }, conditions: [], action: { command: "routine.run", payload: { routineId: id } }, enabled: true });
  server.automation.load({ ...show(), automation: [begins("2", "A"), begins("1", "B")] });
  await run("view.cut", { itemRef: "A" });
  await until(() => heard() === false, "sent backstage by itself");
  await run("view.cut", { itemRef: "B" });
  await until(() => one("1").stopped !== null, "the step is refused");
  assert.match(one("1").stopped!.why, /lets nobody in/);
  assert.equal(heard(), false);
  // Nor is it said only then.
  assert.match(await refused("routine.set", { steps: [door(false)], when: onAir("A") }, "E_BAD_PAYLOAD"), /step 1.*lets nobody in/);
  await refused("routine.set", { routineId: "1", when: onAir("A") }, "E_BAD_PAYLOAD");
  await run("routine.set", { routineId: "2", when: onAir("A") });
  // Done while it is watched, it is left out of that one, and the rest is kept.
  await run("routine.watch", { on: true, routineId: "2" });
  await run("guest.backstage", { guestId: "ana", backstage: false });
  await run("marker.add", { name: "after" });
  await run("routine.watch", { on: false });
  assert.deepEqual(one("2").steps, [door(true), mark("after")]);
});

test("only an operator makes one, by hand, or takes a change to one back", async () => {
  const producer = await session("producer", "pr");
  for (const [command, payload] of [["routine.set", { steps: [mark("a")] }], ["routine.run", { routineId: "1" }], ["routine.watch", { on: true }]] as const) await refused(command, payload, "E_AUTH", producer);
  await run("routine.set", { steps: [mark("a")], when: onAir("A") });
  await run("routine.remove", { routineId: "1" });
  await refused("edit.undo", {}, "E_AUTH", producer);
  assert.deepEqual(view().list, []);
});
