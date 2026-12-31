//! The guest portal (SPEC v0.4.46 row 19; the research report
//! docs/research/guest-portal-remote-access.md, steps 3 and 4).
//!
//! A guest opens one page, from one origin, with their link in the URL's
//! fragment (`/guest#g=<guestId>&t=<token>`: a fragment never reaches a
//! server, and the page strips it from history once read). The page and
//! everything it talks to are served here, on the control plane's guest
//! listener (`NBE_GUEST_LISTEN`), which serves these routes and nothing
//! else, so a tunnel or a port forward in front of it exposes no other
//! route of the control plane:
//!
//! - `GET /guest`, `/guest/portal.js`, `/guest/portal.css`: the page. No
//!   third-party asset; a content security policy that allows only this
//!   origin.
//! - `GET /nbe/v0.3/guest/<id>/config` (`Authorization: Bearer <link>`):
//!   whether the link is good, spending nothing (`GuestLinks.inspect`), its
//!   posture, and the ICE servers for it. A dead link answers 401 and the
//!   page says so and stops: it never retries a refusal.
//! - `GET /nbe/v0.3/guest/<id>/stand?was=<tag>` (the same header): whether
//!   the viewers see and hear them, and the operator's words to them
//!   (`guest-stand.ts`), once they are in. An invite withdrawn answers 410.
//! - `POST /nbe/v0.3/guest/<id>/whip`: the guest's WHIP offer, passed to the
//!   media server's `<id>/whip` with the link (its admission hook spends a
//!   use and binds the link to the guest's address) and the guest's address
//!   in `X-Forwarded-For` (the media server trusts this machine as a proxy,
//!   `webrtcTrustedProxies`, so its hook sees the guest's address, not this
//!   machine's).
//! - `POST /nbe/v0.3/guest/<id>/return`: the guest's WHEP offer for their
//!   return (`<id>-return`), passed the same way; the hook admits it from
//!   the address the guest publishes from, spending nothing.
//! - `PATCH`, `DELETE` on the session each answer names
//!   (`…/whip/<session>`, `…/return/<session>`): passed through.
//!
//! **Posture** (the operator's word of 2026-12-21): a `relay` link's answers
//! carry no ICE candidate of this Mac's but a relay's (and loopback, which
//! names no network), so a relay guest never learns this Mac's address; a
//! `direct` link's answers are passed whole, and its config adds STUN so the
//! two ends can meet directly. The media server's own `Link` header (its ICE
//! servers) is never passed on: the page's come from the config route.
//!
//! OPTIONS is answered here and never passed on: the media server's hook is
//! asked only by a POST, so only a POST can spend a use.

import type { IncomingMessage, ServerResponse } from "node:http";
import { createHash, createHmac } from "node:crypto";
import { readFileSync } from "node:fs";

import type { AuditLog } from "./audit.js";
import { REFUSAL_WINDOW_MS, RefusalAudit, returnPath, type GuestLinks, type LinkPosture } from "./guest-links.js";
import type { StandWatch } from "./guest-stand.js";

export const GUEST_PAGE = "/guest";
export const GUEST_API = "/nbe/v0.3/guest";

const API_RE = /^\/nbe\/v0\.3\/guest\/([A-Za-z0-9_-]{1,64})\/(config|stand|whip|return)(?:\/([A-Za-z0-9_-]{1,128}))?$/;

/** An SDP offer is at most this long. */
export const GUEST_BODY_MAX = 64 * 1024;

export interface GuestPortalConfig {
  /** The media server's WebRTC listener, e.g. `http://127.0.0.1:8889`. */
  mediaBase: string;
  /**
   * Whether the guest's address is the `X-Forwarded-For` a proxy in front of
   * the guest listener sets (a tunnel arriving from this machine). Off, the
   * address is the connection's, and any `X-Forwarded-For` is ignored.
   */
  trustForwardedFor: boolean;
  /** STUN for `direct` links, e.g. `stun:stun.example.org:3478`. */
  stunUris: string[];
  /** TURN for every link: coturn's shared secret and its URIs. */
  turn: { secret: string; uris: string[] } | null;
}

export interface GuestPortalDeps {
  links: GuestLinks;
  /** Where each guest stands (v0.4.46 row 93). */
  stands: StandWatch;
  config: GuestPortalConfig;
  audit: AuditLog;
  /** Test seam; the global fetch by default. */
  fetch?: typeof fetch;
  /** Test seam: seconds since the epoch. */
  nowSec?: () => number;
  /**
   * The portal's refusals, audited one by one up to a bound per address
   * per window (v0.4.45 row 8's rule), so a stranger cannot fill the log.
   */
  refusals?: RefusalAudit;
}

const PAGE_FILES: Record<string, { file: string; type: string }> = {
  [GUEST_PAGE]: { file: "index.html", type: "text/html; charset=utf-8" },
  [`${GUEST_PAGE}/`]: { file: "index.html", type: "text/html; charset=utf-8" },
  [`${GUEST_PAGE}/portal.js`]: { file: "portal.js", type: "text/javascript; charset=utf-8" },
  [`${GUEST_PAGE}/portal.css`]: { file: "portal.css", type: "text/css; charset=utf-8" },
};

const pageCache = new Map<string, Buffer>();
function pageFile(name: string): Buffer {
  let b = pageCache.get(name);
  if (b === undefined) {
    b = readFileSync(new URL(`./guest-portal/${name}`, import.meta.url));
    pageCache.set(name, b);
  }
  return b;
}

/** The page's security headers: this origin only, no referrer, camera and microphone for this origin. */
export const PAGE_HEADERS: Readonly<Record<string, string>> = {
  "content-security-policy":
    "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; media-src 'self' blob: mediastream:; img-src 'self' data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
  "referrer-policy": "no-referrer",
  "x-content-type-options": "nosniff",
  "permissions-policy": "camera=(self), microphone=(self)",
  "cache-control": "no-store",
};

/** The headers a proxy in front of the portal adds. */
const FORWARDED_HEADERS = ["x-forwarded-for", "forwarded", "x-real-ip", "cf-connecting-ip"] as const;

/** True when `pathname` is the portal's: its page or its API. */
export function isGuestPortalPath(pathname: string): boolean {
  return pathname in PAGE_FILES || API_RE.test(pathname);
}

const LOOPBACK_V4 = /^127\./;
function isLoopback(ip: string): boolean {
  return LOOPBACK_V4.test(ip) || ip === "::1" || ip === "localhost";
}

/** An address as the media server's hook will see it: `::ffff:a.b.c.d` is `a.b.c.d`. */
export function plainAddress(ip: string): string {
  return ip.startsWith("::ffff:") ? ip.slice(7) : ip;
}

/**
 * The guest's address: the connection's, or (only when `trust`) the last
 * `X-Forwarded-For` entry, the one the proxy in front of us appended. The
 * entries before it are whatever the guest's own request claimed, so a
 * guest cannot borrow another address (this machine's included) by
 * sending the header themselves.
 */
export function guestAddress(req: IncomingMessage, trust: boolean): string {
  const socket = plainAddress(req.socket.remoteAddress ?? "");
  if (!trust) return socket;
  const raw = req.headers["x-forwarded-for"];
  const joined = Array.isArray(raw) ? raw.join(",") : raw;
  const last = joined?.split(",").map((s) => s.trim()).filter((s) => s.length > 0).pop();
  return last !== undefined ? plainAddress(last) : socket;
}

/**
 * A relay link's answer (row 19): every ICE candidate dropped but a relay's
 * and loopback's, so no address of this machine's reaches the guest.
 */
export function relayOnlyAnswer(sdp: string): string {
  const eol = sdp.includes("\r\n") ? "\r\n" : "\n";
  return sdp
    .split(/\r?\n/)
    .filter((line) => {
      if (!line.startsWith("a=candidate:")) return true;
      const f = line.slice("a=candidate:".length).split(" ");
      const address = f[4] ?? "";
      const typ = f[f.indexOf("typ") + 1];
      return typ === "relay" || (typ === "host" && isLoopback(address));
    })
    .join(eol);
}

/** A link's ICE servers (row 19): TURN for every link when configured, STUN too for a direct one. */
export function iceServersFor(
  guestId: string,
  posture: LinkPosture,
  expSec: number,
  config: GuestPortalConfig,
  nowSec: number,
): Array<{ urls: string[]; username?: string; credential?: string }> {
  const out: Array<{ urls: string[]; username?: string; credential?: string }> = [];
  if (posture === "direct" && config.stunUris.length > 0) out.push({ urls: [...config.stunUris] });
  if (config.turn !== null && config.turn.uris.length > 0) {
    // coturn's REST convention (as `guest.getTurn`): good until the link's own end.
    const expiry = Math.max(nowSec + 60, Math.min(expSec, nowSec + 86_400));
    const username = `${expiry}:${guestId}`;
    const credential = createHmac("sha1", config.turn.secret).update(username).digest("base64");
    out.push({ urls: [...config.turn.uris], username, credential });
  }
  return out;
}

function reply(res: ServerResponse, status: number, text?: string, headers: Record<string, string> = {}): void {
  res.writeHead(status, text === undefined ? headers : { "content-type": "text/plain; charset=utf-8", ...headers });
  res.end(text);
}

function readBody(req: IncomingMessage): Promise<string | null> {
  return new Promise((resolve) => {
    const chunks: Buffer[] = [];
    let size = 0;
    let over = false;
    req.on("data", (c: Buffer) => {
      size += c.length;
      if (size > GUEST_BODY_MAX) over = true;
      else chunks.push(c);
    });
    req.on("end", () => resolve(over ? null : Buffer.concat(chunks).toString("utf8")));
    req.on("error", () => resolve(null));
  });
}

function bearerOf(req: IncomingMessage): string | undefined {
  const raw = req.headers["authorization"];
  return typeof raw === "string" && raw.startsWith("Bearer ") && raw.length > 7 ? raw.slice(7) : undefined;
}

function linkId(token: string): string {
  return `link:${createHash("sha256").update(token).digest("hex").slice(0, 16)}`;
}

/** Serve one portal request (`isGuestPortalPath` was true). */
export async function handleGuestPortal(req: IncomingMessage, res: ServerResponse, pathname: string, deps: GuestPortalDeps): Promise<void> {
  const page = PAGE_FILES[pathname];
  if (page !== undefined) {
    req.resume();
    if (req.method !== "GET" && req.method !== "HEAD") return reply(res, 405, undefined, { allow: "GET" });
    res.writeHead(200, { "content-type": page.type, ...PAGE_HEADERS });
    res.end(req.method === "HEAD" ? undefined : pageFile(page.file));
    return;
  }
  const route = API_RE.exec(pathname);
  if (route === null) {
    req.resume();
    return reply(res, 404);
  }
  const guestId = route[1]!;
  const kind = route[2] as "config" | "stand" | "whip" | "return";
  const session = route[3];
  // No link was ever issued for this guest: nothing to ask the media server.
  if (!deps.links.isGuestPath(guestId)) {
    req.resume();
    return reply(res, 404);
  }
  if (req.method === "OPTIONS") {
    req.resume();
    return reply(res, 204, undefined, { allow: kind === "config" || kind === "stand" ? "GET" : session === undefined ? "POST" : "PATCH, DELETE" });
  }
  const token = bearerOf(req);
  const ip = guestAddress(req, deps.config.trustForwardedFor);
  const now = (deps.nowSec ?? (() => Math.floor(Date.now() / 1000)))();
  const record = (outcome: "ok" | "rejected", reason: string, detail: Record<string, unknown> = {}): void => {
    const bound = outcome === "rejected" && deps.refusals !== undefined ? deps.refusals.refused(ip) : "audit";
    if (bound === "skip") return;
    if (bound === "audit-last") reason = `${reason}; further refusals from ${ip} in this ${REFUSAL_WINDOW_MS / 1000} s are not audited one by one`;
    deps.audit.tryRecord({
      kind: "auth",
      event: "guest.portal",
      outcome,
      role: null,
      tokenId: token === undefined ? null : linkId(token),
      remote: ip,
      reason,
      detail: { guestId, route: kind, method: req.method ?? null, ...detail },
    });
  };

  // A proxy's headers on a portal not told to trust one: a tunnel in front
  // of it, so every guest would arrive as this machine and a link could not
  // be bound to its guest. Fail closed until the operator says so
  // (`NBE_GUEST_TRUST_PROXY=1`); a browser never sends these itself.
  if (!deps.config.trustForwardedFor && FORWARDED_HEADERS.some((h) => req.headers[h] !== undefined)) {
    req.resume();
    record("rejected", "a proxy the portal is not told to trust (NBE_GUEST_TRUST_PROXY)");
    return reply(res, 403, "the guest portal is behind a proxy it does not trust; the operator sets NBE_GUEST_TRUST_PROXY=1");
  }

  if (kind === "config") {
    req.resume();
    if (req.method !== "GET") return reply(res, 405, undefined, { allow: "GET" });
    if (token === undefined) return reply(res, 401, "no link", { "www-authenticate": "Bearer" });
    const v = deps.links.inspect(token, guestId, ip);
    if (!v.ok) {
      record("rejected", `config refused: ${v.reason}`);
      return reply(res, 401, "this link has expired, been used up or been withdrawn", { "www-authenticate": "Bearer" });
    }
    const body = {
      guestId,
      posture: v.posture,
      iceServers: iceServersFor(guestId, v.posture, v.expSec, deps.config, now),
    };
    res.writeHead(200, { "content-type": "application/json", "cache-control": "no-store" });
    res.end(JSON.stringify(body));
    return;
  }

  if (kind === "stand") {
    req.resume();
    if (req.method !== "GET" || session !== undefined) return reply(res, 405, undefined, { allow: "GET" });
    const held = token === undefined ? "no" : deps.links.holds(token, guestId, ip);
    if (held === "over") return reply(res, 410, "the call is over");
    if (held === "no") {
      record("rejected", "where the guest stands is told to who is in the show by this link");
      return reply(res, 401, "no call came in with this link", { "www-authenticate": "Bearer" });
    }
    const was = new URL(req.url ?? "", "http://localhost").searchParams.get("was");
    const over = (): boolean => deps.links.holds(token!, guestId, ip) === "over";
    const stand = await deps.stands.ask(guestId, was, (then) => res.once("close", then), over);
    if (res.destroyed) return;
    // Dropped while it waited: the answer is that, not where nobody stands.
    if (over()) return reply(res, 410, "the call is over");
    res.writeHead(200, { "content-type": "application/json", "cache-control": "no-store" });
    res.end(JSON.stringify(stand));
    return;
  }

  const mediaPath = kind === "whip" ? guestId : returnPath(guestId);
  const verb = kind === "whip" ? "whip" : "whep";
  const base = deps.config.mediaBase.replace(/\/+$/, "");
  const doFetch = deps.fetch ?? fetch;
  const forward: Record<string, string> = { "x-forwarded-for": ip };
  if (token !== undefined) forward["authorization"] = `Bearer ${token}`;

  if (session === undefined) {
    if (req.method !== "POST") {
      req.resume();
      return reply(res, 405, undefined, { allow: "POST, OPTIONS" });
    }
    if (!String(req.headers["content-type"] ?? "").startsWith("application/sdp")) {
      req.resume();
      return reply(res, 415, "an offer is application/sdp");
    }
    const offer = await readBody(req);
    if (offer === null) return reply(res, 413, "the offer is too large");
    if (token === undefined) {
      record("rejected", "no link");
      return reply(res, 401, "no link", { "www-authenticate": "Bearer" });
    }
    let upstream: Response;
    try {
      upstream = await doFetch(`${base}/${mediaPath}/${verb}`, {
        method: "POST",
        headers: { "content-type": "application/sdp", ...forward },
        body: offer,
      });
    } catch {
      record("rejected", "the media server did not answer");
      return reply(res, 502, "the media server did not answer");
    }
    const answer = await upstream.text();
    // The media server's own refusal: the link (its hook said no). Passed
    // on as one: the page stops and says why, and never retries it.
    if (upstream.status === 401 || upstream.status === 403) {
      record("rejected", "the media server's hook refused the link");
      return reply(res, 401, "this link has expired, been used up or been withdrawn", { "www-authenticate": "Bearer" });
    }
    if (upstream.status === 404) return reply(res, 503, kind === "return" ? "the show is not sending your return yet" : "the show cannot take you yet");
    if (upstream.status !== 201) {
      record("rejected", `the media server refused: ${upstream.status}`);
      return reply(res, 502, `the media server refused the offer (${upstream.status})`);
    }
    const id = (upstream.headers.get("location") ?? "").split("/").filter((s) => s.length > 0).pop() ?? "";
    if (!/^[A-Za-z0-9_-]{1,128}$/.test(id)) return reply(res, 502, "the media server named no session");
    const posture = deps.links.postureOf(token);
    const headers: Record<string, string> = {
      "content-type": "application/sdp",
      location: `${GUEST_API}/${guestId}/${kind}/${id}`,
      "cache-control": "no-store",
    };
    for (const h of ["etag", "accept-patch"]) {
      const v = upstream.headers.get(h);
      if (v !== null) headers[h] = v;
    }
    record("ok", `${kind === "whip" ? "publish" : "return"} session opened`, { session: id, posture });
    res.writeHead(201, headers);
    res.end(posture === "relay" ? relayOnlyAnswer(answer) : answer);
    return;
  }

  if (req.method !== "PATCH" && req.method !== "DELETE") {
    req.resume();
    return reply(res, 405, undefined, { allow: "PATCH, DELETE, OPTIONS" });
  }
  const body = req.method === "PATCH" ? await readBody(req) : (req.resume(), "");
  if (body === null) return reply(res, 413, "the fragment is too large");
  const headers: Record<string, string> = { ...forward };
  const ct = req.headers["content-type"];
  if (typeof ct === "string") headers["content-type"] = ct;
  const ifMatch = req.headers["if-match"];
  if (typeof ifMatch === "string") headers["if-match"] = ifMatch;
  let upstream: Response;
  try {
    upstream = await doFetch(`${base}/${mediaPath}/${verb}/${session}`, {
      method: req.method,
      headers,
      ...(req.method === "PATCH" ? { body } : {}),
    });
  } catch {
    return reply(res, 502, "the media server did not answer");
  }
  const text = await upstream.text();
  const out: Record<string, string> = {};
  const uct = upstream.headers.get("content-type");
  if (uct !== null && text.length > 0) out["content-type"] = uct;
  res.writeHead(upstream.status, out);
  res.end(text);
}

/**
 * The portal's configuration from the environment: `NBE_GUEST_MEDIA` (the
 * media server's WebRTC listener; else `NBE_WHEP_MEDIA`, else
 * `http://127.0.0.1:8889`), `NBE_GUEST_TRUST_PROXY=1`, `NBE_STUN_URIS`,
 * `NBE_TURN_SECRET` with `NBE_TURN_URIS`.
 */
export function guestPortalConfig(env: Record<string, string | undefined>): GuestPortalConfig {
  const list = (v: string | undefined): string[] => (v ?? "").split(",").map((u) => u.trim()).filter(Boolean);
  const secret = env.NBE_TURN_SECRET ?? "";
  const turnUris = list(env.NBE_TURN_URIS);
  return {
    mediaBase: (env.NBE_GUEST_MEDIA ?? env.NBE_WHEP_MEDIA ?? "http://127.0.0.1:8889").replace(/\/+$/, ""),
    trustForwardedFor: env.NBE_GUEST_TRUST_PROXY === "1",
    stunUris: list(env.NBE_STUN_URIS),
    turn: secret.length > 0 && turnUris.length > 0 ? { secret, uris: turnUris } : null,
  };
}
