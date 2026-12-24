//! Where the stream goes (SPEC v0.4.46 row 42): YouTube, Twitch, and one place
//! of the operator's own, each switched on or off on the board, any of them at
//! once. With none on, a stream goes to the package's own address, which for a
//! show started by `scripts/nbe up` is this Mac's server.
//!
//! A stream key is a credential. This is the one place that has them: a file
//! of their own (0600), never the journal, the state, the audit log or a
//! message to anyone but the render node, which publishes with them. What a
//! client is told is `view()`: that there is a key, never the key.

import { chmodSync, closeSync, fsyncSync, mkdirSync, openSync, readFileSync, renameSync, statSync, writeSync } from "node:fs";
import { dirname } from "node:path";
import { CpError } from "./protocol.js";
import { readStreamUrlFile, streamHost } from "./stream-url.js";

export const STREAM_PLACES = ["youtube", "twitch", "custom"] as const;
export type StreamPlaceId = (typeof STREAM_PLACES)[number];

/** What the platforms publish: their secure server, and the most video they take. */
const PLATFORMS: Record<Exclude<StreamPlaceId, "custom">, { server: string; maxVideoKbps: number }> = {
  // The server of YouTube's own RTMPS preset (developers.google.com/youtube, "RTMPS ingestion").
  youtube: { server: "rtmps://a.rtmps.youtube.com:443/live2", maxVideoKbps: 51_000 },
  // The default of Twitch's own list (ingest.twitch.tv/ingests): the nearest of its servers.
  twitch: { server: "rtmps://ingest.global-contribute.live-video.net/app", maxVideoKbps: 6_000 },
};

interface Kept {
  on?: boolean;
  key?: string;
  /** `custom` alone: the server's address, which may have the key in it. */
  url?: string;
}

export interface StreamPlaceView {
  place: StreamPlaceId;
  on: boolean;
  /** It can be streamed to: it has a key, or (`custom`) an address. */
  ready: boolean;
  /** `custom`'s server by its name alone, as its address may have a key in it. */
  host?: string;
}

export interface StreamPlaceSetting {
  place: StreamPlaceId;
  on?: boolean;
  key?: string;
  url?: string;
}

/** What `stream.start`'s directive carries for the places that are on. */
export interface StreamTargets {
  places: Array<{ id: StreamPlaceId; url: string }>;
  maxVideoKbps?: number;
}

export class StreamPlaces {
  private kept: Partial<Record<StreamPlaceId, Kept>>;
  /**
   * `file`: where they are kept; null keeps them for this run alone (tests).
   * `urlFile`: the operator's own address from before the board had places
   * (`~/.nbe/stream-url`), which is `custom` until one is set here.
   */
  constructor(
    private readonly file: string | null,
    private readonly urlFile: string | null = null,
    private readonly warn: (m: string) => void = () => {},
  ) {
    this.kept = this.read();
  }

  view(): StreamPlaceView[] {
    return STREAM_PLACES.map((place) => {
      const url = this.address(place);
      const host = place === "custom" && url !== null ? streamHost(url) : null;
      return { place, on: this.isOn(place), ready: url !== null, ...(host !== null && { host }) };
    });
  }

  /** Where a stream started now goes; null with no place on. */
  targets(): StreamTargets | null {
    const on = STREAM_PLACES.filter((p) => this.isOn(p));
    const places = on.map((id) => ({ id, url: this.address(id)! }));
    if (places.length === 0) return null;
    // One encoder makes the stream for all of them, at what the least takes.
    const most = on.flatMap((id) => (id === "custom" ? [] : [PLATFORMS[id].maxVideoKbps]));
    return { places, ...(most.length > 0 && { maxVideoKbps: Math.min(...most) }) };
  }

  /**
   * Kept before it returns. A refusal says what is wrong, never what was
   * given. `keepOne`: a stream runs to these places, so one has to be left.
   */
  set({ place, on, key, url }: StreamPlaceSetting, { keepOne = false } = {}): void {
    const next: Kept = { ...this.kept[place] };
    if (url !== undefined) {
      if (place !== "custom") throw new CpError("E_BAD_PAYLOAD", `${place} has a server of its own; only custom takes an address`);
      const given = url.trim();
      // With a key of its own to come, or with it in the address.
      if (given !== "" && streamHost(`${given}/key`) === null) {
        throw new CpError("E_BAD_PAYLOAD", "that is not a streaming address: it begins with rtmp:// or rtmps://, then a server and a path");
      }
      // A key is one server's: another is never sent the last one's.
      if (given !== next.url) next.key = "";
      next.url = given;
    }
    if (key !== undefined) {
      const given = key.trim();
      if (/\s/.test(given) || (place !== "custom" && given.includes("/"))) {
        throw new CpError("E_BAD_PAYLOAD", "that is not a stream key: paste the key alone, with no spaces and no address");
      }
      next.key = given;
    }
    if (place === "custom" && next.key && next.url === undefined) {
      throw new CpError("E_BAD_PAYLOAD", "it needs the address of its server too");
    }
    if (on !== undefined) next.on = on;
    const kept = { ...this.kept, [place]: next };
    const ready = this.address(place, kept) !== null;
    if (on === true && !ready) {
      throw new CpError("E_FORBIDDEN_STATE", place === "custom" ? "it has no address yet" : "it has no stream key yet", { reason: "noStreamKey" });
    }
    // One that lost its key or its address is not on.
    if (!ready) next.on = false;
    if (keepOne && !STREAM_PLACES.some((p) => this.isOn(p, kept))) {
      throw new CpError("E_FORBIDDEN_STATE", "the stream goes nowhere else: end the stream instead", { reason: "lastPlace" });
    }
    this.write(kept);
    this.kept = kept;
  }

  private isOn(place: StreamPlaceId, kept = this.kept): boolean {
    if (this.address(place, kept) === null) return false;
    // The address file was the target of every start, before there was a switch.
    return kept[place]?.on ?? (place === "custom" && kept.custom?.url === undefined);
  }

  /** The whole address, key and all; null when there is not enough for one. */
  private address(place: StreamPlaceId, kept = this.kept): string | null {
    const { key = "", url } = kept[place] ?? {};
    if (place !== "custom") return key === "" ? null : `${PLATFORMS[place].server}/${key}`;
    if (url === undefined) return this.fromFile();
    const whole = key === "" ? url : `${url.replace(/\/+$/, "")}/${key}`;
    return streamHost(whole) === null ? null : whole;
  }

  private lastWhy: string | null = null;
  /** Read each time: a new address needs no restart. Why not is said once. */
  private fromFile(): string | null {
    if (this.urlFile === null) return null;
    const r = readStreamUrlFile(this.urlFile);
    const why = r.url === null ? r.why : null;
    if (why !== null && why !== this.lastWhy) this.warn(`stream key file: ${why}; START STREAM does not use it`);
    this.lastWhy = why;
    return r.url;
  }

  private read(): Partial<Record<StreamPlaceId, Kept>> {
    if (this.file === null) return {};
    let text: string;
    try {
      // Others were let in since: shut again before it is used.
      if ((statSync(this.file).mode & 0o077) !== 0) chmodSync(this.file, 0o600);
      text = readFileSync(this.file, "utf8");
    } catch (e) {
      if ((e as NodeJS.ErrnoException).code !== "ENOENT") this.warn(`the stream's places could not be read (${(e as NodeJS.ErrnoException).code ?? "error"})`);
      return {};
    }
    try {
      const all = JSON.parse(text) as Record<string, unknown>;
      const one = (v: unknown): Kept => {
        const { on, key, url } = (typeof v === "object" && v !== null ? v : {}) as Record<string, unknown>;
        return {
          ...(typeof on === "boolean" && { on }),
          ...(typeof key === "string" && { key }),
          ...(typeof url === "string" && { url }),
        };
      };
      return Object.fromEntries(STREAM_PLACES.filter((p) => all[p] !== undefined).map((p) => [p, one(all[p])]));
    } catch {
      this.warn("the stream's places could not be read: the file is damaged. Set them again on the board");
      return {};
    }
  }

  /** Whole or not at all, and never open to others, not for a moment. */
  private write(kept: Partial<Record<StreamPlaceId, Kept>>): void {
    if (this.file === null) return;
    const next = `${this.file}.new`;
    try {
      mkdirSync(dirname(this.file), { recursive: true, mode: 0o700 });
      const fd = openSync(next, "w", 0o600);
      try {
        chmodSync(next, 0o600);
        writeSync(fd, JSON.stringify(kept));
        fsyncSync(fd);
      } finally {
        closeSync(fd);
      }
      renameSync(next, this.file);
    } catch (e) {
      throw new CpError("E_DISK", `the stream's places could not be kept (${(e as NodeJS.ErrnoException).code ?? "error"})`);
    }
  }
}
