//! SPEC v0.4.46 row 48: YouTube's chat, against a stand-in for Google's
//! servers that answers as they do. YouTube itself is not contacted.

import test, { type TestContext } from "node:test";
import assert from "node:assert/strict";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import type { ChatEvents } from "./chat.js";
import { Objects, YouTubeChat, youTubeChannel, type YouTubeTimes } from "./youtube-chat.js";

const until = async (what: string, is: () => boolean, ms = 5000): Promise<void> => {
  const end = Date.now() + ms;
  while (!is()) {
    assert.ok(Date.now() < end, `${what}: not in ${ms} ms`);
    await new Promise((r) => setTimeout(r, 5));
  }
};

const FAST: YouTubeTimes = {
  lookMs: 10, lookMostMs: 20, searchMs: 60_000, paceMs: 5, quietMs: 5000, againMs: 10, laterMs: 30, muchLaterMs: 60_000, gapMs: 1000,
};

type Answer = object | ((r: ServerResponse, url: URL) => void);

/** What Google says no with, as it was read from its servers on 2026-12-23. */
const no = (code: number, reason: string, detail = "OTHER") => (r: ServerResponse) => {
  r.writeHead(code, { "content-type": "application/json" });
  r.end(JSON.stringify([{ error: { code, message: "about project 1234", errors: [{ message: "x", domain: "global", reason }], details: [{ reason: detail }, {}] } }]));
};

/** `answers`: by the last word of the path, the one after the other; the last one stays. */
async function google(t: TestContext, answers: Record<string, Answer[]>) {
  const asked: Array<{ what: string; query: Record<string, string>; key: unknown; url: string }> = [];
  const server = createServer((q: IncomingMessage, r: ServerResponse) => {
    const url = new URL(q.url!, "http://x");
    const what = url.pathname.split("/").at(-1)!;
    asked.push({ what, query: Object.fromEntries(url.searchParams), key: q.headers["x-goog-api-key"], url: q.url! });
    const of = answers[what] ?? [{}];
    const answer = of.length > 1 ? of.shift()! : of[0]!;
    if (typeof answer === "function") return void answer(r, url);
    r.writeHead(200, { "content-type": "application/json; charset=UTF-8" });
    r.end(JSON.stringify(what === "stream" ? [answer] : answer));
  });
  await new Promise<void>((go) => server.listen(0, "127.0.0.1", go));
  t.after(() => (server.closeAllConnections(), server.close()));
  return { api: `http://127.0.0.1:${(server.address() as AddressInfo).port}/youtube/v3`, asked, count: (what: string) => asked.filter((a) => a.what === what).length };
}

function reader(t: TestContext, api: string, channel = "@somebody", times = FAST) {
  const told: string[] = [];
  const messages: Array<Parameters<ChatEvents["message"]>[0]> = [];
  const chat = new YouTubeChat(channel, "THEKEY", {
    message: (m) => (messages.push(m), told.push(`${m.name}: ${m.text}`)),
    gone: (w) => told.push(`gone ${JSON.stringify(w)}`),
    state: (s, why) => told.push(why === undefined ? s : `${s}: ${why}`),
  }, api, times);
  t.after(() => chat.close());
  return { told, messages, chat };
}

const CHANNEL = { items: [{ contentDetails: { relatedPlaylists: { uploads: "UUaaaaaaaaaaaaaaaaaaaaaa" } } }] };
const videos = (...ids: string[]) => ({ items: ids.map((videoId) => ({ contentDetails: { videoId } })) });
const live = (activeLiveChatId: string, on = true) => ({ liveStreamingDetails: { activeLiveChatId, ...(on && { actualStartTime: "2026-12-23T20:00:00Z" }) } });
const said = (id: string, text: string, who = "Ana", more: object = {}) => ({
  id, snippet: { type: "textMessageEvent", displayMessage: text, textMessageDetails: { messageText: text } }, authorDetails: { channelId: `UC-${who}`, displayName: who, ...more },
});
const FOUND = { channels: [CHANNEL], playlistItems: [videos("aaaaaaaaaaa")], videos: [{ items: [live("CHAT")] }] };

test("a channel or a stream is named as a browser shows it", () => {
  for (const [typed, is] of [
    ["@Some.Body_1", "@Some.Body_1"], ["somebody", "@somebody"], [" https://www.youtube.com/@somebody/live?x=1 ", "@somebody"],
    ["youtube.com/%40caf%C3%A9s", "@cafés"], ["https://www.youtube.com/channel/UCabcdefghijklmnopqrstuv", "UCabcdefghijklmnopqrstuv"],
    ["UCabcdefghijklmnopqrstuv", "UCabcdefghijklmnopqrstuv"], ["https://youtu.be/abc-EFG_123?si=x", "youtu.be/abc-EFG_123"],
    ["https://m.youtube.com/watch?t=1&v=abc-EFG_123#x", "youtu.be/abc-EFG_123"], ["youtube.com/live/abc-EFG_123", "youtu.be/abc-EFG_123"],
    ["https://studio.youtube.com/video/abc-EFG_123/livestreaming", "youtu.be/abc-EFG_123"],
    ["", null], ["youtube.com", null], ["youtube.com/feed/you", null], ["youtube.com/channel/x", null], ["youtube.com/watch?v=short", null],
    ["youtube.com/watch", null], ["ab", null], ["two words", null], ["https://example.com/@somebody", null], ["twitch.tv/somebody", null],
  ] as Array<[string, string | null]>) {
    assert.equal(youTubeChannel(typed), is, typed);
    if (is !== null) assert.equal(youTubeChannel(is), is, "and is kept as it is");
  }
});

test("a list is read object by object, wherever it is cut", () => {
  const all = [{ a: 'one " and a } in "words" \\', b: [{ c: "é\u{1F30A}{" }] }, {}, { d: 1 }];
  const text = JSON.stringify(all, null, 2);
  for (let size = 1; size < 12; size++) {
    const objects = new Objects();
    const read: unknown[] = [];
    for (let i = 0; i < text.length; i += size) read.push(...objects.push(text.slice(i, i + size)));
    assert.deepEqual(read, all, `in parts of ${size}`);
  }
  assert.deepEqual(new Objects().push('{"one":1}'), [{ one: 1 }]);
  assert.throws(() => new Objects(10).push('{"a":"' + "x".repeat(20)), /too long/);
});

test("it finds the channel's stream, reads its chat and goes on where it was", async (t) => {
  const g = await google(t, {
    ...FOUND,
    playlistItems: [videos("aaaaaaaaaaa", "bbbbbbbbbbb")],
    videos: [{ items: [{}, live("ANNOUNCED", false), { liveStreamingDetails: { activeLiveChatId: "ENDED", actualStartTime: "x", actualEndTime: "y" } }, live("CHAT")] }],
    stream: [
      // Two answers in one stream, cut in the middle of a letter.
      (r) => {
        const bytes = Buffer.from(JSON.stringify([
          { nextPageToken: "p1", items: [said("1", "caf\u00e9"), said("2", "mine", "Me", { isChatOwner: true, isChatModerator: true })] },
          { nextPageToken: "p2", items: [said("3", "hi", "Mo", { isChatModerator: true }), said("4", "hey", "Su", { isChatSponsor: true })] },
        ]));
        const cut = bytes.lastIndexOf(0xc3) + 1;
        r.write(bytes.subarray(0, cut));
        setTimeout(() => r.end(bytes.subarray(cut)), 20);
      },
      { nextPageToken: "p3", items: [
        { id: "5", snippet: { type: "superChatEvent", superChatDetails: { amountDisplayString: "\u20ac5.00", userComment: "well done" } }, authorDetails: { channelId: "UC-Pa", displayName: "Pa" } },
        { id: "6", snippet: { type: "superChatEvent", superChatDetails: { amountDisplayString: "$2.00" } }, authorDetails: { channelId: "UC-Pa", displayName: "Pa" } },
        { id: "7", snippet: { type: "superStickerEvent", superStickerDetails: { amountDisplayString: "$1.00", superStickerMetadata: { altText: "A pear waves" } } }, authorDetails: { channelId: "UC-Pa", displayName: "Pa" } },
        { id: "8", snippet: { type: "memberMilestoneChatEvent", memberMilestoneChatDetails: { userComment: "a year" } }, authorDetails: { channelId: "UC-Su", displayName: "Su" } },
        { id: "9", snippet: { type: "newSponsorEvent", displayMessage: "x" } }, { id: "10" },
        { id: "11", snippet: { type: "messageDeletedEvent", messageDeletedDetails: { deletedMessageId: "1" } } },
        { id: "12", snippet: { type: "userBannedEvent", userBannedDetails: { bannedUserDetails: { channelId: "UC-Mo" } } } },
      ] },
      { nextPageToken: "p4" },
    ],
  });
  const { told, messages } = reader(t, g.api);
  await until("read on", () => g.count("stream") > 3);
  assert.deepEqual(told, [
    "open", "Ana: caf\u00e9", "Me: mine", "Mo: hi", "Su: hey", "Pa: well done", "Pa: sent $2.00", "Pa: A pear waves", "Su: a year",
    'gone {"message":"1"}', 'gone {"author":"UC-Mo"}',
  ]);
  assert.deepEqual(messages.map((m) => m.role), [undefined, "host", "moderator", "member", undefined, undefined, undefined, undefined]);
  assert.deepEqual(messages.map((m) => m.paid).filter(Boolean), ["\u20ac5.00", "$2.00", "$1.00"]);
  assert.deepEqual(messages[0], { id: "1", author: "UC-Ana", name: "Ana", text: "caf\u00e9" });
  assert.deepEqual(g.asked.slice(0, 7).map((a) => a.what), ["channels", "playlistItems", "videos", "stream", "stream", "stream", "stream"]);
  assert.equal(g.asked[0]!.query["forHandle"], "@somebody");
  assert.equal(g.asked[2]!.query["id"], "aaaaaaaaaaa,bbbbbbbbbbb");
  assert.deepEqual(g.asked.slice(3, 7).map((a) => [a.query["liveChatId"], a.query["pageToken"]]), [["CHAT", undefined], ["CHAT", "p2"], ["CHAT", "p3"], ["CHAT", "p4"]]);
  assert.ok(g.asked.every((a) => a.key === "THEKEY" && !a.url.includes("THEKEY")), "the key is in no address");
});

test("before the stream begins it waits, and looks at once when the show's stream does", async (t) => {
  const stream = [{ nextPageToken: "p", items: [said("1", "hello")] }];
  const g = await google(t, { ...FOUND, playlistItems: [no(404, "playlistNotFound"), videos("aaaaaaaaaaa")], videos: [{ items: [{}] }, { items: [live("CHAT")] }], stream });
  const { told, chat } = reader(t, g.api, "UCaaaaaaaaaaaaaaaaaaaaaa", { ...FAST, lookMs: 60_000, lookMostMs: 60_000 });
  await until("it waits", () => told.length > 0);
  assert.equal(told[0], "joining: Waits for your stream to begin on YouTube");
  assert.deepEqual([g.asked[0]!.query["id"], g.count("search"), g.asked.find((a) => a.what === "search")!.query["channelId"]], ["UCaaaaaaaaaaaaaaaaaaaaaa", 1, "UCaaaaaaaaaaaaaaaaaaaaaa"]);
  chat.look();
  await until("it looks again", () => g.count("search") === 2);
  chat.look();
  await until("read", () => told.includes("Ana: hello"));
  assert.equal(g.count("channels"), 1, "whose it is was known");
});

test("a stream that begins while one is being looked for is looked for once more, at once", async (t) => {
  let begins = () => {};
  const g = await google(t, {
    ...FOUND, videos: [{ items: [{}] }, { items: [live("CHAT")] }], stream: [{ items: [said("1", "hello")] }],
    search: [(r) => {
      begins();
      r.end("{}");
    }],
  });
  const { told, chat } = reader(t, g.api, "@somebody", { ...FAST, lookMs: 60_000, lookMostMs: 60_000 });
  begins = () => chat.look();
  await until("read", () => told.includes("Ana: hello"));
  assert.deepEqual([g.count("videos"), g.count("search")], [2, 1]);
});

test("a stream the newest videos do not have is searched for, and a search refused is no harm", async (t) => {
  const g = await google(t, {
    ...FOUND, videos: [{ items: [{}] }, { items: [live("CHAT")] }], search: [{ items: [{ id: { videoId: "ccccccccccc" } }] }],
    stream: [{ items: [said("1", "hello")] }],
  });
  const { told } = reader(t, g.api);
  await until("read", () => told.includes("Ana: hello"));
  assert.deepEqual(g.asked.filter((a) => a.what === "videos").map((a) => a.query["id"]), ["aaaaaaaaaaa", "ccccccccccc"]);

  const h = await google(t, { ...FOUND, videos: [{ items: [{}] }, { items: [{}] }, { items: [live("CHAT")] }], search: [no(403, "quotaExceeded")], stream: [{ items: [said("1", "hello")] }] });
  const other = reader(t, h.api);
  await until("read", () => other.told.includes("Ana: hello"));
  assert.ok(!other.told.some((l) => l.startsWith("away")));
  assert.equal(h.count("search"), 1, "not at every look");
});

test("one stream is read by its address, and when it is over the next is waited for", async (t) => {
  const g = await google(t, {
    videos: [{ items: [live("CHAT")] }, { items: [{}] }],
    stream: [{ nextPageToken: "p", items: [said("1", "bye")], offlineAt: "2026-12-23T21:00:00Z" }],
  });
  const { told } = reader(t, g.api, "youtu.be/ddddddddddd");
  await until("over", () => told.length > 2);
  assert.deepEqual(told.slice(0, 3), ["open", "Ana: bye", "joining: Waits for your stream to begin on YouTube"]);
  assert.deepEqual([g.count("channels"), g.count("search"), g.count("stream"), g.asked[0]!.query["id"]], [0, 0, 1, "ddddddddddd"]);
});

test("what YouTube refuses is said in the operator's words, without YouTube's own", async (t) => {
  for (const [answer, why] of [
    [no(400, "badRequest", "API_KEY_INVALID"), "YouTube does not know that key"],
    [no(403, "accessNotConfigured", "SERVICE_DISABLED"), "That key's project does not have the YouTube Data API v3 switched on"],
    [no(403, "quotaExceeded"), "That key has read all the chat YouTube gives it in a day"],
    [no(403, "rateLimitExceeded"), "YouTube wants the chat read more slowly"],
    [no(403, "forbidden", "ACCESS_DENIED"), "YouTube does not let that key read this chat"],
    [no(500, "backendError"), "YouTube's chat cannot be reached"],
    [(r: ServerResponse) => r.destroy(), "YouTube's chat cannot be reached"],
    [(r: ServerResponse) => r.end("<html>"), "YouTube's chat cannot be reached"],
    [(r: ServerResponse) => r.writeHead(302, { location: "http://127.0.0.1:1/" }).end(), "YouTube's chat cannot be reached"],
    [{ items: [] }, "YouTube has no channel by that name"],
  ] as Array<[Answer, string]>) {
    const { api } = await google(t, { ...FOUND, channels: [answer] });
    const { told, chat } = reader(t, api);
    await until(why, () => told.length > 0);
    assert.equal(told[0], `away: ${why}`);
    chat.close();
  }
  const g = await google(t, { ...FOUND, stream: [no(403, "liveChatDisabled")] });
  const { told } = reader(t, g.api);
  await until("switched off", () => told.length > 0);
  assert.equal(told[0], "away: Your stream has its chat switched off");
});

test("a break of a moment goes on where it was; a long one is said, and begins anew", async (t) => {
  const g = await google(t, {
    ...FOUND,
    stream: [{ nextPageToken: "p1", items: [said("1", "one")] }, (r) => r.destroy(), no(500, "backendError"), { nextPageToken: "p2", items: [said("2", "two")] }],
  });
  const { told, chat } = reader(t, g.api);
  await until("read on", () => told.includes("Ana: two"));
  assert.deepEqual(told.slice(0, 3), ["open", "Ana: one", "Ana: two"], "nobody is told of a moment");
  assert.equal(g.asked.filter((a) => a.what === "stream")[3]!.query["pageToken"], "p1");
  chat.close();

  const h = await google(t, { ...FOUND, stream: [{ nextPageToken: "p1", items: [said("1", "one")] }, no(500, "backendError"), { nextPageToken: "p2", items: [said("2", "two")] }] });
  const long = reader(t, h.api, "@somebody", { ...FAST, gapMs: -1 });
  await until("read on", () => long.told.includes("Ana: two"));
  assert.deepEqual(long.told.slice(0, 5), ["open", "Ana: one", "away: YouTube's chat cannot be reached", "open", "Ana: two"]);
  assert.deepEqual([h.count("videos"), h.asked.filter((a) => a.what === "stream")[2]!.query["pageToken"]], [2, undefined], "the stream may be another by now");
});

test("a letter that comes in two parts is one letter", async (t) => {
  const bytes = Buffer.from(JSON.stringify([{ items: [said("1", "é")] }]));
  const cut = bytes.lastIndexOf(0xc3) + 1;
  const g = await google(t, {
    ...FOUND,
    stream: [(r) => {
      r.write(bytes.subarray(0, cut));
      setTimeout(() => r.end(bytes.subarray(cut)), 30);
    }],
  });
  const { told } = reader(t, g.api);
  await until("read", () => told.length > 1);
  assert.equal(told[1], "Ana: é");
});

test("the key goes to YouTube alone, also when it is sent elsewhere", async (t) => {
  const other = await google(t, {});
  const g = await google(t, { ...FOUND, stream: [(r) => void r.writeHead(302, { location: `${other.api}/liveChat/messages/stream` }).end()] });
  const { told } = reader(t, g.api);
  await until("refused", () => told.includes("away: YouTube's chat cannot be reached"));
  await until("tried again", () => g.count("stream") > 1);
  assert.equal(other.asked.length, 0);
});

test("a chat that may no longer be read says so at once", async (t) => {
  const g = await google(t, { ...FOUND, stream: [{ nextPageToken: "p1", items: [said("1", "one")] }, no(403, "forbidden"), { items: [said("2", "two")] }] });
  const { told } = reader(t, g.api);
  await until("read on", () => told.includes("Ana: two"));
  assert.deepEqual(told.slice(0, 5), ["open", "Ana: one", "away: YouTube does not let that key read this chat", "open", "Ana: two"], "it is no break of a moment");
});

test("a server that says nothing is given up, and one that is closed asks no more", async (t) => {
  const g = await google(t, { ...FOUND, stream: [(r) => void r.write("[")] });
  const { told, chat } = reader(t, g.api, "@somebody", { ...FAST, quietMs: 40 });
  await until("given up", () => told.includes("away: YouTube's chat cannot be reached"));
  await until("tried again", () => g.count("stream") > 1);
  chat.close();
  const [n, lines] = [g.asked.length, told.length];
  await new Promise((r) => setTimeout(r, 150));
  assert.ok(g.asked.length <= n + 1);
  assert.equal(told.length, lines, "and says nothing");
});
