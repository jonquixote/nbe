//! Section 16.2 — view/preview commands.
//! view.take resolves presets and the Section 16.2 audio-default rule
//! (audio.durationFrames defaults to video durationFrames on mix); the
//! directive sent to the render node carries the RESOLVED transition
//! (never a preset name).

import { CpError, TakeDirectivePayloadSchema, TbarDirectivePayloadSchema, type TakeDirectivePayload } from "../protocol.js";
import type { CommandRegistry, DispatchDeps, HandlerOutput } from "../dispatch.js";

/** The slate off again, as `view.fallback` sends it (v0.4.46 row 73). */
const SLATE_OFF = { command: "view.fallback", target: {}, payload: { on: false } };

export function viewHandlers(reg: CommandRegistry, _deps: DispatchDeps): void {
  reg.set("preview.set", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const itemRef = String(payload.itemRef);
      const state = ctx.state;
      const item = state.requireItem(itemRef);
      const cur = state.itemStateOf(itemRef);
      if (cur !== "READY" && cur !== "ARMED") {
        throw new CpError("E_FORBIDDEN_STATE", `item ${itemRef} is ${cur}`);
      }
      if (item.assetId) {
        const pkg = state.requirePackage();
        if (!pkg.assets.has(item.assetId)) {
          throw new CpError("E_ASSET_MISSING", `asset ${item.assetId} not declared in manifest`);
        }
      }
      state.stage(itemRef);
      return {};
    },
  });

  // v0.4.46 row 4 (the operator's principle 8): run the Preview's clip from
  // the frame it waits on, or pause it where it is. A live input or a loop
  // on the Preview runs whatever this says.
  reg.set("preview.play", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const state = ctx.state;
      const preview = state.previewItem;
      if (preview === null) throw new CpError("E_FORBIDDEN_STATE", "nothing is on the Preview");
      state.previewPlayingItem = payload.playing === true ? preview : null;
      return {};
    },
  });

  reg.set("view.take", {
    forward: false, // directives here are the resolved extraDirectives only
    sends: true,
    handler: (ctx, payload): HandlerOutput => {
      const state = ctx.state;
      const preview = state.previewItem;
      if (!preview) throw new CpError("E_FORBIDDEN_STATE", "no preview item armed");
      state.requireItem(preview);
      if (payload.anyway !== true) state.requireLiveThere(preview);

      // Build and validate the directive BEFORE the take mutates anything
      // (the take invariant, on `takePayload` below). The transition resolves
      // first: explicit payload fields override the preset.
      const note: TransitionNote = {};
      const transition = resolveTransition(state, payload, note);
      const ready = state.nextUp(preview, payload.ready);
      const directive = {
        command: "view.take",
        target: { itemRef: preview },
        payload: takePayload(state, preview, withNext(transition, ready)),
      };
      // v0.4.43 row 2: behind a sting the item goes on air at the cut point.
      const airDelay = transition.transition === "sting" ? Number(transition.cutPointFrame) : 0;
      // A sting hides the one it takes off at that point; a cut has no after.
      const over = TIMED.has(String(transition.transition)) ? Number(transition.durationFrames ?? 600) : 0;
      const next = state.take(preview, airDelay, over);
      state.keepNext(ready, payload.ready);
      const data: Record<string, unknown> = { item: preview, state: next };
      if (note.notBuilt) {
        data.transition = {
          requested: note.notBuilt,
          aired: "cut",
          reason: `the ${note.notBuilt} transition is not built yet (SPEC §7.9); this take aired as a cut`,
        };
      }
      return { data, extraDirectives: [directive] };
    },
  });

  // v0.4.46 row 9 (the operator's principle 5; sheet 1 C7): the T-bar. Its
  // first move off the top brings the Preview on air as a take the hand
  // holds: the switch in force if it is a mix or a wipe, else a mix, whose
  // progress is the bar's position. The item is on air from that move, as
  // with any take; later moves carry the take on, never back (the audience
  // would see the item the board says is gone), and the end completes it.
  reg.set("view.tbar", {
    forward: false,
    sends: true,
    handler: (ctx, payload): HandlerOutput => {
      const state = ctx.state;
      const position = Number(payload.position);
      const held = state.tbar;
      const letGo = payload.letGo === true;
      if (held !== null) {
        const moved = (directive: Record<string, unknown>): HandlerOutput => ({
          data: { tbar: state.tbar, item: held.item, position },
          extraDirectives: [{ command: "view.tbar", target: {}, payload: TbarDirectivePayloadSchema.parse(directive) }],
        });
        // v0.4.46 row 80: let go before half, or pulled up to the top, it goes
        // back; let go later, it is finished. No half of a picture stays. Nor
        // is a dead one put on the air: then letting go finishes, always.
        if (state.tbarCanGoBack() && (position <= 0 || (letGo && position < 0.5))) {
          const overFrames = letGo ? state.tbarFrames(position) : 0;
          state.giveBackTbar(overFrames);
          const left = state.viewItemEnd()?.remainingFrames;
          return moved({
            position: 0,
            overFrames,
            back: { itemRef: state.viewItem, ...(left === undefined ? {} : { remainingFrames: left }) },
            ...(state.previewItem === null ? {} : { thenPreview: state.previewItem }),
          });
        }
        if (letGo && position < 1) {
          const overFrames = state.tbarFrames(1 - position);
          state.moveTbar(null, overFrames);
          return moved({ position: 1, overFrames });
        }
        if (position === held.position) return { data: { tbar: held } };
        state.moveTbar(position >= 1 ? null : { item: held.item, position });
        return moved({ position });
      }
      // A hand that lets go of nothing begins nothing: what it held is through.
      if (position <= 0 || letGo) return { data: { tbar: null } };
      // It mixes two pictures, and there is one: a switch takes the slate off.
      if (state.fallbackActive) throw new CpError("E_FORBIDDEN_STATE", "the slate is up: a switch brings the Preview on over it");
      const preview = state.previewItem;
      if (!preview) throw new CpError("E_FORBIDDEN_STATE", "nothing is on the Preview to bring in");
      state.requireItem(preview);
      state.requireLiveThere(preview);
      // Built and validated before the take mutates anything (the take
      // invariant, on `takePayload` below).
      const asked: Record<string, unknown> = { transition: payload.transition ?? "mix" };
      if (payload.durationFrames !== undefined) asked.durationFrames = payload.durationFrames;
      if (payload.direction !== undefined) asked.direction = payload.direction;
      if (payload.color !== undefined) asked.color = payload.color;
      const transition = resolveTransition(state, asked);
      const ready = state.nextUp(preview, payload.ready);
      const directive = {
        command: "view.take",
        target: { itemRef: preview },
        payload: { ...takePayload(state, preview, withNext(transition, ready)), handPosition: Math.min(position, 1) },
      };
      TakeDirectivePayloadSchema.parse(directive.payload);
      const before = state.noteBeforeTbar(ready, Number(transition.durationFrames ?? 15));
      const next = state.take(preview);
      state.keepNext(ready, payload.ready);
      if (position < 1) state.holdTbar(preview, position, before);
      return { data: { item: preview, state: next, tbar: state.tbar }, extraDirectives: [directive] };
    },
  });

  reg.set("view.cut", {
    forward: false,
    sends: true,
    handler: (ctx, payload): HandlerOutput => {
      const state = ctx.state;
      const itemRef = String(payload.itemRef);
      state.requireItem(itemRef);
      const cur = state.itemStateOf(itemRef);
      if (cur === "LIVE" || cur === "PLAYING") {
        // Already on the View. Under the slate (v0.4.46 row 73): off with it.
        const lifted = state.fallbackActive && itemRef === state.viewItem;
        if (lifted) state.liftSlate();
        return { data: { item: itemRef, state: cur }, extraDirectives: lifted ? [SLATE_OFF] : [] };
      }
      state.requireShowable(itemRef);
      if (payload.anyway !== true) state.requireLiveThere(itemRef);
      // Built and validated before the arm and the take mutate anything (the
      // take invariant, on `takePayload` below).
      const ready = state.nextUp(itemRef, payload.ready);
      const directive = {
        command: "view.take",
        target: { itemRef },
        payload: takePayload(state, itemRef, withNext({ transition: "cut" }, ready)),
      };
      if (cur !== "ARMED") state.armItem(itemRef); // cut implies arm+take
      const next = state.take(itemRef);
      state.keepNext(ready, payload.ready);
      return { data: { item: itemRef, state: next }, extraDirectives: [directive] };
    },
  });

  reg.set("view.fallback", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      if (payload.on === false) {
        ctx.state.liftSlate();
        return { data: { fallbackActive: false } };
      }
      ctx.state.fallbackActive = true;
      // The slate ends the View item's captions (v0.4.42 row 4).
      const at = ctx.state.estimatedMasterFrame();
      ctx.state.noteAiring(null, at, at);
      return { data: { fallbackActive: true } };
    },
  });

  // SPEC §16.2, §7.16 (v0.4.20 row 1): the View's last stage. Forwarded as
  // sent; the render node ramps the black over `durationFrames` on the master
  // clock. A take does not lift it: only `view.ftb { on: false }`, a load or
  // an unload does.
  reg.set("view.ftb", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const on = payload.on === true;
      ctx.state.ftbActive = on;
      return { data: { ftbActive: on } };
    },
  });
}

/**
 * The payload of a directive that puts `itemRef` on the View: the resolved
 * transition `base`, plus the ITEM's own duration when the item is timed
 * (SPEC v0.4.8 row 2). The engine schedules the item's end from
 * `itemDurationFrames` and never from the transition's `durationFrames`. It
 * used to, so a cut never ended and a mix ended a timed item at the mix's
 * length. Parsed through `TakeDirectivePayloadSchema` before it is sent: a
 * payload the engine could not read is refused here, not there.
 *
 * **The take invariant (the user's word of 2026-10-06): no command path
 * mutates state before its directive validates.** The order is build →
 * validate → mutate → send. view.take, view.cut and snapshot.recall each call
 * this before their first state write, so a payload that does not validate is
 * refused with the control plane exactly where it was, and the engine never
 * hears of it. PR #37's two-key pass found the other order (P1): the parse ran
 * after `state.take`, so a refusal left the control plane's View moved and the
 * engine's not.
 */
export function takePayload(
  state: import("../state.js").ControlPlaneState,
  itemRef: string | null,
  base: Record<string, unknown>,
): TakeDirectivePayload {
  const durationFrames = itemRef === null ? undefined : state.requireItem(itemRef).durationFrames;
  return TakeDirectivePayloadSchema.parse(
    durationFrames == null ? base : { ...base, itemDurationFrames: durationFrames },
  );
}

/** A take's payload with the item that is in the Preview after it (v0.4.46 row 75). */
const withNext = (base: Record<string, unknown>, next: string | null): Record<string, unknown> => (next === null ? base : { ...base, thenPreview: next });

/** Transition kinds the schema accepts and the engine does not draw (§19.2.2). The wipe is drawn since v0.4.43 row 1, the sting since row 2, the move since v0.4.46 row 18, the slide, the swipe and the dip since row 20. */
export const UNBUILT_TRANSITIONS: ReadonlySet<string> = new Set(["dve"]);

/** The easings the engine draws a move by (v0.4.46 row 18). */
const DRAWN_EASINGS = new Set(["linear", "easeIn", "easeOut", "easeInOut"]);

/** The timed kinds: both items on the View over the take's length (a mix, a wipe, a move, a slide, a swipe, a dip). */
const TIMED = new Set(["mix", "wipe", "move", "slide", "swipe", "dip"]);

/** The kinds that travel in a direction: the wipe's edge, the slide's and the swipe's scenes (v0.4.46 row 20). */
const DIRECTED = new Set(["wipe", "slide", "swipe"]);

/** The kinds drawn on an easing: the move, the slide, the swipe (v0.4.46 rows 18 and 20). */
const EASED = new Set(["move", "slide", "swipe"]);

/** What `resolveTransition` reports beyond the payload: a kind it downgraded. */
export interface TransitionNote {
  notBuilt?: string;
}

/**
 * A take's transition, resolved — the directive payload the engine applies
 * (never a preset name). Exported for `snapshot.recall`, whose cut-class
 * application goes through the same resolution (`commands/state.ts`).
 */
export function resolveTransition(
  state: import("../state.js").ControlPlaneState,
  payload: Record<string, unknown>,
  note: TransitionNote = {},
): Record<string, unknown> {
  // Preset lookup (payload fields win over preset, spec 16.2).
  let base: Record<string, unknown> = {};
  if (typeof payload.preset === "string") {
    const preset = state.requirePackage().transitionPresets.get(payload.preset);
    if (!preset) throw new CpError("E_NOT_FOUND", `no such transition preset: ${payload.preset}`);
    base = preset;
  } else if (typeof payload.transition === "string") {
    // v0.4.46 row 61: a kind and nothing more goes the way the board's key
    // of it does.
    base = state.switchOf(payload.transition);
  }
  let transition = payload.transition ?? base.kind ?? "cut";
  let durationFrames = payload.durationFrames ?? base.durationFrames;
  // A 0-frame mix is a cut, and it resolves as one. §16.2 allows the 0
  // (`durationFrames` 0–600), but its audio-follows-video rule below would
  // copy it into `audio.durationFrames`, whose minimum is 1: a value the spec
  // forbids, which the take payload's parse then refused (PR #37's two-key
  // pass, P1). The command schema is unchanged; the resolution is where the 0
  // becomes honest.
  // A 0-frame wipe is a cut too (v0.4.43 row 1), and a 0-frame move
  // (v0.4.46 row 18), slide, swipe or dip (row 20).
  if (typeof transition === "string" && TIMED.has(transition) && durationFrames === 0) {
    transition = "cut";
    durationFrames = undefined;
  }
  // SPEC v0.4.40 row 2: the engine draws cut and mix; any other kind aired
  // as a cut while the directive and the audit said otherwise. It resolves
  // as the cut it is, and the caller is told (`note`).
  if (typeof transition === "string" && UNBUILT_TRANSITIONS.has(transition)) {
    note.notBuilt = transition;
    transition = "cut";
    durationFrames = undefined;
  }
  // v0.4.46 row 44: a sting whose clip the show is without, or has a picture
  // in the place of, is the cut under it.
  const sting = payload.stingAssetId ?? base.stingAssetId;
  if (transition === "sting" && typeof sting === "string" && state.hasNoClip(sting)) {
    transition = "cut";
    durationFrames = undefined;
  }
  const audio = (payload.audio ?? base.audio ?? {}) as Record<string, unknown>;
  const audioTransition = audio.transition ?? "follow";
  const resolved: Record<string, unknown> = { transition, audio: { ...audio, transition: audioTransition } };
  if (durationFrames !== undefined) resolved.durationFrames = durationFrames;
  // v0.4.43 row 1: a wipe carries its edge direction, the payload's over the
  // preset's, `right` when neither names one; a slide and a swipe their
  // travel the same way (v0.4.46 row 20). No other kind carries one.
  if (typeof transition === "string" && DIRECTED.has(transition)) {
    resolved.direction = payload.direction ?? base.direction ?? "right";
  }
  // v0.4.46 row 18: a move carries its preset's easing when the engine draws
  // it (§7.9's four curves); `cubicBezier` and `spring` name no parameters,
  // so they go unsent and the move is drawn `easeInOut` (preflight warns,
  // `moveEasing`). A slide and a swipe the same (row 20).
  if (typeof transition === "string" && EASED.has(transition) && typeof base.easing === "string" && DRAWN_EASINGS.has(base.easing)) {
    resolved.easing = base.easing;
  }
  // v0.4.46 row 20: a dip carries its colour, the payload's over the
  // preset's, black when neither names one.
  if (transition === "dip") resolved.color = payload.color ?? base.color ?? "#000000";
  // v0.4.46 row 61: a wipe carries its opening when that is not a straight,
  // hard edge. A shape the take names is that and no picture.
  if (transition === "wipe") {
    const shape = payload.shape ?? base.shape ?? "edge";
    const softness = payload.softness ?? base.softness ?? 0;
    const matte = payload.matteAssetId ?? (payload.shape === undefined ? base.matteAssetId : undefined);
    if (payload.matteAssetId !== undefined) state.requirePicture(String(payload.matteAssetId));
    if (shape !== "edge") resolved.shape = shape;
    if (softness !== 0) resolved.softness = softness;
    if (typeof matte === "string" && state.pictures().some((p) => p.id === matte)) resolved.matteAssetId = matte;
  }
  // v0.4.43 row 2: a sting plays a clip of the package and cuts at its cut
  // point (§7.9: "a defined cut point"), each the payload's over the
  // preset's, and both required. Its length is its clip's, so it carries no
  // durationFrames.
  if (transition === "sting") {
    const asset = payload.stingAssetId ?? base.stingAssetId;
    if (typeof asset !== "string") {
      throw new CpError("E_BAD_PAYLOAD", "a sting needs stingAssetId, from the take or its preset");
    }
    const pkg = state.requirePackage();
    if (!pkg.assets.has(asset)) throw new CpError("E_NOT_FOUND", `no such asset: ${asset}`);
    if (pkg.videoClips && !pkg.videoClips.has(asset)) {
      throw new CpError("E_BAD_PAYLOAD", `sting asset ${asset} is not a plain video clip (video or alphaVideo, no loop)`);
    }
    resolved.stingAssetId = asset;
    const cut = payload.cutPointFrame ?? base.cutPointFrame;
    if (typeof cut !== "number") {
      throw new CpError("E_BAD_PAYLOAD", "a sting needs cutPointFrame, from the take or its preset");
    }
    resolved.cutPointFrame = cut;
    delete resolved.durationFrames;
  }
  // Section 16.2: mix without audio.durationFrames uses video durationFrames.
  // A wipe is timed as a mix is, and its audio follows the same way; a move
  // too (v0.4.46 row 18), and a slide, a swipe and a dip (row 20).
  if (typeof transition === "string" && TIMED.has(transition) && !(resolved.audio as Record<string, unknown>).durationFrames) {
    if (durationFrames !== undefined) {
      (resolved.audio as Record<string, unknown>).durationFrames = durationFrames;
    }
  }
  return resolved;
}

