//! The stream key file (SPEC v0.4.45 row 6): `stream-url.ts`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync, chmodSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { isThisMac, ownStreamUrl, readStreamUrlFile, streamHost } from "./stream-url.js";

const KEY = "live_123456789_abcdefghijklmnopqrstuvwxyz";
const dir = mkdtempSync(path.join(tmpdir(), "nbe-stream-url-"));
const file = (name: string, text: string, mode = 0o600): string => {
  const p = path.join(dir, name);
  writeFileSync(p, text);
  chmodSync(p, mode);
  return p;
};

test("the file's one target, comments and blank lines skipped", () => {
  const p = file("ok", `# the platform's target\n\nrtmps://live.example.com:443/app/${KEY}\n`);
  assert.deepEqual(readStreamUrlFile(p), { url: `rtmps://live.example.com:443/app/${KEY}` });
});

test("a file others may read is refused, and the refusal does not show the key", () => {
  const p = file("open", `rtmp://live.example.com/app/${KEY}\n`, 0o644);
  const r = readStreamUrlFile(p);
  assert.equal(r.url, null);
  assert.match((r as { why: string }).why, /chmod 600/);
  assert.ok(!(r as { why: string }).why.includes(KEY));
});

test("what is not an rtmp(s) target is refused without its contents", () => {
  for (const text of [KEY, `https://live.example.com/app/${KEY}`, "rtmp://live.example.com", "# only a comment\n"]) {
    const r = readStreamUrlFile(file("bad", text));
    assert.equal(r.url, null, text);
    assert.ok(!(r as { why: string }).why.includes(KEY), text);
  }
  assert.equal(readStreamUrlFile(path.join(dir, "absent")).url, null);
});

// The render node reads the same list (`prompt10_rtmp.rs`): what the board says
// of an address is what is dialled.
test("an address is read as the render node reads it, and this Mac is told by its address, never by how a name begins", () => {
  const list = new URL("../../../crates/nbe-protocol/tests/fixtures/stream_targets.json", import.meta.url);
  const { targets } = JSON.parse(readFileSync(list, "utf8")) as { targets: Array<{ url: string; host: string | null; thisMac: boolean }> };
  assert.ok(targets.length > 40);
  for (const t of targets) {
    assert.equal(streamHost(t.url), t.host, JSON.stringify(t.url));
    assert.equal(isThisMac(t.url), t.thisMac, JSON.stringify(t.url));
  }
});

test("a blank address of a start's own is none, wherever it is asked", () => {
  for (const payload of [{}, { url: "" }, { url: "  " }, { url: 7 }]) assert.equal(ownStreamUrl(payload), null, JSON.stringify(payload));
  assert.equal(ownStreamUrl({ url: "rtmp://a.example/live/k" }), "rtmp://a.example/live/k");
});
