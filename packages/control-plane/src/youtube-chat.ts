//! YouTube's chat, read with a key of the operator's own (SPEC v0.4.46 row 48,
//! §16.14a).
//!
//! YouTube has no chat for a reader without a key. A key of the Data API is
//! enough for the chat of a public stream
//! (https://developers.google.com/youtube/v3/live/docs/liveChatMessages/streamList):
//! no sign-in, and nothing can be written with it. A key has 10,000 units a
//! day; every request for the chat costs 5 and lasts about ten seconds, which
//! is five and a half hours of chat.
//!
//! A chat belongs to one stream, so the stream is looked for first, among the
//! channel's newest videos. Until there is one the chat waits, and says so.

import type { ChatEvents, ChatRole, ChatSource } from "./chat.js";

export const YOUTUBE_API = "https://youtube.googleapis.com/youtube/v3";

/** `@name`, `UC…` or `youtu.be/…` (one stream), of what is typed or of its address. */
export function youTubeChannel(typed: string): string | null {
  const at = typed.trim().replace(/^https?:\/\//i, "").replace(/^((www|m|studio)\.)?youtube\.com(\/|$)/i, "");
  const [path = "", query = ""] = at.split("?");
  const parts = path.split("/").filter(Boolean);
  const video = /^(www\.)?youtu\.be$/i.test(parts[0] ?? "") || ["live", "video", "shorts"].includes(parts[0] ?? "") ? parts[1]
    : parts[0] === "watch" ? new URLSearchParams(query.split("#")[0]).get("v") : undefined;
  if (video !== undefined) return video !== null && /^[\w-]{11}$/.test(video) ? `youtu.be/${video}` : null;
  const name = (parts[0] === "channel" ? parts[1] : parts[0]) ?? "";
  if (/^UC[\w-]{22}$/.test(name)) return name;
  if (parts[0] === "channel" || (parts.length > 1 && !name.startsWith("@"))) return null;
  const handle = decoded(name).replace(/^@/, "");
  return /^[\p{L}\p{M}\p{N}_.·-]{3,30}$/u.test(handle) ? `@${handle}` : null;
}

function decoded(s: string): string {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

/** The objects of a list as they come in, or the one there is. */
export class Objects {
  private text = "";
  private at = 0;
  private from = -1;
  private depth = 0;
  private quoted = false;

  /** `most`: one object is never longer. */
  constructor(private readonly most = 8 << 20) {}

  push(more: string): unknown[] {
    this.text += more;
    const whole: unknown[] = [];
    for (; this.at < this.text.length; this.at += 1) {
      const c = this.text[this.at];
      if (this.quoted) {
        if (c === "\\") this.at += 1;
        else if (c === '"') this.quoted = false;
      } else if (c === '"') this.quoted = true;
      else if (c === "{") {
        if (this.depth === 0) this.from = this.at;
        this.depth += 1;
      } else if (c === "}" && this.depth > 0) {
        this.depth -= 1;
        if (this.depth === 0) {
          whole.push(JSON.parse(this.text.slice(this.from, this.at + 1)));
          this.from = -1;
        }
      }
    }
    // What is behind is let go of; an escape may reach past what has come.
    const keep = this.from < 0 ? Math.min(this.at, this.text.length) : this.from;
    this.text = this.text.slice(keep);
    this.at -= keep;
    if (this.from >= 0) this.from = 0;
    if (this.text.length > this.most) throw new Error("too long");
    return whole;
  }
}

/** Why the chat is not read. `wait`: how long until it is tried again. */
class Away extends Error {
  constructor(
    readonly why: string,
    readonly wait: "soon" | "later" | "muchLater" = "soon",
  ) {
    super(why);
  }
}
/** The stream's chat is over, or no longer there: another stream is looked for. */
class Over extends Error {}

const UNREACHED = "YouTube's chat cannot be reached";

/** YouTube's refusal in the operator's words. What it said is not repeated: it may name the key's project. */
function refusal(status: number, body: unknown): Error {
  const e = (body as { error?: { errors?: Array<{ reason?: string }>; details?: Array<{ reason?: string }> } } | null)?.error;
  const reasons = new Set([...(e?.errors ?? []), ...(e?.details ?? [])].map((r) => r.reason));
  const any = (...of: string[]): boolean => of.some((r) => reasons.has(r));
  if (any("liveChatEnded", "liveChatNotFound", "videoNotFound", "playlistNotFound")) return new Over();
  if (any("liveChatDisabled")) return new Away("Your stream has its chat switched off", "later");
  if (any("API_KEY_INVALID", "keyInvalid", "keyExpired")) return new Away("YouTube does not know that key", "later");
  if (any("SERVICE_DISABLED", "accessNotConfigured")) return new Away("That key's project does not have the YouTube Data API v3 switched on", "later");
  if (any("quotaExceeded", "dailyLimitExceeded")) return new Away("That key has read all the chat YouTube gives it in a day", "muchLater");
  if (any("rateLimitExceeded", "userRateLimitExceeded") || status === 429) return new Away("YouTube wants the chat read more slowly", "later");
  if (status === 401 || status === 403) return new Away("YouTube does not let that key read this chat", "later");
  return new Away(UNREACHED);
}

export interface YouTubeTimes {
  /** Between two looks for a stream: at first, and at most. */
  lookMs: number;
  lookMostMs: number;
  /** A search costs more than a look, and there are 100 a day. */
  searchMs: number;
  /** Between two requests for the chat, at least. */
  paceMs: number;
  /** A request that says nothing for this long is given up. */
  quietMs: number;
  /** Until it is tried again: at first (each is twice the last), and by why. */
  againMs: number;
  laterMs: number;
  muchLaterMs: number;
  /** A gap shorter than this is not said, and nothing was missed in it. */
  gapMs: number;
}

const TIMES: YouTubeTimes = {
  lookMs: 10_000, lookMostMs: 60_000, searchMs: 600_000, paceMs: 8_000, quietMs: 45_000,
  againMs: 2_000, laterMs: 60_000, muchLaterMs: 900_000, gapMs: 20_000,
};

interface Answer {
  nextPageToken?: string;
  offlineAt?: string;
  pollingIntervalMillis?: number;
  items?: Item[];
}
interface Item {
  id?: string;
  snippet?: {
    type?: string;
    displayMessage?: string;
    textMessageDetails?: { messageText?: string };
    superChatDetails?: { amountDisplayString?: string; userComment?: string };
    superStickerDetails?: { amountDisplayString?: string; superStickerMetadata?: { altText?: string } };
    memberMilestoneChatDetails?: { userComment?: string };
    messageDeletedDetails?: { deletedMessageId?: string };
    userBannedDetails?: { bannedUserDetails?: { channelId?: string } };
  };
  authorDetails?: { channelId?: string; displayName?: string; isChatOwner?: boolean; isChatModerator?: boolean; isChatSponsor?: boolean };
}

export class YouTubeChat implements ChatSource {
  private readonly ended = new AbortController();
  private wake: (() => void) | null = null;
  private looks = 0;
  /** Told to look since the last look began: the next one waits for nothing. */
  private told = false;
  private searched = -Infinity;
  private uploads: string | null = null;

  constructor(
    readonly channel: string,
    private readonly key: string,
    private readonly on: ChatEvents,
    private readonly api: string = YOUTUBE_API,
    private readonly times: YouTubeTimes = TIMES,
  ) {
    void this.run();
  }

  close(): void {
    this.ended.abort();
    this.wake?.();
  }

  /** The show's stream has begun: the chat it brings is looked for at once. */
  look(): void {
    this.looks = 0;
    this.searched = -Infinity;
    this.told = true;
    this.wake?.();
  }

  private get closed(): boolean {
    return this.ended.signal.aborted;
  }

  private async run(): Promise<void> {
    let tries = 0;
    while (!this.closed) {
      try {
        this.told = false;
        const chat = await this.find();
        if (chat === null) {
          this.tell("joining", "Waits for your stream to begin on YouTube");
          await this.rest(Math.min(this.times.lookMostMs, this.times.lookMs * 1.3 ** this.looks++));
        } else await this.read(chat, () => (tries = 0));
      } catch (e) {
        if (this.closed) return;
        if (e instanceof Over) {
          this.looks = 0;
          await this.rest(this.times.lookMs);
          continue;
        }
        const { why, wait } = e instanceof Away ? e : new Away(UNREACHED);
        this.tell("away", why);
        const soon = Math.min(this.times.laterMs, this.times.againMs * 2 ** tries++);
        await this.rest({ soon, later: this.times.laterMs, muchLater: this.times.muchLaterMs }[wait]);
      }
    }
  }

  private tell(state: "joining" | "open" | "away", why?: string): void {
    if (!this.closed) this.on.state(state, why);
  }

  /** The chat of the channel's stream; null when none is on the air. */
  private async find(): Promise<string | null> {
    const one = /^youtu\.be\/(.+)$/.exec(this.channel)?.[1];
    if (one !== undefined) return this.chatOf([one]);
    if (this.uploads === null) {
      const by = this.channel.startsWith("@") ? { forHandle: this.channel } : { id: this.channel };
      const found = (await this.get("channels", { part: "contentDetails", ...by })) as { items?: Array<{ contentDetails?: { relatedPlaylists?: { uploads?: string } } }> };
      const uploads = found.items?.[0]?.contentDetails?.relatedPlaylists?.uploads;
      if (uploads === undefined) throw new Away("YouTube has no channel by that name", "later");
      this.uploads = uploads;
    }
    const newest = await this.get("playlistItems", { part: "contentDetails", playlistId: this.uploads, maxResults: "15" }).catch((e: unknown) => {
      // A channel without a video has no such list.
      if (e instanceof Over) return { items: [] };
      throw e;
    }) as { items?: Array<{ contentDetails?: { videoId?: string } }> };
    const videos = (newest.items ?? []).flatMap((i) => i.contentDetails?.videoId ?? []);
    const chat = videos.length > 0 ? await this.chatOf(videos) : null;
    if (chat !== null || performance.now() - this.searched < this.times.searchMs) return chat;
    this.searched = performance.now();
    // The list of a channel begins with `UU` where the channel's id has `UC`.
    // Searches are counted apart: one that is refused leaves the looks.
    const live = (await this.get("search", { part: "id", channelId: this.uploads.replace(/^UU/, "UC"), eventType: "live", type: "video" }).catch(() => ({}))) as {
      items?: Array<{ id?: { videoId?: string } }>;
    };
    const found = (live.items ?? []).flatMap((i) => i.id?.videoId ?? []);
    return found.length > 0 ? this.chatOf(found) : null;
  }

  private async chatOf(videos: string[]): Promise<string | null> {
    const of = (await this.get("videos", { part: "liveStreamingDetails", id: videos.join(",") })) as {
      items?: Array<{ liveStreamingDetails?: { activeLiveChatId?: string; actualStartTime?: string; actualEndTime?: string } }>;
    };
    const chats = (of.items ?? []).flatMap((v) => v.liveStreamingDetails ?? []).filter((d) => d.activeLiveChatId !== undefined && d.actualEndTime === undefined);
    // One that is on the air before one that is announced.
    return (chats.find((d) => d.actualStartTime !== undefined) ?? chats[0])?.activeLiveChatId ?? null;
  }

  /** Until the chat is over. Where it was is kept, so nothing is missed between two requests. */
  private async read(liveChatId: string, well: () => void): Promise<void> {
    let token: string | undefined;
    let last = performance.now();
    for (let open = false; ; ) {
      const began = performance.now();
      let poll = 0;
      try {
        const answers = this.stream("liveChat/messages/stream", {
          liveChatId, part: "id,snippet,authorDetails", ...(token !== undefined && { pageToken: token }),
        });
        for await (const answer of answers as AsyncIterable<Answer>) {
          last = performance.now();
          if (!open) this.tell("open");
          open = true;
          well();
          token = answer.nextPageToken ?? token;
          poll = answer.pollingIntervalMillis ?? 0;
          for (const item of answer.items ?? []) this.take(item);
          if (answer.offlineAt !== undefined) throw new Over();
        }
      } catch (e) {
        // Lost for a moment: it goes on where it was, and nobody is told.
        const lost = !(e instanceof Over) && (!(e instanceof Away) || e.why === UNREACHED);
        if (this.closed || !open || !lost || performance.now() - last > this.times.gapMs) throw e;
      }
      if (this.closed) return;
      await this.pause(Math.max(this.times.paceMs, poll) - (performance.now() - began));
    }
  }

  private take({ id, snippet: s, authorDetails: a }: Item): void {
    if (s === undefined || this.closed) return;
    const say = (text: string | undefined, paid?: string): void => {
      const [author, name] = [a?.channelId, a?.displayName];
      if (id === undefined || author === undefined || name === undefined) return;
      const role: ChatRole | undefined = a?.isChatOwner ? "host" : a?.isChatModerator ? "moderator" : a?.isChatSponsor ? "member" : undefined;
      this.on.message({ id, author, name, text: text?.trim() || (paid ? `sent ${paid}` : ""), ...(role && { role }), ...(paid && { paid }) });
    };
    switch (s.type) {
      case "textMessageEvent":
        return say(s.textMessageDetails?.messageText ?? s.displayMessage);
      case "superChatEvent":
        return say(s.superChatDetails?.userComment, s.superChatDetails?.amountDisplayString);
      case "superStickerEvent":
        return say(s.superStickerDetails?.superStickerMetadata?.altText, s.superStickerDetails?.amountDisplayString);
      case "memberMilestoneChatEvent":
        return say(s.memberMilestoneChatDetails?.userComment);
      case "messageDeletedEvent":
        if (s.messageDeletedDetails?.deletedMessageId) this.on.gone({ message: s.messageDeletedDetails.deletedMessageId });
        return;
      case "userBannedEvent":
        if (s.userBannedDetails?.bannedUserDetails?.channelId) this.on.gone({ author: s.userBannedDetails.bannedUserDetails.channelId });
        return;
      case "chatEndedEvent":
        throw new Over();
    }
  }

  private async get(what: string, query: Record<string, string>): Promise<unknown> {
    for await (const one of this.stream(what, query)) return one;
    throw new Away(UNREACHED);
  }

  /** What a request brings, one after the other. The key is in no address: those are written down on the way. */
  private async *stream(what: string, query: Record<string, string>): AsyncGenerator<unknown> {
    const quiet = new AbortController();
    let timer = setTimeout(() => quiet.abort(), this.times.quietMs);
    try {
      const r = await fetch(`${this.api}/${what}?${new URLSearchParams(query)}`, {
        headers: { "x-goog-api-key": this.key, accept: "application/json" },
        signal: AbortSignal.any([this.ended.signal, quiet.signal]),
        redirect: "error",
      });
      const [objects, letters] = [new Objects(), new TextDecoder()];
      for await (const bytes of r.body ?? []) {
        clearTimeout(timer);
        timer = setTimeout(() => quiet.abort(), this.times.quietMs);
        for (const one of objects.push(letters.decode(bytes as Uint8Array, { stream: true }))) {
          if (!r.ok || (one as { error?: unknown }).error !== undefined) throw refusal(r.status, one);
          yield one;
        }
      }
      if (!r.ok) throw refusal(r.status, null);
    } finally {
      clearTimeout(timer);
      // One that was not read to its end is let go of.
      quiet.abort();
    }
  }

  /** Between two looks. */
  private async rest(ms: number): Promise<void> {
    if (!this.told) await this.pause(ms);
  }

  private pause(ms: number): Promise<void> {
    if (this.closed || ms <= 0) return Promise.resolve();
    return new Promise((go) => {
      const timer = setTimeout(() => this.wake?.(), ms);
      this.wake = () => {
        clearTimeout(timer);
        this.wake = null;
        go();
      };
    });
  }
}
