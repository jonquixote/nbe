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
import { packageShow, startCompanionBridge, type BridgeOptions, type PressResult } from "./companion-bridge.js";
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

async function board(t: import("node:test").TestContext, extra: (admin: WebSocket) => Partial<BridgeOptions> = () => ({})) {
  const OP = `op-${randomUUID()}`;
  const ADMIN = `admin-${randomUUID()}`;
  const state = new ControlPlaneState();
  const server = await createControlPlaneServer({
    // These tests are of other things than delivery: commands run with no
    // render node connected, as before SPEC v0.4.44 row 2.
    acceptCommandsWithoutRenderNode: true,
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
  const bridge = await startCompanionBridge({ port: 0, cpUrl, token: OP, profileId: "bridge", show, spec, log: (l) => lines.push(l), ...extra(admin) });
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

test("board 12-03 defect 1: PREV and NEXT from a set Preview; no wrap at either end; PREV with nothing on air and an empty Preview does nothing", { skip: NO_PREFLIGHT, timeout: 30000 }, async (t) => {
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

  // B3 taken: Preview empty; PREV steps back from the item on air (item 3, overnight brief).
  await take();
  assert.equal(state.viewItem, "B3");
  assert.equal(state.previewItem, null);
  assert.equal(await step("preview-prev"), "B2");
});

test("overnight 12-03 item 3: PREV after a take steps back from the item on air; nothing before A1 on air; round trips across A/B; both ends", { skip: NO_PREFLIGHT, timeout: 30000 }, async (t) => {
  const { state, step, take, press, ended } = await board(t);

  // A1 on air, Preview empty: PREV does nothing (no wrap to C1); NEXT gives A2.
  assert.equal((await press("item-A1")).httpStatus, 200);
  await take();
  assert.equal(await step("preview-prev"), "refused BRIDGE_NO_ITEM", "A1 on air: nothing before it, no wrap");
  assert.equal(state.previewItem, null, "the refused step changed nothing");
  assert.equal(await step("preview-next"), "A2");
  ended("A1");

  // Walk to B1 on air; after the take PREV goes to the item before it (A3),
  // then NEXT/PREV round trip across the A/B boundary from the Preview.
  for (const want of ["A3", "B1"]) {
    if (state.previewItem === null) assert.equal(await step("preview-next"), want);
    else assert.equal((await press(`item-${want}`)).httpStatus, 200);
    await take();
  }
  assert.equal(state.viewItem, "B1");
  assert.equal(await step("preview-prev"), "A3", "B1 on air: PREV is the item before it");
  assert.equal(await step("preview-next"), "B2", "A3 in Preview: NEXT skips B1 (on air, not previewable) to B2");
  assert.equal(await step("preview-prev"), "A3");
  assert.equal(await step("preview-prev"), "A2");
  assert.equal(await step("preview-prev"), "refused BRIDGE_NO_ITEM", "A1 is DONE: nothing previewable before A2, no wrap");
  assert.equal(state.previewItem, "A2");

  // The far end: C1 on air, Preview empty. NEXT does nothing; PREV gives B3.
  assert.equal((await press("item-C1")).httpStatus, 200);
  await take();
  assert.equal(await step("preview-next"), "refused BRIDGE_NO_ITEM", "C1 on air: nothing after it, no wrap");
  assert.equal(await step("preview-prev"), "B3");
});

test("board 12-03 item 5: with B1 on air, NEXT from A3 goes to B2 and PREV from B2 to A3; both result lines name the skipped item", { skip: NO_PREFLIGHT, timeout: 30000 }, async (t) => {
  const rig = await board(t);
  const { state, lines, step, take, press } = rig;

  // B1 on air (timed: PLAYING), A3 in Preview, as at the board.
  assert.equal((await press("item-B1")).httpStatus, 200);
  await take();
  assert.equal(state.viewItem, "B1");
  assert.equal((await press("item-A3")).httpStatus, 200);

  const at = lines.length;
  assert.equal(await step("preview-next"), "B2", "B1 is on air: preview.set would refuse it, so the step passes over it");
  assert.equal(await step("preview-prev"), "A3", "and back over it");
  const stepLines = lines.slice(at).filter((l) => l.startsWith("result "));
  assert.equal(stepLines.length, 2, stepLines.join("\n"));
  assert.match(stepLines[0]!, /^result \S+ 0\/1\/preview-next preview\.set ok stateVersion=\d+ itemRef=B2 skipped=B1:PLAYING$/);
  assert.match(stepLines[1]!, /^result \S+ 0\/1\/preview-prev preview\.set ok stateVersion=\d+ itemRef=A3 skipped=B1:PLAYING$/);

  // A step that passes nothing over says nothing extra.
  assert.equal(await step("preview-prev"), "A2");
  assert.match(lines.at(-1)!, /itemRef=A2$/);

  // At the board B1 was likely played out by then (taken 05:17:34, 10 s
  // long, NEXT at 05:19:00): on the View but DONE. Skipped the same way.
  const { ended } = rig;
  ended("B1");
  assert.equal(state.viewItem, "B1");
  assert.equal((await press("item-A3")).httpStatus, 200);
  assert.equal(await step("preview-next"), "B2");
  assert.match(lines.at(-1)!, /itemRef=B2 skipped=B1:DONE$/);
  assert.equal(await step("preview-prev"), "A3");
  assert.match(lines.at(-1)!, /itemRef=A3 skipped=B1:DONE$/);
});

test("overnight 12-03 item 2: the board's exact sequence before FALLBACK leaves A1 and C1 DONE, every other item READY", { skip: NO_PREFLIGHT, timeout: 30000 }, async (t) => {
  const { state, take, press, ended } = await board(t);
  const states = (): Record<string, string> => Object.fromEntries(RUNDOWN.map(([id]) => [id, state.itemStateOf(id)]));

  // A1 pick+take; A1's end 5 s later (the board's audit: an engine end 4.96 s after the take).
  assert.equal((await press("item-A1")).httpStatus, 200);
  await take();
  ended("A1");
  // Three NEXT+take as the board saw them (the old rule): A2, A3, A2. Picked
  // directly here, so the derivation does not depend on the step rule.
  for (const id of ["A2", "A3", "A2"]) {
    assert.equal((await press(`item-${id}`)).httpStatus, 200);
    await take();
  }
  // B1 pick+take; B2 taken 7.8 s later, before B1's 10 s end: no end for B1.
  assert.equal((await press("item-B1")).httpStatus, 200);
  await take();
  assert.equal((await press("item-B2")).httpStatus, 200);
  await take();
  // C1 pick+take; its end 5.0 s later.
  assert.equal((await press("item-C1")).httpStatus, 200);
  await take();
  ended("C1");
  assert.equal((await press("fallback")).httpStatus, 200);

  assert.deepEqual(states(), { A1: "DONE", A2: "READY", A3: "READY", B1: "READY", B2: "READY", B3: "READY", C1: "DONE" });
  assert.equal(state.viewItem, "C1");
  assert.equal(state.fallbackActive, true);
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

// ---------------------------------------------------------------------------
// Known limit 1 (2026-12-04), the operator's ruling of 2026-12-08 (2): a
// guarded RESET PLAYED key on the first show's deck (`reset-played.ts`).
// ---------------------------------------------------------------------------

const settle = (): Promise<void> => new Promise((r) => setTimeout(r, 40)); // past the 15 ms bounce threshold
const code = (r: PressResult): string | undefined => (r.body["error"] as { code?: string } | undefined)?.code;

test("known limit 1: RESET PLAYED arms on the first press, and the second resets every played item and nothing else", { skip: NO_PREFLIGHT, timeout: 30000 }, async (t) => {
  const { state, lines, press, take, ended } = await board(t);

  // Nothing has played: the confirmed press sends nothing and says so.
  assert.equal(code(await press("reset-played")), "BRIDGE_CONFIRM", "the first press arms");
  await settle();
  assert.equal(code(await press("reset-played")), "BRIDGE_NO_ITEM");
  assert.ok(lines.some((l) => /0\/1\/reset-played item\.reset not sent code=BRIDGE_NO_ITEM: no played item to reset$/.test(l)), lines.join("\n"));

  // A1 and C1 play to their ends; B3's media goes missing (a fault, not a play).
  for (const id of ["A1", "C1"]) {
    assert.equal((await press(`item-${id}`)).httpStatus, 200);
    await take();
    ended(id);
  }
  state.markMissing("B3");
  const before = state.stateVersion;

  // One press: armed, nothing sent.
  const first = await press("reset-played");
  assert.equal(first.httpStatus, 409);
  assert.equal(code(first), "BRIDGE_CONFIRM");
  assert.match((first.body["error"] as { message: string }).message, /rundown\.resetPlayed not sent: press the key again within 3 s to confirm/);
  assert.equal(state.itemStateOf("A1"), "DONE", "an armed key changes nothing");
  assert.equal(state.stateVersion, before);

  // The second press: every DONE item back to READY, in rundown order; MISSING kept.
  await settle();
  const second = await press("reset-played");
  assert.equal(second.httpStatus, 200, JSON.stringify(second.body));
  assert.deepEqual((second.body["data"] as { reset: string[] }).reset, ["A1", "C1"]);
  assert.equal(state.itemStateOf("A1"), "READY");
  assert.equal(state.itemStateOf("C1"), "READY");
  assert.equal(state.itemStateOf("B3"), "MISSING", "a fault is not a play: the reset leaves it for the operator to see");
  assert.ok(lines.some((l) => /0\/1\/reset-played item\.reset ok stateVersion=\d+ reset=A1,C1$/.test(l)), lines.join("\n"));

  // The played item can be picked and taken again: the limit is gone.
  assert.equal((await press("item-A1")).httpStatus, 200);
  await take();
  assert.equal(state.viewItem, "A1");

  // A third press re-arms rather than sending again.
  assert.equal(code(await press("reset-played")), "BRIDGE_CONFIRM");
});

test("known limit 1: a RESET PLAYED whose rundown read went stale is refused, and resets nothing", { skip: NO_PREFLIGHT, timeout: 30000 }, async (t) => {
  const { state, lines, press, take, ended } = await board(t, (admin) => ({
    afterResetRead: async () => {
      const r = await send(admin, "item.arm", { itemId: "A2" });
      assert.equal(r["status"], "ok", JSON.stringify(r));
    },
  }));
  assert.equal((await press("item-A1")).httpStatus, 200);
  await take();
  ended("A1");

  assert.equal(code(await press("reset-played")), "BRIDGE_CONFIRM");
  await settle();
  const stale = await press("reset-played");
  assert.equal(code(stale), "E_VERSION_CONFLICT", JSON.stringify(stale.body));
  assert.deepEqual(stale.body["data"], { reset: [], refused: "A1" });
  assert.equal(state.itemStateOf("A1"), "DONE", "the stale reset changed nothing");
  assert.ok(lines.some((l) => /0\/1\/reset-played item\.reset refused code=E_VERSION_CONFLICT itemId=A1/.test(l)), lines.join("\n"));
});
