//! The operator's stream target, from a key file outside the repository
//! (SPEC v0.4.45 row 6). A platform issues a server URL and a stream key, and
//! the key is a credential: §9.5 keeps it out of a package by `stream.start`'s
//! `url` override, and this file is where that override comes from when the
//! operator presses START STREAM, so the key is in neither the package nor a
//! command anyone types.
//!
//! The file holds one line, the complete `rtmp://` or `rtmps://` publish
//! target (blank lines and `#` comments are skipped). It is refused, and the
//! package's own `outputs.stream.url` used instead, when:
//! - anyone but its owner may read or write it (a key file is 0600, as the
//!   session's tokens are);
//! - its line is not an `rtmp://` or `rtmps://` URL.
//! A refusal is warned without the file's contents. The file is read at each
//! start, so a new key needs no restart.

import { readFileSync, statSync } from "node:fs";

export type StreamUrlRead = { url: string } | { url: null; why: string };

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
  if (!/^rtmps?:\/\/[^\s/]+\/\S+$/i.test(line)) {
    return { url: null, why: `${path} does not hold an rtmp:// or rtmps:// publish target (its contents are not shown)` };
  }
  return { url: line };
}

/** A reader for the server's `streamUrl` option: warns once per distinct refusal. */
export function streamUrlFrom(path: string, warn: (m: string) => void): () => string | null {
  let lastWhy: string | null = null;
  return () => {
    const r = readStreamUrlFile(path);
    if (r.url !== null) {
      lastWhy = null;
      return r.url;
    }
    if (r.why !== lastWhy) warn(`stream key file: ${r.why}; START STREAM uses the package's outputs.stream.url`);
    lastWhy = r.why;
    return null;
  };
}
