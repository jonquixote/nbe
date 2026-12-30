//! Server (addendum 02a §1.1/1.3, §2.5-2.8): ONE node HTTP server owns the
//! WebSocket upgrade and `GET /nbe/v0.3/status`. Prompt 08 is WS-only:
//! Companion speaks the §5.4/§16 WS bus; the HTTP listener is §10.4's health
//! endpoint, full stop. No second transport.

import { StandWatch } from "./guest-stand.js";
import { guestPortalConfig, handleGuestPortal, isGuestPortalPath, type GuestPortalConfig } from "./guest-portal.js";
import { GuestCalls } from "./guest-calls.js";
import { linkTokenId, mediaAuthDecision, RefusalAudit, REFUSAL_WINDOW_MS, type MediaAuthDecision, type MediaAuthRequest } from "./guest-links.js";
import { handleWhep, isWhepPath, type WhepConfig, type WhepDeps } from "./whep.js";
import { createServer, type Server, type IncomingMessage, type ServerResponse } from "node:http";
import { randomUUID, createHash, timingSafeEqual } from "node:crypto";
import { WebSocketServer, type WebSocket } from "ws";
import type { Duplex } from "node:stream";

import { AuditLog, ON_AIR_COMMANDS, auditReason } from "./audit.js";
import { buildRegistry, dispatch, roleAllowed, type DirectiveOutcome, type DispatchDeps, type UnconfirmedCommand } from "./dispatch.js";
import { CommandQueue } from "./command-queue.js";
import {
  EngineFrameSchema,
  HELD_DETAIL_PREFIX,
  type EngineHelloFrame,
  EnvelopeSchema,
  type AudioLevelCrossingFrame,
  type Envelope,
  type ErrorCode,
  type CommandOutcomeFrame,
  WS_PATH,
  PROTOCOL_VERSION,
  CpError,
  errorResponse,
  okResponse,
  resolveCommand,
  RESYNC_COMMAND,
  type ResyncViewItemEnd,
  type Role,
} from "./protocol.js";
import {
  WsRenderBridge,
  type RenderBridge,
  type RenderDirective,
  type RenderRegistration,
} from "./render-bridge.js";
import type { ControlPlaneState, DeprecationRecord, PackageInfo } from "./state.js";
import type { SystemHooks } from "./commands/system.js";
import {
  AutomationEvaluator,
  NO_CAUSE,
  snapshot,
  stateChanges,
  type ActionOutcome,
  type ActionRequest,
  type Cause,
  type Snapshot,
} from "./automation.js";
import type { JournalBody, PersistenceHooks } from "./persistence.js";
import { indexPackage, readReport } from "./package.js";
import { describeTarget, LoudnessTargetWatch } from "./loudness-target.js";
import { buildTick, ENGINE_TELEMETRY_TTL_MS, ingestEngineFrame, masterClockState, newWorldTelemetry, PeakCursor, type WorldTelemetry } from "./telemetry.js";
import { ALERT, AlertLane, OperatorSignals } from "./alerts.js";
import { ShowRecords } from "./show-record.js";
import type { Chat, ChatFrame } from "./chat.js";
import type { StreamPlaces, StreamTargets } from "./stream-places.js";
import { ownStreamUrl } from "./stream-url.js";
import type { News } from "./news.js";
import { ruleOf, Routines } from "./routines.js";
import { expireTickerItems, takeNews, tickerLine, tickerPayload } from "./ticker.js";

// ---------------------------------------------------------------------------
// Auth (addendum §2.5): token is authoritative; X-NBE-Role must match.
// Constant-time comparison. No default/empty token.
// ---------------------------------------------------------------------------

export interface AuthConfig {
  tokens: Record<string, Role>;
}

export interface AuthResult {
  ok: boolean;
  role?: Role;
  tokenId?: string;
  reason?: string;
}

function constantTimeEqual(a: string, b: string): boolean {
  const da = createHash("sha256").update(a).digest();
  const db = createHash("sha256").update(b).digest();
  return timingSafeEqual(da, db);
}

function tokenIdFor(token: string): string {
  return createHash("sha256").update(token).digest("hex").slice(0, 16);
}

export function authenticate(
  cfg: AuthConfig,
  bearer: string | undefined,
  assertedRole: string | undefined,
): AuthResult {
  if (!bearer) return { ok: false, reason: "missing bearer token" };
  let matched: { role: Role; key: string } | null = null;
  for (const [token, role] of Object.entries(cfg.tokens)) {
    if (constantTimeEqual(bearer, token)) matched = { role, key: token };
  }
  if (!matched) return { ok: false, reason: "unknown token" };
  if (!assertedRole || assertedRole !== matched.role) return { ok: false, reason: "role mismatch" };
  return { ok: true, role: matched.role, tokenId: tokenIdFor(matched.key) };
}

// ---------------------------------------------------------------------------
// Rate limiting (addendum §2.7): per-connection, per-family token bucket.
// ---------------------------------------------------------------------------

/**
 * What a hand holds and moves: a fader, a MUTE, the T-bar, an element. While it moves
 * the board sends a value each frame, 30 a second (v0.4.46 row 32). Each is a
 * family of its own, with room for twice that, so a drag is never refused and
 * never uses up what a CUT or SLATE after it needs.
 */
const HAND_HELD: ReadonlySet<string> = new Set(["view.tbar", "audio.bus.set", "audio.sceneLevel.set", "element.set", "guest.mute", "ticker.set"]);
/**
 * What a board reads by itself, again for each change of the show: a family of
 * its own too, so its reading never uses up what STOP SHOW needs (v0.4.46 row
 * 40).
 */
const READ: ReadonlySet<string> = new Set(["show.getState"]);
const OWN_PER_SEC = 60;

export class RateLimiter {
  private buckets = new Map<string, { tokens: number; lastRefill: number }>();
  constructor(
    private readonly capacity = 10,
    private readonly refillPerSec = 5,
    private readonly now: () => number = () => Date.now(),
  ) {}

  allow(connectionId: string, command: string): boolean {
    const own = HAND_HELD.has(command) || READ.has(command);
    const family = own ? command : (command.split(".")[0] ?? command);
    const key = `${connectionId}:${family}`;
    const [capacity, refillPerSec] = own ? [OWN_PER_SEC, OWN_PER_SEC] : [this.capacity, this.refillPerSec];
    const t = this.now();
    let b = this.buckets.get(key);
    if (!b) {
      b = { tokens: capacity, lastRefill: t };
      this.buckets.set(key, b);
    }
    b.tokens = Math.min(capacity, b.tokens + ((t - b.lastRefill) / 1000) * refillPerSec);
    b.lastRefill = t;
    if (b.tokens < 1) return false;
    b.tokens -= 1;
    return true;
  }
}

// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

/** Review4 step 7c: the output starts owed to a restarted engine. */
interface Reissue {
  record: Record<string, unknown> | null;
  stream: Record<string, unknown> | null;
  /** Review4 case E's guests: each connected guest's `guest.connect` payload. */
  guests: Array<Record<string, unknown>>;
}

/** Review4: what a restarted control plane does with the engine's hello. */
type RecoveryDecision = { kind: "adopt" } | { kind: "resync" } | { kind: "refuse"; reason: string };

/**
 * SPEC v0.4.44 row 2: how often a render connection that dropped a directive
 * is checked for a drained socket, to send it the healing `show.resync`.
 */
export const DROP_RESYNC_POLL_MS = 100;

/**
 * SPEC v0.4.44 row 7 (the operator's ruling of 2026-12-14): how long a
 * command's reply waits for its directive's outcome. A local render node
 * acknowledges in about 5-20 ms; 250 ms is about seven frames at 30.
 */
export const COMMAND_OUTCOME_WAIT_MS = 250;
/** SPEC v0.4.44 row 9: the unconfirmed commands kept for a late outcome (as many as the refusals kept). */
export const LATE_OUTCOMES_KEPT = 64;

interface ClientSession {
  /** Review4 step 7b: a render connection to a restarted control plane,
   * holding its handshake until the engine's hello arrives (or a timeout). */
  awaitingHello?: { handshake: (adopted: boolean) => void; timer: ReturnType<typeof setTimeout> } | null;
  /** Review4 case C: a handshake refused because the engine runs a show this
   * control plane cannot identify; completed by the operator's `show.load` or
   * `show.unload` (the operator taking control). */
  heldHandshake?: ((adopted: boolean) => void) | null;
  /** The held render node's hello: what `show.adopt` takes over. */
  heldHello?: EngineHelloFrame | null;
  role: Role;
  tokenId: string;
  telemetryTimer: ReturnType<typeof setInterval> | null;
  /** Subscribed to `levels` frames too (v0.4.46 row 26). */
  levels: boolean;
  /**
   * And to the `chat` (row 48). `behind`: it has not been told everything, so
   * what it is told next is all there is.
   */
  chat: "no" | "told" | "behind";
  closed: boolean;
  /** Commands are processed strictly in arrival order. */
  tail: Promise<void>;
  /** Pushes a server-initiated frame (SPEC §5.4.1); false when dropped. */
  push: (frame: unknown) => boolean;
  /** Render sessions only: this session's own directive channel. */
  render: {
    registration: RenderRegistration;
    lastApplied: number | null;
    /**
     * The most recent acknowledged versions of commands' directives, exactly
     * (for `waitForAck`). An acknowledgement of a version this session was
     * sent a `show.resync` at is the resync's, and is not kept here.
     */
    acked: number[];
    /** The versions this session was sent `show.resync` at, most recent last. */
    resyncs: number[];
    /** Review4 step 7a: this connection's `engineHello`, once it arrives. */
    hello?: EngineHelloFrame;
    /** Resyncs this render node now, by the engine-request path (rule 5): its failure is audited the same way. */
    resync: (reason: string) => void;
  } | null;
  /** Deprecation warnings this subscriber has not yet been shown. */
  pendingDeprecations: DeprecationRecord[];
  /** Drops this connection. `http.close()` waits forever on live sockets. */
  terminate: () => void;
}

export interface ControlPlaneServer {
  http: Server;
  port: number;
  bridge: RenderBridge;
  wsBridge: WsRenderBridge;
  /**
   * Resolve once a render node reports having applied `version` or later
   * (SPEC §5.9.5), or `false` on timeout / no node attached.
   *
   * The server has always tracked this — `show.stop`'s quiescence window is
   * built on it — but only `show.stop` could ask. Exposing it lets any caller
   * distinguish "the control plane accepted a command" from "the engine did
   * it", which are different facts and were being conflated: the dress
   * rehearsal pressed `show.start` while the engine was still ten seconds into
   * decoding the package, and then measured the clock against a window that had
   * already expired. See the R5 note in `dress-rehearsal.test.ts`.
   */
  awaitApplied(version: number, ms: number): Promise<boolean>;
  /**
   * Subscribe to engine EVENTS the control plane consumes rather than
   * applies — today `audioLevelCrossing` (SPEC v0.4.7 candidate B1), which
   * the automation evaluator matches to rules. Returns the unsubscribe.
   * Called synchronously as the frame is parsed: no queue, no tick, so a
   * crossing reaches its consumer in the same event-loop turn it arrived in.
   */
  onEngineEvent(listener: (frame: AudioLevelCrossingFrame) => void): () => void;
  /** The automation evaluator (Prompt 11): tests await `settled()` on it. */
  automation: AutomationEvaluator;
  /** The WHEP-only listener's port, when `whepListen` started one. */
  whepPort?: number;
  /** The guest portal's listener's port, when `guestListen` started one (v0.4.46 row 19). */
  guestPort?: number;
  close(): Promise<void>;
}

export interface ServerOptions {
  /**
   * Where a `stream.start` that names no url goes (v0.4.46 row 42). Absent, or
   * with no place on: to the package's `outputs.stream.url`.
   */
  streamPlaces?: StreamPlaces;
  /** What the viewers write (v0.4.46 row 48); closed with the server. */
  chat?: Chat;
  /** v0.4.46 row 71: the feeds the ticker follows. */
  news?: News;
  port?: number;
  host?: string;
  auth: AuthConfig;
  audit: AuditLog;
  state: ControlPlaneState;
  persistence: PersistenceHooks;
  /**
   * Review4 step 7b (the user's ruling of 2026-11-16 23:45 on step 7): this
   * control plane restarted and restored a journal. It waits for the
   * engine's hello before resyncing it, and adopts a running show whose
   * package identity matches the journal's. While the journal says a show
   * was running, commands are refused for up to `lockMs` (15 s) or until the
   * hello arrives.
   */
  restart?: { journal: JournalBody; lockMs?: number; helloWaitMs?: number };
  /**
   * Review4 case C without a journal: a control plane with no journal to
   * restore (a first start, or both journal files lost) waits, bounded, for
   * the hello on the first render connection it ever sees, and holds the
   * resync if that engine is running a show (a resync with nothing loaded
   * would stop it). Production sets it (index.ts); tests that script a render
   * client without a hello leave it off and get the connect-time resync.
   */
  awaitFirstHello?: { helloWaitMs?: number };
  /** Inject a specific bridge (tests use MockRenderBridge); defaults to the production WsRenderBridge fan-out. */
  bridge?: RenderBridge;
  /**
   * Tests of something other than directive delivery only: accept a command
   * that sends the render node a directive while none is connected, as
   * before SPEC v0.4.44 row 2. Production (`index.ts`) never sets it, and a
   * test reads `index.ts` to keep it so. An injected `bridge` implies it: the
   * production fan-out's count says nothing about a mock.
   */
  acceptCommandsWithoutRenderNode?: boolean;
  /**
   * SPEC v0.4.44 row 2: whether a render connection is backed up, so that a
   * directive to it is dropped, and the drop's resync waits. Production: over
   * 256 KiB queued on the socket (§5.4.1). A test passes a predicate to drop
   * a chosen directive; `frame` is null when the drop's resync asks.
   */
  renderBackpressured?: (bufferedAmount: number, frame: RenderDirective | null) => boolean;
  /** SPEC §16.1 graceful window; shortened in tests. Default 2000 ms. */
  showStopGraceMs?: number;
  /**
   * SPEC v0.4.44 row 7: how long a command's reply waits for its directive's
   * outcome. Default `COMMAND_OUTCOME_WAIT_MS` (250 ms, the operator's ruling
   * of 2026-12-14); production (`index.ts`) never sets it.
   */
  commandOutcomeWaitMs?: number;
  /** SPEC v0.4.44 row 9: how many unconfirmed commands are kept for a late outcome. Default `LATE_OUTCOMES_KEPT`; shortened in tests. */
  lateOutcomesKept?: number;
  /** Review4 step 7c: the bound on a re-issue's claim; shortened in tests. Default `REISSUE_WAIT_MS`. */
  reissueWaitMs?: number;
  /**
   * The house rate the render node runs at (SPEC §7.15).
   *
   * `show.load` MUST reject a package declaring a different rate. Without this
   * the check is unreachable — which is exactly what shipped: the field
   * existed on `DispatchDeps`, nothing ever assigned it, and deleting the
   * guard left the suite green.
   */
  houseRate?: number;
  /** Warning sink; defaults to console.warn. Tests assert exact strings. */
  warn?: (message: string) => void;
  /**
   * AC-5 (the operator's rulings of 2026-12-18): the folder a show's
   * dropped-frame record is written to, from show.start to show.stop
   * (`show-record.ts`). No record is kept without one.
   */
  showRecordDir?: string;
  /** v0.4.46 row 36: where the shows' own media folders are. Absent, no file can be put into a show. */
  mediaDir?: string;
  /** Where a finished show's record line is told (default console.log). */
  showRecordLog?: (line: string) => void;
  /**
   * The automation evaluator's monotonic clock (default `performance.now`).
   * Test seam: the once-per-frame limiter keys on a frame index read from
   * this clock, and a test that must put two triggers in ONE frame cannot
   * rely on wall time never crossing a 33 ms boundary between them.
   */
  automationClock?: () => number;
  /**
   * SPEC §9.6.4 (v0.4.42 row 5): the program's WHEP feed on the media
   * server. Absent: `POST /nbe/v0.3/whep/program` answers 503.
   */
  whep?: WhepConfig | null;
  /**
   * A second listener that serves ONLY the WHEP routes (the LAN's way in, so
   * a remote viewer never reaches the control socket or `/status`). Absent:
   * none; the WHEP routes are on the main listener only.
   */
  whepListen?: { host: string; port: number };
  /**
   * v0.4.46 row 19: the guest portal's listener, which serves the portal's
   * page and routes and nothing else (`guest-portal.ts`), so a tunnel in
   * front of it reaches no other route. Absent: no portal.
   */
  guestListen?: { host: string; port: number };
  /**
   * The media server's API (`mediaApi`), where a guest's call is ended
   * (v0.4.46 row 81). Absent: a dropped guest's call is only no longer read.
   */
  mediaApi?: string | null;
  /** The portal's media server, proxy trust and ICE servers; `guestPortalConfig({})` when absent. */
  guestPortal?: GuestPortalConfig;
}

export async function createControlPlaneServer(opts: ServerOptions): Promise<ControlPlaneServer> {
  const { state, audit, auth } = opts;
  const world: WorldTelemetry = newWorldTelemetry();
  const loudnessTarget = new LoudnessTargetWatch();

  // -- SPEC §10.1.2 (v0.4.8 row 8): the operator-signal lane -----------------
  // Alerts live on the state, so every snapshot surface and the tick carry
  // one list. Each edge (raise, clear) is one audit row under kind `command`,
  // the tree's kind for control-plane events, never a row per evaluation.
  const lane = new AlertLane(
    state,
    (edge, alert, cause) => {
      audit.record({
        kind: "command",
        command: "alert",
        ...(alert.auditEvent === null ? {} : { event: alert.auditEvent }),
        detail: {
          alert: alert.id,
          edge,
          severity: alert.severity,
          reason: alert.reason,
          since: alert.since,
          ...(cause === null ? {} : { cause }),
        },
        stateVersionBefore: state.stateVersion,
        stateVersionAfter: state.stateVersion,
      });
    },
    Date.now,
  );
  const signals = new OperatorSignals({
    state,
    lane,
    now: Date.now,
    // §5.9.5's window: the same one `show.stop` waits for its acknowledgement.
    windowMs: opts.showStopGraceMs ?? 2000,
    ttlMs: ENGINE_TELEMETRY_TTL_MS,
    ...(opts.reissueWaitMs === undefined ? {} : { reissueWaitMs: opts.reissueWaitMs }),
    engineReport: () => world.last,
    auditSinkOk: () => audit.sinkOk,
    journalOk: () => opts.persistence.writeOk?.() ?? true,
    // §10.1.4 (v0.4.8 row 11, D4): a belief correction lands like the engine's
    // `itemEvent`, as a detection transaction: one version bump and one audit
    // row (`belief.corrected`). Unlike `itemEvent`, it broadcasts no
    // `stateChange` frame (§5.4.1: one per accepted command) and fires no
    // automation trigger: automation reacts to committed intent, on the
    // command path, not to environmental reconciliation.
    correct: (c) => {
      const before = state.stateVersion;
      state.streamState = c.to;
      state.bump();
      opts.persistence.onDirty();
      // Review4 step 5: this runs inside the signal timer, where a throw
      // would end the process; the lane announces a failed write.
      audit.tryRecord({
        kind: "command",
        command: "engine:report",
        event: "belief.corrected",
        detail: { field: c.field, from: c.from, to: c.to, report: c.token, reportAgeMs: c.ageMs },
        stateVersionBefore: before,
        stateVersionAfter: state.stateVersion,
      });
    },
  });
  const signalTimer = setInterval(() => {
    signals.evaluate();
    // v0.4.46 row 34: a graphic whose time is up is down on the render node's
    // own frame; the boards hear of it here.
    const gone = state.expireGraphics(Date.now());
    if (gone.length === 0) return;
    state.bump();
    opts.persistence.onDirty();
    broadcastStateChange(state.stateVersion, gone);
  }, 250);
  signalTimer.unref?.();
  // What the ticker says changed with no command: a detection transaction
  // (like a belief correction: a version and an audit row) that sends the
  // engine the lines as they go now.
  const tickerSaysNow = (command: string, event: string, detail: Record<string, unknown>): void => {
    const before = state.stateVersion;
    const sv = state.bump();
    opts.persistence.onDirty();
    bridge.send({ command: "ticker.override", target: {}, payload: tickerPayload(state), stateVersion: sv });
    // The engine applies this shortly: ticker.notOnAir waits for it to settle,
    // as it does after a ticker command (the command path's onAccepted).
    signals.onTickerChanged();
    try {
      audit.record({
        kind: "command",
        command,
        event,
        detail,
        stateVersionBefore: before,
        stateVersionAfter: sv,
      });
    } catch {
      // A throw here would leave the timer callback and end the process. A
      // sink that cannot be written is R18's alert to announce (the signal
      // lane reads `audit.sinkOk`); the change has happened and stands.
    }
    broadcastStateChange(sv, ["ticker"]);
  };
  // Review4 step 2: ticker TTLs, enforced here once a second.
  const tickerTimer = setInterval(() => {
    const expired = expireTickerItems(state, Date.now());
    if (expired > 0) tickerSaysNow("system:ticker.expire", "ticker.expired", { expired, remaining: state.tickerItems.length });
  }, 1000);
  tickerTimer.unref?.();
  // v0.4.46 row 71: the feeds. What they say goes on when it is not what is
  // on; how each of them is, is news to the boards alone.
  const tellNews = (): void => {
    const was = tickerLine(state);
    const news = opts.news!.headlines();
    if (news !== null) takeNews(state, news);
    if (JSON.stringify(tickerLine(state)) === JSON.stringify(was)) broadcastStateChange(state.stateVersion, ["ticker"]);
    else tickerSaysNow("system:ticker.news", "ticker.news", { lines: tickerLine(state).length });
  };
  const wsBridge = new WsRenderBridge();

  // -- Review4 step 7b: adoption after a control-plane restart -------------
  // Present only when this process restored a journal. `resolved` once the
  // first engine has said hello (or never did, within the wait): from then
  // on every connection is review4's case A or E, as before.
  const recovery = opts.restart
    ? {
        journal: opts.restart.journal,
        // Commands wait for the hello only when the journal says a show was
        // running: there is then a show that a command could disturb before
        // it is adopted. The timer only unlocks commands; a hello after it
        // still adopts (review4 1.3).
        lockedUntil:
          opts.restart.journal.journal["showState"] === "RUNNING" ? Date.now() + (opts.restart.lockMs ?? 15_000) : 0,
        resolved: false,
      }
    : null;
  const recovering = (): boolean => recovery !== null && !recovery.resolved;
  const commandsLocked = (): boolean => recovering() && Date.now() < recovery!.lockedUntil;
  /** Read-only commands are answered while recovering. */
  const RECOVERY_EXEMPT = new Set(["system.status", "show.getState", "system.telemetry.subscribe", "system.telemetry.unsubscribe"]);

  function recoveryRow(event: string, detail: Record<string, unknown>, before: number): void {
    try {
      audit.record({
        kind: "command",
        command: "engine:hello",
        event,
        detail,
        stateVersionBefore: before,
        stateVersionAfter: state.stateVersion,
      });
    } catch {
      // R18's alert announces a sink that cannot be written; the adoption,
      // or its refusal, stands.
    }
  }

  /** Review4 case C: hold this render connection unregistered (no resync, so
   * nothing stops the engine's show; the picture stays), raise the alert, and
   * audit the refusal. The operator's `show.load` or `show.unload` releases it. */
  function holdUnidentified(
    session: ClientSession,
    handshake: (adopted: boolean) => void,
    reason: string,
    hello: EngineHelloFrame,
  ): void {
    session.heldHandshake = handshake;
    session.heldHello = hello;
    unidentifiedHold = { reason };
    signals.unidentified(reason, null);
    try {
      audit.record({
        kind: "command",
        command: "engine:hello",
        event: "controlPlane.refused",
        detail: { reason, engineInstanceId: hello.engineInstanceId, package: hello.package, viewItem: hello.viewItem },
        stateVersionBefore: state.stateVersion,
        stateVersionAfter: state.stateVersion,
      });
    } catch {
      // A row that cannot be written is R18's alert to announce.
    }
  }
  function releaseHeldHandshakes(command: string): void {
    // The operator's choice ends the hold even with no engine connected now:
    // the control plane's state is the one to resync from here on.
    let released = unidentifiedHold !== null;
    unidentifiedHold = null;
    for (const client of clients.values()) {
      const held = client.heldHandshake;
      if (!held || client.closed) continue;
      client.heldHandshake = null;
      client.heldHello = null;
      held(command === "show.adopt");
      released = true;
    }
    if (released) signals.unidentified(null, `the operator took control (${command})`);
  }

  /** Review4 case C, the operator's third choice: `show.adopt {force: true}`
   * takes over the held render node's show as it runs, from its hello. No
   * rundown is known (every item IDLE but the one on the View), nothing of a
   * journal is restored, and preflight is not re-run. */
  function adoptHeld(): Record<string, unknown> {
    const held = [...clients.values()].find((c) => !c.closed && c.heldHandshake && c.heldHello);
    if (!held || !held.heldHello) throw new CpError("E_FORBIDDEN_STATE", "no render node is held to adopt");
    const hello = held.heldHello;
    if (!hello.showRunning || hello.package === null) {
      throw new CpError("E_FORBIDDEN_STATE", "the held render node is running no show to adopt");
    }
    let pkg: PackageInfo;
    try {
      pkg = indexPackage(hello.package.path, readReport(hello.package.path));
    } catch (err) {
      throw new CpError("E_NOT_FOUND", `the held render node's package cannot be read: ${err instanceof Error ? err.message : String(err)}`);
    }
    const before = state.stateVersion;
    const reason = unidentifiedHold?.reason ?? null;
    const out = state.adopt(pkg, hello, {}, Date.now());
    syncShowRecord({ adopted: true });
    automation.load(pkg);
    routinesAsKept();
    try {
      audit.record({
        kind: "command",
        command: "show.adopt",
        event: "controlPlane.adopted",
        detail: {
          forced: true,
          heldFor: reason,
          engineLastApplied: hello.lastAppliedStateVersion,
          adoptedVersion: state.stateVersion,
          preflight: "not re-run",
          package: hello.package,
        },
        stateVersionBefore: before,
        stateVersionAfter: state.stateVersion,
      });
    } catch {
      // A row that cannot be written is R18's alert to announce.
    }
    signals.restarted({
      show: `${pkg.showId} at ${hello.package.path}, by the operator's force (no rundown was known)`,
      automationDropped: null,
      correctedToDone: out.correctedToDone,
      recordMismatch: false,
      recording: hello.recording,
    });
    return { adopted: { packagePath: hello.package.path, viewItem: hello.viewItem } };
  }

  function notAdopted(reason: string, detail: Record<string, unknown>): void {
    recovery!.resolved = true;
    recoveryRow("controlPlane.notAdopted", { reason, ...detail }, state.stateVersion);
    if (reason !== "engineNotRunning") {
      opts.warn?.(`the restarted control plane did not adopt the engine's show (${reason}); it resyncs as before`);
    }
  }

  /**
   * Review4 1.3, decided on the first hello after a restart. Adopts (case B)
   * when the engine is running the package the journal names, at the same
   * load generation, and the journal says a show was running. Otherwise the
   * engine gets today's resync, and why is audited: an engine not running is
   * case D (UNLOADED; a saved file alone never starts a show), anything else
   * case C, whose refusal is a later PR's (7b-ii). Returns whether it adopted.
   */
  function recover(hello: EngineHelloFrame): RecoveryDecision {
    const j = recovery!.journal;
    const body = j.journal;
    const reason = !hello.showRunning
      ? "engineNotRunning"
      : body["showState"] !== "RUNNING"
        ? "journalNotRunning"
        : hello.package === null
          ? "engineHasNoPackage"
          : j.manifestIdentity?.packagePath !== hello.package.path ||
              body["packageLoadStateVersion"] !== hello.package.loadStateVersion
            ? "identity"
            : null;
    const identities = {
      journal: { path: j.manifestIdentity?.packagePath ?? null, loadStateVersion: body["packageLoadStateVersion"] ?? null },
      engine: hello.package,
    };
    if (reason !== null) {
      notAdopted(reason, identities);
      // Case D: the engine runs nothing; today's resync is right. Case C: it
      // runs a show this control plane cannot identify; a resync would stop
      // it (a non-RUNNING snapshot stops the engine's clock), so refuse.
      return reason === "engineNotRunning" ? { kind: "resync" } : { kind: "refuse", reason };
    }
    let pkg: PackageInfo;
    try {
      pkg = indexPackage(hello.package!.path, readReport(hello.package!.path));
    } catch (err) {
      notAdopted("index", { ...identities, error: err instanceof Error ? err.message : String(err) });
      return { kind: "refuse", reason: "index" };
    }
    const before = state.stateVersion;
    const out = state.adopt(pkg, hello, body, Date.now());
    syncShowRecord({ adopted: true });
    automation.load(pkg);
    routinesAsKept();
    recovery!.resolved = true;
    opts.persistence.flushNow();
    recoveryRow(
      "controlPlane.adopted",
      {
        journalVersion: before,
        engineLastApplied: hello.lastAppliedStateVersion,
        adoptedVersion: state.stateVersion,
        journalAgeMs: Math.max(0, Date.now() - j.recoveredAt),
        // Rule actions queued or timed at the crash: dropped, never fired
        // late (the user's ruling of 2026-11-16 23:45).
        automationDropped: typeof body["automationBacklog"] === "number" ? body["automationBacklog"] : null,
        correctedToDone: out.correctedToDone,
        recordMismatch: out.recordMismatch,
        preflight: "not re-run",
        package: hello.package,
      },
      before,
    );
    signals.restarted({
      show: `${pkg.showId} at ${hello.package!.path}`,
      automationDropped: typeof body["automationBacklog"] === "number" ? body["automationBacklog"] : null,
      correctedToDone: out.correctedToDone,
      recordMismatch: out.recordMismatch,
      recording: hello.recording,
    });
    return { kind: "adopt" };
  }

  // -- Review4 step 7c: re-issue the outputs after an engine restart -------
  // A new engine process (a new `engineInstanceId`, case E) holds no take and
  // no stream: a resync carries no output state, so the control plane, which
  // still believes them on, re-sends the starts it accepted, once the new
  // engine has applied the resync (the show is running there again). The
  // payloads are kept here, in the server, never in `ControlPlaneState`: a
  // `stream.start` URL can carry a stream key, and the state is journaled and
  // served to clients. A re-issue is the same intent sent again, not a new
  // command: the belief does not change, and it goes out as a detection
  // transaction (a version, an audit row, the command's own window), as the
  // ticker's TTL expiry does. Guests are re-issued too (case E).
  //
  // From the hello to the delivery the re-issue is owed (`reissueOwed`): kept
  // here, not on the render session, so a restarted engine whose connection
  // drops before it applied its resync is still owed it when it reconnects.
  // What goes out is decided at the delivery, from the belief then, so a stop
  // accepted meanwhile is not undone. The signal lane claims each owed
  // output until then (`onReissueOwed`): the new engine's first reports read
  // no take and no stream, outputs not yet re-sent, and must neither correct
  // the belief nor raise `record.failed`.
  const lastStart: {
    record: Record<string, unknown> | null;
    stream: Record<string, unknown> | null;
    /** Where that stream goes (v0.4.46 row 42), with its keys: held here
     * only. Null for one on an address of its own, or on the show's. */
    places: StreamTargets | null;
    /** Each connected guest's `guest.connect` payload, by guest id: its
     * `whipUrl` is held here only, never journaled, served or logged. */
    guests: Map<string, Record<string, unknown>>;
  } = {
    record: null,
    stream: null,
    places: null,
    guests: new Map(),
  };
  const streamPlacesNow = (start: Record<string, unknown>): StreamTargets | null =>
    ownStreamUrl(start) === null ? (opts.streamPlaces?.targets() ?? null) : null;
  function rememberOutputStart(command: string, payload: Record<string, unknown>): void {
    if (command === "record.start") lastStart.record = { ...payload };
    else if (command === "stream.start") {
      lastStart.stream = { ...payload };
      lastStart.places = streamPlacesNow(payload);
    } else if (command === "stream.place.set" && lastStart.stream !== null) {
      lastStart.places = streamPlacesNow(lastStart.stream) ?? lastStart.places;
    }
    else if (command === "record.stop") lastStart.record = null;
    else if (command === "stream.stop") lastStart.stream = null;
    else if (command === "guest.connect") lastStart.guests.set(String(payload["guestId"]), { ...payload });
    else if (command === "guest.disconnect") lastStart.guests.delete(String(payload["guestId"]));
    else if (command === "show.stop" || command === "show.load" || command === "show.unload") {
      lastStart.record = null;
      lastStart.stream = null;
    }
  }
  let reissueOwed = false;
  /** What a restarted engine is owed now: the outputs believed on, as started. */
  function owedReissue(): Reissue {
    const running = state.showState === "RUNNING";
    return {
      record: running && state.recordState === "recording" ? lastStart.record : null,
      stream: running && state.streamState === "live" ? lastStart.stream : null,
      // Guests are owed whatever the show's state: one may be connected before air.
      guests: [...state.guests.keys()]
        .map((id) => lastStart.guests.get(id))
        .filter((p): p is Record<string, unknown> => p !== undefined),
    };
  }
  function deliverReissue(): void {
    reissueOwed = false;
    reissueOutputs(owedReissue());
    signals.onReissueDelivered();
  }
  function reissueOutputs(r: Reissue): void {
    const starts: Array<["record.start" | "stream.start", Record<string, unknown> | null]> = [
      ["record.start", r.record],
      ["stream.start", r.stream],
    ];
    for (const [command, payload] of starts) {
      if (payload === null) continue;
      const before = state.stateVersion;
      const sv = state.bump();
      opts.persistence.onDirty();
      // v0.4.46 row 42: a stream goes where the operator has it go now, unless
      // it was given an address of its own. With nothing to go by now (the key
      // file was taken away), where it went: never on to the show's address.
      const own = ownStreamUrl(payload) !== null;
      const targets = command === "stream.start" ? (streamPlacesNow(payload) ?? lastStart.places) : null;
      bridge.send({ command, target: {}, payload: { ...payload, ...targets }, stateVersion: sv });
      signals.onAccepted(command, sv);
      try {
        audit.record({
          kind: "command",
          command: `system:${command}`,
          event: command === "record.start" ? "record.reissued" : "stream.reissued",
          detail: {
            reason: "the engine restarted",
            outputId: (payload["outputId"] as string | undefined) ?? null,
            // Never the URL itself: it can carry a stream key.
            ...(command === "stream.start" ? { url: own ? "(set; not logged)" : null } : {}),
          },
          stateVersionBefore: before,
          stateVersionAfter: sv,
        });
      } catch {
        // A row that cannot be written is R18's alert to announce; the
        // re-issue has happened and stands.
      }
    }
    // Review4 case E's guests: a guest the control plane believes connected
    // is connected again, as it was started, and muted again if it was. The
    // engine keeps no other guest state (layout, placeholder and return
    // configuration have no engine effect).
    for (const payload of r.guests) {
      const guestId = String(payload["guestId"]);
      const guest = state.guests.get(guestId);
      if (guest === undefined) continue;
      const before = state.stateVersion;
      const sent: string[] = [];
      // v0.4.46 row 90: by the name they have now.
      const { displayName: _then, ...rest } = payload;
      const now: Record<string, unknown> = guest.displayName === undefined ? rest : { ...rest, displayName: guest.displayName };
      const directives: Array<[string, Record<string, unknown>]> = [["guest.connect", now]];
      if (guest.letIn) now["letIn"] = { [guestId]: true };
      if (guest.muted) directives.push(["guest.mute", { guestId, muted: true }]);
      // v0.4.46 row 38: and their levels, in the program and in their ears.
      for (const bus of ["guest", "guestReturn"]) {
        const level = state.audioBuses.get(`${bus}:${guestId}`);
        if (level === undefined) continue;
        const own = bus === "guest" ? {} : { muted: level.muted }; // `guest.mute` is the other's
        directives.push(["audio.bus.set", { bus, guestId, ...own, ...(level.gainDb !== undefined && { gainDb: level.gainDb }) }]);
      }
      let sv = before;
      for (const [command, p] of directives) {
        sv = state.bump();
        bridge.send({ command, target: {}, payload: p, stateVersion: sv });
        sent.push(command);
      }
      opts.persistence.onDirty();
      try {
        audit.record({
          kind: "command",
          command: "system:guest.connect",
          event: "guest.reissued",
          // Never the WHIP URL: it names the guest's media session.
          detail: { reason: "the engine restarted", guestId, sent, whipUrl: "(set; not logged)" },
          stateVersionBefore: before,
          stateVersionAfter: sv,
        });
      } catch {
        // A row that cannot be written is R18's alert to announce.
      }
    }
  }

  // -- Review4 step 7a: the engine's hello ----------------------------------
  // The instance the last hello named, and when an engine that had said hello
  // last went away. A new instance id is a new engine process: review4's case
  // E, audited here as `engine.restarted`. A reconnect of the same process is
  // not. (Adoption, case B, and what a restarted engine is re-issued, are
  // steps 7b and 7c.)
  let lastEngineInstanceId: string | null = null;

  // AC-5: the show's dropped-frame record. Opened when the show is RUNNING
  // and none is, closed when it is not; checked as each command gives up
  // its turn and at each engine report (so no path to or from RUNNING is
  // missed by more than a report).
  state.mediaRoot = opts.mediaDir ?? null;
  const showRecords = opts.showRecordDir
    ? new ShowRecords(opts.showRecordDir, opts.warn ?? ((m) => console.warn(m)))
    : null;
  function syncShowRecord(how: { adopted?: boolean; ended?: "show.stop" | "cp-shutdown" } = {}): void {
    if (!showRecords) return;
    const now = Date.now();
    const running = state.showState === "RUNNING" && how.ended === undefined;
    if (running && !showRecords.active) {
      const last = world.last;
      const fresh = last !== null && now - last.receivedAt <= ENGINE_TELEMETRY_TTL_MS && !how.adopted;
      showRecords.start({
        at: now,
        showId: state.pkg?.showId ?? null,
        packagePath: state.pkg?.packagePath ?? null,
        houseRate: state.pkg?.houseRate ?? opts.houseRate ?? null,
        engine: fresh ? { instanceId: lastEngineInstanceId, droppedFramesTotal: last!.frame.droppedFramesTotal } : null,
        adopted: how.adopted === true,
      });
    } else if (!running && showRecords.active) {
      const rec = showRecords.end(now, how.ended ?? "show.stop");
      if (rec) (opts.showRecordLog ?? ((l: string) => console.log(l)))(rec.summary);
    }
  }
  /** Review4 case C: in force from a refusal until the operator takes
   * control (show.load or show.unload). While it is, every render connection
   * waits for its hello, so an engine that reconnects mid-hold is held again
   * rather than resynced off air. */
  let unidentifiedHold: { reason: string } | null = null;
  /** A render connection has been resynced by this process. */
  let engineResynced = false;
  let engineGoneAt: number | null = null;
  function noteHello(render: NonNullable<ClientSession["render"]>, hello: EngineHelloFrame): void {
    render.hello = hello;
    const previous = lastEngineInstanceId;
    lastEngineInstanceId = hello.engineInstanceId;
    if (previous === null || previous === hello.engineInstanceId) return;
    // The operator's order of 2026-12-07: a visible note when the restart
    // dropped the operator's audio settings.
    signals.onEngineRestarted();
    // Step 7c: a restarted engine is owed the outputs believed on.
    {
      const owed = owedReissue();
      if (owed.record !== null || owed.stream !== null || owed.guests.length > 0) {
        reissueOwed = true;
        signals.onReissueOwed([
          ...(owed.record !== null ? (["record"] as const) : []),
          ...(owed.stream !== null ? (["stream"] as const) : []),
        ]);
        // The engine says hello first on every connection, so its resync is
        // normally acknowledged after this, and the re-issue waits for that
        // (`noteApplied`). If the resync was already applied, send them now.
        const lastResync = render.resyncs[render.resyncs.length - 1];
        const applied = lastResync !== undefined && render.lastApplied !== null && render.lastApplied >= lastResync;
        if (applied) deliverReissue();
      }
    }
    try {
      audit.record({
        kind: "command",
        command: "engine:hello",
        event: "engine.restarted",
        detail: {
          previousInstanceId: previous,
          instanceId: hello.engineInstanceId,
          startedAtMs: hello.startedAtMs,
          downMs: engineGoneAt === null ? null : Math.max(0, Date.now() - engineGoneAt),
        },
        stateVersionBefore: state.stateVersion,
        stateVersionAfter: state.stateVersion,
      });
    } catch {
      // A row that cannot be written is R18's alert to announce; it must not
      // leave the engine's frame handler.
    }
  }
  const bridge: RenderBridge = opts.bridge ?? wsBridge;
  const rateLimiter = new RateLimiter();

  const clients = new Map<string, ClientSession>();
  const engineEventListeners = new Set<(frame: AudioLevelCrossingFrame) => void>();

  // -- SPEC §5.9.5: the quiescence acknowledgement -------------------------
  // `show.stop` waits for a render node to confirm it applied its directive.
  // Waiters resolve on the ack, or false on timeout / no node.
  //
  // An `exact` waiter (show.stop, v0.4.8 row 6) resolves only on the
  // acknowledgement of its own version, and never on a resync's: during the
  // wait the control plane's version IS the stop's, so a reconnect's (or a
  // gap's) `show.resync` is stamped with it, and its acknowledgement says
  // nothing about the stop, which the resync does not carry (§5.9.6). The
  // others resolve on any version at or above theirs.
  const ackWaiters = new Set<{ version: number; exact: boolean; resolve: (acked: boolean) => void }>();
  // SPEC v0.4.44 row 7: replies waiting on their own directive's outcome, and
  // the render nodes' recent refusals by stateVersion (a wait checks these
  // first, as it checks the acknowledgements already in).
  const outcomeWaiters = new Set<{ version: number; settle: (outcome: DirectiveOutcome) => void }>();
  const recentRefusals = new Map<number, { code: ErrorCode; reason: string }>();
  function settleOutcome(version: number, outcome: DirectiveOutcome): void {
    for (const waiter of [...outcomeWaiters]) if (waiter.version === version) waiter.settle(outcome);
  }

  // -- SPEC v0.4.44 row 9 (C3b): an outcome that comes after the reply -------
  // A command that replied `applied: false` (no outcome within the bound) is
  // kept, the last LATE_OUTCOMES_KEPT of them, until its directive's outcome
  // comes. Applied late: its sender is told. Refused late: undone as row 7
  // undoes a refusal in time (three-way, one bump, one stateChange, the
  // render nodes resynced when something later changed it again), audited
  // `directive.refusedLate`, and its sender is told. The push carries no
  // `requestId` (a frame with one is a response, §5.4): `forRequest` names it.
  const unconfirmed = new Map<number, UnconfirmedCommand>();
  function keepUnconfirmed(pending: UnconfirmedCommand): void {
    unconfirmed.set(pending.stateVersion, pending);
    if (unconfirmed.size > (opts.lateOutcomesKept ?? LATE_OUTCOMES_KEPT)) unconfirmed.delete(unconfirmed.keys().next().value!);
  }
  type LateOutcome =
    | { outcome: "applied" }
    | { outcome: "refused"; code: ErrorCode; reason: string; restored: string[]; conflicted: string[] };
  function pushOutcome(pending: UnconfirmedCommand, outcome: LateOutcome): void {
    const client = clients.get(pending.connectionId);
    if (!client || client.closed || client.render !== null) return;
    const frame: CommandOutcomeFrame = {
      v: PROTOCOL_VERSION,
      kind: "commandOutcome",
      forRequest: pending.requestId,
      command: pending.command,
      stateVersion: pending.stateVersion,
      ...outcome,
    };
    client.push(frame);
  }
  /**
   * v0.4.46 row 52: what is still held open by a connection that is gone. Its
   * mute was not accepted, or was refused and undone, now or later. It is
   * muted here whatever the reason, and a render node that is connected is told
   * by a resync; one that is not has it in its first.
   */
  function shutWhatIsLeft(): void {
    const left = [...state.heldOpen].filter(([, held]) => held.by === null || !clients.has(held.by)).map(([key]) => key);
    if (left.length === 0) return;
    const keys = state.captureKeys();
    for (const key of left) state.shut(key);
    state.bump();
    opts.persistence.onDirty();
    broadcastStateChange(state.stateVersion, state.keysChangedSince(keys));
    (opts.warn ?? ((m: string) => console.warn(m)))(`mute: ${left.join(", ")} was held open by a connection that is gone, and its mute was not taken: muted by a resync`);
    for (const c of [...clients.values()]) c.render?.resync("a mute that was not taken");
  }
  function lateApplied(version: number): void {
    const pending = unconfirmed.get(version);
    if (pending === undefined) return;
    unconfirmed.delete(version);
    pushOutcome(pending, { outcome: "applied" });
  }
  function lateRefused(version: number, code: ErrorCode, reason: string): void {
    const pending = unconfirmed.get(version);
    if (pending === undefined) return;
    unconfirmed.delete(version);
    const before = state.stateVersion;
    const keys = state.captureKeys();
    const undo = state.restoreOnAir(pending.before, pending.after);
    if (undo.restored.length > 0) {
      state.bump();
      opts.persistence.onDirty();
      broadcastStateChange(state.stateVersion, state.keysChangedSince(keys));
    }
    if (undo.conflicted.length > 0) deps.onRefusalNotUndone?.(pending.command, pending.stateVersion, undo.conflicted);
    audit.tryRecord({
      kind: "command",
      command: "engine:refused",
      event: "directive.refusedLate",
      detail: { command: pending.command, stateVersion: pending.stateVersion, code, reason, restored: undo.restored, conflicted: undo.conflicted },
      stateVersionBefore: before,
      stateVersionAfter: state.stateVersion,
    });
    pushOutcome(pending, { outcome: "refused", code, reason, restored: undo.restored, conflicted: undo.conflicted });
    shutWhatIsLeft();
  }

  // -- SPEC v0.4.44 row 2 (split-brain finding C2): a dropped directive ------
  // A connected render node whose socket is backed up does not take a
  // directive (the bridge never blocks dispatch). The operator has been told
  // ok, so the drop is counted, audited and raised, and the node is resynced
  // (each connection's `onDrop`). The highest stateVersion dropped and not yet
  // carried by an applied resync; the alert stands while it is set.
  let dropUnhealed: number | null = null;
  const backpressured = opts.renderBackpressured ?? ((bufferedAmount: number) => bufferedAmount > 256 * 1024);

  function noteDropped(session: ClientSession, frame: RenderDirective): void {
    state.directivesDropped += 1;
    dropUnhealed = Math.max(dropUnhealed ?? 0, frame.stateVersion);
    audit.tryRecord({
      kind: "command",
      outcome: "rejected",
      role: session.role,
      tokenId: session.tokenId,
      command: frame.command,
      event: "render.directiveDropped",
      stateVersionBefore: frame.stateVersion,
      stateVersionAfter: state.stateVersion,
      detail: { seq: frame.seq, reason: "backpressure", droppedTotal: state.directivesDropped },
    });
    lane.raise(
      ALERT.directiveDropped,
      "warning",
      `the render node did not take ${frame.command} (stateVersion ${frame.stateVersion}): its connection was backed up, so what is on air may not match this control plane until the node is resynced`,
    );
  }

  function noteApplied(session: ClientSession, version: number): void {
    if (!session.render) return;
    const prev = session.render.lastApplied;
    if (prev !== null && version <= prev) return; // stale ack: log and ignore
    session.render.lastApplied = version;
    const ownAck = !session.render.resyncs.includes(version);
    // v0.4.44 row 2: a resync carries everything up to its stateVersion, so an
    // applied one at or past the highest dropped version heals the drop.
    if (!ownAck && dropUnhealed !== null && version >= dropUnhealed) {
      dropUnhealed = null;
      lane.clear(ALERT.directiveDropped.id, `the render node applied show.resync at stateVersion ${version}`);
    }
    signals.onApplied(version, !ownAck);
    // Step 7c: the restarted engine applied its resync; send it the starts.
    if (!ownAck && reissueOwed) deliverReissue();
    if (ownAck) {
      session.render.acked.push(version);
      if (session.render.acked.length > 64) session.render.acked.shift();
      settleOutcome(version, { kind: "applied" });
      lateApplied(version);
    }
    for (const waiter of [...ackWaiters]) {
      const met = waiter.exact ? ownAck && version === waiter.version : version >= waiter.version;
      if (met) {
        ackWaiters.delete(waiter);
        waiter.resolve(true);
      }
    }
  }

  function renderSessions(): ClientSession[] {
    return [...clients.values()].filter((c) => c.render !== null && !c.closed);
  }
  // show.start waits for a connected engine to have applied the load.
  state.engineStatus = () => {
    const nodes = renderSessions();
    const applied = nodes.reduce<number | null>((m, n) => (n.render!.lastApplied === null ? m : Math.max(m ?? -1, n.render!.lastApplied)), null);
    const fresh = world.last !== null && Date.now() - world.last.receivedAt <= ENGINE_TELEMETRY_TTL_MS ? world.last.frame : null;
    const outputs =
      fresh === null
        ? null
        : {
            streamTransportState: fresh.streamTransportState ?? "none",
            recordTake: fresh.recordTake ?? { state: "none", reason: null },
            streamBaseFrame: fresh.streamBaseFrame ?? null,
          };
    return { connected: nodes.length > 0, applied, outputs };
  };

  async function waitForGrace(ms: number, version: number, exact = false): Promise<boolean> {
    const nodes = renderSessions();
    if (nodes.length === 0) return false; // nothing can acknowledge
    const already = exact
      ? nodes.some((n) => n.render!.acked.includes(version))
      : nodes.some((n) => (n.render!.lastApplied ?? -1) >= version);
    if (already) return true;
    return new Promise<boolean>((resolve) => {
      const waiter = { version, exact, resolve };
      ackWaiters.add(waiter);
      const timer = setTimeout(() => {
        ackWaiters.delete(waiter);
        resolve(false);
      }, ms);
      timer.unref?.();
    });
  }

  /**
   * SPEC v0.4.44 row 7: what the render nodes did with the directive sent at
   * exactly `version`, within `ms`: the first answer from any node, or
   * `unconfirmed` when none answers in time or none is connected.
   */
  function awaitOutcome(version: number, ms: number): Promise<DirectiveOutcome> {
    const nodes = renderSessions();
    if (nodes.length === 0 || ms <= 0) return Promise.resolve({ kind: "unconfirmed" });
    if (nodes.some((n) => n.render!.acked.includes(version))) return Promise.resolve({ kind: "applied" });
    const refused = recentRefusals.get(version);
    if (refused !== undefined) return Promise.resolve({ kind: "refused", ...refused });
    return new Promise<DirectiveOutcome>((resolve) => {
      const waiter = {
        version,
        settle: (outcome: DirectiveOutcome): void => {
          clearTimeout(timer);
          outcomeWaiters.delete(waiter);
          resolve(outcome);
        },
      };
      const timer = setTimeout(() => waiter.settle({ kind: "unconfirmed" }), ms);
      timer.unref?.();
      outcomeWaiters.add(waiter);
    });
  }

  const guestCalls = new GuestCalls({
    api: opts.mediaApi ?? null,
    links: state.guestLinks,
    ended: (guestId, calls) => {
      audit.tryRecord({ kind: "auth", event: "media.callEnded", outcome: "ok", role: null, tokenId: null, reason: null, detail: { guestId, calls } });
    },
    warn: opts.warn ?? ((m) => console.warn(m)),
  });

  const deps: DispatchDeps = {
    state,
    guestCalls,
    adoptHeld: () => adoptHeld(),
    bridge,
    persistence: opts.persistence,
    rateLimiter,
    showStopGraceMs: opts.showStopGraceMs ?? 2000,
    houseRate: opts.houseRate,
    // SPEC §10.7: every control-plane action reaches the audit log. A ceiling
    // decision is one — it is the control plane deciding, on its own authority
    // and without asking anyone, how long a load may take. `warn` for a
    // refusal, `info` for a run: a refusal is an operator-visible outcome, a
    // run is a fact you want to be able to count afterwards.
    ...(opts.streamPlaces !== undefined && { streamPlaces: opts.streamPlaces }),
    ...(opts.chat !== undefined && { chat: opts.chat }),
    ...(opts.news !== undefined && { news: opts.news }),
    // The evaluator, below, has the one command path.
    routines: new Routines({
      desk: state.routineDesk,
      execute: (req) => execute(req),
      changed: () => broadcastStateChange(state.stateVersion, ["routines"]),
    }),
    recordBoundDecision: (d) => {
      audit.record({
        kind: "preflight",
        event: d.event,
        outcome: d.outcome === "refused" ? "rejected" : "ok",
        errorCode: d.outcome === "refused" ? "E_PREFLIGHT_FAILED" : null,
        detail: { ...d, severity: d.outcome === "refused" ? "warn" : "info" },
      });
    },
    waitForAck: (ms, stateVersion) => waitForGrace(ms, stateVersion, true),
    // SPEC v0.4.44 row 2: a command that sends a directive needs a render node to reach.
    ...(opts.acceptCommandsWithoutRenderNode || opts.bridge !== undefined ? {} : { renderNodeCount: () => wsBridge.renderNodeCount() }),
    onSent: (command, stateVersion) => signals.onAccepted(command, stateVersion),
    awaitOutcome: (stateVersion) => awaitOutcome(stateVersion, opts.commandOutcomeWaitMs ?? COMMAND_OUTCOME_WAIT_MS),
    onUnconfirmed: (pending) => keepUnconfirmed(pending),
    // SPEC v0.4.44 row 7: a refusal whose change something later changed
    // again. The render nodes are resynced from the control plane's state as
    // it stands, so the air converges on it; audited and warned.
    onRefusalNotUndone: (command, stateVersion, conflicted) => {
      audit.tryRecord({
        kind: "command",
        command: "engine:refused",
        event: "directive.refusalNotUndone",
        detail: { command, stateVersion, conflicted },
        stateVersionBefore: state.stateVersion,
        stateVersionAfter: state.stateVersion,
      });
      (opts.warn ?? ((m: string) => console.warn(m)))(
        `the render node refused ${command} (stateVersion ${stateVersion}), and ${conflicted.join(", ")} changed again since, so they were not undone; the render nodes are resynced from the control plane's state`,
      );
      for (const node of renderSessions()) node.render!.resync("refusalNotUndone");
    },
    warn: opts.warn ?? ((m) => console.warn(m)),
  };
  const registry = buildRegistry(deps);

  // -- The ONE command path (Prompt 11 WU1) ----------------------------------
  // A session's command and an automation rule's action both run here:
  // dispatch() (preconditions, the one stateVersion bump, directives), then
  // the audit row, then the §5.4.1 stateChange, then the automation
  // evaluator hears what changed. An automation action is a command — same
  // preconditions, same audit, same acknowledgement rules — so it must not
  // have a second path (Prompt 11 §9).
  interface CommandRun {
    envelope: Envelope;
    role: Role;
    tokenId: string | null;
    connectionId: string;
    intentSource: string | null;
    systemHooks?: SystemHooks;
    /** Set when a rule (or autoFollow) is acting: audited as kind "automation". */
    automation?: { actor: string; event: string; detail: Record<string, unknown>; cause: Cause; begun?: ActionRequest["begun"]; wanted?: (() => boolean) | undefined };
  }
  type CommandResult = { ok: true; stateVersion: number; data: Record<string, unknown> } | { ok: false; error: CpError };

  // §13.3 (v0.4.7): a rule's action is exempt from §10.7's command limiter.
  // That limiter (10 per burst, 5/s per connection per command family) is
  // flood protection for sessions. Applied to a rule — which dispatches on its
  // own connection, `automation:<ruleId>` — it refused the rule's 11th action
  // in a burst, below §13.3 #3's once per frame (WU7's finding; the user's
  // decision of 2026-09-27). Automation has its own bounds: once per frame
  // per rule (§13.3 #3), preflight's cycle refusal (§13.4), and the runtime's
  // self-trigger suppression.
  // SPEC v0.4.44 row 7: nor does a rule's action wait for its directive's
  // outcome: no operator waits on it.
  const { rateLimiter: _sessionsOnly, awaitOutcome: _operatorsWait, onUnconfirmed: _nothingToKeep, ...automationDeps } = deps;

  // SPEC v0.4.44 row 8 (split-brain finding C5): one command at a time,
  // across every connection and every rule, first come first served. A
  // command holds its turn until its change is complete and gives it up
  // before its reply waits on the render node (row 7), or as it fails.
  const commandQueue = new CommandQueue();

  async function runCommand(run: CommandRun): Promise<CommandResult> {
    const turn = await commandQueue.acquire();
    // AC-5: a command that started or stopped the show opens or closes its
    // record as it gives up its turn, before its reply waits on the engine.
    const release = (): void => {
      syncShowRecord();
      turn();
    };
    try {
      return await runInTurn(run, release);
    } finally {
      release();
    }
  }

  async function runInTurn(run: CommandRun, release: () => void): Promise<CommandResult> {
    const { envelope } = run;
    if (run.automation?.wanted?.() === false) return { ok: false, error: new CpError("E_FORBIDDEN_STATE", "it was stopped before its turn came") };
    const before = state.stateVersion;
    const snapBefore = snapshot(state);
    const keys = state.captureKeys();
    // Review4 step 5 (the user's ruling of 2026-11-16 23:45): an on-air
    // command's audit row cannot reject it. A failed write raises
    // `audit.sinkFailed` (the lane reads `sinkOk`) and the reply stands.
    // Every other command keeps R18's behaviour: the throw is the reply.
    const onAir = ON_AIR_COMMANDS.has(resolveCommand(envelope.command)?.command ?? envelope.command);
    const write = (rec: Parameters<AuditLog["record"]>[0]): void => {
      if (onAir) audit.tryRecord(rec);
      else audit.record(rec);
    };
    try {
      // Review4 step 7b: while a restarted control plane waits for the
      // engine's hello, a command could disturb the show it is about to
      // adopt. E_RECOVERING (SPEC §16, v0.4.12 row 1): retry after the hello.
      // `details.reason` stays "recovering", as it was under E_FORBIDDEN_STATE.
      const name = resolveCommand(envelope.command)?.command ?? envelope.command;
      if (commandsLocked() && !RECOVERY_EXEMPT.has(name)) {
        const leftS = Math.ceil((recovery!.lockedUntil - Date.now()) / 1000);
        throw new CpError(
          "E_RECOVERING",
          `the control plane restarted and is waiting for the engine's hello to adopt its show (up to ${leftS} s more)`,
          { reason: "recovering" },
        );
      }
      // What this command changed, for automation: read when its change is
      // complete and before its reply waits on the render node (SPEC v0.4.44
      // row 7). Read after that wait, it held whatever another connection's
      // command changed inside it, and that command's triggers fired twice.
      let snapAfter: Snapshot | undefined;
      const out = await dispatch(run.automation ? automationDeps : deps, registry, {
        connectionId: run.connectionId,
        role: run.role,
        envelope,
        byRule: run.automation !== undefined,
        begun: run.automation?.begun,
        ...(run.systemHooks ? { systemHooks: run.systemHooks } : {}),
        beforeOutcome: () => {
          snapAfter = snapshot(state);
          release();
        },
      });
      const alias = resolveCommand(envelope.command);
      const command = alias?.command ?? envelope.command;
      write({
        kind: run.automation ? "automation" : "command",
        ...(run.automation ? { event: run.automation.event, actor: run.automation.actor, detail: run.automation.detail } : {}),
        outcome: "ok",
        role: run.role,
        tokenId: run.tokenId,
        requestId: envelope.id,
        command,
        rawCommand: alias?.deprecated ? envelope.command : null,
        intentSource: run.intentSource,
        stateVersionBefore: before,
        stateVersionAfter: out.stateVersion,
      });
      // Fan deprecation warnings into every subscriber's own cursor.
      for (const rec of state.drainDeprecations()) {
        for (const client of clients.values()) {
          if (!client.closed && client.render === null) client.pendingDeprecations.push(rec);
        }
      }
      // SPEC §5.4.1: exactly one stateChange per accepted command, carrying
      // the response's stateVersion and observable no later than it. It names
      // the state's keys that changed, never the command (v0.4.46 row 31): a
      // client reads again only what it draws.
      const changed = state.keysChangedSince(keys);
      // Kept apart from the state, as they come with keys (v0.4.46 row 42).
      if (command === "stream.place.set") changed.push("streamPlaces");
      broadcastStateChange(out.stateVersion, changed);
      afterAccepted(command, snapBefore, snapAfter ?? snapshot(state), run.automation?.cause ?? NO_CAUSE);
      rememberOutputStart(command, envelope.payload);
      // v0.4.46 row 81: once the engine has been told to stop reading them.
      if (command === "guest.disconnect") guestCalls.end(String(envelope.payload["guestId"]));
      if (command === "stream.start") opts.chat?.streamBegan();
      if (command === "show.load" || command === "show.unload" || command === "show.adopt") releaseHeldHandshakes(command);
      // §5.9.5: a `show.stop` that returns with outputs still active was not
      // acknowledged, and they are held. The lane announces it (v0.4.8 row 8).
      if (command === "show.stop" && state.outputsActive()) signals.held(out.stateVersion);
      // A routine's steps go as the operator's: what a role that may not make
      // one did is not seen.
      if (!run.automation && roleAllowed(run.role, "routine.set")) deps.routines!.saw(command, envelope.payload);
      hotkeyFired(run.intentSource);
      return { ok: true, stateVersion: out.stateVersion, data: out.data };
    } catch (err) {
      const e = err instanceof CpError ? err : new CpError("E_ENGINE", String(err));
      write({
        kind: run.automation ? "automation" : "command",
        ...(run.automation ? { event: run.automation.event, actor: run.automation.actor, detail: run.automation.detail } : {}),
        outcome: "rejected",
        role: run.role,
        tokenId: run.tokenId,
        requestId: envelope.id,
        command: envelope.command,
        errorCode: e.code,
        errorReason: auditReason(e.message, Object.keys(auth.tokens)),
        intentSource: run.intentSource,
        stateVersionBefore: before,
        stateVersionAfter: state.stateVersion,
      });
      // SPEC v0.4.44 row 7: a refusal by the render node undid the command's
      // change after its bump; subscribers are told the state moved.
      if (state.stateVersion !== before) broadcastStateChange(state.stateVersion, state.keysChangedSince(keys));
      shutWhatIsLeft();
      // The binding fired whether or not the command it carried was accepted.
      hotkeyFired(run.intentSource);
      return { ok: false, error: e };
    }
  }

  // -- The automation evaluator (SPEC §13, AC-25) ---------------------------
  // A rule's action and a routine's step: the one command path, as `operator`
  // — §13.1's "the same preconditions as a human operator's commands".
  async function execute(req: ActionRequest): Promise<ActionOutcome> {
    const r = await runCommand({
      envelope: { v: PROTOCOL_VERSION, id: randomUUID(), command: req.command, payload: req.payload },
      role: "operator",
      tokenId: null,
      connectionId: req.actor,
      intentSource: null,
      automation: { actor: req.actor, event: req.auditEvent, detail: req.detail, cause: req.cause, begun: req.begun, wanted: req.wanted },
    });
    return r.ok ? { ok: true, stateVersion: r.stateVersion } : { ok: false, code: r.error.code, message: r.error.message };
  }
  const automation = new AutomationEvaluator({
    state,
    ...(opts.automationClock ? { clock: opts.automationClock } : {}),
    execute,
    // Review4 step 5: a rule's bookkeeping row never stops the evaluator.
    audit: (rec) =>
      void audit.tryRecord({
        kind: "automation",
        event: rec.event,
        outcome: rec.outcome,
        actor: rec.actor,
        role: "operator",
        tokenId: null,
        ...(rec.command ? { command: rec.command } : {}),
        detail: rec.detail,
        stateVersionBefore: state.stateVersion,
        stateVersionAfter: state.stateVersion,
      }),
  });
  // Review4 step 7b: the journal carries the automation backlog, so an
  // adoption can say how many rule actions a crash dropped.
  opts.persistence.journalExtras?.(() => ({ automationBacklog: automation.backlog() }));

  /**
   * An accepted command changed state: keep the evaluator's lifecycle in step,
   * and raise the triggers the change is. Runs in the same turn as the
   * acceptance, so a trigger is observed the moment its condition became true.
   */
  function afterAccepted(command: string, before: Snapshot, after: Snapshot, cause: Cause): void {
    // v0.4.10 row 6: an adoption is not a transition on air (the show and its
    // item were already running), so no rule hears it, as the automatic
    // adoption, which is no command, fires none. adoptHeld loaded its rules.
    if (command === "show.adopt") return;
    if (command === "show.load" && state.pkg) automation.load(state.pkg);
    else if (command === "show.unload") automation.unload();
    else if (command === "show.start") automation.showStarted();
    else if (command === "show.stop") automation.showStopped();
    // A show that is over, or another, has none of the last one's running.
    if (command === "show.stop") deps.routines!.end();
    else if (command === "show.load" || command === "show.unload") deps.routines!.clear();
    // §13.5 / AC-25 #2: a hold cancels every pending action, in this turn —
    // whichever command engaged it (`automation.hold`, or a `snapshot.recall`
    // restoring a held snapshot).
    const observedAt = automation.now();
    if (!before.automationHold && after.automationHold) {
      automation.holdEngaged(observedAt);
      // The one press that stops what goes by itself (§13.5).
      deps.routines!.end({ by: "itself" });
    }
    routinesAsKept();
    for (const e of stateChanges(before, after)) automation.fire(e, cause, observedAt);
    // B3: mediaStart is control-plane-side — the take whose item goes on air,
    // applied. Only a take puts an item on air (§13.4.1's rows: view.take,
    // view.cut, and view.tbar, whose first move is a take held at the bar,
    // v0.4.46 row 9; snapshot.recall is not a take). A later move of the bar
    // puts nothing new on air, so it raises nothing: what a bar that is let go
    // early brings back had never left (row 80).
    if (command === "view.take" || command === "view.cut" || (command === "view.tbar" && !before.held)) {
      for (const [itemRef, to] of after.itemStates) {
        const from = before.itemStates.get(itemRef) ?? "READY";
        const onAir = (s: string) => s === "LIVE" || s === "PLAYING";
        if (onAir(to) && !onAir(from)) automation.fire({ kind: "mediaStart", itemRef }, cause, observedAt);
      }
    }
  }

  /** The routines there are now: one that begins by itself is a rule, and one that is gone runs no more. */
  function routinesAsKept(): void {
    const routines = state.pkg ? state.rundownPlan()!.routines : [];
    automation.setRoutines(routines.flatMap((r) => ruleOf(r) ?? []));
    for (const id of state.routineDesk.running.keys()) if (!routines.some((r) => r.id === id)) deps.routines!.end({ id });
  }

  /** A guest's picture this new is here, and one that was here and is this old is gone. */
  const GUEST_HERE_MS = 1_000;
  const GUEST_GONE_MS = 10_000;
  /**
   * A guest has joined when their picture is here, and has gone when none has
   * come for a while: a line that stutters is no second arrival. What is here
   * when a control plane first hears of it is no news.
   */
  let guestsHere: Set<string> | undefined;
  function observeGuests(inputs: ReadonlyArray<{ source: string; framesIn: number; ageMs?: number | null | undefined }> = []): void {
    const were = guestsHere;
    const here = inputs
      .filter((i) => i.source.startsWith("guest:") && i.framesIn > 0)
      .filter((i) => (i.ageMs ?? Infinity) < (were?.has(i.source.slice("guest:".length)) ? GUEST_GONE_MS : GUEST_HERE_MS))
      .map((i) => i.source.slice("guest:".length));
    guestsHere = new Set(here);
    if (were) for (const guestId of guestsHere) if (!were.has(guestId)) automation.fire({ kind: "guestJoined", guestId }, NO_CAUSE, automation.now());
  }

  /**
   * A command arrived carrying `intentSource` (`adapter/profile:intent`): the
   * binding named by its intent id fired. `hotkey` rules on that binding fire
   * whatever the carried command's own outcome — the actuation happened.
   */
  function hotkeyFired(intentSource: string | null): void {
    if (!intentSource) return;
    const bindingId = intentSource.slice(intentSource.lastIndexOf(":") + 1);
    automation.fire({ kind: "hotkey", bindingId }, NO_CAUSE, automation.now());
  }

  /**
   * `streamTransportState` as last observed on the §10.1 tick (v0.4.6):
   * `streamHealth` fires on a change TO a transport state. The first value
   * observed is the baseline and fires nothing — after a control-plane
   * restart a stream already live is not news. `none` is a stub (no stream
   * has started), never a state a rule names, but a change FROM it counts:
   * the first stream going live fires a `live` rule.
   */
  let lastTransport: string | undefined;
  function observeTransport(token: string | undefined): void {
    if (token === undefined) return; // an engine build older than the field
    const prev = lastTransport;
    lastTransport = token;
    if (prev === undefined || prev === token) return;
    if (token === "live" || token === "reconnecting" || token === "closed") {
      automation.fire({ kind: "streamHealth", state: token, from: prev }, NO_CAUSE, automation.now());
    }
  }

  /** v0.4.46 row 93: the guests' pages that wait to hear that they stand elsewhere. */
  const stands = new StandWatch((guestId) => state.guestStand(guestId));

  /** SPEC §5.4.1: one stateChange frame per accepted command, to observers. */
  function broadcastStateChange(stateVersion: number, changed: string[]): void {
    const frame = {
      v: PROTOCOL_VERSION,
      kind: "stateChange" as const,
      stateVersion,
      changed,
      state: state.statusSnapshot(renderNodeStatus()),
    };
    for (const client of clients.values()) {
      if (client.closed || client.render !== null) continue; // render nodes get directives, not state frames
      client.push(frame);
    }
    stands.changed();
    emitItemStatus();
  }

  /**
   * SPEC §5.4.1, v0.4.21 row 1: one `itemStatus` frame per rundown item whose
   * state changed since the last frames went out, whatever changed it: a
   * command, automation, or the render node's own `itemEvent` (an item ending,
   * going MISSING or ERROR). The engine's item transitions sent no frame
   * before this. The loop back to whoever authored the item was missing (the
   * v0.5 outline's §3a). `to: null` is an item that left the rundown (a load
   * or an unload).
   */
  const currentItemStates = (): Map<string, string> =>
    new Map([...(state.pkg?.items.keys() ?? [])].map((id) => [id, state.itemStateOf(id)]));
  let sentItemStates = currentItemStates();
  function emitItemStatus(): void {
    const now = currentItemStates();
    const frames: Array<Record<string, unknown>> = [];
    for (const [itemRef, to] of now) {
      const from = sentItemStates.get(itemRef) ?? null;
      if (from !== to) frames.push({ v: PROTOCOL_VERSION, kind: "itemStatus", itemRef, from, to, stateVersion: state.stateVersion });
    }
    for (const [itemRef, from] of sentItemStates) {
      if (!now.has(itemRef)) frames.push({ v: PROTOCOL_VERSION, kind: "itemStatus", itemRef, from, to: null, stateVersion: state.stateVersion });
    }
    sentItemStates = now;
    if (frames.length === 0) return;
    for (const client of clients.values()) {
      if (client.closed || client.render !== null) continue;
      for (const f of frames) client.push(f);
    }
  }

  function renderNodeStatus(): { connected: boolean; clockState: string; lastAppliedStateVersion: number | null } {
    const nodes = renderSessions();
    const fresh = world.last !== null && Date.now() - world.last.receivedAt <= 2000;
    return {
      connected: nodes.length > 0 && fresh,
      // SPEC §10.4 item 2, §11.4 (v0.4.15 row 1): the render node's own clock.
      clockState: masterClockState(state, world, Date.now()),
      lastAppliedStateVersion: nodes.length ? (nodes[0]!.render!.lastApplied ?? null) : null,
    };
  }

  /** SPEC §5.9.4: the full snapshot, addressed to one connection. */
  /**
   * Builds `show.resync` and sends it on `session`. Throws if the snapshot
   * cannot be built; returns whether the socket accepted it. `sendDirect`
   * swallows a send throw and reports `false` (backpressure or a failed
   * send), so a caller that ignores the result cannot tell a resync that went
   * out from one that did not.
   */
  function sendResync(session: ClientSession, omitViewItemEnd = false): boolean {
    const now = Date.now();
    const payload = state.resyncSnapshot(now);
    // Review4 step 7b: the adopting resync sends no end, so the engine keeps
    // the one it has pending (a resync without one never cancels it, §5.9.4)
    // rather than a control-plane estimate of it.
    if (omitViewItemEnd) delete payload.viewItemEnd;
    // Noted before the send: the acknowledgement can only follow it.
    if (session.render) {
      session.render.resyncs.push(state.stateVersion);
      if (session.render.resyncs.length > 16) session.render.resyncs.shift();
    }
    const sent =
      session.render?.registration.sendDirect({
        command: RESYNC_COMMAND,
        target: {},
        payload,
        stateVersion: state.stateVersion,
      }) ?? false;
    // SPEC v0.4.8 row 3: a resync that re-establishes the on-air item's end
    // says what it did. An item whose duration elapsed during the outage ends
    // on receipt, late by `overdueMs`, on purpose.
    const end = payload.viewItemEnd as ResyncViewItemEnd | undefined;
    if (sent && end !== undefined) {
      const durationFrames = state.pkg?.items.get(end.itemRef)?.durationFrames ?? null;
      const rate = state.pkg?.houseRate ?? null;
      const elapsedMs = state.viewItemTakenAtMs === null ? null : now - state.viewItemTakenAtMs;
      const durationMs = durationFrames === null || rate === null ? null : (durationFrames * 1000) / rate;
      audit.tryRecord({
        kind: "command",
        outcome: "ok",
        role: session.role,
        tokenId: session.tokenId,
        command: RESYNC_COMMAND,
        event: "resync.viewItemEnd",
        stateVersionBefore: state.stateVersion,
        stateVersionAfter: state.stateVersion,
        detail: {
          itemRef: end.itemRef,
          remainingFrames: end.remainingFrames,
          durationFrames,
          elapsedMs,
          overdueMs: elapsedMs === null || durationMs === null ? null : Math.max(0, Math.round(elapsedMs - durationMs)),
        },
      });
    }
    return sent;
  }

  const whepDeps: WhepDeps = { tokens: auth.tokens, config: opts.whep ?? null, audit };
  /** The WHEP routes, on either listener; `false` when the request is not one. */
  function serveWhep(req: IncomingMessage, res: ServerResponse): boolean {
    const pathname = new URL(req.url ?? "", "http://localhost").pathname;
    if (!isWhepPath(pathname)) return false;
    void handleWhep(req, res, pathname, whepDeps).catch(() => {
      if (!res.headersSent) res.writeHead(500);
      res.end();
    });
    return true;
  }

  const http = createServer((req: IncomingMessage, res: ServerResponse) => {
    if (serveWhep(req, res)) return;
    if (req.url === `${WS_PATH}/media/auth`) {
      mediaAuth(req, res);
      return;
    }
    // SPEC §10.6, v0.4.42 row 3: the live caption sidecar, beside /status
    // and as open as it (the control plane listens on loopback). 404 while no
    // stream reports its first frame.
    if (req.method === "GET" && req.url === `${WS_PATH}/captions.vtt`) {
      const vtt = state.liveCaptionsVtt();
      if (vtt === null) {
        res.statusCode = 404;
        res.end();
        return;
      }
      res.setHeader("content-type", "text/vtt; charset=utf-8");
      res.setHeader("cache-control", "no-store");
      res.end(vtt);
      return;
    }
    if (req.method === "GET" && req.url === `${WS_PATH}/status`) {
      res.setHeader("content-type", "application/json");
      res.end(JSON.stringify({ v: PROTOCOL_VERSION, ok: true, ...state.publicStatus(renderNodeStatus()) }));
      return;
    }
    res.statusCode = 404;
    res.end();
  });

  /** v0.4.45 row 8: refused admissions audited one by one, to a bound per address. */
  const mediaRefusals = new RefusalAudit();

  /**
   * The media server's admission hook (MediaMTX `authMethod: http`; SPEC
   * §9.6.1; `guest-links.ts`'s `mediaAuthDecision`): 200 admits, 401
   * refuses, and the reason goes to the audit log, never to the peer. A
   * request is at most 8 KiB of JSON, POST only. The token is never logged:
   * the audit row names the link by a hash of its jti.
   */
  function mediaAuth(req: IncomingMessage, res: ServerResponse): void {
    if (req.method !== "POST") {
      res.writeHead(405, { allow: "POST" });
      res.end();
      return;
    }
    const chunks: Buffer[] = [];
    let size = 0;
    req.on("data", (c: Buffer) => {
      size += c.length;
      if (size > 8192) {
        res.writeHead(413);
        res.end();
        req.destroy();
        return;
      }
      chunks.push(c);
    });
    req.on("end", () => {
      if (res.writableEnded) return;
      let body: MediaAuthRequest;
      try {
        const parsed: unknown = JSON.parse(Buffer.concat(chunks).toString("utf8"));
        if (!parsed || typeof parsed !== "object") throw new Error("not an object");
        body = parsed as MediaAuthRequest;
      } catch {
        res.writeHead(400);
        res.end();
        return;
      }
      const d: MediaAuthDecision = guestCalls.admits(body)
        ? { allow: true, why: "this control plane asks the media server about its calls" }
        : mediaAuthDecision(state.guestLinks, body);
      // Guest publishes are audited either way; the loopback reads and
      // publishes the media server asks about on every connection are not
      // (they are the engine and the board, many times an hour). Refusals
      // are audited up to a bound per address (v0.4.45 row 8).
      const remote = typeof body.ip === "string" ? body.ip : null;
      const refusal = d.allow ? "audit" : mediaRefusals.refused(remote ?? "?");
      if ((d.jti !== undefined || !d.allow) && refusal !== "skip") {
        audit.tryRecord({
          kind: "auth",
          event: "media.admission",
          outcome: d.allow ? "ok" : "rejected",
          role: null,
          tokenId: d.jti !== undefined ? linkTokenId(d.jti) : null,
          remote,
          reason:
            refusal === "audit-last"
              ? `${d.why}; further refusals from ${remote ?? "?"} in this ${REFUSAL_WINDOW_MS / 1000} s are not audited one by one`
              : d.why,
          detail: { action: body.action ?? null, protocol: body.protocol ?? null, path: body.path ?? null },
        });
      }
      res.writeHead(d.allow ? 200 : 401);
      res.end();
    });
  }

  const wss = new WebSocketServer({ noServer: true });

  http.on("upgrade", (req: IncomingMessage, socket: Duplex, head: Buffer) => {
    const url = new URL(req.url ?? "", "http://localhost");
    if (url.pathname !== WS_PATH) {
      socket.destroy();
      return;
    }
    const rawAuth = req.headers["authorization"];
    const bearer =
      typeof rawAuth === "string" && rawAuth.startsWith("Bearer ") ? rawAuth.slice(7) : undefined;
    const assertedRole = req.headers["x-nbe-role"] as string | undefined;
    const ar = authenticate(auth, bearer, assertedRole);
    if (!ar.ok) {
      // The rejection stands whether or not it could be recorded.
      audit.tryRecord({
        kind: "auth",
        outcome: "rejected",
        role: null,
        tokenId: null,
        remote: req.socket.remoteAddress ?? null,
        reason: ar.reason ?? "auth failed",
      });
      // SPEC §5.3: the reason returned to an unauthenticated peer is generic;
      // the specific cause goes to the audit log above.
      const frame = JSON.stringify(
        errorResponse(randomUUID(), state.stateVersion, "E_AUTH", "authentication failed"),
      );
      socket.write(
        `HTTP/1.1 401 Unauthorized\r\ncontent-type: application/json\r\ncontent-length: ${Buffer.byteLength(frame)}\r\n\r\n${frame}`,
      );
      socket.destroy();
      return;
    }
    try {
      audit.record({
        kind: "auth",
        outcome: "ok",
        role: ar.role!,
        tokenId: ar.tokenId!,
        remote: req.socket.remoteAddress ?? null,
      });
    } catch {
      // The user's ruling of 2026-11-16 23:45 (review4 step 5): an auth is
      // refused while the audit cannot be written. Before, this throw left
      // the upgrade listener uncaught and ended the control plane. The lane
      // raises `audit.sinkFailed`; a connection already open keeps working.
      const frame = JSON.stringify(
        errorResponse(randomUUID(), state.stateVersion, "E_DISK", "the audit log cannot be written: new connections are refused until it can"),
      );
      socket.write(
        `HTTP/1.1 503 Service Unavailable\r\ncontent-type: application/json\r\ncontent-length: ${Buffer.byteLength(frame)}\r\n\r\n${frame}`,
      );
      socket.destroy();
      return;
    }
    wss.handleUpgrade(req, socket, head, (ws) => wss.emit("connection", ws, req, ar));
  });

  let chatAgain: NodeJS.Timeout | null = null;
  /** `frame` to who has all before it; all of it to who is behind, until they have it. */
  const tellChat = (frame: ChatFrame | null): void => {
    let behind = false;
    for (const s of clients.values()) {
      if (s.chat === "behind") s.chat = s.push(opts.chat!.whole()) ? "told" : "behind";
      else if (s.chat === "told" && frame !== null) s.chat = s.push(frame) ? "told" : "behind";
      behind ||= s.chat === "behind";
    }
    // A quiet chat has no next frame to wait for, and what was taken away
    // may be on the air.
    if (behind) chatAgain ??= setTimeout(() => ((chatAgain = null), tellChat(null)), 500);
  };
  opts.chat?.to(tellChat);
  if (opts.news !== undefined) {
    opts.news.to(tellNews);
    tellNews();
  }

  wss.on("connection", (ws: WebSocket, _req: IncomingMessage, ar: AuthResult) => {
    const connId = randomUUID();
    const session: ClientSession = {
      role: ar.role!,
      tokenId: ar.tokenId!,
      telemetryTimer: null,
      levels: false,
      chat: "no",
      closed: false,
      tail: Promise.resolve(),
      push: (frame: unknown): boolean => {
        if (session.closed) return false;
        if (ws.bufferedAmount > 256 * 1024) return false; // droppable under backpressure (§5.4.1)
        ws.send(JSON.stringify(frame));
        return true;
      },
      render: null,
      pendingDeprecations: [],
      terminate: () => ws.terminate(),
    };
    clients.set(connId, session);

    // R34: this subscriber's bus peaks since its last tick.
    const peaks = new PeakCursor();
    const startTelemetry = (intervalMs: number, also: { levels: boolean; chat: boolean }): void => {
      if (session.telemetryTimer) clearInterval(session.telemetryTimer);
      session.levels = also.levels;
      session.chat = also.chat && opts.chat !== undefined ? "behind" : "no";
      tellChat(null);
      world.peakCursors.add(peaks);
      session.telemetryTimer = setInterval(() => {
        if (session.closed) return;
        if (ws.bufferedAmount > 256 * 1024) return; // backpressure: coalesce
        // Each subscriber drains its OWN cursor: a shared drain means the
        // first tick to fire steals the warning from every other subscriber.
        const mine = session.pendingDeprecations;
        session.pendingDeprecations = [];
        ws.send(
          JSON.stringify({
            v: PROTOCOL_VERSION,
            kind: "telemetry",
            data: { ...buildTick(state, world, Date.now(), peaks), deprecationWarnings: mine },
          }),
        );
      }, intervalMs);
      session.telemetryTimer.unref?.();
    };
    const stopTelemetry = (): void => {
      if (session.telemetryTimer) clearInterval(session.telemetryTimer);
      session.telemetryTimer = null;
      session.levels = false;
      session.chat = "no";
      world.peakCursors.delete(peaks);
    };

    /**
     * Everything this connection registered, released: the client entry, the
     * render registration, the telemetry timer. Idempotent, because a failed
     * handshake and the close that follows it both call it.
     */
    const forget = (): void => {
      if (session.awaitingHello) clearTimeout(session.awaitingHello.timer);
      session.awaitingHello = null;
      if (session.heldHandshake) {
        session.heldHandshake = null;
        signals.unidentified(null, "the engine disconnected");
      }
      if (session.render !== null && session.render.hello !== undefined) engineGoneAt = Date.now();
      if (session.render !== null) state.noteLive(null);
      session.closed = true;
      stopTelemetry();
      session.render?.registration.unregister();
      clients.delete(connId);
      // v0.4.46 row 11: talk this connection began ends with it, whether held
      // or latched: a board that goes away cannot leave the mic off the air.
      // After this connection's queued commands, so a talk still in the queue
      // is ended too; through the one command path, so it is audited and
      // reaches the engine. A second call (a failed handshake's, then the
      // close) finds no talk of this connection's and does nothing.
      session.tail = session.tail.then(async () => {
        if (state.talkback === null || state.talkback.by !== connId) return;
        const r = await runCommand({
          envelope: { v: PROTOCOL_VERSION, id: randomUUID(), command: "audio.talkback", payload: { on: false } },
          role: session.role,
          tokenId: session.tokenId,
          connectionId: connId,
          intentSource: null,
        });
        // Refused only with no render node connected, when nothing is mixing
        // at all; the next render node's resync ends the talk (state.ts).
        if (!r.ok) (opts.warn ?? ((m: string) => console.warn(m)))(`talkback: the release of a closed connection's talk was refused: ${r.error.message}`);
      });
      // v0.4.46 row 52: and what it held open is muted again, the same way.
      session.tail = session.tail.then(async () => {
        for (const [key, held] of [...state.heldOpen]) {
          if (held.by !== connId || state.heldOpen.get(key) !== held) continue;
          await runCommand({
            envelope: { v: PROTOCOL_VERSION, id: randomUUID(), command: held.command, payload: held.payload },
            role: session.role,
            tokenId: session.tokenId,
            connectionId: connId,
            intentSource: null,
          });
        }
        shutWhatIsLeft();
      });
    };

    // Listeners FIRST: this connection's frames are processed from its first
    // moment, and its close is always heard. They used to be installed after
    // the render handshake below, so a throw in the handshake skipped them:
    // the session stayed registered, its frames went unprocessed, and its
    // close went unnoticed (PR #38's falsification F3, the zombie).
    ws.on("message", (buf: Buffer) => {
      // Commands execute strictly in arrival order on this connection;
      // an async handler (show.load's preflight subprocess) must not race
      // the next command.
      session.tail = session.tail.then(() =>
        handleMessage(buf.toString("utf8")).catch((err) => {
          ws.send(
            JSON.stringify(errorResponse(randomUUID(), state.stateVersion, "E_ENGINE", String(err))),
          );
        }),
      );
    });

    ws.on("close", forget);
    ws.on("error", forget);

    // Render-role sessions receive directives: register a fan-out sender, and
    // complete SPEC §5.9.4's handshake: show.resync goes out before any other
    // directive on this connection. Directives issued while no node was
    // connected are never replayed; the snapshot is the recovery mechanism.
    //
    // **The handshake invariant: a connect either completes its resync or
    // leaves NO registration. There is no third state.** Register, build and
    // send run inside one guard. Any throw (the snapshot's strict parse, a
    // builder) or an unsent resync (`sendDirect` reports a send failure as
    // `false`) deregisters the session, closes the socket with 1011 and a
    // reason the engine sees, and is surfaced in the audit log
    // (`resync.handshakeFailed`) and through `warn`. Never a silent swallow.
    // The engine's reconnect loop then retries against a clean slate.
    if (session.role === "render") {
      const renderSender = (frame: RenderDirective): boolean => {
        if (session.closed) return false;
        if (backpressured(ws.bufferedAmount, frame)) return false; // backpressure: drop, never block dispatch
        ws.send(JSON.stringify(frame));
        return true;
      };
      // SPEC v0.4.44 row 2: a directive this node did not take. Counted,
      // audited and raised at once; then the node is resynced as soon as its
      // socket drains, through the engine-request path (its failure is
      // audited the same way). The node would itself ask at its next
      // directive's seq gap (§5.9.4 rule 5), but in a quiet show there may
      // be no next directive.
      let dropHealTimer: ReturnType<typeof setInterval> | null = null;
      const onDrop = (frame: RenderDirective): void => {
        // A closing connection's sends fail too: that directive is §5.9.4
        // rule 4's (the next connection's resync carries it), not a backlog.
        if (session.closed) return;
        noteDropped(session, frame);
        if (dropHealTimer !== null) return;
        dropHealTimer = setInterval(() => {
          if (!session.closed && session.render !== null && backpressured(ws.bufferedAmount, null)) return; // still backed up
          clearInterval(dropHealTimer!);
          dropHealTimer = null;
          if (session.closed || session.render === null) return; // the next connection's handshake resyncs
          resyncOnRequest("directiveDropped");
        }, DROP_RESYNC_POLL_MS);
        dropHealTimer.unref?.();
      };
      const handshake = (adopted: boolean): void => {
      try {
        session.render = { registration: wsBridge.register(renderSender, onDrop), lastApplied: null, acked: [], resyncs: [], resync: resyncOnRequest };
        if (!sendResync(session, adopted)) throw new Error("the socket did not accept show.resync (a failed or refused send)");
        engineResynced = true;
        signals.onRegistered();
        if (adopted) broadcastStateChange(state.stateVersion, ["engine:adopted"]);
      } catch (err) {
        const error = err instanceof Error ? err.message : String(err);
        forget();
        audit.tryRecord({
          kind: "command",
          outcome: "rejected",
          role: session.role,
          tokenId: session.tokenId,
          command: RESYNC_COMMAND,
          event: "resync.handshakeFailed",
          stateVersionBefore: state.stateVersion,
          stateVersionAfter: state.stateVersion,
          detail: { error },
        });
        deps.warn?.(`show.resync handshake failed; the render connection is closed and holds no registration: ${error}`);
        ws.close(1011, "show.resync handshake failed");
      }
      };
      const firstEngine =
        !recovering() && ((opts.awaitFirstHello !== undefined && !engineResynced) || unidentifiedHold !== null);
      if (recovering() || firstEngine) {
        // Review4 step 7b: a restarted control plane resyncs nothing until
        // the engine says what it holds. The engine holds its output until a
        // resync (§5.9.4 rule 2), and this connection is not registered, so
        // no directive reaches it first (rule 1). An engine that never says
        // hello gets today's resync after the wait.
        session.awaitingHello = {
          handshake,
          timer: setTimeout(() => {
            if (!session.awaitingHello) return;
            session.awaitingHello = null;
            if (recovering()) notAdopted("noHello", {});
            handshake(false);
          }, (firstEngine ? (opts.awaitFirstHello?.helloWaitMs ?? opts.restart?.helloWaitMs) : opts.restart?.helloWaitMs) ?? 2000),
        };
      } else handshake(false);
    }

    /**
     * SPEC §5.9.4 rule 5 with its failure half (v0.4.8 row 7; the user's
     * ruling of 2026-10-14). A failed re-resync is audited
     * (`resync.requestFailed`) and warned, never swallowed, and the failure's
     * class decides the session's fate:
     * - **The snapshot cannot be built** (a throw): persistent. The next
     *   request would build the same snapshot, so the session is torn down
     *   in the handshake's order (forget, audit, warn, close 1011) and
     *   recovery passes to the engine's reconnect loop, whose handshake
     *   (rule 1) retries against a clean slate at the engine's backoff.
     * - **The send is refused** (`false`): transient. `sendDirect` reports
     *   backpressure, or a connection already gone, as `false`; a sender
     *   throw is unreachable here (`ws` throws only while CONNECTING). The
     *   session is kept, and the next directive's gap re-requests.
     * Each failure is its own audit row: the audit is the record.
     */
    function resyncOnRequest(reason: string): void {
      const requestFailed = (detail: Record<string, unknown>): void => {
        audit.tryRecord({
          kind: "command",
          outcome: "rejected",
          role: session.role,
          tokenId: session.tokenId,
          command: RESYNC_COMMAND,
          event: "resync.requestFailed",
          stateVersionBefore: state.stateVersion,
          stateVersionAfter: state.stateVersion,
          detail,
        });
      };
      let sent: boolean;
      try {
        sent = sendResync(session);
      } catch (err) {
        const error = err instanceof Error ? err.message : String(err);
        forget();
        requestFailed({ error, cause: "snapshot", reason, sessionKept: false });
        deps.warn?.(
          `show.resync on the engine's request failed (the snapshot could not be built); the render connection is closed and holds no registration: ${error}`,
        );
        ws.close(1011, "show.resync request failed");
        return;
      }
      if (!sent) {
        const error = "the socket did not accept show.resync (a refused send)";
        const sessionKept = !session.closed;
        requestFailed({ error, cause: "send", reason, sessionKept });
        deps.warn?.(
          sessionKept
            ? "show.resync on the engine's request was not sent (a refused send); the session is kept, and the engine's next request retries"
            : "show.resync on the engine's request was not sent: the render connection had already closed",
        );
      }
    }

    async function handleMessage(raw: string): Promise<void> {
      let parsed: unknown;
      try {
        parsed = JSON.parse(raw);
      } catch {
        ws.send(JSON.stringify(errorResponse(randomUUID(), state.stateVersion, "E_BAD_PAYLOAD", "not JSON")));
        return;
      }

      // Prompt 08 (D2, WS-only): an adapter (Companion, keyboard, ...) may
      // attach `intentSource` — `adapter/profile:intent`, e.g.
      // `companion/xl-a:take-1` — alongside the §5.4 envelope. It rides the
      // audit path only: stripped before envelope validation, never seen by
      // dispatch(), recorded on the command audit rows below. Absent =
      // software/direct command. Same transport, same auth, no second protocol.
      // The format is enforced (not just length): audit identity must stay
      // machine-readable, and a free-form client string is spoofable noise.
      let intentSource: string | null = null;
      if (typeof parsed === "object" && parsed !== null && "intentSource" in parsed) {
        const rawSource = (parsed as Record<string, unknown>).intentSource;
        if (
          typeof rawSource !== "string" ||
          rawSource.length > 256 ||
          !/^[A-Za-z][A-Za-z0-9_-]{0,31}\/[^\s/:]{1,64}:[^\s/:]{1,64}$/.test(rawSource)
        ) {
          ws.send(
            JSON.stringify(errorResponse(randomUUID(), state.stateVersion, "E_BAD_PAYLOAD", "invalid intentSource")),
          );
          return;
        }
        intentSource = rawSource;
        const { intentSource: _dropped, ...rest } = parsed as Record<string, unknown>;
        void _dropped;
        parsed = rest;
      }

      // Engine frames (render-role only)
      const engine = EngineFrameSchema.safeParse(parsed);
      if (engine.success) {
        if (session.role !== "render") return;
        const frame = engine.data;
        if (frame.kind === "engineTelemetry") {
          const at = Date.now();
          ingestEngineFrame(world, frame, at);
          // Whose recording runs is the engine's to say.
          stands.changed();
          syncShowRecord();
          showRecords?.report({
            at,
            instanceId: session.render?.hello?.engineInstanceId ?? lastEngineInstanceId,
            droppedFramesTotal: frame.droppedFramesTotal,
            masterClockFrame: frame.masterClockFrame,
            masterClockState: frame.masterClockState ?? null,
          });
          observeTransport(frame.streamTransportState);
          observeGuests(frame.liveInputs);
          // v0.4.46 row 73: before the show is loaded there, its cameras are
          // the last one's.
          state.noteLive(state.engineNotLoaded() === null ? (frame.liveInputs ?? null) : null);
          // v0.4.39: the loudness target in force, audited on each change the
          // tick shows (a load that applied a new one), and its clearing when
          // the show is unloaded. Only once the engine has applied the load,
          // so a reload is not audited against the previous show's target.
          const targetChange = loudnessTarget.observe(
            state.showState !== "UNLOADED" && state.engineNotLoaded() === null,
            frame.audioAutoLevel,
          );
          if (targetChange !== null) {
            audit.tryRecord({
              kind: "command",
              command: "engine:report",
              event: "audio.loudnessTarget",
              detail: {
                from: targetChange.from,
                to: targetChange.to,
                reason: `loudness target ${describeTarget(targetChange.to)}, was ${describeTarget(targetChange.from)}`,
              },
              stateVersionBefore: state.stateVersion,
              stateVersionAfter: state.stateVersion,
            });
          }
          // SPEC §5.9.4: the snapshot's `viewItemStartFrame` needs a clock,
          // and the engine owns the only one. Recording it here keeps the
          // field at worst one tick stale rather than an outage's length.
          state.noteMasterFrame(frame.masterClockFrame, Date.now());
          if (state.notePages(frame.browsers ?? [])) opts.persistence.onDirty();
        } else if (frame.kind === "directiveRefused") {
          // 2026-12-02: the engine's refusal, with its reason. Logged (audit)
          // and kept for the operator's views; no version bump (the engine's
          // state did not change, and neither did the command's acceptance).
          // The reason is the engine's words, and they can quote a stream URL
          // with its key (a malformed publish target is refused naming it):
          // redacted and bounded once, here, before the status, the shell, the
          // audit or the log see it (overnight 2026-12-03).
          const reason = auditReason(frame.reason, Object.keys(auth.tokens)) ?? "";
          state.noteEngineRefusal({ command: frame.command, stateVersion: frame.stateVersion, code: frame.code, reason, at: Date.now() });
          // SPEC v0.4.44 row 7: the reply waiting on this directive is the refusal.
          recentRefusals.set(frame.stateVersion, { code: frame.code, reason });
          if (recentRefusals.size > 64) recentRefusals.delete(recentRefusals.keys().next().value!);
          settleOutcome(frame.stateVersion, { kind: "refused", code: frame.code, reason });
          lateRefused(frame.stateVersion, frame.code, reason);
          audit.tryRecord({
            kind: "command",
            command: "engine:refused",
            event: "directive.refused",
            detail: { command: frame.command, stateVersion: frame.stateVersion, code: frame.code, reason },
            stateVersionBefore: state.stateVersion,
            stateVersionAfter: state.stateVersion,
          });
          (opts.warn ?? ((m: string) => console.warn(m)))(`the engine refused ${frame.command} (stateVersion ${frame.stateVersion}): ${frame.code}: ${reason}`);
        } else if (frame.kind === "appliedStateVersion") {
          // SPEC §5.9.5: the signal show.stop's grace window waits for.
          noteApplied(session, frame.stateVersion);
        } else if (frame.kind === "engineHello") {
          // Review4 step 7a: what the engine holds, first on every connection.
          // Step 7b: to a restarted control plane, it decides the handshake.
          const waiting = session.awaitingHello;
          if (waiting) {
            session.awaitingHello = null;
            clearTimeout(waiting.timer);
            // Review4 case C: a restarted control plane that cannot adopt
            // (recover() says why), or one with no journal at all whose first
            // engine is running a show it cannot know (awaitFirstHello).
            const decision: RecoveryDecision = recovering()
              ? recover(frame)
              : frame.showRunning && state.showState !== "RUNNING"
                ? { kind: "refuse", reason: unidentifiedHold?.reason ?? "noJournal" }
                : { kind: "resync" };
            if (decision.kind === "resync") unidentifiedHold = null;
            if (decision.kind === "refuse") holdUnidentified(session, (adopted) => waiting.handshake(adopted), decision.reason, frame);
            else waiting.handshake(decision.kind === "adopt");
          }
          if (session.render !== null) noteHello(session.render, frame);
        } else if (frame.kind === "resyncRequest") {
          // SPEC §5.9.4 rule 5: the engine lost continuity; hand it the
          // snapshot, and never fail silently (v0.4.8 row 7).
          resyncOnRequest(frame.reason);
        } else if (frame.kind === "media") {
          // v0.4.46 row 36: how far the files put into the show have come.
          if (state.noteMedia(frame.media)) {
            state.bump();
            broadcastStateChange(state.stateVersion, ["rundown"]);
          }
        } else if (frame.kind === "devices") {
          // v0.4.46 row 39: a camera or a microphone came, went, or opened.
          // That is this Mac's news and changes nothing of the show: with a
          // version of its own it would have a key's command refused that
          // was sent on what was seen just before (`baseStateVersion`).
          if (state.noteDevices(frame)) broadcastStateChange(state.stateVersion, ["devices"]);
        } else if (frame.kind === "slides") {
          // v0.4.46 row 62: a slideshow changes by itself, which is no change
          // of the show either.
          if (state.noteSlides(frame.slides)) broadcastStateChange(state.stateVersion, ["slides"]);
        } else if (frame.kind === "clips") {
          // Row 84: nor is a clip that begins.
          if (state.noteClips(frame.clips)) broadcastStateChange(state.stateVersion, ["clips"]);
        } else if (frame.kind === "heard") {
          // Row 85: what the operator said, as captions. A caption is no
          // change of the show: with a version of its own, one every two
          // seconds, a key's command would be refused that was sent on what
          // was seen just before.
          const { stateVersion } = state;
          if (state.noteHears(frame.hears)) broadcastStateChange(stateVersion, ["captions"]);
          for (const cue of state.captionsHeard(frame)) {
            state.captionSaid(cue);
            bridge.send({ command: "caption.cue", target: {}, payload: { ...cue }, stateVersion });
          }
          // The words themselves, so that one sees they are heard: to a board
          // with its meters open, of a role that could switch them off.
          if (frame.words.length > 0) for (const s of clients.values()) if (s.levels && roleAllowed(s.role, "captions.set")) s.push({ ...frame });
        } else if (frame.kind === "audioLevels") {
          // v0.4.46 row 26: a picture of the moment, to whoever asked for it.
          const levels = { ...frame, kind: "levels" };
          for (const s of clients.values()) if (s.levels) s.push(levels);
        } else if (frame.kind === "audioLevelCrossing") {
          // B1: a crossing is an event for a consumer, not a state to apply.
          // Handed over synchronously — the evaluator's one-frame budget
          // (AC-25 #1) starts when this frame arrives.
          for (const listener of engineEventListeners) listener(frame);
          // The audioLevel adapter: the crossing is observed as it arrives;
          // the engine computed it on the block it happened in (v0.4.7).
          automation.fire(
            {
              kind: "audioLevel",
              bus: frame.bus,
              thresholdDbfs: frame.thresholdDbfs,
              direction: frame.direction,
              levelDbfs: frame.levelDbfs,
              masterFrame: frame.masterFrame,
              ts: frame.ts,
            },
            NO_CAUSE,
            automation.now(),
          );
        } else if (frame.kind === "itemEvent") {
          const before = state.stateVersion;
          const snapBefore = snapshot(state);
          if (frame.event === "end") state.markDone(frame.itemRef);
          else if (frame.event === "missing") state.markMissing(frame.itemRef);
          // A clip that failed mid-play while the View holds its last frame
          // (review4 step 8): ERROR without the fallback flag, and the alert.
          else if (frame.event === "decodeError" && frame.detail?.startsWith(HELD_DETAIL_PREFIX)) {
            state.markErrorHeld(frame.itemRef, frame.detail);
            signals.evaluate();
          } else state.markError(frame.itemRef);
          state.bump();
          opts.persistence.onDirty();
          // v0.4.21 row 1: the render node's own item transitions reach
          // observers too.
          emitItemStatus();
          // Review4 step 5: a failed row must not skip what follows (the
          // item's automation, autoFollow's advance).
          audit.tryRecord({
            kind: "command",
            outcome: "ok",
            role: session.role,
            tokenId: session.tokenId,
            command: `engine:${frame.event}`,
            stateVersionBefore: before,
            stateVersionAfter: state.stateVersion,
          });
          // The engine's item transitions are state changes too, and
          // `PLAYING → DONE` is mediaEnd — the only point completion is true
          // (a stopped item's late `end` is dropped by `markDone`; §13.4.1).
          const observedAt = automation.now();
          const snapAfter = snapshot(state);
          for (const e of stateChanges(snapBefore, snapAfter)) automation.fire(e, NO_CAUSE, observedAt);
          if (
            frame.event === "end" &&
            snapBefore.itemStates.get(frame.itemRef) === "PLAYING" &&
            snapAfter.itemStates.get(frame.itemRef) === "DONE"
          ) {
            automation.fire({ kind: "mediaEnd", itemRef: frame.itemRef }, NO_CAUSE, observedAt);
            // WU4: autoFollow — the item completed; advance to the next item
            // in the rundown (§3.1), through the evaluator's queue so hold
            // governs it (§13.5 #2). v0.4.46 row 30: in the operator's order,
            // past what they skip and what is known to be broken.
            const pkg = state.pkg;
            if (pkg?.items.get(frame.itemRef)?.autoFollow) {
              automation.autoFollow(frame.itemRef, state.itemAfter(frame.itemRef), NO_CAUSE, observedAt);
            }
          }
        }
        return;
      }

      const env = EnvelopeSchema.safeParse(parsed);
      if (!env.success) {
        ws.send(
          JSON.stringify(errorResponse(randomUUID(), state.stateVersion, "E_BAD_PAYLOAD", "invalid envelope")),
        );
        return;
      }
      const envelope = env.data;
      const r = await runCommand({
        envelope,
        role: session.role,
        tokenId: session.tokenId,
        connectionId: connId,
        intentSource,
        systemHooks: { onTelemetrySubscribe: startTelemetry, onTelemetryUnsubscribe: stopTelemetry },
      });
      if (r.ok) {
        // Command responses are never dropped (addendum §2.8).
        ws.send(JSON.stringify(okResponse(envelope.id, r.stateVersion, r.data)));
      } else {
        const e = r.error;
        ws.send(JSON.stringify(errorResponse(envelope.id, state.stateVersion, e.code, e.message, e.details)));
      }
    }
  });

  const port = opts.port ?? 0;
  const host = opts.host ?? "127.0.0.1";
  await new Promise<void>((resolve, reject) => {
    http.once("error", reject);
    http.listen(port, host, () => resolve());
  });
  // SPEC §9.6.4 (v0.4.42 row 5): the LAN's way in serves the WHEP routes and
  // nothing else.
  let whepHttp: Server | null = null;
  if (opts.whepListen !== undefined) {
    const lan = createServer((req: IncomingMessage, res: ServerResponse) => {
      if (serveWhep(req, res)) return;
      res.statusCode = 404;
      res.end();
    });
    lan.on("upgrade", (_req: IncomingMessage, socket: Duplex) => socket.destroy());
    const { host: whepHost, port: whepPort } = opts.whepListen;
    await new Promise<void>((resolve, reject) => {
      lan.once("error", reject);
      lan.listen(whepPort, whepHost, () => resolve());
    });
    whepHttp = lan;
  }
  // v0.4.46 row 19: the guest portal's own listener: its page and its routes
  // only, never the control socket, `/status` or the media server's hook.
  let guestHttp: Server | null = null;
  if (opts.guestListen !== undefined) {
    const portalDeps = { links: state.guestLinks, stands, config: opts.guestPortal ?? guestPortalConfig({}), audit, refusals: new RefusalAudit() };
    const portal = createServer((req: IncomingMessage, res: ServerResponse) => {
      const pathname = new URL(req.url ?? "", "http://localhost").pathname;
      if (!isGuestPortalPath(pathname)) {
        req.resume();
        res.statusCode = 404;
        res.end();
        return;
      }
      void handleGuestPortal(req, res, pathname, portalDeps).catch(() => {
        if (!res.headersSent) res.writeHead(500);
        res.end();
      });
    });
    portal.on("upgrade", (_req: IncomingMessage, socket: Duplex) => socket.destroy());
    const { host: guestHost, port: guestPort } = opts.guestListen;
    await new Promise<void>((resolve, reject) => {
      portal.once("error", reject);
      portal.listen(guestPort, guestHost, () => resolve());
    });
    guestHttp = portal;
  }

  return {
    http,
    port: (http.address() as { port: number }).port,
    bridge,
    wsBridge,
    awaitApplied: (version: number, ms: number) => waitForGrace(ms, version),
    onEngineEvent(listener) {
      engineEventListeners.add(listener);
      return () => engineEventListeners.delete(listener);
    },
    automation,
    ...(whepHttp === null ? {} : { whepPort: (whepHttp.address() as { port: number }).port }),
    ...(guestHttp === null ? {} : { guestPort: (guestHttp.address() as { port: number }).port }),
    async close() {
      syncShowRecord({ ended: "cp-shutdown" });
      for (const s of clients.values()) {
        s.closed = true;
        if (s.telemetryTimer) clearInterval(s.telemetryTimer);
        s.render?.registration.unregister();
        // Without this, http.close() never resolves: an open WebSocket is an
        // open connection, and the server waits for it indefinitely.
        s.terminate();
      }
      clients.clear();
      for (const waiter of ackWaiters) waiter.resolve(false);
      ackWaiters.clear();
      clearInterval(signalTimer);
      clearInterval(tickerTimer);
      signals.close();
      guestCalls.close();
      if (chatAgain !== null) clearTimeout(chatAgain);
      opts.chat?.close();
      opts.news?.close();
      deps.routines!.clear();
      automation.close();
      wss.close();
      if (whepHttp !== null) {
        whepHttp.closeAllConnections();
        await new Promise<void>((resolve) => whepHttp!.close(() => resolve()));
      }
      if (guestHttp !== null) {
        guestHttp.closeAllConnections();
        await new Promise<void>((resolve) => guestHttp!.close(() => resolve()));
      }
      await new Promise<void>((resolve) => http.close(() => resolve()));
    },
  };
}
