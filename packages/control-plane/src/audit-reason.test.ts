//! A refusal's reason in the audit, next to its code (overnight brief
//! 2026-12-03, item 4). The board's audit said E_FORBIDDEN_STATE where the
//! control plane's reason was "item A1 is DONE". The reason is stored through
//! `auditReason`: no token or secret, one line, bounded; the row's other
//! fields and accepted rows are as before.

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import WebSocket from "ws";

import { AUDIT_REASON_MAX, AuditLog, auditReason } from "./audit.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";
import { NO_PREFLIGHT } from "./test-preflight.js";

test("auditReason keeps an ordinary reason as it is", () => {
  assert.equal(auditReason("item A1 is DONE"), "item A1 is DONE");
  assert.equal(auditReason("no preview item armed"), "no preview item armed");
  assert.equal(
    auditReason("record directory's parent /tmp/nbe-first-show does not exist: create it, or mount its volume"),
    "record directory's parent /tmp/nbe-first-show does not exist: create it, or mount its volume",
  );
  assert.equal(auditReason(""), null);
  assert.equal(auditReason("   \n "), null);
  assert.equal(auditReason(undefined), null);
  assert.equal(auditReason(42), null);
});

test("auditReason redacts known tokens, Bearer values, URL credentials and paths, key=value secrets and opaque runs", () => {
  const tok = "op-3f9c2a71";
  const cases: Array<[string, string[], RegExp[]]> = [
    [`no such item: ${tok}`, [tok], [/op-3f9c2a71/]],
    ["Authorization: Bearer abc.def.ghi failed", [], [/abc\.def\.ghi/]],
    ["publisher rtmp://a.example:1935/live/sk_live_9f8e7d failed", [], [/sk_live_9f8e7d/, /\/live\//]],
    ["WHIP https://whip.example/endpoint?token=s3cr3t refused", [], [/s3cr3t/, /endpoint/]],
    ["dial rtmp://user:pa55@host:1935/app failed", [], [/pa55/, /user:/]],
    ["streamKey=abc123 rejected", [], [/abc123/]],
    ['NBE_STREAM_KEY: "x y z" rejected', [], [/x y z/]],
    ["api_secret='q1w2' bad", [], [/q1w2/]],
    [`opaque ${"a1B2".repeat(10)} value`, [], [/a1B2a1B2/]],
  ];
  for (const [msg, secrets, banned] of cases) {
    const out = auditReason(msg, secrets)!;
    assert.ok(out.includes("<redacted>"), `${msg} -> ${out}`);
    for (const b of banned) assert.doesNotMatch(out, b, `${msg} -> ${out}`);
  }
  // The host stays, so the reason still says where.
  assert.match(auditReason("publisher rtmp://a.example:1935/live/k failed")!, /rtmp:\/\/a\.example:1935\/<redacted>/);
});

test("auditReason is one line and bounded", () => {
  assert.equal(auditReason("line one\nline two\r\n\tthree\u0000four five"), "line one line two three four five");
  const long = auditReason("word ".repeat(200))!;
  assert.equal(long.length, AUDIT_REASON_MAX);
  assert.ok(long.endsWith("…"));
  assert.equal(auditReason("x".repeat(10) + " ok")!.length, 13, "short text is not padded or cut");
});

// ---------------------------------------------------------------------------
// The real write path: a refused command's row in the audit file
// ---------------------------------------------------------------------------

function makePackage(): string {
  const dir = tempDir("nbe-audit-reason-pkg-");
  mkdirSync(join(dir, "media"), { recursive: true });
  for (const f of ["fallback", "A1"]) writeFileSync(join(dir, "media", `${f}.png`), "png");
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
        { id: "A1_clip", kind: "image", source: "media/A1.png" },
      ],
      scenes: [{ id: "SCN_A1", elements: [{ id: "main", kind: "clip", z: 1, assetId: "A1_clip" }] }],
      rundown: { id: "R", items: [{ id: "A1", kind: "sceneRef", sceneRef: "SCN_A1", durationFrames: 150 }] },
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

test("a refused command's audit row carries its reason next to its code; no token reaches the file; accepted rows are unchanged", { skip: NO_PREFLIGHT, timeout: 30000 }, async (t) => {
  const OP = `op-${randomUUID()}`;
  const ADMIN = `admin-${randomUUID()}`;
  const file = join(tempDir("nbe-audit-reason-"), "audit.jsonl");
  const state = new ControlPlaneState();
  const server = await createControlPlaneServer({
    // These tests are of other things than delivery: commands run with no
    // render node connected, as before SPEC v0.4.44 row 2.
    acceptCommandsWithoutRenderNode: true,
    port: 0,
    auth: { tokens: { [OP]: "operator", [ADMIN]: "admin" } },
    audit: new AuditLog(file),
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
  });
  t.after(() => server.close());
  const admin = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${ADMIN}`, "x-nbe-role": "admin" } });
  t.after(() => admin.terminate());
  await new Promise<void>((resolve, reject) => {
    admin.once("open", () => resolve());
    admin.once("error", reject);
  });
  assert.equal((await send(admin, "show.load", { packagePath: makePackage() }))["status"], "ok");

  // The board's refusals: a bare take, and a pick of a played timed item.
  const bare = await send(admin, "view.take", {});
  assert.equal(bare["status"], "error", JSON.stringify(bare));
  assert.equal((await send(admin, "preview.set", { itemRef: "A1" }))["status"], "ok");
  assert.equal((await send(admin, "view.take", {}))["status"], "ok");
  state.markDone("A1");
  assert.equal((await send(admin, "preview.set", { itemRef: "A1" }))["status"], "error");
  // A reason that would echo a token: the operator's token sent as an item id.
  assert.equal((await send(admin, "preview.set", { itemRef: OP }))["status"], "error");

  const text = readFileSync(file, "utf8");
  assert.ok(!text.includes(OP) && !text.includes(ADMIN), "no token anywhere in the audit file");
  const rows = text.trim().split("\n").map((l) => JSON.parse(l) as Record<string, unknown>);
  const cmd = rows.filter((r) => r["kind"] === "command" && typeof r["requestId"] === "string");
  const refused = cmd.filter((r) => r["outcome"] === "rejected");
  assert.deepEqual(
    refused.map((r) => [r["command"], r["errorCode"], r["errorReason"]]),
    [
      ["view.take", "E_FORBIDDEN_STATE", "no preview item armed"],
      ["preview.set", "E_FORBIDDEN_STATE", "item A1 is DONE"],
      ["preview.set", "E_NOT_FOUND", "no such item: <redacted>"],
    ],
  );
  // The row's existing fields are all still there, in the same shape; the reason is additive.
  for (const r of refused) {
    for (const k of ["ts", "kind", "outcome", "role", "tokenId", "requestId", "command", "errorCode", "stateVersionBefore", "stateVersionAfter"]) {
      assert.ok(k in r, `${k} in ${JSON.stringify(r)}`);
    }
    assert.equal(typeof r["errorReason"], "string");
    assert.ok((r["errorReason"] as string).length <= AUDIT_REASON_MAX);
  }
  const accepted = cmd.filter((r) => r["outcome"] === "ok");
  assert.ok(accepted.length >= 3);
  assert.ok(accepted.every((r) => !("errorReason" in r)), "accepted rows carry no errorReason");
});
