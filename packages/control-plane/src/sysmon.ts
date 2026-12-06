// nbe-sysmon in the dress and the soak (the operator's request of 2026-12-06:
// per-GPU busy % in 1 s samples, plus temperature, fan and battery). The
// sampler is tools/sysmon/sysmon.c, built on demand with clang. Here: start
// and stop it, and summarize its JSON lines over a run or a window.
//
//   node --import tsx src/sysmon.ts summarize <sysmon.jsonl> [fromMs] [toMs]

import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, statSync } from "node:fs";
import { dirname, resolve } from "node:path";

export interface SysmonSample {
  t: number;
  gpu?: Record<string, number>;
  temp?: Record<string, number>;
  fan?: number[];
  battery?: { pct?: number; charging?: boolean; source?: string; adapterW?: number | null };
  thermal?: number;
}

export interface SysmonSummary {
  samples: number;
  gpuBusyPercent: Record<string, { max: number; mean: number }>;
  tempMaxC: Record<string, number>;
  fanMaxRpm: number | null;
  battery: { minPct: number | null; sources: string[]; adapterW: (number | null)[] };
  thermalMax: string | null;
}

/** Sysmon's JSON lines; a partial line (a sampler stopped mid-write) is skipped. */
export function parseSysmon(text: string): SysmonSample[] {
  const out: SysmonSample[] = [];
  for (const line of text.split("\n")) {
    if (!line.trim()) continue;
    try {
      out.push(JSON.parse(line) as SysmonSample);
    } catch {
      // a partial last line
    }
  }
  return out;
}

const THERMAL = ["nominal", "moderate", "heavy", "trapping", "sleeping"];

/** Per-GPU busy % (max, mean), the hottest reading per SMC key, the fastest
 *  fan, the battery (lowest charge, power sources, adapters) and the worst
 *  thermal pressure, over the samples in [fromMs, toMs]. */
export function summarizeSysmon(samples: SysmonSample[], fromMs = -Infinity, toMs = Infinity): SysmonSummary {
  const s = samples.filter((x) => typeof x.t === "number" && x.t >= fromMs && x.t <= toMs);
  const gpu: Record<string, { max: number; sum: number; n: number }> = {};
  const temp: Record<string, number> = {};
  let fanMax: number | null = null;
  let minPct: number | null = null;
  let thermalMax: number | null = null;
  const sources = new Set<string>();
  const adapters = new Set<number | null>();
  for (const x of s) {
    for (const [k, v] of Object.entries(x.gpu ?? {})) {
      const g = (gpu[k] ??= { max: -Infinity, sum: 0, n: 0 });
      g.max = Math.max(g.max, v);
      g.sum += v;
      g.n += 1;
    }
    for (const [k, v] of Object.entries(x.temp ?? {})) temp[k] = Math.max(temp[k] ?? -Infinity, v);
    for (const r of x.fan ?? []) fanMax = Math.max(fanMax ?? 0, r);
    const b = x.battery ?? {};
    if (typeof b.pct === "number") minPct = Math.min(minPct ?? 100, b.pct);
    if (b.source) sources.add(b.source);
    if (b.adapterW !== undefined) adapters.add(b.adapterW);
    if (typeof x.thermal === "number") thermalMax = Math.max(thermalMax ?? 0, x.thermal);
  }
  return {
    samples: s.length,
    gpuBusyPercent: Object.fromEntries(
      Object.entries(gpu).map(([k, g]) => [k, { max: g.max, mean: Math.round((g.sum / g.n) * 10) / 10 }]),
    ),
    tempMaxC: temp,
    fanMaxRpm: fanMax,
    battery: { minPct, sources: [...sources], adapterW: [...adapters] },
    thermalMax: thermalMax === null ? null : (THERMAL[thermalMax] ?? String(thermalMax)),
  };
}

/** The repo's root, from this file. */
const REPO = resolve(import.meta.dirname, "../../..");

/** Build the sampler if it is missing or older than its source. Returns the
 *  binary, or why there is none (no clang: a machine without the command-line
 *  tools). */
export function buildSysmon(repo = REPO): { bin: string } | { unavailable: string } {
  const src = resolve(repo, "tools/sysmon/sysmon.c");
  const bin = resolve(repo, "target/nbe-sysmon");
  if (existsSync(bin) && statSync(bin).mtimeMs >= statSync(src).mtimeMs) return { bin };
  mkdirSync(dirname(bin), { recursive: true });
  const r = spawnSync("clang", ["-O2", "-framework", "IOKit", "-framework", "CoreFoundation", src, "-o", bin], { encoding: "utf8" });
  if (r.status !== 0) return { unavailable: `clang failed: ${(r.stderr || r.error?.message || "").trim().slice(0, 200)}` };
  return { bin };
}

export interface SysmonRun {
  file: string;
  stop(): Promise<void>;
}

/** Start sampling once a second into `file`; `null` and the reason when it
 *  cannot run (logged by the caller). NBE_SYSMON=0 turns it off. */
export function startSysmon(file: string, intervalMs = 1000): { run: SysmonRun } | { unavailable: string } {
  if (process.env["NBE_SYSMON"] === "0") return { unavailable: "NBE_SYSMON=0" };
  const built = buildSysmon();
  if ("unavailable" in built) return built;
  mkdirSync(dirname(file), { recursive: true });
  const child: ChildProcess = spawn(built.bin, ["--interval-ms", String(intervalMs), "--out", file], { stdio: "ignore" });
  return {
    run: {
      file,
      stop: () =>
        new Promise<void>((done) => {
          if (child.exitCode !== null) return done();
          child.once("exit", () => done());
          child.kill("SIGTERM");
          setTimeout(() => done(), 2000).unref();
        }),
    },
  };
}

export function summarizeFile(file: string, fromMs?: number, toMs?: number): SysmonSummary {
  return summarizeSysmon(parseSysmon(readFileSync(file, "utf8")), fromMs, toMs);
}

if (process.argv[1] && resolve(process.argv[1]) === resolve(import.meta.filename) && process.argv[2] === "summarize") {
  const [file, from, to] = process.argv.slice(3);
  if (!file) {
    console.error("usage: sysmon.ts summarize <sysmon.jsonl> [fromMs] [toMs]");
    process.exit(2);
  }
  console.log(JSON.stringify(summarizeFile(file, from ? Number(from) : undefined, to ? Number(to) : undefined)));
}
