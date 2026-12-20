//! A show's dropped-frame record (AC-5; the operator's rulings of 2026-12-18
//! 01:05: the record file in the run folder is the evidence, and a gap of
//! more than 2 s between engine reports leaves it unproven).
//!
//! AC-5 needs zero dropped View frames, and the run must prove it. The
//! engine's `droppedFramesTotal` counts the process's dropped View frames
//! (§10.2: the master clock reached the next frame's boundary before the
//! View's submit, plus frames the loop never drew); nothing kept it. This
//! keeps, from the show's start to its stop, what the engine reported:
//!
//! - the counter at the start and at the end, and so the show's drops;
//! - every engine instance that reported: a restarted engine counts from 0,
//!   so its drops are added from 0, never read as a bare end-minus-start;
//! - the longest silence between reports (the start and the end included).
//!
//! `proven` is true only when one engine reported throughout, no silence
//! was longer than `PROVEN_GAP_MS`, there was a report at all, and the show
//! ended with a stop (not with the control plane going down). Otherwise it
//! is false and `notProven` says why. The count is kept either way.
//!
//! `ShowRecorder` is pure; `ShowRecords` writes it: a running copy every
//! `RUNNING_WRITE_MS` (a crash keeps the last good reading), the final record
//! at the end, both atomically, and one telemetry line a second beside it.

import { appendFileSync, mkdirSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";

/** The longest silence between engine reports a proven record allows (ruled 2026-12-18). */
export const PROVEN_GAP_MS = 2000;
/** How often the running copy is rewritten. */
export const RUNNING_WRITE_MS = 5000;
/** How often a telemetry line is appended. */
export const TELEMETRY_LINE_MS = 1000;

export type ShowEnd = "show.stop" | "cp-shutdown";

export interface ShowRecordStart {
  at: number;
  showId: string | null;
  packagePath: string | null;
  houseRate: number | null;
  /** The engine's last report before the start, if one is fresh. */
  engine: { instanceId: string | null; droppedFramesTotal: number } | null;
  /** The show was already running when this control plane took it over
   * (a restart mid-show): its start, and any drops before, were not seen. */
  adopted?: boolean;
}

export interface EngineReading {
  at: number;
  instanceId: string | null;
  droppedFramesTotal: number;
}

export interface ShowRecordFile {
  kind: "nbe.showRecord";
  version: 1;
  showId: string | null;
  packagePath: string | null;
  houseRate: number | null;
  startedAt: string;
  endedAt: string | null;
  durationMs: number;
  /** Null while the show runs (a running copy). */
  ended: ShowEnd | null;
  /** View frames dropped during the show, every engine instance's added. */
  dropped: number;
  droppedAtStart: number | null;
  droppedAtEnd: number | null;
  engineInstances: Array<string | null>;
  reports: number;
  maxReportGapMs: number;
  /** Null while the show runs. */
  proven: boolean | null;
  notProven: string[];
  summary: string;
}

export function formatDuration(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = String(s % 60).padStart(2, "0");
  return h > 0 ? `${h}h${String(m).padStart(2, "0")}m${sec}s` : `${m}m${sec}s`;
}

export class ShowRecorder {
  private readonly startAt: number;
  private lastAt: number;
  private maxGap = 0;
  private reports = 0;
  private instance: string | null | undefined;
  private readonly instances: Array<string | null> = [];
  /** The counter value this instance's drops are counted from. */
  private baseline: number | null;
  private last: number | null;
  private droppedAtStart: number | null;
  /** Drops of instances that have been replaced. */
  private carried = 0;
  private restarted = false;

  constructor(private readonly info: ShowRecordStart) {
    this.startAt = info.at;
    this.lastAt = info.at;
    if (info.engine) {
      this.instance = info.engine.instanceId;
      this.instances.push(info.engine.instanceId);
      this.baseline = info.engine.droppedFramesTotal;
      this.last = info.engine.droppedFramesTotal;
      this.droppedAtStart = info.engine.droppedFramesTotal;
    } else {
      this.instance = undefined;
      this.baseline = null;
      this.last = null;
      this.droppedAtStart = null;
    }
  }

  report(r: EngineReading): void {
    this.maxGap = Math.max(this.maxGap, r.at - this.lastAt);
    this.lastAt = Math.max(this.lastAt, r.at);
    this.reports += 1;
    if (this.instance === undefined || this.baseline === null || this.last === null) {
      // No reading at the start: the first report is the baseline.
      this.instance = r.instanceId;
      this.instances.push(r.instanceId);
      this.baseline = r.droppedFramesTotal;
      this.droppedAtStart = r.droppedFramesTotal;
    } else if (this.instance === null && r.instanceId !== null && r.droppedFramesTotal >= this.last) {
      // The engine named itself after it first reported: the same engine.
      this.instance = r.instanceId;
      this.instances[this.instances.length - 1] = r.instanceId;
    } else if (r.instanceId !== this.instance || r.droppedFramesTotal < this.last) {
      // Another engine process (or its counter went back): it counts from 0.
      this.carried += this.last - this.baseline;
      this.restarted = true;
      this.instance = r.instanceId;
      this.instances.push(r.instanceId);
      this.baseline = 0;
    }
    this.last = r.droppedFramesTotal;
  }

  snapshot(at: number, ended: ShowEnd | null): ShowRecordFile {
    const maxGap = ended === null ? this.maxGap : Math.max(this.maxGap, at - this.lastAt);
    const dropped = this.carried + (this.last !== null && this.baseline !== null ? this.last - this.baseline : 0);
    const notProven: string[] = [];
    if (this.info.adopted) notProven.push("adopted-after-cp-restart");
    if (this.reports === 0 && this.droppedAtStart === null) notProven.push("no-engine-reports");
    if (this.restarted) notProven.push("engine-restarted");
    if (maxGap > PROVEN_GAP_MS) notProven.push(`telemetry-gap ${maxGap} ms`);
    if (ended === "cp-shutdown") notProven.push("cp-shutdown");
    const proven = ended === null ? null : notProven.length === 0;
    const durationMs = at - this.startAt;
    const frames = `${dropped} dropped View frame${dropped === 1 ? "" : "s"}`;
    const why =
      proven === null
        ? `running; max gap ${(maxGap / 1000).toFixed(1)} s so far`
        : proven
          ? `proven: one engine, max gap ${(maxGap / 1000).toFixed(1)} s`
          : `NOT proven: ${notProven.join(", ")}`;
    return {
      kind: "nbe.showRecord",
      version: 1,
      showId: this.info.showId,
      packagePath: this.info.packagePath,
      houseRate: this.info.houseRate,
      startedAt: new Date(this.startAt).toISOString(),
      endedAt: ended === null ? null : new Date(at).toISOString(),
      durationMs,
      ended,
      dropped,
      droppedAtStart: this.droppedAtStart,
      droppedAtEnd: this.last,
      engineInstances: [...this.instances],
      reports: this.reports,
      maxReportGapMs: maxGap,
      proven,
      notProven,
      summary: `show ${formatDuration(durationMs)}: ${frames} (${why})`,
    };
  }
}

/** Writes a show's record into `dir` (the run folder's `shows/`). */
export class ShowRecords {
  private current: { recorder: ShowRecorder; base: string; lastWrite: number; lastLine: number } | null = null;

  constructor(
    private readonly dir: string,
    private readonly warn: (m: string) => void = () => {},
  ) {}

  get active(): boolean {
    return this.current !== null;
  }

  start(info: ShowRecordStart): void {
    if (this.current) return;
    const base = join(this.dir, new Date(info.at).toISOString().replace(/[:.]/g, "-"));
    this.current = { recorder: new ShowRecorder(info), base, lastWrite: info.at, lastLine: 0 };
    this.write(info.at, null);
  }

  report(r: EngineReading & { masterClockFrame?: number; masterClockState?: string | null }): void {
    const c = this.current;
    if (!c) return;
    c.recorder.report(r);
    if (r.at - c.lastLine >= TELEMETRY_LINE_MS) {
      c.lastLine = r.at;
      this.tryIo(() =>
        appendFileSync(
          `${c.base}.telemetry.jsonl`,
          `${JSON.stringify({ t: new Date(r.at).toISOString(), instanceId: r.instanceId, droppedFramesTotal: r.droppedFramesTotal, masterClockFrame: r.masterClockFrame ?? null, masterClockState: r.masterClockState ?? null })}\n`,
        ),
      );
    }
    if (r.at - c.lastWrite >= RUNNING_WRITE_MS) this.write(r.at, null);
  }

  /** The show ended: the final record, written; null when no show was recorded. */
  end(at: number, how: ShowEnd): ShowRecordFile | null {
    const c = this.current;
    if (!c) return null;
    const rec = this.write(at, how);
    this.current = null;
    return rec;
  }

  private write(at: number, ended: ShowEnd | null): ShowRecordFile {
    const c = this.current!;
    const rec = c.recorder.snapshot(at, ended);
    c.lastWrite = at;
    this.tryIo(() => {
      mkdirSync(this.dir, { recursive: true });
      const tmp = `${c.base}.json.tmp`;
      writeFileSync(tmp, `${JSON.stringify(rec, null, 2)}\n`);
      renameSync(tmp, `${c.base}.json`);
    });
    return rec;
  }

  private tryIo(f: () => void): void {
    try {
      f();
    } catch (e) {
      this.warn(`show record: ${(e as Error).message}`);
    }
  }
}
