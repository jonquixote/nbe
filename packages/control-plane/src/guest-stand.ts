//! Where a guest stands, told to their own page (SPEC v0.4.46 row 93).
//!
//! The page asks `GET …/guest/<id>/stand?was=<tag>` with its link and is
//! answered at once when what it knows (`was`) is not so any more; else its
//! question waits here until that changes, or for `STAND_HOLD_MS`, and it asks
//! again. A question held open gets through what an event stream does not: a
//! tunnel that keeps an answer until it is whole.
//!
//! A guest is told of themselves alone: not what else is in the show, who else
//! is here, or what comes when.

import { createHash } from "node:crypto";

export interface Stand {
  /** The viewers see them. */
  air: boolean;
  /** They are in the Preview: what comes next, if the operator takes it. */
  next: boolean;
  /** The viewers and the other guests hear them. */
  heard: boolean;
  /** The show has muted them. */
  muted: boolean;
  /** The operator talks to them, and the viewers do not hear that. */
  talk: boolean;
  /** They are being recorded (v0.4.46 row 94). */
  recorded: boolean;
  /** What the operator wrote to them. */
  message: string | null;
}

/** Longer than most things take to change, shorter than what gives up on a silent answer. */
export const STAND_HOLD_MS = 25_000;
/** Questions of one guest's held at once: a page has one, and one more as it reloads. */
const HELD_MAX = 4;

export function tagOf(stand: Stand): string {
  return createHash("sha256").update(JSON.stringify(stand)).digest("base64url").slice(0, 12);
}

interface Held {
  was: string | null;
  over(): boolean;
  answer(): void;
}

export class StandWatch {
  private readonly held = new Map<string, Held[]>();

  constructor(
    private readonly standOf: (guestId: string) => Stand,
    private readonly holdMs: number = STAND_HOLD_MS,
  ) {}

  /**
   * Answers when it is not as `was` says, or after a while as it is. `gone`: whoever asked no longer waits.
   * `over`: whether their call is; one who stood nowhere stands no differently once dropped, and is told all the same.
   */
  ask(guestId: string, was: string | null, gone: (then: () => void) => void, over: () => boolean = () => false): Promise<Stand & { tag: string }> {
    const now = (): Stand & { tag: string } => {
      const stand = this.standOf(guestId);
      return { ...stand, tag: tagOf(stand) };
    };
    const first = now();
    if (first.tag !== was) return Promise.resolve(first);
    return new Promise((resolve) => {
      const of = this.held.get(guestId) ?? [];
      const one: Held = {
        was,
        over,
        answer: () => {
          clearTimeout(timer);
          const at = of.indexOf(one);
          if (at < 0) return;
          of.splice(at, 1);
          if (of.length === 0) this.held.delete(guestId);
          resolve(now());
        },
      };
      const timer = setTimeout(one.answer, this.holdMs);
      timer.unref();
      of.push(one);
      this.held.set(guestId, of);
      if (of.length > HELD_MAX) of[0]!.answer();
      gone(one.answer);
    });
  }

  /** The show has changed: whoever stands elsewhere now, or whose call is over, is told. */
  changed(): void {
    for (const [guestId, of] of [...this.held]) {
      const tag = tagOf(this.standOf(guestId));
      for (const one of [...of]) if (one.was !== tag || one.over()) one.answer();
    }
  }
}
