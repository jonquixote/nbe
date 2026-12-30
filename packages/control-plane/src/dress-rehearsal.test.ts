//! [RI-1] The dress rehearsal — the midpoint integration review's centerpiece.
//!
//! Every other test in this repo is scoped to one subsystem. This is the first
//! that fails when the parts do not compose: a real control plane, the real
//! engine binary as a separate process, the real WebSocket protocol between
//! them, and a real show package played from `show.load` to `show.stop`.
//!
//! Scope is the happy path, deliberately. Control-plane disconnects, engine
//! kill/OOM and network chaos belong to the AC-5 soak and `tests/reconnect.rs`;
//! this gate proves composition, not chaos.
//!
//! TIMEOUTS ARE CHOSEN PER STEP, NOT INHERITED. A real-time gate is slow to
//! fail by nature, and an inherited default costs the whole budget on every
//! red run — the engine smoke test cost 30 s per failure until its timeout was
//! set on purpose. Each constant below says what it is waiting for and why
//! that number.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { existsSync, readFileSync, mkdirSync, writeFileSync, readdirSync, statSync, cpSync } from "node:fs";
import { join, resolve, dirname } from "node:path";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { ControlPlaneState } from "./state.js";
import { journalOf, readJournal, StatePersistence } from "./persistence.js";
import { createControlPlaneServer, type ControlPlaneServer } from "./server.js";
import { tempDir } from "./test-tmp.js";
import { loadComplete, residency } from "./load-residency.js";
import { wallTakeReading } from "./record-wall-bound.js";
import { R20_FRAMES, R20_ITEM, r20Classify } from "./r20-counter.js";
import { ENGINE_TELEMETRY_TTL_MS } from "./telemetry.js";
import { startSysmon, summarizeFile, type SysmonRun } from "./sysmon.js";
import { assertTakeTracks } from "./take-tracks.harness.js";
import {
  R21_LINE,
  R33_LINE,
  SECOND_READING_CEILINGS,
  SECOND_READING_SPAN_CEILING,
  accountDrops,
  clockBehind,
  countsAt,
  judgeSecondReading,
  lineFields,
  secondReading,
  type StepDrops,
} from "./drop-account.js";

// --- Thresholds, measured from the code (charter [RI-1]) -------------------

/** SPEC §10.1 / `channel.rs`'s `telemetry_interval_ms: 1000`. */
const TICK_MS = 1000;
/** SPEC §5.9.5 / `show.ts`'s `showStopGraceMs ?? 2000`. */
const GRACE_MS = 2000;
/** "Rises above floor" = within 2 ticks of the triggering appliedStateVersion. */
const RISE_MS = 2 * TICK_MS;

// --- Timeouts, each justified ----------------------------------------------

/**
 * Engine process start → render-role session registered.
 *
 * Covers process spawn, wgpu adapter/device init and the WS handshake. wgpu
 * init dominates and is the one step here whose cost is hardware-dependent,
 * so this is the most generous number in the file.
 */
const ENGINE_READY_MS = 30_000;
/** A single command round trip on loopback. Generous for a local socket. */
const COMMAND_MS = 5_000;
/**
 * `show.load` only.
 *
 * It shells `nbe-preflight`, which DECODES the package's media. MEASURED, not
 * guessed: 24-29 s for this 5-second 1080p package running preflight alone,
 * and **46 s** for the same load driven over the wire with the engine process
 * also running. This is not a slow socket, it is real work.
 *
 * It is also the clearest argument for per-step timeouts: at COMMAND_MS
 * (5 s) this step failed with "timeout waiting for show.load" and told us
 * nothing, and at 90 s it still failed — under contention the real number
 * sits between them. 180 s is ~4x the measured worst case.
 */
const LOAD_MS = 180_000;
/**
 * A load's render-thread boundary: every decoded asset's ring resident (R29).
 * R25's bound for the same wait (#60); CI's rings land 0.3-2.6 s after the
 * load's acknowledgement on this package.
 */
const RESIDENT_MS = 30_000;
/** Waiting for a telemetry predicate: 3 ticks, so a missed tick is not a flake. */
const TELEMETRY_MS = 3 * TICK_MS;
/** `show.stop` must acknowledge inside its own grace window, plus slack. */
const STOP_MS = GRACE_MS + 2_000;

// --- Which machine this is (Findings R12, R13) -------------------------------
//
// The zero conjuncts (no drops, no underruns, no slate) and the 3000 ms rise
// bound are claims about the REFERENCE machine (SPEC §0.3). They are asserted
// there and only there. A GitHub Actions runner, 3 arm64 cores on a shared VM,
// skips them, logs its reason, and the dress job's ran/exercised floors count
// the skip. The mechanism is the tree's own (steps 11 and 13 read `CI`), made
// fail-closed so that it cannot flip silently:
//
// - Neither `CI` nor `GITHUB_ACTIONS` is set: the normative machine. Asserted.
// - `GITHUB_ACTIONS=true`: a CI runner. The Actions runner sets it, with
//   `CI=true`, for every step, and nothing else sets it. Skipped, with the
//   reason logged as a `SKIP normative:` line.
// - Anything else (a stray `CI=1` in a shell, or a half-set pair): refused.
//   The normative assertion FAILS rather than skips, so a variable on the
//   normative machine cannot turn the zero claims into silent skips. On the
//   runner the opposite flip cannot happen either: CI always sets the variable,
//   and if it did not, the zero assertions would run there and fail red.

type Machine =
  | { kind: "normative" }
  | { kind: "ci"; reason: string }
  | { kind: "unidentified"; why: string };

function whichMachine(): Machine {
  const ci = process.env["CI"] ?? "";
  const actions = process.env["GITHUB_ACTIONS"] ?? "";
  if (ci === "" && actions === "") return { kind: "normative" };
  if (actions === "true") {
    return {
      kind: "ci",
      reason: `a GitHub Actions runner (GITHUB_ACTIONS=true), not the reference machine (SPEC §0.3)`,
    };
  }
  return { kind: "unidentified", why: `CI=${JSON.stringify(ci)}, GITHUB_ACTIONS=${JSON.stringify(actions)}` };
}

/**
 * A reference-hardware claim: asserted on the normative machine, skipped with
 * its reason on a GitHub Actions runner, refused anywhere else.
 */
function normativeOnly(what: string, check: () => void): void {
  const m = whichMachine();
  if (m.kind === "ci") {
    console.log(`SKIP normative: ${what} — ${m.reason}`);
    return;
  }
  if (m.kind === "unidentified") {
    assert.fail(
      `refusing to skip "${what}" on an unidentified machine (${m.why}): normative assertions skip only on a GitHub Actions runner`,
    );
  }
  check();
}

/**
 * R12's backstops, asserted on every machine: about an order of magnitude
 * above the CI sightings at the gate (drops 0–3, underruns 152–211, watchdog
 * trips 0–1; over a whole run at most 4, 315 and 2). A count past one is a
 * gross regression, not the runner (Finding R12, decided 2026-10-03).
 */
const BACKSTOP = { drops: 20, underruns: 2000, watchdogTrips: 10 } as const;
/**
 * R13's backstop: a bus rise must come within this on every machine. It is
 * sized from the sightings: 2.5× the worst (3986 ms), ten telemetry ticks, and
 * the same window `recall.e2e.ts` uses for the same witness (`302c0e3`). How
 * fast the rise comes, `RISE_MS + TICK_MS`, is the normative bound.
 */
const RISE_BACKSTOP_MS = 10 * TICK_MS;
/**
 * R13: from the take (step 4) or the play (step 6) returning, to the first
 * tick with the bus above the floor, in ms. It is measured with the wait's own
 * 50 ms poll, so it can read up to 50 ms late. It is null until measured.
 */
let step4RiseMs: number | null = null;
let step6RiseMs: number | null = null;

const ADMIN = "admin-token";
const RENDER = "render-token";
const OPERATOR = "operator-token";

const PKG = resolve(import.meta.dirname, "../../../tests/fixtures/dress_show");
const ENGINE_BIN = resolve(import.meta.dirname, "../../../target/debug/nbe-engine");

let server: ControlPlaneServer;
/** How many `show.stop` directives R16's knob delayed (`NBE_DRESS_STOP_DELAY_MS`). */
let stopDelayFired = 0;
let state: ControlPlaneState;
// Item 4: the production journal, not the no-op stub. Every write is the
// production one (fsync, rename, directory fsync); an on-air command's
// response waits for it, as it does in production.
let persistence: StatePersistence;
let journalPath: string;
const journalWaits: Array<{ command: string; ms: number; atUtc: string }> = [];
/** Every write, debounced ones included: start (UTC) and length. */
const journalFlushes: Array<{ atUtc: string; ms: number }> = [];
let journalFailures = 0;
/** The control plane's audit file: step 9 reads its `belief.corrected` row (D6). */
let auditFile: string;
let engine: ChildProcess;
let engineLog: string[] = [];
let ws: WebSocket;

/** Telemetry frames seen on the operator connection, in order. */
const ticks: Record<string, unknown>[] = [];
/** Every server-pushed frame, for the gapless-version and event assertions. */
const pushes: Record<string, unknown>[] = [];
/** showState values seen on stateChange frames, in order. */
const showStates: string[] = [];
/** Per-command timings — a charter artifact, and the only way to tell an
 *  engine latency from a measurement that started inside a 46-second load. */
const timings: { command: string; atMs: number; tookMs: number }[] = [];
/** When the harness started, so every timing is relative to one origin. */
const T0 = Date.now();
/** First tick at which the clock was observed advancing, relative to T0. */
let clockMovedAtMs: number | null = null;
/** First tick at which the clip bus was observed above the floor. */
let clipAudibleAtMs: number | null = null;

function send(
  command: string,
  payload: unknown = {},
  timeoutMs: number = COMMAND_MS,
): Promise<Record<string, unknown>> {
  const id = randomUUID();
  return new Promise((resolvePromise, reject) => {
    const timer = setTimeout(
      () => reject(new Error(`timeout after ${timeoutMs} ms waiting for ${command}`)),
      timeoutMs,
    );
    const onMessage = (raw: Buffer): void => {
      const frame = JSON.parse(raw.toString()) as Record<string, unknown>;
      // SPEC §5.4: the response correlates by `requestId`, not `id`. Matching
      // on `id` silently never resolves — every step timed out and blamed the
      // engine for a bug in this file.
      if (frame["requestId"] !== id) return;
      clearTimeout(timer);
      ws.off("message", onMessage);
      resolvePromise(frame);
    };
    ws.on("message", onMessage);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

async function ok(
  command: string,
  payload: unknown = {},
  timeoutMs: number = COMMAND_MS,
): Promise<Record<string, unknown>> {
  const startedAt = Date.now();
  const reply = await send(command, payload, timeoutMs);
  timings.push({
    command,
    atMs: startedAt - T0,
    tookMs: Date.now() - startedAt,
  });
  assert.equal(
    reply["status"],
    "ok",
    `${command} must succeed; got ${JSON.stringify(reply["error"] ?? reply)}`,
  );
  return reply;
}

/** A mark in the engine's log: its length, in characters, so far. */
function engineLogMark(): number {
  return engineLog.join("").length;
}

/**
 * R21's attribution: the engine's own lines, since `mark`, that name a
 * dropped frame. A frame never drawn has an R33 line (with how late the wake
 * came and how long the tick before it ran); a frame drawn but submitted after
 * the next frame's boundary has an R21 line (with how long the tick before it
 * ran, how late the wake came, the work before the draw, and the draw). Both are rate-limited in the engine,
 * and a suppressed count rides the next line let through.
 */
function dropLines(mark: number): string[] {
  return engineLog
    .join("")
    .slice(mark)
    .split("\n")
    .filter((l) => l.includes(R21_LINE) || l.includes(R33_LINE));
}

/**
 * R21's backstop (the user's ruling of 2026-11-04, third set, item 2). On the
 * normative machine a step's drops are zero, strictly. On a GitHub Actions
 * runner a drop is tolerated only when the engine's own line ties it to a late
 * wake that the tick before it did not cause (the tightened rule, ruled
 * 2026-11-04, night), and a show tolerates at most `TIED_DROPS_CAP` of them. Anywhere else
 * the strict bound applies (fail-closed).
 *
 * Which line explains each count, and whether it ties the count to a late
 * wake, is `drop-account.ts`'s rule, pinned by `drop-account.test.ts` in
 * `npm test`. A count no line explains (the engine's rate limit suppressed it)
 * is unattributed and fails, as does a count whose line does not tie it to a
 * late wake: a slow draw, or a slow tick (the tick before overran).
 */
const TIED_DROPS_CAP = 8; // PROVISIONAL (the ruling): revisited after three green macos-15 runs.
let tiedDrops = 0;

/** Wait, a telemetry tick at most, for the line of the count `after` to arrive. */
async function dropLinesArrived(after: number): Promise<void> {
  const deadline = Date.now() + TICK_MS;
  const arrived = () => dropLines(0).some((l) => (lineFields(l)["dropped_total"] ?? 0) >= after);
  while (!arrived() && Date.now() < deadline) await new Promise((r) => setTimeout(r, 50));
}

/** A step's drops: none on the normative machine; on a runner, each tied to a late wake, within the show's cap. */
async function noDropsOrTiedOnes(what: string, before: number, after: number, mark: number): Promise<void> {
  if (whichMachine().kind !== "ci") {
    assert.equal(
      after,
      before,
      `${what}: ${before} -> ${after}; the engine's lines for them: ${JSON.stringify(dropLines(mark))}`,
    );
    return;
  }
  if (after === before) return;
  await dropLinesArrived(after);
  const a = accountDrops(dropLines(0), before, after, HOUSE_RATE);
  tiedDrops += a.tied.length;
  console.log(
    `R21-BACKSTOP ${JSON.stringify({ what, before, after, tied: a.tied, untied: a.untied, unexplained: a.unexplained, showTied: tiedDrops, cap: TIED_DROPS_CAP, provisional: true })}`,
  );
  const detail = `${before} -> ${after}; the engine's lines for them: ${JSON.stringify(a.lines)}`;
  assert.deepEqual(
    a.unexplained,
    [],
    `${what}: no engine line explains drop count(s) ${JSON.stringify(a.unexplained)} (unattributed); ${detail}`,
  );
  assert.deepEqual(
    a.untied,
    [],
    `${what}: drop count(s) ${JSON.stringify(a.untied)} are not tied to a late wake (a slow draw, or a slow tick: the tick before overran); ${detail}`,
  );
  assert.ok(
    tiedDrops <= TIED_DROPS_CAP,
    `${what}: ${tiedDrops} drops tied to a late wake this show, over the provisional cap of ${TIED_DROPS_CAP}; ${detail}`,
  );
}

/**
 * R29 (R25's construction, R5's class): wait for the load to complete on the
 * render thread, not only for the engine's acknowledgement of it.
 *
 * `show.load` is acknowledged before the render thread's load boundary, where
 * R20's rings upload on the thread the directives share. A `show.start` sent
 * inside that boundary waits behind the uploads while the control plane
 * already reads RUNNING, so step 3's clock window expired against upload time:
 * #65's run `39603865448` applied `show.start` 3333 ms after sending it. Since
 * R20, CI's start-to-clock lag on this package is 1712-2785 ms on green runs
 * against 241-1246 ms before it (R29's row). Pressing START while the package
 * is still loading is not what an operator does (R5's words).
 */
async function awaitLoadComplete(mark: number, what: string): Promise<void> {
  const seen = () => residency(engineLog.join("").slice(mark).split("\n"));
  const deadline = Date.now() + RESIDENT_MS;
  while (Date.now() < deadline) {
    if (loadComplete(seen())) return;
    await new Promise((r) => setTimeout(r, 50));
  }
  const r = seen();
  assert.fail(
    `${what}: the load must complete, every decoded asset's ring resident, within ` +
      `${RESIDENT_MS} ms (decoded ${r.decoded}, resident ${r.resident}; last log: ` +
      `${JSON.stringify(engineLog.slice(-3))})`,
  );
}

/** Wait until a telemetry tick satisfies `pred`, or fail with what was seen. */
async function untilTelemetry(
  what: string,
  pred: (t: Record<string, unknown>) => boolean,
  ms: number = TELEMETRY_MS,
): Promise<Record<string, unknown>> {
  const deadline = Date.now() + ms;
  const seen = ticks.length;
  while (Date.now() < deadline) {
    const hit = ticks.slice(seen).find(pred);
    if (hit) return hit;
    await new Promise((r) => setTimeout(r, 50));
  }
  const last = ticks.at(-1);
  throw new Error(
    `waited ${ms} ms for ${what}; last telemetry was ${JSON.stringify(last ?? null)}`,
  );
}

/** The machine's GPU, thermal and power state, sampled once a second for the
 *  whole dress (the operator's request of 2026-12-06): `sysmon.jsonl` beside
 *  the engine log, and a `# SYSMON` summary line at the end. */
let sysmon: SysmonRun | null = null;
const SYSMON_FILE = resolve(import.meta.dirname, "../../../target/dress-rehearsal/sysmon.jsonl");

before(async () => {
  {
    mkdirSync(dirname(SYSMON_FILE), { recursive: true });
    writeFileSync(SYSMON_FILE, "");
    const s = startSysmon(SYSMON_FILE);
    if ("run" in s) sysmon = s.run;
    else console.log(`# SYSMON unavailable: ${s.unavailable}`);
    console.log(`# GPU-SETTING NBE_GPU=${process.env["NBE_GPU"] ?? "(unset: the engine's default, discrete)"}`);
  }
  assert.ok(
    existsSync(ENGINE_BIN),
    `the engine binary must be built before the dress rehearsal: ${ENGINE_BIN}\n` +
      `run: cargo build -p nbe-engine`,
  );
  assert.ok(existsSync(join(PKG, "manifest.json")), `dress package missing at ${PKG}`);

  const tmp = tempDir("nbe-dress-");
  state = new ControlPlaneState();
  auditFile = join(tmp, "audit.jsonl");
  journalPath = join(tmp, "control-plane-state.json");
  persistence = new StatePersistence(state, journalPath);
  {
    const flush = persistence.flush.bind(persistence);
    persistence.flush = () => {
      const t0 = performance.now();
      const atUtc = new Date().toISOString().slice(11, 23);
      return flush().then(() => {
        journalFlushes.push({ atUtc, ms: performance.now() - t0 });
        if (!persistence.writeOk()) journalFailures += 1;
      });
    };
    const committed = persistence.onCommitted.bind(persistence);
    persistence.onCommitted = (command: string) => {
      const t0 = performance.now();
      // Wall time, UTC to the millisecond, as the engine log's drop lines
      // read: whether a drop falls inside a journal write is a question the
      // log can answer.
      const atUtc = new Date().toISOString().slice(11, 23);
      const wait = committed(command);
      if (wait === undefined) return;
      return wait.then(() => {
        journalWaits.push({ command, ms: performance.now() - t0, atUtc });
      });
    };
  }
  server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin", [RENDER]: "render", [OPERATOR]: "operator" } },
    audit: new AuditLog(auditFile),
    state,
    persistence,
    // The real §5.9.5 window: this gate measures the production number.
    showStopGraceMs: GRACE_MS,
    warn: () => {},
  });

  // R16's falsification knob (harness-only; off unless set). Delays the
  // `show.stop` directive on its way to the engine by this many ms, so the
  // control plane has answered and is ticking STOPPED while the engine's clock
  // still runs: the race R16 caught on CI, arranged on purpose. Nothing else
  // is delayed, and nothing else is sent during step 10.
  const stopDelayMs = Number(process.env.NBE_DRESS_STOP_DELAY_MS ?? 0);
  if (stopDelayMs > 0) {
    const send = server.bridge.send.bind(server.bridge);
    server.bridge.send = (d) => {
      if (d.command !== "show.stop") return send(d);
      stopDelayFired += 1;
      setTimeout(() => send(d), stopDelayMs);
    };
  }

  // The engine is a separate process reached over the real protocol — no
  // in-process bridge, no mock. That is the whole point of this test.
  engine = spawn(ENGINE_BIN, [], {
    env: {
      ...process.env,
      NBE_CP_URL: `ws://127.0.0.1:${server.port}/nbe/v0.3`,
      NBE_RENDER_TOKEN: RENDER,
      // The silent sink unless the environment asks for the device (the
      // device-audio design record, D7): a test never plays through, or
      // re-rates, the machine's speakers. A soak may set `device`.
      NBE_AUDIO_SINK: process.env.NBE_AUDIO_SINK ?? "null",
      NBE_HOUSE_RATE: "30",
      RUST_LOG: "info",
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  const record = (b: Buffer): void => {
    engineLog.push(b.toString());
  };
  engine.stdout?.on("data", record);
  engine.stderr?.on("data", record);

  // Operator connection: what a human's dashboard would hold.
  // §16.0: `operator` may not run show.load or show.start — only show.stop, in
  // an emergency. A scripted show drives the whole lifecycle, so the rehearsal
  // holds an admin connection.
  ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, {
    headers: { Authorization: `Bearer ${ADMIN}`, "X-NBE-Role": "admin" },
  });
  ws.on("message", (raw: Buffer) => {
    const frame = JSON.parse(raw.toString()) as Record<string, unknown>;
    if (frame["kind"] === "telemetry") {
      ticks.push(frame);
      const d = frame["data"] as Record<string, unknown> | undefined;
      if (clockMovedAtMs === null && ((d?.["masterClockFrame"] as number) ?? 0) > 0) {
        clockMovedAtMs = Date.now() - T0;
      }
      const peaks = d?.["busPeakDbfs"] as Record<string, number> | undefined;
      if (clipAudibleAtMs === null && (peaks?.["clip"] ?? -120) > -60) {
        clipAudibleAtMs = Date.now() - T0;
      }
    }
    // §10.1's telemetry tick does NOT carry showState — it rides on the
    // §5.4.1 stateChange frame instead. Observed on the wire, and recorded as
    // an [RI-3] finding: a dashboard holding only telemetry cannot say whether
    // the show is running. (§2c, 2026-10-14: true when written. SPEC v0.4 row
    // 4 put `showState` on the tick, control-plane owned, and step 10's
    // `STEP10` line finds the transition tick by it.)
    if (frame["kind"] === "stateChange") {
      const st = (frame["state"] as Record<string, unknown> | undefined)?.["showState"];
      if (typeof st === "string") showStates.push(st);
    }
    if (frame["kind"]) pushes.push(frame);
  });
  await new Promise<void>((r, reject) => {
    const timer = setTimeout(() => reject(new Error("operator connect timed out")), COMMAND_MS);
    ws.once("open", () => {
      clearTimeout(timer);
      r();
    });
    ws.once("error", reject);
  });

  // Telemetry is opt-in. Nothing pushes ticks to a connection that has not
  // asked for them, so without this subscribe every wire-level assertion in
  // this file starves with "last telemetry was null".
  await new Promise<void>((r) => {
    ws.send(
      JSON.stringify({
        v: "0.3",
        id: randomUUID(),
        command: "system.telemetry.subscribe",
        payload: { intervalMs: TICK_MS },
      }),
    );
    setTimeout(r, 200);
  });

  // Wait for the engine to register as a render session. Nothing in the show
  // is meaningful until a render node is attached.
  const deadline = Date.now() + ENGINE_READY_MS;
  while (Date.now() < deadline) {
    if (server.wsBridge.renderNodeCount() > 0) return;
    if (engine.exitCode !== null) {
      throw new Error(
        `the engine exited before connecting (code ${engine.exitCode}):\n${engineLog.join("")}`,
      );
    }
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(
    `no render node registered within ${ENGINE_READY_MS} ms:\n${engineLog.join("")}`,
  );
});

after(async () => {
  if (sysmon) {
    await sysmon.stop();
    try {
      console.log(`# SYSMON ${JSON.stringify(summarizeFile(sysmon.file))}`);
    } catch (e) {
      console.log(`# SYSMON unreadable: ${String(e)}`);
    }
  }
  // Failure artifacts, per the charter: a real-time gate that fails without
  // evidence costs a re-run to learn anything. Written unconditionally and
  // cheap; CI uploads the directory.
  try {
    const dir = resolve(import.meta.dirname, "../../../target/dress-rehearsal");
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "engine.log"), engineLog.join(""));
    writeFileSync(join(dir, "telemetry.jsonl"), ticks.map((t) => JSON.stringify(t)).join("\n"));
    writeFileSync(join(dir, "pushes.jsonl"), pushes.map((f) => JSON.stringify(f)).join("\n"));
    writeFileSync(join(dir, "show-states.json"), JSON.stringify(showStates, null, 2));
    writeFileSync(
      join(dir, "timings.json"),
      JSON.stringify({ timings, clockMovedAtMs, clipAudibleAtMs, recordSpan }, null, 2),
    );
  } catch {
    // Artifacts are diagnostics, never a reason to fail the gate.
  }
  engine?.kill("SIGKILL");
  ws?.close();
  if (server) await server.close();
});

test("[RI-1] step 1: preflight passes on the dress package with a populated report", () => {
  // RUNS preflight. The first version only read `preflight_report.json` off
  // disk — a gitignored file written as a side effect of step 2's `show.load`,
  // which runs AFTER this step. On a clean checkout it failed ENOENT; on any
  // later run it passed against whatever the previous run left behind. It
  // proved a JSON file existed and said `airReady`, which a hand-written file
  // satisfies equally well.
  const bin = resolve(import.meta.dirname, "../../../target/debug/nbe-preflight");
  assert.ok(existsSync(bin), `nbe-preflight must be built: ${bin}`);
  const run = spawnSync(bin, ["--package-path", PKG], { encoding: "utf8" });
  assert.equal(
    run.status,
    0,
    `preflight must exit 0 on the dress package; got ${run.status}: ${run.stderr}`,
  );

  const report = JSON.parse(
    readFileSync(join(PKG, "preflight_report.json"), "utf8"),
  ) as Record<string, unknown>;
  assert.equal(report["manifestValid"], true);
  assert.equal(report["airReady"], true);
  assert.deepEqual(report["errors"], []);
  // Populated, not merely present: a report of empty arrays proves nothing.
  const assets = report["assets"] as unknown[];
  assert.ok(assets.length >= 4, `report must cover every asset, saw ${assets.length}`);
});

test("[RI-1] step 2: show.load, and a render node acknowledges it", async () => {
  const mark = engineLogMark();
  const reply = await ok("show.load", { packagePath: PKG }, LOAD_MS);
  const version = (reply["stateVersion"] ?? 0) as number;
  assert.ok(version > 0, "an accepted command must bump stateVersion");

  // §5.9.5: the engine confirms with appliedStateVersion. Without a render
  // node applying directives, everything after this step is theatre.
  await untilTelemetry(
    "the engine to report a fresh connection",
    (t) => ((t["data"] as Record<string, unknown>)?.["engineConnected"] ?? false) === true,
    ENGINE_READY_MS,
  );

  // And wait for the engine to have actually APPLIED the load, which is what the
  // comment above has always claimed this step does.
  //
  // It did not, and that was finding R5 in its entirety. The engine applies
  // directives in arrival order (§5.9) and `show.load` decodes every asset —
  // 10.7 s for this package on the reference machine. `show.start` therefore sat
  // queued behind it while the control plane had already recorded RUNNING, so
  // `masterClockFrame` read 0 for ~5.8 s and step 3's window expired against
  // decode time rather than against clock-start latency. Measured 2026-09-11:
  // showState RUNNING at t=3005 ms, first non-zero frame at t=10014 ms, then
  // exactly 30 frames a second thereafter — the clock was never the defect.
  //
  // Pressing START while the package is still loading is not something an
  // operator does, and a rehearsal that does it is not playing the show.
  const applied = await server.awaitApplied(version, LOAD_MS);
  assert.ok(
    applied,
    `the engine must confirm it applied show.load (stateVersion ${version}) ` +
      `within ${LOAD_MS} ms; §5.9.5 is the contract`,
  );

  // And for the render thread to have finished the load (R29): applied is
  // the directive thread's word, and R20's rings upload after it.
  await awaitLoadComplete(mark, "step 2");
});

test("[RI-1] the engine binary is actually running its audio driver", async () => {
  // This is the wiring gate that three Rust tests failed to be. It observes an
  // EFFECT, not text: `EngineState::bus_peaks` is empty at construction and is
  // only ever written by `AudioDriver::publish`, reachable solely from
  // `cycle()`. So bus keys arriving in telemetry from a separately-spawned
  // binary, over the real protocol, cannot be forged by printing a line.
  const tick = await untilTelemetry("a telemetry tick carrying bus peaks", (t) => {
    const peaks = (t["data"] as Record<string, unknown> | undefined)?.["busPeakDbfs"] as
      | Record<string, number>
      | undefined;
    return peaks !== undefined && Object.keys(peaks).length > 0;
  });
  const peaks = (tick["data"] as Record<string, unknown>)["busPeakDbfs"] as Record<
    string,
    number
  >;
  assert.ok(
    Object.keys(peaks).length >= 8,
    `the driver must publish every §8.1 bus, saw ${JSON.stringify(Object.keys(peaks))}`,
  );
});

test("[RI-1] step 3: show.start runs the clock", async () => {
  await ok("show.start", { startClock: true });
  assert.ok(
    showStates.includes("RUNNING"),
    `show.start must announce RUNNING on a stateChange frame; saw ${JSON.stringify(showStates)}`,
  );
  const running = await untilTelemetry("a tick after show.start", () => true);
  const first = ((running["data"] as Record<string, unknown>)["masterClockFrame"] ?? 0) as number;

  // Advancing, not merely present. A clock stuck at its start value satisfies
  // every "field exists" assertion ever written.
  const advanced = await untilTelemetry(
    "masterClockFrame to advance",
    (t) => (((t["data"] as Record<string, unknown>)["masterClockFrame"] ?? 0) as number) > first,
  );
  const second = ((advanced["data"] as Record<string, unknown>)["masterClockFrame"] ??
    0) as number;
  assert.ok(second > first, `clock must advance: ${first} -> ${second}`);
});

test("[RI-1] step 4: a take with audio follow raises the clip bus on the wire", async () => {
  await ok("preview.set", { itemRef: "A1" });
  await ok("view.take", { transition: "cut", audio: { transition: "follow" } });
  const tookAt = Date.now();

  // The wire-visible proof that audio follows video: the control plane never
  // computes this number — it comes from the engine's own graph, through
  // telemetry, because a real clip with a real AAC track is being decoded.
  // R13: the rise must COME, within the backstop, on every machine. How fast it
  // comes is a reference-hardware claim, asserted at the gate (normative only).
  const tick = await untilTelemetry(
    "busPeakDbfs.clip to rise",
    (t) => {
      const peaks = (t["data"] as Record<string, unknown> | undefined)?.["busPeakDbfs"] as
        | Record<string, number>
        | undefined;
      return (peaks?.["clip"] ?? -120) > -60;
    },
    RISE_BACKSTOP_MS,
  );
  step4RiseMs = Date.now() - tookAt;
  const peaks = (tick["data"] as Record<string, unknown>)["busPeakDbfs"] as Record<
    string,
    number
  >;
  const clip = peaks["clip"] ?? -120;
  assert.ok(clip > -60, `clip bus should carry the take: ${clip} dBFS`);
});

test("[RI-1] step 5: a 15-frame mix drops no frames", async () => {
  const mark = engineLogMark();
  const before = await droppedNow();
  await ok("preview.set", { itemRef: "A2" });
  await ok("view.take", { transition: "mix", durationFrames: 15 });
  // Two ticks so the whole transition is inside the measured window.
  await new Promise((r) => setTimeout(r, RISE_MS));
  const after = await droppedNow();
  await noDropsOrTiedOnes("a mix must not drop frames", before, after, mark);
});

test("[RI-1] step 6: a soundboard stab raises the sfx bus and drops nothing", async () => {
  const mark = engineLogMark();
  const before = await droppedNow();
  await ok("soundboard.play", { assetId: "stab_sfx" });
  const playedAt = Date.now();
  // R13, as in step 4: the rise must come within the backstop everywhere; its
  // speed is asserted at the gate, on the normative machine only.
  const tick = await untilTelemetry(
    "busPeakDbfs.sfx to rise",
    (t) => {
      const peaks = (t["data"] as Record<string, unknown> | undefined)?.["busPeakDbfs"] as
        | Record<string, number>
        | undefined;
      return (peaks?.["sfx"] ?? -120) > -60;
    },
    RISE_BACKSTOP_MS,
  );
  step6RiseMs = Date.now() - playedAt;
  const peaks = (tick["data"] as Record<string, unknown>)["busPeakDbfs"] as Record<
    string,
    number
  >;
  const sfx = peaks["sfx"] ?? -120;
  assert.ok(sfx > -60, `sfx bus should carry the stab: ${sfx} dBFS`);
  const after = await droppedNow();
  await noDropsOrTiedOnes("a soundboard trigger must not cost a frame", before, after, mark);
});

test("[RI-1] step 7: an audio.bus.set is accepted and the graph survives it", async () => {
  // The predicate here used to be `() => true`, which asserts nothing at all:
  // the step passed with `audio.bus.set` a complete no-op, while its name
  // claimed the change was "reflected on the next tick".
  //
  // What is actually observable on the wire is that the command is accepted,
  // that the engine keeps publishing bus meters afterwards (so the graph
  // survived the change rather than wedging), and that the show keeps running.
  // The gain value itself is not in telemetry — §10.1 carries peaks, not
  // per-bus gain — so asserting a level here would be asserting a number the
  // protocol does not send. The graph-level behaviour is gated by the engine
  // suite (`audio_directives_parse_into_intents_and_apply_to_the_graph`).
  // `untilTelemetry` already only considers ticks that arrive AFTER the
  // awaited command, so the index guard an earlier version used here was
  // unreachable. Removed rather than left as decoration.
  await ok("audio.bus.set", { bus: "music", gainDb: -20 });
  const after = await untilTelemetry(
    "a tick carrying live bus meters after the bus change",
    (t) => {
      const peaks = (t["data"] as Record<string, unknown> | undefined)?.["busPeakDbfs"] as
        | Record<string, number>
        | undefined;
      return peaks !== undefined && Object.keys(peaks).length >= 8;
    },
  );
  assert.ok(
    showStates.includes("RUNNING"),
    "the show must still be running after an audio.bus.set",
  );
  assert.ok(
    (after["data"] as Record<string, unknown>)["engineConnected"] === true,
    "the engine must still be connected after an audio.bus.set",
  );
});

test("[RI-1] a non-house-rate clip takes cleanly and costs no frames", async () => {
  // NOT the AC-4 cadence gate. The first version of this step asserted that no
  // `itemEvent: end` arrives for a 12 fps take, and it could not fail:
  // `ItemEvent::End` is emitted only from `schedule_done`, which is spawned
  // only when the take payload carries the item's duration — and this take
  // carries none (A3 is untimed). (§2c, PR #37's two-key pass: this named the
  // field `durationFrames`, the transition's, which the engine read until
  // v0.4.8 row 2; the item's field is `itemDurationFrames`.) Nothing on the
  // wire moves when a clip is exhausted: `viewItem` does not clear and no event
  // fires. So the assertion was green whether or not cadence conversion
  // existed, which is exactly the defeatable gate this review spent three
  // rounds removing elsewhere (report §3.10).
  //
  // The cadence mapping is gated where the observable actually lives: in
  // pixels, by `a_12_fps_source_spans_30_house_frames_in_the_rendered_picture`
  // (crates/nbe-engine/tests/prompt05.rs), which reads back the View and fails
  // when the mapping reverts to 1:1. Two nbe-decode unit tests gate the
  // arithmetic itself.
  //
  // What this step honestly proves is narrower and still worth having: a
  // non-house-rate asset is in the package the rehearsal plays, it takes
  // without error, and it costs no dropped frames. Before this, no end-to-end
  // path touched a non-house-rate clip at all.
  const mark = engineLogMark();
  const before = await droppedNow();
  await ok("preview.set", { itemRef: "A3" });
  await ok("view.take", { transition: "cut" });
  const tick = await untilTelemetry(
    "A3 on air",
    (t) => (t["data"] as Record<string, unknown>)?.["viewItem"] === "A3",
  );
  assert.equal((tick["data"] as Record<string, unknown>)["viewItem"], "A3");
  await noDropsOrTiedOnes("taking a 12 fps source must not drop frames", before, await droppedNow(), mark);
});

// Step 8 rehearses `preview.set` mid-arc: the operator stages the next item
// while another is on air (A3, from the take before), and the staging is seen
// on the wire. It stages G, untimed and never taken by any step, so it cannot
// race an item's completion. It staged A1 until R19: A1 is timed (5 s), and
// when step 4's rise and step 5's preview outlast it, A1 ends on air and stays
// DONE (step 5's take resets only a LIVE or PLAYING item), so this step's
// `preview.set A1` raced A1's end, not the behaviour it rehearses.
test("[RI-1] step 8: preview.set is visible in telemetry", async () => {
  await ok("preview.set", { itemRef: "G" });
  const tick = await untilTelemetry(
    "previewItem to appear",
    (t) => (t["data"] as Record<string, unknown>)["previewItem"] === "G",
  );
  assert.equal((tick["data"] as Record<string, unknown>)["previewItem"], "G");
});

// --- Stream extension (Prompt 10 repair round) -------------------------------
//
// The rehearsal is the one place the real engine BINARY runs a show, so it is
// where the stream path must be seen running in it: `stream.start` on a live
// show, the binary's own loop handing surfaces to its stream thread, VideoToolbox
// + AAC on that thread, RTMP onto a socket. PR #30 shipped streaming without the
// rehearsal ever starting a stream.
//
// The ingest is a minimal in-test RTMP responder: it completes the handshake,
// answers `connect` / `createStream` / `publish` with canned AMF0 replies, and
// then counts what arrives. It does not parse media — the wire-level proofs
// (chunking, timestamps, codec headers) live in `prompt10_rtmp`, against a
// conforming double and a real MediaMTX. This step proves composition: the
// binary streams while the show runs, and stops inside the grace window.
//
// Placed before the gate so the gate's zero-drop / zero-underrun totals cover
// the streamed span. On a machine without a hardware H.264 encoder (CI) the
// engine refuses `stream.start` with E_NO_HARDWARE_ENCODER; the step asserts
// that refusal in the engine log and skips loudly — never green by absence.

/** How long the stream runs beside the show. */
const STREAM_SECS = 4;

interface RtmpSinkStats {
  connections: number;
  published: boolean;
  /** Bytes received after `publish` was answered: media plus chunk headers. */
  mediaBytes: number;
  /** Media messages reassembled from the client's chunks. */
  videoMessages: number;
  videoKeyframes: number;
  videoSequenceHeaders: number;
  audioMessages: number;
  audioSequenceHeaders: number;
  /** The first chunk the sink could not frame (it stops counting there). */
  parseError: string | null;
}

/**
 * Just enough chunk parsing to count media: the client's announced chunk size,
 * fmt 0 message headers (with the extended timestamp), fmt 3 continuations.
 * The client only ever sends fmt 0 first chunks, so fmt 1/2 are a parse error.
 * A chunk is consumed only once header AND body are both buffered.
 */
class ChunkCounter {
  private buf = Buffer.alloc(0);
  private chunkSize = 128;
  private cur: { type: number; remaining: number; ext: boolean; head: number[] } | null = null;
  constructor(private stats: RtmpSinkStats) {}
  feed(chunk: Buffer): void {
    this.buf = Buffer.concat([this.buf, chunk]);
    while (this.stats.parseError === null && this.step()) {
      // keep framing
    }
  }
  /** Frame one whole chunk; false when more bytes are needed. */
  private step(): boolean {
    if (this.buf.length < 1) return false;
    const b0 = this.buf[0] as number;
    const fmt = b0 >> 6;
    if ((b0 & 0x3f) < 2) {
      this.stats.parseError = `unexpected multi-byte chunk stream id ${b0 & 0x3f}`;
      return false;
    }
    let hdr: number;
    let msg: { type: number; remaining: number; ext: boolean; head: number[] };
    if (fmt === 0) {
      if (this.buf.length < 12) return false;
      const ext = this.buf.readUIntBE(1, 3) === 0xffffff;
      hdr = 12 + (ext ? 4 : 0);
      msg = { type: this.buf[7] as number, remaining: this.buf.readUIntBE(4, 3), ext, head: [] };
    } else if (fmt === 3 && this.cur !== null && this.cur.remaining > 0) {
      hdr = 1 + (this.cur.ext ? 4 : 0);
      msg = this.cur;
    } else {
      this.stats.parseError = `unexpected fmt ${fmt}`;
      return false;
    }
    const take = Math.min(msg.remaining, this.chunkSize);
    if (this.buf.length < hdr + take) return false;
    const body = this.buf.subarray(hdr, hdr + take);
    this.buf = this.buf.subarray(hdr + take);
    for (const byte of body.subarray(0, Math.max(0, 4 - msg.head.length))) msg.head.push(byte);
    msg.remaining -= take;
    this.cur = msg;
    if (msg.remaining === 0) this.complete(msg);
    return true;
  }
  private complete(msg: { type: number; head: number[] }): void {
    const [first, second] = msg.head;
    if (msg.type === 0x01 && msg.head.length === 4) {
      this.chunkSize = Buffer.from(msg.head).readUInt32BE(0);
    } else if (msg.type === 0x09) {
      this.stats.videoMessages += 1;
      if (first === 0x17 && second === 0x00) this.stats.videoSequenceHeaders += 1;
      else if (first === 0x17) this.stats.videoKeyframes += 1;
    } else if (msg.type === 0x08) {
      this.stats.audioMessages += 1;
      if (second === 0x00) this.stats.audioSequenceHeaders += 1;
    }
  }
}

function amfString(s: string): Buffer {
  const b = Buffer.alloc(3 + s.length);
  b[0] = 0x02;
  b.writeUInt16BE(s.length, 1);
  b.write(s, 3, "latin1");
  return b;
}
function amfNumber(n: number): Buffer {
  const b = Buffer.alloc(9);
  b[0] = 0x00;
  b.writeDoubleBE(n, 1);
  return b;
}
const AMF_NULL = Buffer.from([0x05]);
function amfObject(props: Array<[string, Buffer]>): Buffer {
  const parts: Buffer[] = [Buffer.from([0x03])];
  for (const [k, v] of props) {
    const key = Buffer.alloc(2 + k.length);
    key.writeUInt16BE(k.length, 0);
    key.write(k, 2, "latin1");
    parts.push(key, v);
  }
  parts.push(Buffer.from([0x00, 0x00, 0x09]));
  return Buffer.concat(parts);
}
/** One AMF0 command message on chunk stream 3, single chunk (payload ≤ 128). */
function rtmpCommand(streamId: number, payload: Buffer): Buffer {
  assert.ok(payload.length <= 128, "canned replies fit one default-size chunk");
  const h = Buffer.alloc(12);
  h[0] = 0x03; // fmt 0, csid 3
  h.writeUIntBE(0, 1, 3);
  h.writeUIntBE(payload.length, 4, 3);
  h[7] = 0x14;
  h.writeUInt32LE(streamId, 8);
  return Buffer.concat([h, payload]);
}

async function startRtmpSink(): Promise<{
  port: number;
  stats: RtmpSinkStats;
  close: () => void;
}> {
  const { createServer } = await import("node:net");
  const stats: RtmpSinkStats = {
    connections: 0,
    published: false,
    mediaBytes: 0,
    videoMessages: 0,
    videoKeyframes: 0,
    videoSequenceHeaders: 0,
    audioMessages: 0,
    audioSequenceHeaders: 0,
    parseError: null,
  };
  const sockets = new Set<import("node:net").Socket>();
  const srv = createServer((sock) => {
    stats.connections += 1;
    sockets.add(sock);
    sock.on("close", () => sockets.delete(sock));
    sock.on("error", () => {});
    let phase: "c0c1" | "c2" | "dialog" | "media" = "c0c1";
    // Every client byte after C2 is chunked; the counter frames all of it
    // (the dialog's Set Chunk Size is what it learns the chunk size from).
    const counter = new ChunkCounter(stats);
    let buf = Buffer.alloc(0);
    const answered = { connect: false, createStream: false, publish: false };
    sock.on("data", (chunk: Buffer) => {
      if (phase === "media") {
        stats.mediaBytes += chunk.length;
        counter.feed(chunk);
        return;
      }
      buf = Buffer.concat([buf, chunk]);
      if (phase === "c0c1" && buf.length >= 1537) {
        const c1 = buf.subarray(1, 1537);
        sock.write(Buffer.concat([Buffer.from([3]), Buffer.alloc(1536), c1]));
        buf = buf.subarray(1537);
        phase = "c2";
      }
      if (phase === "c2" && buf.length >= 1536) {
        buf = buf.subarray(1536);
        phase = "dialog";
        counter.feed(buf);
      } else if (phase === "dialog") {
        counter.feed(chunk);
      }
      if (phase !== "dialog") return;
      if (!answered.connect && buf.includes(amfString("connect"))) {
        answered.connect = true;
        sock.write(
          rtmpCommand(
            0,
            Buffer.concat([
              amfString("_result"),
              amfNumber(1),
              AMF_NULL,
              amfObject([["code", amfString("NetConnection.Connect.Success")]]),
            ]),
          ),
        );
      }
      if (!answered.createStream && buf.includes(amfString("createStream"))) {
        answered.createStream = true;
        sock.write(
          rtmpCommand(0, Buffer.concat([amfString("_result"), amfNumber(2), AMF_NULL, amfNumber(1)])),
        );
      }
      if (!answered.publish && buf.includes(amfString("publish"))) {
        answered.publish = true;
        sock.write(
          rtmpCommand(
            1,
            Buffer.concat([
              amfString("onStatus"),
              amfNumber(0),
              AMF_NULL,
              amfObject([["code", amfString("NetStream.Publish.Start")]]),
            ]),
          ),
        );
        stats.published = true;
        phase = "media";
        buf = Buffer.alloc(0);
      }
    });
  });
  await new Promise<void>((r) => srv.listen(0, "127.0.0.1", () => r()));
  const addr = srv.address();
  assert.ok(addr !== null && typeof addr === "object");
  return {
    port: addr.port,
    stats,
    close: () => {
      for (const s of sockets) s.destroy();
      srv.close();
    },
  };
}

test("[P10] step 9: a live stream publishes beside the running show and stops in the grace window", async () => {
  const sink = await startRtmpSink();
  try {
    const fields = () => (ticks.at(-1)?.["data"] ?? {}) as Record<string, unknown>;
    const spanStart = {
      dropped: await droppedNow(),
      underruns: (fields()["audioUnderrunsTotal"] ?? 0) as number,
    };
    const startReply = await ok("stream.start", {
      url: `rtmp://127.0.0.1:${sink.port}/live/rehearsal`,
    });
    const startAt = Date.now();
    const applied = await server.awaitApplied(
      (startReply["stateVersion"] ?? 0) as number,
      COMMAND_MS,
    );
    if (!applied) {
      // Same capability gate as the record steps: a refusal is distinguished
      // from a wedged pipeline by the engine's own log.
      const refused = engineLog.some(
        (l) => l.includes("E_NO_HARDWARE_ENCODER") || l.includes("E_NO_ZEROCOPY"),
      );
      assert.ok(
        refused,
        `stream.start produced no engine ack and no capability refusal in the engine log — pipeline wedged (last log lines: ${JSON.stringify(engineLog.slice(-3))})`,
      );
      console.log("SKIP stream step: engine refused stream.start (no hardware H.264 encoder / zero-copy chain on this machine)");
      // ~~The control plane recorded the command ("as commanded"); put it
      // back. `await ok("stream.stop", {})`~~ (§2c, v0.4.8 row 11, D6): the
      // dress rehearses the new truth rather than hiding the race. The
      // start's claim expired with its window, and the next fresh report
      // (`none`) corrects the belief to `idle` (§10.1.4). Wait for that,
      // bounded by §5.9.5's window plus two ticks from the start. Then there
      // is nothing to stop, and `stream.stop` is refused by name: the race
      // becomes a falsification of D3's precondition.
      const bound = GRACE_MS + 2 * TICK_MS;
      while (state.streamState !== "idle" && Date.now() - startAt < bound) await sleep(50);
      assert.equal(state.streamState, "idle", `the belief corrects to idle within ${bound} ms of the refused start (§10.1.4)`);
      const row = readFileSync(auditFile, "utf8")
        .split("\n")
        .filter((l) => l.length > 0)
        .map((l) => JSON.parse(l) as Record<string, unknown>)
        .find((r) => r["event"] === "belief.corrected");
      assert.ok(row, "the correction wrote its belief.corrected row");
      const correctedAfterMs = (row["ts"] as number) - startAt;
      assert.ok(correctedAfterMs <= bound, `corrected ${correctedAfterMs} ms after the start, inside ${bound} ms`);
      const stop = await send("stream.stop", {});
      assert.deepEqual(
        [stop["status"], stop["error"]],
        ["error", { code: "E_FORBIDDEN_STATE", message: "stream is idle" }],
        "D3's precondition: from idle there is nothing to stop",
      );
      console.log(
        `PATH step 9: refused start; the belief corrected live -> idle ${correctedAfterMs} ms after stream.start (bound ${bound} ms); stream.stop refused ("stream is idle")`,
      );
      return;
    }
    console.log("PATH step 9: the stream exercised (the engine acknowledged stream.start)");
    await untilTelemetry("the tick reports the stream live (the engine's publisher is, 2026-12-01)", (t) =>
      (t["data"] as Record<string, unknown>)?.["streamState"] === "live",
    );
    await sleep(STREAM_SECS * 1000);
    const stopStarted = Date.now();
    const stopReply = await ok("stream.stop", {});
    assert.ok(
      await server.awaitApplied((stopReply["stateVersion"] ?? 0) as number, STOP_MS),
      "the engine must apply stream.stop (thread gone, transport closed) before it acks",
    );
    const stopMs = Date.now() - stopStarted;
    const span = {
      dropped: (await droppedNow()) - spanStart.dropped,
      underruns: ((fields()["audioUnderrunsTotal"] ?? 0) as number) - spanStart.underruns,
    };
    const st = sink.stats;
    console.log(
      `STREAM: ${st.mediaBytes} bytes in ${STREAM_SECS} s over ${st.connections} connection(s): ` +
        `video ${st.videoMessages} messages (${st.videoSequenceHeaders} sequence header, ${st.videoKeyframes} keyframes), ` +
        `audio ${st.audioMessages} messages (${st.audioSequenceHeaders} sequence header); ` +
        `stream.stop applied in ${stopMs} ms; span drops ${span.dropped}, underruns ${span.underruns}`,
    );
    assert.ok(st.published, "the engine completed the RTMP publish dialog");
    assert.equal(st.parseError, null, "the engine's chunks frame cleanly");
    assert.ok(st.videoSequenceHeaders >= 1, "the encoder's AVC sequence header went out");
    // 30 fps for STREAM_SECS, less the dial: most frames must arrive.
    assert.ok(
      st.videoMessages >= STREAM_SECS * 30 * 0.5,
      `video flowed at the show's rate: ${st.videoMessages} messages in ${STREAM_SECS} s`,
    );
    assert.ok(st.videoKeyframes >= STREAM_SECS - 1, `1 s keyframes: saw ${st.videoKeyframes}`);
    assert.ok(st.audioSequenceHeaders >= 1, "the AAC sequence header went out");
    // 1024-sample packets at 48 kHz: 46.9 per second.
    assert.ok(
      st.audioMessages >= STREAM_SECS * 46 * 0.5,
      `the show's audio flowed: ${st.audioMessages} AAC messages in ${STREAM_SECS} s`,
    );
    assert.ok(stopMs <= STOP_MS, `stream.stop must apply within ${STOP_MS} ms, took ${stopMs} ms`);
  } finally {
    sink.close();
  }
});

// --- The gate (Findings R12, R13): one assertion per conjunct ---------------
//
// The RI-1 gate was one test with five asserts in order, so the first failure
// hid the rest. CI showed one count per run, and a red that was red by design
// read the same as a real one: two merge bookends recorded it green (Finding
// R12). It is split here:
//
// - FUNCTIONAL conjuncts gate on every machine.
// - The ZERO conjuncts are reference-hardware claims, asserted on the
//   reference machine only (`normativeOnly`).
// - Every count is asserted against its backstop on every machine, and logged
//   on one machine-readable line for the trend.
//
// This is the disposition decided on 2026-10-03.

interface GateCounts {
  drops: number;
  underruns: number;
  watchdogTrips: number;
  fallbackTicks: number;
  /** Indices of fallback ticks with no watchdog episode (trips ≤ clears). */
  fallbackTicksOutsideWatchdog: number[];
  qualityProfile: unknown;
  decodeSessions: unknown;
  /** The gate tick's `engineConnected`: whether the engine's report was fresh. */
  engineConnected: unknown;
  /** SPEC v0.4.26: the gate tick's load fields, as sent. */
  frameWorkMsMax: unknown;
  frameWorkMsMean: unknown;
  engineCpuPercent: unknown;
  /** SPEC v0.4.28: the gate tick's program loudness and true peak, as sent. */
  programMomentaryLufs: unknown;
  programShortTermLufs: unknown;
  programIntegratedLufs: unknown;
  programTruePeakDbtp: unknown;
  /** SPEC v0.4.29: the gate tick's compressor line and reduction, as sent. */
  audioCompressor: unknown;
  masterCompressorGrDb: unknown;
  /** SPEC v0.4.30: the gate tick's auto-level line, as sent. */
  audioAutoLevel: unknown;
}
let gateSnapshot: GateCounts | null = null;
/** How many ticks the gate read: item 10's second reading counts from there. */
let gateTicks = Number.NaN;

/**
 * Item 10 (the user's ruling of 2026-11-18 04:20, ruling 3): each step from 10
 * to 12c, the drop count at its start. Step 10 starts at the gate's own count;
 * each later step reads its start after one telemetry tick, so a drop in the
 * step before it has reached the tick. The second reading after 12c closes the
 * last step.
 */
const stepStarts: { step: string; before: number }[] = [];
async function markStepStart(step: string): Promise<void> {
  await new Promise((r) => setTimeout(r, TICK_MS));
  await settledTicks();
  stepStarts.push({ step, before: countsAt(ticks).drops });
}

/**
 * Item 15: before a reading, a last tick whose clock is behind (a tick the
 * control plane zero-filled) is waited past, up to 3 ticks, so the reading is
 * the next tick: the clock's other side. Never an earlier tick, which would
 * under-count the step before. Still behind after that: the reading is NaN.
 */
async function settledTicks(): Promise<void> {
  for (let n = 0; n < 3; n++) {
    const data = ticks.map((t) => (t["data"] ?? {}) as Record<string, unknown>);
    if (!clockBehind(data, data.length - 1)) return;
    await new Promise((r) => setTimeout(r, TICK_MS));
  }
}

/**
 * The show as the gate sees it, read ONCE so every gate test judges the same
 * ticks. Without that, a tick landing between two gate tests would split the
 * gate. A missing field reads NaN, which no assertion below accepts.
 */
function gate(): GateCounts {
  if (gateSnapshot) return gateSnapshot;
  const data = ticks.map((t) => (t["data"] ?? {}) as Record<string, unknown>);
  const last = data.at(-1) ?? {};
  // Item 15: a zero-filled last tick is not a reading (NaN, fail closed).
  const behind = clockBehind(data, data.length - 1);
  const num = (v: unknown): number => (!behind && typeof v === "number" ? v : Number.NaN);
  const outside: number[] = [];
  data.forEach((d, i) => {
    if (d["fallbackActive"] !== true) return;
    // A watchdog episode on the tick: trips outnumber clears (§10.3). The
    // watchdog's slate stays up until its clear, so a watchdog slate is always
    // inside one. Telemetry cannot tell an operator slate raised DURING an
    // episode from the watchdog's own slate; that blind spot is recorded with
    // Finding R12.
    if (!(num(d["watchdogTripsTotal"]) > num(d["watchdogClearsTotal"]))) outside.push(i);
  });
  gateTicks = ticks.length;
  gateSnapshot = {
    drops: num(last["droppedFramesTotal"]),
    underruns: num(last["audioUnderrunsTotal"]),
    watchdogTrips: num(last["watchdogTripsTotal"]),
    fallbackTicks: data.filter((d) => d["fallbackActive"] === true).length,
    fallbackTicksOutsideWatchdog: outside,
    qualityProfile: last["qualityProfile"],
    decodeSessions: last["decodeSessions"],
    engineConnected: last["engineConnected"],
    frameWorkMsMax: last["frameWorkMsMax"],
    frameWorkMsMean: last["frameWorkMsMean"],
    engineCpuPercent: last["engineCpuPercent"],
    programMomentaryLufs: last["programMomentaryLufs"],
    programShortTermLufs: last["programShortTermLufs"],
    programIntegratedLufs: last["programIntegratedLufs"],
    programTruePeakDbtp: last["programTruePeakDbtp"],
    audioCompressor: last["audioCompressor"],
    masterCompressorGrDb: last["masterCompressorGrDb"],
    audioAutoLevel: last["audioAutoLevel"],
  };
  return gateSnapshot;
}

test("[RI-1] gate: the profile is real (functional, every machine)", async () => {
  // Item 15: the gate is read once, from here on; not from a zero-filled tick.
  await settledTicks();
  // What this proves, and what it does not (Finding R12): the tick carries a
  // non-empty effective profile, and the engine's report behind the tick is
  // fresh (`engineConnected: true`). That closes the fallback §10.1.1
  // sanctions, the requested profile on a stale or absent report. It does NOT
  // prove the engine's probe produced the value. The control plane also fills
  // in the manifest's profile when a FRESH report carries none (`telemetry.ts`,
  // `f?.qualityProfile ?? state.qualityProfile`), which goes past §10.1.1's
  // text, and this gate cannot tell that fill from a measurement. The fix is
  // queued with Finding R12.
  const { qualityProfile, engineConnected } = gate();
  assert.equal(
    engineConnected,
    true,
    "the gate tick must carry a fresh engine report (engineConnected: true): otherwise qualityProfile is the requested profile, not the engine's",
  );
  assert.ok(
    typeof qualityProfile === "string" && qualityProfile !== "",
    `qualityProfile must be a non-empty string on a fresh report, saw ${JSON.stringify(qualityProfile)} (this does not prove the engine's probe produced it: Finding R12)`,
  );
});

test("[RI-1] gate: a decode session is held (functional, every machine)", () => {
  const { decodeSessions } = gate();
  assert.ok(
    typeof decodeSessions === "number" && decodeSessions >= 1,
    `a show playing real clips must hold a decode session, saw ${JSON.stringify(decodeSessions)}`,
  );
});

test("[board v2] gate: the engine's load is measured (functional, every machine; SPEC v0.4.26)", () => {
  // The render loop records each frame's work (tick.rs, note_frame_work) and
  // the tick reads the process CPU clock: on a fresh report of a running show
  // both are measurements, not the -1 sentinel. A render loop that stopped
  // recording reads -1 here. Logged for the trend; not yet gated on value.
  const { frameWorkMsMax, frameWorkMsMean, engineCpuPercent, engineConnected } = gate();
  console.log(`[board v2] load: frameWorkMsMax=${String(frameWorkMsMax)} frameWorkMsMean=${String(frameWorkMsMean)} engineCpuPercent=${String(engineCpuPercent)}`);
  assert.equal(engineConnected, true, "the gate tick must carry a fresh engine report");
  assert.ok(typeof frameWorkMsMax === "number" && frameWorkMsMax > 0, `frameWorkMsMax must be measured, saw ${JSON.stringify(frameWorkMsMax)}`);
  assert.ok(
    typeof frameWorkMsMean === "number" && frameWorkMsMean > 0 && frameWorkMsMean <= frameWorkMsMax,
    `frameWorkMsMean must be measured and at most the max, saw ${JSON.stringify(frameWorkMsMean)} (max ${JSON.stringify(frameWorkMsMax)})`,
  );
  assert.ok(typeof engineCpuPercent === "number" && engineCpuPercent >= 0, `engineCpuPercent must be measured, saw ${JSON.stringify(engineCpuPercent)}`);
});

test("[U7] gate: the program's loudness and true peak are measured (functional, every machine; SPEC v0.4.28)", () => {
  // The audio driver publishes the program meter after every block, and the
  // gate tick comes well past the 3 s short-term window: both windows are
  // full, so neither may be the -1 sentinel. Silence reads -70 LUFS and
  // -120 dBTP, real readings. The true peak can't exceed the limiter's
  // ceiling by more than the detector's 0.3 dB. The values are logged for
  // the trend, not gated on level: the dress's program level is the show's.
  const { programMomentaryLufs: m, programShortTermLufs: st, programIntegratedLufs: i, programTruePeakDbtp: tp, engineConnected } = gate();
  console.log(`[U7] program: momentary=${String(m)} shortTerm=${String(st)} integrated=${String(i)} LUFS, truePeak=${String(tp)} dBTP`);
  assert.equal(engineConnected, true, "the gate tick must carry a fresh engine report");
  for (const [what, v] of [["programMomentaryLufs", m], ["programShortTermLufs", st]] as const) {
    assert.ok(typeof v === "number" && v !== -1 && v >= -70 && v < 10, `${what} must be measured, saw ${JSON.stringify(v)}`);
  }
  assert.ok(typeof i === "number" && (i === -1 || (i > -70 && i < 10)), `programIntegratedLufs must be -1 or a gated reading, saw ${JSON.stringify(i)}`);
  assert.ok(typeof tp === "number" && tp !== -1 && tp >= -120 && tp <= 0.3, `programTruePeakDbtp must be measured and under the ceiling, saw ${JSON.stringify(tp)}`);
});

test("[U6] gate: the master compressor is gentle by default, from show.load (functional, every machine; SPEC v0.4.29)", () => {
  // The dress show declares no compressor, so show.load puts the operator's
  // default in force: gentle, source "default". A load that never set it
  // reads the graph's bypass (off, source "none") here. The reduction is a
  // measurement (0 or more), logged for the trend.
  const { audioCompressor, masterCompressorGrDb, engineConnected } = gate();
  console.log(`[U6] compressor: ${JSON.stringify(audioCompressor)} reduction=${String(masterCompressorGrDb)} dB`);
  assert.equal(engineConnected, true, "the gate tick must carry a fresh engine report");
  const c = audioCompressor as { preset?: unknown; source?: unknown } | undefined;
  assert.deepEqual([c?.preset, c?.source], ["gentle", "default"], `the compressor in force, saw ${JSON.stringify(audioCompressor)}`);
  assert.ok(typeof masterCompressorGrDb === "number" && masterCompressorGrDb >= 0, `masterCompressorGrDb must be measured, saw ${JSON.stringify(masterCompressorGrDb)}`);
});

test("[U7] gate: the master auto-level is off by default, its gain exactly 0 dB (functional, every machine; SPEC v0.4.31)", () => {
  // The dress show declares no autoLevel, so show.load leaves it off (source
  // "default"; the operator's rule of 2026-12-07: new audio processing ships
  // off). Off is a bypass: the gain in force is exactly 0 dB.
  const { audioAutoLevel, engineConnected } = gate();
  console.log(`[U7] auto-level: ${JSON.stringify(audioAutoLevel)}`);
  assert.equal(engineConnected, true, "the gate tick must carry a fresh engine report");
  const a = audioAutoLevel as { enabled?: unknown; source?: unknown; targetLufs?: unknown; gainDb?: unknown } | undefined;
  assert.deepEqual([a?.enabled, a?.source], [false, "default"], `the auto-level in force, saw ${JSON.stringify(audioAutoLevel)}`);
  assert.ok(typeof a?.targetLufs === "number" && a.targetLufs < 0, `targetLufs, saw ${JSON.stringify(a?.targetLufs)}`);
  assert.equal(a?.gainDb, 0, `off is a bypass: gainDb exactly 0, saw ${JSON.stringify(a?.gainDb)}`);
});

test("[RI-1] gate: every fallback tick lies inside a watchdog episode (functional, every machine)", () => {
  // Read across the WHOLE show so far, not merely at the end. On a runner the
  // watchdog may slate late frames (§10.3); nothing else may put the slate on
  // air during the rehearsal.
  const { fallbackTicks, fallbackTicksOutsideWatchdog } = gate();
  assert.deepEqual(
    fallbackTicksOutsideWatchdog,
    [],
    `the slate may go to air only as the watchdog's: ${fallbackTicks} fallback tick(s), these outside a watchdog episode (tick index): ${JSON.stringify(fallbackTicksOutsideWatchdog)}`,
  );
});

test(`[RI-1] gate: drops are inside their backstop (≤ ${BACKSTOP.drops}, every machine)`, () => {
  const { drops } = gate();
  assert.ok(
    drops <= BACKSTOP.drops,
    `droppedFramesTotal at the gate is ${drops}, over the backstop of ${BACKSTOP.drops}: a gross regression, not the runner (Finding R12)`,
  );
});

test(`[RI-1] gate: underruns are inside their backstop (≤ ${BACKSTOP.underruns}, every machine)`, () => {
  const { underruns } = gate();
  assert.ok(
    underruns <= BACKSTOP.underruns,
    `audioUnderrunsTotal at the gate is ${underruns}, over the backstop of ${BACKSTOP.underruns}: a gross regression, not the runner (Finding R12)`,
  );
});

test(`[RI-1] gate: watchdog trips are inside their backstop (≤ ${BACKSTOP.watchdogTrips}, every machine)`, () => {
  const { watchdogTrips } = gate();
  assert.ok(
    watchdogTrips <= BACKSTOP.watchdogTrips,
    `watchdogTripsTotal at the gate is ${watchdogTrips}, over the backstop of ${BACKSTOP.watchdogTrips}: a gross regression, not the runner (Finding R12)`,
  );
});

test("[RI-1] gate: the counts, logged for the trend (Findings R12, R13)", () => {
  // One line a bookend can read to extend the register's table without the
  // artifacts: the run, the commit, the machine, and every count.
  const g = gate();
  const line = {
    machine: whichMachine().kind,
    run: process.env["GITHUB_RUN_ID"] ?? null,
    // The commit under test. On a pull_request run GITHUB_SHA is GitHub's
    // test-merge commit, not the PR's head (run 37181092309 logged 26e0e1d for
    // head 83bfb60), so the dress job passes the head explicitly.
    sha: process.env["DRESS_HEAD_SHA"] ?? process.env["GITHUB_SHA"] ?? null,
    drops: g.drops,
    underruns: g.underruns,
    fallbackTicks: g.fallbackTicks,
    fallbackTicksOutsideWatchdog: g.fallbackTicksOutsideWatchdog.length,
    watchdogTrips: g.watchdogTrips,
    step4RiseMs,
    step6RiseMs,
    // R21's backstop: drops in steps 5-7 tied to a late wake, on a runner.
    tiedDrops,
    tiedDropsCap: { cap: TIED_DROPS_CAP, provisional: true },
    backstops: { ...BACKSTOP, riseMs: RISE_BACKSTOP_MS },
    normativeRiseMs: RISE_MS + TICK_MS,
  };
  console.log(`DRESS-COUNTS ${JSON.stringify(line)}`);
  for (const k of ["drops", "underruns", "watchdogTrips", "step4RiseMs", "step6RiseMs"] as const) {
    assert.ok(Number.isFinite(line[k]), `${k} must be measured, saw ${JSON.stringify(line[k])}`);
  }
});

test("[RI-1] gate (normative): zero drops across the show", () => {
  normativeOnly("zero drops across the show", () => {
    assert.equal(gate().drops, 0, "zero-drop across the whole show");
  });
});

test("[RI-1] gate (normative): zero audio underruns across the show", () => {
  normativeOnly("zero audio underruns across the show", () => {
    assert.equal(gate().underruns, 0, "no audio underruns across the show");
  });
});

test("[RI-1] gate (normative): the slate never went to air", () => {
  normativeOnly("the slate never went to air", () => {
    assert.equal(gate().fallbackTicks, 0, "the fallback slate must never have gone to air");
  });
});

test("[R13] step 4 (normative): the clip bus rose within 3000 ms", () => {
  normativeOnly("the clip bus rose within 3000 ms", () => {
    assert.ok(
      step4RiseMs !== null && step4RiseMs <= RISE_MS + TICK_MS,
      `the clip bus must rise within ${RISE_MS + TICK_MS} ms of the take, took ${step4RiseMs} ms`,
    );
  });
});

test("[R13] step 6 (normative): the sfx bus rose within 3000 ms", () => {
  normativeOnly("the sfx bus rose within 3000 ms", () => {
    assert.ok(
      step6RiseMs !== null && step6RiseMs <= RISE_MS + TICK_MS,
      `the sfx bus must rise within ${RISE_MS + TICK_MS} ms of the stab, took ${step6RiseMs} ms`,
    );
  });
});

test("[RI-1] step 10: show.stop acknowledges inside the grace window and the clock stops", async () => {
  stepStarts.push({ step: "step 10", before: gate().drops });
  const started = Date.now();
  const reply = await ok("show.stop", {});
  const elapsed = Date.now() - started;
  assert.ok(
    elapsed <= STOP_MS,
    `show.stop must acknowledge within ${STOP_MS} ms, took ${elapsed} ms`,
  );

  assert.ok(
    showStates.includes("STOPPED"),
    `show.stop must announce STOPPED; saw ${JSON.stringify(showStates)}`,
  );

  // R16: the frozen frame is read from a tick whose engine report POSTDATES
  // the stop, never from the transition tick. ~~`untilTelemetry("a tick after
  // show.stop", () => true)`~~ (§2c, 2026-10-14, the user's ruling): the first
  // tick after the response. The control plane answers a stop with no active
  // output without waiting for the engine (SPEC §5.9.5), and its tick carries
  // the last engine report it received, which can predate the stop: CI read
  // `592 -> 0` (run 38127329748).
  //
  // The witness, by construction:
  // 1. The stop's acknowledgement reaches the control plane at `ackedAt`
  //    (`awaitApplied`, in this process).
  // 2. A tick with `engineConnected: true` carries an engine report received
  //    no more than ENGINE_TELEMETRY_TTL_MS before the tick's own `ts`
  //    (`telemetry.ts`, `buildTick`: `engineFresh`, `ts: now`). A fresh tick
  //    with `ts > ackedAt + ENGINE_TELEMETRY_TTL_MS` therefore carries a
  //    report received after the acknowledgement.
  // 3. The engine sends its acknowledgements and its reports down one
  //    ordered queue (`channel.rs`, the pump drains the acks before it builds
  //    a report), and it queues the acknowledgement only after the clock has
  //    stopped (`directive.rs`, `on_show_stop_inner`, then `apply`). A report
  //    that arrives after the acknowledgement was built after the stop.
  // No retry and no tolerance: the baseline tick is that one, and the clock
  // must not move from it across the window.
  const stopVersion = reply["stateVersion"] as number;
  const transitionIdx = ticks.length;
  assert.ok(
    await server.awaitApplied(stopVersion, STOP_MS),
    `the engine must acknowledge show.stop (stateVersion ${stopVersion}) within ${STOP_MS} ms`,
  );
  const ackedAt = Date.now();
  const tickData = (t: Record<string, unknown> | undefined) => (t?.["data"] ?? {}) as Record<string, unknown>;
  const baseline = await untilTelemetry(
    "a fresh tick built more than the engine-report TTL after the stop's acknowledgement",
    (t) => tickData(t)["engineConnected"] === true && (tickData(t)["ts"] as number) > ackedAt + ENGINE_TELEMETRY_TTL_MS,
    ENGINE_TELEMETRY_TTL_MS + TELEMETRY_MS,
  );
  const baselineIdx = ticks.indexOf(baseline);
  const frozen = (tickData(baseline)["masterClockFrame"] ?? 0) as number;
  await new Promise((r) => setTimeout(r, RISE_MS));
  const later = (tickData(ticks.at(-1))["masterClockFrame"] ?? 0) as number;
  const transition = ticks.slice(transitionIdx).find((t) => tickData(t)["showState"] === "STOPPED");
  console.log(
    `STEP10 ${JSON.stringify({
      stopVersion,
      responseMs: elapsed,
      ackAfterResponseMs: ackedAt - (started + elapsed),
      stopDelayMs: Number(process.env.NBE_DRESS_STOP_DELAY_MS ?? 0),
      stopDelayFired,
      transitionTick: transition
        ? {
            index: ticks.indexOf(transition),
            msFromAck: (tickData(transition)["ts"] as number) - ackedAt,
            masterClockFrame: tickData(transition)["masterClockFrame"],
            engineConnected: tickData(transition)["engineConnected"],
          }
        : null,
      baselineTick: {
        index: baselineIdx,
        msFromAck: (tickData(baseline)["ts"] as number) - ackedAt,
        masterClockFrame: frozen,
      },
      later,
    })}`,
  );
  assert.equal(later, frozen, `a stopped clock must not advance: ${frozen} -> ${later}`);
});

/** The drop count now. Item 15: a zero-filled last tick is waited past; still behind after that, NaN. */
async function droppedNow(): Promise<number> {
  await settledTicks();
  const data = ticks.map((t) => (t["data"] ?? {}) as Record<string, unknown>);
  if (clockBehind(data, data.length - 1)) return Number.NaN;
  return (data.at(-1)?.["droppedFramesTotal"] ?? 0) as number;
}

// --- Record extension (Prompt 09): structure, never performance --------------
//
// The dress package declares no `show.outputs.record.directory` (proven RED:
// the engine refused `record.start` with "no record directory"), so these
// steps stage a record-enabled COPY of the package in a temp dir at runtime:
// same assets, plus `show.outputs.record.directory` pointing at a temp record
// out dir. No schema edit, no fixture edit, no engine seam — the schema
// already allows `outputs.record.directory`, preflight does not gate on it,
// and the take path is discovered by scanning the record dir for `*.mp4`
// (the control-plane ack carries no path).
//
// CI runner is 3 arm64 cores with zero-drop thresholds already failing by
// design there. Every assertion below is STRUCTURE (bytes on disk,
// parseability, alignment) — never a frame budget or callback cadence.

/** ffprobe fallback locations when PATH lookup misses (Intel vs arm64 Homebrew). */
const FFPROBE_FALLBACKS = ["/usr/local/bin/ffprobe", "/opt/homebrew/bin/ffprobe"];
/** Nominal house rate the engine is spawned with (`NBE_HOUSE_RATE: "30"`). */
const HOUSE_RATE = 30;
/** Seconds of show recorded in the clean-stop take. */
const RECORD_SECS = 4;
/** `record.stop` finalize is a real mux finish: generous, not inherited. */
const RECORD_STOP_MS = 30_000;

/** The clean-stop take's artifact, shared from step 11 to step 12. */
let recordFile: string | null = null;
/** Wall clock at `record.start` applied (content begins) and at `marker.add`. */
let recordWallStartMs = 0;
let markerWallOffsetSecs = 0;
/** Record-path pressure across the step-11 span (fork condition #2). */
let recordSpan: Record<string, unknown> | null = null;

/**
 * Resolve ffprobe via PATH lookup first, then the two Homebrew prefixes.
 * Returns null when absent; callers SKIP the 3 record steps with a logged
 * line (documented skip, never false-green — the steps return early without
 * asserting anything).
 */
function resolveFfprobe(): string | null {
  const pathEnv = process.env["PATH"] ?? "";
  for (const dir of pathEnv.split(":")) {
    if (!dir) continue;
    const cand = join(dir, "ffprobe");
    try {
      if (existsSync(cand)) return cand;
    } catch {
      // Ignore bad PATH entries and keep scanning.
    }
  }
  for (const fb of FFPROBE_FALLBACKS) {
    try {
      if (existsSync(fb)) return fb;
    } catch {
      // Ignore and keep scanning.
    }
  }
  // Last resort: a bare `ffprobe` resolvable by exec even if the file probe
  // above missed (unusual PATH layouts). Only accept when it runs.
  try {
    const probe = spawnSync("ffprobe", ["-version"], { encoding: "utf8" });
    if (probe.status === 0) return "ffprobe";
  } catch {
    // Absent — fall through to null.
  }
  return null;
}

/** ffprobe path, or null with a skip message when absent (the ONLY skip). */
function ffprobeOrSkip(): string | null {
  const found = resolveFfprobe();
  if (found !== null) return found;
  console.log(
    `SKIP: ffprobe absent (PATH + ${FFPROBE_FALLBACKS.join(", ")} checked) — record steps need ffprobe 9.0.1`,
  );
  return null;
}

function ffprobeJson(ffprobe: string, file: string, extra: string[]): Record<string, unknown> {
  const run = spawnSync(ffprobe, ["-v", "error", ...extra, "-of", "json", file], {
    encoding: "utf8",
  });
  assert.equal(
    run.status,
    0,
    `ffprobe must parse the recording; stderr: ${run.stderr}`,
  );
  return JSON.parse(run.stdout) as Record<string, unknown>;
}

/**
 * Stage a record-enabled copy of the dress package: same assets, plus
 * `show.outputs.record.directory` (absolute) into a fresh record out dir.
 * Returns the staged package dir and the record out dir.
 */
function stageRecordPackage(
  withCounter = false,
  sharedRecordDir?: string,
): { pkgDir: string; recordDir: string } {
  const tmp = tempDir("nbe-dress-record-");
  const pkgDir = join(tmp, "dress_show");
  mkdirSync(pkgDir, { recursive: true });
  // Step 12b's copy records into step 11's directory, where step 13 looks for
  // its kill take.
  const recordDir = sharedRecordDir ?? join(tmp, "record-out");
  mkdirSync(recordDir, { recursive: true });
  // Copy the whole fixture (136 K: manifest + media + preflight sidecar).
  cpSync(PKG, pkgDir, { recursive: true });
  const manifestPath = join(pkgDir, "manifest.json");
  const manifest = JSON.parse(readFileSync(manifestPath, "utf8")) as Record<
    string,
    unknown
  >;
  const show = manifest["show"] as Record<string, unknown>;
  show["outputs"] = { record: { directory: recordDir } };
  // R20 (SPEC §12.8.1, v0.4.8 row 12): step 12b's copy also carries
  // counter_150, the picture step's clip. Only that copy carries it: the
  // dress fixture's own manifest, and step 11's copy, are unchanged, so no
  // earlier load pays for the counter's ring.
  if (withCounter) {
    (manifest["assets"] as unknown[]).push({
      id: "R20_counter",
      kind: "video",
      source: "media/counter_150.mp4",
      format: "h264",
    });
    (manifest["scenes"] as unknown[]).push({
      id: "SCN_R20",
      elements: [{ id: "main", kind: "clip", z: 1, assetId: "R20_counter" }],
    });
    ((manifest["rundown"] as Record<string, unknown>)["items"] as unknown[]).push({
      id: R20_ITEM,
      kind: "sceneRef",
      sceneRef: "SCN_R20",
      durationFrames: R20_FRAMES,
    });
  }
  writeFileSync(manifestPath, JSON.stringify(manifest));
  return { pkgDir, recordDir };
}

/** The single `*.mp4` in `dir`, or fail listing what was there. */
function soleRecording(dir: string): string {
  const mp4s = readdirSync(dir).filter((f) => f.endsWith(".mp4"));
  assert.equal(mp4s.length, 1, `expected one recording in ${dir}, saw ${JSON.stringify(mp4s)}`);
  const name = mp4s[0];
  assert.ok(name !== undefined);
  return join(dir, name);
}

const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

test("[RI-1] step 11: record the running show, mark it, stop cleanly", async () => {
  await markStepStart("step 11");
  const ffprobe = ffprobeOrSkip();
  if (ffprobe === null) return;
  const { pkgDir, recordDir } = stageRecordPackage();

  const mark = engineLogMark();
  const loadReply = await ok("show.load", { packagePath: pkgDir, mode: "reload" }, LOAD_MS);
  const loadApplied = await server.awaitApplied(
    (loadReply["stateVersion"] ?? 0) as number,
    LOAD_MS,
  );
  assert.ok(loadApplied, "the engine must apply the record-enabled package load (§5.9.5)");
  await awaitLoadComplete(mark, "step 11"); // R29: before show.start
  const startReply = await ok("show.start", { startClock: true });
  assert.ok(
    await server.awaitApplied((startReply["stateVersion"] ?? 0) as number, LOAD_MS),
    "the engine must apply show.start before recording",
  );

  // Real A/V content under the take: A1 carries the fixture's AAC track.
  await ok("preview.set", { itemRef: "A1" });
  const a1TakenAtMs = Date.now();
  await ok("view.take", { transition: "cut", audio: { transition: "follow" } });
  await untilTelemetry(
    "A1 on air before recording",
    (t) => (t["data"] as Record<string, unknown>)?.["viewItem"] === "A1",
  );

  const recReply = await ok("record.start", { outputId: "rehearsal" });
  // Capability gate: a machine without a hardware H.264 encoder (headless CI
  // runners have no GPU) refuses record.start engine-side with
  // E_NO_HARDWARE_ENCODER — but the control plane already acked ok (dispatch
  // does not wait for engine application), so no ack ever arrives and the
  // wait below times out identically for refusal and for a wedged pipeline.
  // Distinguish via the engine's own log (captured in engineLog): a refusal
  // logs the E_NO_HARDWARE_ENCODER token; an absent token with no ack means
  // the pipeline is wedged → fail, never skip.
  const recApplied = await server.awaitApplied(
    (recReply["stateVersion"] ?? 0) as number,
    COMMAND_MS,
  );
  if (!recApplied) {
    const refused = engineLog.some((line) => line.includes("E_NO_HARDWARE_ENCODER"));
    assert.ok(
      refused,
      `record.start produced no engine ack and no encoder refusal in the engine log — pipeline wedged, not a missing encoder (last log lines: ${JSON.stringify(engineLog.slice(-3))})`,
    );
    console.log("SKIP record steps: engine refused record.start (no hardware H.264 encoder on this machine)");
    return;
  }
  recordWallStartMs = Date.now();

  // ZERO-COPY Phase 3b step 7: the take NAMES ITS FRAME PATH on the wire.
  // `record.start` selects the path and publishes it, so the first tick after
  // the engine applies the start must carry it. Not a threshold — which path a
  // given machine gets is a property of that machine — but the field must stop
  // reading `"none"`, because `"none"` after a start means the selection never
  // reached telemetry and the soak's capture would record nothing every week.
  const pathTick = await untilTelemetry(
    "the take names its frame path",
    (t) => {
      const p = (t["data"] as Record<string, unknown>)?.["recordTapPath"];
      return typeof p === "string" && p !== "none";
    },
  );
  const takePath = (pathTick["data"] as Record<string, unknown>)["recordTapPath"] as string;
  const takeReason = (pathTick["data"] as Record<string, unknown>)["recordTapReason"] as string;
  assert.ok(
    takePath === "zeroCopy" || takePath === "cpuReadback",
    `recordTapPath must be one of the published table's paths, got ${JSON.stringify(takePath)}`,
  );
  assert.ok(
    typeof takeReason === "string" && takeReason !== "none",
    `a path without a reason cannot be told from a default, got ${JSON.stringify(takeReason)}`,
  );
  console.log(`RECORD PATH: ${takePath} (${takeReason})`);

  // Record-path pressure snapshot (fork condition #2): the wire-visible
  // counters at span start. record_tap_ms / skipped_record_frames live in
  // EngineState only — NOT on the §10.1 tick — so operators cannot see
  // record-path pressure today (recorded finding, v0.5 candidate); the tick
  // carries drops + underruns, which is what lands in timings.json.
  const spanStart = {
    droppedFramesTotal: await droppedNow(),
    audioUnderrunsTotal:
      ((ticks.at(-1)?.["data"] as Record<string, unknown>)?.["audioUnderrunsTotal"] ?? 0) as number,
  };

  // A1's clip is 5 s long, and the waits above sit on a 1 Hz tick: on a slow
  // runner they have used 3 s of it. The mix below blends a playing clip, so
  // it starts while A1 still has a second left, however long they took.
  const a1LeavesAtMs = a1TakenAtMs + 4000;
  await sleep(Math.max(0, Math.min((RECORD_SECS * 1000) / 2, a1LeavesAtMs - Date.now())));
  await ok("marker.add", { name: "midtake", timecode: "00:00:02:00" });
  markerWallOffsetSecs = (Date.now() - recordWallStartMs) / 1000;

  // Step-2 record-through-mix probe (transitions audit): mid-recording, drive
  // a real 15-frame mix between two real dress scenes (A1→A2, both video —
  // clip and loop) so the span covers a blend under record load. The mix and
  // the cut back below both sit inside the spanStart→spanEnd window, so the
  // whole-span no-drop assert below covers them; the mix-local delta assert
  // beside recordSpan names the blend itself.
  //
  // record_tap_ms / skipped_record_frames re-verified Step 2 against
  // `telemetry.rs`'s `build_tick_for_dir`: still EngineState-only, still
  // absent from the §10.1 tick — the reachability gap stands (v0.5
  // candidate), so only the wire counters (drops + underruns) land in
  // timings.json. No wire fields added.
  const mixDropsBefore = await droppedNow();
  const mixUnderrunsBefore =
    ((ticks.at(-1)?.["data"] as Record<string, unknown>)?.["audioUnderrunsTotal"] ?? 0) as number;
  await ok("preview.set", { itemRef: "A2" });
  await ok("view.take", { transition: "mix", durationFrames: 15 });
  const mixTakeTick = await untilTelemetry(
    "A2 on air after the record-through-mix",
    (t) => (t["data"] as Record<string, unknown>)?.["viewItem"] === "A2",
  );
  // Poll, don't sleep: the 15-frame blend (0.5 s) plus one telemetry tick
  // must elapse so the whole transition is inside the measured span. A fixed
  // sleep assumes render speed; the clock does not.
  const mixStartFrame =
    ((mixTakeTick["data"] as Record<string, unknown>)?.["masterClockFrame"] ?? 0) as number;
  await untilTelemetry(
    "blend complete plus one tick",
    (t) =>
      (((t["data"] as Record<string, unknown>)?.["masterClockFrame"] ?? 0) as number) >=
      mixStartFrame + 15 + 30,
    15000,
  );
  const mixDropsAfter = await droppedNow();
  const mixUnderrunsAfter =
    ((ticks.at(-1)?.["data"] as Record<string, unknown>)?.["audioUnderrunsTotal"] ?? 0) as number;
  // Back to A1 on a cut: step 13's kill-take assumes A1 is the on-air item
  // (an exhausted clip holds its viewItem), and this step must not move it.
  // A1 may have played out before the mix all the same (a runner stalled past
  // the second left above): a played item is reset before it is previewed, as
  // the board does (`SceneTile`), and the log says the blend was from its
  // held last frame.
  const a1Last = pushes.filter((p) => p["kind"] === "itemStatus" && p["itemRef"] === "A1").at(-1);
  if (a1Last?.["to"] === "DONE") {
    console.log(`A1 played out ${Date.now() - a1TakenAtMs} ms after its take: reset before it goes back on air`);
    await ok("item.reset", { itemId: "A1" });
  }
  await ok("preview.set", { itemRef: "A1" });
  await ok("view.take", { transition: "cut" });
  await untilTelemetry(
    "A1 back on air before record.stop",
    (t) => (t["data"] as Record<string, unknown>)?.["viewItem"] === "A1",
  );

  await sleep(RECORD_SECS * 1000 - (RECORD_SECS * 1000) / 2);

  const stopSentMs = Date.now();
  const stopReply = await ok("record.stop", {});
  // The file + sidecar are complete BEFORE the engine's applied ack lands
  // (`stop_and_finish` waits for the thread's terminal report) — so this
  // wait, not the control-plane ack, is what the assertions below stand on.
  assert.ok(
    await server.awaitApplied((stopReply["stateVersion"] ?? 0) as number, RECORD_STOP_MS),
    "the engine must finalize the take before record.stop applies",
  );

  const file = soleRecording(recordDir);
  recordFile = file;
  // Span end: no View drop may occur while recording on the normative
  // machine (CI-gated: the 3-core runner drops by design, so this asserts
  // only where frame budgets mean something).
  const spanEnd = {
    droppedFramesTotal: await droppedNow(),
    audioUnderrunsTotal:
      ((ticks.at(-1)?.["data"] as Record<string, unknown>)?.["audioUnderrunsTotal"] ?? 0) as number,
  };
  recordSpan = { ...spanStart, endDroppedFramesTotal: spanEnd.droppedFramesTotal, endAudioUnderrunsTotal: spanEnd.audioUnderrunsTotal, mixDroppedBefore: mixDropsBefore, mixDroppedAfter: mixDropsAfter, mixUnderrunsBefore, mixUnderrunsAfter };
  // The same mechanism as the gate (Findings R12, R13). On a runner this used
  // to skip without a word, and now the skip is logged.
  normativeOnly("no View drops while recording, and through the record-through-mix", () => {
    assert.equal(
      spanEnd.droppedFramesTotal,
      spanStart.droppedFramesTotal,
      `no View drops while recording on the normative machine: ${spanStart.droppedFramesTotal} -> ${spanEnd.droppedFramesTotal}`,
    );
    assert.equal(
      mixDropsAfter,
      mixDropsBefore,
      `no View drops through the record-through-mix on the normative machine: ${mixDropsBefore} -> ${mixDropsAfter}`,
    );
  });
  const size = statSync(file).size;
  // MEASURED 2026-09-15 on the Intel local machine: 39-41 KB for the 4 s
  // take. Video is sparse by design there (the feed.rs ladder sheds record
  // frames whenever render meets-or-exceeds budget while View never waits —
  // ~34 of 120 frames landed), so the bytes are mostly AAC + boxes. The
  // floor sits 2.4x below measured and infinitely above an empty file
  // (which the engine refuses to materialize at all: E_RECORD_INPUT): it
  // proves substance, not a bitrate.
  assert.ok(size > 16 * 1024, `a ${RECORD_SECS} s take must be non-trivially sized, saw ${size} bytes`);

  const bytes = readFileSync(file);
  assert.ok(bytes.includes("ftyp"), "the recording must open with ftyp (init safe)");
  // Structural only: the moov here is written upfront, so its presence is not
  // finalization proof — the finalize proof is the ffprobe parse with a
  // positive duration below, and the wall-take match on the normative machine
  // (R53(a)). Kept as a structural box check, nothing more.
  assert.ok(bytes.includes("moov"), "moov box present (structural; upfront moov, not finalize proof)");

  const probed = ffprobeJson(ffprobe, file, ["-show_streams", "-show_format"]);
  const streams = probed["streams"] as Array<Record<string, unknown>>;
  assertTakeTracks(streams, null);
  const video = streams.find((s) => s["codec_type"] === "video");
  const audio = streams.find((s) => s["codec_type"] === "audio");
  assert.equal(video?.["codec_name"], "h264");
  assert.equal(audio?.["codec_name"], "aac", "audio must be AAC frames, never PCM-in-MP4");

  // Duration bound is honestly ~107ms = 1 video frame + 3 AAC frames + 10ms
  // container rounding, audio-driven (64ms of the ~107ms is the 3x1024-sample
  // AAC packets), video exempted (sparse by design — see the size comment
  // above; video duration is asserted as presence-only below). The AAC side
  // is named, not guessed: the writer trims 2 priming packets at mux
  // time leaving a 64-sample / 1.33 ms residual, and the audio track holds
  // whole 1024-sample packets against exact video. Expected is measured
  // wall (stop signal sent minus start applied), NOT the commanded sleep:
  // sleep overshoot moves content and wall together, while mux finalize
  // happens after the stop signal and is in neither — so the bound holds
  // under scheduling slop instead of flaking on it.
  //
  // R53(a) (docs/soak-protocol.md): the bound is a reference-machine claim.
  // R53's row named its consequence in advance, "a further breach of the
  // 107 ms bound moves it to the normative lane (R39): the structure on a
  // runner, the bound on the normative machine", and #356's dress run
  // 49753569737 (attempt 1, thumbnails on) read the file 108 ms over its take,
  // 1 ms past the bound; the operator's ruling applied it. On every machine
  // the file must parse with a positive duration (the finalize proof's
  // structural half), and the reading is printed, so a runner's headroom is on
  // record; the bound itself is asserted on the normative machine only.
  const expectedSecs = (stopSentMs - recordWallStartMs) / 1000;
  const dur = parseFloat((probed["format"] as Record<string, unknown>)["duration"] as string);
  assert.ok(Number.isFinite(dur) && dur > 0, `the take's duration must parse and be positive, saw ${dur}`);
  const wallTake = wallTakeReading(dur, expectedSecs, HOUSE_RATE);
  console.log(wallTake.line);
  normativeOnly("step 11's file within ~107 ms of its wall take (R53(a))", () => assert.ok(wallTake.within, wallTake.message));
  // Video is sparse by design (see the size comment above), so its only
  // honest claim is presence: the h264 path wrote real frames.
  const fileVideo = streams.find((s) => s["codec_type"] === "video");
  assert.ok(
    fileVideo !== undefined && parseFloat(fileVideo["duration"] as string) > 0,
    "the take must contain video content (sparse is by design, absent is not)",
  );
  // The take's two tracks cover the same span of the show. The record path
  // stamps video frames with their master frame (a skipped frame is held) and
  // cuts the audio to the video's span on the master clock
  // (crates/nbe-engine/src/record/align.rs), so the audio is the video's
  // length plus the AAC encoder's rounding to whole 1024-sample packets after
  // its 2-packet priming trim: 64 to 1,087 samples, 1.3 to 22.7 ms longer.
  // Before, the two differed by up to ~120 ms either way (a driver running
  // behind at the tap's attach or detach; skipped frames shortening the video).
  const videoSecs = parseFloat(fileVideo?.["duration"] as string);
  const audioSecs = parseFloat(audio?.["duration"] as string);
  const avSlack = 0.002;
  assert.ok(
    audioSecs - videoSecs >= -avSlack && audioSecs - videoSecs <= 1024 / 48000 + avSlack,
    `the take's audio (${audioSecs}s) and video (${videoSecs}s) must cover the same span: audio may exceed video by its last AAC packet's rounding only (0 to ${(1024 / 48000 + avSlack).toFixed(4)}s)`,
  );

  // Marker chapter/sidecar: fMP4 carries chapters poorly, so chapters ride
  // the always-sidecar `<stem>.markers.json` beside the recording for every
  // container (crates/nbe-engine/src/record/markers.rs: honest container
  // story; in-container chapters deferred). The sidecar IS the chapter
  // record the suite asserts — nothing here claims the MP4 carries chapters.
  const sidecar = file.replace(/\.mp4$/, ".markers.json");
  assert.ok(existsSync(sidecar), `marker sidecar must sit beside the recording: ${sidecar}`);
  const markers = (
    JSON.parse(readFileSync(sidecar, "utf8")) as Record<string, unknown>
  )["markers"] as Array<Record<string, unknown>>;
  assert.ok(
    markers.some((m) => m["name"] === "midtake"),
    `sidecar must carry the mid-take chapter, saw ${JSON.stringify(markers)}`,
  );
});

test("[RI-1] step 12: the take lands at file zero in sync within 20 ms", async () => {
  await markStepStart("step 12");
  const ffprobe = ffprobeOrSkip();
  if (ffprobe === null) return;
  if (recordFile === null) {
    console.log("SKIP sync step: step 11 skipped (no recording — capability gate)");
    return;
  }
  const file = recordFile as string;

  // AC-13 bound, borrowed — with the nuance on the record. AC-13 is the
  // SOUNDBOARD-trigger latency bound (a live-path number), the closest
  // normative latency figure to hand; it is NOT a file-sync spec, and no
  // normative file A/V-sync bound exists. This assertion borrows AC-13's
  // 20 ms for the one file-observable sync claim that survives the feed.rs
  // shed ladder: the KNOWN EVENT is the take itself (A1 on air when the
  // take opened), its EXPECTED FILE TIMECODE is zero, and both tracks must
  // start there. Track DURATION equality is deliberately NOT asserted —
  // video is sparse by design while audio runs whole, so durations disagree
  // on a healthy file; samples are timestamped, and start alignment is what
  // "in sync" means for the artifact. Structure, never performance.
  const probed = ffprobeJson(ffprobe, file, ["-show_streams"]);
  const streams = probed["streams"] as Array<Record<string, unknown>>;
  const video = streams.find((s) => s["codec_type"] === "video");
  const audio = streams.find((s) => s["codec_type"] === "audio");
  assert.ok(video !== undefined && audio !== undefined, "the take must carry video + audio streams");
  const vStart = parseFloat(video["start_time"] as string);
  const aStart = parseFloat(audio["start_time"] as string);
  assert.ok(
    vStart <= 0.02,
    `video must start at file zero within 20 ms, started at ${vStart}s`,
  );
  assert.ok(
    aStart <= 0.02,
    `audio must start at file zero within 20 ms, started at ${aStart}s (priming trim leaves 1.33 ms)`,
  );
  assert.ok(
    Math.abs(vStart - aStart) <= 0.02,
    `tracks must start together within 20 ms (v ${vStart}s vs a ${aStart}s)`,
  );

  // The known event (the mid-take marker, sent at a measured wall offset)
  // lands inside the take: 0 <= marker offset <= file duration.
  const full = ffprobeJson(ffprobe, file, ["-show_format"]);
  const dur = parseFloat((full["format"] as Record<string, unknown>)["duration"] as string);
  assert.ok(
    markerWallOffsetSecs >= 0 && markerWallOffsetSecs <= dur,
    `marker at wall offset ${markerWallOffsetSecs.toFixed(2)}s must land inside the ${dur}s take`,
  );
});

// --- R20 (SPEC §12.8.1, v0.4.8 row 12): the picture, read back ------------------
//
// R20's class was that no test looked at the picture: belief, clocks, acks and
// counts were asserted, and a drawn layer never was. A clip drew its first 30
// frames and then nothing, and this rehearsal stayed green because A1 reaches
// DONE on the clock and is one repeated picture anyway. This step takes
// counter_150 (150 frames, each a flat colour keyed by its index) on air. Where
// the machine records, it reads the recording back: every recorded frame of
// the clip must show the source frame its timestamp implies, past the clip's
// head (30), through the window's refills (past 90), and never black before
// the clip's end. Recordings are sparse by design (step 11's size note), and
// their video runs on the received-video timeline (step 13's note), not the
// master clock, so a recorded frame's timestamp does not name its source
// frame: the check reads the frames in order instead. The read-ahead's misses are
// gated at zero on the normative machine. Where record.start is refused (CI),
// the take still plays, and its misses are recorded, not gated, until they
// have an envelope (the design record).
/** Step 12b's recording of the counter clip, read back by step 12c. */
let r20PictureFile: string | null = null;

test("[R20] step 12b: the counter clip plays on air, and its read-ahead misses nothing", async () => {
  await markStepStart("step 12b");
  const missesNow = (): number =>
    ((ticks.at(-1)?.["data"] as Record<string, unknown>)?.["readAheadMissesTotal"] ?? 0) as number;
  const ffprobe = resolveFfprobe();
  const ffmpeg = ffprobe === null ? null : ffprobe.replace(/ffprobe$/, "ffmpeg");
  // Its own record-enabled copy, carrying the counter, loaded after a stop:
  // step 11's load stays as it was (the show is RUNNING from step 11, and a
  // package loads only while the View is not live).
  const { pkgDir, recordDir } = stageRecordPackage(
    true,
    recordFile === null ? undefined : dirname(recordFile),
  );
  const stopReply = await ok("show.stop", { quiesceOutputs: true });
  await server.awaitApplied((stopReply["stateVersion"] ?? 0) as number, COMMAND_MS);
  const mark = engineLogMark();
  const loadReply = await ok("show.load", { packagePath: pkgDir, mode: "reload" }, LOAD_MS);
  assert.ok(
    await server.awaitApplied((loadReply["stateVersion"] ?? 0) as number, LOAD_MS),
    "the engine must apply the counter package's load",
  );
  await awaitLoadComplete(mark, "the counter package"); // R29: before show.start
  const startReply = await ok("show.start", { startClock: true });
  assert.ok(
    await server.awaitApplied((startReply["stateVersion"] ?? 0) as number, LOAD_MS),
    "the engine must apply show.start before the picture take",
  );
  await ok("preview.set", { itemRef: R20_ITEM });
  let pictureFile: string | null = null;
  let recordWall = 0;
  let canRecord = false;
  if (ffmpeg !== null) {
    // The capability gate step 11 uses: a refusal is the engine's own token in
    // its log; no ack and no refusal is a wedged pipeline, and fails.
    const rec = await ok("record.start", { outputId: "r20picture" });
    canRecord = await server.awaitApplied((rec["stateVersion"] ?? 0) as number, COMMAND_MS);
    if (!canRecord) {
      assert.ok(
        engineLog.some((line) => line.includes("E_NO_HARDWARE_ENCODER")),
        `record.start produced no engine ack and no encoder refusal (last log lines: ${JSON.stringify(engineLog.slice(-3))})`,
      );
    }
    recordWall = Date.now();
  }
  const missesBefore = missesNow();
  await ok("view.take", { transition: "cut", audio: { transition: "follow" } });
  await untilTelemetry(
    "the counter clip on air",
    (t) => (t["data"] as Record<string, unknown>)?.["viewItem"] === R20_ITEM,
  );
  // The whole clip, plus a second past its end.
  await sleep(((R20_FRAMES / HOUSE_RATE) + 1) * 1000);
  await untilTelemetry("a tick after the clip's end", () => true);
  const misses = missesNow() - missesBefore;
  if (canRecord) {
    const stop = await ok("record.stop", {}, RECORD_STOP_MS);
    await server.awaitApplied((stop["stateVersion"] ?? 0) as number, RECORD_STOP_MS);
    const name = readdirSync(recordDir).find((f) => f.includes("r20picture") && f.endsWith(".mp4"));
    assert.ok(name !== undefined, `the picture take must leave a recording in ${recordDir}`);
    pictureFile = join(recordDir, name);
  }
  console.log(
    `R20 READ-AHEAD: ${misses} miss(es) over the ${R20_FRAMES}-frame clip (${canRecord ? "recorded" : "not recorded: no recording on this machine"})`,
  );
  normativeOnly("the read-ahead misses nothing on the normative machine", () => {
    assert.equal(misses, 0, `R20: the read-ahead missed ${misses} frame(s) of the counter clip`);
  });
  r20PictureFile = pictureFile;
  if (pictureFile !== null) {
    console.log(`R20 picture take: ${pictureFile} (recorded ${((Date.now() - recordWall) / 1000).toFixed(1)} s)`);
  }
});

test("[R20] step 12c: a clip plays past its first second, read back from the picture", async () => {
  await markStepStart("step 12c");
  const ffprobe = resolveFfprobe();
  const ffmpeg = ffprobe === null ? null : ffprobe.replace(/ffprobe$/, "ffmpeg");
  const pictureFile = r20PictureFile;
  if (pictureFile === null || ffprobe === null || ffmpeg === null) {
    console.log("SKIP R20 picture: no recording on this machine (record.start refused, or no ffmpeg)");
    return;
  }

  // Each recorded frame's centre pixel and timestamp, in presentation order.
  const px = spawnSync(
    ffmpeg,
    ["-v", "error", "-i", pictureFile, "-map", "0:v", "-fps_mode", "passthrough",
     "-vf", "crop=8:8:(iw-8)/2:(ih-8)/2,scale=1:1:flags=area", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"],
    { maxBuffer: 64 * 1024 * 1024 },
  );
  assert.equal(px.status, 0, `ffmpeg must decode the picture take: ${px.stderr?.toString()}`);
  const pts = (
    ffprobeJson(ffprobe, pictureFile, ["-select_streams", "v", "-show_entries", "frame=pts_time"])[
      "frames"
    ] as Array<Record<string, unknown>>
  ).map((f) => parseFloat(f["pts_time"] as string));
  const bytes = px.stdout as Buffer;
  assert.equal(bytes.length, pts.length * 3, "one centre pixel per recorded frame");
  const frames = pts.map((t, i) => ({
    t,
    k: r20Classify([bytes[3 * i] as number, bytes[3 * i + 1] as number, bytes[3 * i + 2] as number]),
  }));
  const counter = frames.filter((f): f is { t: number; k: number } => typeof f.k === "number");
  assert.ok(counter.length >= 10, `R20: the recording must hold the counter clip, saw ${counter.length} of its frames`);
  const shown = counter.map((f) => f.k);
  // Diagnostic: the whole classified sequence, and how far each recorded
  // frame sits from a straight index-against-timestamp line. Logged, never
  // asserted: the timestamps are the received-video timeline's.
  const offsets = counter.map((f) => f.k - f.t * HOUSE_RATE).sort((a, b) => a - b);
  const offset = offsets[Math.floor(offsets.length / 2)] as number;
  const drift = Math.max(...counter.map((f) => Math.abs(f.k - (f.t * HOUSE_RATE + offset))));
  console.log(
    `R20 PICTURE: ${counter.length} recorded frames of the counter, indices ${Math.min(...shown)}–${Math.max(...shown)}; timestamp drift ${drift.toFixed(1)} frames (received-video timeline, logged only)`,
  );
  console.log(`R20 PICTURE SEQUENCE: ${frames.map((f) => `${f.t.toFixed(2)}:${f.k}`).join(" ")}`);
  const backwards = counter.filter((f, i) => i > 0 && f.k < (counter[i - 1] as { k: number }).k);
  assert.equal(
    backwards.length,
    0,
    `R20: the counter's recorded frames must run in order; ${backwards.length} went backwards, first at ${JSON.stringify(backwards[0])}`,
  );
  assert.ok(shown.some((k) => k >= 45 && k < 90), "R20: the picture must pass the clip's head (frames 45–89 recorded)");
  assert.ok(shown.some((k) => k >= 120), "R20: the picture must pass the primed window (a frame at 120 or later recorded)");
  const firstT = (counter[0] as { t: number }).t;
  const lastT = (counter.at(-1) as { t: number }).t;
  const blackOnAir = frames.filter((f) => f.k === "black" && f.t > firstT && f.t < lastT);
  assert.equal(
    blackOnAir.length,
    0,
    `R20: no black frame between the counter's first and last recorded frames; saw ${blackOnAir.length} at ${JSON.stringify(blackOnAir.slice(0, 5).map((f) => f.t))}`,
  );
});

test("[item 10] gate 2: the drops from the gate to the end of step 12c, per step, inside their ceilings", async () => {
  // The last tick of 12c reaches the telemetry, then the second reading: the
  // same engine process as the gate (step 13 kills it), its counter running on.
  await new Promise((r) => setTimeout(r, TICK_MS));
  await settledTicks();
  const reading = secondReading(ticks, gateTicks);
  const ends = [...stepStarts.slice(1).map((s) => s.before), reading.atEnd.drops];
  if (Number.isFinite(reading.atEnd.drops)) await dropLinesArrived(reading.atEnd.drops);
  const lines = dropLines(0);
  const steps: StepDrops[] = stepStarts.map((s, i) => ({
    step: s.step,
    before: s.before,
    after: ends[i] ?? Number.NaN,
    account: accountDrops(lines, s.before, ends[i] ?? Number.NaN, HOUSE_RATE),
  }));
  const perStep = steps.map((s) => ({
    step: s.step,
    drops: s.after - s.before,
    tied: s.account.tied.length,
    untied: s.account.untied.length,
    unexplained: s.account.unexplained.length,
  }));
  console.log(
    `DRESS-COUNTS-2 ${JSON.stringify({
      machine: whichMachine().kind,
      run: process.env["GITHUB_RUN_ID"] ?? null,
      sha: process.env["DRESS_HEAD_SHA"] ?? process.env["GITHUB_SHA"] ?? null,
      span: reading.span,
      atGate: reading.atGate,
      atEnd: reading.atEnd,
      steps: perStep,
      showTiedBeforeSpan: tiedDrops,
      ceilings: SECOND_READING_CEILINGS,
      spanCeiling: SECOND_READING_SPAN_CEILING,
      provisional: true,
    })}`,
  );
  // The engine's own drops per step (not tied to a late wake): stage (b)'s read.
  console.log(`DRESS-ENGINE-DROPS ${JSON.stringify(Object.fromEntries(perStep.map((s) => [s.step, s.untied + s.unexplained])))}`);
  assert.ok(Number.isFinite(reading.span.drops), `the second reading must be measured, saw ${JSON.stringify(reading)}`);
  if (whichMachine().kind === "ci") {
    assert.deepEqual(judgeSecondReading(steps, tiedDrops, TIED_DROPS_CAP), [], `the second reading: ${JSON.stringify(perStep)}`);
  }
  normativeOnly("zero drops from the gate to the end of step 12c", () => {
    assert.equal(reading.span.drops, 0, "zero drops from the gate to the end of step 12c");
  });
});

test("[RI-1] step 13 (AC-6): kill -9 mid-record leaves prior fragments playable", async () => {
  const ffprobe = ffprobeOrSkip();
  if (ffprobe === null) return;
  if (recordFile === null) {
    console.log("SKIP kill step: step 11 skipped (no recording — capability gate)");
    return;
  }
  // ~~The show is still RUNNING from step 11 (no show.stop since): open a
  // second take under a distinct episode name so its file is unambiguous.
  // No re-take first: A1 is still the on-air item (an exhausted clip holds
  // its last viewItem rather than clearing it),~~ (§2c, R20: since step 12b
  // the show is RUNNING from 12b's reload, and the counter clip is the on-air
  // item, ended and holding its viewItem.) Open a second take under a
  // distinct episode name so its file is unambiguous. This step asserts
  // parseability only, so any rendered picture — even a cleared one — plus
  // the live master mix is the content it needs.
  const recReply = await ok("record.start", { outputId: "killtake" });
  assert.ok(
    await server.awaitApplied((recReply["stateVersion"] ?? 0) as number, COMMAND_MS),
    "the engine must apply the kill-take record.start",
  );
  // Fragments complete on the RECEIVED-video timeline (1 s of handed-off
  // video per moof), and the feed.rs ladder sheds most frames on slow
  // render hardware — so 2.5 s of wall holds zero complete fragments here
  // (measured: init-only 1122-byte file, ftyp+moov, no moof). Six seconds
  // of wall buys ~1.7 received-video seconds on the local Intel machine:
  // one flushed moof plus a partial. The wait is wall, the proof is bytes.
  await sleep(6000);
  engine.kill("SIGKILL");
  await new Promise<void>((r) => {
    if (engine.exitCode !== null || engine.signalCode !== null) return r();
    const timer = setTimeout(r, 5000);
    engine.once("exit", () => {
      clearTimeout(timer);
      r();
    });
  });

  // Parseability plus a flushed-fragment floor — deliberately no other timing
  // assertions here. The file shape differs by runner speed (fragment
  // completion is wall-driven), so the content proof is gated on what this
  // runner actually flushed. Both paths require hasMoof (≥1 flushed prior
  // fragment): streams-parse alone passes an init-only file (ftyp+moov, no
  // moof), so moof presence is the playability floor on CI too, not just on
  // the normative machine. The fixed-byte size floor below is likewise gated
  // on hasMoof — with no moof the file is bare init by wall timing, and that
  // wall-driven flake must log-skip, never red CI. The branch is on `CI` and
  // is logged either way.
  const recordDir = dirname(recordFile as string);
  const mp4s = readdirSync(recordDir).filter((f) => f.endsWith(".mp4"));
  const killed = mp4s.find((f) => f.includes("killtake"));
  assert.ok(killed !== undefined, `the kill take must leave a file, saw ${JSON.stringify(mp4s)}`);
  const file = join(recordDir, killed);
  const bytes = readFileSync(file);
  assert.ok(bytes.includes("ftyp"), "even the partial file must open with ftyp");
  // Structural only: the upfront moov ships with init, so its presence is not
  // finalization proof — the finalize proof is ffprobe-parse + moof below.
  assert.ok(bytes.includes("moov"), "even the partial file must carry the upfront moov (structural; not finalize proof)");
  const hasMoof = bytes.includes("moof");
  const isCI = (process.env["CI"] ?? "") !== "";
  if (!isCI) {
    assert.ok(hasMoof, "normative: 6 s of wall must flush ≥1 prior fragment (moof)");
  } else {
    console.log(`CI timing note: partial file ${hasMoof ? "has" : "has no"} flushed moof; requiring moof as the playability floor`);
    assert.ok(hasMoof, "CI: partial file must still carry ≥1 flushed prior fragment (moof) — streams-parse alone passes an init-only file");
  }
  if (hasMoof) {
    assert.ok(bytes.length > 1122, `the partial take must exceed bare init, saw ${bytes.length} bytes`);
  } else {
    console.log(`SKIP size floor: no moof flushed (wall-driven), saw ${bytes.length} bytes — size assert skipped, not failed`);
  }
  const probed = ffprobeJson(ffprobe, file, ["-show_streams", "-show_format"]);
  const streams = probed["streams"] as Array<Record<string, unknown>>;
  assert.ok(streams.some((s) => s["codec_name"] === "h264"), "prior video fragments must still parse");
  assert.ok(streams.some((s) => s["codec_name"] === "aac"), "prior audio fragments must still parse");
  if (hasMoof) {
    const dur = parseFloat((probed["format"] as Record<string, unknown>)["duration"] as string);
    assert.ok(dur > 0, `the partial file must play (duration ${dur}s)`);
  }
});

test("[item 4] the production journal: every write landed, the file on disk is the show's state, and a restart reads it back", async () => {
  // Past the debounce, with every queued write settled.
  await sleep(300);
  await persistence.settled();
  assert.equal(journalFailures, 0, "no journal write failed during the show");
  assert.ok(persistence.writeOk(), "the last journal write succeeded");

  const onDisk = readJournal(journalPath);
  assert.ok(onDisk !== null && "journal" in onDisk, "the journal on disk verifies (schema 2, checksum)");
  assert.equal(onDisk.stateVersion, state.stateVersion, "every accepted command reached the journal");
  assert.deepEqual(onDisk.manifestIdentity, state.manifestIdentity(), "the journal names the loaded package");
  // Every journaled field, as the control plane holds it now: a change made
  // without marking the journal dirty shows here as a stale field.
  const written: Record<string, unknown> = { ...onDisk.journal };
  delete written["automationBacklog"];
  const now = JSON.parse(JSON.stringify(journalOf(state))) as Record<string, unknown>;
  const stale = Object.keys(now).filter((k) => JSON.stringify(now[k]) !== JSON.stringify(written[k]));
  assert.deepEqual(
    stale,
    [],
    `journal fields stale against the state: ${stale.map((k) => `${k}: disk ${JSON.stringify(written[k])} vs state ${JSON.stringify(now[k])}`).join("; ")}`,
  );

  // A restarted control plane reads it back: the version and the identity,
  // never RUNNING (Rule 10); the journal is what adoption compares.
  const fresh = new ControlPlaneState();
  const again = new StatePersistence(fresh, journalPath);
  assert.equal(again.restore(), true, "a restart finds the package identity");
  assert.equal(again.restoredFrom, "current");
  assert.equal(fresh.stateVersion, state.stateVersion);
  assert.equal(fresh.showState, "UNLOADED");
  assert.equal(again.restoredJournal()?.journal["showState"], state.showState);

  // What the on-air responses waited for the journal. A response held by the
  // journal for seconds is an operator's button that does not answer.
  const ms = journalWaits.map((w) => w.ms).sort((a, b) => a - b);
  assert.ok(ms.length > 0, "the show's on-air commands waited for the journal");
  const at = (q: number): number => ms[Math.min(ms.length - 1, Math.floor(q * ms.length))]!;
  const worst = journalWaits.reduce((a, b) => (b.ms > a.ms ? b : a));
  console.log(
    `journal: ${ms.length} on-air writes waited on; p50 ${at(0.5).toFixed(1)} ms, p95 ${at(0.95).toFixed(1)} ms, max ${worst.ms.toFixed(1)} ms (${worst.command})`,
  );
  // Diagnostic: each write's start (UTC) and length, to set beside the drop
  // lines' times.
  console.log(`journal writes: ${journalWaits.map((w) => `${w.atUtc}+${w.ms.toFixed(0)}ms ${w.command}`).join(", ")}`);
  console.log(`journal flushes (every write, debounced included): ${journalFlushes.length}: ${journalFlushes.map((w) => `${w.atUtc}+${w.ms.toFixed(0)}ms`).join(", ")}`);
  assert.ok(worst.ms < 2000, `an on-air response waited ${worst.ms.toFixed(0)} ms for the journal (${worst.command})`);
});
