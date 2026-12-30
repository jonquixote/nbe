//! Companion bridge: a loopback-only HTTP + WebSocket front for Bitfocus
//! Companion (sprint item F, the user's ruling of 2026-11-12, 22:55).
//!
//! Companion's generic HTTP and WebSocket modules cannot send the control
//! plane's auth headers (`Authorization: Bearer`, `X-NBE-Role`). This process
//! holds the operator token, accepts button presses from Companion on
//! 127.0.0.1, resolves each press through the existing Companion adapter
//! (`findCompanionEntry` -> `resolveIntent` -> `intentToEnvelope`, with
//! `companionIntentSource` as the audit identity), and sends the envelope
//! over ONE authenticated WebSocket to the control plane. Control-plane auth
//! is unchanged: the bridge is an ordinary token-holding client, and the
//! control plane still decides what its role may do.
//!
//! Surface (all on 127.0.0.1 only):
//!   POST /press/<page>/<bank>/<key>   press one button (POST only: a GET can
//!                                     be forged by any web page's <img>)
//!   GET  /deck                        the deck JSON (`generateDeck`, plus
//!                                     the bridge's preview-next/-prev keys)
//!   GET  /health                      control-plane link state
//!   GET  /armed                       the guarded keys armed now
//!   GET  /armed/<page>/<bank>/<key>   one key: `armed`, `text` ("CONFIRM"
//!                                     while armed, else ""), `remainingMs`
//!   GET  /armed/<page>/<bank>/<key>.png  the same as a picture for
//!                                     Companion's 4 Hz image feedback: amber
//!                                     CONFIRM while armed, else transparent
//!                                     (`armed-png.ts`)
//!   WS   /ws                          a message `<page>/<bank>/<key>` or
//!                                     `{"page":..,"bank":..,"key":..}`;
//!                                     every client also gets
//!                                     `{"event":"guard","state":"armed"|
//!                                     "disarmed",...}` as keys arm and clear
//!
//! record.stop and stream.stop need a second press (`deck-guard.ts`). Every
//! press is logged as one line: time, key, command, gap since that key's last
//! press, and the guard's decision.
//!
//! Every request is refused unless the peer is loopback, the Host header names
//! a loopback host, and any Origin header is a loopback origin. That keeps a
//! web page in the operator's browser (cross-site POST, DNS rebinding,
//! cross-site WebSocket) from pressing buttons. Companion's HTTP module sends
//! no Origin; its WebSocket module sends `Origin: http://<target host>`, which
//! is `http://127.0.0.1` here.
//!
//! Run: npm run bridge -- --token-file <file> [options below], or
//!      node --import tsx src/companion-bridge.ts --token-file <file>
//!        [--port 8470] [--cp ws://127.0.0.1:8462/nbe/v0.3] [--role operator]
//!        [--package <dir>] [--profile bridge] [--deck <spec.json>]
//! With --deck, the bridge maps the deck spec's keys and no others
//! (`deck-spec.ts`); the spec is checked against --package's manifest.
//! The guard's floor (a bounce threshold) and window come from
//! NBE_BRIDGE_CONFIRM_MIN_MS and NBE_BRIDGE_CONFIRM_MAX_MS (defaults 15 and
//! 3000).
//! The token file holds the token alone and must not be readable by group or
//! others (chmod 600).

import { readFileSync, statSync } from "node:fs";
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import { join } from "node:path";
import type { Duplex } from "node:stream";
import { pathToFileURL } from "node:url";
import WebSocket, { WebSocketServer } from "ws";

import {
  companionIntentSource,
  CompanionButtonSchema,
  findCompanionEntry,
  generateDeck,
  showCatalog,
  type CompanionButton,
  type Deck,
  type ShowCatalog,
} from "./companion.js";
import type { ControlBinding } from "./generated/manifest-schema.js";
import {
  DEFAULT_GUARD_TIMING,
  DeckGuard,
  formatGuardRecord,
  GUARDED_COMMANDS,
  guardTimingFromEnv,
  SYSTEM_GUARD_CLOCK,
  validateGuardTiming,
  type GuardClock,
} from "./deck-guard.js";
import { ARMED_PNG, IDLE_PNG } from "./armed-png.js";
import { readDeckSpec, resolveDeckSpec, specHomeKeys, type ResolvedDeck } from "./deck-spec.js";
import { playedItems, RESET_PLAYED_COMMAND, type PlayedView } from "./reset-played.js";
import { formatSkipped, PREVIEW_STEP_COMMAND, PREVIEW_STEP_KEYS, previewStepTarget, type StepDirection, type StepView } from "./preview-step.js";
import { intentToEnvelope, profileFromBindings, resolveIntent, type IntentProfile } from "./intent.js";
import { CpError, DEFAULT_PORT, RoleSchema, WS_PATH, type Role } from "./protocol.js";

export const DEFAULT_BRIDGE_PORT = 8470;
const BRIDGE_HOST = "127.0.0.1";

// ---------------------------------------------------------------------------
// Deck and profile
// ---------------------------------------------------------------------------

/**
 * The profile the bridge presses through: the manifest's bindings, plus the
 * built-in default buttons (`generateDeck`'s default page) as fully placed
 * companionKey bindings, so every button on the deck resolves through
 * `findCompanionEntry` like a manifest key does. A default button's intent id
 * is `default-<key>`.
 */
export function bridgeProfile(
  profileId: string,
  bindings: ControlBinding[],
  show?: ShowCatalog,
  /** A resolved deck spec: its keys, and only those, in place of the built-in defaults and step keys. */
  spec?: ResolvedDeck,
): { profile: IntentProfile; deck: Deck } {
  const deck = generateDeck(bindings, show, spec ? specHomeKeys(spec) : undefined);
  const defaults: ControlBinding[] = [];
  for (const page of deck.pages) {
    for (const bank of page.banks) {
      for (const b of bank.buttons) {
        if (b.bindingId !== null) continue;
        // A spec's preview step keys and RESET PLAYED are bridge-only, like the built-in step keys below.
        if (b.command === PREVIEW_STEP_COMMAND || b.command === RESET_PLAYED_COMMAND) continue;
        defaults.push({
          id: `default-${b.key}`,
          description: b.label,
          trigger: { kind: "companionKey", page: b.page, bank: b.bank, key: b.key },
          action: b.command,
          payload: b.payload,
        });
      }
    }
  }
  const ids = new Set(bindings.map((b) => b.id));
  for (const d of defaults) {
    if (ids.has(d.id)) throw new Error(`binding id ${d.id} collides with a default button's intent id`);
  }
  const profile = profileFromBindings(profileId, "companion", [...bindings, ...defaults]);
  // Preview next / previous (`preview-step.ts`): bridge-only keys beside the
  // default buttons. They are in the deck (GET /deck, the layout generator)
  // but not in the profile: no control-plane command steps the Preview, so
  // the bridge resolves each press itself.
  const home = deck.pages.find((p) => p.banks.some((b) => b.buttons.some((x) => x.bindingId === null)));
  const bank = home?.banks.find((b) => b.bank === 1);
  if (home && bank && !spec) {
    for (const [key, direction] of Object.entries(PREVIEW_STEP_KEYS)) {
      if (bank.buttons.some((b) => b.key === key)) throw new Error(`deck key ${home.page}/1/${key} is taken`);
      bank.buttons.push({
        page: home.page,
        bank: 1,
        key,
        bindingId: null,
        label: direction === "next" ? "Preview next" : "Preview previous",
        command: PREVIEW_STEP_COMMAND,
        payload: { direction },
      });
    }
    bank.buttons.sort((a, b) => (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
  }
  return { profile, deck };
}

/** The direction a press steps the Preview, when the button is a step key on the deck. */
function stepDirection(deck: Deck, button: CompanionButton): StepDirection | null {
  const b = deck.pages
    .find((p) => p.page === button.page)
    ?.banks.find((x) => x.bank === button.bank)
    ?.buttons.find((x) => x.key === button.key && x.command === PREVIEW_STEP_COMMAND);
  const d = b?.payload["direction"];
  return d === "next" || d === "previous" ? d : null;
}

/** Whether the button is a RESET PLAYED key on the deck (`reset-played.ts`). */
function isResetPlayed(deck: Deck, button: CompanionButton): boolean {
  return deck.pages
    .find((p) => p.page === button.page)
    ?.banks.find((x) => x.bank === button.bank)
    ?.buttons.some((x) => x.key === button.key && x.command === RESET_PLAYED_COMMAND) ?? false;
}

/** The `control.bindings` of a package's manifest.json (none when absent). */
export function packageBindings(packageDir: string): ControlBinding[] {
  return packageShow(packageDir).bindings;
}

/**
 * What a show's own keys may not do, as its rules may not (SPEC §16.9b,
 * §16.14): a show can come from anyone, and a key can be labelled anything.
 * Preflight refuses such a show; a bridge started with one has no such key.
 */
const NOT_FOR_A_SHOW: ReadonlySet<string> = new Set(["input.set", "guest.backstage", "guest.message", "webcam.set", "stream.place.set", "chat.set", "ticker.feed.set", "routine.set", "routine.remove", "routine.watch"]);
function ofAnyShow(b: ControlBinding): boolean {
  const payload = (b.payload ?? {}) as Record<string, unknown>;
  if (NOT_FOR_A_SHOW.has(b.action)) return false;
  if (b.action === "stream.start") return !("url" in payload);
  // v0.4.46 row 85: nor whether what the operator says is written down.
  if (b.action === "captions.set") return !("hear" in payload);
  // v0.4.46 rows 45 and 50: they put macOS's question on the operator's screen.
  return !(b.action === "browser.control" && (payload.action === "hear" || payload.action === "choose"));
}

/** A show package's bindings and its catalog (rundown items, sounds, assets). */
export function packageShow(packageDir: string): { bindings: ControlBinding[]; show: ShowCatalog } {
  const manifest = JSON.parse(readFileSync(join(packageDir, "manifest.json"), "utf8")) as Parameters<typeof showCatalog>[0] & {
    control?: { bindings?: ControlBinding[] };
  };
  const all = manifest.control?.bindings ?? [];
  const bindings = all.filter(ofAnyShow);
  for (const b of all) if (!bindings.includes(b)) console.warn(`companion bridge: the show's key ${b.id} is left out: a show may not run ${b.action} so`);
  return { bindings, show: showCatalog(manifest) };
}

// ---------------------------------------------------------------------------
// The control-plane link: one authenticated WebSocket, reconnecting
// ---------------------------------------------------------------------------

/**
 * The bridge's own failures. Their codes start with `BRIDGE_` so they can
 * never be read as §16 registry codes; a control-plane refusal is passed
 * through with the control plane's own code.
 */
export class BridgeError extends Error {
  constructor(
    readonly code: "BRIDGE_NOT_CONNECTED" | "BRIDGE_TIMEOUT",
    message: string,
  ) {
    super(message);
    this.name = "BridgeError";
  }
}

interface CpResponse {
  requestId: string;
  status: "ok" | "error";
  stateVersion: number;
  data?: Record<string, unknown>;
  error?: { code: string; message: string };
}

class CpLink {
  private ws: WebSocket | null = null;
  private readonly pending = new Map<string, { resolve: (r: CpResponse) => void; reject: (e: Error) => void; timer: NodeJS.Timeout }>();
  private retryMs = 250;
  private retryTimer: NodeJS.Timeout | null = null;
  private closed = false;
  connected = false;
  lastError: string | null = null;

  constructor(
    private readonly url: string,
    private readonly token: string,
    private readonly role: Role,
    private readonly timeoutMs: number,
    private readonly log: (line: string) => void,
  ) {}

  start(): void {
    if (this.closed) return;
    const ws = new WebSocket(this.url, {
      headers: { authorization: `Bearer ${this.token}`, "x-nbe-role": this.role },
    });
    this.ws = ws;
    ws.on("open", () => {
      this.connected = true;
      this.lastError = null;
      this.retryMs = 250;
      this.log(`control plane connected: ${this.url} as ${this.role}`);
    });
    ws.on("unexpected-response", (_req, res) => {
      this.lastError = `control plane refused the connection: HTTP ${res.statusCode}`;
      res.resume();
      ws.terminate();
    });
    ws.on("message", (buf: Buffer) => {
      let m: CpResponse;
      try {
        m = JSON.parse(buf.toString("utf8")) as CpResponse;
      } catch {
        return;
      }
      if (typeof m.requestId !== "string") return; // telemetry / stateChange
      const p = this.pending.get(m.requestId);
      if (!p) return;
      clearTimeout(p.timer);
      this.pending.delete(m.requestId);
      p.resolve(m);
    });
    ws.on("error", (err) => {
      if (!this.lastError) this.lastError = String(err.message || err);
    });
    ws.on("close", () => {
      if (this.connected) this.log("control plane disconnected");
      this.connected = false;
      this.ws = null;
      for (const [id, p] of this.pending) {
        clearTimeout(p.timer);
        p.reject(new BridgeError("BRIDGE_NOT_CONNECTED", "control plane connection closed"));
        this.pending.delete(id);
      }
      if (this.closed) return;
      if (!this.lastError) this.lastError = "control plane connection closed";
      this.retryTimer = setTimeout(() => this.start(), this.retryMs);
      this.retryMs = Math.min(this.retryMs * 2, 5000);
    });
  }

  send(frame: Record<string, unknown> & { id: string }): Promise<CpResponse> {
    const ws = this.ws;
    if (!ws || !this.connected || ws.readyState !== WebSocket.OPEN) {
      return Promise.reject(new BridgeError("BRIDGE_NOT_CONNECTED", this.lastError ?? "control plane not connected"));
    }
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(frame.id);
        reject(new BridgeError("BRIDGE_TIMEOUT", `no control-plane response in ${this.timeoutMs} ms`));
      }, this.timeoutMs);
      this.pending.set(frame.id, { resolve, reject, timer });
      ws.send(JSON.stringify(frame));
    });
  }

  close(): void {
    this.closed = true;
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.ws?.terminate();
  }
}

// ---------------------------------------------------------------------------
// Request guard: loopback peer, loopback Host, loopback-or-absent Origin
// ---------------------------------------------------------------------------

const LOOPBACK_HOSTS = new Set(["127.0.0.1", "localhost", "[::1]"]);

function isLoopbackAddress(addr: string | undefined): boolean {
  return addr === "127.0.0.1" || addr === "::1" || addr === "::ffff:127.0.0.1";
}

function loopbackHostname(hostHeader: string): boolean {
  // `127.0.0.1:8470`, `localhost`, `[::1]:8470`
  const m = /^(\[[^\]]+\]|[^:]+)(?::\d+)?$/.exec(hostHeader.toLowerCase());
  return m !== null && LOOPBACK_HOSTS.has(m[1]!);
}

/** null when the request may proceed, else the reason it is refused. */
export function refusal(req: IncomingMessage): string | null {
  if (!isLoopbackAddress(req.socket.remoteAddress)) return "peer is not loopback";
  const host = req.headers.host;
  if (!host || !loopbackHostname(host)) return "Host is not a loopback host";
  const origin = req.headers.origin;
  if (origin !== undefined) {
    let u: URL;
    try {
      u = new URL(origin);
    } catch {
      return "Origin is not a loopback origin";
    }
    if ((u.protocol !== "http:" && u.protocol !== "https:") || !LOOPBACK_HOSTS.has(u.hostname.toLowerCase())) {
      return "Origin is not a loopback origin";
    }
  }
  return null;
}

// ---------------------------------------------------------------------------
// The bridge
// ---------------------------------------------------------------------------

export interface BridgeOptions {
  /** 0 picks a free port. */
  port: number;
  cpUrl: string;
  token: string;
  role?: Role;
  profileId?: string;
  bindings?: ControlBinding[];
  /** The loaded show's catalog: the deck's rundown and sound keys come from it (none: placeholders). */
  show?: ShowCatalog;
  /** A resolved deck spec (`--deck`): the bridge maps its keys and no others. */
  spec?: ResolvedDeck;
  requestTimeoutMs?: number;
  log?: (line: string) => void;
  /** The guard's floor (a bounce threshold) and window; the defaults are 15 ms and 3 s (`deck-guard.ts`). */
  confirmMinMs?: number;
  confirmMaxMs?: number;
  /** The guard's clocks and timers (tests inject fakes). */
  clock?: GuardClock;
  /** Test seam: runs between a preview step's rundown read and its preview.set. */
  afterStepRead?: () => Promise<void>;
  /** Test seam: runs between RESET PLAYED's rundown read and its first item.reset. */
  afterResetRead?: () => Promise<void>;
}

export { BOUNCE_MS, CONFIRM_MAX_MS, GUARDED_COMMANDS } from "./deck-guard.js";

export interface PressResult {
  httpStatus: number;
  body: Record<string, unknown>;
}

export interface CompanionBridge {
  port: number;
  press(button: CompanionButton): Promise<PressResult>;
  close(): Promise<void>;
}

/**
 * The control plane's reason for a refusal, for the bridge's result line:
 * `: <message>` on one line, or nothing when it sent none. The code alone
 * left the operator guessing at the board (2026-12-03: "refused
 * code=E_FORBIDDEN_STATE" for an item that had played and was DONE).
 */
export function refusalReason(error: { message?: unknown } | null | undefined): string {
  const m = typeof error?.message === "string" ? error.message.replace(/\s+/g, " ").trim() : "";
  return m ? `: ${m}` : "";
}

const HTTP_STATUS: Record<string, number> = {
  BRIDGE_NOT_CONNECTED: 503,
  BRIDGE_TIMEOUT: 504,
  // resolveIntent: the button's action or payload is not a valid command
  E_UNSUPPORTED: 422,
  E_BAD_PAYLOAD: 422,
};

export async function startCompanionBridge(opts: BridgeOptions): Promise<CompanionBridge> {
  // Refuse a bad floor or window before anything starts: nothing to close on the way out.
  const timing = validateGuardTiming({
    confirmMinMs: opts.confirmMinMs ?? DEFAULT_GUARD_TIMING.confirmMinMs,
    confirmMaxMs: opts.confirmMaxMs ?? DEFAULT_GUARD_TIMING.confirmMaxMs,
  });
  const log = opts.log ?? ((line: string) => console.log(line));
  const role = opts.role ?? "operator";
  const profileId = opts.profileId ?? "bridge";
  const { profile, deck } = bridgeProfile(profileId, opts.bindings ?? [], opts.show, opts.spec);
  const link = new CpLink(opts.cpUrl, opts.token, role, opts.requestTimeoutMs ?? 5000, log);
  link.start();
  const clock = opts.clock ?? SYSTEM_GUARD_CLOCK;
  const { confirmMinMs, confirmMaxMs } = timing;
  /** Bridge WebSocket clients: each gets the guard's armed/disarmed changes. */
  const wss = new WebSocketServer({ noServer: true });
  const guard = new DeckGuard(
    timing,
    clock,
    (r) => log(formatGuardRecord(r)),
    (e) => {
      const text = JSON.stringify({ event: "guard", ...e });
      for (const c of wss.clients) if (c.readyState === WebSocket.OPEN) c.send(text);
    },
  );
  const stamp = (): string => new Date(clock.wallNow()).toISOString();

  /** A guarded key's first press (armed) or a bounce (too fast): what the press answers; null when it sends. */
  function guardHold(decided: { decision: string; sinceArmMs?: number | null }, command: string, intentSource: string): PressResult | null {
    if (decided.decision === "armed") {
      return {
        httpStatus: 409,
        body: { ok: false, command, intentSource, error: { code: "BRIDGE_CONFIRM", message: `${command} not sent: press the key again within ${confirmMaxMs / 1000} s to confirm` } },
      };
    }
    if (decided.decision === "rejected-too-fast") {
      return {
        httpStatus: 409,
        body: { ok: false, command, intentSource, error: { code: "BRIDGE_CONFIRM_TOO_FAST", message: `${command} not sent: the second press came ${Math.round(decided.sinceArmMs ?? 0)} ms after the first, under the ${confirmMinMs} ms bounce threshold; press again within ${confirmMaxMs} ms of the first` } },
      };
    }
    return null;
  }

  async function press(button: CompanionButton): Promise<PressResult> {
    const label = `${button.page}/${button.bank}/${button.key}`;
    const direction = stepDirection(deck, button);
    if (direction) return pressStep(label, button, direction);
    if (isResetPlayed(deck, button)) return pressResetPlayed(label, button);
    const entry = findCompanionEntry(profile, button);
    if (!entry) {
      guard.press(label, null);
      return { httpStatus: 404, body: { ok: false, error: { code: "BRIDGE_NO_BUTTON", message: `no button ${label}` } } };
    }
    const intentSource = companionIntentSource(profileId, entry.intentId);
    let command = entry.action;
    try {
      const resolved = resolveIntent(entry);
      command = resolved.command;
      const held = guardHold(guard.press(label, command), command, intentSource);
      if (held) return held;
      const envelope = intentToEnvelope(resolved);
      const r = await link.send({ ...envelope, intentSource });
      if (r.status === "ok") {
        log(`result ${stamp()} ${label} ${command} ok stateVersion=${r.stateVersion}`);
        return { httpStatus: 200, body: { ok: true, command, intentSource, stateVersion: r.stateVersion, data: r.data ?? {} } };
      }
      log(`result ${stamp()} ${label} ${command} refused code=${r.error?.code}${refusalReason(r.error)}`);
      return { httpStatus: 409, body: { ok: false, command, intentSource, stateVersion: r.stateVersion, error: r.error } };
    } catch (err) {
      const code = err instanceof CpError || err instanceof BridgeError ? err.code : "BRIDGE_INTERNAL";
      const message = err instanceof Error ? err.message : String(err);
      log(`result ${stamp()} ${label} ${command} failed code=${code}: ${message}`);
      return {
        httpStatus: HTTP_STATUS[code] ?? 500,
        body: { ok: false, command, intentSource, error: { code, message } },
      };
    }
  }

  /** Preview next / previous: read the rundown, then preview.set the neighbour at the read's version. */
  async function pressStep(label: string, button: CompanionButton, direction: StepDirection): Promise<PressResult> {
    const intentSource = companionIntentSource(profileId, `default-${button.key}`);
    guard.press(label, PREVIEW_STEP_COMMAND);
    let command = "show.getState";
    try {
      const read = await link.send({ ...intentToEnvelope(resolveIntent({ action: "show.getState", payload: {} })), intentSource });
      if (read.status !== "ok") {
        log(`result ${stamp()} ${label} ${command} refused code=${read.error?.code}${refusalReason(read.error)}`);
        return { httpStatus: 409, body: { ok: false, command, intentSource, stateVersion: read.stateVersion, error: read.error } };
      }
      const target = previewStepTarget((read.data ?? {}) as StepView, direction);
      command = "preview.set";
      const skippedText = formatSkipped(target.skipped);
      const skippedTail = skippedText ? ` ${skippedText}` : "";
      if ("none" in target) {
        log(`result ${stamp()} ${label} ${command} not sent code=BRIDGE_NO_ITEM: ${target.none}${skippedText ? `; ${skippedText}` : ""}`);
        return { httpStatus: 409, body: { ok: false, command, intentSource, error: { code: "BRIDGE_NO_ITEM", message: `preview ${direction}: ${target.none}` } } };
      }
      await opts.afterStepRead?.();
      const resolved = resolveIntent({ action: "preview.set", payload: { itemRef: target.itemRef } });
      const r = await link.send({ ...intentToEnvelope(resolved, read.stateVersion), intentSource });
      if (r.status === "ok") {
        log(`result ${stamp()} ${label} ${command} ok stateVersion=${r.stateVersion} itemRef=${target.itemRef}${skippedTail}`);
        return { httpStatus: 200, body: { ok: true, command, intentSource, stateVersion: r.stateVersion, data: { ...(r.data ?? {}), itemRef: target.itemRef, skipped: target.skipped } } };
      }
      log(`result ${stamp()} ${label} ${command} refused code=${r.error?.code} itemRef=${target.itemRef}${skippedTail}${refusalReason(r.error)}`);
      return { httpStatus: 409, body: { ok: false, command, intentSource, stateVersion: r.stateVersion, error: r.error } };
    } catch (err) {
      const code = err instanceof CpError || err instanceof BridgeError ? err.code : "BRIDGE_INTERNAL";
      const message = err instanceof Error ? err.message : String(err);
      log(`result ${stamp()} ${label} ${command} failed code=${code}: ${message}`);
      return { httpStatus: HTTP_STATUS[code] ?? 500, body: { ok: false, command, intentSource, error: { code, message } } };
    }
  }

  /**
   * RESET PLAYED (`reset-played.ts`): guarded; read the rundown, then
   * item.reset each played item in order, each at the version the one before
   * it answered. A refusal stops the run and names what was already reset.
   */
  async function pressResetPlayed(label: string, button: CompanionButton): Promise<PressResult> {
    const intentSource = companionIntentSource(profileId, `default-${button.key}`);
    const held = guardHold(guard.press(label, RESET_PLAYED_COMMAND), RESET_PLAYED_COMMAND, intentSource);
    if (held) return held;
    let command = "show.getState";
    const reset: string[] = [];
    const resetTail = (): string => (reset.length > 0 ? ` reset=${reset.join(",")}` : "");
    try {
      const read = await link.send({ ...intentToEnvelope(resolveIntent({ action: "show.getState", payload: {} })), intentSource });
      if (read.status !== "ok") {
        log(`result ${stamp()} ${label} ${command} refused code=${read.error?.code}${refusalReason(read.error)}`);
        return { httpStatus: 409, body: { ok: false, command, intentSource, stateVersion: read.stateVersion, error: read.error } };
      }
      command = "item.reset";
      const played = playedItems((read.data ?? {}) as PlayedView);
      if (played.length === 0) {
        log(`result ${stamp()} ${label} ${command} not sent code=BRIDGE_NO_ITEM: no played item to reset`);
        return { httpStatus: 409, body: { ok: false, command, intentSource, error: { code: "BRIDGE_NO_ITEM", message: "reset played: no played item to reset" } } };
      }
      await opts.afterResetRead?.();
      let version = read.stateVersion;
      for (const itemId of played) {
        const r = await link.send({ ...intentToEnvelope(resolveIntent({ action: "item.reset", payload: { itemId } }), version), intentSource });
        if (r.status !== "ok") {
          log(`result ${stamp()} ${label} ${command} refused code=${r.error?.code} itemId=${itemId}${resetTail()}${refusalReason(r.error)}`);
          return { httpStatus: 409, body: { ok: false, command, intentSource, stateVersion: r.stateVersion, error: r.error, data: { reset: [...reset], refused: itemId } } };
        }
        reset.push(itemId);
        version = r.stateVersion;
      }
      log(`result ${stamp()} ${label} ${command} ok stateVersion=${version}${resetTail()}`);
      return { httpStatus: 200, body: { ok: true, command, intentSource, stateVersion: version, data: { reset } } };
    } catch (err) {
      const code = err instanceof CpError || err instanceof BridgeError ? err.code : "BRIDGE_INTERNAL";
      const message = err instanceof Error ? err.message : String(err);
      log(`result ${stamp()} ${label} ${command} failed code=${code}${resetTail()}: ${message}`);
      return { httpStatus: HTTP_STATUS[code] ?? 500, body: { ok: false, command, intentSource, error: { code, message }, data: { reset: [...reset] } } };
    }
  }

  function json(res: ServerResponse, status: number, body: unknown, extra: Record<string, string> = {}): void {
    const text = JSON.stringify(body);
    res.writeHead(status, { "content-type": "application/json", "content-length": Buffer.byteLength(text), ...extra });
    res.end(text);
  }

  const http: Server = createServer((req, res) => {
    req.resume(); // the body is never read: the path names the button
    const why = refusal(req);
    if (why) {
      log(`refused ${req.method} ${req.url}: ${why}`);
      json(res, 403, { ok: false, error: { code: "BRIDGE_FORBIDDEN", message: why } });
      return;
    }
    const url = new URL(req.url ?? "/", "http://127.0.0.1");
    const parts = url.pathname.split("/").filter((p) => p !== "");
    if (parts[0] === "press") {
      if (req.method !== "POST") {
        json(res, 405, { ok: false, error: { code: "BRIDGE_METHOD", message: "press is POST only" } }, { allow: "POST" });
        return;
      }
      const button = parseButton(parts.slice(1));
      if (!button) {
        json(res, 400, { ok: false, error: { code: "BRIDGE_BAD_PRESS", message: "expected /press/<page>/<bank>/<key>" } });
        return;
      }
      void press(button).then((r) => json(res, r.httpStatus, r.body));
      return;
    }
    if (req.method === "GET" && url.pathname === "/deck") {
      json(res, 200, deck);
      return;
    }
    if (req.method === "GET" && parts[0] === "armed") {
      const all = guard.armed();
      if (parts.length === 1) {
        json(res, 200, { ok: true, confirmMinMs, confirmMaxMs, armed: all });
        return;
      }
      const last = parts[parts.length - 1] ?? "";
      const png = last.endsWith(".png");
      const button = parseButton(png ? [...parts.slice(1, -1), last.slice(0, -".png".length)] : parts.slice(1));
      if (!button) {
        json(res, 400, { ok: false, error: { code: "BRIDGE_BAD_PRESS", message: "expected /armed/<page>/<bank>/<key>[.png]" } });
        return;
      }
      const key = `${button.page}/${button.bank}/${button.key}`;
      const hit = all.find((a) => a.key === key);
      if (png) {
        const body = hit ? ARMED_PNG : IDLE_PNG;
        res.writeHead(200, { "content-type": "image/png", "content-length": body.length, "cache-control": "no-store" });
        res.end(body);
        return;
      }
      json(res, 200, hit ? { ok: true, armed: true, text: "CONFIRM", ...hit } : { ok: true, armed: false, text: "", key });
      return;
    }
    if (req.method === "GET" && url.pathname === "/health") {
      json(res, 200, { ok: true, profileId, role, controlPlane: { url: opts.cpUrl, connected: link.connected, lastError: link.lastError } });
      return;
    }
    json(res, 404, { ok: false, error: { code: "BRIDGE_NO_PATH", message: "unknown path" } });
  });

  http.on("upgrade", (req: IncomingMessage, socket: Duplex, head: Buffer) => {
    const why = refusal(req);
    const path = new URL(req.url ?? "/", "http://127.0.0.1").pathname;
    if (why || path !== "/ws") {
      log(`refused WebSocket ${req.url}: ${why ?? "unknown path"}`);
      socket.write("HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n");
      socket.destroy();
      return;
    }
    wss.handleUpgrade(req, socket, head, (ws) => {
      ws.on("message", (buf: Buffer) => {
        const button = parseWsPress(buf.toString("utf8"));
        if (!button) {
          ws.send(JSON.stringify({ httpStatus: 400, ok: false, error: { code: "BRIDGE_BAD_PRESS", message: "expected <page>/<bank>/<key>" } }));
          return;
        }
        void press(button).then((r) => {
          if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ httpStatus: r.httpStatus, ...r.body }));
        });
      });
    });
  });

  await new Promise<void>((resolve, reject) => {
    http.once("error", (err) => {
      // No bridge to close: stop the control-plane link and the guard's timers with it.
      guard.close();
      link.close();
      reject(err);
    });
    http.listen(opts.port, BRIDGE_HOST, () => resolve());
  });
  const addr = http.address();
  const port = typeof addr === "object" && addr ? addr.port : opts.port;
  log(`companion bridge listening on http://${BRIDGE_HOST}:${port} (profile ${profileId}, ${profile.entries.length} buttons)`);
  log(`deck guard: ${[...GUARDED_COMMANDS].join(", ")} need a second press of the same key within ${confirmMaxMs} ms of the first; a second press under ${confirmMinMs} ms is a bounce or double fire and does not confirm`);
  if (opts.spec) log(`deck spec "${opts.spec.name}": ${opts.spec.keys.length} key(s), Companion page ${opts.spec.companionPage}; no other key is mapped`);
  log(
    opts.show
      ? `deck ids: ${opts.show.items.length} rundown item key(s) and ${opts.show.sounds.length} sound key(s) from the loaded show's manifest`
      : "deck ids: no manifest given; the rundown and sound keys are PLACEHOLDERS (A1, sfx-1, sfx-2)",
  );

  return {
    port,
    press,
    close: async () => {
      guard.close();
      link.close();
      for (const c of wss.clients) c.terminate();
      await new Promise<void>((resolve) => {
        http.close(() => resolve());
        http.closeAllConnections();
      });
    },
  };
}

function parseButton(parts: string[]): CompanionButton | null {
  if (parts.length !== 3) return null;
  const [page, bank, key] = parts as [string, string, string];
  if (!/^\d+$/.test(page) || !/^\d+$/.test(bank)) return null;
  let k: string;
  try {
    k = decodeURIComponent(key);
  } catch {
    return null;
  }
  const parsed = CompanionButtonSchema.safeParse({ page: Number(page), bank: Number(bank), key: k });
  return parsed.success ? parsed.data : null;
}

function parseWsPress(text: string): CompanionButton | null {
  const t = text.trim();
  if (t.startsWith("{")) {
    try {
      const parsed = CompanionButtonSchema.safeParse(JSON.parse(t));
      return parsed.success ? parsed.data : null;
    } catch {
      return null;
    }
  }
  return parseButton(t.split("/"));
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

function arg(argv: string[], name: string): string | undefined {
  const i = argv.indexOf(`--${name}`);
  return i >= 0 ? argv[i + 1] : undefined;
}

/** The token from a file only the owner can read; never from argv or env. */
export function readTokenFile(path: string): string {
  const mode = statSync(path).mode & 0o777;
  if ((mode & 0o077) !== 0) {
    throw new Error(`token file ${path} is readable by group or others (mode ${mode.toString(8)}); chmod 600 it`);
  }
  const token = readFileSync(path, "utf8").trim();
  if (!token) throw new Error(`token file ${path} is empty`);
  return token;
}

async function main(argv: string[]): Promise<void> {
  const tokenFile = arg(argv, "token-file");
  if (!tokenFile) {
    console.error("companion bridge: --token-file <file> is required (the operator token, chmod 600)");
    process.exit(2);
  }
  const roleRaw = arg(argv, "role") ?? "operator";
  const role = RoleSchema.safeParse(roleRaw);
  if (!role.success || role.data === "render") {
    console.error(`companion bridge: --role ${roleRaw} is not a session role`);
    process.exit(2);
  }
  const port = Number(arg(argv, "port") ?? DEFAULT_BRIDGE_PORT);
  if (!Number.isInteger(port) || port < 0 || port > 65535) {
    console.error(`companion bridge: --port ${arg(argv, "port")} is not a port`);
    process.exit(2);
  }
  let token: string;
  let bindings: ControlBinding[] = [];
  let show: ShowCatalog | undefined;
  let spec: ResolvedDeck | undefined;
  let timing;
  try {
    timing = guardTimingFromEnv(process.env);
    token = readTokenFile(tokenFile);
    const pkg = arg(argv, "package");
    if (pkg) ({ bindings, show } = packageShow(pkg));
    const deckFile = arg(argv, "deck");
    if (deckFile) spec = resolveDeckSpec(readDeckSpec(deckFile), show);
  } catch (err) {
    console.error(`companion bridge: ${(err as Error).message}`);
    process.exit(2);
  }
  const bridge = await startCompanionBridge({
    port,
    cpUrl: arg(argv, "cp") ?? `ws://127.0.0.1:${DEFAULT_PORT}${WS_PATH}`,
    token,
    role: role.data,
    profileId: arg(argv, "profile") ?? "bridge",
    bindings,
    ...(show ? { show } : {}),
    ...(spec ? { spec } : {}),
    ...timing,
  });
  const stop = (): void => {
    void bridge.close().then(() => process.exit(0));
  };
  process.on("SIGINT", stop);
  process.on("SIGTERM", stop);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  main(process.argv.slice(2)).catch((err: unknown) => {
    console.error(`companion bridge: ${String(err)}`);
    process.exit(1);
  });
}
