//! The operator-signal lane's evaluator (SPEC §10.1.2, v0.4.8 row 8; R17 spine
//! part A), row by row of the mapping table, each with its negative. The
//! evaluator is driven directly: a state, an engine report the test sets, and
//! the lane's audit rows collected as they are written.

import { test } from "node:test";
import assert from "node:assert/strict";

import { ALERT, AlertLane, OperatorSignals, type Alert, type BeliefCorrection } from "./alerts.js";
import { ControlPlaneState } from "./state.js";
import type { EngineReport } from "./telemetry.js";

const WINDOW = 40;
const TTL = 2000;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/**
 * `apply` lands each belief correction on the state, as the server does
 * (SPEC §10.1.4). Off by default, so the lane's own tests (row 8) see the lane
 * alone, as before part B; the belief tests (row 11) turn it on.
 */
function rig(opts: { apply?: boolean } = {}) {
  const state = new ControlPlaneState();
  const corrections: BeliefCorrection[] = [];
  const rows: Array<{ edge: string; id: string; event: string | null; cause: string | null }> = [];
  let report: EngineReport | null = null;
  let sinkOk = true;
  // A clock the test can move: "stale" means time passed with no new report.
  let offset = 0;
  // Held still across the registration below, so its anchor is a known
  // instant a report can be placed exactly on.
  let frozen: number | null = null;
  const now = () => (frozen ?? Date.now()) + offset;
  const lane = new AlertLane(state, (edge, a, cause) => rows.push({ edge, id: a.id, event: a.auditEvent, cause }), now);
  const signals = new OperatorSignals({
    state,
    lane,
    now,
    windowMs: WINDOW,
    ttlMs: TTL,
    engineReport: () => report,
    auditSinkOk: () => sinkOk,
    correct: (c) => {
      corrections.push(c);
      if (opts.apply) state.streamState = c.to;
    },
  });
  frozen = Date.now();
  signals.onRegistered();
  const registeredAt = now();
  frozen = null;
  return {
    state,
    rows,
    signals,
    corrections,
    ids: () => state.alerts.map((a: Alert) => a.id),
    /** A fresh engine report, received now. */
    report: (streamTransportState: string) => {
      report = { frame: { streamTransportState } as EngineReport["frame"], receivedAt: now() };
    },
    /** A report received at the registration's own instant: not after its
     * anchor. Placed exactly, not by hoping the wall clock has not moved. */
    reportAtRegistration: (streamTransportState: string) => {
      report = { frame: { streamTransportState } as EngineReport["frame"], receivedAt: registeredAt };
    },
    /** A fresh engine report carrying `fields`, received now. */
    reportWith: (fields: Partial<EngineReport["frame"]>) => {
      report = { frame: { streamTransportState: "none", ...fields } as EngineReport["frame"], receivedAt: now() };
    },
    /** Time passes beyond the TTL with no new report: the last one goes stale. */
    stale: () => {
      offset += TTL + 1;
    },
    breakSink: (broken: boolean) => {
      sinkOk = !broken;
    },
  };
}

/** Let the clock move past the anchor, then evaluate. */
async function after(r: ReturnType<typeof rig>, transport: string): Promise<void> {
  await sleep(2);
  r.report(transport);
  r.signals.evaluate();
}

// --- (b) command confirmation ------------------------------------------------

test("(b) an output command unacknowledged within the window raises; before the window, nothing", async () => {
  const r = rig();
  r.state.streamState = "live";
  r.signals.onAccepted("stream.start", 7);
  r.report("none");
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [], "inside the window: nothing yet");
  await sleep(WINDOW + 15);
  assert.deepEqual(r.ids(), [ALERT.streamUnacknowledged.id]);
  const alert = r.state.alerts[0]!;
  assert.equal(alert.severity, "warning");
  assert.match(alert.reason, /stream\.start \(stateVersion 7\) was not acknowledged within 40 ms/);
  assert.match(alert.reason, /reads the stream none and the control plane believes it live/);
  assert.deepEqual(r.rows, [{ edge: "raised", id: ALERT.streamUnacknowledged.id, event: "command.unacknowledged", cause: null }]);
  r.signals.close();
});

test("(b) negative: acknowledged inside the window raises nothing", async () => {
  const r = rig();
  r.signals.onAccepted("record.start", 3);
  r.signals.onApplied(3, false);
  await sleep(WINDOW + 15);
  assert.deepEqual([r.ids(), r.rows], [[], []]);
  r.signals.close();
});

test("(b) a late acknowledgement clears the alert, with its audit row", async () => {
  const r = rig();
  r.signals.onAccepted("stream.stop", 9);
  await sleep(WINDOW + 15);
  assert.deepEqual(r.ids(), [ALERT.streamUnacknowledged.id]);
  r.signals.onApplied(9, false);
  assert.deepEqual(r.ids(), []);
  assert.deepEqual(r.rows.at(-1), { edge: "cleared", id: ALERT.streamUnacknowledged.id, event: "command.unacknowledged", cause: "stream.stop acknowledged late (stateVersion 9)" });
  r.signals.close();
});

test("(b) a later acknowledgement proves the command was processed: the alert clears, and (a) takes the contradiction over", async () => {
  const r = rig();
  r.state.streamState = "live";
  r.signals.onAccepted("stream.start", 4);
  await sleep(WINDOW + 15);
  r.signals.onApplied(5, false); // a later command's ack: the refused start was processed
  assert.deepEqual(r.ids(), []);
  assert.match(String(r.rows.at(-1)?.cause), /a later acknowledgement \(stateVersion 5\) proves stream\.start was processed/);
  await after(r, "none");
  assert.deepEqual(r.ids(), [ALERT.streamDivergence.id], "the refused start is now the standing contradiction");
  r.signals.close();
});

test("(b) a resync's acknowledgement proves nothing: the alert stays", async () => {
  const r = rig();
  r.signals.onAccepted("stream.stop", 6);
  await sleep(WINDOW + 15);
  r.signals.onApplied(6, true); // a reconnect's resync, stamped at the stop's version
  assert.deepEqual(r.ids(), [ALERT.streamUnacknowledged.id]);
  r.signals.close();
});

test("(b) the operator's explicit action supersedes the episode", async () => {
  const r = rig();
  r.signals.onAccepted("stream.start", 4);
  await sleep(WINDOW + 15);
  r.signals.onAccepted("stream.stop", 5);
  assert.deepEqual(r.ids(), []);
  assert.equal(r.rows.at(-1)?.cause, "superseded by stream.stop (stateVersion 5)");
  r.signals.close();
});

test("(b) the engine going not-reporting clears the alert: that alert owns the unconfirmed state", async () => {
  const r = rig();
  r.signals.onAccepted("record.stop", 5);
  await sleep(WINDOW + 15);
  assert.deepEqual(r.ids(), [ALERT.recordUnacknowledged.id]);
  r.stale();
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [ALERT.engineNotReporting.id]);
  assert.deepEqual(r.rows.find((x) => x.edge === "cleared"), { edge: "cleared", id: ALERT.recordUnacknowledged.id, event: "command.unacknowledged", cause: "the engine is not reporting" });
  r.signals.close();
});

test("(b) show.stop is excluded: it raises no unacknowledged alert of its own", async () => {
  const r = rig();
  r.signals.onAccepted("show.stop", 8);
  await sleep(WINDOW + 15);
  assert.deepEqual(r.ids(), []);
  r.signals.close();
});

// --- (a) standing contradictions --------------------------------------------

test("(a) live beside none, fresh and postdating the anchor, raises", async () => {
  const r = rig();
  r.state.streamState = "live";
  r.signals.onApplied(1, true); // the connect's resync: the anchor
  await after(r, "none");
  assert.deepEqual(r.ids(), [ALERT.streamDivergence.id]);
  assert.match(r.state.alerts[0]!.reason, /believes the stream live; the engine reports it none/);
  r.signals.close();
});

test("(a) live beside closed, fresh, with no held stop and nothing pending, raises", async () => {
  const r = rig();
  r.state.streamState = "live";
  r.signals.onApplied(1, true);
  await after(r, "closed");
  assert.deepEqual(r.ids(), [ALERT.streamDivergence.id]);
  r.signals.close();
});

test("(a) idle beside live or reconnecting (the stop that did not take) raises: on air", async () => {
  for (const transport of ["live", "reconnecting"]) {
    const r = rig();
    r.state.streamState = "idle";
    r.signals.onApplied(1, true);
    await after(r, transport);
    assert.deepEqual(r.ids(), [ALERT.streamDivergence.id], transport);
    assert.match(r.state.alerts[0]!.reason, /on air/);
    r.signals.close();
  }
});

test("(a) negative, the pre-ack witness: a report that predates the anchor never raises", async () => {
  const r = rig();
  r.state.streamState = "live";
  r.report("none"); // received first
  await sleep(2);
  r.signals.onApplied(1, true); // the anchor lands after it
  r.signals.evaluate();
  assert.deepEqual(r.ids(), []);
  r.signals.close();
});

test("(a) negative: while a stream command is pending, nothing is compared", async () => {
  const r = rig();
  r.state.streamState = "live";
  r.signals.onApplied(1, true);
  r.signals.onAccepted("stream.start", 2);
  await after(r, "none");
  assert.deepEqual(r.ids(), []);
  r.signals.close();
});

test("(a) the consistent pairs raise nothing: live·live, idle·none, idle·closed", async () => {
  for (const [believed, transport] of [["live", "live"], ["idle", "none"], ["idle", "closed"]] as const) {
    const r = rig();
    r.state.streamState = believed;
    r.signals.onApplied(1, true);
    await after(r, transport);
    assert.deepEqual(r.ids(), [], `${believed} beside ${transport}`);
    r.signals.close();
  }
});

test("reconnecting beside live is §9.5's survival shape: no alert", async () => {
  const r = rig();
  r.state.streamState = "live";
  r.signals.onApplied(1, true);
  await after(r, "reconnecting");
  assert.deepEqual(r.ids(), []);
  r.signals.close();
});

test("the restart contradiction: after a resync (no output state), a fresh report of none beside the believed live raises", async () => {
  const r = rig();
  r.state.streamState = "live";
  r.signals.onAccepted("stream.start", 2);
  r.signals.onApplied(2, false); // the start took
  await after(r, "live");
  assert.deepEqual(r.ids(), []);
  r.signals.onApplied(3, true); // the engine restarted; its reconnect resynced
  await after(r, "none");
  assert.deepEqual(r.ids(), [ALERT.streamDivergence.id]);
  r.signals.close();
});

// --- the stale stub and the engine not reporting ---------------------------

test("the flicker guard: a stale stub never raises a divergence; the engine-not-reporting alert does instead", async () => {
  const r = rig();
  r.state.streamState = "live";
  r.signals.onApplied(1, true);
  await after(r, "live"); // consistent while fresh
  r.stale(); // the report goes stale: the tick now stubs streamTransportState "none"
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [ALERT.engineNotReporting.id]);
  assert.equal(r.state.alerts[0]!.severity, "critical");
  r.signals.close();
});

test("the engine reporting again clears its alert, and the divergence is compared again", async () => {
  const r = rig();
  r.state.streamState = "live";
  r.signals.onApplied(1, true);
  await sleep(2);
  r.stale();
  r.signals.evaluate();
  await after(r, "none");
  assert.deepEqual(r.ids(), [ALERT.streamDivergence.id]);
  assert.equal(r.rows.find((x) => x.id === ALERT.engineNotReporting.id && x.edge === "cleared")?.cause, "the engine is reporting again");
  r.signals.close();
});

// --- the held stop ------------------------------------------------------------

// (§2c, v0.4.8 row 11: this test's name ended "it clears on heal". The heal on
// outputs inactive is struck by §10.1.2's clearing rule for `outputs.held`.)
test("held: live beside closed after an unacknowledged show.stop is the held alert's, not a divergence; only a real acknowledgement clears it", async () => {
  const r = rig();
  r.state.streamState = "live";
  r.state.recordState = "recording";
  r.signals.onApplied(1, true);
  r.signals.onAccepted("show.stop", 2);
  r.signals.held(2);
  await after(r, "closed");
  assert.deepEqual(r.ids(), [ALERT.outputsHeld.id]);
  assert.deepEqual(r.rows, [{ edge: "raised", id: ALERT.outputsHeld.id, event: "show.stopHeld", cause: null }]);
  r.state.recordState = "idle";
  r.state.streamState = "idle"; // the belief reads stopped
  await after(r, "closed");
  // ~~assert.deepEqual(r.ids(), [])~~ (§2c, v0.4.8 row 11): what the belief
  // reads clears nothing. The alert stands until a real acknowledgement.
  assert.deepEqual(r.ids(), [ALERT.outputsHeld.id], "the belief alone does not clear the held alert");
  r.signals.onApplied(2, false); // show.stop's own late acknowledgement (path i)
  assert.deepEqual(r.ids(), []);
  assert.deepEqual(r.rows.at(-1), { edge: "cleared", id: ALERT.outputsHeld.id, event: "show.stopHeld", cause: "show.stop acknowledged late (stateVersion 2)" });
  r.signals.close();
});

test("[queue 2] held: a stop's claim on the stream holds until the stop is held or acknowledged, not just until its own timer (2026-11-29)", async () => {
  // Main 365dc7a's [queue 2] held leg (1 failure in 146 CI runs): the stop's
  // stateChange carried stream idle where held was due. The stop's claim had
  // a 2 s timer of its own, started at acceptance, a few ms before the
  // command path's 2 s ack wait; when it ran out first, a report landing in
  // those few ms corrected live -> idle, and the command path, finding idle,
  // never set held.
  const r = rig({ apply: true });
  r.state.streamState = "live";
  r.signals.onApplied(1, true);
  r.signals.onAccepted("show.stop", 2);
  await sleep(WINDOW + 15); // the stop's own window is over; the command path has not yet said held
  r.report("closed");
  r.signals.evaluate();
  assert.equal(r.corrections.length, 0, `no correction while the stop has not yet been held or acknowledged: ${JSON.stringify(r.corrections)}`);
  assert.equal(r.state.streamState, "live");
  r.state.streamState = "held"; // the command path's own move (commands/show.ts)
  r.signals.held(2);
  await after(r, "closed");
  assert.deepEqual(
    r.corrections.map((c) => [c.from, c.to]),
    [["held", "idle"]],
    "after held, the next fresh report corrects it",
  );
  r.signals.close();
});

test("[queue 2] a stop that is neither held nor acknowledged gives up its claim at the backstop, twice the window", async () => {
  const r = rig({ apply: true });
  r.state.streamState = "live";
  r.signals.onApplied(1, true);
  r.signals.onAccepted("show.stop", 2);
  await sleep(2 * WINDOW + 20);
  await after(r, "closed");
  assert.deepEqual(r.corrections.map((c) => [c.from, c.to]), [["live", "idle"]]);
  r.signals.close();
});

// --- edge auditing and R18 ----------------------------------------------------

test("edge auditing: an episode is one raise row and one clear row, however many evaluations it spans", async () => {
  const r = rig();
  r.state.streamState = "live";
  r.signals.onApplied(1, true);
  for (let i = 0; i < 10; i += 1) await after(r, "none");
  for (let i = 0; i < 10; i += 1) await after(r, "live");
  assert.deepEqual(
    r.rows.map((x) => [x.edge, x.id]),
    [
      ["raised", ALERT.streamDivergence.id],
      ["cleared", ALERT.streamDivergence.id],
    ],
  );
  r.signals.close();
});

test("R18: a broken audit sink raises its alert and the health flag, and attempts no audit row for it", async () => {
  const r = rig();
  r.breakSink(true);
  r.signals.evaluate();
  assert.deepEqual([r.ids(), r.state.health], [[ALERT.auditSinkFailed.id], { auditSinkOk: false }]);
  assert.equal(r.state.alerts[0]!.auditEvent, null);
  assert.deepEqual(r.rows, [], "no audit row is attempted for the sink's own failure");
  r.breakSink(false);
  r.signals.evaluate();
  assert.deepEqual([r.ids(), r.state.health, r.rows], [[], { auditSinkOk: true }, []]);
  r.signals.close();
});

// =============================================================================
// SPEC §10.1.3–§10.1.4 and §10.1.2's clearing rule for `outputs.held` (v0.4.8
// rows 10 and 11; R17 spine part B): the belief's side. The rig applies each
// correction to the state, as the server does.
// =============================================================================

// --- D1: the mapping, each row with its negative --------------------------------

test("D1: a fresh report postdating the anchor corrects a contradicting belief by the mapping, and leaves a consistent one", async () => {
  const cases: Array<[string, "idle" | "live", "idle" | "live" | null]> = [
    ["live", "idle", "live"],
    ["reconnecting", "idle", "live"],
    ["none", "live", "idle"],
    ["closed", "live", "idle"],
    // negatives: consistent pairs, and a token the mapping does not know
    ["live", "live", null],
    ["reconnecting", "live", null],
    ["none", "idle", null],
    ["closed", "idle", null],
    ["bogus", "live", null],
  ];
  for (const [token, belief, to] of cases) {
    const r = rig({ apply: true });
    r.state.streamState = belief;
    await after(r, token);
    assert.deepEqual(
      r.corrections.map((c) => [c.from, c.to, c.token]),
      to === null ? [] : [[belief, to, token]],
      `${token} beside a ${belief} belief`,
    );
    assert.equal(r.state.streamState, to ?? belief);
    r.signals.close();
  }
});

test("D1: a stale report corrects nothing, and neither does one that predates the anchor", async () => {
  const r = rig({ apply: true });
  r.state.streamState = "live";
  r.reportAtRegistration("none"); // received at the registration's instant: not after the anchor
  r.signals.evaluate();
  assert.equal(r.corrections.length, 0, "a report that does not postdate the anchor");
  await after(r, "none");
  r.stale();
  r.state.streamState = "live";
  r.corrections.length = 0;
  r.signals.evaluate();
  assert.equal(r.corrections.length, 0, "a stale report");
  r.signals.close();
});

// --- the claim (§10.1.3): its four endings -------------------------------------

test("claim: an output command holds the belief until its own acknowledgement; a report after it corrects", async () => {
  const r = rig({ apply: true });
  r.state.streamState = "live";
  r.signals.onAccepted("stream.start", 2);
  await after(r, "none");
  assert.equal(r.corrections.length, 0, "inside the window the start's claim holds the belief");
  r.signals.onApplied(2, false); // its own acknowledgement ends the claim
  await after(r, "none");
  assert.deepEqual(r.corrections.map((c) => c.to), ["idle"], "a report after the acknowledgement rules");
  r.signals.close();
});

test("claim: a later acknowledgement ends it too (Amendment 4: it proves the command processed)", async () => {
  const r = rig({ apply: true });
  r.state.streamState = "live";
  r.signals.onAccepted("stream.start", 2);
  r.signals.onApplied(3, false);
  await after(r, "none");
  assert.deepEqual(r.corrections.map((c) => c.to), ["idle"]);
  r.signals.close();
});

test("claim: window expiry ends it; only a report that postdates the expiry corrects, and the expiry alert stands", async () => {
  const r = rig({ apply: true });
  r.state.streamState = "live";
  r.signals.onAccepted("stream.start", 2);
  // After the registration's anchor, so only the expiry's anchor stands
  // between this report and a correction.
  await sleep(2);
  r.report("none"); // fresh, but before the expiry
  r.signals.evaluate();
  await sleep(WINDOW + 20); // the window ends unacknowledged
  r.signals.evaluate();
  assert.equal(r.corrections.length, 0, "a report that predates the expiry does not rule");
  assert.deepEqual(r.ids(), [ALERT.streamUnacknowledged.id], "the expiry raised (b)");
  await after(r, "none");
  assert.deepEqual(r.corrections.map((c) => [c.from, c.to]), [["live", "idle"]], "the next report rules");
  assert.deepEqual(r.ids(), [ALERT.streamUnacknowledged.id], "a correction clears no alert");
  r.signals.close();
});

test("claim: a newer command for the output takes the claim at its acceptance; the superseded one never expires", async () => {
  const r = rig({ apply: true });
  r.state.streamState = "live";
  r.signals.onAccepted("stream.start", 2);
  r.state.streamState = "idle";
  r.signals.onAccepted("stream.stop", 3); // supersedes the start inside its window
  await sleep(WINDOW / 2);
  await after(r, "live");
  assert.equal(r.corrections.length, 0, "the stop's claim holds the belief");
  r.signals.onApplied(3, false);
  await after(r, "closed");
  assert.equal(r.corrections.length, 0, "consistent after the stop's acknowledgement");
  await sleep(WINDOW + 20); // past the superseded start's own window
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [], "the superseded start never expires: its window passes and raises nothing");
  r.signals.close();
});

test("late-ack rule: an acknowledgement after the window's unacknowledged expiry is inert to belief; it clears (b) and reclaims nothing", async () => {
  const r = rig({ apply: true });
  r.state.streamState = "live";
  r.signals.onAccepted("stream.start", 2);
  await sleep(WINDOW + 20);
  r.signals.evaluate();
  await after(r, "none");
  assert.equal(r.state.streamState, "idle", "corrected after the expiry");
  r.signals.onApplied(2, false); // the start's own acknowledgement, late
  assert.equal(r.state.streamState, "idle", "the dead claim cannot reclaim the belief");
  assert.deepEqual(r.ids(), [], "the late acknowledgement clears (b) by row 8's rule");
  assert.deepEqual(r.rows.at(-1), {
    edge: "cleared",
    id: ALERT.streamUnacknowledged.id,
    event: "command.unacknowledged",
    cause: "stream.start acknowledged late (stateVersion 2)",
  }, "and is logged where the alert-clear writes its row");
  await after(r, "none");
  assert.equal(r.corrections.length, 1, "no second correction: the belief already reads the report");
  r.signals.close();
});

test("engine.notReporting owning the window's end: the claim expires, and with no fresh report the stale belief stands", async () => {
  const r = rig({ apply: true });
  r.state.streamState = "live";
  r.signals.onAccepted("stream.start", 2);
  r.stale();
  r.signals.evaluate();
  assert.ok(r.ids().includes(ALERT.engineNotReporting.id), "the engine is not reporting");
  await sleep(WINDOW + 20);
  r.signals.evaluate();
  assert.equal(r.state.streamState, "live", "no fresh report: the stale belief stands");
  assert.equal(r.corrections.length, 0);
  assert.ok(!r.ids().includes(ALERT.streamUnacknowledged.id), "(b) does not raise: not-reporting owns it");
  await after(r, "none"); // the engine reports again
  assert.deepEqual(
    r.corrections.map((c) => [c.from, c.to]),
    [["live", "idle"]],
    "the claim expired under not-reporting: the next fresh report rules",
  );
  r.signals.close();
});

// --- held: §5.9.5's limbo gives way to the next fresh report ---------------------

test("held gives way on the precision clause's schedule: the next fresh report after the expiry corrects it; the alert stands", async () => {
  const r = rig({ apply: true });
  r.state.streamState = "live";
  r.state.recordState = "recording";
  r.signals.onApplied(1, true);
  r.signals.onAccepted("show.stop", 2);
  // After the resync's anchor, so only the hold's anchor stands between this
  // report and a correction.
  await sleep(2);
  r.report("closed"); // before the expiry
  r.signals.evaluate();
  r.state.streamState = "held"; // show.stop's unacknowledged path
  r.signals.held(2);
  r.signals.evaluate();
  assert.equal(r.corrections.length, 0, "a report that predates the expiry does not rule");
  await after(r, "closed");
  assert.deepEqual(r.corrections.map((c) => [c.from, c.to, c.token]), [["held", "idle", "closed"]]);
  assert.deepEqual(r.ids(), [ALERT.outputsHeld.id], "the correction clears no alert");
  r.signals.close();
});

// --- §10.1.2's clearing rule for `outputs.held` (D2a): the set, and where it stands ---

async function heldRig() {
  const r = rig({ apply: true });
  r.state.streamState = "live";
  r.state.recordState = "recording";
  r.signals.onApplied(1, true);
  r.signals.onAccepted("show.stop", 2);
  r.state.streamState = "held";
  r.signals.held(2);
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [ALERT.outputsHeld.id]);
  return r;
}

test("D2a (i): the held stop's own acknowledgement, however late, clears it", async () => {
  const r = await heldRig();
  await sleep(WINDOW + 20);
  r.signals.onApplied(2, false);
  assert.deepEqual(r.ids(), []);
  assert.equal(r.rows.at(-1)!.cause, "show.stop acknowledged late (stateVersion 2)");
  r.signals.close();
});

test("D2a (ii): a later stop's own acknowledgement at or above clears it; a later stop processed but not acknowledged does not", async () => {
  const r = await heldRig();
  r.signals.onAccepted("record.stop", 3);
  r.signals.onApplied(4, false); // a later acknowledgement: record.stop processed, not acknowledged (refused)
  assert.deepEqual(r.ids().filter((i) => i === ALERT.outputsHeld.id), [ALERT.outputsHeld.id], "processed is not witnessed");
  r.signals.onAccepted("stream.stop", 5);
  r.signals.onApplied(5, false); // the stop's own acknowledgement
  assert.ok(!r.ids().includes(ALERT.outputsHeld.id), "the stop's own acknowledgement clears it");
  assert.equal(
    r.rows.filter((x) => x.id === ALERT.outputsHeld.id).at(-1)!.cause,
    "stream.stop acknowledged (stateVersion 5): the stop is witnessed",
  );
  r.signals.close();
});

test("D2a (iii): an accepted show.load or show.unload clears it, the cause named", async () => {
  for (const command of ["show.load", "show.unload"]) {
    const r = await heldRig();
    r.signals.onAccepted(command, 7);
    assert.deepEqual(r.ids(), []);
    assert.equal(r.rows.at(-1)!.cause, `cleared by ${command} (stateVersion 7)`);
    // The belief is still `held`, and nothing owns (a) now: `held` beside
    // `closed` contradicts nothing, and the report corrects it.
    await after(r, "closed");
    assert.deepEqual(r.ids(), [], "held is no divergence");
    assert.equal(r.state.streamState, "idle");
    r.signals.close();
  }
});

test("D2a: it stands in every other case — a correction, a transient none, a refused stop, a later non-stop acknowledgement", async () => {
  // Each member is asserted where it lands, so each falsifies on its own.
  const r = await heldRig();
  await after(r, "closed"); // a correction held -> idle
  assert.equal(r.state.streamState, "idle");
  assert.ok(r.ids().includes(ALERT.outputsHeld.id), "a correction moves the belief and clears no alert");
  await after(r, "none"); // a transient none
  assert.ok(r.ids().includes(ALERT.outputsHeld.id), "a transient none does not clear it");
  r.signals.onAccepted("stream.stop", 3); // a stop the engine refuses: never acknowledged
  await sleep(WINDOW + 20);
  r.signals.evaluate();
  assert.ok(r.ids().includes(ALERT.outputsHeld.id), "a refused stop, never acknowledged, does not clear it");
  r.signals.onApplied(9, false); // a later acknowledgement of some other command
  assert.ok(r.ids().includes(ALERT.outputsHeld.id), "persistence is the witness working");
  r.signals.close();
});

// --- the audio fault class (the device-audio design record, D5 and D6) --------

const device = (state: string, name: string | null = null, reason: string | null = null) => ({
  state,
  name,
  rateHz: state === "open" ? 48000 : null,
  reason,
});

test("audio.device: a loaded show with no output device raises E_AUDIO, a warning; the device opening clears it", async () => {
  const r = rig();
  r.state.showState = "LOADED";
  await sleep(2);
  r.reportWith({ audioDevice: device("absent", null, "no output device") });
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [ALERT.audioDevice.id]);
  assert.equal(r.state.alerts[0]!.severity, "warning");
  assert.match(r.state.alerts[0]!.reason, /^E_AUDIO: no output device carries program audio \(no output device\); the show runs silent$/);
  await sleep(2);
  r.reportWith({ audioDevice: device("open", "MacBook Pro Speakers") });
  r.signals.evaluate();
  assert.deepEqual(r.ids(), []);
  assert.deepEqual(
    r.rows.filter((x) => x.id === ALERT.audioDevice.id).map((x) => [x.edge, x.event]),
    [
      ["raised", "audio.device"],
      ["cleared", "audio.device"],
    ],
  );
  r.signals.close();
});

test("audio.device: a lost device is critical; unloading the show clears it", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  await sleep(2);
  r.reportWith({ audioDevice: device("lost", "USB Interface", "the device reported itself lost") });
  r.signals.evaluate();
  assert.equal(r.state.alerts[0]!.severity, "critical");
  assert.match(r.state.alerts[0]!.reason, /the output device USB Interface was lost/);
  r.state.showState = "UNLOADED";
  r.signals.evaluate();
  assert.deepEqual(r.ids(), []);
  assert.equal(r.rows.at(-1)!.cause, "no show is loaded");
  r.signals.close();
});

test("audio.device, U5 (2026-12-04): a lost device the engine reopens clears it while the show runs, the cause naming the device's state", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  await sleep(2);
  r.reportWith({ audioDevice: device("lost", "MacBook Pro Speakers", "the device stopped calling back for over 1s") });
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [ALERT.audioDevice.id]);
  assert.equal(r.state.alerts[0]!.severity, "critical");
  await sleep(2);
  r.reportWith({ audioDevice: device("open", "MacBook Pro Speakers") });
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [], "the reopened device clears the alert with the show still running");
  assert.equal(r.rows.at(-1)!.cause, "the output device reads open");
  assert.deepEqual(
    r.rows.filter((x) => x.id === ALERT.audioDevice.id).map((x) => x.edge),
    ["raised", "cleared"],
  );
  r.signals.close();
});

test("audio.device negative: the configured null sink, or no show loaded, raises nothing (D6: nothing refuses, and CI runs silent on purpose)", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  await sleep(2);
  r.reportWith({ audioDevice: device("null", null, "NBE_AUDIO_SINK=null") });
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [], "a configured null sink is not a fault");
  r.state.showState = "UNLOADED";
  await sleep(2);
  r.reportWith({ audioDevice: device("absent", null, "no output device") });
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [], "no show loaded: nothing to go to air silent");
  r.signals.close();
});

test("audio.underrun: with a device open, a count rising in 3 consecutive reports raises; 10 quiet reports clear it", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  const tick = async (underruns: number) => {
    await sleep(2);
    r.reportWith({ audioDevice: device("open", "MacBook Pro Speakers"), audioUnderrunsTotal: underruns });
    r.signals.evaluate();
  };
  await tick(0);
  await tick(1);
  await tick(2);
  assert.deepEqual(r.ids(), [], "two rising reports are not sustained");
  await tick(3);
  assert.deepEqual(r.ids(), [ALERT.audioUnderrun.id]);
  assert.match(r.state.alerts[0]!.reason, /^E_AUDIO: sustained audio underruns on MacBook Pro Speakers: the count rose in 3 consecutive reports \(3 total\)$/);
  for (let i = 0; i < 9; i++) await tick(3);
  assert.deepEqual(r.ids(), [ALERT.audioUnderrun.id], "nine quiet reports do not clear it");
  await tick(3);
  assert.deepEqual(r.ids(), [], "the tenth does");
  assert.equal(r.rows.at(-1)!.cause, "no underrun in 10 consecutive reports");
  r.signals.close();
});

test("audio.underrun negative: the null sink's cadence underruns raise nothing (the CI dress counts ~200 a run)", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  for (let n = 0; n < 6; n++) {
    await sleep(2);
    r.reportWith({ audioDevice: device("null", null, "NBE_AUDIO_SINK=null"), audioUnderrunsTotal: n * 10 });
    r.signals.evaluate();
  }
  assert.deepEqual(r.ids(), []);
  r.signals.close();
});

// --- audio.loudness: the program sits over the show's target ---------------

// v0.4.39: the line carries the target's profile and source; -16 here is
// streaming-16, the default. The reports below omit the engine's
// `alertCountsReading`, so they exercise an older engine's fallback rule; the
// v0.4.39 tests further down send the engine's flags.
const autoLevel = (gainDb: number, enabled = true, targetLufs = -16) => ({
  enabled,
  source: "default",
  targetLufs,
  gainDb,
  profile: targetLufs === -16 ? "streaming-16" : null,
  targetSource: targetLufs === -16 ? "default" : "override",
});

test("audio.loudness: short-term more than 3 LU over the target in 10 consecutive reports raises a warning; 5 under clear it", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  const tick = async (st: number, al = autoLevel(-6)) => {
    await sleep(2);
    r.reportWith({ programShortTermLufs: st, audioAutoLevel: al });
    r.signals.evaluate();
  };
  for (let i = 0; i < 9; i++) await tick(-12.5);
  assert.deepEqual(r.ids(), [], "nine reports are not sustained");
  await tick(-16); // exactly at the target resets the count
  for (let i = 0; i < 9; i++) await tick(-12.5);
  await tick(-1);
  assert.deepEqual(r.ids(), [], "the count starts again after a report under the line, and no reading is not over it");
  await tick(-12.9); // 3.1 LU over: the line is "more than 3"
  assert.deepEqual(r.ids(), [ALERT.audioLoudness.id]);
  assert.equal(r.state.alerts[0]!.severity, "warning");
  assert.match(r.state.alerts[0]!.reason, /^the program is 3\.1 LU over the show's -16 LUFS target \(short-term -12\.9 LUFS for 10 reports\); the auto-level is at -6\.0 dB: bring the faders down$/);
  for (let i = 0; i < 4; i++) await tick(-13);
  assert.deepEqual(r.ids(), [ALERT.audioLoudness.id], "four reports at the line do not clear it");
  await tick(-1); // no reading (-1) counts neither way: not 15 LU over, and not under
  assert.deepEqual(r.ids(), [ALERT.audioLoudness.id], "a report with no reading does not clear it");
  await tick(-13);
  assert.deepEqual(r.ids(), [], "the fifth does");
  assert.equal(r.rows.at(-1)!.cause, "within 3 LU of the target for 5 reports");
  r.signals.close();
});

test("audio.loudness: says when the auto-level is off; an unload clears it; an older engine with no line raises nothing", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  for (let i = 0; i < 10; i++) {
    await sleep(2);
    r.reportWith({ programShortTermLufs: -8, audioAutoLevel: autoLevel(0, false) });
    r.signals.evaluate();
  }
  assert.match(r.state.alerts[0]!.reason, /; the auto-level is off: bring the faders down$/);
  r.state.showState = "UNLOADED";
  r.signals.evaluate();
  assert.deepEqual(r.ids(), []);
  r.state.showState = "RUNNING";
  for (let i = 0; i < 12; i++) {
    await sleep(2);
    r.reportWith({ programShortTermLufs: -8 });
    r.signals.evaluate();
  }
  assert.deepEqual(r.ids(), [], "no target on the tick: nothing to compare");
  r.signals.close();
});

// --- audio.quiet: the program sits under the show's target -----------------

test("audio.quiet: short-term more than 6 LU under the target in 30 consecutive reports raises a warning; silence counts neither way; 5 back clear it", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  const tick = async (st: number, al = autoLevel(6)) => {
    await sleep(2);
    r.reportWith({ programShortTermLufs: st, audioAutoLevel: al });
    r.signals.evaluate();
  };
  for (let i = 0; i < 29; i++) await tick(-22.5);
  assert.deepEqual(r.ids(), [], "29 reports are not sustained");
  await tick(-22); // exactly 6 under resets the count: the line is "more than 6"
  for (let i = 0; i < 29; i++) await tick(-22.5);
  await tick(-1); // no reading
  await tick(-90); // silence: nothing playing
  await tick(-70); // v0.4.39: silence as the meter reports it (clamped to exactly -70)
  assert.deepEqual(r.ids(), [], "no reading and silence count neither way");
  await tick(-22.1);
  assert.deepEqual(r.ids(), [ALERT.audioQuiet.id]);
  assert.equal(r.state.alerts[0]!.severity, "warning");
  assert.match(r.state.alerts[0]!.reason, /^the program is 6\.1 LU under the show's -16 LUFS target \(short-term -22\.1 LUFS for 30 reports\); the auto-level is at \+6\.0 dB: bring the faders up$/);
  for (let i = 0; i < 4; i++) await tick(-18);
  await tick(-90);
  assert.deepEqual(r.ids(), [ALERT.audioQuiet.id], "four back and a silence do not clear it");
  await tick(-18);
  assert.deepEqual(r.ids(), [], "the fifth does");
  assert.equal(r.rows.at(-1)!.cause, "within 6 LU of the target for 5 reports");
  r.signals.close();
});

test("audio.quiet: says when the auto-level is off; an unload clears it; an older engine with no line raises nothing", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  for (let i = 0; i < 30; i++) {
    await sleep(2);
    r.reportWith({ programShortTermLufs: -30, audioAutoLevel: autoLevel(0, false) });
    r.signals.evaluate();
  }
  assert.match(r.state.alerts[0]!.reason, /; the auto-level is off: bring the faders up, or turn the auto-level on$/);
  r.state.showState = "UNLOADED";
  r.signals.evaluate();
  assert.deepEqual(r.ids(), []);
  r.state.showState = "RUNNING";
  for (let i = 0; i < 32; i++) {
    await sleep(2);
    r.reportWith({ programShortTermLufs: -30 });
    r.signals.evaluate();
  }
  assert.deepEqual(r.ids(), [], "no target on the tick: nothing to compare");
  r.signals.close();
});

// --- record.failed: the take's record thread ended without a stop ----------

const take = (state: string, reason: string | null = null) => ({ state, reason });

test("record.failed: believed recording, the engine reports the take failed: critical, with the engine's reason; the stop clears it", async () => {
  const r = rig();
  r.state.recordState = "recording";
  await sleep(2);
  r.reportWith({ recordTake: take("recording") });
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [], "a running take raises nothing");
  await sleep(2);
  r.reportWith({ recordTake: take("failed", "record: disk: No space left on device") });
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [ALERT.recordFailed.id]);
  assert.equal(r.state.alerts[0]!.severity, "critical");
  assert.match(
    r.state.alerts[0]!.reason,
    /^the take stopped recording on its own: record: disk: No space left on device\. Nothing more is being recorded; the file keeps what was written before$/,
  );
  // The operator stops the take: the belief is idle, and the alert clears.
  r.state.recordState = "idle";
  r.signals.evaluate();
  assert.deepEqual(r.ids(), []);
  assert.deepEqual(
    r.rows.filter((x) => x.id === ALERT.recordFailed.id).map((x) => [x.edge, x.event, x.cause]),
    [
      ["raised", "record.failed", null],
      ["cleared", "record.failed", "the take was stopped"],
    ],
  );
  r.signals.close();
});

test("record.failed: negative: nothing raises while a record command is pending, or with no take believed, or for a take reported none", async () => {
  const r = rig();
  // A failed report with the take believed idle: nothing (no take to lose).
  await sleep(2);
  r.reportWith({ recordTake: take("failed", "a stale take") });
  r.signals.evaluate();
  assert.deepEqual(r.ids(), []);
  // A record.start accepted and not yet applied: not compared.
  r.state.recordState = "recording";
  r.signals.onAccepted("record.start", 7);
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [], "a pending record command is not compared");
  // A report received before the acknowledgement decides nothing, whatever
  // it says (the engine had not applied the start when it wrote it).
  r.reportWith({ recordTake: take("none") });
  r.signals.onApplied(7, false);
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [], "a report from before the start's acknowledgement decides nothing");
  // Applied: compared from the next report on.
  await sleep(2);
  r.reportWith({ recordTake: take("recording") });
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [], "a running take raises nothing");
  await sleep(2);
  r.reportWith({ recordTake: take("failed", "the record thread panicked; the file keeps what was written before") });
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [ALERT.recordFailed.id]);
  r.signals.close();
});

test("record.failed: after an engine restart the take is gone: no take running beside a believed take raises; the take running again clears it", async () => {
  const r = rig();
  r.state.recordState = "recording";
  // The engine restarted mid-take: the control plane resyncs it (a resync
  // carries no output state), and the new engine reports no take.
  r.signals.onApplied(12, true);
  await sleep(2);
  r.reportWith({ recordTake: take("none") });
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [ALERT.recordFailed.id]);
  assert.equal(r.state.alerts[0]!.severity, "critical");
  assert.match(r.state.alerts[0]!.reason, /no take running while the control plane believes it is recording/);
  // The operator starts a new take: while pending, nothing is compared; once
  // acknowledged, a running take clears it.
  r.signals.onAccepted("record.start", 13);
  r.signals.onApplied(13, false);
  await sleep(2);
  r.reportWith({ recordTake: take("recording") });
  r.signals.evaluate();
  assert.deepEqual(r.ids(), []);
  r.signals.close();
});

test("record.failed: the engine going not-reporting clears it; that alert owns the unconfirmed state", async () => {
  const r = rig();
  r.state.recordState = "recording";
  await sleep(2);
  r.reportWith({ recordTake: take("failed", "disk gone") });
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [ALERT.recordFailed.id]);
  r.stale();
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [ALERT.engineNotReporting.id]);
  r.signals.close();
});

test("record.guest: a guest without a file of their own is named with the reason; the take goes on, and its end clears it", async () => {
  const r = rig();
  r.state.guests.set("g1", { displayName: "Ana" } as never);
  r.state.recordState = "recording";
  const report = async (state: string, guests: Array<{ guestId: string; ended: string | null }>) => {
    await sleep(2);
    r.reportWith({ recordTake: { ...take(state), guests } });
    r.signals.evaluate();
  };
  await report("recording", [{ guestId: "g1", ended: null }]);
  assert.deepEqual(r.ids(), []);
  await report("recording", [{ guestId: "g1", ended: "3000 MiB free" }, { guestId: "g2", ended: null }, { guestId: "g3", ended: "no encoder" }]);
  assert.deepEqual(r.ids(), [ALERT.recordGuest.id]);
  assert.equal(r.state.alerts[0]!.severity, "warning");
  assert.equal(r.state.alerts[0]!.reason, "not recorded in a file of their own: Ana: 3000 MiB free; g3: no encoder. The show's recording goes on");
  await report("failed", [{ guestId: "g1", ended: "3000 MiB free" }]);
  assert.deepEqual(r.ids(), [ALERT.recordFailed.id], "the take's own end says more");
  await report("recording", [{ guestId: "g1", ended: "3000 MiB free" }]);
  assert.deepEqual(r.ids(), [ALERT.recordGuest.id]);
  r.state.recordState = "idle";
  r.signals.evaluate();
  assert.deepEqual(r.ids(), []);
  r.signals.close();
});

// --- audio.settingsReset: a restarted engine lost the operator's audio ------

test("audio.settingsReset: a restart after operator audio changes raises a warning naming them; re-sending each clears it; a load clears it; none raised with no changes", () => {
  const r = rig();
  r.signals.onAccepted("show.load", 1);
  r.signals.onEngineRestarted();
  assert.deepEqual(r.ids(), [], "no operator audio changes: nothing lost, nothing said");

  r.signals.onAccepted("audio.compressor.set", 2);
  r.signals.onAccepted("audio.compressor.set", 3);
  r.signals.onAccepted("audio.analyzer.set", 4);
  r.signals.onAccepted("stream.start", 5); // not audio: not counted
  r.signals.onEngineRestarted();
  assert.deepEqual(r.ids(), [ALERT.audioSettingsReset.id]);
  assert.equal(r.state.alerts[0]!.severity, "warning");
  assert.equal(
    r.state.alerts[0]!.reason,
    "the engine restarted and plays the show's audio settings: the operator's audio changes since the load were not re-applied (audio.compressor.set (2), audio.analyzer.set (1)); set them again",
  );
  r.signals.onAccepted("audio.compressor.set", 6);
  assert.deepEqual(r.ids(), [ALERT.audioSettingsReset.id], "one of two re-sent: still lost");
  r.signals.onAccepted("audio.analyzer.set", 7);
  assert.deepEqual(r.ids(), [], "every lost change re-sent");
  assert.equal(r.rows.at(-1)!.cause, "every lost audio change sent again (last: audio.analyzer.set, stateVersion 7)");

  // The changes re-sent after the restart are what a next restart loses.
  r.signals.onEngineRestarted();
  assert.match(r.state.alerts[0]!.reason, /\(audio\.compressor\.set \(1\), audio\.analyzer\.set \(1\)\)/);
  r.signals.onAccepted("show.load", 8);
  assert.deepEqual(r.ids(), [], "a load starts from the show's settings: nothing lost");
  r.signals.onEngineRestarted();
  assert.deepEqual(r.ids(), [], "and the load forgot the changes before it");
  // The faders and the mutes come back with the resync (v0.4.46 row 38).
  r.signals.onAccepted("audio.bus.set", 9);
  r.signals.onAccepted("audio.sceneLevel.set", 9);
  r.signals.onAccepted("guest.mute", 9);
  r.signals.onAccepted("audio.duck", 9);
  r.signals.onEngineRestarted();
  assert.deepEqual(r.ids(), [], "nothing of these is lost");
  r.signals.onAccepted("audio.compressor.set", 9);
  r.signals.onAccepted("show.load", 10);
  r.signals.onEngineRestarted();
  assert.deepEqual(r.ids(), [], "changes made before a load are the old show's: a restart after the load loses nothing");
  r.signals.close();
});

// --- v0.4.39: the engine's one decision on each reading ----------------------

test("v0.4.39: a reading 25 LU under the target that the engine says counts (the auto-level holding) raises too-quiet", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  for (let i = 0; i < 30; i++) {
    await sleep(2);
    // What the engine sends for a dead mic: the alerts count it, the auto-level may not act.
    r.reportWith({ programShortTermLufs: -41, audioAutoLevel: autoLevel(0), alertCountsReading: true, autolevelMayAct: false });
    r.signals.evaluate();
  }
  assert.deepEqual(r.ids(), [ALERT.audioQuiet.id], "the auto-level's 20 LU gate is not the alerts'");
  assert.match(r.state.alerts[0]!.reason, /^the program is 25\.0 LU under the show's -16 LUFS target/);
  r.signals.close();
});

test("v0.4.39: the engine's alertCountsReading decides; false never raises too-quiet, true far over raises too-loud", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  // The View's item has no audio of its own here, so audio.silent stays out of it.
  const tick = async (st: number, counts: boolean) => {
    await sleep(2);
    r.reportWith({ programShortTermLufs: st, audioAutoLevel: autoLevel(0), alertCountsReading: counts, autolevelMayAct: false, viewItemHasAudio: false });
    r.signals.evaluate();
  };
  for (let i = 0; i < 40; i++) await tick(-50, false);
  assert.deepEqual(r.ids(), [], "a reading the engine says does not count never raises too-quiet");
  for (let i = 0; i < 10; i++) await tick(0, true);
  assert.deepEqual(r.ids(), [ALERT.audioLoudness.id], "16 LU over: too-loud still fires");
  r.signals.close();
});

test("v0.4.39: too-loud active, then silence, then the alert clears (silence never leaves it latched)", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  const tick = async (st: number) => {
    await sleep(2);
    r.reportWith({ programShortTermLufs: st, audioAutoLevel: autoLevel(0), alertCountsReading: st > -70, autolevelMayAct: st > -70, viewItemHasAudio: true });
    r.signals.evaluate();
  };
  for (let i = 0; i < 10; i++) await tick(-6);
  assert.deepEqual(r.ids(), [ALERT.audioLoudness.id], "10 LU over for 10 reports: too-loud");
  for (let i = 0; i < 4; i++) await tick(-70);
  assert.deepEqual(r.ids(), [ALERT.audioLoudness.id], "four silent reports are not yet the five that clear");
  await tick(-70);
  assert.deepEqual(r.ids(), [], "the fifth silent report clears it");
  assert.equal(r.rows.at(-1)!.cause, "the program fell silent; at or under the line for 5 reports");
  r.signals.close();
});

// --- v0.4.39 row 4: audio.silent ---------------------------------------------

test("audio.silent: a running show silent for 15 reports with audio on the View's item raises a warning; the first counted reading clears it", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  const tick = async (st: number, hasAudio: boolean | undefined = true) => {
    await sleep(2);
    r.reportWith({ programShortTermLufs: st, audioAutoLevel: autoLevel(0), alertCountsReading: st !== -1 && st > -70, autolevelMayAct: false, viewItemHasAudio: hasAudio });
    r.signals.evaluate();
  };
  for (let i = 0; i < 14; i++) await tick(-70);
  await tick(-1); // no reading counts neither way
  assert.deepEqual(r.ids(), [], "fourteen silent reports are not sustained");
  await tick(-70);
  assert.deepEqual(r.ids(), [ALERT.audioSilent.id]);
  assert.equal(r.state.alerts[0]!.severity, "warning");
  assert.match(r.state.alerts[0]!.reason, /^no programme audio: the program has read silence \(-70 LUFS\) for 15 reports/);
  assert.deepEqual(
    r.ids().filter((id) => id === ALERT.audioQuiet.id),
    [],
    "silence never raises too-quiet",
  );
  await tick(-55);
  assert.deepEqual(r.ids(), [], "one counted reading clears it");
  assert.equal(r.rows.at(-1)!.cause, "the program has a reading over -70 LUFS");
  r.signals.close();
});

test("audio.silent: a dead mic fires (the engine counts a camera's mic and a guest as the item's audio); an older engine's report counts as audio", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  // What the engine sends with a camera or guest item on the View whose mic is dead.
  for (let i = 0; i < 15; i++) {
    await sleep(2);
    r.reportWith({ programShortTermLufs: -70, audioAutoLevel: autoLevel(0), alertCountsReading: false, autolevelMayAct: false, viewItemHasAudio: true });
    r.signals.evaluate();
  }
  assert.deepEqual(r.ids(), [ALERT.audioSilent.id]);
  r.signals.close();

  const old = rig();
  old.state.showState = "RUNNING";
  for (let i = 0; i < 15; i++) {
    await sleep(2);
    old.reportWith({ programShortTermLufs: -70, audioAutoLevel: autoLevel(0) });
    old.signals.evaluate();
  }
  assert.deepEqual(old.ids(), [ALERT.audioSilent.id], "no viewItemHasAudio: the dead-mic case is not lost");
  old.signals.close();
});

test("audio.silent: quiet while the View's item has no audio of its own, while audio.device is raised, and when no show is running", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  const tick = async (hasAudio: boolean) => {
    await sleep(2);
    r.reportWith({ programShortTermLufs: -70, audioAutoLevel: autoLevel(0), alertCountsReading: false, autolevelMayAct: false, viewItemHasAudio: hasAudio });
    r.signals.evaluate();
  };
  for (let i = 0; i < 40; i++) await tick(false);
  assert.deepEqual(r.ids(), [], "a still or a graphics card on the View is silent by design");
  for (let i = 0; i < 14; i++) await tick(true);
  assert.deepEqual(r.ids(), [], "the count starts when the item with audio is taken, not before");
  await tick(true);
  assert.deepEqual(r.ids(), [ALERT.audioSilent.id]);
  await tick(false);
  assert.deepEqual(r.ids(), [], "taking a still clears it");
  assert.equal(r.rows.at(-1)!.cause, "the item on the View has no audio of its own");
  for (let i = 0; i < 15; i++) await tick(true);
  assert.deepEqual(r.ids(), [ALERT.audioSilent.id]);
  r.state.showState = "STOPPED";
  r.signals.evaluate();
  assert.deepEqual(r.ids(), [], "a stopped show clears it");
  r.signals.close();

  const d = rig();
  d.state.showState = "RUNNING";
  for (let i = 0; i < 20; i++) {
    await sleep(2);
    d.reportWith({ programShortTermLufs: -70, audioAutoLevel: autoLevel(0), alertCountsReading: false, autolevelMayAct: false, viewItemHasAudio: true, audioDevice: device("lost", "Out", "unplugged") });
    d.signals.evaluate();
  }
  assert.deepEqual(d.ids(), [ALERT.audioDevice.id], "the device alert names the cause; audio.silent stays quiet");
  d.signals.close();
});

test("v0.4.39: the alerts follow the target in force (broadcast-23's lines are 3 over and 6 under -23)", async () => {
  const r = rig();
  r.state.showState = "RUNNING";
  for (let i = 0; i < 30; i++) {
    await sleep(2);
    r.reportWith({ programShortTermLufs: -29.5, audioAutoLevel: { ...autoLevel(0, true, -23), profile: "broadcast-23", targetSource: "profile" }, alertCountsReading: true, autolevelMayAct: true });
    r.signals.evaluate();
  }
  assert.deepEqual(r.ids(), [ALERT.audioQuiet.id]);
  assert.match(r.state.alerts[0]!.reason, /6\.5 LU under the show's -23 LUFS target/);
  r.signals.close();
});
