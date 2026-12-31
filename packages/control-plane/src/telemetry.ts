//! Telemetry (Section 10.1 + addendum 02a §1.2): ownership is split.
//! The control plane owns show-state fields; the render node owns clock/perf
//! fields. The merge caches the last engine report with a staleness
//! threshold — a stale report means stub values plus `engineConnected: false`.
//! Field shape is always complete: consumers never see a missing field.

import type { AutoLevelLine, BrowserLine, CompressorLine, EngineTelemetryFrame, ErrorCode, GpuLine, LiveInputLine, OverlayStateLine, RecordTakeLine, SoundboardVoiceLine, UnderVoiceLine } from "./protocol.js";
import type { ControlPlaneState, ShowState } from "./state.js";
import { guestFiles, recordMinutesLeft, type Alert } from "./alerts.js";

export interface TelemetryTick {
  // timing
  ts: number;
  // engine-owned (stubbed when stale)
  /** SPEC §10.1 (v0.4): control-plane owned. */
  /** The operator's view of it: LOADING while the engine has not applied the load (`publicShowState`). */
  showState: ShowState | "LOADING";
  masterClockFrame: number;
  /** SPEC §11.4, §10.1 (v0.4.15 row 1): see `masterClockState()`. */
  masterClockState: MasterClockStateReading;
  droppedFramesTotal: number;
  renderGpuTimeMs: number;
  decodeSessions: number;
  vramUsedMib: number;
  textureCacheUsedMib: number;
  streamBufferMs: number;
  /** v0.4.46 row 15: a stopped delayed stream still sending its audience the
   *  end, ms until it closes; null when no drain runs or no fresh report. */
  streamDrainLeftMs: number | null;
  /** v0.4.46 row 42: each place the live stream goes to; empty with none, or no fresh report. */
  streamPlaces: Array<{ id: string; state: string; trouble?: string | undefined; dropped: number }>;
  recordSpaceMib: number;
  masterClockDriftMs: number;
  fallbackActive: boolean;
  /** v0.4.46 row 73: who holds the slate (`held`, `late`, `draw`, `live:<source>`); empty when nobody does. */
  fallbackBy: string[];
  /** v0.4.46 row 73: the items that would put the slate up now, with the cameras and guests that are not there. */
  notThere: { itemId: string; sources: string[] }[];
  degradationRung: number;
  /** SPEC §10.3 (v0.4.7): watchdog trips — the fault counter — and its
   *  recoveries. Engine-owned; 0 when no fresh engine report. */
  watchdogTripsTotal: number;
  watchdogClearsTotal: number;
  /** SPEC §12.8.1 rule 4 (v0.4.8 row 12): the View's clip frames held, not yet resident. */
  readAheadMissesTotal: number;
  /** SPEC §10.1 (v0.4.14 row 1): assets failed to decode at show.load, and the subset no Item uses. */
  decodeFailuresTotal: number;
  unattributableDecodeFailuresTotal: number;
  // control-plane-owned
  viewItem: string | null;
  previewItem: string | null;
  /** On-air overlays (SPEC §7.10); surfaces `overlay.show`/`hide`. */
  visibleOverlays: string[];
  /** The operator's view (2026-12-01): `starting` until the engine reports the
   *  stream publishing, then `live`; `failed` (with `streamFailure`) on timeout
   *  or error; `reconnecting`, `held`, `idle`. The commanded belief is
   *  `commandedStreamState`. */
  streamState: string;
  /** Likewise: `starting`, `recording` once the engine reports its take, `failed`, `idle`. */
  recordState: string;
  streamFailure: string | null;
  recordFailure: string | null;
  /** 2026-12-02: rough minutes of take left on the record volume at the take's
   *  rate, before the engine's stop floor; null with no fresh measurement. */
  recordMinutesLeft: number | null;
  /** The engine's last refused directive (2026-12-02): command, stateVersion, token, reason, when (ms); null with none. */
  engineRefusal: { command: string; stateVersion: number; code: ErrorCode; reason: string; at: number } | null;
  commandedStreamState: string;
  commandedRecordState: string;
  automationHold: boolean;
  qualityProfile: string | null;
  // audio (SPEC §8.9, §8.10, new in v0.3.3)
  audioUnderrunsTotal: number;
  audioDriftMs: number;
  busPeakDbfs: Record<string, number>;
  /** v0.4.46 row 38: whether the item on the View has the show's microphone
   *  off, as the show is written; null with no fresh report. */
  micClosed: boolean | null;
  // addendum fields
  engineConnected: boolean;
  deprecationWarnings: Array<{ command: string; resolvedTo: string; stateVersionAtTime: number }>;
  /** ZERO-COPY: which frame path the record tap took — `"zeroCopy"`,
   *  `"cpuReadback"`, or `"none"` before any take has selected one. Required,
   *  not optional: §10.1.1 says a telemetry consumer must never see a missing
   *  field, and that holds for the control plane's tick as much as the
   *  engine's. */
  recordTapPath: string;
  /** Why that path was chosen, so a fallback is distinguishable from a choice.
   *  `"none"` before any take. Required, same reason. */
  recordTapReason: string;
  /** SPEC §10.1 (v0.4.6): the stream transport's own state — `"live"`,
   *  `"reconnecting"`, `"closed"`, or `"none"` before any stream has started.
   *  Engine-owned; `streamState` above is the commanded one and stays `"live"`
   *  through a redial (§9.5), so this is where a redial is visible. Required,
   *  same reason as `recordTapPath`. */
  streamTransportState: string;
  /** The engine's take: `"recording"`, `"failed"` with the engine's reason
   *  (its record thread ended without a stop: nothing more is recorded), or
   *  the `"none"` stub with no take running or no fresh report. Engine-owned;
   *  `recordState` above is the commanded one. */
  recordTake: RecordTakeLine;
  /** The device-audio design record, D5 and D6: which output device carries
   *  program audio — `"open"`, `"null"` (silent by configuration), `"absent"`,
   *  `"lost"`, or `"none"` with no fresh engine report. Engine-owned; required,
   *  same reason as `recordTapPath`. */
  audioDevice: { state: string; name: string | null; rateHz: number | null; reason: string | null };
  /** D5's amendment: the master limiter's ceiling in force, value and source.
   *  Engine-owned, read-only; `null` with no fresh engine report, because the
   *  control plane must not claim a ceiling it has not been told. */
  audioLimiterCeiling: { dbtp: number; source: string } | null;
  /** PR A: what the engine reports it has on air above the program picture.
   *  Engine-owned; `null` with no fresh engine report, for the reason
   *  `audioLimiterCeiling` is: the control plane does not fabricate it. */
  engineOverlayState: OverlayStateLine | null;
  /** PR C: the engine's live inputs (cameras); empty with no fresh engine report. */
  liveInputs: LiveInputLine[];
  /** v0.4.46 row 28: the open web pages as the engine reports them; empty with
   *  none open or no fresh engine report. */
  browsers: BrowserLine[];
  /** GUI PR 4 (2026-12-04): the soundboard voices the engine reports playing,
   *  oldest first; empty with none playing or no fresh engine report (the
   *  control plane does not claim a sound plays that it has not been told of). */
  soundboardVoices: SoundboardVoiceLine[];
  /** Board v2 (2026-12-04): when REC and STREAM went live as the operator
   *  sees them, ms since the epoch; null while not live. Control-plane owned
   *  (it moves on the engine's reports, without a state version). */
  recordLiveSince: number | null;
  streamLiveSince: number | null;
  /** SPEC v0.4.26 row 1: the engine's load, engine-owned. -1 with no
   *  measurement or no fresh engine report (not fabricated as 0). */
  engineCpuPercent: number;
  frameWorkMsMax: number;
  frameWorkMsMean: number;
  /** SPEC v0.4.27 row 1: the GPU the engine renders on; null with no fresh
   *  engine report. */
  gpu: GpuLine | null;
  /** SPEC v0.4.28 row 1: the program's loudness (LUFS) and true peak (dBTP),
   *  engine-owned. -1 with no measurement or no fresh engine report. */
  programMomentaryLufs: number;
  programShortTermLufs: number;
  programIntegratedLufs: number;
  programTruePeakDbtp: number;
  /** SPEC v0.4.29 row 1: the master compressor in force (engine-owned; null
   *  with no fresh engine report, like `audioLimiterCeiling`), and its most
   *  gain reduction since the last tick, dB (-1 with no fresh report). */
  audioCompressor: CompressorLine | null;
  masterCompressorGrDb: number;
  /** SPEC v0.4.30 row 1: the master auto-level (on, target, gain in force);
   *  null with no fresh engine report. */
  audioAutoLevel: AutoLevelLine | null;
  /** v0.4.46 row 55: how far down music goes under a voice, and is now; null
   *  with no fresh engine report. */
  audioUnderVoice: UnderVoiceLine | null;
  /** SPEC v0.4.35 row 1: the master spectrum (30 third-octave bands, dB re
   *  full scale); null while the analyzer is off or with no fresh report. */
  masterSpectrumDb: number[] | null;
  /** SPEC §10.1.2 (v0.4.8 row 8): the operator-signal lane, control-plane owned, the same list every snapshot surface carries. */
  alerts: Alert[];
  /** SPEC §10.1.2: R18's fallback flag. */
  health: { auditSinkOk: boolean };
  /** SPEC v0.4.44 row 2: directives a connected render node did not take, since the control plane started. */
  directivesDropped: number;
}

/** The stub a telemetry field carries before its subsystem has run (§10.1.1).
 *  Mirrors `nbe_protocol::tap_none`. */
export const TAP_NONE = "none";

/** `streamBufferMs` when no measurement exists — no stream session, or no
 *  fresh engine report (SPEC §10.1, ratified v0.4.6). Negative milliseconds
 *  are impossible, so it never collides with a live session's honest `0`,
 *  "the buffer is empty". Mirrors `nbe_protocol::STREAM_BUFFER_NO_SESSION_MS`. */
export const STREAM_BUFFER_NO_SESSION_MS = -1;

/** How long a cached engine report stays authoritative (default 2 s). */
export const ENGINE_TELEMETRY_TTL_MS = 2000;

export interface EngineReport {
  frame: EngineTelemetryFrame;
  receivedAt: number;
}

export type MasterClockStateReading = "RUNNING" | "STOPPED" | "UNKNOWN";

/**
 * The master clock's state for the status endpoint (SPEC §10.4 item 2), for
 * `renderNode.clockState`, and for the tick (v0.4.15 row 1).
 * - With a fresh report, it is the render node's own clock state.
 * - With no fresh report, it is `UNKNOWN`.
 * - From an engine older than the field, it is the control plane's
 *   `showState`, as it was before v0.4.15.
 *
 * Until v0.4.15 it was always that last case: the wire said RUNNING while
 * the engine's clock was still STOPPED (the v0.5 outline's §1 item 9, which
 * made finding R5 read as a clock defect).
 */
export function masterClockState(state: ControlPlaneState, engine: WorldTelemetry, now: number): MasterClockStateReading {
  const last = engine.last;
  if (last === null || now - last.receivedAt > ENGINE_TELEMETRY_TTL_MS) return "UNKNOWN";
  return last.frame.masterClockState ?? (state.showState === "RUNNING" ? "RUNNING" : "STOPPED");
}

export function buildTick(
  state: ControlPlaneState,
  engine: WorldTelemetry,
  now: number,
  peaks?: PeakCursor,
): TelemetryTick {
  const engineFresh = engine.last !== null && now - engine.last.receivedAt <= ENGINE_TELEMETRY_TTL_MS;
  const f = engineFresh ? engine.last!.frame : null;
  return {
    ts: now,
    showState: state.publicShowState() as ShowState | "LOADING",
    masterClockFrame: f?.masterClockFrame ?? 0,
    masterClockState: masterClockState(state, engine, now),
    droppedFramesTotal: f?.droppedFramesTotal ?? 0,
    renderGpuTimeMs: f?.renderGpuTimeMs ?? 0,
    decodeSessions: f?.decodeSessions ?? 0,
    vramUsedMib: f?.vramUsedMib ?? 0,
    textureCacheUsedMib: f?.textureCacheUsedMib ?? 0,
    // §10.1, ratified v0.4.6: buffered ms while a session exists; -1 when no
    // measurement exists — the engine's no-session value forwarded, or no
    // fresh engine report at all. A live session's 0 means "the buffer is
    // empty" and stays distinguishable. ~~"§10.1 law: buffered ms, 0 when
    // nothing is buffered or no report is fresh. Idle vs drained-live is
    // `streamState`'s to say, on this tick."~~ — the repair round's wording
    // (`f8ff895`), struck per §2c; §10.1 never carried that sentence, and
    // v0.4.6 wrote the one it does.
    streamBufferMs: f?.streamBufferMs ?? STREAM_BUFFER_NO_SESSION_MS,
    streamDrainLeftMs: f?.streamDrainLeftMs ?? null,
    streamPlaces: f?.streamPlaces ?? [],
    recordSpaceMib: f?.recordSpaceMib ?? 0,
    recordMinutesLeft: f !== null && f.recordSpaceMib > 0 ? recordMinutesLeft(f.recordSpaceMib, guestFiles(f.recordTake)) : null,
    masterClockDriftMs: f?.masterClockDriftMs ?? 0,
    fallbackActive: f?.fallbackActive ?? state.fallbackActive,
    fallbackBy: f?.fallbackBy ?? [],
    notThere: state.itemsNotThere(),
    degradationRung: f?.degradationRung ?? 0,
    watchdogTripsTotal: f?.watchdogTripsTotal ?? 0,
    watchdogClearsTotal: f?.watchdogClearsTotal ?? 0,
    readAheadMissesTotal: f?.readAheadMissesTotal ?? 0,
    decodeFailuresTotal: f?.decodeFailuresTotal ?? 0,
    unattributableDecodeFailuresTotal: f?.unattributableDecodeFailuresTotal ?? 0,
    // ZERO-COPY: always forwarded, stubbed when the engine has not reported
    // one — no stale engine report, or an engine build older than the stub.
    // Still no `?? "cpuReadback"`: `TAP_NONE` is not a path, so a machine that
    // never recorded stays distinguishable from one that fell back to the §0.1
    // assumption 24 allowance. Parsing the field at the boundary is not the
    // same as an operator seeing it, which is what these two lines are for.
    recordTapPath: f?.recordTapPath ?? TAP_NONE,
    recordTapReason: f?.recordTapReason ?? TAP_NONE,
    // SPEC §10.1, v0.4.6. Always forwarded, stubbed — the rule followed is
    // §10.1.1's completeness (the `recordTapPath` FINAL shape, Phase 3b), not
    // the F1-era one it replaced: PR #24's F1 fix forwarded the tap fields
    // only when present, on the reasoning that absence meant "no take yet".
    // §10.1.1 forbids that reasoning, so this is decided against it. A stale
    // report stubs to "none" rather than "closed": with no fresh engine
    // report the control plane does not know what the socket is doing, and
    // `engineConnected: false` already says why.
    streamTransportState: f?.streamTransportState ?? TAP_NONE,
    // Forwarded, stubbed "none" with no fresh report, as the transport is.
    recordTake: f?.recordTake ?? { state: TAP_NONE, reason: null },
    // The device-audio design record: forwarded, stubbed "none" when no fresh
    // report says which device is on air, for the reason `streamTransportState`
    // is. The ceiling is null in that case, not a default: a default would be
    // the control plane fabricating the engine's answer.
    audioDevice: f?.audioDevice ?? { state: TAP_NONE, name: null, rateHz: null, reason: null },
    audioLimiterCeiling: f?.audioLimiterCeiling ?? null,
    engineOverlayState: f?.overlayState ?? null,
    liveInputs: f?.liveInputs ?? [],
    browsers: f?.browsers ?? [],
    soundboardVoices: f?.soundboardVoices ?? [],
    engineCpuPercent: f?.engineCpuPercent ?? -1,
    frameWorkMsMax: f?.frameWorkMsMax ?? -1,
    frameWorkMsMean: f?.frameWorkMsMean ?? -1,
    gpu: f?.gpu ?? null,
    programMomentaryLufs: f?.programMomentaryLufs ?? -1,
    programShortTermLufs: f?.programShortTermLufs ?? -1,
    programIntegratedLufs: f?.programIntegratedLufs ?? -1,
    programTruePeakDbtp: f?.programTruePeakDbtp ?? -1,
    audioCompressor: f?.audioCompressor ?? null,
    masterCompressorGrDb: f?.masterCompressorGrDb ?? -1,
    audioAutoLevel: f?.audioAutoLevel ?? null,
    audioUnderVoice: f?.audioUnderVoice ?? null,
    masterSpectrumDb: f?.masterSpectrumDb ?? null,
    ...liveSince(state, now),
    viewItem: state.viewItem,
    previewItem: state.previewItem,
    visibleOverlays: Array.from(state.visibleOverlays),
    ...outputViews(state, now),
    engineRefusal: state.engineRefusal === null ? null : { ...state.engineRefusal },
    automationHold: state.automationHold,
    // SPEC §10.1.1: the engine's probed (effective) profile wins while its
    // report is fresh; otherwise the manifest's requested profile is the only
    // honest answer the control plane has.
    qualityProfile: f?.qualityProfile ?? state.qualityProfile,
    audioUnderrunsTotal: f?.audioUnderrunsTotal ?? 0,
    audioDriftMs: f?.audioDriftMs ?? 0,
    // R34 (2026-12-04): the loudest of every engine report since this
    // subscriber's last tick, not the latest report's alone. The engine and
    // the subscriber each tick about once a second, unsynchronised: when two
    // engine reports land between two of the subscriber's ticks, the earlier
    // one's window (a 0.4 s stab) was overwritten before any tick carried it.
    // With nothing new since, the latest report's peaks again (a meter holds).
    busPeakDbfs: f === null ? {} : (peaks?.take() ?? f.busPeakDbfs ?? {}),
    micClosed: f === null ? null : f.micClosed === true,
    engineConnected: engineFresh,
    // SPEC §10.1.2: the operator-signal lane, the same list `statusSnapshot` carries.
    alerts: state.alerts.map((a) => ({ ...a })),
    health: { ...state.health },
    directivesDropped: state.directivesDropped,
    // Deprecation warnings are per-subscriber: the server fans each accepted
    // deprecated command into every subscriber's own cursor and fills this in.
    // A shared drain here would hand the warning to whichever tick fired first.
    deprecationWarnings: [],
  };
}

/** Rolling telemetry state: the last engine report, and each subscriber's
 *  peak cursor (R34). */
export interface WorldTelemetry {
  last: EngineReport | null;
  /** Every telemetry subscriber's cursor; an engine report merges into each. */
  peakCursors: Set<PeakCursor>;
}

export function newWorldTelemetry(): WorldTelemetry {
  return { last: null, peakCursors: new Set() };
}

export function ingestEngineFrame(world: WorldTelemetry, frame: EngineTelemetryFrame, now: number): void {
  world.last = { frame, receivedAt: now };
  if (frame.busPeakDbfs) for (const c of world.peakCursors) c.note(frame.busPeakDbfs);
}

/**
 * One subscriber's bus peaks since its last tick (R34, the dress's step 6 on
 * 2026-12-04: the stab played at -20.7 dBFS on the sfx bus and no tick
 * carried it). Each subscriber drains its own, as with its deprecation
 * warnings: a shared drain would hand the peak to whichever tick fired first.
 * Per bus, the loudest report; `take` returns null when nothing arrived since.
 */
export class PeakCursor {
  private merged: Record<string, number> | null = null;

  note(peaks: Record<string, number>): void {
    const m = this.merged ?? {};
    for (const [bus, db] of Object.entries(peaks)) {
      if (!(bus in m) || db > m[bus]!) m[bus] = db;
    }
    this.merged = m;
  }

  take(): Record<string, number> | null {
    const m = this.merged;
    this.merged = null;
    return m;
  }
}

/** The four output fields of a tick: the operator's view and the commanded belief beside it. */
function outputViews(state: ControlPlaneState, now: number): Pick<TelemetryTick, "streamState" | "recordState" | "streamFailure" | "recordFailure" | "commandedStreamState" | "commandedRecordState"> {
  const stream = state.publicStream(now);
  const record = state.publicRecord(now);
  return {
    streamState: stream.state,
    recordState: record.state,
    streamFailure: stream.reason,
    recordFailure: record.reason,
    commandedStreamState: state.streamState,
    commandedRecordState: state.recordState,
  };
}

/** The outputs' live-since clocks, brought up to date for this tick. */
function liveSince(state: ControlPlaneState, now: number): Pick<TelemetryTick, "recordLiveSince" | "streamLiveSince"> {
  state.noteOutputs(now);
  return { recordLiveSince: state.recordLiveSinceMs, streamLiveSince: state.streamLiveSinceMs };
}
