//! The operator's stream target, from a key file outside the repository
//! (SPEC v0.4.45 row 6). A platform issues a server URL and a stream key, and
//! the key is a credential: §9.5 keeps it out of a package by `stream.start`'s
//! `url` override, and this file is where that override comes from when the
//! operator presses START STREAM, so the key is in neither the package nor a
//! command anyone types.
//!
//! The file holds one line, the complete `rtmp://` or `rtmps://` publish
//! target (blank lines and `#` comments are skipped). It is refused, and the
//! start goes where the board says without it (`stream-places.ts`), when:
//! - anyone but its owner may read or write it (a key file is 0600, as the
//!   session's tokens are);
//! - its line is not an `rtmp://` or `rtmps://` URL.
//! A refusal is warned without the file's contents. The file is read at each
//! start, so a new key needs no restart.

import { readFileSync, statSync } from "node:fs";
import { isIPv4 } from "node:net";

export type StreamUrlRead = { url: string } | { url: null; why: string };

/**
 * The server a publish target names, or null for what is not one: what the
 * render node dials (`rtmp.rs`, `parse_rtmp_url`), so that nothing is kept
 * here that it would refuse. A target with a name or a password before the
 * server is not one: no key is ever part of what this returns.
 */
export function streamHost(target: string): string | null {
  if (!/^[\x21-\x7e]+$/.test(target)) return null;
  const m = /^rtmps?:\/\/([^/:@?#]+)(?::(\d+))?\/+([^/]+)\/+[^/]/i.exec(target);
  return m === null || Number(m[2] ?? 0) > 65_535 ? null : m[1]!;
}

/** Whether a target is this Mac's own server: by its address, and never by how a name begins. */
export function isThisMac(target: string): boolean {
  const host = streamHost(target)?.toLowerCase();
  return host === "localhost" || (host !== undefined && isIPv4(host) && host.startsWith("127."));
}

/** The address a `stream.start` brings of its own, or null: a blank one is none, as the render node has it. */
export function ownStreamUrl(payload: Record<string, unknown>): string | null {
  const url = payload["url"];
  return typeof url === "string" && url.trim() !== "" ? url : null;
}

export function readStreamUrlFile(path: string): StreamUrlRead {
  let mode: number;
  try {
    mode = statSync(path).mode;
  } catch {
    return { url: null, why: `no stream key file at ${path}` };
  }
  if ((mode & 0o077) !== 0) {
    return { url: null, why: `${path} may be read or written by others (mode ${(mode & 0o777).toString(8)}); chmod 600 it` };
  }
  let text: string;
  try {
    text = readFileSync(path, "utf8");
  } catch (e) {
    return { url: null, why: `${path} could not be read (${(e as NodeJS.ErrnoException).code ?? "error"})` };
  }
  const line = text
    .split(/\r?\n/)
    .map((l) => l.trim())
    .find((l) => l !== "" && !l.startsWith("#"));
  if (line === undefined) return { url: null, why: `${path} holds no stream target` };
  if (streamHost(line) === null) {
    return { url: null, why: `${path} does not hold an rtmp:// or rtmps:// publish target (its contents are not shown)` };
  }
  return { url: line };
}
