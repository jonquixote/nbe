//! Divergence evidence for the unrouted-command set (split-brain C1): the
//! commands below forward to the engine, which has no route for them. On
//! main they answer `ok`, change the control plane's belief, and forward a
//! directive the engine acknowledges and ignores — the operator is told
//! something aired that did not. These legs assert the on-air truth their
//! refusal (or, for the item commands, their honest control-plane-only
//! effect) requires, against the real engine:
//!
//! - `element.toggle` / `element.set` (incl. a `chromaKey` patch),
//!   `scene.arm` / `scene.apply`, `guest.setLayout`, `guest.placeholder`:
//!   refused `E_UNSUPPORTED_FEATURE`, nothing changes, nothing is sent
//!   to the engine. An undeclared id is `E_NOT_FOUND` first.
//! - `guest.configureReturn`: the one return the engine renders (program
//!   minus self, other guests in, unity, unmuted) is kept and forwards
//!   nothing; anything else is refused, naming what cannot be set.
//! - `item.arm` / `item.unarm` / `item.reset`: `ok`, the control plane's
//!   item state moves, nothing is forwarded — the engine holds no item
//!   state and has no route for them.
//!
//! The C1 stack (SPEC v0.4.44 row 1 in that stack) is what makes these
//! pass; on main the refusal/forwarding legs fail by design. The
//! `E_NOT_FOUND` guards and the positive control pass either way, so a
//! green rig cannot be a dead bridge. Mock-level twins live in
//! `truthful-commands.test.ts` (C1 stack); this file pins the wire: a
//! recording sender on the bridge's registration sees every frame the
//! control plane actually sends the real engine.
//!
//! Not in `npm test`: it needs the engine binary. Run locally, after
//! `cargo build --release -p nbe-engine`:
//!   node --import tsx --test src/unrouted-commands.e2e.ts

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { spawn, type ChildProcess } from "node:child_process";
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { createControlPlaneServer, type ControlPlaneServer } from "./server.js";
import { ControlPlaneState, type PackageInfo } from "./state.js";
import { WsRenderBridge, type RenderDirective, type RenderSender } from "./render-bridge.js";
import { tempDir } from "./test-tmp.js";

const ADMIN = "admin-token";
const RENDER = "render-token";
const REPO = resolve(import.meta.dirname, "../../..");
const ENGINE_BIN = resolve(process.env.NBE_ENGINE_BIN ?? join(REPO, "target/release/nbe-engine"));
const APPLY_MS = 10_000;

const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));
const stripAnsi = (s: string): string => s.replace(/\x1b\[[0-9;]*m/g, "");

interface Rig {
  server: ControlPlaneServer;
  state: ControlPlaneState;
  engine: ChildProcess;
  log: string[];
  ws: WebSocket;
  /** Commands the control plane sent toward the engine since the last drain. */
  drainSent: () => string[];
  close: () => Promise<void>;
}

function seedPackage(state: ControlPlaneState): void {
  const pkg: PackageInfo = {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: undefined,
    items: new Map([
      ["A", { id: "A", kind: "sceneRef", sceneRef: "S1" }],
      ["B", { id: "B", kind: "sceneRef", sceneRef: "S1" }],
    ]),
    sequences: new Set(["R"]),
    scenes: new Map([["S1", { elements: [{ id: "E1", kind: "graphic" }] }]]),
    elements: new Map([["E1", { id: "E1", kind: "graphic" }]]),
    overlays: new Set(),
    templates: new Set(),
    breakingTemplates: new Set(),
    tickerExists: false,
    clockElements: new Set(),
    plugins: new Set(),
    automationRules: new Set(),
    automation: [],
    bindings: new Map(),
    assets: new Map([["ASSET1", "asset1.mp4"]]),
    transitionPresets: new Map(),
    fallbackAssetId: undefined,
  };
  state.loadPackage(pkg);
}

async function rig(): Promise<Rig> {
  assert.ok(existsSync(ENGINE_BIN), `the engine binary must be built: ${ENGINE_BIN} (cargo build --release -p nbe-engine)`);
  const state = new ControlPlaneState();
  seedPackage(state);
  const sent: string[] = [];
  const register = WsRenderBridge.prototype.register;
  // Forward `onDrop` too: the C2 stack's `register(send, onDrop)` heals
  // dropped directives through it, and a one-argument wrapper would
  // silently disable that here. (On main `register` takes no second
  // argument; passing one is ignored.)
  WsRenderBridge.prototype.register = function (
    this: WsRenderBridge,
    send: RenderSender,
    onDrop?: (frame: RenderDirective) => void,
  ) {
    const wrapped: RenderSender = (frame) => {
      sent.push(frame.command);
      return send(frame);
    };
    return (register as unknown as (
      s: RenderSender,
      o?: (frame: RenderDirective) => void,
    ) => ReturnType<typeof register>).call(this, wrapped, onDrop);
  };
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render" } },
    audit: new AuditLog(join(tempDir("nbe-unrouted-audit-"), "audit.jsonl")),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
  });
  const log: string[] = [];
  const engine = spawn(ENGINE_BIN, [], {
    env: {
      ...process.env,
      NBE_CP_URL: `ws://127.0.0.1:${server.port}/nbe/v0.3`,
      NBE_RENDER_TOKEN: RENDER,
      NBE_AUDIO_SINK: process.env.NBE_AUDIO_SINK ?? "null",
      NBE_HOUSE_RATE: "30",
      RUST_LOG: "warn,nbe_engine::directive=info",
      NO_COLOR: "1",
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  for (const s of [engine.stdout, engine.stderr]) {
    s?.on("data", (b: Buffer) => {
      for (const line of stripAnsi(b.toString()).split("\n")) if (line.trim()) log.push(line);
    });
  }
  // A setup throw must not leak the engine, the server, or the patched
  // prototype: the tests' `finally` only starts once `rig()` returns.
  let ws: WebSocket | undefined;
  try {
    const deadline = Date.now() + APPLY_MS;
    while (server.wsBridge.renderNodeCount() !== 1) {
      if (Date.now() > deadline) throw new Error(`engine never registered:\n${log.join("\n")}`);
      await sleep(20);
    }
    assert.ok(await server.awaitApplied(state.stateVersion, APPLY_MS), "the engine applies its handshake resync");
    ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, {
      headers: { authorization: `Bearer ${ADMIN}`, "x-nbe-role": "admin" },
    });
    await new Promise<void>((res, rej) => {
      ws!.once("open", () => res());
      ws!.once("error", rej);
    });
  } catch (err) {
    engine.kill("SIGKILL");
    ws?.close();
    await server.close().catch(() => {});
    WsRenderBridge.prototype.register = register;
    throw err;
  }
  sent.length = 0;
  return {
    server,
    state,
    engine,
    log,
    ws: ws!,
    drainSent: () => sent.splice(0, sent.length),
    close: async () => {
      engine.kill("SIGKILL");
      ws!.close();
      await server.close();
      WsRenderBridge.prototype.register = register;
    },
  };
}

interface Reply {
  status: unknown;
  error?: { code?: unknown; message?: unknown };
  stateVersion?: unknown;
}

async function send(r: Rig, command: string, payload: Record<string, unknown>): Promise<Reply> {
  const id = randomUUID();
  const reply = new Promise<Reply>((res, rej) => {
    const timer = setTimeout(() => {
      r.ws.off("message", onMsg);
      rej(new Error(`no reply to ${command} within ${APPLY_MS} ms`));
    }, APPLY_MS);
    const onMsg = (buf: Buffer) => {
      const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
      if (msg.requestId !== id) return;
      clearTimeout(timer);
      r.ws.off("message", onMsg);
      res(msg as unknown as Reply);
    };
    r.ws.on("message", onMsg);
  });
  r.ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  return reply;
}

function expectRefused(reply: Reply, code: string, message: RegExp): void {
  assert.equal(reply.status, "error", `expected a refusal, got ${JSON.stringify(reply)}`);
  assert.equal(reply.error?.code, code, JSON.stringify(reply));
  assert.match(String(reply.error?.message), message);
}

/** The engine is still registered at the end: an empty send-record from a dead bridge proves nothing. */
function expectEngineLive(r: Rig): void {
  assert.equal(r.server.wsBridge.renderNodeCount(), 1, "the engine left the rig mid-test");
}

function expectOk(reply: Reply): number {
  assert.equal(reply.status, "ok", JSON.stringify(reply));
  return reply.stateVersion as number;
}

test("element and scene commands for declared ids are refused as unbuilt, change nothing and send nothing", async () => {
  const r = await rig();
  try {
    let reply = await send(r, "element.toggle", { elementId: "E1", visible: false });
    expectRefused(reply, "E_UNSUPPORTED_FEATURE", /no render route in this build/);
    assert.deepEqual(r.drainSent(), [], "element.toggle forwarded a directive");
    assert.equal(r.state.elementOverrides.has("E1"), false, "element.toggle recorded an override");

    reply = await send(r, "element.set", { elementId: "E1", patch: { chromaKey: { enabled: true, color: "green" } } });
    expectRefused(reply, "E_UNSUPPORTED_FEATURE", /no render route in this build/);
    assert.deepEqual(r.drainSent(), [], "element.set forwarded a directive");
    assert.equal(r.state.elementOverrides.has("E1"), false, "element.set recorded an override");

    reply = await send(r, "scene.arm", { sceneId: "S1" });
    expectRefused(reply, "E_UNSUPPORTED_FEATURE", /no render route in this build/);
    assert.deepEqual(r.drainSent(), [], "scene.arm forwarded a directive");
    assert.equal(r.state.sceneStates.get("S1"), undefined, "scene.arm moved the scene here");
    assert.equal(r.state.previewItem, null, "scene.arm named the scene as the preview item");

    reply = await send(r, "scene.apply", { sceneId: "S1", target: "view" });
    expectRefused(reply, "E_UNSUPPORTED_FEATURE", /no render route in this build/);
    assert.deepEqual(r.drainSent(), [], "scene.apply forwarded a directive");
    assert.equal(r.state.sceneStates.get("S1"), undefined, "scene.apply moved the scene here");
    expectEngineLive(r);
  } finally {
    await r.close();
  }
});

test("guest layout, placeholder and return: only the rendered return is kept, and it forwards nothing", async () => {
  const r = await rig();
  try {
    expectOk(await send(r, "guest.connect", { guestId: "G1", displayName: "Guest One", whipUrl: "http://127.0.0.1:8889/G1/whip" }));
    r.drainSent();
    const guest = () => {
      const g = r.state.guests.get("G1");
      assert.ok(g, "G1 connected");
      return g;
    };

    let reply = await send(r, "guest.setLayout", { guestId: "G1", layout: "pip" });
    expectRefused(reply, "E_UNSUPPORTED_FEATURE", /no render route in this build/);
    assert.deepEqual(r.drainSent(), [], "guest.setLayout forwarded a directive");
    assert.equal(guest().layout, "full", "guest.setLayout changed the layout here");

    reply = await send(r, "guest.placeholder", { guestId: "G1", assetId: "ASSET1" });
    expectRefused(reply, "E_UNSUPPORTED_FEATURE", /no render route in this build/);
    assert.deepEqual(r.drainSent(), [], "guest.placeholder forwarded a directive");
    assert.equal(guest().placeholderAssetId, undefined, "guest.placeholder stored a placeholder");

    reply = await send(r, "guest.configureReturn", {
      guestId: "G1",
      mode: "producerMix",
      includeOtherGuests: false,
      gainDb: -6,
      muted: true,
    });
    expectRefused(reply, "E_UNSUPPORTED_FEATURE", /cannot be set/);
    assert.match(String(reply.error?.message), /mode producerMix/);
    assert.match(String(reply.error?.message), /gainDb -6/);
    assert.match(String(reply.error?.message), /muted true/);
    assert.deepEqual(r.drainSent(), [], "guest.configureReturn forwarded a directive");
    assert.deepEqual(guest().returnConfig, { mode: "programMinusSelf", includeOtherGuests: true });

    reply = await send(r, "guest.configureReturn", {
      guestId: "G1",
      mode: "programMinusSelf",
      includeOtherGuests: true,
      gainDb: 0,
    });
    expectOk(reply);
    assert.deepEqual(r.drainSent(), [], "the exact return config forwarded a directive");
    assert.deepEqual(guest().returnConfig, { mode: "programMinusSelf", includeOtherGuests: true });
    expectEngineLive(r);
  } finally {
    await r.close();
  }
});

test("item arm, unarm and reset move only the control plane's state and forward nothing", async () => {
  const r = await rig();
  try {
    expectOk(await send(r, "item.arm", { itemId: "A" }));
    assert.equal(r.state.itemStateOf("A"), "ARMED");
    assert.deepEqual(r.drainSent(), [], "item.arm forwarded a directive the engine cannot route");

    expectOk(await send(r, "item.unarm", { itemId: "A" }));
    assert.equal(r.state.itemStateOf("A"), "READY");
    assert.deepEqual(r.drainSent(), [], "item.unarm forwarded a directive the engine cannot route");

    r.state.itemStates.set("A", "DONE");
    expectOk(await send(r, "item.reset", { itemId: "A" }));
    assert.equal(r.state.itemStateOf("A"), "READY");
    assert.deepEqual(r.drainSent(), [], "item.reset forwarded a directive the engine cannot route");
    expectEngineLive(r);
  } finally {
    await r.close();
  }
});

test("guards: undeclared ids are E_NOT_FOUND first, and a routed command still reaches the engine", async () => {
  const r = await rig();
  try {
    expectRefused(await send(r, "element.toggle", { elementId: "NOPE", visible: false }), "E_NOT_FOUND", /no such element/);
    expectRefused(await send(r, "scene.arm", { sceneId: "NOPE" }), "E_NOT_FOUND", /no such scene/);
    expectRefused(await send(r, "guest.setLayout", { guestId: "NOPE", layout: "pip" }), "E_NOT_FOUND", /no such guest/);
    // A connected guest naming an undeclared placeholder asset: the asset
    // check precedes the unbuilt refusal.
    expectOk(await send(r, "guest.connect", { guestId: "G1", displayName: "Guest One", whipUrl: "http://127.0.0.1:8889/G1/whip" }));
    r.drainSent();
    expectRefused(await send(r, "guest.placeholder", { guestId: "G1", assetId: "NOPE" }), "E_NOT_FOUND", /no such asset/);
    assert.deepEqual(r.drainSent(), [], "the placeholder guard forwarded a directive");

    // Positive control: the rig is live, the recorder sees real traffic,
    // and the engine applies a routed directive. `view.ftb {on: false}` is
    // routed on main and in the C1 stack alike (unlike `automation.hold`,
    // which forwards nothing since v0.4.44 row 1).
    const version = expectOk(await send(r, "view.ftb", { on: false }));
    assert.deepEqual(r.drainSent(), ["view.ftb"], "the control directive never reached the engine");
    assert.ok(await r.server.awaitApplied(version, APPLY_MS), "the engine applies the control directive");
    assert.equal(
      r.log.filter((l) => l.includes("directive refused")).length,
      0,
      "the engine refused a directive in this rig",
    );
  } finally {
    await r.close();
  }
});
