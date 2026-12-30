//! Section 16.10a — routines (v0.4.46 row 72, §13.6): one key that does
//! several things. `routines.ts` runs them, the show's plan keeps them.

import type { CommandRegistry, DispatchDeps, HandlerCtx, HandlerOutput } from "../dispatch.js";
import { CpError, ROUTINE_STEPS_MAX } from "../protocol.js";
import { letsIn, readable, wellBegun, withRoutine, type Routine, type RoutineStep, type RoutineWhen } from "../routines.js";
import type { Edit } from "../state.js";

export function routineHandlers(reg: CommandRegistry, deps: DispatchDeps): void {
  const runner = () => {
    if (deps.routines === undefined) throw new CpError("E_UNSUPPORTED", "this control plane runs no routines");
    return deps.routines;
  };
  /** The routines of the loaded show. */
  const has = (ctx: HandlerCtx): Routine[] => {
    ctx.state.requirePackage();
    return ctx.state.rundownPlan()!.routines;
  };
  const one = (ctx: HandlerCtx, id: unknown): Routine => {
    const r = has(ctx).find((r) => r.id === id);
    if (!r) throw new CpError("E_NOT_FOUND", `the show has no routine ${String(id)}`);
    return r;
  };
  /** Kept with the show, as one change that `edit.undo` takes back. */
  const keep = (ctx: HandlerCtx, did: Edit["did"], routines: Routine[]): void =>
    ctx.state.changeRundown(did, {}, { ...ctx.state.rundownPlan()!, routines });
  /** A show can come from anyone: what a key does is made by hand. */
  const byHand = (ctx: HandlerCtx): void => {
    if (ctx.byRule) throw new CpError("E_AUTH", "a rule may not make a routine");
  };

  reg.set("routine.set", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      byHand(ctx);
      const routines = has(ctx);
      const steps = payload.steps === undefined ? undefined : readable(payload.steps as RoutineStep[]);
      const when = payload.when as RoutineWhen | null | undefined;
      const name = payload.name as string | undefined;
      if (payload.routineId === undefined) {
        const what = { name, steps: steps ?? [], when: when ?? null };
        wellBegun(what);
        const made = withRoutine(routines, what);
        keep(ctx, "routine", made.routines);
        return { data: { routineId: made.id } };
      }
      const was = one(ctx, payload.routineId);
      const now: Routine = { ...was, ...(name !== undefined && { name }), ...(steps && { steps }), ...(when !== undefined && { when }) };
      wellBegun(now);
      keep(ctx, "routine", routines.map((r) => (r === was ? now : r)));
      return { data: { routineId: was.id } };
    },
  });

  reg.set("routine.remove", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      byHand(ctx);
      const was = one(ctx, payload.routineId);
      keep(ctx, "routineOff", has(ctx).filter((r) => r !== was));
      return {};
    },
  });

  reg.set("routine.run", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      const routine = one(ctx, payload.routineId);
      // The rule that begins it was asked when its moment came, and this turn
      // may be a later one: a hold, or the show's end, came before it.
      if (ctx.byRule && (ctx.state.automationHold || ctx.state.showState !== "RUNNING")) throw new CpError("E_FORBIDDEN_STATE", "nothing begins by itself now");
      const r = runner();
      r.mayBegin(routine);
      return { afterBump: () => r.begin(routine, ctx.byRule ? "itself" : "hand") };
    },
  });

  // Without a routineId, every one that runs.
  reg.set("routine.stop", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      if (payload.routineId !== undefined) one(ctx, payload.routineId);
      return { data: { ended: runner().end(payload.routineId === undefined ? {} : { id: String(payload.routineId) }) } };
    },
  });

  // On: what the operator does from now is a routine's steps. Off: they are
  // kept, as a new one or after those of the one that was named.
  reg.set("routine.watch", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      byHand(ctx);
      const routines = has(ctx);
      const r = runner();
      if (payload.on) {
        r.watch(payload.routineId === undefined ? null : one(ctx, payload.routineId).id);
        return {};
      }
      const seen = r.watched();
      if (!seen || seen.steps.length === 0) return { data: { routineId: seen?.routineId ?? null } };
      const was = routines.find((r) => r.id === seen.routineId);
      if (was) {
        // What it may not do by itself is left out, and the rest is kept.
        const more = was.when ? seen.steps.filter((s) => !letsIn(s)) : seen.steps;
        keep(ctx, "routine", routines.map((r) => (r === was ? { ...was, steps: [...was.steps, ...more].slice(0, ROUTINE_STEPS_MAX) } : r)));
        return { data: { routineId: was.id } };
      }
      const made = withRoutine(routines, { steps: seen.steps, when: null });
      keep(ctx, "routine", made.routines);
      return { data: { routineId: made.id } };
    },
  });
}
