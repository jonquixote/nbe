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
//!   at once.
//!
//! Only HS256 is accepted: a token whose header names another algorithm,
//! `none` included, is refused before any signature check.

import { createHmac, randomBytes, randomUUID, timingSafeEqual, createHash } from "node:crypto";

export const LINK_TTL_DEFAULT_SEC = 3600;
export const LINK_TTL_MAX_SEC = 86_400;
export const LINK_USES_DEFAULT = 3;
export const LINK_USES_MAX = 20;

export interface LinkClaims {
  /** The guest id. */
  sub: string;
  /** The media server path the link admits a publish to (the guest id). */
  path: string;
  iat: number;
  exp: number;
  jti: string;
  maxUses: number;
}

interface LedgerEntry {
  guestId: string;
  exp: number;
  maxUses: number;
  used: number;
  revoked: boolean;
}

export interface IssuedLink {
  jti: string;
  /** The bearer token for the guest's WHIP client. Returned once, to the issuer. */
  token: string;
  /** RFC 3339. */
  expiresAt: string;
  maxUses: number;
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

  constructor(
    private readonly secret: Buffer = randomBytes(32),
    private readonly nowSec: () => number = () => Math.floor(Date.now() / 1000),
  ) {}

  issue(guestId: string, opts: { ttlSec?: number; maxUses?: number } = {}): IssuedLink {
    const ttl = opts.ttlSec ?? LINK_TTL_DEFAULT_SEC;
    const maxUses = opts.maxUses ?? LINK_USES_DEFAULT;
    const iat = this.nowSec();
    const claims: LinkClaims = { sub: guestId, path: guestId, iat, exp: iat + ttl, jti: randomUUID(), maxUses };
    const head = json64({ alg: "HS256", typ: "JWT" });
    const body = json64(claims);
    const sig = b64url(createHmac("sha256", this.secret).update(`${head}.${body}`).digest());
    this.ledger.set(claims.jti, { guestId, exp: claims.exp, maxUses, used: 0, revoked: false });
    return { jti: claims.jti, token: `${head}.${body}.${sig}`, expiresAt: new Date(claims.exp * 1000).toISOString(), maxUses };
  }

  /** False when no such link was issued by this control plane. */
  revoke(jti: string): boolean {
    const e = this.ledger.get(jti);
    if (!e) return false;
    e.revoked = true;
    return true;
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
   * Admit one publish to `path` with `token`: verified, issued here, not
   * revoked, not expired, uses left, and naming this path. Spends a use only
   * when admitted.
   */
  admit(token: string, path: string): { ok: true; jti: string; guestId: string } | { ok: false; reason: string; jti?: string } {
    const v = this.verify(token);
    if (!v.ok) return v;
    const { jti, path: linkPath, exp } = v.claims;
    const e = this.ledger.get(jti);
    if (!e) return { ok: false, reason: "not issued by this control plane", jti };
    if (e.revoked) return { ok: false, reason: "revoked", jti };
    if (this.nowSec() >= exp) return { ok: false, reason: "expired", jti };
    if (linkPath !== path) return { ok: false, reason: `the link is for ${linkPath}, not ${path}`, jti };
    if (e.used >= e.maxUses) return { ok: false, reason: "no uses left", jti };
    e.used += 1;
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
}

export type MediaAuthDecision = { allow: true; why: string; jti?: string } | { allow: false; why: string; jti?: string };

const LOOPBACK = new Set(["127.0.0.1", "::1", "::ffff:127.0.0.1"]);

/**
 * The admission policy (B0):
 * - a publish over WebRTC (a guest's WHIP) needs a guest link for its path;
 * - RTSP and RTMP from this machine (the engine's guest pull and return, the
 *   program's publish) are admitted: every listener is loopback;
 * - a read over WebRTC from this machine (the board's program picture) is
 *   admitted; a remote read is B3's, behind its own token;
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
    const a = links.admit(token, req.path ?? "");
    return a.ok ? { allow: true, why: `guest link for ${a.guestId}`, jti: a.jti } : { allow: false, why: `guest link refused: ${a.reason}`, ...(a.jti ? { jti: a.jti } : {}) };
  }
  if (local && (protocol === "rtsp" || protocol === "rtmp") && (action === "publish" || action === "read")) {
    return { allow: true, why: `${protocol} ${action} from this machine` };
  }
  if (local && protocol === "webrtc" && action === "read") return { allow: true, why: "webrtc read from this machine" };
  return { allow: false, why: `${protocol || "?"} ${action || "?"} from ${req.ip ?? "?"} is not admitted` };
}
