//! SPEC v0.4.44 row 7 (the independent review's split-brain finding C3; the
//! operator's ruling of 2026-12-14): "ok" means applied.
//!
//! A command's reply was sent once its directive was on the wire, so "ok"
//! said the control plane had accepted it, not that anything aired; a
//! directive the render node refused left the control plane believing in a
//! change that never happened. The reply now waits, up to 250 ms, for what
//! the render node did with the command's own directive: applied
//! (`applied: true`), refused (the engine's code, and the change undone), or
//! neither in time (`applied: false`). The load, the unload, the stop and the
//! output starts keep their own lanes and do not wait; neither does a rule's
//! action.

import { test, beforeEach, afterEach } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { ControlPlaneState } from "./state.js";
import { createControlPlaneServer, COMMAND_OUTCOME_WAIT_MS, type ControlPlaneServer, type ServerOptions } from "./server.js";
import { buildRegistry, dispatch, OUTCOME_EXEMPT, type DirectiveOutcome, type DispatchDeps } from "./dispatch.js";
import { indexPackage } from "./package.js";
import { MockRenderBridge, type RenderDirective } from "./render-bridge.js";
import { StreamPlaces } from "./stream-places.js";
import { NO_PREFLIGHT } from "./test-preflight.js";
import { tempDir } from "./test-tmp.js";

const ADMIN = "admin-token-c3-outcome";
const RENDER = "render-token-c3-outcome";

process.env.NBE_PREFLIGHT_TIMEOUT_MS ??= "5000";

let server: ControlPlaneServer | null = null;
let state: ControlPlaneState;
let auditPath = "";
const sockets: WebSocket[] = [];

function makePackage(): string {
  const dir = tempDir("nbe-outcome-");
  mkdirSync(join(dir, "media"), { recursive: true });
  for (const f of ["fallback", "A1", "B1"]) writeFileSync(join(dir, "media", `${f}.png`), "png");
  writeFileSync(
    join(dir, "manifest.json"),
    JSON.stringify({
      manifestVersion: "0.3",
      network: { id: "nbe", name: "Test" },
      show: {
        id: "show-1",
        title: "Test",
        video: { width: 1920, height: 1080, frameRate: 30, colorSpace: "rec709" },
        audio: { sampleRate: 48000, loudnessTargetLufs: -16, truePeakDbtp: -1.5 },
        fallbackAssetId: "fallback",
      },
      qualityProfile: "consumer",
      assets: [
        { id: "fallback", kind: "image", source: "media/fallback.png" },
        { id: "A1_still", kind: "image", source: "media/A1.png" },
        { id: "B1_still", kind: "image", source: "media/B1.png" },
      ],
      scenes: [
        { id: "SCN_A1", elements: [{ id: "a", kind: "clip", z: 1, assetId: "A1_still" }] },
        { id: "SCN_B1", elements: [{ id: "b", kind: "clip", z: 1, assetId: "B1_still" }] },
      ],
      overlays: [{ id: "bug", elements: [{ id: "bug-el", kind: "clip", z: 5, assetId: "B1_still" }] }],
      rundown: {
        id: "R",
        items: [
          { id: "A1", kind: "sceneRef", sceneRef: "SCN_A1" },
          { id: "B1", kind: "sceneRef", sceneRef: "SCN_B1" },
        ],
      },
      control: { bindings: [] },
    }),
  );
  return dir;
}

async function start(extra: Partial<ServerOptions> = {}): Promise<ControlPlaneServer> {
  state = new ControlPlaneState();
  server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render" } },
    audit: new AuditLog((auditPath = join(tempDir("nbe-outcome-audit-"), "audit.jsonl"))),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
    ...extra,
  });
  return server;
}

beforeEach(() => {
  server = null;
});

afterEach(async () => {
  for (const s of sockets.splice(0)) s.close();
  if (server) await server.close();
});

async function open(role: "admin" | "render", token: string): Promise<WebSocket> {
  const ws = new WebSocket(`ws://127.0.0.1:${server!.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${token}`, "x-nbe-role": role } });
  sockets.push(ws);
  await new Promise<void>((res, rej) => {
    ws.once("open", () => res());
    ws.once("error", rej);
  });
  return ws;
}

type Reply = Record<string, unknown> & { status?: string; data?: Record<string, unknown>; error?: { code: string; message: string; details?: Record<string, unknown> } };

function send(ws: WebSocket, command: string, payload: Record<string, unknown> = {}): Promise<Reply> {
  const id = randomUUID();
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`no response to ${command}`)), 15_000);
    const onMsg = (buf: Buffer) => {
      const msg = JSON.parse(buf.toString("utf8")) as Reply;
      if (msg["requestId"] !== id) return;
      clearTimeout(timer);
      ws.off("message", onMsg);
      resolve(msg);
    };
    ws.on("message", onMsg);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

async function timed(ws: WebSocket, command: string, payload: Record<string, unknown> = {}): Promise<{ reply: Reply; ms: number }> {
  const t0 = performance.now();
  const reply = await send(ws, command, payload);
  return { reply, ms: performance.now() - t0 };
}

async function eventually(check: () => boolean, reads = 300): Promise<boolean> {
  for (let i = 0; i < reads; i++) {
    if (check()) return true;
    await new Promise((r) => setTimeout(r, 10));
  }
  return check();
}

function auditRows(): Array<Record<string, unknown>> {
  return readFileSync(auditPath, "utf8")
    .split("\n")
    .filter((l) => l.trim() !== "")
    .map((l) => JSON.parse(l) as Record<string, unknown>);
}

/** What the fake render node does with a directive: its answer and when. */
type Answer = { kind: "ack" | "silent" } | { kind: "refuse"; code: string; reason: string } | { kind: "hold" };

/**
 * A fake render node that answers each directive as `script` says (by
 * default it acknowledges, as the engine does each one it applies). A held
 * directive is answered later by `answerHeld`.
 */
async function renderNode(script: (d: RenderDirective) => Answer = () => ({ kind: "ack" })): Promise<{
  seen: RenderDirective[];
  answerHeld: (command: string, answer: Answer) => void;
  report: (droppedFramesTotal: number) => void;
}> {
  const ws = await open("render", RENDER);
  const seen: RenderDirective[] = [];
  const held: RenderDirective[] = [];
  const answer = (d: RenderDirective, a: Answer): void => {
    if (a.kind === "ack") ws.send(JSON.stringify({ v: "0.3", kind: "appliedStateVersion", stateVersion: d.stateVersion }));
    else if (a.kind === "refuse")
      ws.send(JSON.stringify({ v: "0.3", kind: "directiveRefused", stateVersion: d.stateVersion, command: d.command, code: a.code, reason: a.reason }));
    else if (a.kind === "hold") held.push(d);
  };
  ws.on("message", (buf: Buffer) => {
    const m = JSON.parse(buf.toString("utf8")) as RenderDirective & { kind?: string };
    if (m.kind !== "directive") return;
    seen.push(m);
    answer(m, m.command === "show.resync" ? { kind: "ack" } : script(m));
  });
  return {
    seen,
    report: (droppedFramesTotal) =>
      ws.send(
        JSON.stringify({
          v: "0.3",
          kind: "engineTelemetry",
          ts: Date.now(),
          masterClockFrame: 10,
          droppedFramesTotal,
          renderGpuTimeMs: 1,
          decodeSessions: 0,
          vramUsedMib: 0,
          textureCacheUsedMib: 0,
          streamBufferMs: -1,
          recordSpaceMib: 0,
          masterClockDriftMs: 0,
          fallbackActive: false,
          degradationRung: 0,
          streamTransportState: "none",
        }),
      ),
    answerHeld: (command, a) => {
      const i = held.findIndex((d) => d.command === command);
      assert.ok(i >= 0, `a held ${command}`);
      answer(held.splice(i, 1)[0]!, a);
    },
  };
}

/** Loaded and running, with a render node whose answers `script` decides. */
async function running(script?: (d: RenderDirective) => Answer): Promise<{ admin: WebSocket; node: Awaited<ReturnType<typeof renderNode>> }> {
  await start();
  const node = await renderNode(script);
  const admin = await open("admin", ADMIN);
  assert.equal((await send(admin, "show.load", { packagePath: makePackage() }))["status"], "ok");
  assert.equal((await send(admin, "show.start", {}))["status"], "ok");
  return { admin, node };
}

test("the bound is 250 ms (the operator's ruling of 2026-12-14), and the lanes that do not wait are the load, the unload, the stop and the outputs' starts and stops", () => {
  assert.equal(COMMAND_OUTCOME_WAIT_MS, 250);
  assert.deepEqual([...OUTCOME_EXEMPT].sort(), ["record.start", "record.stop", "show.load", "show.stop", "show.unload", "stream.start", "stream.stop"]);
});

test("applied: the reply waits for the render node's acknowledgement of its own directive and says applied: true", { skip: NO_PREFLIGHT }, async () => {
  const { admin, node } = await running((d) => (d.command === "preview.set" ? { kind: "hold" } : { kind: "ack" }));
  let replied = false;
  const pending = send(admin, "preview.set", { itemRef: "A1" }).then((r) => {
    replied = true;
    return r;
  });
  assert.ok(await eventually(() => node.seen.some((d) => d.command === "preview.set")), "the directive reached the node");
  await new Promise((r) => setTimeout(r, 60));
  assert.equal(replied, false, "no reply before the render node answers");
  node.answerHeld("preview.set", { kind: "ack" });
  const reply = await pending;
  assert.equal(reply.status, "ok");
  assert.equal(reply.data?.["applied"], true);
  assert.equal(state.previewItem, "A1");
});

test("unconfirmed: a render node that answers nothing within 250 ms gets ok with applied: false, at the bound", { skip: NO_PREFLIGHT }, async () => {
  const { admin } = await running((d) => (d.command === "preview.set" ? { kind: "silent" } : { kind: "ack" }));
  const { reply, ms } = await timed(admin, "preview.set", { itemRef: "A1" });
  assert.equal(reply.status, "ok");
  assert.equal(reply.data?.["applied"], false);
  assert.ok(ms >= COMMAND_OUTCOME_WAIT_MS - 10, `waited the bound (${ms.toFixed(0)} ms)`);
  assert.ok(ms < 1500, `and no longer (${ms.toFixed(0)} ms)`);
  assert.equal(state.previewItem, "A1", "accepted, not undone: the change stands");
});

test("refused: the reply is the engine's refusal by its code, the change is undone, and subscribers are told the state moved", { skip: NO_PREFLIGHT }, async () => {
  const { admin } = await running((d) => (d.command === "preview.set" ? { kind: "refuse", code: "E_NOT_FOUND", reason: "no such item on this render node: A1" } : { kind: "ack" }));
  const states: number[] = [];
  admin.on("message", (buf: Buffer) => {
    const m = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (m["kind"] === "stateChange") states.push(m["stateVersion"] as number);
  });
  const before = state.stateVersion;
  const reply = await send(admin, "preview.set", { itemRef: "A1" });
  assert.equal(reply.status, "error");
  assert.equal(reply.error?.code, "E_NOT_FOUND", "the engine's code, passed through");
  assert.equal(reply.error?.message, "the render node refused preview.set: no such item on this render node: A1");
  assert.deepEqual(reply.error?.details, {
    reason: "engineRefused",
    engineCode: "E_NOT_FOUND",
    engineReason: "no such item on this render node: A1",
    stateVersion: before + 1,
    restored: ["previewItem", "itemStates[A1]"],
    conflicted: [],
  });
  assert.equal(state.previewItem, null, "undone");
  assert.equal(state.itemStateOf("A1"), "READY", "and the arm with it");
  assert.equal(state.stateVersion, before + 2, "the command's bump, and the undo's");
  assert.ok(await eventually(() => states.includes(before + 2)), "a stateChange at the undo's version");
  const rows = auditRows();
  assert.ok(rows.some((r) => r["event"] === "directive.refused" && (r["detail"] as Record<string, unknown>)["stateVersion"] === before + 1), "the refusal audited");
  const row = rows.find((r) => r["command"] === "preview.set" && r["outcome"] === "rejected");
  assert.ok(row, "the command's own row is a rejection");
  assert.equal(row!["errorCode"], "E_NOT_FOUND");
  assert.equal(row!["stateVersionAfter"], before + 2);
});

test("a refused take is undone whole: the View, the item states and the airing log go back", { skip: NO_PREFLIGHT }, async () => {
  const { admin } = await running((d) => (d.command === "view.take" ? { kind: "refuse", code: "E_PREFLIGHT_FAILED", reason: "unbuilt: SCN_A1" } : { kind: "ack" }));
  assert.equal((await send(admin, "preview.set", { itemRef: "A1" })).data?.["applied"], true);
  const before = {
    viewItem: state.viewItem,
    itemStates: JSON.stringify([...state.itemStates]),
    airings: JSON.stringify(state.airings),
    previewItem: state.previewItem,
  };
  const reply = await send(admin, "view.take", {});
  assert.equal(reply.status, "error");
  assert.equal(reply.error?.code, "E_PREFLIGHT_FAILED");
  const details = reply.error!.details!;
  assert.ok((details["restored"] as string[]).includes("viewItem"), "the View is restored");
  assert.ok((details["restored"] as string[]).includes("itemStates[A1]"), "and A1's state");
  assert.deepEqual(details["conflicted"], []);
  assert.deepEqual(
    { viewItem: state.viewItem, itemStates: JSON.stringify([...state.itemStates]), airings: JSON.stringify(state.airings), previewItem: state.previewItem },
    before,
  );
});

test("a refusal leaves a later command's change standing: a field changed since is not undone, it is named, and the render node is resynced", { skip: NO_PREFLIGHT }, async () => {
  const { admin, node } = await running((d) => (d.command === "preview.set" && d.payload["itemRef"] === "A1" ? { kind: "hold" } : { kind: "ack" }));
  const other = await open("admin", ADMIN);
  const first = send(admin, "preview.set", { itemRef: "A1" });
  assert.ok(await eventually(() => node.seen.some((d) => d.command === "preview.set")), "preview.set reached the render node");
  // Another connection's commands land on top: one moves the same field, one
  // another field.
  assert.equal((await send(other, "preview.set", { itemRef: "B1" })).data?.["applied"], true);
  assert.equal((await send(other, "view.ftb", { on: true })).data?.["applied"], true);
  const resyncsBefore = node.seen.filter((d) => d.command === "show.resync").length;
  node.answerHeld("preview.set", { kind: "refuse", code: "E_NOT_FOUND", reason: "A1 is not on this render node" });
  const reply = await first;
  assert.equal(reply.status, "error");
  assert.equal(reply.error?.code, "E_NOT_FOUND");
  // preview.set B1 also put A1 back to READY, where it was only implied (no
  // entry) before: a third value, so named, and left.
  assert.deepEqual(reply.error?.details?.["restored"], []);
  assert.deepEqual(reply.error?.details?.["conflicted"], ["previewItem", "itemStates[A1]"]);
  assert.equal(state.previewItem, "B1", "the later command's change stands");
  assert.equal(state.ftbActive, true, "and so does the other field's");
  assert.ok(await eventually(() => node.seen.filter((d) => d.command === "show.resync").length > resyncsBefore), "the render node is resynced");
  const resync = node.seen.filter((d) => d.command === "show.resync").at(-1)!;
  assert.equal(resync.payload["previewItem"], "B1");
  assert.equal(resync.stateVersion, state.stateVersion, "at the version that names the undo");
  assert.ok(auditRows().some((r) => r["event"] === "directive.refusalNotUndone"), "audited");
});

test("a refusal of a command whose field moved and one that did not: the one is undone, the other named", { skip: NO_PREFLIGHT }, async () => {
  const { admin, node } = await running((d) => (d.command === "view.take" ? { kind: "hold" } : { kind: "ack" }));
  const other = await open("admin", ADMIN);
  assert.equal((await send(admin, "preview.set", { itemRef: "A1" })).data?.["applied"], true);
  const viewBefore = state.viewItem;
  const take = send(admin, "view.take", {});
  assert.ok(await eventually(() => node.seen.some((d) => d.command === "view.take")), "view.take reached the render node");
  assert.equal((await send(other, "preview.set", { itemRef: "B1" })).data?.["applied"], true);
  node.answerHeld("view.take", { kind: "refuse", code: "E_NOT_FOUND", reason: "no" });
  const reply = await take;
  const restored = reply.error?.details?.["restored"] as string[];
  const conflicted = reply.error?.details?.["conflicted"] as string[];
  assert.ok(restored.includes("viewItem"), `viewItem undone (${restored.join(",")})`);
  assert.equal(state.viewItem, viewBefore);
  assert.ok(!restored.includes("previewItem"), "the moved field is not restored");
  if (state.previewItem !== "B1") assert.fail(`the later preview.set stands (${state.previewItem})`);
  assert.ok(conflicted.every((f) => !restored.includes(f)), "nothing is both restored and conflicted");
});

test("the refusal's reason is redacted in the reply, as everywhere else", { skip: NO_PREFLIGHT }, async () => {
  const { admin } = await running((d) => (d.command === "preview.set" ? { kind: "refuse", code: "E_BAD_PAYLOAD", reason: `bad target rtmp://x/live/${ADMIN}` } : { kind: "ack" }));
  const reply = await send(admin, "preview.set", { itemRef: "A1" });
  assert.equal(reply.status, "error");
  assert.ok(!JSON.stringify(reply).includes(ADMIN), "no token in the reply");
});

test("the exempt lanes do not wait and carry no applied; a control-plane-only command carries none either", { skip: NO_PREFLIGHT }, async () => {
  await start();
  await renderNode((d) => (d.command === "show.load" ? { kind: "ack" } : { kind: "silent" }));
  const admin = await open("admin", ADMIN);
  const load = await timed(admin, "show.load", { packagePath: makePackage() });
  assert.equal(load.reply.status, "ok");
  assert.equal(load.reply.data?.["applied"], undefined, "show.load: its own lane (LOADING)");
  // show.start waits (it is not exempt); its node answers nothing here.
  const startReply = await send(admin, "show.start", {});
  assert.equal(startReply.data?.["applied"], false);
  for (const command of ["record.start", "stream.start", "record.stop", "stream.stop"]) {
    const { reply, ms } = await timed(admin, command);
    assert.equal(reply.status, "ok", `${command}: ${JSON.stringify(reply.error)}`);
    assert.equal(reply.data?.["applied"], undefined, command);
    assert.ok(ms < COMMAND_OUTCOME_WAIT_MS - 50, `${command} did not wait (${ms.toFixed(0)} ms)`);
  }
  const arm = await send(admin, "item.arm", { itemId: "B1" });
  assert.equal(arm.status, "ok", JSON.stringify(arm.error));
  assert.equal(arm.data?.["applied"], undefined, "item.arm sends nothing");
});

test("no render node connected: a command accepted without one (show.start) replies at once, applied: false", { skip: NO_PREFLIGHT }, async () => {
  await start();
  const admin = await open("admin", ADMIN);
  assert.equal((await send(admin, "show.load", { packagePath: makePackage() }))["status"], "ok");
  const { reply, ms } = await timed(admin, "show.start");
  assert.equal(reply.status, "ok", JSON.stringify(reply.error));
  assert.equal(reply.data?.["applied"], false);
  assert.ok(ms < COMMAND_OUTCOME_WAIT_MS - 50, `no wait with nothing to answer (${ms.toFixed(0)} ms)`);
});

test("what is already back is neither undone nor named, and needs no resync", { skip: NO_PREFLIGHT }, async () => {
  const { admin, node } = await running((d) => (d.command === "view.ftb" && d.payload["on"] === true ? { kind: "hold" } : { kind: "ack" }));
  const other = await open("admin", ADMIN);
  const first = send(admin, "view.ftb", { on: true });
  assert.ok(await eventually(() => node.seen.some((d) => d.command === "view.ftb")), "view.ftb reached the render node");
  assert.equal((await send(other, "view.ftb", { on: false })).data?.["applied"], true);
  const resyncs = () => node.seen.filter((d) => d.command === "show.resync").length;
  const resyncsBefore = resyncs();
  const version = state.stateVersion;
  node.answerHeld("view.ftb", { kind: "refuse", code: "E_BAD_PAYLOAD", reason: "no" });
  const reply = await first;
  assert.equal(reply.status, "error");
  assert.deepEqual(reply.error?.details?.["restored"], []);
  assert.deepEqual(reply.error?.details?.["conflicted"], []);
  assert.equal(state.ftbActive, false);
  assert.equal(state.stateVersion, version, "nothing undone: no bump");
  await new Promise((r) => setTimeout(r, 150));
  assert.equal(resyncs(), resyncsBefore, "nothing left: no resync");
});

test("a command that ends up sending nothing (a cut to the item already on air) carries no applied and does not wait", { skip: NO_PREFLIGHT }, async () => {
  const { admin } = await running();
  const first = await send(admin, "view.cut", { itemRef: "A1" });
  assert.equal(first.data?.["applied"], true, "the first cut sends (as the take's resolution), and is applied");
  const { reply, ms } = await timed(admin, "view.cut", { itemRef: "A1" });
  assert.equal(reply.status, "ok");
  assert.equal(reply.data?.["applied"], undefined);
  assert.ok(ms < COMMAND_OUTCOME_WAIT_MS - 50, `no wait (${ms.toFixed(0)} ms)`);
});

test("the undo never reads another connection's change as the command's own: one run in the handler's yield stands", async () => {
  // dispatch() awaits its handler, and that await yields even for a
  // synchronous handler: a second command started in the same tick runs its
  // handler there. Its change must not be in what the first command undoes.
  const st = new ControlPlaneState();
  st.loadPackage(indexPackage(makePackage()));
  st.showState = "RUNNING";
  const outcomes: Array<(o: DirectiveOutcome) => void> = [];
  const deps: DispatchDeps = {
    state: st,
    bridge: new MockRenderBridge(),
    persistence: { onDirty: () => {}, flushNow: () => {} },
    awaitOutcome: () => new Promise<DirectiveOutcome>((resolve) => outcomes.push(resolve)),
  };
  const registry = buildRegistry(deps);
  const envelope = (command: string, payload: Record<string, unknown>) => ({ v: "0.3" as const, id: randomUUID(), command, payload });
  const a = dispatch(deps, registry, { connectionId: "a", role: "admin", envelope: envelope("view.ftb", { on: true }) });
  const b = dispatch(deps, registry, { connectionId: "b", role: "admin", envelope: envelope("preview.set", { itemRef: "B1" }) });
  assert.ok(await eventually(() => outcomes.length === 2), "both wait");
  outcomes[1]!({ kind: "applied" });
  assert.equal((await b).data["applied"], true);
  outcomes[0]!({ kind: "refused", code: "E_NOT_FOUND", reason: "no" });
  const refusal = await a.then(
    () => assert.fail("refused"),
    (e: unknown) => e as { code: string; details: Record<string, unknown> },
  );
  assert.equal(refusal.code, "E_NOT_FOUND");
  assert.deepEqual(refusal.details["restored"], ["ftbActive"]);
  assert.deepEqual(refusal.details["conflicted"], []);
  assert.equal(st.ftbActive, false, "the command's own change undone");
  assert.equal(st.previewItem, "B1", "the other connection's change stands");
  assert.equal(st.itemStateOf("B1"), "ARMED");
});

test("a map's or a set's key already back is neither undone nor named: an overlay shown, hidden on top, the show refused", { skip: NO_PREFLIGHT }, async () => {
  const { admin, node } = await running((d) => (d.command === "overlay.show" ? { kind: "hold" } : { kind: "ack" }));
  const other = await open("admin", ADMIN);
  const first = send(admin, "overlay.show", { overlayId: "bug" });
  assert.ok(await eventually(() => node.seen.some((d) => d.command === "overlay.show")), "overlay.show reached the render node");
  assert.equal((await send(other, "overlay.hide", { overlayId: "bug" })).data?.["applied"], true);
  const resyncs = () => node.seen.filter((d) => d.command === "show.resync").length;
  const resyncsBefore = resyncs();
  node.answerHeld("overlay.show", { kind: "refuse", code: "E_NOT_FOUND", reason: "no" });
  const reply = await first;
  assert.equal(reply.status, "error");
  assert.deepEqual(reply.error?.details?.["restored"], []);
  assert.deepEqual(reply.error?.details?.["conflicted"], []);
  assert.deepEqual([...state.visibleOverlays], []);
  await new Promise((r) => setTimeout(r, 150));
  assert.equal(resyncs(), resyncsBefore, "nothing left: no resync");
});

// ---------------------------------------------------------------------------
// SPEC v0.4.44 row 9 (C3b): an outcome that comes after the reply
// ---------------------------------------------------------------------------

/** Every frame of `kind` this socket receives from now on. */
function framesOf(ws: WebSocket, kind: string): Array<Record<string, unknown>> {
  const out: Array<Record<string, unknown>> = [];
  ws.on("message", (buf: Buffer) => {
    const m = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (m["kind"] === kind) out.push(m);
  });
  return out;
}

test("a refusal after the reply: the change is undone (one bump, one stateChange), audited directive.refusedLate, and its sender is told", { skip: NO_PREFLIGHT }, async () => {
  const { admin, node } = await running((d) => (d.command === "view.ftb" ? { kind: "hold" } : { kind: "ack" }));
  const pushes = framesOf(admin, "commandOutcome");
  const changes = framesOf(admin, "stateChange");
  const reply = await send(admin, "view.ftb", { on: true });
  assert.equal(reply.status, "ok");
  assert.equal(reply.data?.["applied"], false, "no outcome within the bound");
  assert.equal(state.ftbActive, true, "the change stands until an outcome comes");
  const sv = reply["stateVersion"] as number;
  const changesAtReply = changes.length;

  node.answerHeld("view.ftb", { kind: "refuse", code: "E_DISK", reason: "late" });
  assert.ok(await eventually(() => pushes.length === 1), "the sender is told");
  assert.equal(state.ftbActive, false, "undone");
  assert.equal(state.stateVersion, sv + 1, "one bump");
  assert.ok(await eventually(() => changes.length === changesAtReply + 1), "one stateChange for the undo");
  assert.equal(changes.at(-1)!["stateVersion"], sv + 1, "one stateChange, at the undo's version");
  const { v: _v, ...push } = pushes[0]!;
  assert.deepEqual(push, {
    kind: "commandOutcome",
    forRequest: reply["requestId"],
    command: "view.ftb",
    stateVersion: sv,
    outcome: "refused",
    code: "E_DISK",
    reason: "late",
    restored: ["ftbActive"],
    conflicted: [],
  });
  assert.ok(!("requestId" in pushes[0]!), "not a response: a frame with a requestId is one (§5.4)");
  const row = auditRows().find((r) => r["event"] === "directive.refusedLate");
  assert.ok(row, "audited");
  assert.deepEqual((row!["detail"] as Record<string, unknown>)["restored"], ["ftbActive"]);
});

test("an acknowledgement after the reply: its sender is told, and nothing moves", { skip: NO_PREFLIGHT }, async () => {
  const { admin, node } = await running((d) => (d.command === "view.ftb" ? { kind: "hold" } : { kind: "ack" }));
  const pushes = framesOf(admin, "commandOutcome");
  const reply = await send(admin, "view.ftb", { on: true });
  assert.equal(reply.data?.["applied"], false);
  const sv = state.stateVersion;
  node.answerHeld("view.ftb", { kind: "ack" });
  assert.ok(await eventually(() => pushes.length === 1), "the sender is told");
  assert.equal(pushes[0]!["outcome"], "applied");
  assert.equal(pushes[0]!["forRequest"], reply["requestId"]);
  assert.equal(state.ftbActive, true);
  assert.equal(state.stateVersion, sv, "no bump");
  assert.ok(!auditRows().some((r) => r["event"] === "directive.refusedLate"), "an acknowledgement audits no late refusal");
});

test("a refusal after the reply, of a field another command changed since: left, named, and the render node resynced", { skip: NO_PREFLIGHT }, async () => {
  const { admin, node } = await running((d) => (d.command === "preview.set" && d.payload["itemRef"] === "A1" ? { kind: "hold" } : { kind: "ack" }));
  const pushes = framesOf(admin, "commandOutcome");
  const first = await send(admin, "preview.set", { itemRef: "A1" });
  assert.equal(first.data?.["applied"], false);
  assert.equal((await send(admin, "preview.set", { itemRef: "B1" })).data?.["applied"], true);
  const resyncsBefore = node.seen.filter((d) => d.command === "show.resync").length;
  node.answerHeld("preview.set", { kind: "refuse", code: "E_NOT_FOUND", reason: "no" });
  assert.ok(await eventually(() => pushes.length === 1), "the sender is told");
  assert.deepEqual(pushes[0]!["restored"], []);
  assert.deepEqual(pushes[0]!["conflicted"], ["previewItem", "itemStates[A1]"]);
  assert.equal(state.previewItem, "B1", "the later change stands");
  assert.ok(await eventually(() => node.seen.filter((d) => d.command === "show.resync").length > resyncsBefore), "the render node is resynced");
  assert.ok(auditRows().some((r) => r["event"] === "directive.refusalNotUndone"), "the conflict is audited");
});

test("a refusal after the reply whose sender has gone is still undone", { skip: NO_PREFLIGHT }, async () => {
  const { admin, node } = await running((d) => (d.command === "view.ftb" ? { kind: "hold" } : { kind: "ack" }));
  const other = await open("admin", ADMIN);
  assert.equal((await send(other, "view.ftb", { on: true })).data?.["applied"], false);
  other.close();
  await new Promise((r) => setTimeout(r, 50));
  node.answerHeld("view.ftb", { kind: "refuse", code: "E_DISK", reason: "late" });
  assert.ok(await eventually(() => state.ftbActive === false), "undone");
  assert.ok(auditRows().some((r) => r["event"] === "directive.refusedLate"), "the late refusal is audited");
  assert.equal((await send(admin, "show.getState", {})).status, "ok", "and the control plane carries on");
});

test("only the last unconfirmed commands are kept: a refusal of one dropped from the keep is audited only, as before", { skip: NO_PREFLIGHT }, async () => {
  await start({ lateOutcomesKept: 1 });
  const node = await renderNode((d) => (d.command === "view.ftb" ? { kind: "hold" } : { kind: "ack" }));
  const admin = await open("admin", ADMIN);
  assert.equal((await send(admin, "show.load", { packagePath: makePackage() }))["status"], "ok");
  assert.equal((await send(admin, "show.start", {}))["status"], "ok");
  assert.equal((await send(admin, "view.ftb", { on: true })).data?.["applied"], false);
  assert.equal((await send(admin, "view.ftb", { on: false })).data?.["applied"], false, "the second pushes the first out of a keep of one");
  node.answerHeld("view.ftb", { kind: "refuse", code: "E_DISK", reason: "first" });
  assert.ok(await eventually(() => auditRows().some((r) => r["event"] === "directive.refused")), "the refusal is audited");
  await new Promise((r) => setTimeout(r, 50));
  assert.ok(!auditRows().some((r) => r["event"] === "directive.refusedLate"), "not kept: not undone");
  node.answerHeld("view.ftb", { kind: "refuse", code: "E_DISK", reason: "second" });
  assert.ok(await eventually(() => auditRows().some((r) => r["event"] === "directive.refusedLate")), "the kept one is");
});

// SPEC v0.4.45 row 6 and v0.4.46 row 42: the stream key file is the custom
// place until one is set. A stream.start with no url goes to it; one that
// names its own keeps it.
test("a stream.start with no url carries the key file's target to the engine; one with its own url keeps it", { skip: NO_PREFLIGHT }, async () => {
  const keyFile = join(tempDir("nbe-stream-url-"), "stream-url");
  writeFileSync(keyFile, "rtmps://live.example.com/app/the-key\n", { mode: 0o600 });
  await start({ streamPlaces: new StreamPlaces(null, keyFile) });
  const node = await renderNode();
  const admin = await open("admin", ADMIN);
  assert.equal((await send(admin, "show.load", { packagePath: makePackage() }))["status"], "ok");
  assert.equal((await send(admin, "show.start", {}))["status"], "ok");
  assert.equal((await send(admin, "stream.start", {}))["status"], "ok");
  assert.ok(await eventually(() => node.seen.some((d) => d.command === "stream.start")));
  assert.deepEqual(node.seen.find((d) => d.command === "stream.start")?.payload["places"], [{ id: "custom", url: "rtmps://live.example.com/app/the-key" }]);
  assert.equal((await send(admin, "stream.stop", {}))["status"], "ok");
  assert.equal((await send(admin, "stream.start", { url: "rtmp://127.0.0.1:1935/live/own" }))["status"], "ok");
  assert.ok(await eventually(() => node.seen.filter((d) => d.command === "stream.start").length === 2));
  const own = node.seen.filter((d) => d.command === "stream.start")[1]?.payload;
  assert.equal(own?.["url"], "rtmp://127.0.0.1:1935/live/own");
  assert.equal(own?.["places"], undefined, "and goes nowhere else");
});

// AC-5 (the operator's rulings of 2026-12-18): the show's dropped-frame record.
async function recordedShow(during: (node: Awaited<ReturnType<typeof renderNode>>) => Promise<void>): Promise<{
  rec: Record<string, unknown>;
  lines: string[];
  admin: WebSocket;
  dir: string;
}> {
  const dir = tempDir("nbe-show-records-");
  const lines: string[] = [];
  await start({ showRecordDir: dir, showRecordLog: (l) => lines.push(l) });
  const node = await renderNode();
  node.report(5);
  const admin = await open("admin", ADMIN);
  assert.equal((await send(admin, "show.load", { packagePath: makePackage() }))["status"], "ok");
  assert.equal((await send(admin, "show.start", {}))["status"], "ok");
  assert.equal(readdirSync(dir).filter((f) => f.endsWith(".json")).length, 1, "the record opens with the show");
  await during(node);
  const file = readdirSync(dir).find((f) => f.endsWith(".json"))!;
  return { rec: JSON.parse(readFileSync(join(dir, file), "utf8")) as Record<string, unknown>, lines, admin, dir };
}
const tick = (ms = 120) => new Promise((r) => setTimeout(r, ms));

test("the show's dropped-frame record: the counter's rise from show.start to show.stop, proven, in the folder and the log", { skip: NO_PREFLIGHT }, async () => {
  const { rec, lines } = await recordedShow(async (node) => {
    for (const d of [5, 5, 6, 8, 8]) {
      node.report(d);
      await tick();
    }
    assert.equal((await send(await open("admin", ADMIN), "show.stop", {}))["status"], "ok");
  });
  assert.equal(rec["ended"], "show.stop");
  assert.equal(rec["droppedAtStart"], 5, "the drops before the start are not the show's");
  assert.equal(rec["dropped"], 3);
  assert.equal(rec["proven"], true, JSON.stringify(rec["notProven"]));
  assert.equal(lines.length, 1);
  assert.match(lines[0]!, /^show 0m0\ds: 3 dropped View frames \(proven: one engine, max gap 0\.\d s\)$/);
});

test("an engine whose counter starts again mid-show is a restart: its drops are added, and the record is not proven", { skip: NO_PREFLIGHT }, async () => {
  const { rec } = await recordedShow(async (node) => {
    for (const d of [5, 7, 1, 2]) {
      node.report(d);
      await tick();
    }
    assert.equal((await send(await open("admin", ADMIN), "show.stop", {}))["status"], "ok");
  });
  assert.equal(rec["dropped"], 4, "2 on the first engine, 2 on the second");
  assert.equal(rec["proven"], false);
  assert.deepEqual(rec["notProven"], ["engine-restarted"]);
});

test("a control plane that closes mid-show ends the record as cp-shutdown, not proven", { skip: NO_PREFLIGHT }, async () => {
  const { dir } = await recordedShow(async (node) => {
    node.report(5);
    await tick();
  });
  await server!.close();
  server = null;
  const rec = JSON.parse(readFileSync(join(dir, readdirSync(dir).find((f) => f.endsWith(".json"))!), "utf8")) as Record<string, unknown>;
  assert.equal(rec["ended"], "cp-shutdown");
  assert.equal(rec["proven"], false);
});
