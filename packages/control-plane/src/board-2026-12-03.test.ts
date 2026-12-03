//! The board session of 2026-12-03, replayed without the deck: the first
//! show's rundown (A1 A2 A3 | B1 B2 B3 | C1, A1 B1 C1 timed), the first
//! show's deck spec, the bridge and the real control plane. No engine: a
//! timed item's end is the engine's `end` event, applied as the server
//! applies it (`state.markDone`). Each press is the deck key the board pressed.
//!
//! Defect 1: after a take the Preview is empty, and NEXT went back to the
//! first READY item in the rundown (A3 on air, A2 READY again → A2), not on
//! from the item on air (→ B1).
//! Defect 2: after FALLBACK, picking A1 was refused E_FORBIDDEN_STATE with no
//! reason on the bridge's line. The reason: A1 is timed and had played, so it
//! was DONE; preview.set takes READY or ARMED only. Fallback itself refuses
//! nothing: a READY pick and TAKE leave it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import WebSocket from "ws";

import { AuditLog } from "./audit.js";
import { packageShow, startCompanionBridge, type PressResult } from "./companion-bridge.js";
import { readDeckSpec, resolveDeckSpec } from "./deck-spec.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";
import { NO_PREFLIGHT } from "./test-preflight.js";

const REPO = new URL("../../../", import.meta.url).pathname;
const FIRST_SHOW = join(REPO, "shows/first_show");
const DECK = join(REPO, "packages/control-plane/decks/first-show.deck.json");

/** The first show's rundown ids and timings; stub media. */
const RUNDOWN: Array<[string, number | null]> = [
  ["A1", 150], ["A2", null], ["A3", null], ["B1", 300], ["B2", null], ["B3", null], ["C1", 150],
];

function makePackage(): string {
  const dir = tempDir("nbe-board-pkg-");
  mkdirSync(join(dir, "media"), { recursive: true });
  const ids = RUNDOWN.map(([id]) => id);
  for (const f of ["fallback", ...ids]) writeFileSync(join(dir, "media", `${f}.png`), "png");
  writeFileSync(
    join(dir, "manifest.json"),
    JSON.stringify({
      manifestVersion: "0.4",
      network: { id: "nbe", name: "Test" },
      show: {
        id: "show-1",
        title: "Test",
        video: { width: 1920, height: 1080, frameRate: 30, colorSpace: "rec709" },
        audio: { sampleRate: 48000, loudnessTargetLufs: -16, truePeakDbtp: -1.5 },
        fallbackAssetId: "fallback",
      },
      assets: [
        { id: "fallback", kind: "image", source: "media/fallback.png" },
        ...ids.map((a) => ({ id: `${a}_clip`, kind: "image", source: `media/${a}.png` })),
      ],
      scenes: ids.map((a) => ({ id: `SCN_${a}`, elements: [{ id: "main", kind: "clip", z: 1, assetId: `${a}_clip` }] })),
      rundown: {
        id: "R",
        items: RUNDOWN.map(([a, d]) => ({ id: a, kind: "sceneRef", sceneRef: `SCN_${a}`, ...(d === null ? {} : { durationFrames: d }) })),
      },
      control: { bindings: [] },
    }),
  );
  return dir;
}

function send(ws: WebSocket, command: string, payload: Record<string, unknown>): Promise<Record<string, unknown>> {
  const id = randomUUID();
  return new Promise((resolve) => {
    const on = (buf: Buffer): void => {
      const m = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
      if (m["requestId"] !== id) return;
      ws.off("message", on);
      resolve(m);
    };
    ws.on("message", on);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

async function board(t: import("node:test").TestContext) {
  const OP = `op-${randomUUID()}`;
  const ADMIN = `admin-${randomUUID()}`;
  const state = new ControlPlaneState();
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [OP]: "operator", [ADMIN]: "admin" } },
    audit: new AuditLog(join(tempDir("nbe-board-audit-"), "audit.jsonl")),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
  });
  t.after(() => server.close());
  const cpUrl = `ws://127.0.0.1:${server.port}/nbe/v0.3`;
  const admin = new WebSocket(cpUrl, { headers: { authorization: `Bearer ${ADMIN}`, "x-nbe-role": "admin" } });
  t.after(() => admin.terminate());
  await new Promise<void>((resolve, reject) => {
    admin.once("open", () => resolve());
    admin.once("error", reject);
  });
  const load = await send(admin, "show.load", { packagePath: makePackage() });
  assert.equal(load["status"], "ok", JSON.stringify(load));

  const { show } = packageShow(FIRST_SHOW);
  const spec = resolveDeckSpec(readDeckSpec(DECK), show);
  const lines: string[] = [];
  const bridge = await startCompanionBridge({ port: 0, cpUrl, token: OP, profileId: "bridge", show, spec, log: (l) => lines.push(l) });
  t.after(() => bridge.close());
  for (let i = 0; i < 100 && !lines.some((l) => l.startsWith("control plane connected")); i++) await new Promise((r) => setTimeout(r, 20));
  assert.ok(lines.some((l) => l.startsWith("control plane connected")), lines.join("\n"));

  const press = (key: string): Promise<PressResult> => bridge.press({ page: 0, bank: 1, key });
  /** Press a key; ok, the Preview afterwards; else the refusal's code. */
  const step = async (key: "preview-next" | "preview-prev"): Promise<string> => {
    const r = await press(key);
    return r.httpStatus === 200 ? String(state.previewItem) : `refused ${(r.body["error"] as { code?: string }).code}`;
  };
  const take = async (): Promise<void> => {
    const r = await press("take");
    assert.equal(r.httpStatus, 200, JSON.stringify(r.body));
  };
  /** The engine's `end` for a timed item on air (what server.ts applies). */
  const ended = (itemRef: string): void => state.markDone(itemRef);
  return { state, lines, press, step, take, ended };
}

test("board 12-03 defect 1: NEXT after a take steps on from the item on air, across A→B→C, and stops at the end", { skip: NO_PREFLIGHT, timeout: 30000 }, async (t) => {
  const { state, step, take, ended, press } = await board(t);

  // The board's sequence: A1 picked and taken; A1 ends (timed).
  assert.equal((await press("item-A1")).httpStatus, 200);
  await take();
  ended("A1");
  assert.equal(state.previewItem, null, "a take empties the Preview");

  const walk: string[] = [];
  for (let i = 0; i < 6; i++) {
    walk.push(await step("preview-next"));
    await take();
    if (state.viewItem === "B1") ended("B1");
  }
  assert.deepEqual(walk, ["A2", "A3", "B1", "B2", "B3", "C1"], "NEXT from the item on air, each time, across both group boundaries");
  ended("C1");
  assert.equal(await step("preview-next"), "refused BRIDGE_NO_ITEM", "C1 on air, nothing after it: no wrap");
  assert.equal(state.previewItem, null);
});

test("board 12-03 defect 1: PREV and NEXT from a set Preview; no wrap at either end; PREV on an empty Preview does nothing", { skip: NO_PREFLIGHT, timeout: 30000 }, async (t) => {
  const { state, step, take, press } = await board(t);

  // Nothing on air, Preview empty: NEXT is the first item; PREV does nothing.
  assert.equal(await step("preview-prev"), "refused BRIDGE_NO_ITEM");
  assert.equal(await step("preview-next"), "A1");
  assert.equal(await step("preview-prev"), "refused BRIDGE_NO_ITEM", "A1 in Preview: no wrap past the start");
  assert.equal(state.previewItem, "A1");

  // Across the A→B boundary both ways, from a set Preview.
  assert.equal((await press("item-A3")).httpStatus, 200);
  assert.equal(await step("preview-next"), "B1");
  assert.equal(await step("preview-prev"), "A3");

  // The far end: C1 in Preview, NEXT sends nothing.
  assert.equal((await press("item-C1")).httpStatus, 200);
  assert.equal(await step("preview-next"), "refused BRIDGE_NO_ITEM", "C1 in Preview: no wrap past the end");
  assert.equal(await step("preview-prev"), "B3");

  // B3 taken: Preview empty, PREV still does nothing (decision 5, unchanged).
  await take();
  assert.equal(state.viewItem, "B3");
  assert.equal(await step("preview-prev"), "refused BRIDGE_NO_ITEM");
  assert.equal(state.previewItem, null);
});

test("board 12-03 defect 2: in fallback, a played timed item is refused with its reason on the bridge line; a READY pick and TAKE leave fallback", { skip: NO_PREFLIGHT, timeout: 30000 }, async (t) => {
  const { state, lines, press, take, ended } = await board(t);

  // As at the board: A1 played to its end, C1 on air and ended, then FALLBACK.
  assert.equal((await press("item-A1")).httpStatus, 200);
  await take();
  ended("A1");
  assert.equal((await press("item-C1")).httpStatus, 200);
  await take();
  ended("C1");
  assert.equal((await press("fallback")).httpStatus, 200);
  assert.equal(state.fallbackActive, true);

  // A1 is DONE: refused, and the bridge's line says why.
  const pick = await press("item-A1");
  assert.equal(pick.httpStatus, 409);
  const err = pick.body["error"] as { code: string; message: string };
  assert.equal(err.code, "E_FORBIDDEN_STATE");
  assert.match(err.message, /A1 is DONE/);
  const line = lines.find((l) => / item-A1 preview\.set refused /.test(l) || /0\/1\/item-A1 preview\.set refused/.test(l));
  assert.ok(line, lines.join("\n"));
  assert.match(line!, /code=E_FORBIDDEN_STATE: item A1 is DONE/, "the reason is on the bridge's line");

  // TAKE with nothing in Preview: refused, with its reason.
  const bare = await press("take");
  assert.equal(bare.httpStatus, 409);
  assert.ok(lines.some((l) => /view\.take refused code=E_FORBIDDEN_STATE: no preview item armed/.test(l)), lines.join("\n"));
  assert.equal(state.fallbackActive, true, "nothing taken: still in fallback");

  // The way out: a READY item, then TAKE. Fallback refuses neither.
  assert.equal((await press("item-A2")).httpStatus, 200, "preview.set is not refused during fallback");
  await take();
  assert.equal(state.viewItem, "A2");
  assert.equal(state.fallbackActive, false, "a take leaves fallback");
});
