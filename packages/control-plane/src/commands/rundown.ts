//! Section 16.4a — the running order, changed as the show runs (v0.4.46 row 30).
//!
//! `rundown.ts` holds what a change means and `state.ts` the order in force;
//! this is the way in. The render node resolves items by their ids and knows no
//! order, so it hears of a change only when the added items change, and then of
//! the whole set.

import { CpError, ELEMENT_PATCHES_DIRECTIVE, RUNDOWN_ITEMS_DIRECTIVE } from "../protocol.js";
import type { CommandRegistry, DispatchDeps, HandlerCtx, HandlerOutput } from "../dispatch.js";
import type { ControlPlaneState } from "../state.js";
import { adding, asWritten, moved, removing, skipping, type RundownPlan } from "../rundown.js";

export function rundownHandlers(reg: CommandRegistry, _deps: DispatchDeps): void {
  /** Run `change`, and tell the render node if the added items are not what they were. */
  const changing = (state: ControlPlaneState, change: (plan: RundownPlan) => Record<string, unknown> | void): HandlerOutput => {
    state.requirePackage();
    const before = JSON.stringify(state.addedItems());
    const data = change(state.rundownPlan()!) ?? {};
    const added = state.addedItems();
    if (JSON.stringify(added) === before) return { data };
    return { data, extraDirectives: [{ command: RUNDOWN_ITEMS_DIRECTIVE, payload: { added } }] };
  };

  reg.set("rundown.move", {
    forward: false,
    handler: (ctx, payload) =>
      changing(ctx.state, (plan) => {
        const id = String(payload.itemId);
        ctx.state.changeRundown("move", id, moved(plan, id, payload.beforeItemId as string | null));
      }),
  });

  reg.set("rundown.skip", {
    forward: false,
    handler: (ctx, payload) =>
      changing(ctx.state, (plan) => {
        const id = String(payload.itemId);
        const skip = payload.skip as boolean;
        ctx.state.changeRundown(skip ? "skip" : "unskip", id, skipping(plan, id, skip));
      }),
  });

  reg.set("rundown.add", {
    forward: false,
    sends: true,
    handler: (ctx, payload) =>
      changing(ctx.state, (plan) => {
        const { state } = ctx;
        const what = payload.itemId !== undefined ? { itemId: String(payload.itemId) } : { sceneId: String(payload.sceneId) };
        const next = adding(plan, state.itemsAsWritten(), state.pkg!.scenes, what, payload.beforeItemId as string | null, (id) =>
          state.itemIdTaken(id),
        );
        state.changeRundown("add", next.id, next.plan);
        return { itemId: next.id };
      }),
  });

  reg.set("rundown.remove", {
    forward: false,
    sends: true,
    handler: (ctx, payload) =>
      changing(ctx.state, (plan) => {
        const id = String(payload.itemId);
        ctx.state.changeRundown("remove", id, removing(plan, id));
      }),
  });

  // The show as written, in one step; `edit.undo` brings the changes back.
  reg.set("rundown.restore", {
    forward: false,
    sends: true,
    handler: (ctx) => changing(ctx.state, () => ctx.state.changeRundown("restore", null, asWritten(ctx.state.itemsAsWritten()))),
  });

  // The last change by hand, of the running order or of an element. For an
  // element the render node is sent every element's changes, the whole set: a
  // single change has no way to say that a scene's own is gone.
  // Taking a change back is making one, so it asks what the change itself did:
  // a producer may order the show and may not move what is on the air (§16.0).
  const step = (which: "undo" | "redo") => (ctx: HandlerCtx) => {
    if (ctx.state.nextEdit(which)?.elementId != null && ctx.may?.("element.set") !== true) {
      throw new CpError("E_AUTH", `the change to ${which} is of an element, which this role may not change`);
    }
    let ofElement = false;
    const out = changing(ctx.state, () => {
      const { did, itemId, elementId, sceneId } = ctx.state.stepEdit(which);
      ofElement = elementId !== null;
      return { did, itemId, elementId, sceneId };
    });
    return ofElement ? { ...out, extraDirectives: [{ command: ELEMENT_PATCHES_DIRECTIVE, payload: { patches: Object.fromEntries(ctx.state.elementPatches) } }] } : out;
  };
  reg.set("edit.undo", { forward: false, sends: true, handler: step("undo") });
  reg.set("edit.redo", { forward: false, sends: true, handler: step("redo") });
}
