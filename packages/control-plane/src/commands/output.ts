//! Section 16.14 — output commands, Section 16.10–16.13 automation/snapshot/
//! marker/plugin/clock grouped here as state-surface commands.

import { CpError } from "../protocol.js";
import type { CommandRegistry, DispatchDeps, HandlerOutput } from "../dispatch.js";
import { unreachable } from "../state.js";
import type { StreamPlaceSetting } from "../stream-places.js";
import { ownStreamUrl } from "../stream-url.js";

export function outputHandlers(reg: CommandRegistry, deps: DispatchDeps): void {
  reg.set("record.start", {
    forward: true,
    handler: (ctx): HandlerOutput => {
      const state = ctx.state;
      if (state.showState !== "RUNNING") throw new CpError("E_FORBIDDEN_STATE", "show is not running");
      // SPEC v0.4.40 row 5 (the operator's ruling of 2026-12-08): START on a
      // record the operator is shown FAILED is a fresh start. The engine's
      // own take is already over (a refused start never began; a failed take
      // returns the engine to idle), so the new start reaches a free writer.
      if (state.recordState === "recording" && state.publicRecord().state !== "failed") {
        throw new CpError("E_FORBIDDEN_STATE", "already recording");
      }
      state.recordState = "recording";
      // The public record state (STARTING until the engine reports the take)
      // measures from this command's version and acceptance.
      return { afterBump: (sv) => (state.recordStart = { version: sv, at: Date.now() }) };
    },
  });

  reg.set("record.stop", {
    forward: true,
    handler: (ctx): HandlerOutput => {
      if (ctx.state.recordState !== "recording") {
        throw new CpError("E_FORBIDDEN_STATE", "not recording");
      }
      ctx.state.recordState = "idle";
      return {};
    },
  });

  reg.set("stream.start", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const state = ctx.state;
      if (state.showState !== "RUNNING") throw new CpError("E_FORBIDDEN_STATE", "show is not running");
      // SPEC §16, v0.4.8 row 11 (D3): a stream starts only from `idle`. A
      // `held` stream's state is unknown, so a start is refused by name.
      switch (state.streamState) {
        case "idle":
          break;
        case "live":
          // SPEC v0.4.40 row 5: START on a stream the operator is shown
          // FAILED is a fresh start; the engine replaces its session that is
          // not publishing (`directive.rs`, stream.start). A stream that is
          // live, starting or reconnecting is still refused by name.
          if (state.publicStream().state !== "failed") {
            throw new CpError("E_FORBIDDEN_STATE", "stream already live");
          }
          break;
        case "held":
          throw new CpError("E_FORBIDDEN_STATE", "stream is held: its stop was not acknowledged");
        default:
          return unreachable(state.streamState);
      }
      // v0.4.46 row 42: to the places that are on, unless the command names
      // an address of its own. They go to the render node with this directive
      // and nowhere else: what is in it is not logged, kept or served.
      const own = ownStreamUrl(payload) !== null;
      const targets = own ? null : (deps.streamPlaces?.targets() ?? null);
      // A show can come from anyone, and brings its rules, its keys and its
      // address with it. It is streamed to someone else's server only when
      // the operator has said so.
      if (ctx.byRule && own) throw new CpError("E_AUTH", "a rule may start the stream, but not say where it goes");
      const shows = state.pkg?.streamOwn;
      if (!own && targets === null && shows?.thisMac === false) {
        const words = `no place is on, and the show's own address (${shows.host}) is not this Mac's: switch a place on, or put it in under Custom`;
        throw new CpError("E_FORBIDDEN_STATE", words, { reason: "noPlaceOn" });
      }
      state.streamState = "live";
      // v0.4.46 row 14: the delay is chosen before the stream goes live.
      state.streamDelaySeconds = typeof payload["delaySeconds"] === "number" ? payload["delaySeconds"] : 0;
      // The public stream state (STARTING until the engine reports it
      // publishing) measures from this command's version and acceptance.
      return {
        afterBump: (sv) => (state.streamStart = { version: sv, at: Date.now(), seenLive: false }),
        ...(targets !== null && { carries: { ...targets } }),
      };
    },
  });

  // v0.4.46 row 42: where the stream goes. Before it, or while it runs: the
  // places that stay notice nothing.
  reg.set("stream.place.set", {
    forward: false,
    sends: true,
    handler: (ctx, payload): HandlerOutput => {
      // A show can come from anyone; where the operator streams is theirs.
      if (ctx.byRule) throw new CpError("E_AUTH", "a rule may not say where the stream goes");
      const places = deps.streamPlaces;
      if (places === undefined) throw new CpError("E_UNSUPPORTED", "this control plane keeps no places for the stream");
      const setting = payload as unknown as StreamPlaceSetting;
      // The render node knows where its stream goes: one started on an address
      // of its own stays there.
      const live = ctx.state.streamState === "live";
      // It would go on as it is, and the board would say otherwise.
      if (live && deps.renderNodeCount?.() === 0) {
        throw new CpError("E_ENGINE", "no render node is connected: where the live stream goes cannot be changed", { reason: "noRenderNode" });
      }
      const before = JSON.stringify(places.targets());
      places.set(setting, { keepOne: live && before !== "null" });
      const targets = places.targets();
      if (!live || targets === null || JSON.stringify(targets) === before) return {};
      return { extraDirectives: [{ command: "stream.place.set", payload: { ...targets } }] };
    },
  });

  // v0.4.46 row 14: DUMP. The engine drops what its delay holds: the held
  // pictures never air, the held sound airs as silence, and the delay stays.
  reg.set("stream.dump", {
    forward: true,
    handler: (ctx): HandlerOutput => {
      if (ctx.state.streamState !== "live") throw new CpError("E_FORBIDDEN_STATE", "no stream is live");
      if (ctx.state.streamDelaySeconds === 0) {
        throw new CpError("E_FORBIDDEN_STATE", "the stream runs with no delay, so nothing is held to dump");
      }
      ctx.state.dumpCaptions();
      return {};
    },
  });

  reg.set("stream.stop", {
    forward: true,
    handler: (ctx): HandlerOutput => {
      // SPEC §16, v0.4.8 row 11 (D3): a stream is stopped from `live` or from
      // `held`, which is the operator's only way out of a hold. From `idle`
      // there is nothing to stop, and the refusal names the state.
      switch (ctx.state.streamState) {
        case "live":
        case "held":
          break;
        case "idle":
          throw new CpError("E_FORBIDDEN_STATE", "stream is idle");
        default:
          return unreachable(ctx.state.streamState);
      }
      ctx.state.streamState = "idle";
      return {};
    },
  });
}
