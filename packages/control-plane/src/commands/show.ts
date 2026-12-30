//! Section 16.1 — show commands.
//! show.load / show.preflight shell out to nbe-preflight (addendum §1.4);
//! show.stop implements the Section 16.1 quiescence truth table.

import { CpError } from "../protocol.js";
import {
  boundDecision,
  loadPackage,
  preflightBound,
  runPreflight,
  verdictOf,
  type PreflightResult,
} from "../package.js";
import type { CommandRegistry, DispatchDeps, HandlerCtx, HandlerOutput } from "../dispatch.js";
import { SHOW_STOP_FORCE_WARNING, SHOW_STOP_HELD_WARNING } from "../dispatch.js";
import { unreachable } from "../state.js";

export function showHandlers(reg: CommandRegistry, deps: DispatchDeps): void {
  // PROPOSAL (operator-shell draft, finding 1; not in SPEC v0.4 §16): what an
  // operator surface needs to draw the rundown and the §17.1 item states,
  // which neither `system.status` nor any other command returns. Read-only;
  // it mutates nothing, so it emits no stateChange (§5.4.1 rule 1).
  reg.set("show.getState", {
    forward: false,
    // v0.4.46 row 39: the devices' names are for who may choose one.
    // Row 42: and where the stream goes, for who may say so; never a key.
    // Row 71: and the ticker's feeds, whose addresses may have one in them.
    handler: (ctx): HandlerOutput => ({
      data: {
        ...ctx.state.showStateView(),
        ...(ctx.may?.("input.set") ? { devices: ctx.state.devicesView() } : {}),
        ...(deps.news !== undefined && ctx.may?.("ticker.feed.set") ? { feeds: deps.news.view() } : {}),
        ...(deps.streamPlaces !== undefined && ctx.may?.("stream.place.set") ? { streamPlaces: deps.streamPlaces.view(), streamOwn: ctx.state.pkg?.streamOwn ?? null } : {}),
      },
    }),
  });

  reg.set("show.load", {
    forward: true,
    handler: async (ctx: HandlerCtx, payload): Promise<HandlerOutput> => {
      const state = ctx.state;
      if (state.showState === "RUNNING") {
        throw new CpError("E_FORBIDDEN_STATE", "cannot load a package while the view is live");
      }
      if (state.pkg && payload.mode !== "reload") {
        throw new CpError("E_FORBIDDEN_STATE", "a package is already loaded; pass mode: reload");
      }
      const loaded = await loadPackage(String(payload.packagePath), {
        ...(deps.recordBoundDecision ? { onBoundDecision: deps.recordBoundDecision } : {}),
      });

      // SPEC §7.15: the side that knows BOTH facts is the side that refuses.
      // Preflight validates a package in isolation and cannot know the target;
      // the control plane knows the package and the running engine. Loading a
      // 25 fps package on a 30 fps engine mis-maps every non-house-rate asset
      // — timed items run short, cadence conversion is silently wrong — and
      // nothing downstream detects it. Reject rather than load-and-warn.
      const engineRate = deps.houseRate;
      if (engineRate !== undefined && loaded.pkg.houseRate !== engineRate) {
        throw new CpError(
          "E_PREFLIGHT_FAILED",
          `houseRate: package declares ${loaded.pkg.houseRate} fps but this engine runs at ` +
            `${engineRate} fps; loading it would mis-map every asset (SPEC §7.15)`,
        );
      }

      state.loadPackage(loaded.pkg);
      // SPEC §16.1: loading a warnings-only package is fine; going to air on
      // one is an explicit decision. `airReady` stays true only at exit 0.
      state.preflightPassed = loaded.passed;
      state.preflightWarnings = loaded.warnings;
      return {
        // The load generation (SPEC v0.4.8 row 5): the stateVersion the
        // dispatcher ASSIGNS this command, which the forwarded `show.load`
        // directive carries to the engine too. A resync compares the two, so
        // an engine that missed this load (a restart, or a stop-load-start
        // while it was away) reloads. Not `ctx.stateVersion`, read before the
        // await above: another connection's command can bump while the
        // preflight runs (PR #40's two-key pass), and the generation must be
        // the version the directive is forwarded at.
        afterBump: (sv) => {
          state.packageLoadStateVersion = sv;
        },
        // v0.4.46 rows 30, 34, 36, 37: the show opens the way the operator left it.
        carries: state.changesForLoad(),
        data: {
          packagePath: loaded.pkg.packagePath,
          showId: loaded.pkg.showId,
          airReady: state.airReady(),
          warnings: state.startWarnings(),
        },
      };
    },
  });

  reg.set("show.preflight", {
    forward: false,
    handler: async (ctx): Promise<HandlerOutput> => {
      const pkg = ctx.state.pkg;
      if (!pkg) throw new CpError("E_FORBIDDEN_STATE", "no show loaded; load a package first");
      // `show.preflight` makes the same ceiling decision `show.load` does, so
      // it records one too — the audit answers "what did the control plane
      // decide", not "which command asked".
      const preBound = preflightBound(pkg.packagePath);
      const result: PreflightResult = await runPreflight(pkg.packagePath, {});
      deps.recordBoundDecision?.(
        boundDecision(pkg.packagePath, preBound, result.timedOut ? "refused" : "ran"),
      );
      if (result.exitCode === 2 && result.report?.canOpen !== true) {
        ctx.state.preflightPassed = false;
        ctx.state.lastError = "preflight failed";
        throw new CpError("E_PREFLIGHT_FAILED", result.report?.errors.join("; ") ?? "preflight failed");
      }
      if (![0, 1, 2].includes(result.exitCode)) {
        throw new CpError("E_PREFLIGHT_FAILED", `preflight could not run (exit ${result.exitCode})`);
      }
      const { passed, warnings } = verdictOf(result, pkg);
      ctx.state.preflightPassed = passed;
      ctx.state.preflightWarnings = warnings;
      ctx.state.lastError = null;
      return { data: { airReady: ctx.state.airReady(), warnings: ctx.state.startWarnings() } };
    },
  });

  reg.set("show.start", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const state = ctx.state;
      if (state.showState === "RUNNING") throw new CpError("E_FORBIDDEN_STATE", "show already running");
      if (state.showState !== "LOADED") throw new CpError("E_FORBIDDEN_STATE", "no package loaded");
      // Never RUNNING ahead of the engine: start only once it has the load.
      const waiting = state.engineNotLoaded();
      if (waiting) throw new CpError("E_FORBIDDEN_STATE", waiting.message);
      // SPEC §16.1 warnings policy: exit 0 starts; exit 1 (warnings only)
      // starts only with an explicit allowWarnings; exit 2 never loaded, but
      // for files that are missing, which are warnings until they are found
      // (v0.4.46 row 44).
      if (!state.airReady()) {
        const warnings = state.startWarnings();
        if (!warnings.length) {
          throw new CpError("E_FORBIDDEN_STATE", "preflight has not passed for the loaded package");
        }
        if (payload.allowWarnings !== true) {
          throw new CpError(
            "E_FORBIDDEN_STATE",
            `${warnings.join("; ")}: pass allowWarnings: true to go to air anyway`,
          );
        }
      }
      state.showState = "RUNNING";
      deps.persistence.flushNow();
      return {};
    },
  });

  // v0.4.46 row 21: the show's planned length, which the board's timing lane
  // counts back to: the operator's over the manifest's, kept for the loaded
  // show (a load starts from the manifest's). Nothing ends at it, and the
  // engine never reads it.
  reg.set("show.length.set", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      const pkg = ctx.state.pkg;
      if (!pkg) throw new CpError("E_FORBIDDEN_STATE", "show.length.set: no show is loaded");
      ctx.state.showLength = payload.lengthFrames as number | null;
      deps.persistence.flushNow();
      return { data: { lengthFrames: ctx.state.showLength ?? pkg.lengthFrames ?? null } };
    },
  });

  reg.set("show.stop", {
    forward: true,
    handler: async (ctx, payload): Promise<HandlerOutput> => {
      const state = ctx.state;
      const quiesce = payload.quiesceOutputs as boolean;
      const force = payload.force as boolean;
      if (state.showState !== "RUNNING" && !force) {
        throw new CpError("E_FORBIDDEN_STATE", "show is not running");
      }
      const outputsWereActive = state.outputsActive();
      if (outputsWereActive && !quiesce && !force) {
        throw new CpError("E_FORBIDDEN_STATE", "outputs active; pass quiesceOutputs or force");
      }

      state.showState = "STOPPED";
      deps.persistence.flushNow();
      if (!outputsWereActive) return {};

      // SPEC §5.9.5 (v0.4.8 row 6): `show.stop` is the only directive. The
      // engine quiesces its own outputs on it (§16.1 steps 1–2) and
      // acknowledges it only once they have stopped, or been abandoned under
      // `force`. The control plane learns the outputs' state from that
      // acknowledgement, never at send: bump, send, then wait for the exact
      // version.
      //
      // ~~The stop directives are emitted at this command's stateVersion,
      // which is also the version the engine acknowledges~~ (§2c,
      // 2026-10-14): `record.stop` + `stream.stop` + `show.stop` at one
      // version; the engine's stale-version gate (§5.9.6) applied the first
      // and skipped the rest, and the stream stayed on air (PR #42).
      return {
        afterForward: async (stopVersion) => {
          const graceMs = deps.showStopGraceMs ?? 2000;
          const acked = deps.waitForAck ? await deps.waitForAck(graceMs, stopVersion) : false;
          if (!acked) deps.warn?.(SHOW_STOP_HELD_WARNING);
          else if (force) deps.warn?.(SHOW_STOP_FORCE_WARNING);
          if (acked) {
            state.recordState = "idle";
            state.streamState = "idle";
            deps.persistence.flushNow();
          } else {
            // Not acknowledged (a timeout, an acknowledgement the engine
            // withheld after a failed quiesce, or no render node): the stop's
            // claim on the belief has expired (§10.1.3), and the control plane
            // cannot know the outputs. ~~The outputs are HELD at their prior
            // state~~ (§2c, v0.4.8 row 11): a `live` stream's belief becomes
            // `held`, §5.9.5's limbo, on this command's path, so automation
            // sees live→held. The next fresh engine report that postdates
            // this expiry corrects it (§10.1.4). The recording stays
            // `recording`: the engine reports no record state (§13.2's
            // exception 2). The lane's held alert stands until a real
            // acknowledgement (§10.1.2's clearing rule for `outputs.held`).
            switch (state.streamState) {
              case "live":
                state.streamState = "held";
                break;
              case "idle":
              case "held":
                break;
              default:
                unreachable(state.streamState);
            }
          }
          return {};
        },
      };
    },
  });

  // Review4 case C: the held render node's show, taken over as it runs. The
  // server adopts it from the node's hello (on-air facts, its package and
  // load generation; no rundown is known); the release sends the adopting
  // resync, which keeps the picture.
  reg.set("show.adopt", {
    forward: false,
    handler: (): HandlerOutput => {
      if (!deps.adoptHeld) throw new CpError("E_FORBIDDEN_STATE", "no render node is held to adopt");
      const data = deps.adoptHeld();
      deps.persistence.flushNow();
      return { data };
    },
  });

  reg.set("show.unload", {
    forward: true,
    handler: (ctx): HandlerOutput => {
      const state = ctx.state;
      if (state.showState === "RUNNING") throw new CpError("E_FORBIDDEN_STATE", "cannot unload while live");
      state.unloadPackage();
      deps.persistence.flushNow();
      return {};
    },
  });
}
