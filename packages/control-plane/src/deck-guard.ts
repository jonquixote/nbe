//! The deck's stop guard and press record (2026-11-29; floor replaced by a
//! bounce threshold 2026-12-03).
//!
//! `record.stop` and `stream.stop` from a deck key need a second press of the
//! same key, at least `confirmMinMs` and at most `confirmMaxMs` after the
//! first, and so does RESET PLAYED (`reset-played.ts`; the operator's ruling
//! of 2026-12-08, 2). Every other command sends on its first press; no key is debounced
//! (a debounce could swallow a real fast press). `view.fallback` (the slate)
//! stays a single press: it is the operator's escape hatch (the user's lean,
//! 2026-11-29).
//!
//! The floor is a bounce / double-fire threshold only, `BOUNCE_MS` (15 ms):
//! a gap no human hand makes, so only a duplicated event (a switch bounce
//! that got past the deck's firmware, or Companion delivering one press
//! twice) is held. The user's ruling after the board session of 2026-12-03:
//! the old 400 ms floor rejected the operator's ordinary deliberate double
//! press (120 ms and 180 ms at the XL) and protected against nothing seen at
//! the board. Why 15:
//! - contact bounce settles in under ~10 ms, and the deck debounces it before
//!   Companion sees it;
//! - a press Companion sends twice reaches the bridge over loopback within a
//!   few ms of the first;
//! - a deliberate human double tap is far slower: the board's fastest was
//!   120 ms, and fast tapping tops out around 60-100 ms between taps of one
//!   finger;
//! - the operator suggested about 15 ms; 15 is under half the brief's 30 ms
//!   ceiling and well over the bounce.
//! What it gives up: the unclassified 22:32 event of 2026-11-28 (two
//! triggers about 150 ms apart, ~/nbe-streamdeck-handoff-2026-11-28, 01)
//! would now confirm a stop. The window still bounds it: two triggers must
//! land on the same stop key, inside 3 s.
//!
//! The floor and the window stay tunable (bridge options, or the environment
//! for the CLI); the window is unchanged at 3000 ms.
//!
//! Every press is recorded with its wall time, key, command, the gap since
//! the previous press of that key, and the guard's decision. The control
//! plane's audit log only sees presses that were sent, so these records are
//! the only place armed and rejected presses show up.
//!
//! Companion's button sends the press only (`up: []`), so there is no release
//! to make a hold-to-confirm from.

import { RESET_PLAYED_COMMAND } from "./reset-played.js";

/**
 * Commands a deck key must press twice to send: the stops end a take or the
 * stream; RESET PLAYED makes every played item pickable again.
 */
export const GUARDED_COMMANDS: ReadonlySet<string> = new Set(["record.stop", "stream.stop", RESET_PLAYED_COMMAND]);
/**
 * The default floor, a bounce / double-fire threshold: a second press sooner
 * than this is a duplicated event, not a confirmation (`rejected-too-fast`).
 * No human double press is this fast.
 */
export const BOUNCE_MS = 15;
/** The default window: a second press later than this arms again instead. */
export const CONFIRM_MAX_MS = 3000;

export interface GuardTiming {
  confirmMinMs: number;
  confirmMaxMs: number;
}

export const DEFAULT_GUARD_TIMING: Readonly<GuardTiming> = Object.freeze({
  confirmMinMs: BOUNCE_MS,
  confirmMaxMs: CONFIRM_MAX_MS,
});

/** The environment variables the bridge CLI reads the timing from. */
export const GUARD_ENV = Object.freeze({
  confirmMinMs: "NBE_BRIDGE_CONFIRM_MIN_MS",
  confirmMaxMs: "NBE_BRIDGE_CONFIRM_MAX_MS",
});

/** The longest window accepted: past this an armed stop outlives the operator's intent. */
export const CONFIRM_MAX_LIMIT_MS = 10_000;

/** The timing itself, or an error naming what is wrong with it. */
export function validateGuardTiming(t: GuardTiming): GuardTiming {
  const { confirmMinMs: min, confirmMaxMs: max } = t;
  if (!Number.isInteger(min) || min < 0) throw new Error(`confirm floor ${min} ms is not a whole number of ms >= 0`);
  if (!Number.isInteger(max) || max <= 0) throw new Error(`confirm window ${max} ms is not a whole number of ms > 0`);
  if (max <= min) throw new Error(`confirm window ${max} ms must be longer than the floor ${min} ms`);
  if (max > CONFIRM_MAX_LIMIT_MS) throw new Error(`confirm window ${max} ms is over the ${CONFIRM_MAX_LIMIT_MS} ms limit`);
  return { confirmMinMs: min, confirmMaxMs: max };
}

function envMs(env: Record<string, string | undefined>, name: string): number | undefined {
  const raw = env[name];
  if (raw === undefined || raw.trim() === "") return undefined;
  if (!/^\d+$/.test(raw.trim())) throw new Error(`${name}=${raw} is not a whole number of ms`);
  return Number(raw.trim());
}

/** The timing from the environment, each value falling back to `base`. */
export function guardTimingFromEnv(
  env: Record<string, string | undefined>,
  base: GuardTiming = DEFAULT_GUARD_TIMING,
): GuardTiming {
  return validateGuardTiming({
    confirmMinMs: envMs(env, GUARD_ENV.confirmMinMs) ?? base.confirmMinMs,
    confirmMaxMs: envMs(env, GUARD_ENV.confirmMaxMs) ?? base.confirmMaxMs,
  });
}

/**
 * - `sent`: not a guarded command; it goes on to the control plane.
 * - `armed`: a guarded key's first press; nothing is sent.
 * - `confirmed`: the second press inside the window; it goes on to send.
 * - `rejected-too-fast`: a second press under the floor (a bounce or a double
 *   fire); nothing is sent and
 *   the key stays armed from its first press.
 * - `expired`: an armed key's window closed with no confirmation (a record of
 *   its own, not a press).
 * - `no-button`: the key maps to no button.
 */
export type GuardDecision = "sent" | "armed" | "confirmed" | "rejected-too-fast" | "expired" | "no-button";

export interface GuardRecord {
  /** Wall-clock time of the press (or of the expiry), ms since the epoch. */
  atMs: number;
  /** `<page>/<bank>/<key>` */
  key: string;
  command: string | null;
  /** Since the previous press of this key, any decision; null for its first press. */
  gapMs: number | null;
  decision: GuardDecision;
  /** For `confirmed` and `rejected-too-fast`: since the press that armed the key. For `expired`: how long it was armed. */
  sinceArmMs?: number;
}

/** One line per record, `key=value` after the time so a script can split it. */
export function formatGuardRecord(r: GuardRecord): string {
  const head = r.decision === "expired" ? "guard" : "press";
  const parts = [
    head,
    new Date(r.atMs).toISOString(),
    r.key,
    r.command ?? "-",
    `gap=${r.gapMs === null ? "-" : `${Math.round(r.gapMs)}ms`}`,
    `decision=${r.decision}`,
  ];
  if (r.sinceArmMs !== undefined) parts.push(`sinceArm=${Math.round(r.sinceArmMs)}ms`);
  return parts.join(" ");
}

export interface ArmedKey {
  key: string;
  command: string;
  /** Wall-clock time of the arming press, ms since the epoch. */
  armedAtMs: number;
  /** Until the window closes. */
  remainingMs: number;
}

/** A change in what is armed, for anything showing a CONFIRM state. */
export interface GuardEvent {
  state: "armed" | "disarmed";
  key: string;
  command: string;
  /** For `disarmed`. */
  reason?: "confirmed" | "expired";
  /** For `armed`: how long the window stays open. */
  remainingMs?: number;
}

export interface GuardClock {
  /** Monotonic ms: the gaps and the window are measured on it. */
  now(): number;
  /** Wall-clock ms since the epoch: the records' timestamps. */
  wallNow(): number;
  setTimer(fn: () => void, ms: number): unknown;
  clearTimer(handle: unknown): void;
}

export const SYSTEM_GUARD_CLOCK: GuardClock = {
  now: () => performance.now(),
  wallNow: () => Date.now(),
  setTimer: (fn, ms) => {
    const h = setTimeout(fn, ms);
    h.unref();
    return h;
  },
  clearTimer: (h) => clearTimeout(h as NodeJS.Timeout),
};

interface Arming {
  command: string;
  at: number;
  atWall: number;
  timer: unknown;
}

export class DeckGuard {
  readonly timing: GuardTiming;
  private readonly lastPress = new Map<string, number>();
  private readonly arming = new Map<string, Arming>();

  constructor(
    timing: GuardTiming,
    private readonly clock: GuardClock,
    private readonly record: (r: GuardRecord) => void,
    private readonly onChange: (e: GuardEvent) => void = () => {},
  ) {
    this.timing = validateGuardTiming(timing);
  }

  /** Decide one press of `key`; `command` is null when the key maps to no button. */
  press(key: string, command: string | null): GuardRecord {
    const t = this.clock.now();
    const atMs = this.clock.wallNow();
    const prev = this.lastPress.get(key);
    this.lastPress.set(key, t);
    const gapMs = prev === undefined ? null : t - prev;
    const out = (decision: GuardDecision, sinceArmMs?: number): GuardRecord => {
      const r: GuardRecord = { atMs, key, command, gapMs, decision };
      if (sinceArmMs !== undefined) r.sinceArmMs = sinceArmMs;
      this.record(r);
      return r;
    };
    if (command === null) return out("no-button");
    if (!GUARDED_COMMANDS.has(command)) return out("sent");

    let a = this.arming.get(key);
    if (a && t - a.at > this.timing.confirmMaxMs) {
      // The window closed and its timer has not run yet (a busy loop): expire it first.
      this.expire(key, a);
      a = undefined;
    }
    if (!a) {
      const timer = this.clock.setTimer(() => {
        const cur = this.arming.get(key);
        if (cur && cur.at === t) this.expire(key, cur);
      }, this.timing.confirmMaxMs + 1);
      this.arming.set(key, { command, at: t, atWall: atMs, timer });
      const r = out("armed");
      this.onChange({ state: "armed", key, command, remainingMs: this.timing.confirmMaxMs });
      return r;
    }
    const since = t - a.at;
    if (since < this.timing.confirmMinMs) return out("rejected-too-fast", since);
    this.clock.clearTimer(a.timer);
    this.arming.delete(key);
    const r = out("confirmed", since);
    this.onChange({ state: "disarmed", key, command: a.command, reason: "confirmed" });
    return r;
  }

  private expire(key: string, a: Arming): void {
    this.clock.clearTimer(a.timer);
    this.arming.delete(key);
    this.record({
      atMs: a.atWall + this.timing.confirmMaxMs,
      key,
      command: a.command,
      gapMs: null,
      decision: "expired",
      sinceArmMs: this.timing.confirmMaxMs,
    });
    this.onChange({ state: "disarmed", key, command: a.command, reason: "expired" });
  }

  /** The keys armed now, each with the time left in its window. */
  armed(): ArmedKey[] {
    const t = this.clock.now();
    const out: ArmedKey[] = [];
    for (const [key, a] of [...this.arming.entries()].sort(([x], [y]) => (x < y ? -1 : x > y ? 1 : 0))) {
      const remainingMs = this.timing.confirmMaxMs - (t - a.at);
      if (remainingMs < 0) continue;
      out.push({ key, command: a.command, armedAtMs: a.atWall, remainingMs: Math.round(remainingMs) });
    }
    return out;
  }

  close(): void {
    for (const a of this.arming.values()) this.clock.clearTimer(a.timer);
    this.arming.clear();
  }
}
