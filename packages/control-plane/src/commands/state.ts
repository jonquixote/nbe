//! Section 16.6 overlay, 16.10–16.13 — automation, snapshot/marker, plugin,
//! clock. Small state-surface commands grouped here.

import { CpError } from "../protocol.js";
import { streamActive } from "../state.js";
import type { CaptionsOut, LiveCue } from "../captions.js";
import type { CommandRegistry, DispatchDeps, HandlerOutput } from "../dispatch.js";
import { resolveTransition, takePayload } from "./view.js";

export function stateHandlers(reg: CommandRegistry, _deps: DispatchDeps): void {
  // overlay
  reg.set("overlay.show", {
    // forward:false — the directive is produced explicitly below so it carries
    // the overlayId on `target` (mirroring view.take's `target: { itemRef }`),
    // which is what the engine's on_overlay reads.
    forward: false,
    sends: true,
    handler: (ctx, payload): HandlerOutput => {
      const overlayId = String(payload.overlayId);
      ctx.state.requireOverlay(overlayId);
      // §16.6 + recorded assumption: show on an on-air overlay is an
      // idempotent success no-op, noted as `data.noop` for the change stream.
      if (ctx.state.visibleOverlays.has(overlayId)) {
        return { data: { noop: true } };
      }
      ctx.state.visibleOverlays.add(overlayId);
      ctx.state.overlayAnimation.set(overlayId, "enter");
      const directive: Record<string, unknown> = {};
      if (payload.animation !== undefined) directive.animation = payload.animation;
      return {
        extraDirectives: [{ command: "overlay.show", target: { overlayId }, payload: directive }],
      };
    },
  });

  reg.set("overlay.hide", {
    forward: false,
    sends: true,
    handler: (ctx, payload): HandlerOutput => {
      const overlayId = String(payload.overlayId);
      ctx.state.requireOverlay(overlayId);
      // Mirror of show: hide on a hidden overlay is an idempotent no-op.
      if (!ctx.state.visibleOverlays.has(overlayId)) {
        return { data: { noop: true } };
      }
      ctx.state.visibleOverlays.delete(overlayId);
      ctx.state.overlayAnimation.delete(overlayId);
      // SPEC §16.6, v0.4.18 row 1: an optional exit animation rides the
      // directive's payload, as show's entry does.
      const directive: Record<string, unknown> = {};
      if (payload.animation !== undefined) directive.animation = payload.animation;
      return {
        extraDirectives: [{ command: "overlay.hide", target: { overlayId }, payload: directive }],
      };
    },
  });

  // automation: the rules run here, in the control plane (§13), and the
  // engine has no route for any of the three, so nothing is forwarded
  // (SPEC v0.4.44 row 1). They were forwarded and acknowledged as applied.
  reg.set("automation.enable", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      setRule(ctx, String(payload.ruleId), true);
      return {};
    },
  });

  reg.set("automation.disable", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      setRule(ctx, String(payload.ruleId), false);
      return {};
    },
  });

  reg.set("automation.hold", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      ctx.state.automationHold = payload.hold as boolean;
      return {};
    },
  });

  // snapshot/marker
  reg.set("snapshot.save", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      ctx.state.saveSnapshot(String(payload.name));
      return {};
    },
  });

  reg.set("snapshot.recall", {
    // forward:false — the engine gets the RESOLVED recall below, never the
    // snapshot's name (§5.9.1: the engine never resolves). Forwarding the
    // name was the Prompt 13 re-plan's P1 split brain: the engine routed
    // nothing for it, so a recall moved `viewItem` here while the old View
    // stayed on air.
    forward: false,
    sends: true,
    handler: (ctx, payload): HandlerOutput => {
      const state = ctx.state;
      const name = String(payload.name);
      const snap = state.requireSnapshot(name);
      // v0.4.46 row 30: an added scene the snapshot has on air can have been
      // removed since; the engine would air black for it.
      for (const id of [snap.viewItem, snap.previewItem]) {
        if (id !== null && state.pkg && !state.pkg.items.has(id) && !state.pkg.scenes.has(id)) {
          throw new CpError("E_NOT_FOUND", `the snapshot ${name} has ${id}, which is no longer in the show`);
        }
      }
      // The View the audience sees, applied as a cut through the take's own
      // resolution: `target.itemRef` only when the recalled item is not the
      // one on air (view.cut's "already on view" rule — a recall does not
      // restart the item it leaves on air), `null` for an empty View, and
      // the overlays wholesale. The preview half stays here: the engine
      // routes no preview writer yet.
      //
      // Built from the snapshot and validated BEFORE the recall mutates
      // anything (the take invariant, on `takePayload` in view.ts): the
      // directive used to be built from the state after `recallSnapshot`.
      const target: Record<string, unknown> = {};
      if (snap.viewItem !== state.viewItem) target.itemRef = snap.viewItem;
      const directive = {
        command: "snapshot.recall",
        target,
        // The recalled item's own duration rides with the cut when the item
        // is timed (v0.4.8 row 2): a recall starts the item now, so its end
        // is scheduled from now.
        payload: takePayload(state, typeof target.itemRef === "string" ? target.itemRef : null, {
          ...resolveTransition(state, { transition: "cut" }),
          // As `recallSnapshot` restores them: a set, in the snapshot's order.
          visibleOverlays: Array.from(new Set(snap.visibleOverlays)),
        }),
      };
      state.recallSnapshot(name);
      return { extraDirectives: [directive] };
    },
  });

  reg.set("marker.add", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      if (ctx.state.showState !== "RUNNING") {
        throw new CpError("E_FORBIDDEN_STATE", "show is not running");
      }
      ctx.state.markers.push({
        name: String(payload.name),
        timecode: payload.timecode as string | undefined,
      });
      return {};
    },
  });

  // v0.4.42 rows 2 and 3 (the operator's ruling 8 of 2026-12-08): a caption
  // for the take's WebVTT sidecar, which the engine stamps and writes beside
  // the take, and for the live sidecar beside the stream, which this control
  // plane serves. With neither a take nor a stream it would be kept nowhere,
  // so it is refused here, as the engine refuses it.
  reg.set("caption.cue", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      if (ctx.state.showState !== "RUNNING") {
        throw new CpError("E_FORBIDDEN_STATE", "show is not running");
      }
      const streaming = streamActive(ctx.state.streamState);
      if (ctx.state.recordState !== "recording" && !streaming) {
        throw new CpError(
          "E_FORBIDDEN_STATE",
          "no take is recording and no stream is live: a caption is written beside the take or the stream (SPEC §10.6)",
        );
      }
      if (streaming) {
        const words = payload.words as LiveCue["words"];
        ctx.state.addLiveCaption({
          frame: words?.[0]?.frame ?? ctx.state.estimatedMasterFrame(),
          text: String(payload.text),
          durationMs: Number(payload.durationMs),
          ...(words !== undefined && { words }),
        });
      }
      return {};
    },
  });

  // v0.4.46 row 83: whether they go out in the stream's own pictures, and
  // where they stand in them. Before the stream, or while it runs.
  reg.set("captions.set", {
    forward: false,
    sends: true,
    handler: (ctx, payload): HandlerOutput => {
      ctx.state.captionsOut = { ...ctx.state.captionsOut, ...(payload as Partial<CaptionsOut>) };
      return { extraDirectives: [{ command: "captions.set", payload: { ...ctx.state.captionsOut } }] };
    },
  });

  // plugin
  reg.set("plugin.reload", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      const pluginId = String(payload.pluginId);
      if (!ctx.state.requirePackage().plugins.has(pluginId)) {
        throw new CpError("E_NOT_FOUND", `no such plugin: ${pluginId}`);
      }
      // SPEC v0.4.40 row 3: there is no plugin runtime, so nothing was ever
      // reloaded; it answered ok. Preflight warns `unbuiltPlugin` at load.
      throw new CpError(
        "E_UNSUPPORTED_FEATURE",
        `plugin ${pluginId} cannot be reloaded: the plugin system (SPEC §14) is not built yet`,
      );
    },
  });

  // clock
  reg.set("clock.configure", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const elementId = String(payload.elementId);
      if (!ctx.state.requirePackage().clockElements.has(elementId)) {
        throw new CpError("E_NOT_FOUND", `no clock element: ${elementId}`);
      }
      ctx.state.elementOverrides.set(elementId, { clock: payload.clock });
      return {};
    },
  });
}

function setRule(
  ctx: { state: { automationRules: Map<string, boolean>; requirePackage: () => { automationRules: Set<string> } } },
  ruleId: string,
  enabled: boolean,
): void {
  if (!ctx.state.requirePackage().automationRules.has(ruleId)) {
    throw new CpError("E_NOT_FOUND", `no such automation rule: ${ruleId}`);
  }
  ctx.state.automationRules.set(ruleId, enabled);
}
