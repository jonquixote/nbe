//! Twitch's chat, read without an account (SPEC v0.4.46 row 48, §16.14a).
//!
//! Twitch serves its chat over IRC in a WebSocket
//! (https://dev.twitch.tv/docs/chat/irc/). A nick `justinfan<digits>` with no
//! password may read, and never write: a convention as old as the service, and
//! not in its documents, so it may end some day. The board then says that the
//! chat is away, and the show goes on.

import WebSocket from "ws";
import type { ChatEvents, ChatRole, ChatSource } from "./chat.js";

export const TWITCH_CHAT = "wss://irc-ws.chat.twitch.tv:443";

/** A channel's name as Twitch has them. What is typed may be its address. */
export function twitchChannel(typed: string): string | null {
  const name = typed
    .trim()
    .replace(/^(https?:\/\/)?((www|m)\.)?twitch\.tv\//i, "")
    .replace(/^[@#]/, "")
    .replace(/[/?#].*$/, "")
    .toLowerCase();
  return /^[a-z0-9_]{1,25}$/.test(name) ? name : null;
}

export interface IrcLine {
  tags: Map<string, string>;
  nick: string;
  command: string;
  params: string[];
}

const ESCAPED: Record<string, string> = { ":": ";", s: " ", r: "\r", n: "\n", "\\": "\\" };

/** One line of IRC with its message tags (IRCv3); null for one that is none. */
export function parseLine(line: string): IrcLine | null {
  let at = 0;
  const word = (): string => {
    const end = line.indexOf(" ", at);
    const w = line.slice(at, end < 0 ? undefined : end);
    at = end < 0 ? line.length : end + 1;
    return w;
  };
  const tags = new Map<string, string>();
  if (line.startsWith("@")) {
    for (const pair of word().slice(1).split(";")) {
      const eq = pair.indexOf("=");
      const value = eq < 0 ? "" : pair.slice(eq + 1);
      tags.set(eq < 0 ? pair : pair.slice(0, eq), value.replace(/\\(.?)/g, (_, c: string) => ESCAPED[c] ?? c));
    }
  }
  const nick = line[at] === ":" ? (word().slice(1).split("!")[0] ?? "") : "";
  const command = word();
  const params: string[] = [];
  while (at < line.length) {
    if (line[at] === ":") {
      params.push(line.slice(at + 1));
      break;
    }
    params.push(word());
  }
  return /^([A-Z]+|\d{3})$/.test(command) ? { tags, nick, command, params } : null;
}

/** The most that says who somebody is, of the badges they wear. */
function roleOf(badges: string): ChatRole | undefined {
  const worn = new Set(badges.split(",").map((b) => b.split("/")[0]));
  if (worn.has("broadcaster")) return "host";
  if (worn.has("moderator")) return "moderator";
  if (worn.has("vip")) return "vip";
  return worn.has("subscriber") || worn.has("founder") ? "member" : undefined;
}

export interface TwitchTimes {
  /** Twitch says nothing at all to a JOIN of a channel it does not have. */
  joinMs: number;
  /** Asked for a sign of life after this much silence, and given up as long after. */
  quietMs: number;
  /** The first wait before another try; each is twice the last, to `mostMs`. */
  againMs: number;
  mostMs: number;
}

const TIMES: TwitchTimes = { joinMs: 10_000, quietMs: 60_000, againMs: 1_000, mostMs: 30_000 };

export class TwitchChat implements ChatSource {
  private ws: WebSocket | null = null;
  private timer: NodeJS.Timeout | null = null;
  private life: NodeJS.Timeout | null = null;
  private tries = 0;
  private closed = false;

  constructor(
    readonly channel: string,
    private readonly on: ChatEvents,
    private readonly url: string = TWITCH_CHAT,
    private readonly times: TwitchTimes = TIMES,
  ) {
    this.open();
  }

  close(): void {
    this.closed = true;
    this.drop();
  }

  private open(): void {
    // A line is 512 bytes and its tags 8 KiB; a frame has a few of them.
    const ws = new WebSocket(this.url, { handshakeTimeout: this.times.joinMs, maxPayload: 1 << 20 });
    this.ws = ws;
    ws.on("open", () => {
      if (ws !== this.ws) return;
      ws.send("CAP REQ :twitch.tv/tags twitch.tv/commands\r\n");
      ws.send(`NICK justinfan${10_000 + Math.floor(Math.random() * 80_000)}\r\n`);
      ws.send(`JOIN #${this.channel}\r\n`);
      this.timer = setTimeout(() => {
        // It is asked again: a channel can be made, or renamed, meanwhile.
        this.lost("Twitch has no channel by that name");
      }, this.times.joinMs);
      this.heard();
    });
    ws.on("message", (raw) => {
      if (ws !== this.ws) return;
      this.heard();
      for (const line of String(raw).split("\r\n")) {
        const said = parseLine(line);
        if (said !== null && ws === this.ws) this.take(said);
      }
    });
    // An error is always followed by the close.
    ws.on("error", () => {});
    ws.on("close", () => {
      if (ws === this.ws) this.lost("Twitch's chat cannot be reached");
    });
  }

  private take({ tags, nick, command, params }: IrcLine): void {
    switch (command) {
      case "PING":
        this.ws?.send(`PONG :${params[0] ?? "tmi.twitch.tv"}\r\n`);
        return;
      case "RECONNECT":
        this.lost(null);
        return;
      case "ROOMSTATE":
        // Said again whenever the channel's settings change.
        if (this.timer === null) return;
        clearTimeout(this.timer);
        this.timer = null;
        this.tries = 0;
        this.on.state("open");
        return;
      case "NOTICE": {
        const id = tags.get("msg-id") ?? "";
        if (id === "msg_channel_suspended") this.lost("Twitch has suspended that channel");
        // `*`: said to the connection, not to a channel.
        else if (params[0] === "*") this.lost("Twitch does not let its chat be read");
        return;
      }
      case "PRIVMSG": {
        const [id, author] = [tags.get("id"), tags.get("user-id") || nick];
        if (id === undefined || id === "") return;
        // `/me waves` comes as an ACTION.
        const text = (params[1] ?? "").replace(/^\u0001ACTION (.*?)\u0001?$/s, "$1");
        const role = roleOf(tags.get("badges") ?? "");
        const bits = Number(tags.get("bits") ?? 0);
        // As Twitch writes it: a name in letters of its own has the login beside it.
        const shown = tags.get("display-name") || nick;
        this.on.message({ id, author, name: shown.toLowerCase() === nick.toLowerCase() ? shown : `${shown} (${nick})`, text, ...(role && { role }), ...(bits > 0 && { paid: bits === 1 ? "1 bit" : `${bits} bits` }) });
        return;
      }
      case "CLEARMSG":
        if (tags.get("target-msg-id")) this.on.gone({ message: tags.get("target-msg-id")! });
        return;
      case "CLEARCHAT":
        // With a name it is one person's messages; with none, everybody's.
        this.on.gone(params.length > 1 ? { author: tags.get("target-user-id") || params[1]! } : "all");
        return;
    }
  }

  /** Something came: a connection that has gone quiet is asked, then given up. */
  private heard(): void {
    if (this.life !== null) clearTimeout(this.life);
    this.life = setTimeout(() => {
      this.ws?.send("PING :nbe\r\n");
      this.life = setTimeout(() => this.lost("Twitch's chat cannot be reached"), this.times.quietMs);
    }, this.times.quietMs);
  }

  /** Begin again; at once and unsaid when Twitch asked for it (`why` null). */
  private lost(why: string | null): void {
    this.drop();
    if (why !== null) this.on.state("away", why);
    // Who is told of it may leave.
    if (this.closed) return;
    const wait = why === null ? 0 : Math.min(this.times.mostMs, this.times.againMs * 2 ** this.tries);
    this.tries += 1;
    // Not all of a street's boards at the same moment.
    this.timer = setTimeout(() => this.open(), wait * (0.75 + Math.random() / 2));
  }

  private drop(): void {
    for (const t of [this.timer, this.life]) if (t !== null) clearTimeout(t);
    this.timer = this.life = null;
    const ws = this.ws;
    this.ws = null;
    ws?.terminate();
  }
}
