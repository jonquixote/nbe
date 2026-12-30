//! The operator-signal lane (SPEC §10.1.2, v0.4.8 row 8; R17 spine part A).
//!
//! One list of alerts on the shared status snapshot, so `stateChange` frames,
//! `system.status`, `GET /status` and the telemetry tick all carry it. An alert
//! says "something needs you"; the state fields beside it say what. The lane is
//! a live view: it is rebuilt from current state, never persisted, and every
//! alert but one is audited on its edges (one row when it raises, one when it
//! clears, never one per evaluation). The exception is the audit sink's own
//! failure, which by definition cannot be written to the sink (R18).
//!
//! Part A is additive: nothing here changes a belief field, an enum, or an
//! automation rule's input. It only announces.
//!
//! Part B (SPEC §10.1.3–§10.1.4, v0.4.8 rows 10 and 11) adds the belief's
//! side, without changing what the lane announces: a command's claim on the
//! stream belief ends at its acknowledgement or at its window's
//! unacknowledged end, and with no live claim a fresh report that postdates
//! the anchor corrects the belief through `correct` (a detection transaction,
//! the server's). The held alert's clearing follows §10.1.2's rule for
//! `outputs.held`: a real acknowledgement, or the show's lifecycle.

import type { RecordTakeLine } from "./protocol.js";
import { tickerLine } from "./ticker.js";
import { unreachable, type ControlPlaneState, type StreamState } from "./state.js";
import type { EngineReport } from "./telemetry.js";

export type AlertSeverity = "info" | "warning" | "critical";

export interface Alert {
  /** Stable for the episode: the same condition never raises twice at once. */
  id: string;
  severity: AlertSeverity;
  /** What the control plane saw, in words an operator can act on. */
  reason: string;
  /** Unix ms when this episode raised. */
  since: number;
  /** The audit event its edge rows carry; `null` only for the audit sink's own failure. */
  auditEvent: string | null;
}

/** One audit row per edge; `cause` says why a clear happened. */
export type AlertAudit = (edge: "raised" | "cleared", alert: Alert, cause: string | null) => void;

/** The alert ids, and the audit event each mirrors (SPEC §10.1.2's table). */
export const ALERT = {
  engineNotReporting: { id: "engine.notReporting", auditEvent: "engine.notReporting" },
  streamUnacknowledged: { id: "command.unacknowledged.stream", auditEvent: "command.unacknowledged" },
  recordUnacknowledged: { id: "command.unacknowledged.record", auditEvent: "command.unacknowledged" },
  streamDivergence: { id: "stream.divergence", auditEvent: "stream.divergence" },
  outputsHeld: { id: "outputs.held", auditEvent: "show.stopHeld" },
  auditSinkFailed: { id: "audit.sinkFailed", auditEvent: null },
  // The device-audio design record, D5 and D6: the audio fault class, in the
  // lane's style. Both carry SPEC §8.10's E_AUDIO condition in status (§10.4).
  audioUnderrun: { id: "audio.underrun", auditEvent: "audio.underrun" },
  audioDevice: { id: "audio.device", auditEvent: "audio.device" },
  // Review4 step 8 (design (c), hold only): the item on the View failed
  // mid-play after the engine's retries; the View holds its last frame.
  itemFailed: { id: "item.failed", auditEvent: "item.failed" },
  // The user's ruling of 2026-11-17 20:15: a ticker change the engine did not
  // apply (#119 refuses a ticker it cannot draw) is otherwise silent.
  tickerNotOnAir: { id: "ticker.notOnAir", auditEvent: "ticker.notOnAir" },
  // The take's record thread ended without a stop (a failed write to the
  // file, a panic): nothing more is recorded while the control plane still
  // believes it is recording. Before the engine reported its take, this was
  // invisible until the operator's record.stop.
  recordFailed: { id: "record.failed", auditEvent: "record.failed" },
  // The user's ruling of 2026-12-02: the second low-space line. Under
  // RECORD_WARN_FREE_MIB free while recording, a warning; the engine stops and
  // finalises the take itself under RECORD_STOP_FREE_MIB (record.failed then
  // carries why).
  recordLowSpace: { id: "record.lowSpace", auditEvent: "record.lowSpace" },
  // v0.4.46 row 94: a guest has no file of their own beside the take, or
  // theirs ended before it. The show's recording goes on, with them in it.
  recordGuest: { id: "record.guest", auditEvent: "record.guest" },
  // The operator's ruling of 2026-12-06 (D2, "Measure, warn and auto-level"):
  // the program sits well over the show's loudness target, which the
  // auto-level could not bring down (at its limit, or turned off).
  audioLoudness: { id: "audio.loudness", auditEvent: "audio.loudness" },
  // The operator's order of 2026-12-07 ("the too-quiet warning"): the
  // program sits well under the show's loudness target, and is not silence.
  audioQuiet: { id: "audio.quiet", auditEvent: "audio.quiet" },
  // The operator's ruling of 2026-12-07 (v0.4.39 row 4): a running show whose
  // program reads silence while the item on the View carries audio of its
  // own: a dead mic, a muted source, a fader at the bottom.
  audioSilent: { id: "audio.silent", auditEvent: "audio.silent" },
  // The operator's order of 2026-12-07: a restarted engine is re-sent the
  // show (show.resync), not the operator's audio commands since its load, so
  // it plays with the show's audio settings. Say so, and say which.
  audioSettingsReset: { id: "audio.settingsReset", auditEvent: "audio.settingsReset" },
  // Review4 case C: a control plane that cannot identify the show a running
  // engine holds (restarted with no usable journal, or another package) holds
  // its resync, which would stop that show, until the operator takes control.
  engineUnidentified: { id: "engine.unidentified", auditEvent: "engine.unidentified" },
  // Review4 7b-ii: the operator's banner after an adoption, "the control plane
  // restarted; adopted; N automation actions dropped". Info: nothing is wrong
  // now, but what happened at the restart is the operator's to know. The
  // adopted show's end (show.stop, show.load, show.unload) clears it.
  controlPlaneRestarted: { id: "controlPlane.restarted", auditEvent: "controlPlane.restarted" },
  // SPEC v0.4.44 row 2 (split-brain finding C2): a connected render node did
  // not take a directive (its socket was backed up), so what is on air may
  // differ from what the control plane believes. The control plane resyncs
  // that node; the alert clears when the node has applied the resync.
  directiveDropped: { id: "render.directiveDropped", auditEvent: "render.directiveDropped" },
} as const;

/** The record volume's two low-space lines and the take's rate, mirrored from
 * the engine (`record/thread.rs` RECORD_WARN_FREE_MIB / RECORD_STOP_FREE_MIB,
 * RECORD_BITRATE plus nbe-decode's AAC ENCODE_BIT_RATE for each track: the
 * whole show, its four sorts of sound and "Other guests"); a test reads those. */
export const RECORD_WARN_FREE_MIB = 1024;
export const RECORD_STOP_FREE_MIB = 256;
export const RECORD_TAKE_BITS_PER_SECOND = 8_000_000 + 6 * 192_000;
/** v0.4.46 row 94, `record/own.rs`: where the guests' own files end, for the
 * take's sake, and what each of them writes until then. */
export const RECORD_GUEST_STOP_FREE_MIB = 2048;
export const RECORD_GUEST_BITS_PER_SECOND = 4_000_000 + 192_000;

/** Rough minutes of take that fit in `freeMib`, before the engine's stop
 * floor, with `guests` in files of their own for as long as those go on. */
export function recordMinutesLeft(freeMib: number, guests = 0): number {
  const minutes = (mib: number, bitsPerSecond: number): number => Math.max(0, mib) / ((bitsPerSecond / 8 / (1024 * 1024)) * 60);
  const shared = guests === 0 ? 0 : Math.max(0, freeMib - RECORD_GUEST_STOP_FREE_MIB);
  const alone = freeMib - shared - RECORD_STOP_FREE_MIB;
  return Math.floor(minutes(shared, RECORD_TAKE_BITS_PER_SECOND + guests * RECORD_GUEST_BITS_PER_SECOND) + minutes(alone, RECORD_TAKE_BITS_PER_SECOND));
}

/** The guests whose own files are being written now. */
export function guestFiles(take: RecordTakeLine | undefined): number {
  return take?.state === "recording" ? (take.guests ?? []).filter((g) => g.ended === null).length : 0;
}

/** How long a ticker change has to land before the engine's count is read
 * against the control plane's (the user's ruling of 2026-11-17 20:15). */
export const TICKER_SETTLE_MS = 2000;

/**
 * §8.10's "sustained underruns", proposed in the device-audio build PR for
 * ruling: the engine's underrun count rose in this many consecutive fresh
 * reports (about 1 s apart), with a device open.
 */
export const AUDIO_UNDERRUN_SUSTAIN_REPORTS = 3;
/** The underrun alert clears after this many consecutive fresh reports with no rise. */
export const AUDIO_UNDERRUN_QUIET_REPORTS = 10;

/** `audio.loudness`: the program's short-term loudness more than this many LU
 * over the show's target ... */
export const LOUDNESS_OVER_LU = 3;
/** ... in this many consecutive fresh reports (about 10 s) raises it ... */
export const LOUDNESS_SUSTAIN_REPORTS = 10;
/** ... and this many consecutive reports at or under that line clear it. */
export const LOUDNESS_QUIET_REPORTS = 5;

/**
 * Whether a report's short-term reading counts for the loudness alerts
 * (v0.4.39): the engine's own `alertCountsReading`, the same decision its
 * auto-level gate starts from. An older engine omits it: then a reading
 * counts if it exists and is over `QUIET_SILENCE_LUFS` (the meter clamps
 * silence to exactly −70, so −70 is silence).
 */
export function countsReading(frame: { programShortTermLufs: number; alertCountsReading?: boolean | undefined }): boolean {
  if (frame.alertCountsReading !== undefined) return frame.alertCountsReading;
  return frame.programShortTermLufs !== -1 && frame.programShortTermLufs > QUIET_SILENCE_LUFS;
}

/**
 * Whether a report's reading is silence (v0.4.39 row 2): a reading exists
 * and does not count (the meter's clamp to −70 LUFS). Silence clears an
 * active `audio.loudness`, never raises or clears `audio.quiet`, and is what
 * `audio.silent` counts.
 */
export function isSilence(frame: { programShortTermLufs: number; alertCountsReading?: boolean | undefined }): boolean {
  return frame.programShortTermLufs !== -1 && !countsReading(frame);
}

/** `audio.silent` (v0.4.39 row 4, the operator's ruling of 2026-12-07): the
 * program read silence in this many consecutive fresh reports (about 15 s)
 * with a show running and the View's item carrying audio of its own. A
 * starting point, chosen, not tuned on real shows. */
export const SILENT_SUSTAIN_REPORTS = 15;

/** `audio.quiet` (SPEC v0.4.36 row 1): the program's short-term loudness more
 * than this many LU under the show's target ... (a starting point, chosen,
 * not tuned on real shows) */
export const QUIET_UNDER_LU = 6;
/** ... in this many consecutive fresh reports (about 30 s: speech has quiet
 * passages the 3 s window sees) raises it ... */
export const QUIET_SUSTAIN_REPORTS = 30;
/** ... and this many consecutive reports at or over that line clear it. */
export const QUIET_CLEAR_REPORTS = 5;
/** Under this, the program is silence, not quiet (BS.1770's absolute gate):
 * a pause, or a loaded show with nothing playing. It counts neither way. */
export const QUIET_SILENCE_LUFS = -70;
/** The operator's audio commands a restarted engine does not get back. The
 * faders, the mutes and the library's levels it does (v0.4.46 row 38), and how
 * music goes down (row 55), in its resync and with each guest. */
export const OPERATOR_AUDIO_COMMANDS: ReadonlySet<string> = new Set([
  "audio.dynamics.set",
  "audio.compressor.set",
  "audio.analyzer.set",
]);

/** The list itself, kept on the state so every snapshot reads one source. */
export class AlertLane {
  constructor(
    private readonly state: Pick<ControlPlaneState, "alerts">,
    private readonly audit: AlertAudit,
    private readonly now: () => number,
  ) {}

  has(id: string): boolean {
    return this.state.alerts.some((a) => a.id === id);
  }

  /** Raise once per episode: a raise while the id is active changes nothing. */
  raise(spec: { id: string; auditEvent: string | null }, severity: AlertSeverity, reason: string): void {
    if (this.has(spec.id)) return;
    const alert: Alert = { id: spec.id, severity, reason, since: this.now(), auditEvent: spec.auditEvent };
    this.state.alerts.push(alert);
    this.edge("raised", alert, null);
  }

  clear(id: string, cause: string): void {
    const i = this.state.alerts.findIndex((a) => a.id === id);
    if (i < 0) return;
    const [alert] = this.state.alerts.splice(i, 1);
    this.edge("cleared", alert!, cause);
  }

  private edge(edge: "raised" | "cleared", alert: Alert, cause: string | null): void {
    // The audit sink's own failure has no row (R18): attempting one would
    // fail on exactly the case the alert exists for.
    if (alert.auditEvent === null) return;
    try {
      this.audit(edge, alert, cause);
    } catch {
      // A broken sink is the sink-failure alert's to announce (the
      // evaluator reads `auditSinkOk`); the lane itself never throws.
    }
  }
}

export type Output = "stream" | "record";

interface Pending {
  command: string;
  version: number;
  /** When an acknowledgement at or above `version` (never a resync's) arrived. */
  processedAt: number | null;
  exact: boolean;
  /** When the window ended with no acknowledgement: the claim's expiry (§10.1.3). */
  expiredAt: number | null;
  timer: ReturnType<typeof setTimeout> | null;
}

/** A belief correction (§10.1.4): the server lands it as a detection transaction. */
export interface BeliefCorrection {
  field: "streamState";
  from: StreamState;
  to: StreamState;
  /** The engine report's `streamTransportState`. */
  token: string;
  /** How old the report was when it corrected the belief, in ms. */
  ageMs: number;
}

/**
 * §10.1.4's mapping, from the engine's transport token to the belief (D1).
 * `reconnecting` reads `live`: a redial is §9.5's survival shape, and the
 * belief stays stable through a blip, as the lane does. An unknown token
 * corrects nothing.
 */
export function beliefFromReport(token: string): StreamState | null {
  switch (token) {
    case "live":
    case "reconnecting":
      return "live";
    case "none":
    case "closed":
      return "idle";
    default:
      return null;
  }
}

/** The stops whose own acknowledgement witnesses an actual stop (§10.1.2, `outputs.held`). */
const STOPS = new Set(["stream.stop", "record.stop", "show.stop"]);

export interface SignalInputs {
  state: ControlPlaneState;
  lane: AlertLane;
  now: () => number;
  /** §5.9.5's window: an output command unacknowledged within it raises. */
  windowMs: number;
  /** §10.1.1's freshness threshold for an engine report. */
  ttlMs: number;
  engineReport: () => EngineReport | null;
  auditSinkOk: () => boolean;
  /** Review4 step 5: the state journal's last write succeeded. Absent: true. */
  journalOk?: () => boolean;
  /** Lands a belief correction (§10.1.4): one bump, one audit row, no frame, no automation. */
  correct: (c: BeliefCorrection) => void;
  /**
   * Review4 step 7c: the bound on a re-issue's claim (`onReissueOwed`), from
   * the restarted engine's hello to the re-issued start's acceptance. Absent:
   * `REISSUE_WAIT_MS`.
   */
  reissueWaitMs?: number;
}

/**
 * The default bound on a re-issue's claim. The claim lasts until the
 * restarted engine applies its resync, which reloads the show (the package,
 * its decoders): 1586 ms from the hello to the re-issue in the restart e2e on
 * the reference machine (2026-11-23). Ten seconds leaves room for a slower
 * load without letting a resync that never lands hold the belief for long.
 */
export const REISSUE_WAIT_MS = 10_000;

const OUTPUT_OF: Record<string, Output | undefined> = {
  "stream.start": "stream",
  "stream.stop": "stream",
  "record.start": "record",
  "record.stop": "record",
};

/**
 * The evaluator (SPEC §10.1.2). Two mechanisms, one question each:
 * - **(b) command confirmation.** An output command (`stream.start`,
 *   `stream.stop`, `record.start`, `record.stop`) with no exact
 *   acknowledgement within the window raises "<command> unacknowledged". A
 *   refused or skipped directive is never acknowledged (the engine's `apply`
 *   returns before its ack), so the absence is the signal. `show.stop` has its
 *   own exact wait, and the held alert is its surface.
 * - **(a) standing contradictions.** With no command pending, a fresh engine
 *   report that postdates the anchor (the latest of the relevant command's
 *   processing and the connect/resync) is compared with the control plane's
 *   belief, stream only (the engine reports no record state).
 */
export class OperatorSignals {
  private readonly pending = new Map<Output, Pending>();
  /**
   * `show.stop` sent and not yet processed: both outputs are in motion. It
   * lapses after the window: with outputs held, the held alert owns them;
   * without, (a) compares again.
   */
  private showStopPending: number | null = null;
  private showStopTimer: ReturnType<typeof setTimeout> | null = null;
  /**
   * The unacknowledged `show.stop` whose outputs are held: its own late
   * acknowledgement clears the held alert (§10.1.2's clearing rule for
   * `outputs.held`, path (i)). It survives the hold: ~~`held()` drops the
   * pending entry~~ (§2c, v0.4.8 row 11).
   */
  private heldStopVersion: number | null = null;
  /** The latest moment the engine is known to have caught up with the stream's commands. */
  private streamAnchor = 0;
  /** The record twin of `streamAnchor`: only a report received after it may
   * say the take is not running (`recordTake`). */
  private recordAnchor = 0;
  private lastRegisteredAt: number | null = null;
  /** When the ticker last changed by a command (or a load or unload). */
  private tickerChangedAt: number | null = null;
  /**
   * Review4 step 7c: the outputs a restarted engine is owed a re-issue of,
   * each with its bound's timer. A new engine holds no take and no stream
   * until the re-issued starts reach it, after its resync is applied, so
   * until then its reports describe outputs not yet re-sent, not outputs
   * that failed. An owed output is claimed as a pending command's is: no
   * report corrects or contradicts its belief, and `record.failed` waits.
   * The claim passes to the re-issued start at its acceptance, ends with an
   * operator command on that output, the show's lifecycle or the re-issue's
   * delivery, and expires after `reissueWaitMs`.
   */
  private readonly owed = new Map<Output, ReturnType<typeof setTimeout>>();
  private readonly startedAt: number;

  constructor(private readonly i: SignalInputs) {
    this.startedAt = i.now();
  }

  /**
   * A render session registered: the connect is an anchor (a new engine's
   * reports describe its own outputs from here on), and its first report gets
   * a TTL's grace before the engine counts as not reporting.
   */
  onRegistered(): void {
    const now = this.i.now();
    this.lastRegisteredAt = now;
    this.streamAnchor = Math.max(this.streamAnchor, now);
    this.recordAnchor = Math.max(this.recordAnchor, now);
  }

  /**
   * The control plane changed the ticker on its own authority (a TTL expiry,
   * review4 step 2): `ticker.notOnAir`'s settle window starts again, as for a
   * ticker command. The expiry sends its directive straight to the bridge, not
   * through the command path's `onAccepted`, so without this every expiry
   * compared the engine's count from before the directive with the new one.
   */
  onTickerChanged(): void {
    this.tickerChangedAt = this.i.now();
  }

  /**
   * Review4 case C: raise (`reason`) or clear (`null`, with the `cause`) the
   * alert for an engine running a show this control plane cannot identify.
   * The server holds that engine's resync meanwhile; the picture stays.
   */
  unidentified(reason: string | null, cause: string | null): void {
    if (reason === null) {
      this.i.lane.clear(ALERT.engineUnidentified.id, cause ?? "resolved");
      return;
    }
    const why: Record<string, string> = {
      noJournal: "this control plane has no journal to identify it by",
      identity: "it is not the package the journal names",
      journalNotRunning: "the journal says no show was running",
      engineHasNoPackage: "the engine reports no package",
      index: "the package the engine names cannot be read",
    };
    this.i.lane.raise(
      ALERT.engineUnidentified,
      "critical",
      `the engine is running a show this control plane cannot identify (${why[reason] ?? reason}). Nothing is resynced and the picture stays until the operator chooses; show.adopt {force: true} (admin) takes it over as it runs; show.load (this control plane's show in its place) and show.unload (cleared) end it`,
    );
  }

  /**
   * Review4 7b-ii: the banner after a restarted control plane adopted the
   * engine's running show: what was kept, what was corrected, what was lost.
   */
  restarted(adopted: { show: string; automationDropped: number | null; correctedToDone: string[]; recordMismatch: boolean; recording: boolean }): void {
    const parts = [`the control plane restarted and adopted the running show (${adopted.show}); preflight was not re-run`];
    const n = adopted.automationDropped ?? 0;
    if (n > 0) parts.push(`${n} automation action${n === 1 ? "" : "s"} queued at the restart ${n === 1 ? "was" : "were"} dropped, not fired late`);
    const k = adopted.correctedToDone.length;
    if (k > 0) parts.push(`${k} rundown item${k === 1 ? "" : "s"} marked DONE (${adopted.correctedToDone.join(", ")})`);
    if (adopted.recordMismatch) {
      parts.push(`the journal and the engine disagreed on the recording: the engine's (${adopted.recording ? "recording" : "not recording"}) is kept`);
    }
    this.i.lane.raise(ALERT.controlPlaneRestarted, "info", parts.join("; "));
  }

  /**
   * Review4 step 7c: a restarted engine is owed a re-issue of `outputs`, sent
   * once it applies its resync. Each is claimed until then (see `owed`).
   */
  onReissueOwed(outputs: Output[]): void {
    for (const output of outputs) {
      this.endOwed(output);
      const timer = setTimeout(() => this.owedElapsed(output), this.i.reissueWaitMs ?? REISSUE_WAIT_MS);
      timer.unref?.();
      this.owed.set(output, timer);
    }
  }

  /**
   * Review4 step 7c: the re-issue went out. Its starts' claims took over at
   * their acceptance; an output not re-sent (no longer believed on) is
   * claimed no longer, and only a report after this may correct it.
   */
  onReissueDelivered(): void {
    const now = this.i.now();
    for (const output of [...this.owed.keys()]) {
      this.endOwed(output);
      if (output === "stream") this.streamAnchor = Math.max(this.streamAnchor, now);
      if (output === "record") this.recordAnchor = Math.max(this.recordAnchor, now);
    }
  }

  private endOwed(output: Output): void {
    const timer = this.owed.get(output);
    if (timer === undefined) return;
    clearTimeout(timer);
    this.owed.delete(output);
  }

  private owedElapsed(output: Output): void {
    if (!this.owed.has(output)) return;
    this.owed.delete(output);
    // As a command's claim expires (§10.1.3): only a report that postdates
    // the expiry may correct the belief, and the expiry alert says why.
    const now = this.i.now();
    if (output === "stream") this.streamAnchor = Math.max(this.streamAnchor, now);
    if (output === "record") this.recordAnchor = Math.max(this.recordAnchor, now);
    if (this.i.lane.has(ALERT.engineNotReporting.id)) return; // that alert owns it
    const command = output === "stream" ? "stream.start" : "record.start";
    this.i.lane.raise(
      output === "stream" ? ALERT.streamUnacknowledged : ALERT.recordUnacknowledged,
      "warning",
      `${command} is owed to the restarted engine, which has not applied its resync within ${this.i.reissueWaitMs ?? REISSUE_WAIT_MS} ms: the ${output} has not been re-sent`,
    );
  }

  /** The operator's audio commands sent since the show's load, by count:
   * what a restarted engine loses (`audio.settingsReset`). */
  private operatorAudio = new Map<string, number>();
  /** Those the restarted engine lost, still not sent again. */
  private audioLost = new Set<string>();

  /**
   * `audio.settingsReset` (the operator's order of 2026-12-07): a new engine
   * instance came up. If the operator changed audio since the show's load,
   * the engine now plays the show's audio settings instead: a warning naming
   * each command not re-applied. It clears once each has been sent again, or
   * at a `show.load`/`show.unload`. Nothing is re-sent automatically.
   */
  onEngineRestarted(): void {
    if (this.operatorAudio.size === 0) return;
    for (const c of this.operatorAudio.keys()) this.audioLost.add(c);
    const list = [...this.operatorAudio].map(([c, n]) => `${c} (${n})`).join(", ");
    this.operatorAudio.clear();
    this.i.lane.raise(
      ALERT.audioSettingsReset,
      "warning",
      `the engine restarted and plays the show's audio settings: the operator's audio changes since the load were not re-applied (${list}); set them again`,
    );
  }

  /** An output command (or `show.stop`) was accepted at `version`. */
  onAccepted(command: string, version: number): void {
    if (command === "show.load" || command === "show.unload") {
      this.operatorAudio.clear();
      this.audioLost.clear();
      this.i.lane.clear(ALERT.audioSettingsReset.id, `cleared by ${command} (stateVersion ${version})`);
    } else if (OPERATOR_AUDIO_COMMANDS.has(command)) {
      this.operatorAudio.set(command, (this.operatorAudio.get(command) ?? 0) + 1);
      if (this.audioLost.delete(command) && this.audioLost.size === 0) {
        this.i.lane.clear(ALERT.audioSettingsReset.id, `every lost audio change sent again (last: ${command}, stateVersion ${version})`);
      }
    }
    // Review4 step 7c: an operator's command on an owed output, or the
    // show's lifecycle, supersedes the re-issue's claim (a re-issued start's
    // own acceptance takes it over the same way).
    if (command === "show.stop" || command === "show.load" || command === "show.unload") {
      this.endOwed("stream");
      this.endOwed("record");
    } else {
      const owedOutput = OUTPUT_OF[command];
      if (owedOutput) this.endOwed(owedOutput);
    }
    if (command === "show.stop" || command === "show.load" || command === "show.unload") {
      this.i.lane.clear(ALERT.controlPlaneRestarted.id, `cleared by ${command} (stateVersion ${version})`);
    }
    if (command.startsWith("ticker.") || command === "show.load" || command === "show.unload") {
      this.onTickerChanged();
    }
    // §10.1.2's clearing rule for `outputs.held`, path (iii): the show's
    // lifecycle ends an unresolved hold, the cause named in the clear row.
    if (command === "show.load" || command === "show.unload") {
      this.heldStopVersion = null;
      this.i.lane.clear(ALERT.outputsHeld.id, `cleared by ${command} (stateVersion ${version})`);
      return;
    }
    if (command === "show.stop") {
      this.showStopPending = version;
      if (this.showStopTimer) clearTimeout(this.showStopTimer);
      // The claim ends at the stop's acknowledgement (`onApplied`) or when the
      // command path holds it (`held`), never on a timer of its own in
      // between (2026-11-29). This timer ran the same window as the command
      // path's ack wait but started a few ms earlier, at acceptance; in those
      // few ms the stream had no claim and the anchor had not moved, so a
      // fresh report corrected live -> idle and the stop was never held
      // (main 365dc7a's [queue 2] held leg; alerts.test.ts reproduces it). It
      // is a backstop now, for a stop that is neither acknowledged nor held:
      // one whose outputs were already stopped.
      this.showStopTimer = setTimeout(() => {
        if (this.showStopPending === version) this.showStopPending = null;
      }, this.i.windowMs * 2);
      this.showStopTimer.unref?.();
      return;
    }
    const output = OUTPUT_OF[command];
    if (!output) return;
    const previous = this.pending.get(output);
    if (previous?.timer) clearTimeout(previous.timer);
    // The operator's explicit action supersedes the last episode.
    const unacked = output === "stream" ? ALERT.streamUnacknowledged : ALERT.recordUnacknowledged;
    this.i.lane.clear(unacked.id, `superseded by ${command} (stateVersion ${version})`);
    if (output === "stream") this.i.lane.clear(ALERT.streamDivergence.id, `superseded by ${command} (stateVersion ${version})`);
    const entry: Pending = { command, version, processedAt: null, exact: false, expiredAt: null, timer: null };
    entry.timer = setTimeout(() => this.windowElapsed(output, entry), this.i.windowMs);
    entry.timer.unref?.();
    this.pending.set(output, entry);
  }

  /**
   * The engine acknowledged `version`. A resync's acknowledgement proves
   * nothing about a command (the resync carries no output state) but is the
   * connect/resync anchor. Any other acknowledgement at or above a pending
   * command's version proves the engine processed it: the engine applies in
   * arrival order, and the control plane sends at increasing versions.
   */
  onApplied(version: number, viaResync: boolean): void {
    const now = this.i.now();
    if (viaResync) {
      this.streamAnchor = now;
      this.recordAnchor = now;
      return;
    }
    if (this.showStopPending !== null && version >= this.showStopPending) {
      this.showStopPending = null;
      this.streamAnchor = now;
      this.recordAnchor = now;
    }
    // Path (i): the held stop's own acknowledgement, however late. It is
    // inert to belief (§10.1.3's late-acknowledgement rule): it clears the
    // alert and moves nothing else.
    if (this.heldStopVersion !== null && version === this.heldStopVersion) {
      this.heldStopVersion = null;
      this.i.lane.clear(ALERT.outputsHeld.id, `show.stop acknowledged late (stateVersion ${version})`);
    }
    for (const [output, entry] of this.pending) {
      if (entry.processedAt !== null || version < entry.version) continue;
      entry.processedAt = now;
      entry.exact = version === entry.version;
      // Path (ii): a later stop's own acknowledgement at or above the held
      // stop's version. The engine acknowledges a stop only while that output
      // is live, so the acknowledgement witnesses an actual stop.
      if (entry.exact && STOPS.has(entry.command) && this.heldStopVersion !== null && entry.version >= this.heldStopVersion) {
        this.heldStopVersion = null;
        this.i.lane.clear(ALERT.outputsHeld.id, `${entry.command} acknowledged (stateVersion ${version}): the stop is witnessed`);
      }
      if (entry.timer) clearTimeout(entry.timer);
      if (output === "stream") this.streamAnchor = now;
      if (output === "record") this.recordAnchor = now;
      const unacked = output === "stream" ? ALERT.streamUnacknowledged : ALERT.recordUnacknowledged;
      this.i.lane.clear(
        unacked.id,
        entry.exact
          ? `${entry.command} acknowledged late (stateVersion ${version})`
          : `a later acknowledgement (stateVersion ${version}) proves ${entry.command} was processed`,
      );
    }
  }

  private windowElapsed(output: Output, entry: Pending): void {
    // A superseded command's claim passed to the newer one at its acceptance;
    // a confirmed one did not expire. Both are outside §10.1.3's clause.
    if (this.pending.get(output) !== entry || entry.processedAt !== null) return;
    // The claim expires (§10.1.3): it ends the claim and raises the expiry
    // alert where (b) raises one, and does nothing else. For the stream, only
    // a report that postdates the expiry may correct the belief.
    entry.expiredAt = this.i.now();
    if (output === "stream") this.streamAnchor = Math.max(this.streamAnchor, entry.expiredAt);
    if (output === "record") this.recordAnchor = Math.max(this.recordAnchor, entry.expiredAt);
    if (this.i.lane.has(ALERT.engineNotReporting.id)) return; // that alert owns it
    const spec = output === "stream" ? ALERT.streamUnacknowledged : ALERT.recordUnacknowledged;
    const report = this.freshReport();
    const context =
      output === "stream" && report
        ? `; the engine's latest report reads the stream ${report.frame.streamTransportState} and the control plane believes it ${this.i.state.streamState}`
        : "";
    this.i.lane.raise(
      spec,
      "warning",
      `${entry.command} (stateVersion ${entry.version}) was not acknowledged within ${this.i.windowMs} ms: refused, skipped or lost${context}`,
    );
  }

  private freshReport(): EngineReport | null {
    const r = this.i.engineReport();
    return r !== null && this.i.now() - r.receivedAt <= this.i.ttlMs ? r : null;
  }

  /** Re-evaluated on a short interval; raises and clears only on edges. */
  evaluate(): void {
    const { state, lane } = this.i;
    const now = this.i.now();

    // Review4 step 8: the item on the View failed mid-play and is held. A
    // condition: up while that item is on the View in ERROR, gone once a take
    // or a cut moves the View on (or the item is reset).
    const held = state.viewItem !== null ? state.heldFailureOf(state.viewItem) : null;
    if (held !== null) {
      lane.raise(
        ALERT.itemFailed,
        "critical",
        `${state.viewItem} failed on air: ${held}. Take Preview to move on.`,
      );
    } else {
      lane.clear(ALERT.itemFailed.id, "the failed item is no longer on the View");
    }

    // R18: the audit sink's own failure, on the lane and the health flag.
    // Review4 step 5: the state journal's failure raises the same alert
    // (the user's ruling of 2026-11-16 23:45); the health flag stays the
    // audit sink's alone.
    const sinkOk = this.i.auditSinkOk();
    const journalOk = this.i.journalOk?.() ?? true;
    state.health.auditSinkOk = sinkOk;
    if (!sinkOk || !journalOk) {
      const reason =
        !sinkOk && !journalOk
          ? "the audit sink and the state journal cannot be written: failures are not being recorded, and a restart would recover older state"
          : !sinkOk
            ? "the audit sink cannot be written: failures are not being recorded"
            : "the state journal cannot be written: a restart would recover older state";
      lane.raise(ALERT.auditSinkFailed, "critical", reason);
    } else lane.clear(ALERT.auditSinkFailed.id, "the audit sink accepted a write");

    // Engine not reporting: stale beyond the TTL, measured from the latest of
    // its last report, its registration and this process's start, once an
    // engine has connected or a show is running.
    const report = this.i.engineReport();
    const lastHeard = Math.max(report?.receivedAt ?? 0, this.lastRegisteredAt ?? 0, this.startedAt);
    const expected = this.lastRegisteredAt !== null || state.showState === "RUNNING";
    const notReporting = expected && now - lastHeard > this.i.ttlMs;
    if (notReporting) {
      lane.raise(
        ALERT.engineNotReporting,
        "critical",
        `no engine report for over ${this.i.ttlMs} ms: output state is unconfirmed`,
      );
      lane.clear(ALERT.streamUnacknowledged.id, "the engine is not reporting");
      lane.clear(ALERT.recordUnacknowledged.id, "the engine is not reporting");
      lane.clear(ALERT.streamDivergence.id, "the engine is not reporting");
      lane.clear(ALERT.tickerNotOnAir.id, "the engine is not reporting");
      lane.clear(ALERT.recordFailed.id, "the engine is not reporting");
      return;
    }
    lane.clear(ALERT.engineNotReporting.id, "the engine is reporting again");

    // ~~The held stop heals when the operator's explicit stops land.~~ (§2c,
    // v0.4.8 row 11: the held alert clears only by §10.1.2's clearing rule
    // for `outputs.held`, a real acknowledgement or the show's lifecycle,
    // never by what the belief reads.)

    this.divergence();
    this.correction();
    this.audio();
    this.loudness();
    this.quiet();
    this.silent();
    this.tickerOnAir();
    this.recordTake();
    this.recordSpace();
    this.recordGuests();
  }

  /**
   * `ticker.notOnAir` (the user's ruling of 2026-11-17 20:15): once a ticker
   * change has settled (TICKER_SETTLE_MS after the command, and after the
   * engine registered), a fresh engine report whose `tickerOverrideItems`
   * differs from the control plane's count is a ticker the engine did not
   * apply. Critical, both counts in the reason; it clears when they agree.
   * A report from before the settle point, or one without the field, decides
   * nothing. No wire change: the count is already on the tick (#102). The
   * engine's own acknowledgement of each ticker waits for the tiled ticker.
   */
  private tickerOnAir(): void {
    const fresh = this.freshReport();
    const onAir = fresh?.frame.overlayState?.tickerOverrideItems;
    if (fresh === null || onAir === undefined) return;
    const settledAt = Math.max(this.tickerChangedAt ?? 0, this.lastRegisteredAt ?? 0) + TICKER_SETTLE_MS;
    if (fresh.receivedAt < settledAt) return;
    const commanded = tickerLine(this.i.state).length;
    if (onAir !== commanded) {
      this.i.lane.raise(
        ALERT.tickerNotOnAir,
        "critical",
        `the ticker on air is not the ticker commanded: the engine holds ${onAir} items, the control plane ${commanded} (a ticker change the engine did not apply)`,
      );
    } else {
      this.i.lane.clear(ALERT.tickerNotOnAir.id, `the engine holds the ${commanded} items commanded`);
    }
  }

  /**
   * `record.failed`: the control plane believes a take is recording, no record
   * command or `show.stop` is pending, and a fresh report received after the
   * record anchor says the take is not running: `failed` (its record thread
   * ended on its own) or `none` (no take at all: an engine restart, the
   * restart case a resync cannot repair). Nothing more is being recorded.
   * Clears when the belief is no longer recording (a stop), or a fresh report
   * reads the take recording again.
   */
  private recordTake(): void {
    const { state, lane } = this.i;
    const fresh = this.freshReport();
    if (fresh === null) return; // the not-reporting alert owns staleness
    const entry = this.pending.get("record");
    const pending = (entry !== undefined && entry.processedAt === null) || this.showStopPending !== null || this.owed.has("record");
    if (state.recordState !== "recording") {
      lane.clear(ALERT.recordFailed.id, "the take was stopped");
      return;
    }
    const owned = lane.has(ALERT.recordUnacknowledged.id) || lane.has(ALERT.outputsHeld.id);
    if (pending || owned || fresh.receivedAt <= this.recordAnchor) return;
    const take = fresh.frame.recordTake;
    if (take?.state === "failed") {
      lane.raise(
        ALERT.recordFailed,
        "critical",
        `the take stopped recording on its own: ${take.reason ?? "the engine gave no reason"}. Nothing more is being recorded; the file keeps what was written before`,
      );
    } else if (take?.state === "none") {
      // No take running, believed recording, in a report after the take's
      // own acknowledgement (or a resync's): the engine restarted, or the take
      // ended without the control plane hearing of it. Nothing is recorded.
      lane.raise(
        ALERT.recordFailed,
        "critical",
        "the engine reports no take running while the control plane believes it is recording (an engine restart ends a take). Nothing is being recorded",
      );
    } else {
      lane.clear(ALERT.recordFailed.id, `the engine reports the take ${take?.state ?? "none"}`);
    }
  }


  /**
   * 2026-12-02: while recording, under RECORD_WARN_FREE_MIB free on the record
   * volume (the engine's `recordSpaceMib`; 0 means unmeasured, never "full"):
   * a warning with the minutes left at the take's rate. Clears once the
   * recording stops or the space is back above the line with a margin.
   */
  private recordSpace(): void {
    const { state, lane } = this.i;
    if (state.recordState !== "recording") {
      lane.clear(ALERT.recordLowSpace.id, "the take was stopped");
      return;
    }
    const fresh = this.freshReport();
    if (fresh === null) return;
    const free = fresh.frame.recordSpaceMib;
    if (!(free > 0)) return;
    if (free < RECORD_WARN_FREE_MIB) {
      lane.raise(
        ALERT.recordLowSpace,
        "warning",
        `${Math.round(free)} MiB free on the record volume, about ${recordMinutesLeft(free)} min at the take's rate; the engine stops and finalises the take itself under ${RECORD_STOP_FREE_MIB} MiB`,
      );
    } else if (free >= RECORD_WARN_FREE_MIB + 64) {
      lane.clear(ALERT.recordLowSpace.id, `${Math.round(free)} MiB free again`);
    }
  }

  /** v0.4.46 row 94: while recording, whose own file is not being written, and why. */
  private recordGuests(): void {
    const { state, lane } = this.i;
    if (state.recordState !== "recording") {
      lane.clear(ALERT.recordGuest.id, "the take was stopped");
      return;
    }
    const fresh = this.freshReport();
    if (fresh === null) return;
    const take = fresh.frame.recordTake;
    // With the take itself, theirs are over too: `record.failed` says it.
    const lost = take?.state === "recording" ? (take.guests ?? []).filter((g) => g.ended !== null) : [];
    if (lost.length === 0) {
      lane.clear(ALERT.recordGuest.id, "every guest here has a file of their own");
      return;
    }
    const each = lost.map((g) => `${state.guests.get(g.guestId)?.displayName || g.guestId}: ${g.ended}`);
    lane.raise(ALERT.recordGuest, "warning", `not recorded in a file of their own: ${each.join("; ")}. The show's recording goes on`);
  }

  /** The last report the audio evaluation counted, and its underrun total. */
  private audioSeen: { receivedAt: number; underruns: number } | null = null;
  private audioRising = 0;
  private audioQuiet = 0;

  /**
   * The device-audio design record, D5 and D6. Two alerts from the engine's
   * fresh report, and neither refuses anything:
   * - `audio.device`: a show is loaded and no device carries program audio
   *   (the device line reads `absent` or `lost`). A configured null sink is
   *   not a fault: CI and every harness run one on purpose.
   * - `audio.underrun`: with a device open, the underrun count rose in
   *   `AUDIO_UNDERRUN_SUSTAIN_REPORTS` consecutive reports (§8.10's
   *   "sustained underruns"); it clears after `AUDIO_UNDERRUN_QUIET_REPORTS`
   *   quiet ones.
   */
  private audio(): void {
    const { state, lane } = this.i;
    const fresh = this.freshReport();
    if (fresh === null) return; // the not-reporting alert owns staleness
    const device = fresh.frame.audioDevice;
    const deviceState = device?.state ?? "none";
    const loaded = state.showState !== "UNLOADED";
    if (loaded && (deviceState === "absent" || deviceState === "lost")) {
      const what =
        deviceState === "lost"
          ? `the output device ${device?.name ?? ""} was lost`
          : "no output device carries program audio";
      lane.raise(
        ALERT.audioDevice,
        deviceState === "lost" ? "critical" : "warning",
        `E_AUDIO: ${what}${device?.reason ? ` (${device.reason})` : ""}; the show runs silent`,
      );
    } else {
      lane.clear(
        ALERT.audioDevice.id,
        loaded ? `the output device reads ${deviceState}` : "no show is loaded",
      );
    }

    if (this.audioSeen !== null && fresh.receivedAt === this.audioSeen.receivedAt) return;
    const underruns = fresh.frame.audioUnderrunsTotal;
    const rose = this.audioSeen !== null && underruns > this.audioSeen.underruns;
    this.audioSeen = { receivedAt: fresh.receivedAt, underruns };
    if (deviceState !== "open") {
      this.audioRising = 0;
      this.audioQuiet = 0;
      lane.clear(ALERT.audioUnderrun.id, `the output device reads ${deviceState}`);
      return;
    }
    if (rose) {
      this.audioRising += 1;
      this.audioQuiet = 0;
    } else {
      this.audioRising = 0;
      this.audioQuiet += 1;
    }
    if (this.audioRising >= AUDIO_UNDERRUN_SUSTAIN_REPORTS) {
      lane.raise(
        ALERT.audioUnderrun,
        "warning",
        `E_AUDIO: sustained audio underruns on ${device?.name ?? "the output device"}: the count rose in ${this.audioRising} consecutive reports (${underruns} total)`,
      );
    } else if (this.audioQuiet >= AUDIO_UNDERRUN_QUIET_REPORTS) {
      lane.clear(ALERT.audioUnderrun.id, `no underrun in ${this.audioQuiet} consecutive reports`);
    }
  }

  /** The last report the loudness evaluation counted. */
  private loudnessSeen = 0;
  private loudnessOver = 0;
  private loudnessUnder = 0;

  /**
   * `audio.loudness` (SPEC v0.4.30 row 1; the operator's D2 of 2026-12-06):
   * a warning when the program's short-term loudness sits more than
   * `LOUDNESS_OVER_LU` over the show's target (the engine's auto-level line
   * carries it) in `LOUDNESS_SUSTAIN_REPORTS` consecutive fresh reports;
   * cleared after `LOUDNESS_QUIET_REPORTS` at or under that line, or when no
   * show is loaded. A report with no reading yet counts neither way;
   * silence (`isSilence`, v0.4.39 row 2) counts as at or under the line, so
   * a program that falls silent clears it rather than leaving it latched.
   * It refuses nothing.
   */
  private loudness(): void {
    const { state, lane } = this.i;
    if (state.showState === "UNLOADED") {
      this.loudnessOver = 0;
      this.loudnessUnder = 0;
      lane.clear(ALERT.audioLoudness.id, "no show is loaded");
      return;
    }
    const fresh = this.freshReport();
    if (fresh === null || fresh.receivedAt === this.loudnessSeen) return;
    this.loudnessSeen = fresh.receivedAt;
    const target = fresh.frame.audioAutoLevel?.targetLufs;
    const shortTerm = fresh.frame.programShortTermLufs;
    if (target === undefined) return;
    const silence = isSilence(fresh.frame);
    if (!silence && !countsReading(fresh.frame)) return;
    const over = shortTerm - target;
    if (!silence && over > LOUDNESS_OVER_LU) {
      this.loudnessOver += 1;
      this.loudnessUnder = 0;
    } else {
      this.loudnessOver = 0;
      this.loudnessUnder += 1;
    }
    if (this.loudnessOver >= LOUDNESS_SUSTAIN_REPORTS) {
      const al = fresh.frame.audioAutoLevel;
      const why =
        al === undefined || !al.enabled
          ? "the auto-level is off"
          : `the auto-level is at ${al.gainDb.toFixed(1)} dB`;
      lane.raise(
        ALERT.audioLoudness,
        "warning",
        `the program is ${over.toFixed(1)} LU over the show's ${target} LUFS target (short-term ${shortTerm.toFixed(1)} LUFS for ${this.loudnessOver} reports); ${why}: bring the faders down`,
      );
    } else if (this.loudnessUnder >= LOUDNESS_QUIET_REPORTS) {
      lane.clear(
        ALERT.audioLoudness.id,
        silence
          ? `the program fell silent; at or under the line for ${this.loudnessUnder} reports`
          : `within ${LOUDNESS_OVER_LU} LU of the target for ${this.loudnessUnder} reports`,
      );
    }
  }

  /** The last report the quiet evaluation counted. */
  private quietSeen = 0;
  private quietUnder = 0;
  private quietBack = 0;

  /**
   * `audio.quiet` (SPEC v0.4.36 row 1; the operator's order of 2026-12-07):
   * a warning when the program's short-term loudness sits more than
   * `QUIET_UNDER_LU` under the show's target in `QUIET_SUSTAIN_REPORTS`
   * consecutive fresh reports; cleared after `QUIET_CLEAR_REPORTS` at or over
   * that line, or when no show is loaded. A report whose reading does not
   * count (`countsReading`: none yet, or silence at or under
   * `QUIET_SILENCE_LUFS`; v0.4.39) counts neither way. The auto-level's
   * stricter gate (20 LU under the target) does not apply here: a dead mic
   * far under the target is this alert's case. It refuses nothing.
   */
  private quiet(): void {
    const { state, lane } = this.i;
    if (state.showState === "UNLOADED") {
      this.quietUnder = 0;
      this.quietBack = 0;
      lane.clear(ALERT.audioQuiet.id, "no show is loaded");
      return;
    }
    const fresh = this.freshReport();
    if (fresh === null || fresh.receivedAt === this.quietSeen) return;
    this.quietSeen = fresh.receivedAt;
    const target = fresh.frame.audioAutoLevel?.targetLufs;
    const shortTerm = fresh.frame.programShortTermLufs;
    if (target === undefined || !countsReading(fresh.frame)) return;
    const under = target - shortTerm;
    if (under > QUIET_UNDER_LU) {
      this.quietUnder += 1;
      this.quietBack = 0;
    } else {
      this.quietUnder = 0;
      this.quietBack += 1;
    }
    if (this.quietUnder >= QUIET_SUSTAIN_REPORTS) {
      const al = fresh.frame.audioAutoLevel;
      const why =
        al === undefined || !al.enabled
          ? "the auto-level is off: bring the faders up, or turn the auto-level on"
          : `the auto-level is at ${al.gainDb >= 0 ? "+" : ""}${al.gainDb.toFixed(1)} dB: bring the faders up`;
      lane.raise(
        ALERT.audioQuiet,
        "warning",
        `the program is ${under.toFixed(1)} LU under the show's ${target} LUFS target (short-term ${shortTerm.toFixed(1)} LUFS for ${this.quietUnder} reports); ${why}`,
      );
    } else if (this.quietBack >= QUIET_CLEAR_REPORTS) {
      lane.clear(ALERT.audioQuiet.id, `within ${QUIET_UNDER_LU} LU of the target for ${this.quietBack} reports`);
    }
  }

  /** The last report the silence evaluation counted. */
  private silentSeen = 0;
  private silentRun = 0;

  /**
   * `audio.silent` (v0.4.39 row 4; the operator's ruling of 2026-12-07): a
   * warning when a running show's program reads silence (`isSilence`: the
   * meter's −70 LUFS) in `SILENT_SUSTAIN_REPORTS` consecutive fresh reports
   * while the View's item plays audio of its own (`viewItemHasAudio`: a clip
   * or loop with a track, a camera's mic, an unmuted guest; live inputs count,
   * so a dead mic fires). It stays quiet while the View's item has no audio
   * of its own (a still, a graphics card), while `audio.device` is raised
   * (that alert already names the cause), and when no show is running. It
   * clears on the first reading that counts, or when any of those holds. A
   * report with no reading yet counts neither way. An older engine omits
   * `viewItemHasAudio`; its reports are treated as an item with audio, so the
   * dead-mic case is not lost. It refuses nothing and processes nothing.
   */
  private silent(): void {
    const { state, lane } = this.i;
    const stand = (why: string): void => {
      this.silentRun = 0;
      lane.clear(ALERT.audioSilent.id, why);
    };
    if (state.showState !== "RUNNING") return stand("no show is running");
    if (lane.has(ALERT.audioDevice.id)) return stand("the audio device alert names the cause");
    const fresh = this.freshReport();
    if (fresh === null || fresh.receivedAt === this.silentSeen) return;
    this.silentSeen = fresh.receivedAt;
    if (fresh.frame.viewItemHasAudio === false) return stand("the item on the View has no audio of its own");
    if (countsReading(fresh.frame)) return stand("the program has a reading over -70 LUFS");
    if (!isSilence(fresh.frame)) return;
    this.silentRun += 1;
    if (this.silentRun >= SILENT_SUSTAIN_REPORTS) {
      lane.raise(
        ALERT.audioSilent,
        "warning",
        `no programme audio: the program has read silence (-70 LUFS) for ${this.silentRun} reports while the item on the View carries audio of its own; check its mic or source, mutes and faders`,
      );
    }
  }

  /** (a) The stream's standing contradiction (row 8, unchanged). */
  private divergence(): void {
    const { state, lane } = this.i;
    const fresh = this.freshReport();
    const streamEntry = this.pending.get("stream");
    const streamPending =
      (streamEntry !== undefined && streamEntry.processedAt === null) || this.showStopPending !== null || this.owed.has("stream");
    const owned = lane.has(ALERT.streamUnacknowledged.id) || lane.has(ALERT.outputsHeld.id);
    if (fresh === null || streamPending || owned || fresh.receivedAt <= this.streamAnchor) return;
    const transport = fresh.frame.streamTransportState;
    const believed = state.streamState;
    let divergent: boolean;
    switch (believed) {
      case "live":
        divergent = transport === "none" || transport === "closed";
        break;
      case "idle":
        divergent = transport === "live" || transport === "reconnecting";
        break;
      case "held":
        // §5.9.5's limbo: the state is unknown, so nothing contradicts it.
        // The held alert announces it, and a fresh report corrects it.
        divergent = false;
        break;
      default:
        unreachable(believed);
    }
    if (divergent) {
      lane.raise(
        ALERT.streamDivergence,
        "critical",
        believed === "live"
          ? `the control plane believes the stream live; the engine reports it ${transport}`
          : `the engine reports the stream ${transport} while the control plane believes it idle: it is on air`,
      );
    } else {
      lane.clear(ALERT.streamDivergence.id, `consistent again: believed ${believed}, reported ${transport}`);
    }
  }

  /**
   * §10.1.4: with no live claim on the stream, a fresh engine report that
   * postdates the anchor corrects the belief by the mapping. The server lands
   * it as a detection transaction. It clears no alert: corrections move the
   * belief, not the lane (§10.1.2's clearing rule for `outputs.held`).
   */
  private correction(): void {
    const fresh = this.freshReport();
    if (fresh === null || this.streamClaimLive() || fresh.receivedAt <= this.streamAnchor) return;
    const token = fresh.frame.streamTransportState;
    if (token === undefined) return;
    const to = beliefFromReport(token);
    const from = this.i.state.streamState;
    if (to === null || to === from) return;
    this.i.correct({ field: "streamState", from, to, token, ageMs: this.i.now() - fresh.receivedAt });
  }

  /** Whether a command still holds the stream belief (§10.1.3's first tier). */
  private streamClaimLive(): boolean {
    const e = this.pending.get("stream");
    return (e !== undefined && e.processedAt === null && e.expiredAt === null) || this.showStopPending !== null || this.owed.has("stream");
  }

  /** `show.stop` returned with outputs still active: it was not acknowledged (SPEC §5.9.5). */
  held(stopVersion: number): void {
    const { state } = this.i;
    // The stop's claim expired with its window. Only a report that postdates
    // this expiry may correct the belief, and the stop's own late
    // acknowledgement is still awaited (path (i)).
    this.showStopPending = null;
    this.heldStopVersion = stopVersion;
    this.streamAnchor = Math.max(this.streamAnchor, this.i.now());
    this.recordAnchor = Math.max(this.recordAnchor, this.i.now());
    this.i.lane.raise(
      ALERT.outputsHeld,
      "warning",
      `show.stop (stateVersion ${stopVersion}) was not acknowledged within ${this.i.windowMs} ms; outputs held: record ${state.recordState}, stream ${state.streamState}`,
    );
  }

  close(): void {
    for (const entry of this.pending.values()) if (entry.timer) clearTimeout(entry.timer);
    for (const timer of this.owed.values()) clearTimeout(timer);
    if (this.showStopTimer) clearTimeout(this.showStopTimer);
  }
}
