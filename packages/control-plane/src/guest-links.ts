//! Guest links (SPEC §9.6.1, §10.7 item 1; build order B0, 2026-12-09).
//!
//! A guest publishes over WHIP to the media server with a bearer token. The
//! media server asks the control plane whether to admit each publish (its
//! `authMethod: http` hook, `mediaAuthDecision` below, served at
//! `POST /nbe/v0.3/media/auth`). The control plane alone holds the signing
//! secret and the ledger, so a link is:
//!
//! - **JWT-signed**: HS256 over `{ sub, path, iat, exp, jti, maxUses }` with a
//!   32-byte secret made when the control plane starts. It is never logged,
//!   never returned, never written to disk: links die with the run, and a
//!   restarted control plane issues new ones;
//! - **expiring**: `exp`, checked at admission. A guest already on air is not
//!   cut when the link expires (no `expireAt` goes back to the media server):
//!   the link governs admission, not the call;
//! - **limited-use**: each admitted publish spends one use (a guest's browser
//!   re-publishes after a network drop, so the default is 3);
//! - **revocable by `jti`**: `guest.revokeLink`; the next admission is refused
//!   at once;
//! - **bound to the first address that uses it** (v0.4.45 row 8): the media
//!   server lets a second publisher on a path replace the first, so a link
//!   that leaked could take a guest off the air and put someone else on it.
//!   Once a link has admitted a publish from an address, it admits only that
//!   address: the guest's own reconnects still replace a stale session, and
//!   anyone else is refused. A guest who moves networks gets a new link.
//!
//! An address that keeps being refused does not write an audit row each time
//! (row 8, `RefusalAudit`): past `REFUSALS_PER_WINDOW` refusals in
//! `REFUSAL_WINDOW_MS`, the rest of the window is not audited one by one.
//! Every request is still decided. And a path a link was issued
//! for (a guest's own camera) is never read over WebRTC: the engine pulls it
//! over RTSP, and nothing else should see a guest before the show puts them on.
//!
//! Only HS256 is accepted: a token whose header names another algorithm,
//! `none` included, is refused before any signature check.
//!
//! **Posture** (v0.4.46 row 19; the operator's word of 2026-12-21: "trusted
//! direct-first with relay fallback, everyone else relay-only so this Mac's
//! address stays hidden"): each link is `relay` (the default) or `direct`,
//! signed into its claims. The guest portal (`guest-portal.ts`) reads it:
//! a relay link's answers carry no address of this Mac's but a relay's.
//!
//! **The return** (row 19): the link that admitted a guest's publish also
//! lets that guest hear the show without themselves (`<guestId>-return`, a
//! WebRTC read), from the address it was first used from, spending no use;
//! before the guest has published, the read is refused.

import { createHmac, randomBytes, randomUUID, timingSafeEqual, createHash } from "node:crypto";

export const LINK_TTL_DEFAULT_SEC = 3600;
export const LINK_TTL_MAX_SEC = 86_400;
export const LINK_USES_DEFAULT = 3;
export const LINK_USES_MAX = 20;

/** How a guest's media reaches this Mac (row 19): `relay` hides its address. */
export type LinkPosture = "direct" | "relay";
export const LINK_POSTURE_DEFAULT: LinkPosture = "relay";

/** The media server path a guest hears the show on: the program without them. */
export const returnPath = (guestId: string): string => `${guestId}-return`;

export interface LinkClaims {
  /** The guest id. */
  sub: string;
  /** The media server path the link admits a publish to (the guest id). */
  path: string;
  iat: number;
  exp: number;
  jti: string;
  maxUses: number;
  /** Row 19; a link from before row 19 reads as `relay`. */
  posture?: LinkPosture;
}

interface LedgerEntry {
  guestId: string;
  exp: number;
  maxUses: number;
  used: number;
  revoked: boolean;
  /** The address the link first admitted a publish from (row 8). */
  boundIp: string | null;
}

export interface IssuedLink {
  jti: string;
  /** The bearer token for the guest's WHIP client. Returned once, to the issuer. */
  token: string;
  /** RFC 3339. */
  expiresAt: string;
  maxUses: number;
  posture: LinkPosture;
}

const b64url = (b: Buffer): string => b.toString("base64url");
const json64 = (o: unknown): string => b64url(Buffer.from(JSON.stringify(o), "utf8"));

/** A stable non-reversible id for a link in the audit log (SPEC §10.7.1): never the token. */
export function linkTokenId(jti: string): string {
  return `link:${createHash("sha256").update(jti).digest("hex").slice(0, 16)}`;
}

export type VerifyResult = { ok: true; claims: LinkClaims } | { ok: false; reason: string };

export class GuestLinks {
  private readonly ledger = new Map<string, LedgerEntry>();
  private readonly guestPaths = new Set<string>();
  /** The media server's name for each call let in, and the link it came in with (v0.4.46 row 81). */
  private readonly calls = new Map<string, string>();

  constructor(
    private readonly secret: Buffer = randomBytes(32),
    private readonly nowSec: () => number = () => Math.floor(Date.now() / 1000),
  ) {}

  issue(guestId: string, opts: { ttlSec?: number; maxUses?: number; posture?: LinkPosture } = {}): IssuedLink {
    const ttl = opts.ttlSec ?? LINK_TTL_DEFAULT_SEC;
    const maxUses = opts.maxUses ?? LINK_USES_DEFAULT;
    const posture = opts.posture ?? LINK_POSTURE_DEFAULT;
    const iat = this.nowSec();
    const claims: LinkClaims = { sub: guestId, path: guestId, iat, exp: iat + ttl, jti: randomUUID(), maxUses, posture };
    const head = json64({ alg: "HS256", typ: "JWT" });
    const body = json64(claims);
    const sig = b64url(createHmac("sha256", this.secret).update(`${head}.${body}`).digest());
    this.ledger.set(claims.jti, { guestId, exp: claims.exp, maxUses, used: 0, revoked: false, boundIp: null });
    this.guestPaths.add(claims.path);
    return { jti: claims.jti, token: `${head}.${body}.${sig}`, expiresAt: new Date(claims.exp * 1000).toISOString(), maxUses, posture };
  }

  /** A path a link was issued for in this run: a guest's own camera. */
  isGuestPath(path: string): boolean {
    return this.guestPaths.has(path);
  }

  /** Whose link it was; null when no such link was issued by this control plane. */
  revoke(jti: string): string | null {
    const e = this.ledger.get(jti);
    if (!e) return null;
    e.revoked = true;
    this.forgetCalls(jti);
    return e.guestId;
  }

  /**
   * Whether the media server's call `id` came in with a link of this guest's
   * that has not been withdrawn (v0.4.46 row 81). A link that has run out
   * since still holds the call it let in, as its expiry does (§9.6.1).
   */
  letIn(id: string, guestId: string): boolean {
    const jti = this.calls.get(id);
    const e = jti === undefined ? undefined : this.ledger.get(jti);
    return e !== undefined && !e.revoked && e.guestId === guestId;
  }

  /**
   * Whether the page holding `token` may be told where its guest stands
   * (v0.4.46 row 93): "in" while a call came in with that link, "over" once it
   * has been withdrawn, "no" for anything else. Only from where the call came
   * from, as everything else a used link is good for.
   */
  holds(token: string, guestId: string, ip: string): "in" | "over" | "no" {
    const v = this.verify(token);
    const e = v.ok ? this.ledger.get(v.claims.jti) : undefined;
    if (!v.ok || e === undefined || e.guestId !== guestId || e.boundIp !== ip) return "no";
    if (e.revoked) return "over";
    return [...this.calls.values()].includes(v.claims.jti) ? "in" : "no";
  }

  private forgetCalls(jti: string): void {
    for (const [id, by] of this.calls) if (by === jti) this.calls.delete(id);
  }

  /** Every link issued for the guest admits nothing more (v0.4.46 row 79): how many still did. */
  revokeAllOf(guestId: string): number {
    let live = 0;
    for (const [jti, e] of this.ledger) {
      if (e.guestId !== guestId || e.revoked) continue;
      e.revoked = true;
      this.forgetCalls(jti);
      if (e.exp > this.nowSec() && e.used < e.maxUses) live += 1;
    }
    return live;
  }

  /** The signature, algorithm and claims' shape; nothing about the ledger. */
  verify(token: string): VerifyResult {
    const parts = token.split(".");
    if (parts.length !== 3) return { ok: false, reason: "not a JWT" };
    const [head, body, sig] = parts as [string, string, string];
    let header: unknown;
    let claims: unknown;
    try {
      header = JSON.parse(Buffer.from(head, "base64url").toString("utf8"));
      claims = JSON.parse(Buffer.from(body, "base64url").toString("utf8"));
    } catch {
      return { ok: false, reason: "not a JWT" };
    }
    if ((header as { alg?: unknown } | null)?.alg !== "HS256") return { ok: false, reason: "algorithm is not HS256" };
    const want = createHmac("sha256", this.secret).update(`${head}.${body}`).digest();
    const got = Buffer.from(sig, "base64url");
    if (got.length !== want.length || !timingSafeEqual(got, want)) return { ok: false, reason: "bad signature" };
    const c = claims as Partial<LinkClaims> | null;
    if (
      !c ||
      typeof c.sub !== "string" ||
      typeof c.path !== "string" ||
      typeof c.jti !== "string" ||
      typeof c.exp !== "number" ||
      typeof c.iat !== "number" ||
      typeof c.maxUses !== "number"
    ) {
      return { ok: false, reason: "claims incomplete" };
    }
    return { ok: true, claims: c as LinkClaims };
  }

  /**
   * What the guest portal may tell the page holding `token` for `guestId`
   * (row 19), spending nothing: the link is good for one more publish from
   * `ip` (verified, issued here, not revoked, not expired, for this guest,
   * not in use from another address, uses left), and its posture.
   */
  inspect(token: string, guestId: string, ip?: string): { ok: true; posture: LinkPosture; expSec: number } | { ok: false; reason: string } {
    const v = this.verify(token);
    if (!v.ok) return v;
    const e = this.ledger.get(v.claims.jti);
    if (!e) return { ok: false, reason: "not issued by this control plane" };
    if (e.revoked) return { ok: false, reason: "revoked" };
    if (this.nowSec() >= v.claims.exp) return { ok: false, reason: "expired" };
    if (v.claims.path !== guestId) return { ok: false, reason: `the link is for ${v.claims.path}, not ${guestId}` };
    if (ip !== undefined && e.boundIp !== null && e.boundIp !== ip) return { ok: false, reason: "the link is in use from another address" };
    if (e.used >= e.maxUses) return { ok: false, reason: "no uses left" };
    return { ok: true, posture: v.claims.posture ?? LINK_POSTURE_DEFAULT, expSec: v.claims.exp };
  }

  /** A verified link's posture; `relay` for any token that does not verify. */
  postureOf(token: string): LinkPosture {
    const v = this.verify(token);
    return v.ok ? (v.claims.posture ?? LINK_POSTURE_DEFAULT) : LINK_POSTURE_DEFAULT;
  }

  /**
   * Admit the guest's read of their return (`<guestId>-return`, row 19):
   * verified, issued here, not revoked, not expired, its guest's return,
   * and from the address the link's publish was admitted from. Spends no
   * use; refused before the guest has published.
   */
  admitReturn(token: string, path: string, ip?: string, call?: string): { ok: true; jti: string; guestId: string } | { ok: false; reason: string; jti?: string } {
    const v = this.verify(token);
    if (!v.ok) return v;
    const { jti, path: linkPath, exp } = v.claims;
    const e = this.ledger.get(jti);
    if (!e) return { ok: false, reason: "not issued by this control plane", jti };
    if (e.revoked) return { ok: false, reason: "revoked", jti };
    if (this.nowSec() >= exp) return { ok: false, reason: "expired", jti };
    if (returnPath(linkPath) !== path) return { ok: false, reason: `the link hears ${returnPath(linkPath)}, not ${path}`, jti };
    if (e.boundIp === null) return { ok: false, reason: "the guest has not published yet", jti };
    if (ip === undefined || e.boundIp !== ip) return { ok: false, reason: "the return is heard only from the address the guest publishes from", jti };
    if (call !== undefined) this.calls.set(call, jti);
    return { ok: true, jti, guestId: e.guestId };
  }

  /**
   * Admit one publish to `path` with `token` from `ip`: verified, issued
   * here, not revoked, not expired, naming this path, from the address it
   * first admitted (if it has), and uses left. Spends a use, and binds the
   * link to `ip` on its first, only when admitted.
   */
  admit(token: string, path: string, ip?: string, call?: string): { ok: true; jti: string; guestId: string } | { ok: false; reason: string; jti?: string } {
    const v = this.verify(token);
    if (!v.ok) return v;
    const { jti, path: linkPath, exp } = v.claims;
    const e = this.ledger.get(jti);
    if (!e) return { ok: false, reason: "not issued by this control plane", jti };
    if (e.revoked) return { ok: false, reason: "revoked", jti };
    if (this.nowSec() >= exp) return { ok: false, reason: "expired", jti };
    if (linkPath !== path) return { ok: false, reason: `the link is for ${linkPath}, not ${path}`, jti };
    if (ip !== undefined && e.boundIp !== null && e.boundIp !== ip) {
      return { ok: false, reason: "the link is in use from another address", jti };
    }
    if (e.used >= e.maxUses) return { ok: false, reason: "no uses left", jti };
    e.used += 1;
    if (ip !== undefined && e.boundIp === null) e.boundIp = ip;
    if (call !== undefined) this.calls.set(call, jti);
    return { ok: true, jti, guestId: e.guestId };
  }
}

/** The media server's auth request (MediaMTX `authMethod: http`). */
export interface MediaAuthRequest {
  user?: string;
  password?: string;
  token?: string;
  ip?: string;
  action?: string;
  path?: string;
  protocol?: string;
  /** The media server's name for the call that asks, the one its API lists (v0.4.46 row 81). */
  id?: string | null;
}

export type MediaAuthDecision = { allow: true; why: string; jti?: string } | { allow: false; why: string; jti?: string };

export const LOOPBACK: ReadonlySet<string> = new Set(["127.0.0.1", "::1", "::ffff:127.0.0.1"]);

/**
 * The admission policy (B0):
 * - a publish over WebRTC (a guest's WHIP) needs a guest link for its path;
 * - RTSP and RTMP from this machine (the engine's guest pull and return, the
 *   program's publish) are admitted: every listener is loopback;
 * - a read over WebRTC from this machine (the board's program picture) is
 *   admitted; a remote read is B3's, behind its own token, or a guest's
 *   of their return with their link (row 19);
 * - everything else is refused.
 */
export function mediaAuthDecision(links: GuestLinks, req: MediaAuthRequest): MediaAuthDecision {
  const action = req.action ?? "";
  const protocol = req.protocol ?? "";
  const local = LOOPBACK.has(req.ip ?? "");
  if (action === "publish" && protocol === "webrtc") {
    // MediaMTX passes a Bearer JWT as `token`; "Bearer user:pass" arrives as
    // user and password, and a bare JWT never has a colon. A guest in a web
    // browser, on the media server's own publish page, has no Bearer header:
    // the page asks for a user name and a password, and the link is the
    // password (any user name; MediaMTX's documented route for a browser).
    // It is the same link, verified the same way.
    const token = req.token || req.password || "";
    if (token === "") return { allow: false, why: "a guest publish needs a guest link (Authorization: Bearer)" };
    const a = links.admit(token, req.path ?? "", req.ip, req.id ?? undefined);
    return a.ok ? { allow: true, why: `guest link for ${a.guestId}`, jti: a.jti } : { allow: false, why: `guest link refused: ${a.reason}`, ...(a.jti ? { jti: a.jti } : {}) };
  }
  // Row 19: a guest hears their return with their link, from the address
  // they publish from (the guest portal's WHEP read). A read that carries a
  // link is decided by the link alone, from any address: no read of this
  // machine's own carries one (the board's and the WHEP proxy's carry none),
  // so a failed link from loopback is a stranger behind a proxy, never the
  // board, and must not fall through to the loopback read below.
  const readToken = req.token || req.password || "";
  if (action === "read" && protocol === "webrtc" && readToken !== "") {
    const a = links.admitReturn(readToken, req.path ?? "", req.ip, req.id ?? undefined);
    if (a.ok) return { allow: true, why: `guest link for ${a.guestId}'s return`, jti: a.jti };
    return { allow: false, why: `guest return refused: ${a.reason}`, ...(a.jti ? { jti: a.jti } : {}) };
  }
  if (local && (protocol === "rtsp" || protocol === "rtmp") && (action === "publish" || action === "read")) {
    return { allow: true, why: `${protocol} ${action} from this machine` };
  }
  if (local && protocol === "webrtc" && action === "read") {
    if (links.isGuestPath(req.path ?? "")) return { allow: false, why: `a guest's own camera (${req.path}) is not read over WebRTC` };
    return { allow: true, why: "webrtc read from this machine" };
  }
  return { allow: false, why: `${protocol || "?"} ${action || "?"} from ${req.ip ?? "?"} is not admitted` };
}

/** Refusals audited one by one from one address per window (row 8). */
export const REFUSALS_PER_WINDOW = 30;
export const REFUSAL_WINDOW_MS = 60_000;

/**
 * Keeps an address that keeps being refused from writing an audit row each
 * time (row 8). Every request is still decided, the same way: only the
 * audit is bounded. (Refusing an address's requests unread would let anyone
 * behind a local tunnel, where every address is this machine's, have the
 * engine's own pulls refused.) A guest's browser is refused once or twice
 * per join (its first request carries no link), far under the bound.
 */
export class RefusalAudit {
  private readonly windows = new Map<string, { start: number; refused: number }>();

  constructor(
    private readonly now: () => number = () => Date.now(),
    private readonly limit = REFUSALS_PER_WINDOW,
    private readonly windowMs = REFUSAL_WINDOW_MS,
  ) {}

  /**
   * A refusal from `ip`: "audit" it, or it is the first past the bound
   * ("audit-last": audit it, saying the rest of the window is not), or
   * "skip" it.
   */
  refused(ip: string): "audit" | "audit-last" | "skip" {
    const t = this.now();
    let w = this.windows.get(ip);
    if (!w || t - w.start >= this.windowMs) {
      if (this.windows.size >= 1024) for (const [k, v] of this.windows) if (t - v.start >= this.windowMs) this.windows.delete(k);
      w = { start: t, refused: 0 };
      this.windows.set(ip, w);
    }
    w.refused += 1;
    if (w.refused < this.limit) return "audit";
    return w.refused === this.limit ? "audit-last" : "skip";
  }
}
