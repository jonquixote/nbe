//! SPEC v0.4.46 row 48 (§16.14a): the viewers' chat. Twitch is a server of this
//! file's own that speaks as Twitch's documents say; nothing here leaves the Mac.

import { test, type TestContext } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { existsSync, readFileSync, statSync, writeFileSync } from "node:fs";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import { WebSocket, WebSocketServer } from "ws";

import { AuditLog } from "./audit.js";
import { Chat, CHAT_HELD, type ChatEvents, type ChatFrame } from "./chat.js";
import { buildRegistry, dispatch } from "./dispatch.js";
import { MockRenderBridge } from "./render-bridge.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";
import { parseLine, TwitchChat, twitchChannel, type TwitchTimes } from "./twitch-chat.js";

const until = async (what: string, met: () => boolean): Promise<void> => {
  const end = Date.now() + 5000;
  while (!met()) {
    assert.ok(Date.now() < end, `waited 5 s: ${what}`);
    await new Promise((r) => setTimeout(r, 5));
  }
};

const ROOM = "@emote-only=0;room-id=7 :tmi.twitch.tv ROOMSTATE #somebody\r\n";
const said = (id: string, text: string, more = "", user = "42", name = "Ana"): string =>
  `@badges=;display-name=${name};id=${id};user-id=${user}${more} :ana!ana@ana.tmi.twitch.tv PRIVMSG #somebody :${text}\r\n`;

/** Twitch: what was said to it, and what it says to who came last. */
async function twitch(t: TestContext, hello: string | null = ROOM) {
  const wss = new WebSocketServer({ port: 0, host: "127.0.0.1" });
  await once(wss, "listening");
  const it = { heard: [] as string[], came: 0, hello, say: (_: string) => {}, hangUp: () => {}, url: `ws://127.0.0.1:${(wss.address() as AddressInfo).port}` };
  wss.on("connection", (ws) => {
    it.came += 1;
    it.say = (s) => ws.send(s);
    it.hangUp = () => ws.terminate();
    ws.on("message", (raw) => {
      it.heard.push(...String(raw).split("\r\n").filter(Boolean));
      if (String(raw).startsWith("JOIN") && it.hello !== null) ws.send(it.hello);
    });
  });
  t.after(() => {
    for (const c of wss.clients) c.terminate();
    wss.close();
  });
  return it;
}

const FAST: TwitchTimes = { joinMs: 150, quietMs: 5_000, againMs: 20, mostMs: 80 };

/** A reader of it, and all it told, as text. */
function reader(t: TestContext, url: string, times = FAST) {
  const told: string[] = [];
  const on: ChatEvents = {
    message: (m) => told.push(`${m.role ?? "-"} ${m.name} (${m.author}) ${m.id}: ${m.text}${m.paid ? ` [${m.paid}]` : ""}`),
    gone: (w) => told.push(`gone ${JSON.stringify(w)}`),
    state: (s, why) => told.push(why === undefined ? s : `${s}: ${why}`),
  };
  const r = new TwitchChat("somebody", on, url, times);
  t.after(() => r.close());
  return { r, told };
}

test("a channel is its name, or its address as a browser shows it", () => {
  for (const typed of ["somebody", " SomeBody ", "@somebody", "#somebody", "twitch.tv/somebody", "https://www.twitch.tv/somebody?tt=1", "https://m.twitch.tv/somebody/about"]) {
    assert.equal(twitchChannel(typed), "somebody", typed);
  }
  for (const typed of ["", "some body", "https://example.com/somebody", "a".repeat(26), "x\r\nJOIN #y", "a,b"]) assert.equal(twitchChannel(typed), null, typed);
});

test("a line is read with its tags as IRCv3 has them", () => {
  const l = parseLine("@a=1\\:2\\s3\\\\n;b;c= :ana!ana@x PRIVMSG #room :hello :) there")!;
  assert.deepEqual([...l.tags], [["a", "1;2 3\\n"], ["b", ""], ["c", ""]]);
  assert.deepEqual([l.nick, l.command, l.params], ["ana", "PRIVMSG", ["#room", "hello :) there"]]);
  assert.deepEqual(parseLine("PING :tmi.twitch.tv")!.params, ["tmi.twitch.tv"]);
  assert.equal(parseLine(":tmi.twitch.tv 001 x :Welcome")!.command, "001");
  for (const none of ["", "@a=1", "hello there"]) assert.equal(parseLine(none), null, none);
});

test("it reads without an account, says who wrote, and answers a PING", async (t) => {
  const tw = await twitch(t);
  const { told } = reader(t, tw.url);
  await until("open", () => told.includes("open"));
  assert.match(tw.heard.join("|"), /^CAP REQ :twitch\.tv\/tags twitch\.tv\/commands\|NICK justinfan\d{5}\|JOIN #somebody$/, "and no password");
  told.length = 0;
  tw.say(said("m1", "hello :) all") + said("m2", "\u0001ACTION waves\u0001") + "PING :tmi.twitch.tv\r\n");
  tw.say(said("m3", "x", ";badges=broadcaster/1,subscriber/12") + said("m4", "x", ";badges=vip/1") + said("m5", "x", ";badges=moderator/1") + said("m6", "x", ";badges=founder/0"));
  tw.say(":ana!ana@x PRIVMSG #somebody :without an id\r\n" + ":x JOIN #somebody\r\n" + said("m7", "last", "", "", "") + said("m8", "x", "", "8", "\u30a2\u30ca"));
  tw.say(said("m9", "Cheer100 well done", ";bits=100") + said("m10", "Cheer1", ";bits=1"));
  await until("ten", () => told.length >= 10);
  assert.deepEqual(told, [
    "- Ana (42) m1: hello :) all",
    "- Ana (42) m2: waves",
    "host Ana (42) m3: x",
    "vip Ana (42) m4: x",
    "moderator Ana (42) m5: x",
    "member Ana (42) m6: x",
    "- ana (ana) m7: last",
    "- \u30a2\u30ca (ana) (8) m8: x",
    "- Ana (42) m9: Cheer100 well done [100 bits]",
    "- Ana (42) m10: Cheer1 [1 bit]",
  ]);
  await until("the PONG", () => tw.heard.includes("PONG :tmi.twitch.tv"));
});

test("what a moderator takes away is told: one message, one person's, all of them", async (t) => {
  const tw = await twitch(t);
  const { told } = reader(t, tw.url);
  await until("open", () => told.includes("open"));
  told.length = 0;
  tw.say("@room-id=7;slow=10 :tmi.twitch.tv ROOMSTATE #somebody\r\n");
  tw.say("@login=ana;target-msg-id=m1 :tmi.twitch.tv CLEARMSG #somebody :hello\r\n");
  tw.say("@ban-duration=60;target-user-id=42 :tmi.twitch.tv CLEARCHAT #somebody :ana\r\n");
  tw.say("@room-id=7 :tmi.twitch.tv CLEARCHAT #somebody\r\n");
  await until("three", () => told.length >= 3);
  assert.deepEqual(told, ['gone {"message":"m1"}', 'gone {"author":"42"}', 'gone "all"']);
});

test("a chat that is away says why, and is tried again until it is back", async (t) => {
  const tw = await twitch(t, null);
  const { told } = reader(t, tw.url);
  // Twitch says nothing to a JOIN of a channel it does not have.
  await until("no such channel", () => told.includes("away: Twitch has no channel by that name"));
  tw.hello = ROOM;
  await until("open", () => told.at(-1) === "open");
  tw.hangUp();
  await until("away", () => told.at(-1) === "away: Twitch's chat cannot be reached");
  await until("and back", () => told.at(-1) === "open");
  // Asked by Twitch to come again, it does, and nothing is said of it.
  const [came, lines] = [tw.came, told.length];
  tw.say(":tmi.twitch.tv RECONNECT\r\n");
  await until("again", () => tw.came === came + 1 && told.length > lines);
  assert.deepEqual(told.slice(lines), ["open"]);
  tw.hello = "@msg-id=msg_channel_suspended :tmi.twitch.tv NOTICE #somebody :This channel has been suspended.\r\n";
  tw.hangUp();
  await until("suspended", () => told.includes("away: Twitch has suspended that channel"));
  tw.hello = ":tmi.twitch.tv NOTICE * :Login authentication failed\r\n";
  await until("not let in", () => told.includes("away: Twitch does not let its chat be read"));
});

test("one that is left as it says it is away does not come again", async (t) => {
  const tw = await twitch(t);
  const told: string[] = [];
  const left = new TwitchChat("somebody", {
    message: () => {},
    gone: () => {},
    state: (s) => {
      told.push(s);
      if (s === "away") left.close();
    },
  }, tw.url, FAST);
  t.after(() => left.close());
  await until("open", () => told.includes("open"));
  tw.hangUp();
  await until("away", () => told.includes("away"));
  await new Promise((r) => setTimeout(r, 4 * FAST.againMs));
  assert.deepEqual([tw.came, told], [1, ["open", "away"]]);
});

test("a connection that has gone quiet is asked, and given up when it does not answer", async (t) => {
  const tw = await twitch(t);
  const { told } = reader(t, tw.url, { ...FAST, quietMs: 60 });
  await until("asked", () => tw.heard.includes("PING :nbe"));
  assert.ok(!told.some((l) => l.startsWith("away")), "asked first");
  await until("given up", () => told.includes("away: Twitch's chat cannot be reached"));
  await until("tried again", () => tw.came > 1);
});

/** A room whose reader is this test's hand. */
function room(file: string | null = null) {
  const readers: Array<{ place: string; channel: string; key: string | undefined; on: ChatEvents; closed: boolean; looks: number }> = [];
  const frames: ChatFrame[] = [];
  const chat = new Chat(file, (place, { channel, key }, on) => {
    const r = { place, channel, key, on, closed: false, looks: 0 };
    readers.push(r);
    return { close: () => (r.closed = true), look: () => (r.looks += 1) };
  });
  chat.to((f) => frames.push(f));
  return { chat, readers, frames };
}

test("the board is told in handfuls, each message once, and what is gone", async () => {
  const { chat, readers, frames } = room();
  chat.set("twitch", "https://twitch.tv/Somebody");
  assert.deepEqual(chat.view(), [{ place: "twitch", channel: "somebody", state: "joining" }]);
  const on = readers[0]!.on;
  on.state("open");
  const m = (id: string, author = "42", text = `text ${id}`) => on.message({ id, author, name: "Ana", text, role: "vip" });
  m("1");
  m("2", "43");
  m("2", "43");
  m("3", "44");
  on.gone({ message: "3" });
  await until("a frame", () => frames.length > 0);
  const f = frames[0]!;
  // A chat that was just chosen begins its list anew.
  assert.deepEqual([f.v, f.kind, f.fresh, f.rooms], ["0.3", "chat", true, [{ place: "twitch", channel: "somebody", state: "open" }]]);
  const { n, ...one } = f.add[0]!;
  assert.deepEqual(one, { id: "twitch:1", place: "twitch", author: "twitch:@42", name: "Ana", text: "text 1", role: "vip" });
  assert.deepEqual([f.add.map((m) => m.id), f.gone.map((g) => g.key)], [["twitch:1", "twitch:2"], ["twitch:3"]]);
  assert.ok(n < f.add[1]!.n && f.add[1]!.n < f.gone[0]!.n, "in the order they came");
  on.gone({ author: "42" });
  assert.deepEqual(chat.whole().add.map((x) => x.id), ["twitch:2"], "all of one person's, and nobody else's");
  // Held no more, or never: the board may have it on the air.
  on.gone({ message: "long-ago" });
  m("4", "42");
  m("1", "42");
  await until("another", () => frames.length > 1);
  assert.equal(frames[1]!.fresh, false, "and goes on from there");
  assert.deepEqual([frames[1]!.add.map((x) => x.id), frames[1]!.gone.map((g) => g.key)], [["twitch:4"], ["twitch:@42", "twitch:long-ago"]],
    "who is back may write; what was taken away does not come back");
  assert.ok(frames[1]!.gone[0]!.n < frames[1]!.add[0]!.n);
  on.gone("all");
  await until("a third", () => frames.length > 2);
  assert.deepEqual([frames[2]!.gone.map((g) => g.key), chat.whole().add], [["twitch:*"], []]);
  // A board that was away then is told of all of it.
  assert.deepEqual(chat.whole().gone.map((g) => g.key), ["twitch:3", "twitch:@42", "twitch:long-ago", "twitch:*"]);
  chat.close();
  assert.ok(readers[0]!.closed);
});

test("after a gap the list begins anew: what was taken away meanwhile is not known", async () => {
  const { chat, readers, frames } = room();
  chat.set("twitch", "somebody");
  const on = readers[0]!.on;
  on.state("open");
  on.message({ id: "1", author: "1", name: "Ana", text: "before" });
  await until("a frame", () => frames.length > 0);
  on.state("away", "gone");
  await until("away", () => frames.at(-1)!.rooms[0]!.why === "gone");
  assert.deepEqual([frames.at(-1)!.fresh, chat.whole().add.length], [false, 1], "still to be read meanwhile");
  on.state("open");
  on.message({ id: "2", author: "1", name: "Ana", text: "after" });
  await until("open", () => frames.at(-1)!.rooms[0]!.state === "open");
  assert.deepEqual([frames.at(-1)!.fresh, frames.at(-1)!.add.map((m) => m.text), frames.at(-1)!.gone], [true, ["after"], []]);
  chat.close();
});

test("words are one plain line, and no more is held than a board can show", () => {
  const { chat, readers } = room();
  chat.set("twitch", "somebody");
  const say = (text: string, name = "Ana", id = randomUUID()) => readers[0]!.on.message({ id, author: "1", name, text });
  say("one\ntwo\t three \u202eorut\u2066 \u0007end");
  say("x".repeat(900), "n".repeat(90));
  say(" \u200f ");
  say("no name", " ");
  const [first, second, ...more] = chat.whole().add;
  assert.equal(first!.text, "one two three orut end", "nothing turns the rest of the line around");
  assert.deepEqual([second!.text.length, second!.name.length, more], [500, 50, []]);
  say("\u{1F600}".repeat(501));
  assert.equal(Array.from(chat.whole().add.at(-1)!.text).length, 500, "a sign is not cut in two");
  for (let i = 0; i < CHAT_HELD + 5; i++) say(`line ${i}`);
  assert.deepEqual([chat.whole().add.length, chat.whole().add[0]!.text], [CHAT_HELD, "line 5"]);
  chat.close();
});

test("the channel is kept for the next time, and another's messages go with it", async (t) => {
  const file = join(tempDir("nbe-chat-"), "chat.json");
  const first = room(file);
  first.chat.set("twitch", "somebody");
  first.readers[0]!.on.message({ id: "1", author: "1", name: "Ana", text: "hello" });
  assert.deepEqual([JSON.parse(readFileSync(file, "utf8")), statSync(file).mode & 0o777], [{ twitch: "somebody" }, 0o600]);
  assert.throws(() => first.chat.set("twitch", "https://example.com/x"), (e: { code?: string }) => e.code === "E_BAD_PAYLOAD");
  first.chat.set("twitch", "SOMEBODY");
  assert.equal(first.readers.length, 1, "the same one is not joined again");
  assert.equal(first.chat.view()[0]!.channel, "somebody");
  first.chat.set("twitch", "another");
  assert.deepEqual([first.readers[0]!.closed, first.chat.whole().add], [true, []]);
  first.readers[0]!.on.message({ id: "2", author: "1", name: "Ana", text: "too late" });
  first.readers[0]!.on.state("away", "too late");
  assert.deepEqual([first.chat.whole().add, first.chat.view()[0]!.state], [[], "joining"], "one that was left has no say");
  first.chat.close();

  const again = room(file);
  assert.deepEqual(again.readers.map((r) => r.channel), ["another"]);
  again.chat.set("twitch", " ");
  assert.deepEqual([again.chat.view(), again.readers[0]!.closed, JSON.parse(readFileSync(file, "utf8"))], [[], true, {}]);
  again.chat.close();

  writeFileSync(file, "{ damaged");
  const warned: string[] = [];
  const damaged = new Chat(file, () => assert.fail("nothing to join"), (m) => warned.push(m));
  t.after(() => damaged.close());
  assert.match(warned.join(), /Set it again/);

  // YouTube's chat needs its key; one that lost it is not asked for in vain.
  writeFileSync(file, JSON.stringify({ youtube: "@somebody", twitch: "somebody" }));
  const keyless = room(file);
  t.after(() => keyless.chat.close());
  assert.deepEqual(keyless.readers.map((r) => r.place), ["twitch"]);
});

test("two places are one list, and a gap in one leaves the other's messages", async () => {
  const { chat, readers, frames } = room();
  chat.set("twitch", "somebody");
  chat.set("youtube", "https://www.youtube.com/@Somebody/live", " AKEY ");
  assert.deepEqual(readers.map((r) => [r.place, r.channel, r.key]), [["twitch", "somebody", undefined], ["youtube", "@Somebody", "AKEY"]], "a key goes to its own place alone");
  const [tw, yt] = [readers[0]!.on, readers[1]!.on];
  for (const on of [tw, yt]) on.state("open");
  yt.message({ id: "1", author: "UC1", name: "Ana", text: "from YouTube", paid: "\u20ac5.00" });
  yt.message({ id: "2", author: "UC2", name: "Bo", text: "bad" });
  tw.message({ id: "1", author: "1", name: "Ana", text: "from Twitch" });
  yt.gone({ message: "2" });
  await until("a frame", () => frames.length > 0);
  assert.deepEqual([frames[0]!.rooms.map((r) => r.place), frames[0]!.keyed], [["youtube", "twitch"], true]);
  assert.deepEqual(chat.whole().add.map((m) => [m.id, m.paid]), [["youtube:1", "\u20ac5.00"], ["twitch:1", undefined]]);
  yt.state("away", "gone");
  yt.state("open");
  assert.deepEqual(chat.whole().add.map((m) => m.id), ["twitch:1"]);
  // YouTube begins with what was said lately: what stood stands again.
  for (const id of ["1", "2"]) yt.message({ id, author: "UC1", name: "Ana", text: "from YouTube" });
  assert.deepEqual(chat.whole().add.map((m) => m.id), ["twitch:1", "youtube:1"], "and what was taken away does not");
  tw.gone("all");
  assert.deepEqual(chat.whole().add.map((m) => m.id), ["youtube:1"]);
  chat.streamBegan();
  assert.deepEqual(readers.map((r) => r.looks), [1, 1]);
  chat.set("twitch", "another");
  assert.deepEqual([readers[2]!.place, readers[2]!.key], ["twitch", undefined], "YouTube's key is not given to Twitch");
  chat.close();
});

test("YouTube's key is kept in the one file, and in nothing that is told", () => {
  const file = join(tempDir("nbe-chat-"), "chat.json");
  const refused = (what: () => void) => assert.throws(what, (e: { code?: string; message: string }) => e.code === "E_BAD_PAYLOAD" && !e.message.includes("AKEY"));
  const { chat, readers } = room(file);
  refused(() => chat.set("youtube", "@somebody"));
  refused(() => chat.set("twitch", "somebody", "AKEY"));
  refused(() => chat.set("youtube", "youtube.com/feed/you", "AKEY"));
  assert.deepEqual([readers.length, chat.whole().keyed, existsSync(file)], [0, false, false], "nothing half set");
  chat.set("youtube", "@somebody", "AKEY");
  assert.deepEqual([JSON.parse(readFileSync(file, "utf8")), statSync(file).mode & 0o777], [{ youtube: "@somebody", youtubeKey: "AKEY" }, 0o600]);
  assert.ok(!JSON.stringify(chat.whole()).includes("AKEY"));
  chat.set("youtube", "@another");
  assert.deepEqual(readers.map((r) => [r.channel, r.key, r.closed]), [["@somebody", "AKEY", true], ["@another", "AKEY", false]], "given once");
  chat.set("youtube", "@another", "BKEY");
  assert.deepEqual([readers.length, readers[2]!.key, readers[1]!.closed], [3, "BKEY", true], "another key is another reader");
  chat.set("youtube", "");
  assert.deepEqual([chat.view(), chat.whole().keyed], [[], true], "left, and the key kept");
  chat.close();

  const again = room(file);
  assert.deepEqual([again.readers.length, again.chat.whole().keyed], [0, true]);
  again.chat.set("youtube", "@somebody");
  assert.equal(again.readers[0]!.key, "BKEY");
  again.chat.set("youtube", "", "");
  assert.deepEqual([again.chat.whole().keyed, again.readers[0]!.closed, JSON.parse(readFileSync(file, "utf8"))], [false, true, {}], "forgotten");
  again.chat.close();
});

test("a show's own rule does not choose whose chat is read", async () => {
  // A show can come from anyone, and it brings its rules with it.
  const { chat, readers } = room();
  const deps = { state: new ControlPlaneState(), bridge: new MockRenderBridge(), chat, persistence: { onDirty: () => {}, flushNow: () => {} } };
  const set = (byRule: boolean) =>
    dispatch(deps, buildRegistry(deps), {
      connectionId: "c1", role: "admin", byRule, envelope: { v: "0.3", id: randomUUID(), command: "chat.set", payload: { place: "twitch", channel: "somebody" } },
    });
  await assert.rejects(set(true), (e: { code?: string }) => e.code === "E_AUTH");
  assert.equal(readers.length, 0);
  await set(false);
  assert.equal(readers.length, 1);
  chat.close();
});

test("through the server: the operator chooses, who asks is told, and nothing of it is written down", async (t) => {
  const dir = tempDir("nbe-chat-cp-");
  const { chat, readers } = room(join(dir, "chat.json"));
  const auditPath = join(dir, "audit.jsonl");
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { op: "operator", see: "monitor" } },
    audit: new AuditLog(auditPath),
    state: new ControlPlaneState(),
    persistence: { onDirty: () => {}, flushNow: () => {} },
    chat,
    warn: () => {},
  });
  const clients: WebSocket[] = [];
  t.after(async () => {
    for (const c of clients) c.terminate();
    await server.close();
  });
  const open = async (role: string, token: string) => {
    const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${token}`, "x-nbe-role": role } });
    clients.push(ws);
    const frames: ChatFrame[] = [];
    const answers = new Map<string, (r: { status: string; error?: { code: string } }) => void>();
    ws.on("message", (raw) => {
      const m = JSON.parse(String(raw)) as ChatFrame & { requestId?: string };
      if (m.kind === "chat") frames.push(m);
      if (m.requestId !== undefined) answers.get(m.requestId)?.(m as never);
    });
    await once(ws, "open");
    const send = (command: string, payload: unknown) =>
      new Promise<{ status: string; error?: { code: string } }>((res) => {
        const id = randomUUID();
        answers.set(id, res);
        ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
      });
    return { frames, send };
  };
  const op = await open("operator", "op");
  const other = await open("monitor", "see");
  assert.equal((await other.send("chat.set", { place: "twitch", channel: "x" })).error?.code, "E_AUTH");
  assert.equal(readers.length, 0);
  assert.equal((await op.send("chat.set", { place: "twitch", channel: "somebody" })).status, "ok");
  readers[0]!.on.message({ id: "1", author: "1", name: "Ana", text: "a secret of Ana's" });
  assert.equal((await op.send("system.telemetry.subscribe", { chat: true })).status, "ok");
  assert.equal((await other.send("system.telemetry.subscribe", {})).status, "ok");
  assert.deepEqual([op.frames[0]!.fresh, op.frames[0]!.add.map((m) => m.text)], [true, ["a secret of Ana's"]], "what was there before it asked");
  // The list that began with the choice, told to all who listen by now.
  await until("the first handful", () => op.frames.length > 1);
  readers[0]!.on.state("open");
  readers[0]!.on.message({ id: "2", author: "1", name: "Ana", text: "another" });
  await until("told", () => op.frames.some((f) => !f.fresh && f.add.some((m) => m.text === "another") && f.rooms[0]!.state === "open"));
  assert.deepEqual(other.frames, [], "who did not ask is not told");
  await op.send("system.telemetry.unsubscribe", {});
  const n = op.frames.length;
  readers[0]!.on.message({ id: "3", author: "1", name: "Ana", text: "a third" });
  await new Promise((r) => setTimeout(r, 400));
  assert.equal(op.frames.length, n);
  // Asked again, it is told everything, what was taken away too.
  readers[0]!.on.gone({ message: "2" });
  await op.send("system.telemetry.subscribe", { chat: true });
  const back = op.frames[n]!;
  assert.deepEqual([back.fresh, back.add.map((m) => m.text), back.gone.map((g) => g.key)], [true, ["a secret of Ana's", "a third"], ["twitch:2"]]);
  assert.ok(existsSync(auditPath));
  assert.ok(!readFileSync(auditPath, "utf8").includes("secret"), "what people write goes to no log");
  assert.deepEqual(JSON.parse(readFileSync(join(dir, "chat.json"), "utf8")), { twitch: "somebody" });
  for (const channel of ["feed/you", "@somebody"]) {
    const answer = await op.send("chat.set", { place: "youtube", channel, key: "AKEYOFMINE" });
    assert.deepEqual([answer.status, JSON.stringify(answer).includes("AKEYOFMINE")], [channel === "@somebody" ? "ok" : "error", false]);
  }
  assert.ok((await op.send("chat.set", { place: "youtube", channel: "@somebody", key: "two\nlines" })).error, "a key is one word");
  await until("told", () => op.frames.at(-1)!.keyed);
  assert.ok(!(readFileSync(auditPath, "utf8") + JSON.stringify(op.frames)).includes("AKEYOFMINE"), "nor does a key");
  await server.close();
  assert.ok(readers[0]!.closed, "closed with the server");
});
