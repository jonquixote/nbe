//! R53(a)'s reading: the step-11 file against its wall take, about 107 ms either way.

import { test } from "node:test";
import assert from "node:assert/strict";

import { wallTakeReading } from "./record-wall-bound.js";

test("the bound is one video frame, three AAC packets and 10 ms: 107.3 ms at 30 fps and 48 kHz", () => {
  const r = wallTakeReading(10, 10, 30);
  assert.equal(r.tolMs.toFixed(3), (1000 / 30 + 64 + 10).toFixed(3));
  assert.equal(wallTakeReading(10, 10, 25).tolMs.toFixed(3), (40 + 64 + 10).toFixed(3), "one video frame at the house rate");
  assert.equal(r.diffMs, 0);
  assert.ok(r.within);
});

test("the breaches on record read outside the bound", () => {
  // #356's run 49753569737 attempt 1, thumbnails on: 108 ms over the take, 1 ms past the bound.
  const pr356 = wallTakeReading(10.048, 9.94, 30);
  assert.equal(pr356.within, false);
  assert.equal(pr356.diffMs.toFixed(1), "108.0");
  // main's 9253d8a (42363193570), R53's first reading: 128 ms over.
  assert.equal(wallTakeReading(9.088, 8.96, 30).within, false);
});

test("the bound holds either way: a file too short is judged as one too long", () => {
  assert.ok(wallTakeReading(10.06, 10, 30).within, "60 ms long");
  assert.ok(wallTakeReading(9.9, 10, 30).within, "100 ms short");
  assert.equal(wallTakeReading(9.89, 10, 30).within, false, "110 ms short");
  assert.equal(wallTakeReading(10.11, 10, 30).within, false, "110 ms long");
  assert.ok(wallTakeReading(10.107, 10, 30).within, "107 ms long, inside 107.3");
  assert.ok(wallTakeReading(9.893, 10, 30).within, "107 ms short, inside 107.3");
});

test("the printed line carries the reading on every machine and is not a SKIP line", () => {
  const r = wallTakeReading(10.048, 9.94, 30);
  assert.equal(
    r.line,
    "STEP 11 DURATION: file 10.048s, wall take 9.940s, file minus take 108.0 ms against ±107.3 ms (R53(a): asserted on the normative machine only)",
  );
  assert.ok(!/^\s*SKIP/.test(r.line), "CI counts lines that start with SKIP as skipped tests");
});

test("the normative machine's message is the one CI's reds have carried", () => {
  assert.equal(
    wallTakeReading(10.048, 9.94, 30).message,
    "duration 10.048s must match the 9.94s wall take within ~107ms = 1 video frame + 3 AAC + 10ms, audio-driven, video exempted (tol 0.107s)",
  );
});
