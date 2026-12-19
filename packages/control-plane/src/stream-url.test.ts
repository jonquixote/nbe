//! The stream key file (SPEC v0.4.45 row 6): `stream-url.ts`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, writeFileSync, chmodSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { readStreamUrlFile, streamUrlFrom } from "./stream-url.js";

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

test("the reader warns once per refusal and reads the file anew at each start", () => {
  const p = file("live", "not a url\n");
  const warned: string[] = [];
  const read = streamUrlFrom(p, (m) => warned.push(m));
  assert.equal(read(), null);
  assert.equal(read(), null);
  assert.equal(warned.length, 1, "once, not at every press");
  file("live", `rtmp://live.example.com/app/${KEY}\n`);
  assert.equal(read(), `rtmp://live.example.com/app/${KEY}`, "a new key needs no restart");
  assert.ok(warned.every((w) => !w.includes(KEY)));
});
