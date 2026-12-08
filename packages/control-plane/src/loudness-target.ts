//! The loudness target in force (SPEC v0.4.39): chosen by the engine at
//! `show.load` from the show's override, profile or the default, and never
//! changed mid-show. The control plane audits each change it sees on the
//! tick (`audio.loudnessTarget`), and the target's clearing when the show is
//! unloaded.

import type { AutoLevelLine } from "./protocol.js";

/** What the audit records as the target in force; null with no show. */
export interface LoudnessTargetInForce {
  targetLufs: number;
  profile: string | null;
  targetSource: string;
}

function inForce(line: AutoLevelLine | undefined): LoudnessTargetInForce | null {
  if (line === undefined || line.targetSource === undefined || line.targetSource === "none") return null;
  return { targetLufs: line.targetLufs, profile: line.profile ?? null, targetSource: line.targetSource };
}

function same(a: LoudnessTargetInForce | null, b: LoudnessTargetInForce | null): boolean {
  if (a === null || b === null) return a === b;
  return a.targetLufs === b.targetLufs && a.profile === b.profile && a.targetSource === b.targetSource;
}

/** One line for logs and audit reasons: `-16 LUFS (streaming-16, default, not measured)`. */
export function describeTarget(t: LoudnessTargetInForce | null): string {
  if (t === null) return "none (no show loaded)";
  const why = t.targetSource === "default" ? "default, not measured" : t.targetSource;
  return `${t.targetLufs} LUFS (${t.profile === null ? why : `${t.profile}, ${why}`})`;
}

/**
 * Watches the tick for a change of target. `observe` is given whether a show
 * is loaded and applied by the engine, and the engine's auto-level line; it
 * returns the change once, or null.
 */
export class LoudnessTargetWatch {
  private last: LoudnessTargetInForce | null = null;

  observe(loaded: boolean, line: AutoLevelLine | undefined): { from: LoudnessTargetInForce | null; to: LoudnessTargetInForce | null } | null {
    const now = loaded ? inForce(line) : null;
    if (same(now, this.last)) return null;
    const change = { from: this.last, to: now };
    this.last = now;
    return change;
  }
}
