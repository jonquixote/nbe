//! Index entry (Prompt 02): boots the server from env config.

import { createControlPlaneServer } from "./server.js";
import { AuditLog } from "./audit.js";
import { ControlPlaneState } from "./state.js";
import { isUnderTemp, StatePersistence } from "./persistence.js";
import { DEFAULT_PORT, RoleSchema, type Role } from "./protocol.js";
import { parseListen, whepConfig } from "./whep.js";
import { mediaApi } from "./guest-calls.js";
import { guestPortalConfig } from "./guest-portal.js";
import { join, resolve } from "node:path";
import { homedir } from "node:os";
import { Chat } from "./chat.js";
import { News } from "./news.js";
import { StreamPlaces } from "./stream-places.js";

async function main(): Promise<void> {
  const tokensRaw = process.env.NBE_TOKENS;
  if (!tokensRaw) {
    console.error("NBE_TOKENS env required: JSON map of token -> role");
    process.exit(1);
  }
  const rawTokens = JSON.parse(tokensRaw) as Record<string, unknown>;
  const tokens: Record<string, Role> = {};
  for (const [token, role] of Object.entries(rawTokens)) {
    const parsed = RoleSchema.safeParse(role);
    if (!parsed.success) {
      console.error(`NBE_TOKENS: "${String(role)}" is not a valid role`);
      process.exit(1);
    }
    tokens[token] = parsed.data;
  }

  // SPEC §10.7.1: refuse to start unaudited.
  const audit = new AuditLog(process.env.NBE_AUDIT_LOG);
  try {
    audit.assertConfigured();
  } catch (e) {
    console.error(String(e instanceof Error ? e.message : e));
    process.exit(1);
  }

  const state = new ControlPlaneState();
  // Review4 step 4: the journal lives where a reboot does not clear it.
  // The OS temp directory is refused (the default used to be there), unless
  // a test says otherwise (NBE_ALLOW_TEMP_STATE=1).
  const stateDir = resolve(process.env.NBE_STATE_DIR ?? join(homedir(), "Library", "Application Support", "nbe"));
  if (isUnderTemp(stateDir) && process.env.NBE_ALLOW_TEMP_STATE !== "1") {
    console.error(
      `refusing to keep the control plane's journal under the OS temp directory (${stateDir}); set NBE_STATE_DIR to a durable directory`,
    );
    process.exit(1);
  }
  const stateFile = join(stateDir, "control-plane-state.json");
  const persistence = new StatePersistence(state, stateFile);
  if (persistence.restore()) {
    console.log(
      "recovered prior control-plane state version",
      state.stateVersion,
      persistence.restoredFrom === "previous" ? "(from the previous journal: the newest did not verify)" : "",
    );
  }

  const server = await createControlPlaneServer({
    // v0.4.46 row 42: where START STREAM goes, as set on the board; the
    // operator's key file (v0.4.45 row 6) is one of them.
    streamPlaces: new StreamPlaces(
      process.env.NBE_STREAM_PLACES_FILE ?? join(stateDir, "stream-places.json"),
      process.env.NBE_STREAM_URL_FILE ?? null,
      (m) => console.warn(m),
    ),
    // v0.4.46 row 48: what the viewers write, of the channel set on the board.
    chat: new Chat(process.env.NBE_CHAT_FILE ?? join(stateDir, "chat.json"), undefined, (m) => console.warn(m)),
    // v0.4.46 row 71: the news feeds of the ticker.
    news: new News(process.env.NBE_NEWS_FILE ?? join(stateDir, "news.json"), undefined, undefined, (m) => console.warn(m)),
    // AC-5: a show's dropped-frame record, written to the run folder.
    showRecordDir: process.env.NBE_SHOW_RECORD_DIR ?? join(stateDir, "shows"),
    // v0.4.46 row 36: the files the operator puts into a show.
    mediaDir: process.env.NBE_MEDIA_DIR ?? join(stateDir, "media"),
    port: Number(process.env.NBE_PORT ?? DEFAULT_PORT),
    host: process.env.NBE_HOST ?? "127.0.0.1",
    auth: { tokens },
    audit,
    state,
    persistence,
    // Review4 step 7b: a restored journal makes this a restarted control
    // plane, which waits for the engine's hello and adopts a running show.
    ...(() => {
      const journal = persistence.restoredJournal();
      return journal === null ? {} : { restart: { journal } };
    })(),
    // Review4 case C without a journal: the first engine's hello is awaited
    // too, so a running show is never stopped by a control plane that cannot
    // know it.
    awaitFirstHello: {},
    // SPEC §7.15: the control plane is the side that knows BOTH the package
    // and the running engine, so it is the side that refuses. It reads the
    // same variable the engine does, because a control plane that guessed the
    // engine's rate would be guessing at exactly the thing this rule exists to
    // stop being guessed.
    houseRate: parseHouseRate(process.env.NBE_HOUSE_RATE),
    // SPEC §9.6.4 (v0.4.42 row 5): the program over WHEP, and the LAN's way
    // in to it (off unless asked for).
    whep: whepConfig(process.env),
    ...(() => {
      const listen = parseListen(process.env.NBE_WHEP_LISTEN);
      return listen === null ? {} : { whepListen: listen };
    })(),
    // v0.4.46 row 81: where a dropped guest's call is ended.
    mediaApi: mediaApi(process.env, (m) => console.warn(m)),
    // v0.4.46 row 19: the guest portal, on its own listener.
    guestPortal: guestPortalConfig(process.env),
    ...(() => {
      const listen = parseListen(process.env.NBE_GUEST_LISTEN);
      return listen === null ? {} : { guestListen: listen };
    })(),
  });

  closeOnSignals(server);
  console.log(`nbe control plane listening on ws://${process.env.NBE_HOST ?? "127.0.0.1"}:${server.port}/nbe/v0.3`);
  if (server.whepPort !== undefined) {
    console.log(`nbe control plane: WHEP only, on ${process.env.NBE_WHEP_LISTEN} (port ${server.whepPort})`);
  }
  if (server.guestPort !== undefined) {
    console.log(`nbe control plane: the guest portal, on ${process.env.NBE_GUEST_LISTEN} (port ${server.guestPort})`);
  }
}


/** How long a signalled control plane waits for its own close before it exits anyway. */
export const SIGNAL_CLOSE_MS = 4000;

/**
 * `scripts/nbe down` (and Ctrl-C) stop the control plane with a signal. With
 * no handler Node exits on the spot: `close()` never ran, so a running show's
 * record kept its running copy, `ended: null`, read afterwards as NOT proven
 * with no end (the gap named on 2026-12-19). On SIGTERM or SIGINT the control
 * plane now closes itself, which ends the record (`cp-shutdown`), and exits 0;
 * a close that has not finished in `SIGNAL_CLOSE_MS` exits 1. A second signal
 * while closing changes nothing.
 */
export function closeOnSignals(
  server: { close(): Promise<void> },
  proc: Pick<NodeJS.Process, "on"> = process,
  exit: (code: number) => void = (code) => process.exit(code),
  log: (line: string) => void = (line) => console.log(line),
): void {
  let closing = false;
  const onSignal = (signal: string) => {
    if (closing) return;
    closing = true;
    log(`nbe control plane: ${signal}, closing (a running show's record is ended)`);
    const timer = setTimeout(() => {
      log(`nbe control plane: close did not finish in ${SIGNAL_CLOSE_MS} ms; exiting`);
      exit(1);
    }, SIGNAL_CLOSE_MS);
    timer.unref?.();
    server.close().then(
      () => {
        clearTimeout(timer);
        exit(0);
      },
      (e: unknown) => {
        clearTimeout(timer);
        log(`nbe control plane: close failed: ${String(e)}`);
        exit(1);
      },
    );
  };
  proc.on("SIGTERM", () => onSignal("SIGTERM"));
  proc.on("SIGINT", () => onSignal("SIGINT"));
}

/**
 * SPEC §7.15. Mirrors the engine's `.parse().ok().unwrap_or(30)` exactly.
 *
 * `Number(env ?? 30)` produced `NaN` for any non-numeric value, and every
 * comparison against NaN is false — so `NBE_HOUSE_RATE="abc"` did not fall
 * back to 30, it made `declared !== engineRate` true for EVERY package and
 * rejected all of them, including a matching 30 fps one, with "runs at NaN
 * fps". A one-character misconfiguration was a total outage.
 *
 * `Number.parseInt` is NOT that mirror either: it stops at the first
 * non-digit, so `"60abc"` yields 60 here and 30 in the engine — the two sides
 * would disagree about the rate they exist to reconcile. Rust's
 * `u32::from_str` accepts an optional `+` and digits, nothing else, so that is
 * the grammar checked here.
 *
 * The mirror is exact, including where it is unhelpful: `NBE_HOUSE_RATE="0"`
 * parses, so both sides run at 0 and reject every package. That is a shared
 * hazard, not a divergence — narrowing it here would put the two mirrors out
 * of step, which is the failure this function exists to prevent.
 */
export function parseHouseRate(raw: string | undefined): number {
  if (raw === undefined || !/^\+?\d+$/.test(raw)) return 30;
  const n = Number(raw);
  return Number.isSafeInteger(n) && n <= 0xffffffff ? n : 30;
}

if (import.meta.url === `file://${process.argv[1]}`) {
  void main();
}
