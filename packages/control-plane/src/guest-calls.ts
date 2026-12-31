//! A guest's call, ended where it is held (SPEC v0.4.46 row 81).
//!
//! A guest sends to the media server, and the engine reads them from there.
//! `guest.disconnect` ended the engine's reading and the guest's invites, and
//! left the call itself: the guest's page still said they were connected,
//! their camera still arrived on this Mac, and whoever was next waited for
//! under the same name found the last caller in the show.
//!
//! One rule, asked at both ends of a guest: **a call stays only while the
//! invite it came in with does.** The media server names each call when it
//! asks whether to let it in (`GuestLinks.admit`), and lists its calls by the
//! same name; those of the guest whose invite is no longer good, or that this
//! control plane never let in, are ended. After `guest.disconnect` that is
//! every call of theirs. At `guest.connect` it is whatever was left behind,
//! never a guest who came in early with the new invite, nor one the media
//! server is still asking about: it lists a call before it asks.
//!
//! The media server's API can also change its settings, so it is asked by
//! nobody but this process: it listens on this machine alone, its admission
//! hook is this control plane's, and the hook lets in only the secret made
//! here at each start, which is written nowhere.

import { randomBytes, timingSafeEqual } from "node:crypto";

import { LOOPBACK, returnPath, type GuestLinks, type MediaAuthRequest } from "./guest-links.js";

/** How long one question to the media server may take. */
export const MEDIA_API_TIMEOUT_MS = 1000;
/** A call told to end is gone from the list within this many looks, 50 ms apart. */
const LOOKS = 20;
/** One nobody has asked about yet is left to its question for this many looks. */
const ASKING = 10;
const RETRY_MAX_MS = 30_000;

export interface GuestCallsOptions {
  /** The media server's API, e.g. `http://127.0.0.1:9997`; null where it has none. */
  api: string | null;
  links: GuestLinks;
  /** Told of calls that were ended. */
  ended?: (guestId: string, calls: number) => void;
  warn?: (message: string) => void;
  /** Test seam; the global fetch by default. */
  fetch?: typeof fetch;
}

/** `NBE_MEDIA_API`, when it is this machine's; the secret is sent nowhere else. */
export function mediaApi(env: Record<string, string | undefined>, warn: (m: string) => void = () => {}): string | null {
  const at = env.NBE_MEDIA_API?.trim();
  if (!at) return null;
  if (/^http:\/\/127\.0\.0\.1:\d{1,5}\/?$/.test(at)) return at.replace(/\/$/, "");
  warn("NBE_MEDIA_API is not an address of this machine (http://127.0.0.1:<port>): a guest's call is not ended at the media server");
  return null;
}

export class GuestCalls {
  private readonly secret = randomBytes(32).toString("base64url");
  private readonly again = new Map<string, ReturnType<typeof setTimeout>>();
  private readonly over = new AbortController();

  constructor(private readonly opts: GuestCallsOptions) {}

  /** Whether the media server's question is about this process asking its API. */
  admits(req: MediaAuthRequest): boolean {
    if (this.opts.api === null || req.action !== "api" || !LOOPBACK.has(req.ip ?? "")) return false;
    const got = Buffer.from(typeof req.token === "string" ? req.token : "");
    const want = Buffer.from(this.secret);
    return got.length === want.length && timingSafeEqual(got, want);
  }

  /**
   * Ends every call of the guest whose invite is no longer good: how many.
   * Throws when the media server cannot say that they have ended. One that
   * is not running holds no call.
   */
  async clear(guestId: string): Promise<number> {
    if (this.opts.api === null) return 0;
    const theirs = new Set([guestId, returnPath(guestId)]);
    const ended = new Set<string>();
    const unasked = new Map<string, number>();
    for (let look = 0; look < LOOKS; look++) {
      if (look > 0) await new Promise((r) => setTimeout(r, 50));
      const calls = await this.calls();
      const left = calls.filter((c) => theirs.has(c.path) && !this.opts.links.letIn(c.id, guestId));
      if (left.length === 0) {
        if (ended.size > 0) this.opts.ended?.(guestId, ended.size);
        return ended.size;
      }
      for (const c of left) {
        if (ended.has(c.id)) continue;
        if (!this.opts.links.knows(c.id)) {
          const looks = (unasked.get(c.id) ?? 0) + 1;
          unasked.set(c.id, looks);
          if (looks <= ASKING) continue;
        }
        // 404: it ended by itself since it was listed.
        const r = await this.ask(`/v3/webrtc/sessions/kick/${encodeURIComponent(c.id)}`, "POST");
        if (r !== null && r.status !== 200 && r.status !== 404) throw new Error(`the media server answered ${r.status}`);
        ended.add(c.id);
      }
    }
    throw new Error("the media server still holds a call it was told to end");
  }

  /** `clear`, without waiting for it, tried again until the media server has ended them. */
  end(guestId: string, tries = 0): void {
    clearTimeout(this.again.get(guestId));
    this.again.delete(guestId);
    this.clear(guestId).catch((e: unknown) => {
      if (this.over.signal.aborted) return;
      if (tries === 0) this.opts.warn?.(`the call of ${guestId} is not ended yet, and is tried again: ${reason(e)}`);
      const t = setTimeout(() => this.end(guestId, tries + 1), Math.min(1000 * 2 ** tries, RETRY_MAX_MS));
      t.unref();
      this.again.set(guestId, t);
    });
  }

  /** Nothing is asked from here on, and what was is not waited for. */
  close(): void {
    this.over.abort();
    for (const t of this.again.values()) clearTimeout(t);
    this.again.clear();
  }

  private async calls(): Promise<Array<{ id: string; path: string }>> {
    const out: Array<{ id: string; path: string }> = [];
    for (let page = 0, pages = 1; page < pages; page++) {
      const r = await this.ask(`/v3/webrtc/sessions/list?itemsPerPage=1000&page=${page}`, "GET");
      if (r === null) return [];
      if (r.status !== 200) throw new Error(`the media server answered ${r.status}`);
      const body = (await r.json()) as { pageCount?: unknown; items?: unknown };
      if (!Array.isArray(body.items)) throw new Error("the media server's list of calls could not be read");
      for (const i of body.items as Array<{ id?: unknown; path?: unknown }>) {
        if (typeof i?.id === "string" && typeof i.path === "string") out.push({ id: i.id, path: i.path });
      }
      pages = typeof body.pageCount === "number" ? body.pageCount : 1;
    }
    return out;
  }

  /** Null when nothing listens there: a media server that is not running. */
  private async ask(path: string, method: "GET" | "POST"): Promise<Response | null> {
    if (this.over.signal.aborted) throw new Error("this control plane is closed");
    try {
      return await (this.opts.fetch ?? fetch)(`${this.opts.api}${path}`, {
        method,
        headers: { authorization: `Bearer ${this.secret}` },
        redirect: "error",
        signal: AbortSignal.any([this.over.signal, AbortSignal.timeout(MEDIA_API_TIMEOUT_MS)]),
      });
    } catch (e) {
      const cause = (e as { cause?: { code?: unknown } } | null)?.cause;
      if (cause?.code === "ECONNREFUSED") return null;
      throw new Error((e as Error | null)?.name === "TimeoutError" ? "the media server does not answer" : reason(e));
    }
  }
}

const reason = (e: unknown): string => (e instanceof Error ? e.message : String(e));
