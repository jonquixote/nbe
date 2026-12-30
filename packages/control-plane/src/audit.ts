//! Audit log (Section 10.7, addendum 02a §2.6): append-only JSONL.
//! Records EVERY control-plane action and auth event — including rejected
//! commands, role denials, and failed auth. The abuse model depends on this.
//!
//! Write policy: append(2)-syscalls per record; data is durable modulo OS
//! crash. Retention: single file, rotated by the operator for now (02a §2.6
//! leaves rotation policy open; the file is append-only).

import { appendFileSync, mkdirSync } from "node:fs";
import { dirname } from "node:path";
import type { ErrorCode, Role } from "./protocol.js";

/** The longest `errorReason` the audit keeps, in characters. */
export const AUDIT_REASON_MAX = 240;
const REDACTED = "<redacted>";

/**
 * A refusal's message, made safe for the audit: never a token or secret, one
 * line, bounded. `secrets` are values known to be secret (the server passes
 * its bearer tokens). Also redacted, whatever `secrets` holds:
 * - `Bearer <x>`;
 * - a URL's userinfo, path and query (scheme and host kept): a stream key or a
 *   WHIP token rides in them;
 * - `<name>=<value>` or `<name>: <value>` where the name says key, token,
 *   secret, password or auth;
 * - any run of 32 or more letters, digits, `_` or `-` (an opaque credential's
 *   shape; an id that long is rare and loses little).
 * Control characters become spaces; whitespace collapses. Over
 * AUDIT_REASON_MAX the text is cut, ending in "…". Null for an empty message.
 */
export function auditReason(message: unknown, secrets: Iterable<string> = []): string | null {
  if (typeof message !== "string") return null;
  let m = message;
  for (const sec of secrets) {
    if (typeof sec === "string" && sec.length >= 4) m = m.split(sec).join(REDACTED);
  }
  m = m.replace(/\bBearer\s+\S+/gi, `Bearer ${REDACTED}`);
  m = m.replace(/\b([a-z][a-z0-9+.-]*):\/\/([^\s/?#]*)([^\s]*)/gi, (_all, scheme: string, authority: string, rest: string) => {
    const host = authority.includes("@") ? `${REDACTED}@${authority.slice(authority.lastIndexOf("@") + 1)}` : authority;
    return `${scheme}://${host}${rest && rest !== "/" ? `/${REDACTED}` : rest}`;
  });
  m = m.replace(/\b([A-Za-z0-9_.-]*(?:key|token|secret|passw(?:or)?d|auth)[A-Za-z0-9_.-]*)(\s*[=:]\s*)("[^"]*"|'[^']*'|\S+)/gi, (_a, name: string, sep: string) => `${name}${sep}${REDACTED}`);
  m = m.replace(/[A-Za-z0-9_-]{32,}/g, REDACTED);
  // eslint-disable-next-line no-control-regex
  m = m.replace(/[\u0000-\u001f\u007f-\u009f\u2028\u2029]/g, " ").replace(/\s+/g, " ").trim();
  if (m === "") return null;
  if (m.length > AUDIT_REASON_MAX) m = `${m.slice(0, AUDIT_REASON_MAX - 1)}…`;
  return m;
}

export interface AuditRecord {
  ts: number;
  /**
   * `preflight` records a decode-bound decision (SPEC §10.7: "every
   * control-plane action"). `automation` records every automation attempt —
   * fired, refused by a precondition, suppressed by hold, cancelled by hold,
   * rate-limited, suppressed as a self-trigger — and `autoFollow`'s advances
   * (SPEC §10.7, AC-25 #4; Prompt 11 WU1). Pinned by the audit-kind test
   * in `automation.test.ts`: nothing else enumerates these.
   */
  kind: "command" | "auth" | "preflight" | "automation";
  /**
   * Who acted, when it was not a session: `automation:<ruleId>` for a rule's
   * action, `autoFollow:<itemRef>` for an advance. Absent for session commands
   * (their `role`/`tokenId` say who).
   */
  actor?: string | null;
  /**
   * Stable event name for what happened, where `kind` and `command` alone do
   * not say it:
   * - a preflight decision (`preflight.bound_decision`);
   * - an automation outcome, beside the action's `command`
   *   (`automation.rateLimited`, `autoFollow.suppressedByHold`);
   * - a directive-path record under kind `command`, with
   *   `command: "show.resync"` (`resync.viewItemEnd`, `resync.handshakeFailed`,
   *   `resync.requestFailed`: SPEC v0.4.8 row 7, a failed re-resync on the
   *   engine's request, with `detail.cause` `"snapshot"` or `"send"`).
   * - a belief correction under kind `command`, with
   *   `command: "engine:report"` (`belief.corrected`: SPEC v0.4.8 row 11,
   *   §10.1.4, a detection transaction with `detail` `{ field, from, to,
   *   report, reportAgeMs }`).
   *
   * An engine item event carries none: it is named in `command` instead
   * (`engine:end`). (§2c, PR #39's two-key pass: this said "for a non-command
   * action", which the tree had outgrown, since kind-`command` records carry
   * events too.)
   */
  event?: string;
  /** Free-form structured detail for such an event. */
  detail?: Record<string, unknown>;
  // auth
  outcome?: "ok" | "rejected";
  // shared
  role?: Role | null;
  tokenId?: string | null;
  remote?: string | null;
  // commands
  requestId?: string;
  command?: string;
  rawCommand?: string | null; // set when an alias/deprecated name was used
  errorCode?: ErrorCode | null;
  /**
   * The refusal's reason next to its code (additive, 2026-12-03 overnight
   * brief item 4: the board's audit said only E_FORBIDDEN_STATE where the
   * reason was "item A1 is DONE"). Always through `auditReason`: one line,
   * at most AUDIT_REASON_MAX characters, with tokens, URLs' paths and
   * credentials, and key=value secrets redacted. Absent on accepted rows and
   * on rows written before it existed; readers that do not know it ignore it.
   */
  errorReason?: string | null;
  stateVersionBefore?: number;
  stateVersionAfter?: number;
  /**
   * Prompt 08 (§10.7.1, additive): which physical intent produced a command —
   * `device profile id + trigger id` (e.g. `companion/xl-a:take-1`).
   * Identical state changes from different sources differ only here.
   * Absent = software/direct command. Never a token (see server.ts auth path).
   */
  intentSource?: string | null;
  /** Why a handshake failed. Belongs here, never in the reply to the peer. */
  reason?: string | null;
}

/**
 * The on-air commands of the user's ruling of 2026-11-16 23:45 (review4
 * step 5): "take, cut, stop, record, stream, guest". A failed audit write
 * does not reject one of these; it raises `audit.sinkFailed` and the command
 * proceeds. Every other command keeps R18's behaviour: the write's throw
 * becomes the reply. The names are pinned against the registry by
 * `disk-full.test.ts`.
 */
export const ON_AIR_COMMANDS: ReadonlySet<string> = new Set([
  "view.take",
  "view.cut",
  // v0.4.46 row 9: the T-bar's first move is a take, held at the bar; a
  // T-bar take must not be refused where the TAKE switch's is not.
  "view.tbar",
  "show.stop",
  "item.stop",
  "record.start",
  "record.stop",
  "stream.start",
  "stream.stop",
  // v0.4.46 row 14: DUMP must not wait on the audit disk.
  "stream.dump",
  "guest.mute",
  // v0.4.46 row 92: letting a guest in, or out, must not wait on it either.
  "guest.backstage",
  // v0.4.46 row 93.
  "guest.message",
  // v0.4.46 row 11: talkback takes the mic off the air; ending it must not
  // wait on the audit disk.
  "audio.talkback",
  "guest.connect",
  "guest.disconnect",
  "guest.setLayout",
  "guest.placeholder",
  "guest.configureReturn",
  "guest.getTurn",
  "guest.link",
  "guest.revokeLink",
]);

export class AuditLog {
  private readonly path: string | undefined;
  private ok = true;

  /** False from a failed write until the next write succeeds (R18's fallback). */
  get sinkOk(): boolean {
    return this.ok;
  }

  constructor(path?: string | undefined) {
    this.path = path;
    if (path) mkdirSync(dirname(path), { recursive: true });
  }

  /**
   * SPEC §10.7.1: a control plane with no audit destination MUST refuse to
   * start rather than run unaudited. Call this at boot, not per record — an
   * in-memory-only audit log satisfies nothing the section exists for.
   */
  assertConfigured(): void {
    if (!this.path) {
      throw new Error(
        "audit log destination is not configured (set NBE_AUDIT_LOG); refusing to start unaudited (SPEC §10.7.1)",
      );
    }
  }

  /**
   * Review4 step 5 (the user's ruling of 2026-11-16 23:45): a row whose
   * failure must not stop what it records (an on-air command, an engine
   * event, a detection transaction). Returns false when the write failed.
   * `sinkOk`, and its one stderr line per episode, are `record`'s, so the
   * signal lane raises `audit.sinkFailed` as it does for any failed write.
   */
  tryRecord(rec: Omit<AuditRecord, "ts"> & { ts?: number }): boolean {
    try {
      this.record(rec);
      return true;
    } catch {
      return false;
    }
  }

  record(rec: Omit<AuditRecord, "ts"> & { ts?: number }): AuditRecord {
    const full: AuditRecord = { ts: Date.now(), ...rec };
    if (this.path) {
      try {
        appendFileSync(this.path, JSON.stringify(full) + "\n");
        this.ok = true;
      } catch (err) {
        // R18's fallback (SPEC §10.1.2, v0.4.8 row 8): a sink that cannot be
        // written cannot record its own failure. One stderr line per episode,
        // and `sinkOk` for the operator-signal lane's health flag. The throw
        // is unchanged: what follows a failed write is R18's queued question.
        if (this.ok) process.stderr.write(`nbe audit sink failed; failures are not being recorded: ${String(err)}\n`);
        this.ok = false;
        throw err;
      }
    }
    return full;
  }
}
