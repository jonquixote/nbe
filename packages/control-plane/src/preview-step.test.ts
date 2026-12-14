//! Preview next / previous from a deck key (2026-11-29). The rule alone,
//! then through the bridge against the real control plane with a loaded show:
//! the bridge reads the rundown and sends preview.set for the neighbour.

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import WebSocket from "ws";

import { AuditLog, type AuditRecord } from "./audit.js";
import { startCompanionBridge, type PressResult } from "./companion-bridge.js";
import { formatSkipped, previewStepTarget, type StepView } from "./preview-step.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";
import { NO_PREFLIGHT } from "./test-preflight.js";

const rundown = (...items: Array<[string, string]>): NonNullable<StepView["rundown"]> => ({ items: items.map(([id, state]) => ({ id, state })) });

test("next: the first previewable item after the Preview, skipping items preview.set refuses", () => {
  const r = rundown(["A1", "READY"], ["A2", "PLAYING"], ["A3", "DONE"], ["A4", "ARMED"], ["A5", "READY"]);
  assert.deepEqual(previewStepTarget({ previewItem: "A1", viewItem: null, rundown: r }, "next"), {
    itemRef: "A4",
    skipped: [
      { id: "A2", state: "PLAYING" },
      { id: "A3", state: "DONE" },
    ],
  });
  assert.deepEqual(previewStepTarget({ previewItem: "A4", viewItem: null, rundown: r }, "next"), { itemRef: "A5", skipped: [] });
  assert.ok("none" in previewStepTarget({ previewItem: "A5", viewItem: null, rundown: r }, "next"), "no wrap past the end");
});

test("previous: the last previewable item before the Preview; no wrap past the start", () => {
  const r = rundown(["A1", "READY"], ["A2", "PLAYING"], ["A3", "READY"]);
  assert.deepEqual(previewStepTarget({ previewItem: "A3", viewItem: null, rundown: r }, "previous"), { itemRef: "A1", skipped: [{ id: "A2", state: "PLAYING" }] });
  assert.ok("none" in previewStepTarget({ previewItem: "A1", viewItem: null, rundown: r }, "previous"));
});

test("with an empty Preview, next and previous both step from the item on the View; with nothing on air, next takes the first item and previous does nothing", () => {
  const r = rundown(["A1", "PLAYING"], ["A2", "READY"], ["A3", "READY"]);
  assert.deepEqual(previewStepTarget({ previewItem: null, viewItem: "A1", rundown: r }, "next"), { itemRef: "A2", skipped: [] });
  assert.deepEqual(
    previewStepTarget({ previewItem: null, viewItem: "A1", rundown: r }, "previous"),
    { none: "no item before A1 (on air) can be previewed", skipped: [] },
    "A1 on air: nothing before it, and no wrap to A3",
  );
  // The board, 2026-12-03: A2 on air, A1 back to READY after its take was
  // replaced. Next steps on from the View to A3, not back to A1.
  const later = rundown(["A1", "READY"], ["A2", "PLAYING"], ["A3", "READY"]);
  assert.deepEqual(previewStepTarget({ previewItem: null, viewItem: "A2", rundown: later }, "next"), { itemRef: "A3", skipped: [] });
  assert.deepEqual(
    previewStepTarget({ previewItem: null, viewItem: "A3", rundown: rundown(["A1", "READY"], ["A2", "READY"], ["A3", "LIVE"]) }, "next"),
    { none: "no item after A3 (on air) can be previewed", skipped: [] },
    "the last item on air: nothing after it, and no wrap back to A1",
  );
  assert.deepEqual(
    previewStepTarget({ previewItem: null, viewItem: "A2", rundown: later }, "previous"),
    { itemRef: "A1", skipped: [] },
    "A2 on air: previous steps back to the item before it (overnight brief 12-03, item 3)",
  );
  // Previous skips what preview.set refuses, as next does.
  assert.deepEqual(
    previewStepTarget({ previewItem: null, viewItem: "A3", rundown: rundown(["A1", "READY"], ["A2", "DONE"], ["A3", "LIVE"]) }, "previous"),
    { itemRef: "A1", skipped: [{ id: "A2", state: "DONE" }] },
  );
  const idle = rundown(["A1", "READY"], ["A2", "READY"]);
  assert.deepEqual(previewStepTarget({ previewItem: null, viewItem: null, rundown: idle }, "next"), { itemRef: "A1", skipped: [] });
  assert.deepEqual(
    previewStepTarget({ previewItem: null, viewItem: null, rundown: idle }, "previous"),
    { none: "the Preview is empty and nothing from the rundown is on air: previous does nothing", skipped: [] },
  );
});

test("a scene armed into the Preview is not a rundown item: the Preview counts as empty", () => {
  const r = rundown(["A1", "READY"], ["A2", "PLAYING"], ["A3", "READY"]);
  assert.deepEqual(previewStepTarget({ previewItem: "SCN_X", viewItem: "A2", rundown: r }, "next"), { itemRef: "A3", skipped: [] });
  assert.deepEqual(previewStepTarget({ previewItem: "SCN_X", viewItem: "SCN_Y", rundown: r }, "next"), { itemRef: "A1", skipped: [] }, "a scene on the View is no starting point either");
  assert.deepEqual(previewStepTarget({ previewItem: "SCN_X", viewItem: "A2", rundown: r }, "previous"), { itemRef: "A1", skipped: [] });
  assert.ok("none" in previewStepTarget({ previewItem: "SCN_X", viewItem: "SCN_Y", rundown: r }, "previous"));
});

test("the board's skip (2026-12-03): B1 on air is passed over both ways, and the step names it", () => {
  // A1..C1 as the first show; A3 in Preview, B1 on air (timed, PLAYING).
  const r = rundown(["A1", "DONE"], ["A2", "READY"], ["A3", "READY"], ["B1", "PLAYING"], ["B2", "READY"], ["B3", "READY"], ["C1", "READY"]);
  const next = previewStepTarget({ previewItem: "A3", viewItem: "B1", rundown: r }, "next");
  assert.deepEqual(next, { itemRef: "B2", skipped: [{ id: "B1", state: "PLAYING" }] });
  const prev = previewStepTarget({ previewItem: "B2", viewItem: "B1", rundown: r }, "previous");
  assert.deepEqual(prev, { itemRef: "A3", skipped: [{ id: "B1", state: "PLAYING" }] });
  assert.equal(formatSkipped(next.skipped), "skipped=B1:PLAYING");
  assert.equal(formatSkipped([]), "");
  // Past the start with A1 played out: the refusal names what it passed over.
  assert.deepEqual(previewStepTarget({ previewItem: "A2", viewItem: "B1", rundown: r }, "previous"), {
    none: "no item before A2 can be previewed",
    skipped: [{ id: "A1", state: "DONE" }],
  });
  assert.equal(formatSkipped([{ id: "A1", state: "DONE" }, { id: "B1", state: "LIVE" }]), "skipped=A1:DONE,B1:LIVE");
});

test("no show loaded: nothing to step to", () => {
  assert.ok("none" in previewStepTarget({ previewItem: null, viewItem: null, rundown: null }, "next"));
  assert.ok("none" in previewStepTarget({}, "previous"));
});

// ---------------------------------------------------------------------------
// Through the bridge, against the real control plane
// ---------------------------------------------------------------------------

function makePackage(): string {
  const dir = tempDir("nbe-step-pkg-");
  mkdirSync(join(dir, "media"), { recursive: true });
  for (const f of ["fallback", "A1", "A2", "A3"]) writeFileSync(join(dir, "media", `${f}.png`), "png");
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
        ...["A1", "A2", "A3"].map((a) => ({ id: `${a}_clip`, kind: "image", source: `media/${a}.png` })),
      ],
      scenes: ["A1", "A2", "A3"].map((a) => ({ id: `SCN_${a}`, elements: [{ id: "main", kind: "clip", z: 1, assetId: `${a}_clip` }] })),
      rundown: { id: "R", items: ["A1", "A2", "A3"].map((a) => ({ id: a, kind: "sceneRef", sceneRef: `SCN_${a}` })) },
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

test("the deck's preview keys step the Preview through the loaded rundown, via the bridge's operator session", { skip: NO_PREFLIGHT, timeout: 30000 }, async (t) => {
  const OP = `op-${randomUUID()}`;
  const ADMIN = `admin-${randomUUID()}`;
  const state = new ControlPlaneState();
  const audit: AuditRecord[] = [];
  const log = new AuditLog(join(tempDir("nbe-step-audit-"), "audit.jsonl"));
  const orig = log.record.bind(log);
  log.record = (rec) => {
    const full = orig(rec);
    audit.push(full);
    return full;
  };
  const server = await createControlPlaneServer({
    // These tests are of other things than delivery: commands run with no
    // render node connected, as before SPEC v0.4.44 row 2.
    acceptCommandsWithoutRenderNode: true,
    port: 0,
    auth: { tokens: { [OP]: "operator", [ADMIN]: "admin" } },
    audit: log,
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

  const lines: string[] = [];
  const bridge = await startCompanionBridge({ port: 0, cpUrl, token: OP, profileId: "deck-a", log: (l) => lines.push(l) });
  t.after(() => bridge.close());
  for (let i = 0; i < 100 && !lines.some((l) => l.startsWith("control plane connected")); i++) await new Promise((r) => setTimeout(r, 20));

  const step = async (key: "preview-next" | "preview-prev"): Promise<PressResult> => bridge.press({ page: 0, bank: 1, key });
  const code = (r: PressResult) => (r.body["error"] as { code?: string } | undefined)?.code;

  const seen: Array<string | null> = [];
  for (const key of ["preview-next", "preview-next", "preview-next"] as const) {
    const r = await step(key);
    assert.equal(r.httpStatus, 200, JSON.stringify(r.body));
    seen.push(state.previewItem);
  }
  assert.deepEqual(seen, ["A1", "A2", "A3"], "next from an empty Preview walks the rundown in order");
  const end = await step("preview-next");
  assert.equal(code(end), "BRIDGE_NO_ITEM", "no wrap past the end");
  assert.equal(state.previewItem, "A3", "nothing changed at the end");

  assert.equal((await step("preview-prev")).httpStatus, 200);
  assert.equal(state.previewItem, "A2");
  assert.equal((await step("preview-prev")).httpStatus, 200);
  assert.equal(state.previewItem, "A1");
  assert.equal(code(await step("preview-prev")), "BRIDGE_NO_ITEM", "no wrap past the start");

  // A1 on air, Preview empty after the take: next steps on from A1 (A2).
  assert.equal((await send(admin, "view.take", {}))["status"], "ok");
  assert.equal(state.viewItem, "A1");
  assert.equal((await step("preview-next")).httpStatus, 200);
  assert.equal(state.previewItem, "A2");

  const rows = audit.filter((r) => r.kind === "command" && r.command === "preview.set" && r.intentSource?.startsWith("companion/deck-a:default-preview-"));
  assert.equal(rows.length, 6, "each step is one preview.set row with the key's identity");
  assert.ok(rows.every((r) => r.role === "operator" && r.outcome === "ok"));
  assert.ok(lines.some((l) => /^result \S+ 0\/1\/preview-next preview\.set ok stateVersion=\d+ itemRef=A1$/.test(l)), lines.join("\n"));
  assert.ok(lines.some((l) => /preview\.set not sent code=BRIDGE_NO_ITEM: no item after A3 can be previewed/.test(l)));

  // A step whose read went stale is refused, not applied: the preview.set
  // carries the read's stateVersion. Here an admin's command bumps the state
  // between the read and the set.
  await bridge.close();
  const raced = await startCompanionBridge({
    port: 0,
    cpUrl,
    token: OP,
    profileId: "deck-a",
    log: (l) => lines.push(l),
    afterStepRead: async () => {
      const r = await send(admin, "item.arm", { itemId: "A3" });
      assert.equal(r["status"], "ok", JSON.stringify(r));
    },
  });
  t.after(() => raced.close());
  for (let i = 0; i < 100 && lines.filter((l) => l.startsWith("control plane connected")).length < 2; i++) await new Promise((r) => setTimeout(r, 20));
  const stale = await raced.press({ page: 0, bank: 1, key: "preview-next" });
  assert.equal(code(stale), "E_VERSION_CONFLICT", JSON.stringify(stale.body));
  assert.equal(state.previewItem, "A2", "the stale step changed nothing");

  const deck = await (await fetch(`http://127.0.0.1:${raced.port}/deck`)).json() as { pages: Array<{ page: number; banks: Array<{ buttons: Array<{ key: string; command: string }> }> }> };
  const keys = deck.pages[0]!.banks[0]!.buttons.filter((b) => b.command === "preview.step").map((b) => b.key);
  assert.deepEqual(keys, ["preview-next", "preview-prev"], "GET /deck lists the step keys");
});
