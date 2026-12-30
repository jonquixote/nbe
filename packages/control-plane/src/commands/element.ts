//! Section 16.5 — element/graphic commands.

import { CpError, ElementPatchSchema, type ChromaKey, type Crop, type Effects, type ElementPatch, type Entrance } from "../protocol.js";
import { BOX_FIXED_KINDS } from "../package.js";
import type { CommandRegistry, DispatchDeps, HandlerCtx, HandlerOutput } from "../dispatch.js";
import { cropOf, type ControlPlaneState } from "../state.js";

/**
 * An element command's `scope` (SPEC v0.4.46 row 22): a scene of the loaded
 * show that declares the element, or, absent, every element with the id.
 * The element itself is checked first (E_NOT_FOUND by id).
 */
function sceneScope(state: ControlPlaneState, elementId: string, scope: unknown): string | undefined {
  if (scope === undefined) return undefined;
  const sceneId = String(scope);
  if (!state.requirePackage().scenes.has(sceneId)) {
    throw new CpError("E_NOT_FOUND", `element ${elementId}: no scene ${sceneId} in the loaded show (a scope names a scene). Nothing changed`);
  }
  if (!state.sceneDeclares(sceneId, elementId)) {
    throw new CpError("E_NOT_FOUND", `element ${elementId}: scene ${sceneId} declares no element ${elementId}. Nothing changed`);
  }
  return sceneId;
}

/** Change an element; by a hand, so that `edit.undo` takes it back (v0.4.46 row 33). */
function change(ctx: HandlerCtx, elementId: string, patch: ElementPatch, scope: string | undefined): void {
  if (ctx.byRule) ctx.state.patchElement(elementId, patch, scope);
  else ctx.state.changeElement(elementId, patch, scope);
}

/**
 * What is taken out of a picture's background (SPEC §7.11), once a command
 * changed what it names of it: the rest stays, also while it is off, and
 * naming any of it turns it on the first time.
 */
function keyedAs(now: ChromaKey | undefined, given: Partial<ChromaKey>, elementId: string): ChromaKey {
  const color = given.color ?? (given.customColorHex !== undefined ? ("custom" as const) : now?.color);
  const key = { ...now, ...given, ...(color !== undefined && { color }), enabled: given.enabled ?? now?.enabled ?? true };
  if (key.color === "custom" && key.customColorHex === undefined) {
    throw new CpError("E_BAD_PAYLOAD", `element ${elementId}: a colour of its own needs customColorHex, #RRGGBB. Nothing changed`);
  }
  return key;
}

/**
 * The refusal of a command whose engine route is not built (SPEC v0.4.44
 * row 1): what was asked cannot happen in this build, and nothing changed.
 */
export function notBuilt(command: string, what: string): CpError {
  return new CpError(
    "E_UNSUPPORTED_FEATURE",
    `${what}: ${command} has no render route in this build, so nothing would air`,
  );
}

export function elementHandlers(reg: CommandRegistry, _deps: DispatchDeps): void {
  // SPEC v0.4.44 row 5: the route is built. Each changes a declared element
  // from the next frame until the next load: the engine patches its index,
  // so the picture, the overlays and the audio (a hidden clip is not heard)
  // all read the change. Every element with the id changes. The directive is
  // sent resolved (a toggle carries the `visible` decided here), so a replay
  // or a resync can never flip it twice; `show.resync` carries the whole set.
  // A `scope` (v0.4.46 row 22) is a scene: the change is that scene's own,
  // and a change to every element with the id is the last word on what it
  // changes. Row 1's refusal stands for what is still unbuilt: the box of a
  // graphic, ticker or clock, which has no picture to key, to crop or to
  // colour either.
  // An undeclared element is E_NOT_FOUND first.
  reg.set("element.toggle", {
    forward: false,
    sends: true,
    handler: (ctx, payload): HandlerOutput => {
      const elementId = String(payload.elementId);
      ctx.state.requireElement(elementId);
      const scope = sceneScope(ctx.state, elementId, payload.scope);
      // A clip that went at its end (row 84) is shown again, and plays.
      const visible = (payload.visible as boolean | undefined) ?? (!ctx.state.elementVisible(elementId, scope) || ctx.state.hasGoneAtItsEnd(elementId, scope));
      change(ctx, elementId, { visible }, scope);
      const at = scope === undefined ? {} : { scope };
      return {
        data: { elementId, ...at, visible },
        extraDirectives: [{ command: "element.toggle", payload: { elementId, ...at, visible } }],
      };
    },
  });

  reg.set("element.set", {
    forward: false,
    sends: true,
    handler: (ctx, payload): HandlerOutput => {
      const elementId = String(payload.elementId);
      ctx.state.requireElement(elementId);
      const scope = sceneScope(ctx.state, elementId, payload.scope);
      const { chromaKey, effects, entrance, transform: moved, ...rest } = payload.patch as Record<string, unknown> & {
        chromaKey?: Partial<ChromaKey>;
        effects?: Effects;
        entrance?: Partial<Entrance>;
        transform?: ElementPatch["transform"] & { crop?: Crop };
      };
      const { crop, ...transform } = moved ?? {};
      const ofItsPicture = chromaKey !== undefined || crop !== undefined || effects !== undefined;
      const kind = ctx.state.kindOf(elementId, scope);
      const asItIs: Record<string, string> = {
        slideshow: "is a slideshow, which shows its pictures as they are",
        card: "is words in a frame, and has no picture",
        chart: "is a chart, which is drawn whole and in its own colours",
      };
      if (ofItsPicture && kind !== undefined && kind in asItIs) {
        throw new CpError("E_UNSUPPORTED_FEATURE", `element ${elementId} ${asItIs[kind]}. Nothing changed`);
      }
      if (rest.chart !== undefined && kind !== "chart") {
        throw new CpError("E_UNSUPPORTED_FEATURE", `element ${elementId} is no chart. Nothing changed`);
      }
      if (rest.atEnd !== undefined && !ctx.state.isClip(elementId, scope)) {
        throw new CpError("E_UNSUPPORTED_FEATURE", `element ${elementId} is no video that ends. Nothing changed`);
      }
      if (rest.frame !== undefined && kind === "group") {
        throw new CpError("E_UNSUPPORTED_FEATURE", `element ${elementId} is a group: what is in it has a frame, each its own. Nothing changed`);
      }
      if (rest.audio !== undefined && !ctx.state.playsSound(elementId, scope)) {
        throw new CpError("E_UNSUPPORTED_FEATURE", `element ${elementId} is no video with sound of its own${scope === undefined ? " in every scene that has it" : ""}. Nothing changed`);
      }
      // Scoped, the scene's own element; else every one with the id (a box
      // is fixed if any is).
      const pkg = ctx.state.requirePackage();
      const el = scope === undefined
        ? pkg.elements.get(elementId)!
        : pkg.scenes.get(scope)!.elements.find((e) => e.id === elementId)!;
      if (el.boxFixed ?? BOX_FIXED_KINDS.has(el.kind)) {
        if (ofItsPicture) {
          throw new CpError(
            "E_UNSUPPORTED_FEATURE",
            `element ${elementId} is a ${el.kind}: it is no picture to take a background out of, to show a part of, or to colour. Nothing changed`,
          );
        }
        if (rest.frame !== undefined) {
          throw new CpError("E_UNSUPPORTED_FEATURE", `element ${elementId} is a ${el.kind}: it is no picture to put in a frame. Nothing changed`);
        }
        if (moved !== undefined) {
          throw new CpError(
            "E_UNSUPPORTED_FEATURE",
            `element ${elementId} is a ${el.kind}, whose box cannot move on air in this build. Nothing changed`,
          );
        }
      }
      const parsed = ElementPatchSchema.safeParse({
        ...rest,
        // A crop alone leaves the box where it is, and a move the crop.
        ...(moved !== undefined && (crop === undefined || Object.keys(transform).length > 0) && { transform }),
        ...(crop !== undefined && { crop }),
        ...(chromaKey !== undefined && { chromaKey: keyedAs(ctx.state.chromaKeyOf(elementId, scope), chromaKey, elementId) }),
        ...(effects !== undefined && { effects }),
        ...(entrance !== undefined && { entrance: { ...ctx.state.entranceOf(elementId, scope), ...entrance } }),
      });
      if (!parsed.success) {
        throw new CpError("E_BAD_PAYLOAD", `element ${elementId}: ${parsed.error.issues.map((i) => `${i.path.join(".")}: ${i.message}`).join("; ")}`);
      }
      const patch = { ...parsed.data, ...(parsed.data.crop && { crop: cropOf(parsed.data.crop) }) };
      change(ctx, elementId, patch, scope);
      const at = scope === undefined ? {} : { scope };
      // Only the render node takes time over it: the show has it from now on.
      const over = payload.overFrames === undefined ? {} : { overFrames: payload.overFrames };
      return {
        data: { elementId, ...at },
        extraDirectives: [{ command: "element.set", payload: { elementId, ...at, patch, ...over } }],
      };
    },
  });

  // v0.4.46 row 62: a slideshow by hand. Which picture is there is the render
  // node's to say (its `slides` frame): it changes by itself, and is no part
  // of the show's state.
  reg.set("slides.step", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const elementId = String(payload.elementId);
      ctx.state.requireElement(elementId);
      const scope = sceneScope(ctx.state, elementId, payload.scope);
      const pictures = ctx.state.slidesShown(elementId, scope);
      const asked = payload.assetId as string | undefined;
      if (asked !== undefined && !pictures.includes(asked)) throw new CpError("E_NOT_FOUND", `slideshow ${elementId} has no picture ${asked}`);
      return {};
    },
  });

  // v0.4.46 row 34: when a graphic shown for so many seconds is down again.
  const until = (payload: Record<string, unknown>) => (payload.seconds === undefined ? {} : { untilMs: Date.now() + (payload.seconds as number) * 1000 });

  reg.set("graphic.show", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const templateId = String(payload.templateId);
      const pkg = ctx.state.requirePackage();
      if (!pkg.templates.has(templateId)) throw new CpError("E_NOT_FOUND", `no such template: ${templateId}`);
      const elementId = String(payload.elementId ?? `${templateId}-graphic`);
      ctx.state.graphics.set(elementId, {
        templateId,
        fields: (payload.fields as Record<string, unknown>) ?? {},
        ...(payload.z === undefined ? {} : { z: payload.z as number }),
        ...until(payload),
      });
      return { data: { elementId } };
    },
  });

  reg.set("graphic.hide", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const elementId = payload.elementId as string | undefined;
      const templateId = payload.templateId as string | undefined;
      if (!elementId && !templateId) throw new CpError("E_BAD_PAYLOAD", "elementId or templateId required");
      let removed = false;
      for (const [id, g] of ctx.state.graphics) {
        if (id === elementId || (templateId && g.templateId === templateId)) {
          ctx.state.graphics.delete(id);
          removed = true;
        }
      }
      if (!removed) throw new CpError("E_NOT_FOUND", "graphic not found");
      return {};
    },
  });

  reg.set("graphic.update", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const elementId = String(payload.elementId);
      const g = ctx.state.graphics.get(elementId);
      if (!g) throw new CpError("E_NOT_FOUND", `no active graphic: ${elementId}`);
      g.fields = { ...g.fields, ...(payload.fields as Record<string, unknown>) };
      return {};
    },
  });

  reg.set("breaking.show", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const pkg = ctx.state.requirePackage();
      if (pkg.breakingTemplates.size === 0) {
        throw new CpError("E_NOT_FOUND", "no breaking template declared in this package");
      }
      ctx.state.breakingVisible = true;
      ctx.state.breakingFields = {
        headline: String(payload.headline),
        ...(payload.subhead === undefined ? {} : { subhead: String(payload.subhead) }),
        ...until(payload),
      };
      return {};
    },
  });

  reg.set("breaking.hide", {
    forward: true,
    handler: (ctx): HandlerOutput => {
      ctx.state.breakingVisible = false;
      ctx.state.breakingFields = null;
      return {};
    },
  });
}
