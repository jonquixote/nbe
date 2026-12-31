//! SPEC v0.4.46 row 72, §13.6: a routine is one key that does several things,
//! one after the other, and may begin by itself.
//!
//! It is made on the board, by hand from a list or by doing it once while it is
//! watched, and kept with the show (`RundownPlan.routines`). A step is a command
//! the operator could give, and goes the one way every command goes: the same
//! refusals, the same audit. What begins one by itself is a rule of the
//! automation evaluator (`automation.ts`), under the same hold.
//!
//! - A step that is refused ends the routine: what comes after it was meant for
//!   the show as that step would have left it (a scene that could not be put in
//!   the Preview, and the MIX that would have shown it).
//! - What a routine does begins no routine, so two cannot call one another.
//! - Nothing here ends anything: a stop is the operator's hand (`STEPS`).

import { isDeepStrictEqual } from "node:util";
import { z } from "zod";
import type { ActionOutcome, ActionRequest, ParsedRule } from "./automation.js";
import { CommandPayloadSchemas, CpError, ROUTINE_STEPS_MAX, RoutineIdSchema, RoutineNameSchema, RoutineStepSchema, RoutineWhenSchema, WAIT_MAX_MS, type CommandName } from "./protocol.js";

/** What can be a step: what an operator does to the show as it goes. No stop of the show, the stream or a take, nothing that opens a device or says where the show goes, no change of the show's order, and no routine. */
export const STEPS: ReadonlySet<string> = new Set<CommandName>([
  "preview.set",
  "preview.play",
  "view.take",
  "view.cut",
  "view.ftb",
  "element.set",
  "element.toggle",
  "slides.step",
  "graphic.show",
  "graphic.update",
  "graphic.hide",
  "breaking.show",
  "breaking.hide",
  "overlay.show",
  "overlay.hide",
  "ticker.setSource",
  "ticker.override",
  "ticker.clearOverride",
  "ticker.set",
  "captions.set",
  "soundboard.play",
  "soundboard.stop",
  "soundboard.stopAll",
  "audio.bus.set",
  "audio.sceneLevel.set",
  "audio.duck",
  "guest.mute",
  "guest.backstage",
  "guest.message",
  "marker.add",
  "record.start",
]);
export const ROUTINES_MAX = 40;
/** A step's own words and numbers, as JSON: a ticker full of lines and no more. */
const STEP_MAX_CHARS = 8192;

export type RoutineStep = z.infer<typeof RoutineStepSchema>;
export type RoutineWhen = z.infer<typeof RoutineWhenSchema>;
export const RoutineSchema = z
  .object({ id: RoutineIdSchema, name: RoutineNameSchema, steps: z.array(RoutineStepSchema).max(ROUTINE_STEPS_MAX), when: RoutineWhenSchema.nullable() })
  .strict();
export type Routine = z.infer<typeof RoutineSchema>;

/** The steps, each one that can be given as it is; else why not, in a refusal. */
export function readable(steps: readonly RoutineStep[]): RoutineStep[] {
  return steps.map((s, i) => {
    const not = (why: string) => new CpError("E_BAD_PAYLOAD", `step ${i + 1}, ${s.command}: ${why}`);
    if (!STEPS.has(s.command)) throw not("a routine does not do that");
    if (s.payload["held"] !== undefined) throw not("a routine has no hand to hold it with");
    if (JSON.stringify(s.payload).length > STEP_MAX_CHARS) throw not("it says too much");
    const read = CommandPayloadSchemas[s.command as CommandName].safeParse(s.payload);
    if (!read.success) throw not(read.error.issues[0]?.message ?? "it cannot be read");
    return { command: s.command, payload: s.payload, ...(s.afterMs ? { afterMs: s.afterMs } : {}) };
  });
}

/** Whether it lets a guest into the show by voice (v0.4.46 row 92), which only a hand begins. */
export const letsIn = (s: RoutineStep): boolean => s.command === "guest.backstage" && s.payload["backstage"] === false;

/** Refuses one that would begin by itself and let a guest in: it would be refused on the air. */
export function wellBegun(r: Pick<Routine, "steps" | "when">): void {
  const at = r.when ? r.steps.findIndex(letsIn) : -1;
  if (at >= 0) throw new CpError("E_BAD_PAYLOAD", `step ${at + 1}, guest.backstage: a routine that begins by itself lets nobody in`);
}

/** `routines` with one more, its number the lowest that is free: it is the key's, and a deck's. */
export function withRoutine(routines: readonly Routine[], made: Omit<Routine, "id" | "name"> & { name?: string | undefined }): { routines: Routine[]; id: string } {
  if (routines.length >= ROUTINES_MAX) throw new CpError("E_FORBIDDEN_STATE", `the show already has ${ROUTINES_MAX} routines: remove some first`);
  let n = 1;
  while (routines.some((r) => r.id === String(n))) n++;
  const id = String(n);
  const { name, ...rest } = made;
  return { id, routines: [...routines, { id, name: name ?? `Routine ${id}`, ...rest }].sort((a, b) => Number(a.id) - Number(b.id)) };
}

/** The rule a routine that begins by itself is, for the evaluator; null for one that does not. */
export function ruleOf({ id, when }: Routine): ParsedRule | null {
  if (!when || when.off) return null;
  const trigger = ((): ParsedRule["trigger"] => {
    switch (when.kind) {
      case "clock":
        return { kind: "timeOfDay", at: { h: Number(when.at.slice(0, 2)), m: Number(when.at.slice(3)), s: 0 } };
      case "started":
        return { kind: "timer", atMs: when.afterMs };
      case "onAir":
        return { kind: "mediaStart", itemRef: when.itemRef };
      case "ended":
        return { kind: "mediaEnd", itemRef: when.itemRef };
      case "guest":
        return { kind: "guestJoined", ...(when.guestId === undefined ? {} : { guestId: when.guestId }) };
    }
  })();
  return { id: ruleId(id), trigger, conditions: [{ field: "showState", equals: "RUNNING" }], action: { command: "routine.run", payload: { routineId: id } }, enabled: true };
}
export const ruleId = (id: string): string => `routine:${id}`;

/** One that runs: the step it does next, who began it, and when a step that waits is due (Unix ms). */
export interface RoutineNow {
  step: number;
  by: "hand" | "itself";
  untilMs: number | null;
}
/** What is watched: the steps so far, for a new routine or to be added to one. */
export interface Watched {
  routineId: string | null;
  steps: RoutineStep[];
}

/** What the running of routines leaves where a board can read it: of this run, never journaled. */
export interface RoutineDesk {
  running: Map<string, RoutineNow>;
  /** The step each last ended at because it was refused, and why; gone when it is run again. */
  stopped: Map<string, { step: number; why: string }>;
  watching: Watched | null;
}
export const emptyDesk = (): RoutineDesk => ({ running: new Map(), stopped: new Map(), watching: null });

/** A pause shorter than this between two steps is the hand's, not the routine's. */
const PAUSE_FROM_MS = 1000;
/** Commands a hand sends many of as it moves: the last is what was meant. */
const MOVED: ReadonlySet<string> = new Set(["audio.bus.set", "audio.sceneLevel.set", "element.set", "ticker.set"]);
/** A thing's own keys, without what was made of it. */
const sameThing = (a: RoutineStep, b: RoutineStep): boolean => {
  const of = (v: unknown): unknown =>
    v !== null && typeof v === "object" ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, of(x)])) : typeof v === "string" ? v : typeof v;
  return a.command === b.command && isDeepStrictEqual(of(a.payload), of(b.payload));
};

interface RunnerDeps {
  desk: RoutineDesk;
  /** The one command path. */
  execute: (req: ActionRequest) => Promise<ActionOutcome>;
  /** Something of the desk changed. */
  changed: () => void;
  now?: () => number;
}

/** Runs routines, and watches one being done. One per control plane. */
export class Routines {
  private readonly runs = new Map<string, { over: boolean; wake: (() => void) | null }>();
  private lastSeenAt = 0;
  private readonly now: () => number;

  constructor(private readonly deps: RunnerDeps) {
    this.now = deps.now ?? Date.now;
  }

  /** Refuses one that runs, and one with nothing to do. */
  mayBegin(routine: Routine): void {
    if (this.runs.has(routine.id)) throw new CpError("E_FORBIDDEN_STATE", `${routine.name} is running`);
    if (routine.steps.length === 0) throw new CpError("E_FORBIDDEN_STATE", `${routine.name} has nothing to do yet`);
  }

  /** Begin `routine`: its first step goes in its turn after the command that began it. */
  begin(routine: Routine, by: RoutineNow["by"]): void {
    const { desk } = this.deps;
    const run = { over: false, wake: null };
    this.runs.set(routine.id, run);
    desk.stopped.delete(routine.id);
    desk.running.set(routine.id, { step: 0, by, untilMs: null });
    void this.go(routine, by, run);
  }

  private async go(routine: Routine, by: RoutineNow["by"], run: { over: boolean; wake: (() => void) | null }): Promise<void> {
    const { desk, execute, changed } = this.deps;
    for (const [step, s] of routine.steps.entries()) {
      desk.running.set(routine.id, { step, by, untilMs: s.afterMs ? this.now() + s.afterMs : null });
      if (step > 0 || s.afterMs) changed();
      if (s.afterMs) {
        await new Promise<void>((resolve) => {
          const timer = setTimeout(resolve, s.afterMs);
          run.wake = () => {
            clearTimeout(timer);
            resolve();
          };
        });
        run.wake = null;
      }
      if (run.over) return;
      const id = ruleId(routine.id);
      const did = await execute({ command: s.command, payload: s.payload, actor: id, auditEvent: "routine.step", detail: { routineId: routine.id, step: step + 1, by }, cause: { chain: [id] }, begun: by, wanted: () => !run.over });
      if (run.over) return;
      if (!did.ok) {
        desk.stopped.set(routine.id, { step, why: did.message });
        break;
      }
    }
    this.runs.delete(routine.id);
    desk.running.delete(routine.id);
    changed();
  }

  /** End one that runs, or every one, or every one that began by itself; whether there was one. The step that is being done is done. */
  end(which: { id?: string; by?: RoutineNow["by"] } = {}): boolean {
    let any = false;
    for (const [id, run] of [...this.runs]) {
      if ((which.id ?? id) !== id || (which.by ?? this.deps.desk.running.get(id)?.by) !== this.deps.desk.running.get(id)?.by) continue;
      any = run.over = true;
      run.wake?.();
      this.runs.delete(id);
      this.deps.desk.running.delete(id);
    }
    return any;
  }

  /** The show has gone, and with it all of this. */
  clear(): void {
    this.end();
    this.deps.desk.stopped.clear();
    this.deps.desk.watching = null;
  }

  watch(routineId: string | null): void {
    this.deps.desk.watching = { routineId, steps: [] };
    this.lastSeenAt = this.now();
  }

  /** Watched no more; what was seen. */
  watched(): Watched | null {
    const seen = this.deps.desk.watching;
    this.deps.desk.watching = null;
    return seen;
  }

  /** The operator did this: a step, if one is being watched for and it can be one. */
  saw(command: string, payload: Record<string, unknown>): void {
    const { watching } = this.deps.desk;
    if (!watching || !STEPS.has(command) || payload["held"] !== undefined || watching.steps.length >= ROUTINE_STEPS_MAX) return;
    const pause = this.now() - this.lastSeenAt;
    this.lastSeenAt = this.now();
    const last = watching.steps.at(-1);
    const step: RoutineStep = { command, payload };
    if (last && pause < PAUSE_FROM_MS && MOVED.has(command) && sameThing(last, step)) {
      last.payload = payload;
    } else {
      // To the half second: a hand is no more exact than that.
      const afterMs = last && pause >= PAUSE_FROM_MS ? Math.min(WAIT_MAX_MS, Math.round(pause / 500) * 500) : 0;
      watching.steps.push({ ...step, ...(afterMs ? { afterMs } : {}) });
    }
    this.deps.changed();
  }
}
