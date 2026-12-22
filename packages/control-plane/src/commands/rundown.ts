//! Section 16.4a — the running order, changed as the show runs (v0.4.46 row 30).
//!
//! `rundown.ts` holds what a change means and `state.ts` the order in force;
//! this is the way in. The render node resolves items by their ids and knows no
//! order, so it hears of a change only when the added items, a graphic given to
//! an item or the files put into the show change, and then of the whole set.

import { CpError, ELEMENT_PATCHES_DIRECTIVE, RUNDOWN_ITEMS_DIRECTIVE } from "../protocol.js";
import type { CommandRegistry, DispatchDeps, HandlerCtx, HandlerOutput } from "../dispatch.js";
import type { ControlPlaneState, Edit } from "../state.js";
import { mustBeInFolder } from "../media.js";
import { adding, asWritten, moved, removing, skipping, withGraphic, withMedia, withoutGraphic, type RundownPlan, type SceneGraphic } from "../rundown.js";

export function rundownHandlers(reg: CommandRegistry, _deps: DispatchDeps): void {
  /** What the render node is sent: the added items, the items' graphics and the files put into the show, each the whole set. */
  const forEngine = (state: ControlPlaneState) => ({ added: state.addedItems(), graphics: state.sceneGraphics(), media: state.addedMedia() });

  /**
   * Run `change`, which puts `next` in force, and tell the render node if what
   * it knows of the running order is not what it was. A graphic of the item on
   * the View, or of the one a transition is taking off it, is on air, so to
   * change one takes the right to put one there: a producer may ready a scene
   * and may not touch the picture (§16.0).
   */
  const changing = (ctx: HandlerCtx, next: RundownPlan, change: () => Record<string, unknown> | void): HandlerOutput => {
    const { state } = ctx;
    const onAir = state.itemsOnAir();
    const airing = (plan: RundownPlan) => JSON.stringify(plan.graphics.filter((g) => onAir.includes(g.itemId)));
    if (airing(next) !== airing(state.rundownPlan()!) && ctx.may?.("graphic.show") !== true) {
      throw new CpError("E_AUTH", `${onAir.join(" and ")} on the View: this role may not change what is on the air`);
    }
    const before = JSON.stringify(forEngine(state));
    const data = change() ?? {};
    const now = forEngine(state);
    if (JSON.stringify(now) === before) return { data };
    return { data, extraDirectives: [{ command: RUNDOWN_ITEMS_DIRECTIVE, payload: now }] };
  };
  /** The plan in force, of a loaded show. */
  const planOf = (state: ControlPlaneState): RundownPlan => {
    state.requirePackage();
    return state.rundownPlan()!;
  };
  /** Put `next` in force as one change by hand. */
  const put = (ctx: HandlerCtx, did: Edit["did"], itemId: string | null, next: RundownPlan, data?: Record<string, unknown>): HandlerOutput =>
    changing(ctx, next, () => {
      ctx.state.changeRundown(did, itemId, next);
      return data;
    });
  /** A graphic as a command carries it: from a template of the loaded show. */
  const graphicOf = (state: ControlPlaneState, given: Record<string, unknown>): Omit<SceneGraphic, "itemId"> => {
    const templateId = String(given.templateId);
    if (!state.requirePackage().templates.has(templateId)) throw new CpError("E_NOT_FOUND", `no such template: ${templateId}`);
    return { templateId, fields: given.fields as Record<string, unknown>, seconds: (given.seconds as number | undefined) ?? null };
  };

  reg.set("rundown.move", {
    forward: false,
    handler: (ctx, payload) => {
      const id = String(payload.itemId);
      return put(ctx, "move", id, moved(planOf(ctx.state), id, payload.beforeItemId as string | null));
    },
  });

  reg.set("rundown.skip", {
    forward: false,
    handler: (ctx, payload) => {
      const id = String(payload.itemId);
      const skip = payload.skip as boolean;
      return put(ctx, skip ? "skip" : "unskip", id, skipping(planOf(ctx.state), id, skip));
    },
  });

  reg.set("rundown.add", {
    forward: false,
    sends: true,
    handler: (ctx, payload) => {
      const { state } = ctx;
      let plan = planOf(state);
      let what = payload.itemId !== undefined ? { itemId: String(payload.itemId) } : { sceneId: String(payload.sceneId) };
      if (payload.file !== undefined) {
        const file = String(payload.file);
        const folder = state.mediaFolder();
        if (folder === null) throw new CpError("E_FORBIDDEN_STATE", "this control plane keeps no media folder");
        mustBeInFolder(folder, file);
        const added = withMedia(plan, state.declared(), file, String(payload.name));
        plan = added.plan;
        what = { sceneId: added.sceneId };
      }
      const graphic = payload.graphic === undefined ? undefined : graphicOf(state, payload.graphic as Record<string, unknown>);
      const next = adding(plan, state.itemsAsWritten(), { has: (id) => state.pkg!.scenes.has(id) || plan.media.some((m) => m.id === id) }, what, payload.beforeItemId as string | null, (id) => state.itemIdTaken(id), graphic);
      return put(ctx, "add", next.id, next.plan, { itemId: next.id });
    },
  });

  reg.set("rundown.remove", {
    forward: false,
    sends: true,
    handler: (ctx, payload) => {
      const id = String(payload.itemId);
      return put(ctx, "remove", id, removing(planOf(ctx.state), id));
    },
  });

  // v0.4.46 row 34: a graphic that comes in with an item and goes with it.
  reg.set("rundown.graphic", {
    forward: false,
    sends: true,
    handler: (ctx, payload) => {
      const id = String(payload.itemId);
      const plan = planOf(ctx.state);
      return payload.fields === null
        ? put(ctx, "graphicOff", id, withoutGraphic(plan, id, String(payload.templateId)))
        : put(ctx, "graphic", id, withGraphic(plan, { ...graphicOf(ctx.state, payload), itemId: id }));
    },
  });

  // The show as written, in one step; `edit.undo` brings the changes back.
  reg.set("rundown.restore", {
    forward: false,
    sends: true,
    handler: (ctx) => {
      planOf(ctx.state);
      return put(ctx, "restore", null, asWritten(ctx.state.itemsAsWritten()));
    },
  });

  // The last change by hand, of the running order or of an element. For an
  // element the render node is sent every element's changes, the whole set: a
  // single change has no way to say that a scene's own is gone.
  // Taking a change back is making one, so it asks what the change itself did:
  // a producer may order the show and may not move what is on the air (§16.0).
  const step = (which: "undo" | "redo") => (ctx: HandlerCtx) => {
    const { state } = ctx;
    const plan = planOf(state);
    const edit = state.nextEdit(which);
    if (edit?.elementId != null && ctx.may?.("element.set") !== true) {
      throw new CpError("E_AUTH", `the change to ${which} is of an element, which this role may not change`);
    }
    const side = which === "undo" ? edit?.before : edit?.after;
    const out = changing(ctx, side && "plan" in side ? side.plan : plan, () => {
      const { did, itemId, elementId, sceneId } = state.stepEdit(which);
      return { did, itemId, elementId, sceneId };
    });
    return edit?.elementId != null ? { ...out, extraDirectives: [{ command: ELEMENT_PATCHES_DIRECTIVE, payload: { patches: Object.fromEntries(state.elementPatches) } }] } : out;
  };
  reg.set("edit.undo", { forward: false, sends: true, handler: step("undo") });
  reg.set("edit.redo", { forward: false, sends: true, handler: step("redo") });
}
