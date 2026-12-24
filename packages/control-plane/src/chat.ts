//! What the viewers write, on the board (SPEC v0.4.46 row 48, §16.14a).
//!
//! Each place the stream goes to has a chat of its own; the operator reads one
//! list. What people write is theirs: it is held in memory while the board
//! may show it, and goes to no log and no file. What a moderator takes away on
//! the platform is taken away here.

import { chmodSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { CpError, PROTOCOL_VERSION } from "./protocol.js";
import { TwitchChat, twitchChannel } from "./twitch-chat.js";
import { YouTubeChat, youTubeChannel } from "./youtube-chat.js";

export const CHAT_PLACES = ["youtube", "twitch"] as const;
export type ChatPlace = (typeof CHAT_PLACES)[number];
export type ChatRole = "host" | "moderator" | "vip" | "member";
export type ChatState = "joining" | "open" | "away";

/** As the board has it. */
export interface ChatMessage {
  id: string;
  /** Its place among the messages and what was taken away: later is higher. */
  n: number;
  place: ChatPlace;
  /** Who wrote it, by the platform's id: `gone` can name them. */
  author: string;
  name: string;
  text: string;
  role?: ChatRole;
  /** What the viewer paid to say it, as the platform writes it. */
  paid?: string;
}

export interface ChatRoom {
  place: ChatPlace;
  channel: string;
  state: ChatState;
  /** Why it is not `open`, in the operator's words. */
  why?: string;
}

/**
 * Taken away by a moderator: the message, or every message of the author, or
 * of the place (`twitch:*`), that came before it. The board may have one that
 * is held here no more, because it is on the air.
 */
export interface ChatGone {
  key: string;
  n: number;
}

/**
 * `fresh`: forget the list, `add` is all of it. `gone` then has the last ones
 * again, for a board that was not told of them.
 */
export interface ChatFrame {
  v: string;
  kind: "chat";
  fresh: boolean;
  rooms: ChatRoom[];
  /** YouTube's key is kept here: it need not be given again. */
  keyed: boolean;
  add: ChatMessage[];
  gone: ChatGone[];
}

/** What a platform's reader tells. `author` is the platform's own id of them. */
export interface ChatEvents {
  message(m: Omit<ChatMessage, "place" | "n">): void;
  gone(what: { message: string } | { author: string } | "all"): void;
  state(state: ChatState, why?: string): void;
}

export interface ChatSource {
  close(): void;
  /** The show's stream has begun, and with it perhaps the chat. */
  look?(): void;
}

/** Whose chat a place's is. YouTube's is read with a key: it is told to nobody. */
interface Whose {
  channel: string;
  key?: string;
}

export type ChatOpen = (place: ChatPlace, whose: Whose, on: ChatEvents) => ChatSource;

const CHANNEL: Record<ChatPlace, { of(typed: string): string | null; not: string }> = {
  youtube: { of: youTubeChannel, not: "that is not a YouTube channel: its name begins with @, or give the address of the channel or of the stream" },
  twitch: { of: twitchChannel, not: "that is not a Twitch channel: its name is what follows twitch.tv/ in its address" },
};

/** As many as a board can show at its tallest, and some to come back to. */
export const CHAT_HELD = 200;
/** What was taken away is told again to a board that comes back. */
const GONE_HELD = 500;
/** A message is taken once, also when it has been taken away since. */
const KNOWN = 2000;
/** A busy chat is read in handfuls: a frame for each message would be a flood. */
const GATHER_MS = 200;
const TEXT_MOST = 500;
const NAME_MOST = 50;
const PAID_MOST = 20;

/**
 * One line of plain words. Marks that turn the direction of what follows are
 * taken out: on the board and on the air they would turn the rest around.
 */
function plain(s: string, most: number): string {
  const one = s.replace(/[\u0000-\u001f\u007f-\u009f\u200e\u200f\u2028\u2029\u202a-\u202e\u2066-\u2069]+/g, " ").replace(/\s+/g, " ").trim();
  return Array.from(one).slice(0, most).join("");
}

interface Room extends ChatRoom {
  source: ChatSource;
  /** It has been open: when it opens again there was a gap. */
  opened: boolean;
}

export class Chat {
  private rooms = new Map<ChatPlace, Room>();
  /** YouTube's key, kept also while its chat is not read. */
  private key: string | undefined;
  private held: ChatMessage[] = [];
  private add: ChatMessage[] = [];
  private gone: ChatGone[] = [];
  private lately: ChatGone[] = [];
  private known = new Set<string>();
  private fresh = false;
  private last = 0;
  private timer: NodeJS.Timeout | null = null;
  private push: (frame: ChatFrame) => void = () => {};

  /** `file`: where the channels and the key are kept; null keeps them for this run alone. */
  constructor(
    private readonly file: string | null,
    private readonly open: ChatOpen = (place, { channel, key }, on) =>
      place === "youtube" ? new YouTubeChat(channel, key ?? "", on) : new TwitchChat(channel, on),
    private readonly warn: (m: string) => void = () => {},
  ) {
    for (const [place, channel] of this.read()) {
      if (place !== "youtube" || this.key !== undefined) this.join(place, channel);
    }
  }

  /** Who is told. */
  to(push: (frame: ChatFrame) => void): void {
    this.push = push;
  }

  /** Everything there is, for one that begins to listen. */
  whole(): ChatFrame {
    // What waits to be told is part of it, and is told to the others in its time.
    return { v: PROTOCOL_VERSION, kind: "chat", fresh: true, rooms: this.view(), keyed: this.key !== undefined, add: [...this.held], gone: [...this.lately] };
  }

  view(): ChatRoom[] {
    const rooms = CHAT_PLACES.flatMap((p) => this.rooms.get(p) ?? []);
    return rooms.map(({ place, channel, state, why }) => ({ place, channel, state, ...(why !== undefined && { why }) }));
  }

  /**
   * An empty `channel` leaves the chat, and an empty `key` forgets it; without
   * one the key there is stays. Kept before it returns.
   */
  set(place: ChatPlace, typed: string, given?: string): void {
    const channel = typed.trim() === "" ? null : CHANNEL[place].of(typed);
    if (channel === null && typed.trim() !== "") throw new CpError("E_BAD_PAYLOAD", CHANNEL[place].not);
    if (given !== undefined && place !== "youtube") throw new CpError("E_BAD_PAYLOAD", "only YouTube's chat takes a key");
    const key = place !== "youtube" || given === undefined ? this.key : given.trim() || undefined;
    if (place === "youtube" && channel !== null && key === undefined) {
      throw new CpError("E_BAD_PAYLOAD", "YouTube's chat is read with a key of your own");
    }
    if (channel === (this.rooms.get(place)?.channel ?? null) && key === this.key) return;
    const channels = new Map([...this.rooms.values()].map((r) => [r.place, r.channel]));
    if (channel === null) channels.delete(place);
    else channels.set(place, channel);
    this.write(channels, key);
    this.key = key;
    this.leave(place);
    if (channel !== null) this.join(place, channel);
    this.soon();
  }

  /** The show's stream has begun: a chat that comes with it is looked for now. */
  streamBegan(): void {
    for (const r of this.rooms.values()) r.source.look?.();
  }

  close(): void {
    if (this.timer !== null) clearTimeout(this.timer);
    this.timer = null;
    for (const r of this.rooms.values()) r.source.close();
    this.rooms.clear();
  }

  private join(place: ChatPlace, channel: string): void {
    // A reader that was left may still have a word to say: it has no room.
    const mine = (): Room | undefined => {
      const r = this.rooms.get(place);
      return r === room ? r : undefined;
    };
    const room: Room = { place, channel, state: "joining", source: { close: () => {} }, opened: false };
    this.rooms.set(place, room);
    room.source = this.open(place, { channel, ...(place === "youtube" && this.key !== undefined && { key: this.key }) }, {
      message: (m) => {
        if (mine() === undefined) return;
        const [id, name, text] = [`${place}:${m.id}`, plain(m.name, NAME_MOST), plain(m.text, TEXT_MOST)];
        if (name === "" || text === "" || this.known.has(id)) return;
        this.known.add(id);
        if (this.known.size > KNOWN) this.known.delete(this.known.values().next().value!);
        const one: ChatMessage = { id, n: this.next(), place, author: `${place}:@${m.author}`, name, text, ...(m.role && { role: m.role }), ...(m.paid && { paid: plain(m.paid, PAID_MOST) }) };
        this.held.push(one);
        this.add.push(one);
        if (this.held.length > CHAT_HELD) this.held.splice(0, this.held.length - CHAT_HELD);
        if (this.add.length > CHAT_HELD) this.add.splice(0, this.add.length - CHAT_HELD);
        this.soon();
      },
      gone: (what) => {
        if (mine() === undefined) return;
        this.take(what === "all" ? `${place}:*` : "author" in what ? `${place}:@${what.author}` : `${place}:${what.message}`);
      },
      state: (state, why) => {
        const r = mine();
        if (r === undefined) return;
        r.state = state;
        if (state === "open") {
          // What moderators took away while this was not listening is not
          // known: what was said before cannot be offered for the air.
          if (r.opened) this.forget(place);
          r.opened = true;
        }
        if (why === undefined) delete r.why;
        else r.why = why;
        this.soon();
      },
    });
  }

  private leave(place: ChatPlace): void {
    this.rooms.get(place)?.source.close();
    this.rooms.delete(place);
    this.forget(place);
  }

  /**
   * The list without a place's messages. What is on the air stays there. One
   * that stood until now may be told again by a place that begins with what
   * was said lately; one that was taken away may not.
   */
  private forget(place: ChatPlace): void {
    for (const h of this.held) if (h.place === place) this.known.delete(h.id);
    this.held = this.held.filter((h) => h.place !== place);
    this.fresh = true;
    this.soon();
  }

  /** Told also when it is held no more: the board may have it on the air. */
  private take(key: string): void {
    const stays = (h: ChatMessage): boolean => h.id !== key && h.author !== key && `${h.place}:*` !== key;
    this.held = this.held.filter(stays);
    this.add = this.add.filter(stays);
    const one = { key, n: this.next() };
    this.gone.push(one);
    this.lately = [...this.lately, one].slice(-GONE_HELD);
    this.soon();
  }

  /** Always higher, also than before this program was started again. */
  private next(): number {
    return (this.last = Math.max(this.last + 1, Date.now()));
  }

  private soon(): void {
    this.timer ??= setTimeout(() => {
      this.timer = null;
      const frame: ChatFrame = this.fresh ? this.whole()
        : { v: PROTOCOL_VERSION, kind: "chat", fresh: false, rooms: this.view(), keyed: this.key !== undefined, add: this.add, gone: this.gone };
      this.fresh = false;
      this.add = [];
      this.gone = [];
      this.push(frame);
    }, GATHER_MS);
  }

  private read(): Array<[ChatPlace, string]> {
    if (this.file === null) return [];
    try {
      const all = JSON.parse(readFileSync(this.file, "utf8")) as Record<string, unknown>;
      if (typeof all["youtubeKey"] === "string") this.key = all["youtubeKey"];
      return CHAT_PLACES.flatMap((p) => {
        const channel = typeof all[p] === "string" ? CHANNEL[p].of(all[p] as string) : null;
        return channel === null ? [] : [[p, channel] as [ChatPlace, string]];
      });
    } catch (e) {
      if ((e as NodeJS.ErrnoException).code !== "ENOENT") this.warn("the chat's channel could not be read. Set it again on the board");
      return [];
    }
  }

  private write(channels: Map<ChatPlace, string>, key: string | undefined): void {
    if (this.file === null) return;
    const next = `${this.file}.new`;
    try {
      mkdirSync(dirname(this.file), { recursive: true, mode: 0o700 });
      writeFileSync(next, JSON.stringify({ ...Object.fromEntries(channels), ...(key !== undefined && { youtubeKey: key }) }), { mode: 0o600 });
      chmodSync(next, 0o600);
      renameSync(next, this.file);
    } catch (e) {
      throw new CpError("E_DISK", `the chat's channel could not be kept (${(e as NodeJS.ErrnoException).code ?? "error"})`);
    }
  }
}
