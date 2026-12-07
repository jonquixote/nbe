//! The operator's order of 2026-12-07: when the engine restarts, a visible
//! note says the operator's audio settings were reset. A restarted engine is
//! re-sent the show (show.resync), which carries no audio state, so changes
//! made since the load are gone; `audio.settingsReset` names them.

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import WebSocket from "ws";

import { AuditLog } from "./audit.js";
import { PROTOCOL_VERSION } from "./protocol.js";
import { createControlPlaneServer, type ControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { NO_PREFLIGHT } from "./test-preflight.js";
import { tempDir } from "./test-tmp.js";

const ADMIN = "admin-token";
const RENDER = "render-token";
process.env.NBE_PREFLIGHT_TIMEOUT_MS ??= "5000";

function makePackage(): string {
  const dir = tempDir("nbe-restart-audio-");
  mkdirSync(join(dir, "media"), { recursive: true });
  writeFileSync(join(dir, "media", "fallback.png"), "png");
  writeFileSync(join(dir, "media", "A1.png"), "png");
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
        { id: "A1_clip", kind: "image", source: "media/A1.png" },
      ],
      scenes: [{ id: "SCN_A1", elements: [{ id: "main", kind: "clip", z: 1, assetId: "A1_clip" }] }],
      rundown: { id: "R", items: [{ id: "A1", kind: "sceneRef", sceneRef: "SCN_A1" }] },
      control: { bindings: [] },
    }),
  );
  return dir;
}

async function open(server: ControlPlaneServer, role: "admin" | "render", token: string): Promise<WebSocket> {
  const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${token}`, "x-nbe-role": role } });
  await new Promise<void>((res, rej) => {
    ws.once("open", () => res());
    ws.once("error", rej);
  });
  return ws;
}

function send(ws: WebSocket, command: string, payload: Record<string, unknown> = {}): Promise<Record<string, unknown>> {
  const id = randomUUID();
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`no response to ${command}`)), 15_000);
    const onMsg = (buf: Buffer) => {
      const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
      if (msg["requestId"] !== id) return;
      clearTimeout(timer);
      ws.off("message", onMsg);
      resolve(msg);
    };
    ws.on("message", onMsg);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

/** An engine process `id`: says hello, acks every directive. */
async function engine(server: ControlPlaneServer, state: ControlPlaneState, id: string): Promise<WebSocket> {
  const ws = await open(server, "render", RENDER);
  ws.on("message", (buf: Buffer) => {
    const m = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
    if (m["kind"] === "directive") ws.send(JSON.stringify({ v: PROTOCOL_VERSION, kind: "appliedStateVersion", stateVersion: m["stateVersion"] }));
  });
  ws.send(
    JSON.stringify({
      v: PROTOCOL_VERSION,
      kind: "engineHello",
      engineInstanceId: id,
      startedAtMs: Date.now(),
      showRunning: false,
      masterFrame: null,
      lastAppliedStateVersion: state.stateVersion,
      package: null,
      viewItem: null,
      viewItemStartFrame: null,
      previewItem: null,
      visibleOverlays: [],
      fallbackActive: false,
      recording: false,
      streamTransportState: "none",
    }),
  );
  await new Promise((r) => setTimeout(r, 100));
  return ws;
}

const ids = (state: ControlPlaneState) => state.alerts.map((a) => a.id);

test("an engine restart after operator audio changes raises audio.settingsReset naming them; a restart without any says nothing", { skip: NO_PREFLIGHT }, async (t) => {
  const state = new ControlPlaneState();
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render" } },
    audit: new AuditLog(join(tempDir("nbe-restart-audio-audit-"), "audit.jsonl")),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
  });
  const sockets: WebSocket[] = [];
  t.after(async () => {
    for (const s of sockets) s.close();
    await server.close();
  });
  const admin = await open(server, "admin", ADMIN);
  sockets.push(admin);
  const a = await engine(server, state, "engine-a");
  sockets.push(a);
  const load = await send(admin, "show.load", { packagePath: makePackage() });
  assert.equal(load["status"], "ok", JSON.stringify(load));
  assert.ok(await server.awaitApplied(Number(load["stateVersion"]), 3000));

  // A restart with no operator audio changes: nothing lost, nothing said.
  a.close();
  await new Promise((r) => setTimeout(r, 100));
  const b = await engine(server, state, "engine-b");
  sockets.push(b);
  assert.ok(!ids(state).includes("audio.settingsReset"), JSON.stringify(state.alerts));

  const set = await send(admin, "audio.compressor.set", { preset: "voice" });
  assert.equal(set["status"], "ok", JSON.stringify(set));
  b.close();
  await new Promise((r) => setTimeout(r, 100));
  sockets.push(await engine(server, state, "engine-c"));
  const note = state.alerts.find((x) => x.id === "audio.settingsReset");
  assert.ok(note, `the restart is noted: ${JSON.stringify(state.alerts)}`);
  assert.equal(note.severity, "warning");
  assert.match(note.reason, /not re-applied \(audio\.compressor\.set \(1\)\); set them again$/);

  assert.equal((await send(admin, "audio.compressor.set", { preset: "voice" }))["status"], "ok");
  assert.ok(!ids(state).includes("audio.settingsReset"), "re-sent: the note clears");
});
