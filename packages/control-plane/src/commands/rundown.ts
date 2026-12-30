//! Section 16.4a — the running order, changed as the show runs (v0.4.46 row 30).
//!
//! `rundown.ts` holds what a change means and `state.ts` the order in force;
//! this is the way in. The render node resolves items by their ids and knows no
//! order, so it hears of a change only when the added items, a graphic given to
//! an item, the files put into the show or a scene that is not as written
//! change, and then of the whole set.

import { CpError, ELEMENT_PATCHES_DIRECTIVE, RUNDOWN_ITEMS_DIRECTIVE, type AskedElement, type AskedSlides } from "../protocol.js";
import type { CommandRegistry, DispatchDeps, HandlerCtx, HandlerOutput } from "../dispatch.js";
import { scenePatchKey, type ControlPlaneState, type Edit } from "../state.js";
import { asked, asWas, elementsOf, nestingFault, sceneIdFor, sceneNow, slidesIn, stayingPut, whatChanged, type Look, type ShowScene, type SlidesChange, type Source, type Wanted } from "../scenes.js";
import { mediaKind, mustBeInFolder } from "../media.js";
import { has, sameWay, type Switch, type SwitchKind } from "../transitions.js";
import { adding, asWritten, moved, removing, skipping, withFound, withGraphic, withMedia, withNewScene, withoutGraphic, withScene, withSwitch, type RundownPlan, type SceneGraphic } from "../rundown.js";

export function rundownHandlers(reg: CommandRegistry, _deps: DispatchDeps): void {
  /** What the render node is sent: the added items, the items' graphics, the files put into the show and the scenes that are not as written, each the whole set. */
  const forEngine = (state: ControlPlaneState) => ({ added: state.addedItems(), graphics: state.sceneGraphics(), media: state.addedMedia(), scenes: state.changedScenes() });

  /** What each scene has in it, as `plan` has them. */
  const lookingAt = (state: ControlPlaneState, plan: RundownPlan): Look => (id) => {
    const scene = sceneNow(plan.scenes, state.writtenScenes(), id);
    return scene && elementsOf(scene, state.writtenScenes());
  };
  /** Refuses a plan whose scenes cannot be in one another as they are (v0.4.46 row 60; SPEC §7.7). */
  const mustNest = (state: ControlPlaneState, plan: RundownPlan): RundownPlan => {
    const written = state.writtenScenes();
    const fault = nestingFault([...written.keys(), ...plan.scenes.map((s) => s.id)], lookingAt(state, plan));
    if (!fault) return plan;
    const name = plan.scenes.find((s) => s.id === fault.sceneId)?.name ?? written.get(fault.sceneId)?.name ?? fault.sceneId;
    throw fault.is === "circle"
      ? new CpError("E_BAD_PAYLOAD", `${name} would be in itself`)
      : new CpError("E_FORBIDDEN_STATE", fault.is === "deep" ? `${name} would have scenes in one another more than four deep` : `${name} would have more than eight scenes and groups in it`);
  };

  /**
   * Run `change`, which puts `next` in force, and tell the render node if what
   * it knows of the running order is not what it was. A graphic of the item on
   * the View, or of the one a transition is taking off it, is on air, and so is
   * what is in its scene, and a file found for one that was missing, there or
   * in an overlay. To change one takes the right to put one there: a producer
   * may ready a scene and may not touch the picture (§16.0).
   */
  const changing = (ctx: HandlerCtx, next: RundownPlan, change: () => Record<string, unknown> | void): HandlerOutput => {
    const { state } = ctx;
    const onAir = state.itemsOnAir();
    const graphics = (plan: RundownPlan) => JSON.stringify(plan.graphics.filter((g) => onAir.includes(g.itemId)));
    const elements = (plan: RundownPlan) => JSON.stringify(state.scenesOnAir(lookingAt(state, plan)).map((id) => [id, sceneNow(plan.scenes, state.writtenScenes(), id)?.elements]));
    const was = state.rundownPlan()!;
    // One that is found comes into a picture that is on the air. One that goes
    // may be heard, or be the clip of a transition, with nothing showing it.
    const seen = state.filesOnAir();
    const not = (a: RundownPlan, b: RundownPlan) => a.found.filter((f) => !b.found.some((o) => o.id === f.id && o.file === f.file));
    const onTheAir = not(next, was).some((f) => seen.includes(f.id)) || (state.showState === "RUNNING" && not(was, next).length > 0);
    if (onTheAir && ctx.may?.("element.set") !== true) throw new CpError("E_AUTH", "it may be on the air: this role may not change what is");
    if ((graphics(next) !== graphics(was) && ctx.may?.("graphic.show") !== true) || (elements(next) !== elements(was) && ctx.may?.("element.set") !== true)) {
      throw new CpError("E_AUTH", `${onAir.join(" and ")} on the View: this role may not change what is on the air`.trim());
    }
    // A routine acts as the operator, by itself too: none comes back by a rule, or by the hand of who may not make one.
    if (JSON.stringify(next.routines) !== JSON.stringify(was.routines) && (ctx.byRule === true || ctx.may?.("routine.set") !== true)) throw new CpError("E_AUTH", "it is a routine, which this role may not make");
    const patches = () => Object.fromEntries(state.elementPatches);
    const before = JSON.stringify(forEngine(state));
    const beforePatches = JSON.stringify(patches());
    // v0.4.46 row 78: nobody sees the Preview but the operator, so what is in
    // it may leave; another scene is there in the same moment, or none.
    const leaves = state.leavesPreview(next) && ctx.may?.("preview.set") === true;
    state.mustKeepOnAir(next, leaves ? "may leave" : "stays");
    const preview = leaves ? { preview: state.leavePreview(next) } : {};
    const data = change() ?? {};
    const now = forEngine(state);
    // For an element the render node is sent every element's changes, the
    // whole set: a single change has no way to say that a scene's own is gone.
    const elementPatches = JSON.stringify(patches()) === beforePatches ? undefined : patches();
    if (JSON.stringify(now) !== before) return { data, extraDirectives: [{ command: RUNDOWN_ITEMS_DIRECTIVE, payload: { ...now, ...(elementPatches && { elementPatches }), ...preview } }] };
    return elementPatches ? { data, extraDirectives: [{ command: ELEMENT_PATCHES_DIRECTIVE, payload: { patches: elementPatches } }] } : { data };
  };
  /** A step that changes elements by hand, in whatever scene, is refused to a role that may not do that itself (§16.0). */
  const mayChangeElements = (ctx: HandlerCtx, what: string): void => {
    if (ctx.may?.("element.set") !== true) throw new CpError("E_AUTH", `${what}, which this role may not change`);
  };
  /** The plan in force, of a loaded show. */
  const planOf = (state: ControlPlaneState): RundownPlan => {
    state.requirePackage();
    return state.rundownPlan()!;
  };
  /** Put `next` in force as one change by hand. */
  const put = (ctx: HandlerCtx, did: Edit["did"], itemId: string | null, next: RundownPlan, data?: Record<string, unknown>): HandlerOutput =>
    changing(ctx, next, () => {
      ctx.state.changeRundown(did, itemId === null ? {} : { itemId }, next);
      return data;
    });
  /** Refuses a file that the show's media folder does not have. */
  const mustHaveFile = (state: ControlPlaneState, file: string): void => {
    const folder = state.mediaFolder();
    if (folder === null) throw new CpError("E_FORBIDDEN_STATE", "this control plane keeps no media folder");
    mustBeInFolder(folder, file);
  };
  /** With `file` of the show's media folder put into the show, and the id it has there. */
  const withFile = (state: ControlPlaneState, plan: RundownPlan, file: string, name: string) => {
    mustHaveFile(state, file);
    return withMedia(plan, state.declared(), file, name);
  };
  /** What a command asks to be in a scene, `now` being what is in it; and the plan with the files among it. */
  const elementsAsked = (state: ControlPlaneState, given: unknown, now?: ShowScene, from = state.rundownPlan()!) => {
    let plan = from;
    // A slideshow's pictures by their ids, each once; one it has already may be on its way, or gone.
    const slides = ({ pictures, ...given }: AskedSlides, has: readonly string[] = []): SlidesChange => {
      const way = given as SlidesChange; // as JSON has it: a key that is there says something
      if (!pictures) return way;
      const ids = pictures.map((p) => {
        if ("assetId" in p) {
          if (!has.includes(p.assetId)) state.requirePicture(p.assetId);
          return p.assetId;
        }
        if (mediaKind(p.file) !== "image") throw new CpError("E_BAD_PAYLOAD", "a slideshow shows pictures, and nothing else");
        const put = withFile(state, plan, p.file, p.name);
        plan = put.plan;
        return put.sceneId;
      });
      return { ...way, assetIds: [...new Set(ids)] };
    };
    const want = (given as AskedElement[]).map((w): Wanted => {
      if ("slides" in w && w.slides !== undefined) {
        if (!("id" in w)) {
          const made = slides(w.slides);
          return { ...w, slides: { ...made, assetIds: made.assetIds! } };
        }
        const e = now?.elements.find((e) => e.id === w.id);
        return { ...w, slides: slides(w.slides, e && slidesIn(e, state.writtenScenes())?.assetIds) };
      }
      if ("source" in w && w.source.kind === "media") state.requireThere(w.source.id);
      if (!("file" in w)) return w as Wanted;
      const put = withFile(state, plan, w.file, w.name);
      plan = put.plan;
      const { file: _, name: __, ...as } = w;
      return { ...as, source: { kind: "media", id: put.sceneId } };
    });
    const media = (id: string): Source | null => {
      const put = plan.media.find((m) => m.id === id);
      return put ? { kind: "media", id, ...(put.kind === "chart" && { own: "chart" }) } : state.ownMedia(id);
    };
    const isVideo = ({ kind, id, own }: Source): boolean => kind === "media" && (own ? own === "clip" || own === "loop" : plan.media.find((m) => m.id === id)?.kind === "video");
    return { plan, elements: asked(want, now, plan.scenes, state.writtenScenes(), media, isVideo) };
  };
  /** A graphic as a command carries it: from a template of the loaded show. */
  const graphicOf = (state: ControlPlaneState, given: Record<string, unknown>): Omit<SceneGraphic, "itemId"> => {
    const templateId = String(given.templateId);
    if (!state.requirePackage().templates.has(templateId)) throw new CpError("E_NOT_FOUND", `no such template: ${templateId}`);
    return { templateId, fields: given.fields as Record<string, unknown>, seconds: (given.seconds as number | undefined) ?? null };
  };

  /** With a scene of the operator's making (v0.4.46 row 37), and its id. */
  const withMade = (state: ControlPlaneState, plan: RundownPlan, name: string, elements: unknown) => {
    const asked = elementsAsked(state, elements, undefined, plan);
    const sceneId = sceneIdFor(name, (id) => state.sceneIdTaken(id) || asked.plan.scenes.some((s) => s.id === id));
    return { sceneId, plan: withNewScene(asked.plan, { id: sceneId, name, made: true, elements: asked.elements }) };
  };
  /** With another airing in front of `before` (null: at the end). */
  const withAiring = (state: ControlPlaneState, plan: RundownPlan, what: { itemId: string } | { sceneId: string }, before: string | null, graphic: unknown) => {
    const has = (id: string) => state.pkg!.scenes.has(id) || plan.media.some((m) => m.id === id) || plan.scenes.some((s) => s.id === id);
    return adding(plan, state.itemsAsWritten(), { has }, what, before, (id) => state.itemIdTaken(id), graphic === undefined ? undefined : graphicOf(state, graphic as Record<string, unknown>));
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
      const before = payload.beforeItemId as string | null;
      let plan = planOf(state);
      // v0.4.46 row 68: a story's scenes, in one step.
      if (payload.scenes !== undefined) {
        const itemIds = (payload.scenes as Array<{ sceneId: string; graphic?: unknown } | { name: string; elements: unknown; graphic?: unknown }>).map((s) => {
          const made = "sceneId" in s ? { plan, sceneId: s.sceneId } : withMade(state, plan, s.name, s.elements);
          const next = withAiring(state, made.plan, { sceneId: made.sceneId }, before, s.graphic);
          plan = next.plan;
          return next.id;
        });
        return put(ctx, "story", itemIds[0]!, mustNest(state, plan), { itemId: itemIds[0], itemIds });
      }
      let what = payload.itemId !== undefined ? { itemId: String(payload.itemId) } : { sceneId: String(payload.sceneId) };
      if (payload.file !== undefined) {
        const added = withFile(state, plan, String(payload.file), String(payload.name));
        plan = added.plan;
        what = { sceneId: added.sceneId };
      }
      // v0.4.46 row 37: a scene of the operator's own making.
      if (payload.scene !== undefined) {
        const { name, elements } = payload.scene as { name: string; elements: unknown };
        const made = withMade(state, plan, name, elements);
        plan = made.plan;
        what = { sceneId: made.sceneId };
      }
      const next = withAiring(state, plan, what, before, payload.graphic);
      return put(ctx, "add", next.id, mustNest(state, next.plan), { itemId: next.id });
    },
  });

  // v0.4.46 row 37: what is in a scene, in what order, and its name.
  reg.set("scene.set", {
    forward: false,
    sends: true,
    handler: (ctx, payload) => {
      const { state } = ctx;
      const now = planOf(state);
      const sceneId = String(payload.sceneId);
      state.requireScene(sceneId);
      const was = state.sceneAsList(sceneId)!;
      const scenes = state.writtenScenes();
      const { plan, elements } = payload.elements === undefined ? { plan: now, elements: was.elements } : elementsAsked(state, payload.elements, was);
      const scene: ShowScene = {
        ...was,
        ...(payload.name === undefined ? {} : { name: String(payload.name) }),
        elements,
      };
      const next = mustNest(state, withScene(plan, scene, asWas(scene, scenes), state.writtenScenes()));
      const { did, elementId } = whatChanged(was, scene, scenes);
      // What goes into a group or out of one stays where it is seen, and
      // nothing is left of a group that is no more.
      const airs = state.sceneElementsView(sceneId);
      const after = elementsOf(scene, scenes);
      const own = (id: string) => state.elementPatches.get(scenePatchKey(sceneId, id));
      const moved = [...stayingPut(airs, after)].map(([id, transform]) => [scenePatchKey(sceneId, id), { ...own(id), transform }] as const);
      const gone = airs.filter((e) => e.kind === "group" && own(e.id) && !after.some((a) => a.id === e.id)).map((e) => [scenePatchKey(sceneId, e.id), null] as const);
      return changing(ctx, next, () => {
        state.changeRundown(did, { sceneId, ...(elementId === undefined ? {} : { elementId }) }, next, [...moved, ...gone]);
        return { sceneId, elements: scene.elements.map((e) => e.id) };
      });
    },
  });

  // v0.4.46 row 44: a file in the place of each one the package is without.
  reg.set("asset.set", {
    forward: false,
    sends: true,
    handler: (ctx, payload) => {
      const { state } = ctx;
      const plan = planOf(state);
      const files = (payload.files as Array<{ assetId: string; file: string; name: string }>).map(({ assetId, file, name }) => {
        const gone = state.pkg!.missing?.get(assetId);
        if (!gone) throw new CpError("E_NOT_FOUND", `the show is not without ${assetId}`);
        // What stands in is decoded as any file is, and is seen whole: over a picture it would hide it.
        if (gone.kind === "alphaVideo") throw new CpError("E_FORBIDDEN_STATE", `${gone.source} is a see-through video: put it back in the show's folder and open the show again`);
        const kind = mediaKind(file);
        if ((gone.kind === "audio") !== (kind === "audio")) throw new CpError("E_BAD_PAYLOAD", gone.kind === "audio" ? `${gone.source} is a sound: choose a sound` : `${gone.source} is not a sound: choose a video or a picture`);
        if ((gone.kind === "chart") !== (kind === "chart")) throw new CpError("E_BAD_PAYLOAD", gone.kind === "chart" ? `${gone.source} is a chart: choose a .json or a .csv` : `${gone.source} is not a chart: choose a video or a picture`);
        mustHaveFile(state, file);
        return { id: assetId, file, name, kind };
      });
      return put(ctx, "find", null, withFound(plan, files));
    },
  });

  reg.set("rundown.remove", {
    forward: false,
    sends: true,
    handler: (ctx, payload) => {
      const id = String(payload.itemId);
      return put(ctx, "remove", id, removing(planOf(ctx.state), id, ctx.state.writtenScenes()));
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

  // v0.4.46 row 61: how the board's key of a transition goes.
  reg.set("transition.set", {
    forward: false,
    sends: true,
    handler: (ctx, payload) => {
      const { state } = ctx;
      const { kind, picture, ...given } = payload as Switch & { kind: SwitchKind; picture?: { assetId: string } | { file: string; name: string } };
      let plan = planOf(state);
      if (picture === undefined && Object.keys(given).length === 0) return put(ctx, "transition", null, withSwitch(plan, kind, null, state.writtenScenes()));
      const not = [...Object.keys(given), ...(picture ? ["matteAssetId"] : [])].find((field) => !has(kind, field));
      if (not) throw new CpError("E_BAD_PAYLOAD", `a ${kind} has no ${not === "matteAssetId" ? "picture" : not}`);
      if (picture && given.shape !== undefined) throw new CpError("E_BAD_PAYLOAD", "a wipe goes by a shape or by a picture, not both");
      const { matteAssetId: was, ...now } = plan.switches[kind] ?? state.writtenSwitch(kind);
      let matteAssetId = given.shape === undefined ? was : undefined;
      if (picture && "file" in picture) {
        if (mediaKind(picture.file) !== "image") throw new CpError("E_BAD_PAYLOAD", "a wipe goes by a picture, and by nothing else");
        const added = withFile(state, plan, picture.file, picture.name);
        plan = added.plan;
        matteAssetId = added.sceneId;
      } else if (picture) {
        state.requirePicture(picture.assetId);
        matteAssetId = picture.assetId;
      }
      const way: Switch = { ...now, ...given, ...(matteAssetId === undefined ? {} : { matteAssetId }) };
      const written = sameWay(kind, state.requirePackage().houseRate, way, state.writtenSwitch(kind));
      return put(ctx, "transition", null, withSwitch(plan, kind, written ? null : way, state.writtenScenes()));
    },
  });

  // The show as written, in one step; `edit.undo` brings the changes back.
  reg.set("rundown.restore", {
    forward: false,
    sends: true,
    handler: (ctx) => {
      if (Object.keys(planOf(ctx.state).patches).length > 0) mayChangeElements(ctx, "the show as written has its elements as written");
      return put(ctx, "restore", null, asWritten(ctx.state.itemsAsWritten(), planOf(ctx.state)));
    },
  });

  // The last change by hand, of the running order, a scene or an element.
  // Taking a change back is making one, so it asks what the change itself did:
  // a producer may order the show and may not move what is on the air (§16.0).
  const step = (which: "undo" | "redo") => (ctx: HandlerCtx) => {
    const { state } = ctx;
    const plan = planOf(state);
    const edit = state.nextEdit(which);
    if (edit?.before.patches ?? edit?.after.patches) mayChangeElements(ctx, `the change to ${which} is of an element`);
    const side = which === "undo" ? edit?.before : edit?.after;
    return changing(ctx, side?.plan ?? plan, () => {
      const { did, itemId, elementId, sceneId } = state.stepEdit(which);
      return { did, itemId, elementId, sceneId };
    });
  };
  reg.set("edit.undo", { forward: false, sends: true, handler: step("undo") });
  reg.set("edit.redo", { forward: false, sends: true, handler: step("redo") });
}
