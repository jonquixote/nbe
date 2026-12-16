//! The program over WHEP, behind a controller token (SPEC §9.6.4, AC-20;
//! v0.4.42 row 5; build order B3a; the operator's ruling 9 of 2026-12-08:
//! "remote WHEP on the LAN behind a token").
//!
//! `POST /nbe/v0.3/whep/program` takes a WHEP client's SDP offer with
//! `Authorization: Bearer <controller-token>` (any role but the render node's:
//! watching is read-only), and hands it to the media server's own WHEP
//! endpoint for the program's path (MediaMTX, `<mediaBase>/<programPath>/whep`).
//! The media server's admission hook sees a WebRTC read from this machine and
//! admits it (§9.6.1's table); the client's token is never forwarded. The
//! answer comes back with its session's `Location` rewritten to
//! `/nbe/v0.3/whep/program/<session>`, where the session's PATCH (trickle ICE)
//! and DELETE are passed through under the same token check. The media itself
//! flows between the client and the media server's ICE listener.
//!
//! - No token, or one that is not a controller's: 401, nothing forwarded.
//! - The program not publishing (the media server has no such path): 503.
//! - `POST /nbe/v0.3/whep/preview` (v0.4.42 row 6; build order B3b): the same,
//!   on the Preview's path (`NBE_WHEP_PREVIEW_PATH`, where the engine's
//!   Preview publish lands, `NBE_PREVIEW_PUBLISH`). Its sessions live under
//!   `/nbe/v0.3/whep/preview/<session>`. No Preview path configured: 503.
//! - The media server down or refusing otherwise: 502.
//!
//! CORS is open (`*`): the credential is a bearer token, never a cookie, so a
//! page from another origin can do nothing a token holder could not.

import type { IncomingMessage, ServerResponse } from "node:http";
import { createHash, timingSafeEqual } from "node:crypto";

import type { AuditLog } from "./audit.js";
import type { Role } from "./protocol.js";

export const WHEP_PATH = "/nbe/v0.3/whep";

/** Where the WHEP feeds are: the media server's WebRTC listener and each feed's path on it. */
export interface WhepConfig {
  /** e.g. `http://127.0.0.1:8889` (the launcher's MediaMTX). */
  mediaBase: string;
  /** e.g. `live/first-show`: the path the engine's stream publishes to on that media server; `null`: none. */
  programPath: string | null;
  /** e.g. `nbe/preview`: the path the engine's Preview publish lands on (v0.4.42 row 6); absent: none. */
  previewPath?: string;
}

/** The feeds a WHEP client can ask for. */
export type WhepFeed = "program" | "preview";

const FEED_NAME: Record<WhepFeed, { title: string; env: string }> = {
  program: { title: "program", env: "NBE_WHEP_PROGRAM_PATH" },
  preview: { title: "Preview", env: "NBE_WHEP_PREVIEW_PATH" },
};

const ROUTE_RE = /^\/nbe\/v0\.3\/whep\/(program|preview)(?:\/(.*))?$/;

/** The roles that may watch: every controller. The render node's token is not a viewer's. */
export const WHEP_ROLES: ReadonlySet<Role> = new Set<Role>(["monitor", "operator", "producer", "admin"]);

/** An SDP offer or trickle fragment is at most this long. */
export const WHEP_BODY_MAX = 64 * 1024;

const SESSION_RE = /^[A-Za-z0-9_-]{1,128}$/;

export interface WhepDeps {
  tokens: Record<string, Role>;
  config: WhepConfig | null;
  audit: AuditLog;
  /** Test seam; the global fetch by default. */
  fetch?: typeof fetch;
}

function digest(s: string): Buffer {
  return createHash("sha256").update(s).digest();
}

/** The controller role a bearer token holds, or `null`. Every token is compared, in constant time. */
export function whepTokenRole(tokens: Record<string, Role>, bearer: string | undefined): Role | null {
  if (bearer === undefined || bearer.length === 0) return null;
  const d = digest(bearer);
  let role: Role | null = null;
  for (const [token, r] of Object.entries(tokens)) {
    if (timingSafeEqual(d, digest(token))) role = r;
  }
  return role !== null && WHEP_ROLES.has(role) ? role : null;
}

function tokenId(bearer: string): string {
  return createHash("sha256").update(bearer).digest("hex").slice(0, 16);
}

function cors(res: ServerResponse): void {
  res.setHeader("access-control-allow-origin", "*");
  res.setHeader("access-control-allow-methods", "POST, PATCH, DELETE, OPTIONS");
  res.setHeader("access-control-allow-headers", "authorization, content-type, if-match");
  res.setHeader("access-control-expose-headers", "location, etag, accept-patch, link");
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
      if (size > WHEP_BODY_MAX) over = true;
      else chunks.push(c);
    });
    req.on("end", () => resolve(over ? null : Buffer.concat(chunks).toString("utf8")));
    req.on("error", () => resolve(null));
  });
}

/** True when `pathname` is one of this module's routes: a feed, or a session under one. */
export function isWhepPath(pathname: string): boolean {
  return ROUTE_RE.test(pathname);
}

function feedPath(config: WhepConfig | null, feed: WhepFeed): string | null {
  if (config === null) return null;
  return (feed === "program" ? config.programPath : config.previewPath) ?? null;
}

/** Serve one WHEP request (`isWhepPath` was true). */
export async function handleWhep(req: IncomingMessage, res: ServerResponse, pathname: string, deps: WhepDeps): Promise<void> {
  cors(res);
  if (req.method === "OPTIONS") {
    reply(res, 204);
    return;
  }
  const raw = req.headers["authorization"];
  const bearer = typeof raw === "string" && raw.startsWith("Bearer ") ? raw.slice(7) : undefined;
  const role = whepTokenRole(deps.tokens, bearer);
  const remote = req.socket.remoteAddress ?? null;
  const record = (outcome: "ok" | "rejected", reason: string, detail: Record<string, unknown> = {}): void => {
    deps.audit.tryRecord({
      kind: "auth",
      event: "whep.session",
      outcome,
      role,
      tokenId: role === null || bearer === undefined ? null : tokenId(bearer),
      remote,
      reason,
      detail: { path: pathname, method: req.method ?? null, ...detail },
    });
  };
  if (role === null) {
    record("rejected", bearer === undefined ? "missing bearer token" : "not a controller token");
    req.resume();
    reply(res, 401, "unauthorized", { "www-authenticate": "Bearer" });
    return;
  }
  const doFetch = deps.fetch ?? fetch;
  const route = ROUTE_RE.exec(pathname);
  if (route === null) {
    req.resume();
    return reply(res, 404);
  }
  const feed = route[1] as WhepFeed;
  const name = FEED_NAME[feed];
  const path = feedPath(deps.config, feed);
  const base = deps.config?.mediaBase ?? "";

  if (route[2] === undefined) {
    if (req.method !== "POST") {
      req.resume();
      return reply(res, 405, undefined, { allow: "POST, OPTIONS" });
    }
    if (!String(req.headers["content-type"] ?? "").startsWith("application/sdp")) {
      req.resume();
      return reply(res, 415, "a WHEP offer is application/sdp");
    }
    const offer = await readBody(req);
    if (offer === null) return reply(res, 413, "the offer is too large");
    if (path === null) {
      record("rejected", `no ${name.title} feed configured`);
      return reply(res, 503, `no ${name.title} feed: this control plane was started without one (${name.env})`);
    }
    let upstream: Response;
    try {
      upstream = await doFetch(`${base}/${path}/whep`, {
        method: "POST",
        headers: { "content-type": "application/sdp" },
        body: offer,
      });
    } catch {
      record("rejected", "the media server did not answer");
      return reply(res, 502, "the media server did not answer");
    }
    const answer = await upstream.text();
    if (upstream.status === 404) {
      record("rejected", `the ${name.title} is not publishing`);
      return reply(res, 503, `the ${name.title} is not publishing`);
    }
    if (upstream.status !== 201) {
      record("rejected", `the media server refused: ${upstream.status}`);
      return reply(res, 502, `the media server refused the offer (${upstream.status})`);
    }
    const session = (upstream.headers.get("location") ?? "").split("/").filter((s) => s.length > 0).pop() ?? "";
    if (!SESSION_RE.test(session)) {
      record("rejected", "the media server named no session");
      return reply(res, 502, "the media server named no session");
    }
    const headers: Record<string, string> = {
      "content-type": "application/sdp",
      location: `${WHEP_PATH}/${feed}/${session}`,
    };
    for (const h of ["etag", "accept-patch", "link"]) {
      const v = upstream.headers.get(h);
      if (v !== null) headers[h] = v;
    }
    record("ok", "session opened", { session });
    res.writeHead(201, headers);
    res.end(answer);
    return;
  }

  // `${WHEP_PATH}/<feed>/<session>`: the session's trickle and teardown.
  const session = route[2];
  if (!SESSION_RE.test(session)) {
    req.resume();
    return reply(res, 404);
  }
  if (req.method !== "PATCH" && req.method !== "DELETE") {
    req.resume();
    return reply(res, 405, undefined, { allow: "PATCH, DELETE, OPTIONS" });
  }
  const body = req.method === "PATCH" ? await readBody(req) : (req.resume(), "");
  if (body === null) return reply(res, 413, "the fragment is too large");
  if (path === null) return reply(res, 404);
  const headers: Record<string, string> = {};
  const ct = req.headers["content-type"];
  if (typeof ct === "string") headers["content-type"] = ct;
  const ifMatch = req.headers["if-match"];
  if (typeof ifMatch === "string") headers["if-match"] = ifMatch;
  let upstream: Response;
  try {
    upstream = await doFetch(`${base}/${path}/whep/${session}`, {
      method: req.method,
      headers,
      ...(req.method === "PATCH" ? { body } : {}),
    });
  } catch {
    return reply(res, 502, "the media server did not answer");
  }
  const text = await upstream.text();
  if (req.method === "DELETE") record("ok", "session closed", { session, status: upstream.status });
  const out: Record<string, string> = {};
  const uct = upstream.headers.get("content-type");
  if (uct !== null && text.length > 0) out["content-type"] = uct;
  res.writeHead(upstream.status, out);
  res.end(text);
}

/**
 * SPEC §9.6.4: the WHEP feeds, from `NBE_WHEP_PROGRAM_PATH` (the media server
 * path the stream publishes to), `NBE_WHEP_PREVIEW_PATH` (where the engine's
 * Preview publish lands, v0.4.42 row 6) and `NBE_WHEP_MEDIA` (the media
 * server's WebRTC listener, `http://127.0.0.1:8889` by default). No path: no
 * feed, and the endpoint says so.
 */
export function whepConfig(env: Record<string, string | undefined>): WhepConfig | null {
  const trim = (v: string | undefined): string => (v ?? "").replace(/^\/+|\/+$/g, "");
  const programPath = trim(env.NBE_WHEP_PROGRAM_PATH);
  const previewPath = trim(env.NBE_WHEP_PREVIEW_PATH);
  if (programPath.length === 0 && previewPath.length === 0) return null;
  const base = (env.NBE_WHEP_MEDIA ?? "http://127.0.0.1:8889").replace(/\/+$/, "");
  return {
    mediaBase: base,
    programPath: programPath.length > 0 ? programPath : null,
    ...(previewPath.length > 0 ? { previewPath } : {}),
  };
}

/** `host:port` (an IPv6 host in brackets), or `null` for unset or unreadable. */
export function parseListen(text: string | undefined): { host: string; port: number } | null {
  if (text === undefined || text.length === 0) return null;
  const m = /^(?:\[([^\]]+)\]|([^:]+)):(\d{1,5})$/.exec(text);
  if (m === null) return null;
  const port = Number(m[3]);
  if (port < 1 || port > 65535) return null;
  return { host: (m[1] ?? m[2])!, port };
}
