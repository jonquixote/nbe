//! A show's dropped-frame record (AC-5): `show-record.ts`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, readdirSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { PROVEN_GAP_MS, ShowRecorder, ShowRecords, formatDuration } from "./show-record.js";

const T0 = Date.parse("2026-12-19T03:00:00Z");
const start = (engine: { instanceId: string | null; droppedFramesTotal: number } | null = { instanceId: "e1", droppedFramesTotal: 7 }) =>
  new ShowRecorder({ at: T0, showId: "live_show", packagePath: "/shows/live_show", houseRate: 30, engine });
/** Reports once a second from `from` (s) to `to` (s), the counter as `drops(s)` says. */
function every(r: ShowRecorder, from: number, to: number, drops: (s: number) => number, instanceId = "e1"): void {
  for (let s = from; s <= to; s++) r.report({ at: T0 + s * 1000, instanceId, droppedFramesTotal: drops(s) });
}

test("a clean show: its drops are the counter's rise from the start, and it is proven", () => {
  const r = start();
  every(r, 1, 1800, () => 7);
  const rec = r.snapshot(T0 + 1800_500, "show.stop");
  assert.equal(rec.dropped, 0, "the 7 drops before the start are not the show's");
  assert.equal(rec.proven, true);
  assert.deepEqual(rec.notProven, []);
  assert.equal(rec.summary, "show 30m01s: 0 dropped View frames (proven: one engine, max gap 1.0 s)");
});

test("drops during the show are counted", () => {
  const r = start();
  every(r, 1, 60, (s) => (s < 30 ? 7 : 10));
  const rec = r.snapshot(T0 + 60_000, "show.stop");
  assert.equal(rec.dropped, 3);
  assert.equal(rec.proven, true, "proven counts drops too; proven is about the reading, not the result");
  assert.match(rec.summary, /3 dropped View frames/);
});

test("an engine restart: the new engine's drops count from 0, added to the first's, and the record is not proven", () => {
  const r = start();
  every(r, 1, 10, () => 9); // 2 drops on e1
  every(r, 11, 20, () => 4, "e2"); // 4 more on e2, which counts from 0
  const rec = r.snapshot(T0 + 20_000, "show.stop");
  assert.equal(rec.dropped, 6);
  assert.equal(rec.proven, false);
  assert.deepEqual(rec.engineInstances, ["e1", "e2"]);
  assert.ok(rec.notProven.includes("engine-restarted"));
  // A counter that goes back under the same id is a restart as well.
  const same = start();
  every(same, 1, 5, () => 9);
  every(same, 6, 8, () => 1);
  assert.equal(same.snapshot(T0 + 8000, "show.stop").dropped, 3);
});

test("a silence longer than the bound leaves it unproven, the end of the show included", () => {
  const r = start();
  every(r, 1, 10, () => 7);
  r.report({ at: T0 + 10_000 + PROVEN_GAP_MS + 1, instanceId: "e1", droppedFramesTotal: 7 });
  const rec = r.snapshot(T0 + 13_000, "show.stop");
  assert.equal(rec.proven, false);
  assert.deepEqual(rec.notProven, [`telemetry-gap ${PROVEN_GAP_MS + 1} ms`]);
  const quietEnd = start();
  every(quietEnd, 1, 10, () => 7);
  assert.deepEqual(quietEnd.snapshot(T0 + 15_000, "show.stop").notProven, ["telemetry-gap 5000 ms"]);
  const ok = start();
  every(ok, 1, 10, () => 7);
  ok.report({ at: T0 + 10_000 + PROVEN_GAP_MS, instanceId: "e1", droppedFramesTotal: 7 });
  assert.equal(ok.snapshot(T0 + 10_000 + PROVEN_GAP_MS, "show.stop").proven, true, "the bound itself is allowed");
});

test("no reading at the start: the first report is the baseline; no report at all is not proven", () => {
  const r = start(null);
  every(r, 1, 5, (s) => 20 + (s === 5 ? 1 : 0));
  const rec = r.snapshot(T0 + 5000, "show.stop");
  assert.equal(rec.dropped, 1);
  assert.equal(rec.droppedAtStart, 20);
  const none = start(null).snapshot(T0 + 1000, "show.stop");
  assert.equal(none.proven, false);
  assert.ok(none.notProven.includes("no-engine-reports"));
});

test("a show the control plane took over, or one it went down in, is never proven", () => {
  const adopted = new ShowRecorder({ at: T0, showId: null, packagePath: null, houseRate: 30, engine: null, adopted: true });
  every(adopted, 1, 5, () => 0);
  assert.deepEqual(adopted.snapshot(T0 + 5000, "show.stop").notProven, ["adopted-after-cp-restart"]);
  const r = start();
  every(r, 1, 5, () => 7);
  const rec = r.snapshot(T0 + 5000, "cp-shutdown");
  assert.equal(rec.proven, false);
  assert.deepEqual(rec.notProven, ["cp-shutdown"]);
});

test("a running copy says so, proven null", () => {
  const r = start();
  every(r, 1, 5, () => 7);
  const rec = r.snapshot(T0 + 5000, null);
  assert.equal(rec.proven, null);
  assert.equal(rec.ended, null);
  assert.match(rec.summary, /running/);
});

test("durations read as the operator says them", () => {
  assert.equal(formatDuration(62_000), "1m02s");
  assert.equal(formatDuration(3_723_000), "1h02m03s");
});

test("the files: a running copy at the start, the final record at the end, one telemetry line a second", () => {
  const dir = mkdtempSync(path.join(tmpdir(), "nbe-show-record-"));
  const records = new ShowRecords(dir);
  records.start({ at: T0, showId: "s", packagePath: null, houseRate: 30, engine: { instanceId: "e1", droppedFramesTotal: 0 } });
  const json = () => readdirSync(dir).filter((f) => f.endsWith(".json"));
  assert.equal(json().length, 1);
  assert.equal(JSON.parse(readFileSync(path.join(dir, json()[0]!), "utf8")).ended, null);
  for (let ms = 250; ms <= 10_000; ms += 250) records.report({ at: T0 + ms, instanceId: "e1", droppedFramesTotal: ms >= 9000 ? 1 : 0 });
  const lines = readFileSync(path.join(dir, readdirSync(dir).find((f) => f.endsWith(".telemetry.jsonl"))!), "utf8").trim().split("\n");
  assert.equal(lines.length, 10, "one a second, not one a report");
  const mid = JSON.parse(readFileSync(path.join(dir, json()[0]!), "utf8"));
  assert.equal(mid.ended, null, "rewritten while running");
  assert.ok(mid.durationMs >= 5000);
  const rec = records.end(T0 + 10_000, "show.stop");
  assert.equal(rec?.dropped, 1);
  const final = JSON.parse(readFileSync(path.join(dir, json()[0]!), "utf8"));
  assert.equal(final.ended, "show.stop");
  assert.equal(final.dropped, 1);
  assert.equal(final.proven, true);
  assert.equal(records.end(T0 + 11_000, "show.stop"), null, "no show, no record");
  assert.ok(!readdirSync(dir).some((f) => f.endsWith(".tmp")));
});

test("an engine that names itself after its first report is the same engine", () => {
  const r = start({ instanceId: null, droppedFramesTotal: 3 });
  every(r, 1, 5, () => 3, "e1");
  const rec = r.snapshot(T0 + 5000, "show.stop");
  assert.equal(rec.proven, true);
  assert.deepEqual(rec.engineInstances, ["e1"]);
});
