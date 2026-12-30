//! Command dispatcher: the Section 5.4/16 pipeline, executed once per
//! command message.
//!
//! Order (Prompt 02 Step 5 + Addendum 02a §2):
//!   1. resolve aliases / reject unknown commands (E_UNSUPPORTED)
//!   2. validate payload against zod schema (E_BAD_PAYLOAD)
//!   3. check role permission (E_AUTH)
//!   4. check baseStateVersion (E_VERSION_CONFLICT)
//!   5. rate-limit check (ticker flood protection, §10.7)
//!   6. preconditions + mutation in the handler (no mutate-then-throw)
//!   7. exactly ONE stateVersion bump for the accepted command
//!   8. emit state-change event, append audit record
//!   9. forward render directive(s) tagged with that same stateVersion

import { z } from "zod";
import { loadPackage, type PreflightResult } from "./package.js";
import {
  unreadable,
  CommandPayloadSchemas,
  CpError,
  resolveCommand,
  type CommandName,
  type Envelope,
  type ErrorCode,
  type Role,
} from "./protocol.js";
import type { RenderBridge } from "./render-bridge.js";
import type { BoundDecision } from "./package.js";
import type { ControlPlaneState, OnAirCapture } from "./state.js";
import type { Chat } from "./chat.js";
import type { News } from "./news.js";
import type { GuestCalls } from "./guest-calls.js";
import type { Routines } from "./routines.js";
import type { StreamPlaces } from "./stream-places.js";

export interface PersistHooks {
  onDirty(): void;
  flushNow(): void;
  /** After an accepted command (review4 step 4): on-air intent is written
   * before the response is sent. Without it, `onDirty`. */
  onCommitted?(command: string): void | Promise<void>;
}

export interface ShowStopWarning {
  message: string;
}

/** The clock used by show.stop's 2-second graceful window. */
export interface ClockWait {
  wait(ms: number): Promise<void>;
}

/**
 * `show.stop`'s two warnings (SPEC §5.9.5 item 3, v0.4.8 row 6). Logged
 * through `deps.warn` only (`console.warn` in production): not on the wire,
 * not in the audit, so no §13.4.1 cell reads them.
 *
 * ~~`SHOW_STOP_FORCE_WARNING = "show.stop: graceful output shutdown exceeded
 * 2 s; force-stopping outputs"`~~ (§2c, 2026-10-14, the fresh pass on PR #43):
 * Prompt 02c's exact string, one text for two outcomes. Since v0.4.8 row 6
 * the control plane holds unacknowledged outputs rather than force-stopping
 * them, so each outcome now has its own text.
 */
/** `force` with active outputs, acknowledged: the engine abandoned them. */
export const SHOW_STOP_FORCE_WARNING = "show.stop: force: outputs abandoned without a graceful shutdown";
/** Not acknowledged within the window: the control plane holds the outputs. */
export const SHOW_STOP_HELD_WARNING =
  "show.stop: no acknowledgement within 2 s; outputs held until an explicit record.stop / stream.stop";

export interface DispatchDeps {
  state: ControlPlaneState;
  /**
   * Review4 case C: adopt the running show of a render node held as
   * unidentified (`show.adopt`), from its hello. Supplied by the server;
   * throws `CpError` when nothing is held or the show cannot be read.
   */
  adoptHeld?: () => Record<string, unknown>;
  bridge: RenderBridge;
  /**
   * How many render nodes a directive sent now would reach (SPEC v0.4.44
   * row 2). Supplied by the server; absent, dispatch never refuses for want
   * of a node (a unit test's mock bridge, or a server test of something
   * other than delivery, `acceptCommandsWithoutRenderNode`).
   */
  renderNodeCount?: () => number;
  persistence: PersistHooks;
  /** how long show.stop waits for the engine's quiescence ack (SPEC §5.9.5) */
  showStopGraceMs?: number;
  /**
   * The house rate the render node is running at, if known (SPEC §7.15).
   *
   * `show.load` rejects a package declaring a different rate. Undefined means
   * "no engine rate known", in which case the check cannot run — that is a
   * deployment without a render node, not a licence to load at any rate.
   */
  houseRate?: number | undefined;
  /**
   * Records a decode-bound ceiling decision (SPEC §10.7: the audit log holds
   * every control-plane action). Supplied by the server from its `AuditLog`;
   * optional so tests that build deps by hand need no wiring.
   */
  recordBoundDecision?: (d: BoundDecision) => void;
  /** v0.4.46 row 42: where the stream goes, and the keys to it. Supplied by the server. */
  streamPlaces?: StreamPlaces;
  /** v0.4.46 row 48: what the viewers write. Supplied by the server. */
  chat?: Chat;
  /** v0.4.46 row 71: the feeds the ticker follows. Supplied by the server. */
  news?: News;
  /** v0.4.46 row 81: the guests' calls at the media server. Supplied by the server. */
  guestCalls?: GuestCalls;
  /** v0.4.46 row 72: what runs routines, and watches one being done. Supplied by the server. */
  routines?: Routines;
  /**
   * Waits for the render node's acknowledgement of EXACTLY `stateVersion`
   * (SPEC §5.9.5, v0.4.8 row 6): `show.stop` waits for its own
   * acknowledgement, which a later command's cannot stand in for. Resolves
   * true when acknowledged in time, false on timeout or when no render node
   * is connected. Supplied in production by the server.
   *
   * ~~`waitForGrace`: an acknowledgement at or above the version~~, and
   * ~~`emitDirectivesNow`: directives sent at the command's version before
   * the handler returned~~ (§2c, 2026-10-14): together they were `show.stop`'s
   * bundle, whose same-version stops the engine's gate skipped (PR #42's
   * evidence). The bundle is gone, and the engine quiesces its outputs
   * itself on `show.stop` (§16.1).
   */
  waitForAck?: (ms: number, stateVersion: number) => Promise<boolean>;
  /**
   * Told of each accepted command once its directive is on the wire, before
   * any `afterForward` wait: the operator-signal lane's command confirmation
   * starts its window here (SPEC §10.1.2, v0.4.8 row 8).
   */
  onSent?: (command: string, stateVersion: number) => void;
  /**
   * What the render node did with the directive sent at exactly
   * `stateVersion`, waited for up to the server's bound (SPEC v0.4.44 row 7;
   * the operator's ruling of 2026-12-14: 250 ms): applied, refused (its code
   * and redacted reason), or neither in time, or no render node connected
   * (`unconfirmed`). Supplied by the server for sessions' commands only: an
   * automation action does not wait, as no operator waits on it.
   */
  awaitOutcome?: (stateVersion: number) => Promise<DirectiveOutcome>;
  /**
   * A refused command's change could not all be undone (SPEC v0.4.44 row 7):
   * something later changed the `conflicted` fields again. The server resyncs
   * the render nodes from the control plane's state as it stands, so what is
   * on air converges on what the control plane believes.
   */
  onRefusalNotUndone?: (command: string, stateVersion: number, conflicted: string[]) => void;
  /**
   * A command whose outcome did not come within the bound (`unconfirmed`)
   * hands over what it needs to be undone, should the render node refuse it
   * later (SPEC v0.4.44 row 9): the server keeps it, bounded, until that
   * directive's outcome comes.
   */
  onUnconfirmed?: (pending: UnconfirmedCommand) => void;
  rateLimiter?: RateLimiter;
  warn?: (message: string) => void;
}

/** A command replied `applied: false`, kept until its directive's outcome comes (SPEC v0.4.44 row 9). */
export interface UnconfirmedCommand {
  command: string;
  stateVersion: number;
  /** The connection that sent it, and its request id: where its late outcome is pushed. */
  connectionId: string;
  requestId: string;
  /** What the command's change was, read before and after it (row 7's undo). */
  before: OnAirCapture;
  after: OnAirCapture;
}

/** What the render node did with one command's directive (SPEC v0.4.44 row 7). */
export type DirectiveOutcome =
  | { kind: "applied" }
  | { kind: "refused"; code: ErrorCode; reason: string }
  | { kind: "unconfirmed" };

/**
 * Commands whose reply does not wait for their directive's outcome (SPEC
 * v0.4.44 row 7): each has its own lane already. `show.load` is LOADING until
 * the engine applies it (#262); `show.unload` is acknowledged only once the
 * render loop has dropped the package, as a load is, and the engine cannot
 * refuse it; `show.stop` waits for its own acknowledgement (§5.9.5). The
 * outputs' starts are STARTING until the engine reports them, then FAILED
 * with the engine's reason (v0.4.41); an output's start or stop that is not
 * acknowledged raises `command.unacknowledged` (§10.1.2), and the engine's
 * own report of the output corrects the control plane's belief. A stop the
 * engine refuses because nothing was running (`record.stop`'s
 * `E_FORBIDDEN_STATE`) has nothing to undo.
 */
export const OUTCOME_EXEMPT: ReadonlySet<string> = new Set([
  "show.load",
  "show.unload",
  "show.stop",
  "record.start",
  "record.stop",
  "stream.start",
  "stream.stop",
]);

export interface DispatchResult {
  data: Record<string, unknown>;
  stateVersion: number;
}

export interface RateLimiter {
  /** returns false when the bucket `command` is counted in is empty for this connection */
  allow(connectionId: string, command: string): boolean;
}

// ---------------------------------------------------------------------------
// Role permissions (Section 5.3)
// ---------------------------------------------------------------------------

const OPERATOR_COMMANDS = new Set([
  // v0.4.46 row 21: the show's planned length, set as the show runs.
  "show.length.set",
  "preview.set",
  "preview.play",
  // v0.4.46 row 9: the T-bar.
  "view.tbar",
  "view.take",
  "view.cut",
  "view.fallback",
  "view.ftb",
  "scene.arm",
  "scene.apply",
  "item.arm",
  "item.unarm",
  "item.stop",
  "item.reset",
  "element.toggle",
  "element.set",
  // v0.4.46 row 62: a slideshow by hand. It may be on the air.
  "slides.step",
  "graphic.show",
  "graphic.hide",
  "graphic.update",
  "breaking.show",
  "breaking.hide",
  "overlay.show",
  "overlay.hide",
  "ticker.setSource",
  "ticker.override",
  "ticker.clearOverride",
  "ticker.refreshRss",
  // v0.4.46 row 71: how the ticker goes, and what of the news is left out.
  "ticker.set",
  "ticker.skip",
  "soundboard.play",
  "soundboard.stop",
  "soundboard.stopAll",
  "audio.bus.set",
  "audio.sceneLevel.set",
  "audio.duck",
  "audio.dynamics.set",
  "audio.compressor.set",
  "audio.analyzer.set",
  "audio.talkback",
  "guest.mute",
  "guest.backstage",
  "guest.message",
  "guest.setLayout",
  "guest.placeholder",
  "guest.configureReturn",
  "guest.getTurn",
  "guest.revokeLink",
  // v0.4.46 row 28: a web page. The operator's alone: it may be on air.
  "browser.open",
  "browser.control",
  "browser.close",
  // v0.4.46 row 39: which camera and which microphone. The operator's alone:
  // it opens one, and it may be on air.
  "input.set",
  // v0.4.46 row 51: and whether other programs are shown the show.
  "webcam.set",
  // v0.4.46 row 30: the running order, as the show runs.
  "rundown.move",
  "rundown.skip",
  "rundown.add",
  "rundown.remove",
  "rundown.graphic",
  "scene.set",
  // v0.4.46 row 44: a file for one the package is without.
  "asset.set",
  // v0.4.46 row 61: how the board's transition keys go.
  "transition.set",
  "rundown.restore",
  "edit.undo",
  "edit.redo",
  "snapshot.save",
  "snapshot.recall",
  "marker.add",
  "caption.cue",
  // v0.4.46 row 83: whether the captions go out in the stream.
  "captions.set",
  "clock.configure",
  "automation.enable",
  "automation.disable",
  "automation.hold",
  // v0.4.46 row 72: one key that does several things.
  "routine.set",
  "routine.remove",
  "routine.run",
  "routine.stop",
  "routine.watch",
  "record.start",
  "record.stop",
  "stream.start",
  "stream.stop",
  // v0.4.46 row 14: DUMP.
  "stream.dump",
  // v0.4.46 row 42: where the stream goes, and the keys to it.
  "stream.place.set",
  // v0.4.46 row 48: whose chat the board shows.
  "chat.set",
  // v0.4.46 row 71: which feeds this Mac reads the news of.
  "ticker.feed.set",
  // `plugin.reload` is admin-only (SPEC §16.0): it loads code, which makes it
  // a configuration action rather than a live one.
]);

const PRODUCER_COMMANDS = new Set([
  "show.load",
  // v0.4.46 row 21: the show's planned length, part of preparing it too.
  "show.length.set",
  // v0.4.46 row 30: and so is its running order.
  "rundown.move",
  "rundown.skip",
  "rundown.add",
  "rundown.remove",
  "rundown.graphic",
  "scene.set",
  // v0.4.46 row 44: a file for one the package is without.
  "asset.set",
  // v0.4.46 row 61: how the board's transition keys go.
  "transition.set",
  "rundown.restore",
  "edit.undo",
  "edit.redo",
  "show.preflight",
  "show.unload",
  "guest.connect",
  "guest.disconnect",
  "guest.link",
  "guest.revokeLink",
  "ticker.setSource",
  "ticker.override",
  "ticker.clearOverride",
  "ticker.refreshRss",
  "ticker.set",
  "ticker.skip",
  "marker.add",
  "caption.cue",
  // v0.4.46 row 83: whether the captions go out in the stream.
  "captions.set",
]);

const READ_ONLY = new Set([
  "system.status",
  "system.telemetry.subscribe",
  "system.telemetry.unsubscribe",
  // PROPOSAL (operator-shell draft, finding 1): read-only, so every role.
  "show.getState",
]);
const SHOW_LIFECYCLE = new Set(["show.start", "show.stop"]);

export function roleAllowed(role: Role, command: CommandName): boolean {
  if (role === "admin") return true;
  if (role === "render") return false; // render sessions receive, they do not command
  if (READ_ONLY.has(command)) return true;
  if (role === "monitor") return false;
  if (role === "operator") {
    if (OPERATOR_COMMANDS.has(command)) return true;
    if (SHOW_LIFECYCLE.has(command)) return command === "show.stop"; // operator may stop in an emergency
    return false;
  }
  if (role === "producer") return PRODUCER_COMMANDS.has(command);
  return false;
}

// ---------------------------------------------------------------------------
// The handler context and per-command handler type
// ---------------------------------------------------------------------------

export interface HandlerCtx {
  state: ControlPlaneState;
  bridge: RenderBridge;
  persistence: PersistHooks;
  /**
   * The stateVersion this command expects the dispatcher's bump to assign:
   * the current version plus one, read before the handler runs. An async
   * handler can be overtaken: commands are serialized per connection only, so
   * another connection's command, an automation action or an engine event can
   * bump while it awaits, and the version actually assigned is then higher.
   * A handler that must record the version it was assigned uses `afterBump`.
   */
  stateVersion: number;
  /** Per-connection hooks (telemetry subscribe/unsubscribe side effects). */
  systemHooks?: import("./commands/system.js").SystemHooks | undefined;
  /**
   * The connection the command came on. Talkback (v0.4.46 row 11) records
   * it: the talk a surface began ends when that surface's connection does.
   */
  connectionId?: string | undefined;
  /** A rule is acting, not a hand: what it changes is not a hand's to undo (v0.4.46 row 33). */
  byRule?: boolean | undefined;
  /** Of a routine's step, which is `byRule` too: whether a hand began the routine (v0.4.46 row 92). */
  begun?: "hand" | "itself" | undefined;
  /** Whether the sender's role may run a command: for one that does another's work (`edit.undo`). */
  may?: ((command: CommandName) => boolean) | undefined;
}

export interface HandlerOutput {
  data?: Record<string, unknown>;
  /** directive commands forwarded to the render bridge alongside this one */
  extraDirectives?: Array<{ command: string; target?: Record<string, unknown>; payload: Record<string, unknown> }>;
  /** What the command's own directive (`forward`) carries beside the client's payload: what only the control plane knows. */
  carries?: Record<string, unknown>;
  /** warning to log (exact strings asserted in tests) */
  warnings?: string[];
  /**
   * Called with the stateVersion the dispatcher assigned this command, right
   * after the bump and before its directives are forwarded at that version,
   * with no await in between. `show.load` records its load generation here
   * (SPEC v0.4.8 row 5): `ctx.stateVersion` can be stale by then.
   */
  afterBump?: (stateVersion: number) => void;
  /**
   * Awaited after the command's directive is forwarded at the stateVersion
   * the dispatcher assigned, before the response returns: bump, send, wait.
   * `show.stop` waits here for the engine's acknowledgement of its own
   * directive (SPEC §5.9.5, v0.4.8 row 6). Its `data` is merged into the
   * response.
   */
  afterForward?: (stateVersion: number) => Promise<Pick<HandlerOutput, "data">>;
}

type Payload = Record<string, unknown>;
type Handler = (ctx: HandlerCtx, payload: Payload) => HandlerOutput | Promise<HandlerOutput>;

export interface CommandDef {
  /**
   * What the command must wait for before it looks at the show. The show goes
   * on while it waits, so nothing is read or changed until it is done: a
   * handler that waited itself would have the engine's own news of that time
   * taken for its change, and undone with it when the engine refuses.
   */
  prepare?: (state: ControlPlaneState, payload: Payload) => Promise<void>;
  handler: Handler;
  /** send this command to the render bridge as a directive */
  forward: boolean;
  /**
   * Sends its directive as `extraDirectives` (forward false): a resolved
   * take, an overlay, a recall. Declared, so that dispatch knows before the
   * handler runs that the command needs a render node (v0.4.44 row 2).
   */
  sends?: true;
}

/**
 * Commands accepted with no render node connected, though they send a
 * directive (SPEC v0.4.44 row 2). Each is the control plane's to decide
 * alone, and the connect's resync (§5.9.4) or the restart's re-issue carries
 * it to the next render node: a load or unload (the snapshot names the
 * package), the show's start, and the stops. A stop must hold while the engine is gone,
 * because a restarted engine is re-sent the starts and connects the control
 * plane believes in (§5.9.4, v0.4.9 row 10); refused, the re-issue would
 * undo the operator's stop.
 */
export const NODE_OPTIONAL: ReadonlySet<string> = new Set([
  "show.load",
  "show.unload",
  // #262: a render node that joins later is sent the running show by its
  // resync, so a start with none connected is not refused (start gates only
  // on a connected node's load).
  "show.start",
  "show.stop",
  "item.stop",
  "record.stop",
  "stream.stop",
  "guest.disconnect",
  "browser.close",
  // v0.4.46 row 42: a place is set before anything runs; a render node that
  // restarts is given them again with the stream.
  "stream.place.set",
  // v0.4.46 row 30: a show is put in order before anything runs; the resync
  // carries the added items.
  "rundown.add",
  "rundown.remove",
  "rundown.graphic",
  "scene.set",
  // v0.4.46 row 44: a file for one the package is without.
  "asset.set",
  // v0.4.46 row 61: how the board's transition keys go.
  "transition.set",
  "rundown.restore",
  "edit.undo",
  "edit.redo",
  // v0.4.46 row 83: set before the show; the resync carries it.
  "captions.set",
]);

// ---------------------------------------------------------------------------
// Handlers (Section 16 families, wired in commands/ modules)
// ---------------------------------------------------------------------------

import { showHandlers } from "./commands/show.js";
import { viewHandlers } from "./commands/view.js";
import { sceneHandlers } from "./commands/scene.js";
import { sequenceHandlers } from "./commands/sequence.js";
import { elementHandlers } from "./commands/element.js";
import { tickerHandlers } from "./commands/ticker.js";
import { audioHandlers } from "./commands/audio.js";
import { guestHandlers } from "./commands/guest.js";
import { browserHandlers } from "./commands/browser.js";
import { inputHandlers } from "./commands/input.js";
import { rundownHandlers } from "./commands/rundown.js";
import { chatHandlers } from "./commands/chat.js";
import { outputHandlers } from "./commands/output.js";
import { stateHandlers } from "./commands/state.js";
import { routineHandlers } from "./commands/routine.js";
import { systemHandlers } from "./commands/system.js";

export type CommandRegistry = Map<CommandName, CommandDef>;

export function buildRegistry(deps: DispatchDeps): CommandRegistry {
  const reg: CommandRegistry = new Map();
  for (const m of [
    showHandlers,
    viewHandlers,
    sceneHandlers,
    sequenceHandlers,
    elementHandlers,
    tickerHandlers,
    audioHandlers,
    guestHandlers,
    browserHandlers,
    inputHandlers,
    rundownHandlers,
    outputHandlers,
    chatHandlers,
    stateHandlers,
    routineHandlers,
    systemHandlers,
  ]) {
    m(reg, deps);
  }
  return reg;
}

// ---------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------

export interface DispatchOptions {
  connectionId: string;
  role: Role;
  envelope: Envelope;
  systemHooks?: import("./commands/system.js").SystemHooks;
  /** A rule, or autoFollow, is acting (§13.3). */
  byRule?: boolean;
  /** Of a routine's step: whether a hand began the routine (§13.6). */
  begun?: "hand" | "itself" | undefined;
  /**
   * Called once, when the command's own change is complete (after its send
   * and its afterForward) and before its reply waits on the directive's
   * outcome (step 11). What the state holds here is this command's doing;
   * after it, another connection's command can run inside the wait.
   */
  beforeOutcome?: () => void;
}

export async function dispatch(
  deps: DispatchDeps,
  registry: CommandRegistry,
  opts: DispatchOptions,
): Promise<DispatchResult> {
  const { state } = deps;

  // 1. alias resolution / unknown command
  const resolved = resolveCommand(opts.envelope.command);
  if (!resolved) {
    throw new CpError("E_UNSUPPORTED", `unknown command: ${opts.envelope.command}`);
  }
  const command = resolved.command;

  // 2. payload validation
  const def = registry.get(command);
  if (!def) throw new CpError("E_UNSUPPORTED", `unimplemented command: ${command}`);
  const not = unreadable(opts.envelope.payload);
  if (not) throw new CpError("E_BAD_PAYLOAD", `invalid payload for ${command}: ${not}`);
  const parsed = CommandPayloadSchemas[command].safeParse(opts.envelope.payload);
  if (!parsed.success) {
    throw new CpError("E_BAD_PAYLOAD", `invalid payload for ${command}: ${parsed.error.message}`);
  }

  // 3. role permission
  if (!roleAllowed(opts.role, command)) {
    throw new CpError("E_AUTH", `role ${opts.role} may not run ${command}`);
  }

  // 4. optimistic concurrency
  const mustBeCurrent = (): void => {
    if (opts.envelope.baseStateVersion !== undefined && opts.envelope.baseStateVersion !== state.stateVersion) {
      throw new CpError(
        "E_VERSION_CONFLICT",
        `baseStateVersion ${opts.envelope.baseStateVersion} != current ${state.stateVersion}`,
      );
    }
  };
  mustBeCurrent();

  // 5. rate limiting (Section 10.7: ticker flood protection)
  if (deps.rateLimiter && !deps.rateLimiter.allow(opts.connectionId, command)) {
    // SPEC §16 registry: E_RATE_LIMITED is distinct from E_FORBIDDEN_STATE.
    // The command was well-formed and permitted, merely too frequent, and
    // this rejection mutates nothing and bumps nothing.
    throw new CpError("E_RATE_LIMITED", `rate limited: ${command}`);
  }

  // 5b. a command that sends the render node a directive needs one to send it
  // to (SPEC v0.4.44 row 2). With none connected it was accepted and its
  // directive dropped: the operator was told ok and nothing aired, and the
  // next connect's resync aired it late, unasked. Refused before anything
  // changes, unless the resync is how it is meant to arrive (NODE_OPTIONAL).
  if ((def.forward || def.sends) && !NODE_OPTIONAL.has(command) && deps.renderNodeCount?.() === 0) {
    throw new CpError(
      "E_ENGINE",
      `no render node is connected: ${command} would reach nothing on air, so it was not accepted`,
      { reason: "noRenderNode" },
    );
  }

  if (def.prepare) {
    await def.prepare(state, parsed.data as Payload);
    mustBeCurrent();
  }

  // 5c. a command whose reply waits for its directive's outcome (SPEC v0.4.44
  // row 7) keeps what it is about to change, so that a refusal can undo it.
  const doorsBefore = state.doors();
  const waits = deps.awaitOutcome !== undefined && (def.forward || def.sends === true) && !OUTCOME_EXEMPT.has(command);
  const onAirBefore = waits ? state.captureOnAir() : null;

  // 6. handler: preconditions + mutation (mutations happen inside; guards first)
  const handled = def.handler(
    {
      state,
      bridge: deps.bridge,
      persistence: deps.persistence,
      stateVersion: state.stateVersion + 1,
      systemHooks: opts.systemHooks,
      connectionId: opts.connectionId,
      byRule: opts.byRule,
      begun: opts.begun,
      may: (c) => roleAllowed(opts.role, c),
    },
    parsed.data as Payload,
  );
  // v0.4.46 row 92: whom the viewers hear follows what they see. It is the
  // command's own change, and goes with its directive.
  let letIn = handled instanceof Promise ? null : state.openDoors(doorsBefore);
  // What the command changed, read as its handler returns, before the await
  // yields: another connection's command can run in that yield, and its
  // change must never be read as this command's (row 7's undo would revert
  // it). Every handler that waits is synchronous; an async one is read once
  // it settles.
  let onAirAfter = onAirBefore !== null && !(handled instanceof Promise) ? state.captureOnAir() : null;
  const out = await handled;
  letIn ??= state.openDoors(doorsBefore);
  const doors = Object.keys(letIn).length > 0 ? { letIn } : {};
  if (onAirBefore !== null && onAirAfter === null) onAirAfter = state.captureOnAir();

  // 6b. at most one directive per command (SPEC §5.9.6 rule 4): the render
  // node's gate applies at most the first of two at one version and drops
  // the rest silently (v0.4.8 row 6; PR #42's evidence). No handler in the
  // tree trips this; one that does is a programming error, refused loudly
  // here, before the bump and before anything reaches the wire.
  const directiveCount = (def.forward ? 1 : 0) + (out.extraDirectives?.length ?? 0);
  if ((out.extraDirectives?.length ?? 0) > 0 && !def.forward && !def.sends) {
    throw new CpError(
      "E_ENGINE",
      `${command} sends a directive it does not declare (sends: true), so a missing render node would not refuse it (SPEC v0.4.44 row 2)`,
    );
  }
  if (directiveCount > 1) {
    throw new CpError(
      "E_ENGINE",
      `${command} would emit ${directiveCount} directives at one stateVersion; a command emits at most one (SPEC §5.9.6)`,
    );
  }

  // 7. exactly one bump per accepted command
  state.bump();
  const sv = state.stateVersion;
  out.afterBump?.(sv);

  // deprecation warning rides the next telemetry tick (Assumption 17)
  if (resolved.deprecated && resolved.warning) {
    state.noteDeprecation(opts.envelope.command, command);
  }

  // 9. the render directive (at most one, 6b), tagged with this version
  if (def.forward) {
    deps.bridge.send({
      command,
      target: {},
      payload: { ...(parsed.data as Record<string, unknown>), ...out.carries, ...doors },
      stateVersion: sv,
    });
  }
  for (const extra of out.extraDirectives ?? []) {
    deps.bridge.send({
      command: extra.command,
      target: extra.target ?? {},
      payload: { ...extra.payload, ...doors },
      stateVersion: sv,
    });
  }

  deps.onSent?.(command, sv);

  // 10. a command that waits on its own directive's outcome waits here, after
  // the send (show.stop's acknowledgement, §5.9.5)
  const after = out.afterForward ? await out.afterForward(sv) : {};
  opts.beforeOutcome?.();

  // 11. "ok" means applied (SPEC v0.4.44 row 7; split-brain finding C3): the
  // reply waits, up to the server's bound, for what the render node did with
  // this command's directive. Applied: `applied: true`. Neither in time (or no
  // render node to answer): `applied: false`, accepted and not yet confirmed.
  // Refused: the command's change is undone and the reply is the engine's
  // refusal, by its code.
  let applied: { applied: boolean } | Record<string, never> = {};
  const sent = def.forward || (out.extraDirectives?.length ?? 0) > 0;
  if (waits && sent) {
    const outcome = await deps.awaitOutcome!(sv);
    if (outcome.kind === "refused") {
      const undo = state.restoreOnAir(onAirBefore!, onAirAfter!);
      if (undo.restored.length > 0) state.bump();
      if (undo.conflicted.length > 0) deps.onRefusalNotUndone?.(command, sv, undo.conflicted);
      if (deps.persistence.onCommitted) await deps.persistence.onCommitted(command);
      else deps.persistence.onDirty();
      throw new CpError(outcome.code, `the render node refused ${command}: ${outcome.reason}`, {
        reason: "engineRefused",
        engineCode: outcome.code,
        engineReason: outcome.reason,
        stateVersion: sv,
        restored: undo.restored,
        conflicted: undo.conflicted,
      });
    }
    applied = { applied: outcome.kind === "applied" };
    if (outcome.kind === "unconfirmed") {
      deps.onUnconfirmed?.({
        command,
        stateVersion: sv,
        connectionId: opts.connectionId,
        requestId: opts.envelope.id,
        before: onAirBefore!,
        after: onAirAfter!,
      });
    }
  }

  if (deps.persistence.onCommitted) await deps.persistence.onCommitted(command);
  else deps.persistence.onDirty();
  return { data: { ...(out.data ?? {}), ...(after.data ?? {}), ...applied }, stateVersion: sv };
}
