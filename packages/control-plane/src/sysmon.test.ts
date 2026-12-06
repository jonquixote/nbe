// nbe-sysmon in the dress and the soak (2026-12-06): the summarizer, and the
// sampler itself (its SMC decoders' self-test and one live sample's shape).

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";

import { buildSysmon, parseSysmon, summarizeSysmon } from "./sysmon.js";

const lines = [
  `{"t":1000,"gpu":{"AMD":10,"IntelAccelerator":2},"temp":{"TC0P":50.5,"TG0P":48.0},"fan":[2000,1900],"battery":{"pct":96,"charging":true,"source":"AC Power","adapterW":45},"thermal":0}`,
  `{"t":2000,"gpu":{"AMD":30,"IntelAccelerator":4},"temp":{"TC0P":61.25,"TG0P":47.0},"fan":[3100,2900],"battery":{"pct":95,"charging":false,"source":"AC Power","adapterW":45},"thermal":1}`,
  `{"t":3000,"gpu":{"AMD":20},"temp":{"TC0P":55.0},"fan":[2500],"battery":{"pct":94,"charging":false,"source":"Battery Power","adapterW":null},"thermal":0}`,
  `{"t":4000,"gpu":{"AMD":9`, // a sampler stopped mid-line
].join("\n");

test("parseSysmon skips a partial last line", () => {
  assert.equal(parseSysmon(lines).length, 3);
});

test("summarizeSysmon: per-GPU max and mean, hottest per key, fastest fan, battery, worst thermal", () => {
  const s = summarizeSysmon(parseSysmon(lines));
  assert.equal(s.samples, 3);
  assert.deepEqual(s.gpuBusyPercent, { AMD: { max: 30, mean: 20 }, IntelAccelerator: { max: 4, mean: 3 } });
  assert.deepEqual(s.tempMaxC, { TC0P: 61.25, TG0P: 48 });
  assert.equal(s.fanMaxRpm, 3100);
  assert.deepEqual(s.battery, { minPct: 94, sources: ["AC Power", "Battery Power"], adapterW: [45, null] });
  assert.equal(s.thermalMax, "moderate");
});

test("summarizeSysmon over a window counts only its samples (a soak's show)", () => {
  const s = summarizeSysmon(parseSysmon(lines), 1500, 2500);
  assert.equal(s.samples, 1);
  assert.deepEqual(s.gpuBusyPercent, { AMD: { max: 30, mean: 30 }, IntelAccelerator: { max: 4, mean: 4 } });
  assert.deepEqual(s.battery.sources, ["AC Power"], "the battery line outside the window is not counted");
  assert.equal(summarizeSysmon([], 0, 1).thermalMax, null);
});

const built = buildSysmon();
const noSampler = "unavailable" in built ? built.unavailable : false;

test("the sampler's SMC decoders pass their self-test", { skip: noSampler }, () => {
  if ("unavailable" in built) return;
  const r = spawnSync(built.bin, ["--self-test"], { encoding: "utf8" });
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.match(r.stdout, /self-test ok/);
});

test("one live sample has the shape the summary reads (fields this machine lacks are left out)", { skip: noSampler }, () => {
  if ("unavailable" in built) return;
  const r = spawnSync(built.bin, ["--count", "1"], { encoding: "utf8", timeout: 10_000 });
  assert.equal(r.status, 0, r.stderr);
  const [sample] = parseSysmon(r.stdout);
  assert.ok(sample, r.stdout);
  assert.equal(typeof sample.t, "number");
  assert.ok(Math.abs(sample.t - Date.now()) < 60_000, "t is now, in ms");
  assert.equal(typeof sample.gpu, "object");
  for (const v of Object.values(sample.gpu ?? {})) assert.ok(v >= 0 && v <= 100, `busy ${v}`);
  for (const v of Object.values(sample.temp ?? {})) assert.ok(v > -40 && v < 150, `temp ${v}`);
  assert.equal(typeof sample.battery, "object");
});
