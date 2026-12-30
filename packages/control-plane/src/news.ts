//! The news feeds of the ticker (SPEC v0.4.46 row 71, §16.7a): which ones the
//! operator follows, and what they last said.
//!
//! An address is the operator's own word: a show never makes this Mac fetch
//! anything (its own feed is offered on the board, no more). A feed is asked
//! again every few minutes, and only for what has changed. One that cannot be
//! reached keeps the headlines it had: the ticker does not go empty because a
//! server is down, and the board says since when it has been.

import { chmodSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";

import { feedAddress, isNear, IntoThisNetwork, reach as fetchFeed, TooLong, type Reach } from "./feed-reach.js";
import { decoded, NoFeed, readFeed, type FeedRead, type Headline } from "./feed-reader.js";
import { CpError } from "./protocol.js";

export const FEEDS_MOST = 6;
export type FeedState = "reading" | "open" | "away";

/** As the board has it. */
export interface FeedView {
  id: string;
  url: string;
  /** What it calls itself; until it has been read, its address by its host. */
  name: string;
  on: boolean;
  state: FeedState;
  /** Why it is `away`, in the operator's words. */
  why?: string;
  /** When it was last read, ms since 1970. */
  readAt?: number;
  headlines: number;
}

export interface NewsTimes {
  /** Between two looks, unless the feed says it changes less often. */
  everyMs: number;
  mostMs: number;
  /** One that cannot be reached: at first, then twice as long, to `everyMs`. */
  againMs: number;
  /** An answer that takes longer is none. */
  patienceMs: number;
}
const TIMES: NewsTimes = { everyMs: 120_000, mostMs: 900_000, againMs: 5_000, patienceMs: 15_000 };
const TURNS_MOST = 5;

/** Why a feed is not read. `waitMs`: the server's own wish. */
class Away extends Error {
  constructor(readonly why: string, readonly waitMs?: number) {
    super(why);
  }
}

interface Kept {
  url: string;
  on: boolean;
  name?: string;
}

interface Feed extends Kept {
  id: string;
  state: FeedState;
  why?: string;
  readAt?: number;
  lines: Headline[];
  /** What the server gave to ask with next time. */
  etag?: string | undefined;
  modified?: string | undefined;
  failed: number;
  /** When it was last asked, ms since 1970. */
  askedAt?: number;
  timer: NodeJS.Timeout | null;
  asking: AbortController | null;
}

const nameOf = (f: Kept): string => f.name ?? new URL(f.url).host;

export class News {
  private feeds: Feed[] = [];
  private changed: () => void = () => {};
  private closed = false;

  /** `file`: where the addresses are kept; null keeps them for this run alone. */
  constructor(
    private readonly file: string | null,
    private readonly reach: Reach = fetchFeed,
    private readonly times: NewsTimes = TIMES,
    private readonly warn: (m: string) => void = () => {},
  ) {
    this.feeds = this.read().map((k) => this.fresh(k));
  }

  /** Who is told; what is followed is read from now on. */
  to(changed: () => void): void {
    this.changed = changed;
    for (const f of this.feeds) if (f.on && f.timer === null && f.asking === null) void this.ask(f);
  }

  view(): FeedView[] {
    return this.feeds.map((f) => ({
      id: f.id, url: f.url, name: nameOf(f), on: f.on, state: f.state,
      ...(f.why !== undefined && { why: f.why }), ...(f.readAt !== undefined && { readAt: f.readAt }), headlines: f.lines.length,
    }));
  }

  /**
   * The headlines of every feed that is on, a story of each in turn. The same
   * words are there once, whoever has them. Null while one that is on has not
   * been read at all: what there was before it is not thrown away for that.
   */
  headlines(): Array<Headline & { feed: string; from: string }> | null {
    const on = this.feeds.filter((f) => f.on);
    if (on.some((f) => f.state === "reading" && f.readAt === undefined)) return null;
    const all: Array<Headline & { feed: string; from: string }> = [];
    const seen = new Set<string>();
    for (let i = 0; on.some((f) => i < f.lines.length); i++) {
      for (const f of on) {
        const h = f.lines[i];
        if (h === undefined || seen.has(h.text)) continue;
        seen.add(h.text);
        all.push({ id: `${f.id}:${h.id}`, text: h.text, feed: f.id, from: nameOf(f) });
      }
    }
    return all;
  }

  /** Adds a feed, or switches it on or off. Kept before it returns. */
  set(typed: string, on = true): string {
    const url = feedAddress(typed);
    if (url === null) throw new CpError("E_BAD_PAYLOAD", "that is not the address of a news feed: it begins with https://");
    const there = this.feeds.find((f) => f.url === url);
    if (there === undefined && this.feeds.length >= FEEDS_MOST) throw new CpError("E_BAD_PAYLOAD", `the ticker follows up to ${FEEDS_MOST} feeds: take one out first`);
    if (there?.on === on) return there.id;
    const next = there === undefined ? [...this.feeds, { url, on }] : this.feeds.map((f) => (f === there ? { ...f, on } : f));
    this.write(next);
    const feed = there ?? this.fresh({ url, on });
    if (there === undefined) this.feeds.push(feed);
    feed.on = on;
    if (on) void this.ask(feed);
    else this.rest(feed);
    this.tell();
    return feed.id;
  }

  remove(typed: string): void {
    const url = feedAddress(typed);
    const there = this.feeds.find((f) => f.url === url);
    if (there === undefined) throw new CpError("E_NOT_FOUND", "the ticker does not follow that feed");
    const next = this.feeds.filter((f) => f !== there);
    this.write(next);
    this.rest(there);
    this.feeds = next;
    this.tell();
  }

  /** Once whoever changed it is done. */
  private tell(): void {
    setImmediate(() => {
      if (!this.closed) this.changed();
    });
  }

  /** Each that is on is asked now, but for one that has just been. */
  refresh(): number {
    const on = this.feeds.filter((f) => f.on);
    for (const f of on) if (Date.now() - (f.askedAt ?? 0) >= this.times.againMs) void this.ask(f);
    return on.length;
  }

  close(): void {
    this.closed = true;
    for (const f of this.feeds) this.rest(f);
  }

  private fresh(k: Kept): Feed {
    // The address is its name for good: the same one again has the same id.
    let h = 2166136261;
    for (const c of k.url) h = Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0;
    return { ...k, id: `feed-${h.toString(36)}`, state: "reading", lines: [], failed: 0, timer: null, asking: null };
  }

  private rest(f: Feed): void {
    if (f.timer !== null) clearTimeout(f.timer);
    f.timer = null;
    f.asking?.abort();
    f.asking = null;
  }

  private async ask(f: Feed): Promise<void> {
    if (this.closed) return;
    this.rest(f);
    const asking = new AbortController();
    f.asking = asking;
    f.askedAt = Date.now();
    const before = JSON.stringify([f.name, f.state, f.why, f.lines]);
    let wait = this.times.everyMs;
    try {
      const read = await this.get(f, asking.signal);
      if (f.asking !== asking) return;
      if (read !== null) {
        f.lines = read.lines;
        if (read.name !== "" && read.name !== f.name) {
          f.name = read.name;
          try {
            this.write(this.feeds);
          } catch {
            // Its name is for the board alone, which has it already.
          }
        }
        wait = Math.min(Math.max(wait, (read.minutes ?? 0) * 60_000), this.times.mostMs);
      }
      f.state = "open";
      f.readAt = Date.now();
      f.failed = 0;
      delete f.why;
    } catch (e) {
      if (f.asking !== asking) return;
      f.state = "away";
      f.why = e instanceof Away ? e.why
        : e instanceof IntoThisNetwork ? "its address leads into this network"
        : e instanceof TooLong ? "it is too long for a ticker" : "it cannot be reached";
      wait = Math.min(Math.max(this.times.againMs * 2 ** f.failed, (e instanceof Away && e.waitMs) || 0), this.times.mostMs);
      if (!(e instanceof Away && e.waitMs !== undefined)) wait = Math.min(wait, this.times.everyMs);
      f.failed = Math.min(f.failed + 1, 10);
    }
    f.asking = null;
    f.timer = setTimeout(() => void this.ask(f), wait);
    f.timer.unref?.();
    const after = JSON.stringify([f.name, f.state, f.why, f.lines]);
    if (before !== after) this.changed();
  }

  /** What it says now; null when it is as it was. */
  private async get(f: Feed, given: AbortSignal): Promise<FeedRead | null> {
    const signal = AbortSignal.any([given, AbortSignal.timeout(this.times.patienceMs)]);
    // An address in this network is asked when the operator gave it, and only
    // that server: where it sends on to is another's.
    const own = isNear(f.url) ? new URL(f.url).origin : null;
    let url = f.url;
    for (let turn = 0; ; turn++) {
      const near = new URL(url).origin === own;
      const answer = await this.reach(url, {
        near,
        signal,
        headers: { ...(f.etag !== undefined && { "if-none-match": f.etag }), ...(f.modified !== undefined && { "if-modified-since": f.modified }) },
      });
      const { status, headers } = answer;
      if (status === 304 && f.readAt !== undefined) return null;
      const to = headers["location"];
      if (status >= 300 && status < 400 && to !== undefined) {
        const next = URL.canParse(to, url) ? feedAddress(new URL(to, url).href) : null;
        if (turn >= TURNS_MOST || next === null) throw new Away("its address leads nowhere");
        if (isNear(next) && new URL(next).origin !== own) throw new IntoThisNetwork();
        url = next;
        continue;
      }
      if (status < 200 || status > 299) {
        const after = Number(headers["retry-after"]);
        const waitMs = Number.isFinite(after) && after > 0 ? after * 1000 : undefined;
        if (status === 404 || status === 410) throw new Away("there is no feed at its address", waitMs);
        if (status === 401 || status === 403) throw new Away("it does not let this Mac read it", waitMs);
        throw new Away(`its server has a fault (${status})`, waitMs);
      }
      const read = readWhole(decoded(answer.body, headers["content-type"] ?? null));
      f.etag = headers["etag"];
      f.modified = headers["last-modified"];
      return read;
    }
  }

  private read(): Kept[] {
    if (this.file === null) return [];
    try {
      const all = JSON.parse(readFileSync(this.file, "utf8")) as { feeds?: unknown };
      const kept = Array.isArray(all.feeds) ? all.feeds : [];
      return kept.slice(0, FEEDS_MOST).flatMap((k: unknown) => {
        const { url, on, name } = (k ?? {}) as Record<string, unknown>;
        const is = typeof url === "string" ? feedAddress(url) : null;
        return is === null ? [] : [{ url: is, on: on !== false, ...(typeof name === "string" && { name: name.slice(0, 80) }) }];
      });
    } catch (e) {
      if ((e as NodeJS.ErrnoException).code !== "ENOENT") this.warn("the ticker's feeds could not be read. Add them again on the board");
      return [];
    }
  }

  private write(feeds: Kept[]): void {
    if (this.file === null) return;
    const next = `${this.file}.new`;
    try {
      mkdirSync(dirname(this.file), { recursive: true, mode: 0o700 });
      const kept = feeds.map(({ url, on, name }) => ({ url, on, ...(name !== undefined && { name }) }));
      writeFileSync(next, JSON.stringify({ feeds: kept }), { mode: 0o600 });
      // An address may have a key of the operator's own in it.
      chmodSync(next, 0o600);
      renameSync(next, this.file);
    } catch (e) {
      throw new CpError("E_DISK", `the ticker's feeds could not be kept (${(e as NodeJS.ErrnoException).code ?? "error"})`);
    }
  }
}

function readWhole(text: string): FeedRead {
  try {
    return readFeed(text);
  } catch (e) {
    if (e instanceof NoFeed) throw new Away("what is there is no news feed");
    throw e;
  }
}
