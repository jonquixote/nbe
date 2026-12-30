//! Persistence (Section 5.1, addendum 02a §2.9/2.10), as the journal of
//! review4 step 4 (the user's ruling of 2026-11-16 23:45, work order 4).
//!
//! What is written: the whole control-plane state a restart would need (the
//! rundown's item states, the ticker with its TTLs, the guest registry,
//! automation, snapshots, the commanded outputs, what is on air), with the
//! version and the package identity. What is RESTORED is unchanged: Rule 10
//! restores the version and the package identity only and never resurrects
//! RUNNING; adopting a running engine is review4 step 7. The rest of the
//! journal is there for it.
//!
//! When: a command that changes on-air intent (take, cut, show lifecycle,
//! record, stream, guest) is written before its response is sent; anything
//! else within 50 ms.
//!
//! How: the body and its SHA-256 go to a temp file, which is fsynced and
//! renamed over the file after the previous file is renamed to
//! `<file minus .json>.prev.json`; the directory is fsynced. On start the
//! newest file whose checksum holds is read (the file, then the previous
//! one). A torn or corrupted file is skipped, never half-read.
//!
//! The writes are asynchronous and run one at a time, in order. Each fsync
//! costs about 20 ms on the reference Mac, so a write is about 40 ms. Done
//! synchronously, it held the whole event loop (every connection, every
//! telemetry tick) for that long on every take; now only the take's own
//! response waits for it.

import { captionsOutOf } from "./captions.js";
import { tickerJournal, tickerOf } from "./ticker.js";
import { createHash } from "node:crypto";
import { existsSync, readFileSync, realpathSync } from "node:fs";
import { mkdir, open, rename } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve, sep } from "node:path";
import { InputSettingSchema } from "./protocol.js";
import { RundownPlanSchema } from "./rundown.js";
import type { ControlPlaneState, ManifestIdentity } from "./state.js";

export interface PersistedSnapshot {
  stateVersion: number;
  manifestIdentity: ManifestIdentity | null;
  recoveredAt: number;
}

/** What the journal holds besides the version and the package identity. */
export interface JournalBody extends PersistedSnapshot {
  journal: Record<string, unknown>;
}

/** The file: a schema, the body's checksum, and the body. */
interface JournalFile {
  schema: 2;
  checksum: string;
  body: JournalBody;
}

export interface PersistenceHooks {
  onDirty(): void;
  flushNow(): void;
  /** After an accepted command: on-air intent is written before the response
   * (the returned promise settles once it is on disk). */
  onCommitted?(command: string): void | Promise<void>;
  /** False from a failed journal write until the next write succeeds
   * (review4 step 5: the signal lane raises `audit.sinkFailed` on it). */
  writeOk?(): boolean;
  /** Review4 step 7b: facts the state does not hold, written beside it
   * (the automation backlog adoption reports as dropped). */
  journalExtras?(fn: () => Record<string, unknown>): void;
  /** Review4 step 7b: the journal `restore()` read, for adoption; null when
   * none was read, or one in the pre-journal format. */
  restoredJournal?(): JournalBody | null;
}

/** Commands whose effect is on air: written before their response. */
const ON_AIR_PREFIXES = ["view.", "show.", "record.", "stream.", "guest.", "rundown.", "scene.", "edit.", "input.", "webcam.", "asset.", "transition.", "slides.", "routine.", "captions."];

export function changesOnAirIntent(command: string): boolean {
  return ON_AIR_PREFIXES.some((p) => command.startsWith(p));
}

const sha256 = (s: string): string => createHash("sha256").update(s).digest("hex");

/** The previous journal beside `path` (`state.json` → `state.prev.json`). */
export function prevPath(path: string): string {
  return path.endsWith(".json") ? path.slice(0, -".json".length) + ".prev.json" : path + ".prev";
}

/** The journal of `state` now. */
export function journalOf(state: ControlPlaneState): Record<string, unknown> {
  const obj = <V>(m: Map<string, V>): Record<string, V> => Object.fromEntries(m);
  return {
    showState: state.showState,
    // Review4 step 7b: §5.9.4's load identity is the path AND this
    // generation; adoption compares both with the engine's hello.
    packageLoadStateVersion: state.pkg ? state.packageLoadStateVersion : null,
    viewItem: state.viewItem,
    viewItemStartFrame: state.viewItemStartFrame,
    previewItem: state.previewItem,
    fallbackActive: state.fallbackActive,
    ftbActive: state.ftbActive,
    itemStates: obj(state.itemStates),
    visibleOverlays: [...state.visibleOverlays],
    graphics: obj(state.graphics),
    // SPEC v0.4.44 row 5: adoption restores them, and its resync sends them.
    elementPatches: obj(state.elementPatches),
    breakingVisible: state.breakingVisible,
    breakingFields: state.breakingFields,
    // v0.4.46 row 71: with the show it is of.
    ...tickerJournal(state),
    tickerShow: state.tickerShow,
    audioBuses: obj(state.withNoHands().audioBuses),
    libraryLevels: obj(state.libraryLevels),
    // v0.4.46 row 21: the show's planned length the operator set, or null.
    showLength: state.showLength,
    guests: obj(state.withNoHands().guests),
    // v0.4.46 row 28: where each open web page is, so a restart opens it again.
    pages: obj(state.pages),
    // Row 88: which are without their background, and which addresses always are.
    seeThroughPages: [...state.seeThroughPages],
    seeThroughAddresses: [...state.seeThroughAddresses],
    // v0.4.46 row 39: the devices the operator chose.
    inputSettings: obj(state.inputSettings),
    // v0.4.46 row 51: whether the show is a camera in other programs.
    webcam: state.webcam,
    // Row 83: and whether the captions go out in the stream.
    captionsOut: state.captionsOut,
    // v0.4.46 row 55: how far music goes down under a voice.
    underVoiceDb: state.ducking.underVoiceDb,
    // v0.4.46 row 30: each show's running order as the operator left it.
    rundownPlans: obj(state.rundownPlans),
    missing: [...(state.pkg?.missing ?? [])],
    automationHold: state.automationHold,
    automationRules: obj(state.automationRules),
    snapshots: obj(state.snapshots),
    markers: state.markers,
    recordState: state.recordState,
    streamState: state.streamState,
  };
}

/** A version a journal may carry: a safe, non-negative integer. */
const validVersion = (v: unknown): v is number => typeof v === "number" && Number.isSafeInteger(v) && v >= 0;

function parseFile(path: string): (Partial<JournalFile> & Partial<PersistedSnapshot>) | null {
  if (!existsSync(path)) return null;
  try {
    return JSON.parse(readFileSync(path, "utf8")) as Partial<JournalFile> & Partial<PersistedSnapshot>;
  } catch {
    return null;
  }
}

/** Read one journal file: its body if the checksum holds, else null. The
 * pre-journal format (version, identity, time; no checksum) is read only
 * with `allowLegacy`.
 *
 * The checksum detects a torn or corrupted file. It is not authentication:
 * anyone who can write the file can write a matching checksum. */
export function readJournal(path: string, opts: { allowLegacy?: boolean } = {}): JournalBody | PersistedSnapshot | null {
  const f = parseFile(path);
  if (f === null) return null;
  if (f.schema === 2) {
    if (typeof f.checksum !== "string" || f.body === undefined) return null;
    if (sha256(JSON.stringify(f.body)) !== f.checksum) return null;
    return validVersion(f.body.stateVersion) ? f.body : null;
  }
  if (!opts.allowLegacy) return null;
  return validVersion(f.stateVersion) ? (f as PersistedSnapshot) : null;
}

/** Whether `dir` is, or is inside, the OS temp directory, with symbolic
 * links resolved on both sides (a link elsewhere into the temp directory is
 * still the temp directory). A path that does not exist yet is resolved
 * through its nearest existing ancestor. */
export function isUnderTemp(dir: string, temp: string = tmpdir()): boolean {
  const real = (p: string): string => {
    let cur = resolve(p);
    const rest: string[] = [];
    while (!existsSync(cur)) {
      const parent = dirname(cur);
      if (parent === cur) break;
      rest.unshift(basename(cur));
      cur = parent;
    }
    const base = existsSync(cur) ? realpathSync(cur) : cur;
    return join(base, ...rest);
  };
  const dirs = [resolve(dir), real(dir)];
  const temps = [resolve(temp), real(temp)];
  return dirs.some((d) => temps.some((t) => d === t || d.startsWith(t + sep)));
}

export class StatePersistence implements PersistenceHooks {
  private dirty = false;
  private timer: ReturnType<typeof setTimeout> | null = null;
  /** The writes, one at a time, in order. */
  private chain: Promise<void> = Promise.resolve();
  private seq = 0;
  /** Which file the last restore read ("current", "previous" or null). */
  restoredFrom: "current" | "previous" | null = null;
  private restored: JournalBody | null = null;
  private extras: (() => Record<string, unknown>) | null = null;

  journalExtras(fn: () => Record<string, unknown>): void {
    this.extras = fn;
  }

  restoredJournal(): JournalBody | null {
    return this.restored;
  }
  /** The last write's failure, if any (the next one tries again). */
  lastError: unknown = null;

  constructor(
    private readonly state: ControlPlaneState,
    private readonly path: string,
    private readonly debounceMs = 50,
  ) {}

  /** Mark dirty; write after a debounce window. */
  onDirty(): void {
    this.dirty = true;
    if (this.timer) return;
    this.timer = setTimeout(() => {
      this.timer = null;
      this.flushNow();
    }, this.debounceMs);
    this.timer.unref?.();
  }

  /** After an accepted command: an on-air command is written now and the
   * promise settles once it is on disk (the response waits for it);
   * anything else within the debounce. */
  onCommitted(command: string): void | Promise<void> {
    if (changesOnAirIntent(command)) {
      this.dirty = true;
      return this.flush();
    }
    this.onDirty();
  }

  writeOk(): boolean {
    return this.lastError === null;
  }

  /** Queue a write now (show-state transitions call it). Does not wait. */
  flushNow(): void {
    void this.flush();
  }

  /** Queue a write now; settles once it is on disk. */
  flush(): Promise<void> {
    if (this.timer) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    const next = this.chain.then(() => this.write());
    this.chain = next.catch((e: unknown) => {
      // A failed write never fails the command (review4 step 5): the signal
      // lane raises `audit.sinkFailed` from `writeOk()`. The state is still
      // not on disk, so the next write writes it.
      this.lastError = e;
      this.dirty = true;
      console.error(`control-plane journal: write failed: ${String(e)}`);
    });
    return this.chain;
  }

  /** One write: the state as it is now, so a later write never holds older
   * state than an earlier one. */
  private async write(): Promise<void> {
    if (!this.dirty) return;
    this.dirty = false;
    const body: JournalBody = {
      stateVersion: this.state.stateVersion,
      manifestIdentity: this.state.manifestIdentity(),
      recoveredAt: Date.now(),
      journal: { ...journalOf(this.state), ...(this.extras?.() ?? {}) },
    };
    const file: JournalFile = { schema: 2, checksum: sha256(JSON.stringify(body)), body };
    const dir = dirname(this.path);
    await mkdir(dir, { recursive: true });
    const tmp = `${this.path}.tmp-${process.pid}-${++this.seq}`;
    const fh = await open(tmp, "w");
    try {
      await fh.writeFile(JSON.stringify(file));
      await fh.sync();
    } finally {
      await fh.close();
    }
    if (existsSync(this.path)) await rename(this.path, prevPath(this.path));
    await rename(tmp, this.path);
    await fsyncDir(dir);
    this.lastError = null;
  }

  /** Settle once every queued write is on disk (tests, shutdown). */
  settled(): Promise<void> {
    return this.chain;
  }

  /**
   * Rule 10: restore the version + package identity, mark recovered,
   * require an explicit show.load. NEVER restore showState RUNNING. The
   * newest journal whose checksum holds is read: the file, then the
   * previous one. With them come the operator's running orders (v0.4.46 row
   * 30): preparation, not a state of the air, and each waits for its show.
   * And the cameras and the microphone they chose (row 39), and the web
   * addresses they see through (row 88), which are this Mac's whatever the
   * show.
   */
  restore(): boolean {
    this.restoredFrom = null;
    this.restored = null;
    const files = [
      ["current", this.path],
      ["previous", prevPath(this.path)],
    ] as const;
    // A one-way ratchet: once a journal (schema 2) has been written here, a
    // file in the pre-journal format beside it is not ours to trust.
    const allowLegacy = !files.some(([, p]) => parseFile(p)?.schema === 2);
    for (const [which, p] of files) {
      const data = readJournal(p, { allowLegacy });
      if (data === null) continue;
      this.state.stateVersion = data.stateVersion;
      this.state.showState = "UNLOADED";
      this.state.pkg = null;
      this.restoredFrom = which;
      this.restored = "journal" in data ? data : null;
      for (const [showId, kept] of Object.entries((this.restored?.journal.rundownPlans ?? {}) as Record<string, unknown>)) {
        const plan = RundownPlanSchema.safeParse(kept);
        if (plan.success) this.state.rundownPlans.set(showId, plan.data);
      }
      for (const [input, kept] of Object.entries((this.restored?.journal.inputSettings ?? {}) as Record<string, unknown>)) {
        const setting = InputSettingSchema.safeParse(kept);
        if (setting.success) this.state.inputSettings.set(input, setting.data);
      }
      const clear = this.restored?.journal.seeThroughAddresses;
      if (Array.isArray(clear)) this.state.seeThroughAddresses = new Set(clear.filter((m) => typeof m === "string"));
      this.state.webcam = this.restored?.journal.webcam === true;
      this.state.captionsOut = captionsOutOf(this.restored?.journal.captionsOut);
      const { tickerShow, ...journal } = this.restored?.journal ?? {};
      if (typeof tickerShow === "string") this.state.setTicker(tickerOf(journal), tickerShow);
      const under = this.restored?.journal.underVoiceDb;
      if (typeof under === "number" && under >= -60 && under <= 0) this.state.ducking.underVoiceDb = under;
      return data.manifestIdentity != null;
    }
    return false;
  }
}

/** Make a rename durable: fsync the directory that holds it. */
async function fsyncDir(dir: string): Promise<void> {
  try {
    const fh = await open(dir, "r");
    try {
      await fh.sync();
    } finally {
      await fh.close();
    }
  } catch {
    // A filesystem that cannot fsync a directory still has the file's own
    // fsync; the rename is then as durable as that filesystem makes it.
  }
}
