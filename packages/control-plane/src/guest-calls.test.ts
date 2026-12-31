//! A dropped guest's call ends at the media server (SPEC v0.4.46 row 81):
//! which calls are ended and which stay, who may ask the media server's API,
//! and what a media server that does not answer holds up. With the media
//! server itself: `guest-whip.e2e.ts`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { createServer, type Server } from "node:http";
import { join } from "node:path";
import WebSocket from "ws";

import { AuditLog, type AuditRecord } from "./audit.js";
import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { GuestCalls, mediaApi } from "./guest-calls.js";
import { GuestLinks } from "./guest-links.js";
import { MockRenderBridge } from "./render-bridge.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";

interface Call {
  id: string;
  path: string;
}

/**
 * The media server's API, as far as it is used: it asks the hook about every
 * request, lists its calls page by page, and ends one by its name.
 */
async function mediaServer(t: { after: (fn: () => void | Promise<void>) => void }) {
  const calls: Call[] = [];
  const kicked: string[] = [];
  const at = {
    calls,
    kicked,
    /** Asked about each request, as the media server's hook is. */
    lets: async (_req: { action: string; token: string; ip: string }): Promise<boolean> => true,
    /** Answers this to a kick, and ends nothing. */
    refuses: 0,
    /** Never answers. */
    silent: false,
    perPage: 100,
    port: 0,
    /** How often its API was asked. */
    asked: 0,
  };
  const server: Server = createServer((req, res) => {
    void (async () => {
      at.asked += 1;
      if (at.silent) return;
      const token = (req.headers.authorization ?? "").replace(/^Bearer /, "");
      // A hook that cannot be asked lets nobody in, as with the media server.
      if (!(await at.lets({ action: "api", token, ip: "127.0.0.1" }).catch(() => false))) return void res.writeHead(401).end();
      const url = new URL(req.url ?? "", "http://x");
      if (req.method === "GET" && url.pathname === "/v3/webrtc/sessions/list") {
        const page = Number(url.searchParams.get("page") ?? 0);
        const items = calls.slice(page * at.perPage, (page + 1) * at.perPage).map((c) => ({ ...c, state: "publish" }));
        return void res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ itemCount: calls.length, pageCount: Math.ceil(calls.length / at.perPage), items }));
      }
      const kick = /^\/v3\/webrtc\/sessions\/kick\/([\w-]+)$/.exec(url.pathname);
      if (req.method !== "POST" || !kick) return void res.writeHead(404).end();
      if (at.refuses) return void res.writeHead(at.refuses).end();
      const i = calls.findIndex((c) => c.id === kick[1]);
      if (i < 0) return void res.writeHead(404).end();
      kicked.push(calls.splice(i, 1)[0]!.id);
      res.writeHead(200).end("{}");
    })();
  });
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", () => r()));
  const addr = server.address();
  at.port = typeof addr === "object" && addr ? addr.port : 0;
  t.after(() => {
    server.closeAllConnections();
    return new Promise<void>((r) => server.close(() => r()));
  });
  return at;
}

/** A guest let in, as the media server asks about them: their call is in its list. */
function comesIn(links: GuestLinks, media: { calls: Call[] }, token: string, path: string, id: string): void {
  const r = path.endsWith("-return") ? links.admitReturn(token, path, "10.0.0.9", id) : links.admit(token, path, "10.0.0.9", id);
  assert.equal(r.ok, true, JSON.stringify(r));
  media.calls.push({ id, path });
}

test("a dropped guest's own call and their return end; another guest's, and the program's viewers, stay", async (t) => {
  const media = await mediaServer(t);
  const links = new GuestLinks();
  const said: Array<[string, number]> = [];
  const calls = new GuestCalls({ api: `http://127.0.0.1:${media.port}`, links, ended: (g, n) => said.push([g, n]) });
  const ana = links.issue("g1");
  const ben = links.issue("g2");
  comesIn(links, media, ana.token, "g1", "ana");
  comesIn(links, media, ana.token, "g1-return", "ana-hears");
  comesIn(links, media, ben.token, "g2", "ben");
  media.calls.push({ id: "board", path: "live/first-show" });

  assert.equal(await calls.clear("g1"), 0, "an invite still good holds the calls it let in");
  assert.deepEqual(media.kicked, []);
  links.revokeAllOf("g1");
  assert.equal(await calls.clear("g1"), 2);
  assert.deepEqual(media.kicked.sort(), ["ana", "ana-hears"]);
  assert.deepEqual(media.calls.map((c) => c.id).sort(), ["ben", "board"]);
  assert.deepEqual(said, [["g1", 2]]);
});

test("the next one waited for by that name keeps their call: in on the new invite before anybody was waited for, or on one that ran out since", async (t) => {
  const media = await mediaServer(t);
  let now = 1_000_000;
  const links = new GuestLinks(undefined, () => now);
  const calls = new GuestCalls({ api: `http://127.0.0.1:${media.port}`, links });
  const old = links.issue("g1");
  comesIn(links, media, old.token, "g1", "old");
  links.revoke(old.jti);
  const next = links.issue("g1", { ttlSec: 60, maxUses: 1 });
  comesIn(links, media, next.token, "g1", "next");
  now += 61;
  media.calls.push({ id: "nobody-knows", path: "g1" });
  media.perPage = 1;
  assert.equal(await calls.clear("g1"), 2, "the old one, and one this control plane never let in, on whatever page of the list");
  assert.deepEqual(media.calls, [{ id: "next", path: "g1" }]);
  assert.equal(links.letIn("next", "g2"), false, "a call is its own guest's only");
});

test("a call the media server is still asking about is not ended: the next guest's, sent while the last one's ends", async (t) => {
  const media = await mediaServer(t);
  const links = new GuestLinks();
  const calls = new GuestCalls({ api: `http://127.0.0.1:${media.port}`, links });
  const old = links.issue("g1");
  comesIn(links, media, old.token, "g1", "old");
  links.revokeAllOf("g1");
  // The media server lists a call from its start, and asks about it after.
  const next = links.issue("g1");
  media.calls.push({ id: "next", path: "g1" });
  const asked = setTimeout(() => links.admit(next.token, "g1", "10.0.0.9", "next"), 120);
  t.after(() => clearTimeout(asked));
  assert.equal(await calls.clear("g1"), 1);
  assert.deepEqual(media.kicked, ["old"]);
  assert.deepEqual(media.calls, [{ id: "next", path: "g1" }]);
});

test("a media server that is not running holds nobody; one that refuses, or does not answer, has ended nothing", async (t) => {
  const media = await mediaServer(t);
  const links = new GuestLinks();
  const calls = new GuestCalls({ api: `http://127.0.0.1:${media.port}`, links });
  media.calls.push({ id: "left", path: "g1" });
  media.refuses = 500;
  await assert.rejects(calls.clear("g1"), /answered 500/);
  media.refuses = 0;
  media.lets = async () => false;
  await assert.rejects(calls.clear("g1"), /answered 401/);
  media.silent = true;
  await assert.rejects(calls.clear("g1"), /does not answer/);
  // A port nothing listens on: taken, and given back.
  const gone = createServer();
  await new Promise<void>((r) => gone.listen(0, "127.0.0.1", () => r()));
  const port = (gone.address() as { port: number }).port;
  await new Promise<void>((r) => gone.close(() => r()));
  assert.equal(await new GuestCalls({ api: `http://127.0.0.1:${port}`, links }).clear("g1"), 0);
  assert.equal(await new GuestCalls({ api: null, links }).clear("g1"), 0, "with no API there is nothing to ask");
});

test("the media server's API is asked at an address of this machine only, and let in only with this process's own secret", async (t) => {
  const warned: string[] = [];
  const warn = (m: string): void => void warned.push(m);
  assert.equal(mediaApi({}, warn), null);
  assert.equal(mediaApi({ NBE_MEDIA_API: "http://127.0.0.1:9997/" }, warn), "http://127.0.0.1:9997");
  assert.deepEqual(warned, []);
  for (const bad of ["http://10.0.0.5:9997", "https://127.0.0.1.example.org:9997", "http://127.0.0.1:9997/x", "http://a@127.0.0.1:9997", "9997"]) {
    assert.equal(mediaApi({ NBE_MEDIA_API: bad }, warn), null, bad);
  }
  assert.equal(warned.length, 5);

  const media = await mediaServer(t);
  const links = new GuestLinks();
  const calls = new GuestCalls({ api: `http://127.0.0.1:${media.port}`, links });
  let secret = "";
  media.lets = async (req) => {
    secret = req.token;
    return calls.admits(req);
  };
  assert.equal(await calls.clear("g1"), 0, "its own question is let in");
  assert.ok(secret.length >= 43, "32 random bytes");
  assert.equal(calls.admits({ action: "api", token: secret, ip: "10.0.0.5" }), false, "from this machine only");
  assert.equal(calls.admits({ action: "publish", token: secret, ip: "127.0.0.1", path: "g1", protocol: "webrtc" }), false, "it is no guest's link");
  assert.equal(calls.admits({ action: "api", token: `${secret}x`, ip: "127.0.0.1" }), false);
  assert.equal(calls.admits({ action: "api", token: "", ip: "127.0.0.1" }), false);
  assert.equal(calls.admits({ action: "api", ip: "127.0.0.1" }), false);
  assert.equal(new GuestCalls({ api: "http://127.0.0.1:1", links }).admits({ action: "api", token: secret, ip: "127.0.0.1" }), false, "another run's secret");
});

test("a control plane that is closed asks no more, and waits for no answer", async (t) => {
  const media = await mediaServer(t);
  const calls = new GuestCalls({ api: `http://127.0.0.1:${media.port}`, links: new GuestLinks() });
  media.calls.push({ id: "left", path: "g1" });
  media.silent = true;
  const waits = calls.clear("g1");
  const by = Date.now() + 5_000;
  while (media.asked === 0 && Date.now() < by) await new Promise((r) => setTimeout(r, 5));
  assert.equal(media.asked, 1);
  const closed = assert.rejects(waits, /aborted/);
  calls.close();
  await closed;
  media.silent = false;
  await assert.rejects(calls.clear("g1"), /closed/);
  assert.equal(media.asked, 1);
  assert.deepEqual(media.kicked, []);
});

test("DROP ends the call, tried again until it has; nobody is let in under the name while it goes on", async (t) => {
  const media = await mediaServer(t);
  const auditPath = join(tempDir("nbe-calls-audit-"), "audit.jsonl");
  const rows: AuditRecord[] = [];
  const audit = new AuditLog(auditPath);
  const record = audit.tryRecord.bind(audit);
  audit.tryRecord = (r) => (rows.push(r as AuditRecord), record(r));
  const warned: string[] = [];
  const state = new ControlPlaneState();
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { admin: "admin" } },
    audit,
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: (m) => void warned.push(m),
    acceptCommandsWithoutRenderNode: true,
    mediaApi: `http://127.0.0.1:${media.port}`,
  });
  t.after(() => server.close());
  const hook = (body: Record<string, unknown>): Promise<number> =>
    fetch(`http://127.0.0.1:${server.port}/nbe/v0.3/media/auth`, { method: "POST", body: JSON.stringify(body) }).then((r) => r.status);
  // The media server asks this control plane's own hook, as it does in a show.
  media.lets = async (req) => (await hook(req)) === 200;
  assert.equal(await hook({ action: "api", token: "guess", ip: "127.0.0.1" }), 401, "nobody else on this machine asks the API");

  const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: "Bearer admin", "x-nbe-role": "admin" } });
  t.after(() => ws.close());
  await new Promise<void>((res, rej) => (ws.once("open", () => res()), ws.once("error", rej)));
  const send = (command: string, payload: unknown): Promise<Record<string, unknown>> =>
    new Promise((res) => {
      const id = randomUUID();
      const hear = (b: WebSocket.RawData): void => {
        const f = JSON.parse(b.toString()) as Record<string, unknown>;
        if (f["requestId"] === id) (ws.off("message", hear), res(f));
      };
      ws.on("message", hear);
      ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
    });
  const until = async (what: string, ok: () => boolean): Promise<void> => {
    const by = Date.now() + 10_000;
    while (!ok()) {
      assert.ok(Date.now() < by, what);
      await new Promise((r) => setTimeout(r, 20));
    }
  };
  /** A guest sends: the hook is asked, and the call is in the list. */
  const join1 = async (token: string, id: string): Promise<number> => {
    const status = await hook({ action: "publish", protocol: "webrtc", path: "g1", token, ip: "10.0.0.9", id });
    if (status === 200) media.calls.push({ id, path: "g1" });
    return status;
  };
  const invite = async (): Promise<string> => ((await send("guest.link", { guestId: "g1" }))["data"] as { token: string }).token;

  // In before they are waited for: they stay.
  const first = await invite();
  assert.equal(await join1(first, "first"), 200);
  assert.equal((await send("guest.connect", { guestId: "g1", whipUrl: "http://127.0.0.1:1/g1/whip" }))["status"], "ok");
  assert.deepEqual(media.kicked, []);

  assert.equal((await send("guest.disconnect", { guestId: "g1" }))["status"], "ok");
  await until("the call ended", () => media.kicked.length === 1);
  assert.equal(media.calls.length, 0);
  assert.equal(await join1(first, "back"), 401, "and they are not back in on that invite");
  const ends = () => rows.filter((r) => r.event === "media.callEnded").map((r) => r.detail);
  await until("written down once it is gone from the list", () => ends().length > 0);
  assert.deepEqual(ends(), [{ guestId: "g1", calls: 1 }]);
  assert.deepEqual(warned, []);

  // The media server does not end it: DROP is done all the same, and the
  // name is given to nobody until it has.
  const second = await invite();
  assert.equal((await send("guest.connect", { guestId: "g1", whipUrl: "http://127.0.0.1:1/g1/whip" }))["status"], "ok");
  assert.equal(await join1(second, "second"), 200);
  media.refuses = 500;
  assert.equal((await send("guest.disconnect", { guestId: "g1" }))["status"], "ok");
  await until("the operator's log says so", () => warned.length === 1);
  assert.match(warned[0]!, /the call of g1 is not ended yet, and is tried again/);
  const third = await invite();
  const refused = await send("guest.connect", { guestId: "g1", whipUrl: "http://127.0.0.1:1/g1/whip" });
  assert.equal((refused["error"] as { code: string }).code, "E_FORBIDDEN_STATE");
  assert.match((refused["error"] as { message: string }).message, /the last call of g1 has not ended yet/);
  assert.equal(state.guests.has("g1"), false, "and nobody is waited for");
  media.refuses = 0;
  await until("tried again, by itself", () => media.kicked.includes("second"));
  assert.equal(warned.length, 1, "said once");
  assert.equal(await join1(third, "third"), 200);
  assert.equal((await send("guest.connect", { guestId: "g1", whipUrl: "http://127.0.0.1:1/g1/whip" }))["status"], "ok");
  assert.deepEqual(media.calls.map((c) => c.id), ["third"]);

  // One who is in the show is let alone, even one this control plane never
  // let in (it was started again since).
  media.calls.push({ id: "from-before", path: "g1" });
  const twice = await send("guest.connect", { guestId: "g1", whipUrl: "http://127.0.0.1:1/g1/whip" });
  assert.match((twice["error"] as { message: string }).message, /already connected/);
  assert.equal(media.calls.length, 2);

  // The invite they came in on is withdrawn: they go with it.
  const { jti, token } = (await send("guest.link", { guestId: "g1" }))["data"] as { jti: string; token: string };
  assert.equal(await join1(token, "fourth"), 200);
  assert.equal((await send("guest.revokeLink", { jti }))["status"], "ok");
  await until("the withdrawn invite's call ended", () => media.kicked.includes("fourth"));
  assert.ok(media.calls.some((c) => c.id === "third"), "the one in on an invite still good stays");
});

test("a guest is read only from the place of their own name", async () => {
  const state = new ControlPlaneState();
  const deps: DispatchDeps = { state, bridge: new MockRenderBridge(), persistence: { onDirty: () => {}, flushNow: () => {} } };
  const connect = (whipUrl: string) =>
    dispatch(deps, buildRegistry(deps), { connectionId: "c1", role: "admin", envelope: { v: "0.3", id: randomUUID(), command: "guest.connect", payload: { guestId: "g1", whipUrl } } });
  for (const at of ["g2/whip", "whip", "", "g1", "g1/whip?x=1", "g1/../g2/whip", "g1-return/whip", "live/g1/whip"]) {
    await assert.rejects(connect(`http://127.0.0.1:8889/${at}`), { code: "E_BAD_PAYLOAD" }, at);
  }
  assert.equal(state.guests.size, 0);
  await connect("http://127.0.0.1:8889/g1/whip");
  assert.equal(state.guests.has("g1"), true);
  // A name is a place there: never the program's, nor another guest's return.
  for (const guestId of ["live/first-show", "g1-return", "..", "g1/../live", "g1?x", "g1#", "g%31", "g 1", ""]) {
    const run = (command: string, payload: Record<string, unknown>) =>
      dispatch(deps, buildRegistry(deps), { connectionId: "c1", role: "admin", envelope: { v: "0.3", id: randomUUID(), command, payload } });
    await assert.rejects(run("guest.link", { guestId }), { code: "E_BAD_PAYLOAD" }, guestId);
    await assert.rejects(run("guest.connect", { guestId, whipUrl: `http://127.0.0.1:8889/${guestId}/whip` }), { code: "E_BAD_PAYLOAD" }, guestId);
  }
  assert.equal(state.guests.size, 1);
});

test("what the engine says while a guest's last call is ended is not undone when it then refuses the guest", async () => {
  const state = new ControlPlaneState();
  state.showState = "RUNNING";
  const deps: DispatchDeps = {
    state,
    bridge: new MockRenderBridge(),
    persistence: { onDirty: () => {}, flushNow: () => {} },
    awaitOutcome: async () => ({ kind: "refused", code: "E_BAD_PAYLOAD", reason: "no" }),
  };
  const calls = new GuestCalls({ api: null, links: state.guestLinks });
  // The next scene comes on by itself in the wait.
  calls.clear = async () => ((state.viewItem = "B2"), state.bump(), 0);
  deps.guestCalls = calls;
  const envelope = { v: "0.3" as const, id: randomUUID(), command: "guest.connect", payload: { guestId: "g1", whipUrl: "http://127.0.0.1:8889/g1/whip" } };
  const connect = (base?: number) =>
    dispatch(deps, buildRegistry(deps), { connectionId: "c1", role: "admin", envelope: { ...envelope, ...(base === undefined ? {} : { baseStateVersion: base }) } });
  await assert.rejects(connect(), /the render node refused guest\.connect/);
  assert.equal(state.viewItem, "B2", "still on");
  assert.equal(state.guests.has("g1"), false, "the guest's place is undone");
  await assert.rejects(connect(state.stateVersion), { code: "E_VERSION_CONFLICT" }, "asked of a show that is no longer so");
});
