//! SPEC v0.4.46 row 19: the guest portal. A fake media server stands in for
//! MediaMTX's WHIP and WHEP endpoints here (its status codes, `Location`,
//! `ETag`, its answer's ICE candidates); the end-to-end file runs the real
//! one with a real WebRTC client.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createHmac, randomUUID } from "node:crypto";
import { createServer, type IncomingMessage } from "node:http";
import { join } from "node:path";
import { WebSocket } from "ws";

import { AuditLog, type AuditRecord } from "./audit.js";
import { GuestLinks, mediaAuthDecision, REFUSALS_PER_WINDOW } from "./guest-links.js";
import { guestAddress, guestPortalConfig, iceServersFor, relayOnlyAnswer, type GuestPortalConfig } from "./guest-portal.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";

const SECRET = Buffer.alloc(32, 7);
const clock = (start = 1_000_000) => {
  let t = start;
  return { now: () => t, advance: (s: number) => void (t += s) };
};

// An answer as MediaMTX writes one, with every kind of candidate a media
// server can offer: a LAN host, loopback, a STUN-learned public address, a
// TCP host, and a relay.
const ANSWER = [
  "v=0",
  "o=- 1 1 IN IP4 0.0.0.0",
  "s=-",
  "t=0 0",
  "m=video 9 UDP/TLS/RTP/SAVPF 96",
  "c=IN IP4 0.0.0.0",
  "a=candidate:1 1 udp 2130706431 192.168.1.20 8189 typ host",
  "a=candidate:2 1 udp 2130706431 127.0.0.1 8189 typ host",
  "a=candidate:3 1 udp 1694498815 198.51.100.4 8189 typ srflx raddr 192.168.1.20 rport 8189",
  "a=candidate:4 1 tcp 1671430143 192.168.1.20 8189 typ host tcptype passive",
  "a=candidate:5 1 udp 16777215 203.0.113.9 3478 typ relay raddr 0.0.0.0 rport 0",
  "a=end-of-candidates",
  "a=sendonly",
  "",
].join("\r\n");

test("a relay link's answer keeps a relay's candidates and loopback's, and no other address of this Mac's", () => {
  const out = relayOnlyAnswer(ANSWER);
  const candidates = out.split("\r\n").filter((l) => l.startsWith("a=candidate:"));
  assert.deepEqual(
    candidates.map((l) => l.split(" ")[4]),
    ["127.0.0.1", "203.0.113.9"],
    "the LAN address, the public address and the TCP host are gone",
  );
  for (const addr of ["192.168.1.20", "198.51.100.4"]) assert.ok(!out.includes(` ${addr} `), `${addr} appears nowhere in a candidate`);
  assert.ok(out.includes("a=end-of-candidates\r\na=sendonly\r\n"), "every other line kept, in order, with its CRLF");
  assert.equal(relayOnlyAnswer(ANSWER.replaceAll("\r\n", "\n")).includes("\r"), false, "a LF answer stays LF");
});

test("the guest's address is the connection's; a proxy's X-Forwarded-For counts only when trusted, and only its own last entry", () => {
  const req = (remote: string, xff?: string | string[]) =>
    ({ socket: { remoteAddress: remote }, headers: xff === undefined ? {} : { "x-forwarded-for": xff } }) as unknown as IncomingMessage;
  assert.equal(guestAddress(req("::ffff:203.0.113.5"), false), "203.0.113.5", "an IPv4-mapped address reads as IPv4");
  assert.equal(guestAddress(req("127.0.0.1", "198.51.100.7"), false), "127.0.0.1", "untrusted: the header is ignored");
  assert.equal(guestAddress(req("127.0.0.1", "198.51.100.7"), true), "198.51.100.7", "trusted: the tunnel's word");
  assert.equal(
    guestAddress(req("127.0.0.1", "127.0.0.1, 198.51.100.7"), true),
    "198.51.100.7",
    "a guest who sends the header themselves cannot pass as this machine: the proxy appended the real one",
  );
  assert.equal(guestAddress(req("127.0.0.1", ["10.0.0.1", "198.51.100.8"]), true), "198.51.100.8");
  assert.equal(guestAddress(req("127.0.0.1", ""), true), "127.0.0.1", "an empty header: the connection's");
});

test("a link's ICE servers: TURN for every link when configured, STUN as well only for a direct one; credentials end with the link", () => {
  const none: GuestPortalConfig = { mediaBase: "http://m", trustForwardedFor: false, stunUris: [], turn: null };
  assert.deepEqual(iceServersFor("g1", "relay", 2_000_000, none, 1_000_000), [], "nothing configured: none (a guest on this machine)");
  assert.deepEqual(iceServersFor("g1", "direct", 2_000_000, none, 1_000_000), []);
  const both: GuestPortalConfig = { ...none, stunUris: ["stun:stun.example.org:3478"], turn: { secret: "s3cret", uris: ["turns:turn.example.org:5349"] } };
  const relay = iceServersFor("g1", "relay", 1_003_600, both, 1_000_000);
  assert.equal(relay.length, 1, "a relay link gets no STUN: it would only learn this Mac's address");
  assert.deepEqual(relay[0]!.urls, ["turns:turn.example.org:5349"]);
  assert.equal(relay[0]!.username, "1003600:g1", "good until the link's own end");
  assert.equal(relay[0]!.credential, createHmac("sha1", "s3cret").update("1003600:g1").digest("base64"), "coturn's REST credential");
  const direct = iceServersFor("g1", "direct", 9_000_000, both, 1_000_000);
  assert.deepEqual(direct.map((s) => s.urls[0]), ["stun:stun.example.org:3478", "turns:turn.example.org:5349"], "direct first, the relay as the fallback");
  assert.equal(direct[1]!.username, `${1_000_000 + 86_400}:g1`, "never longer than a day");
  assert.deepEqual(
    guestPortalConfig({ NBE_TURN_SECRET: "x", NBE_TURN_URIS: " turn:a:3478 , turns:b:5349 ", NBE_STUN_URIS: "stun:c:3478", NBE_GUEST_TRUST_PROXY: "1", NBE_WHEP_MEDIA: "http://127.0.0.1:9/" }),
    { mediaBase: "http://127.0.0.1:9", trustForwardedFor: true, stunUris: ["stun:c:3478"], turn: { secret: "x", uris: ["turn:a:3478", "turns:b:5349"] } },
  );
  assert.equal(guestPortalConfig({ NBE_TURN_URIS: "turn:a" }).turn, null, "URIs without a secret: no TURN");
});

test("a link carries its posture, relay unless asked; inspecting it spends nothing and says why a dead one is dead", () => {
  const c = clock();
  const links = new GuestLinks(SECRET, c.now);
  const relay = links.issue("g1", { maxUses: 1 });
  const direct = links.issue("g2", { posture: "direct", ttlSec: 600 });
  assert.equal(relay.posture, "relay");
  assert.equal(links.postureOf(relay.token), "relay");
  assert.equal(links.postureOf(direct.token), "direct");
  assert.equal(links.postureOf("junk"), "relay", "a token that does not verify reads as relay");
  for (let i = 0; i < 5; i++) assert.equal(links.inspect(relay.token, "g1", "203.0.113.5").ok, true, "asking spends nothing");
  assert.deepEqual(links.inspect(relay.token, "g2"), { ok: false, reason: "the link is for g1, not g2" });
  assert.equal(links.admit(relay.token, "g1", "203.0.113.5").ok, true, "its one use is still there");
  assert.deepEqual(links.inspect(relay.token, "g1", "203.0.113.5"), { ok: false, reason: "no uses left" });
  assert.equal(links.admit(direct.token, "g2", "203.0.113.5").ok, true);
  assert.deepEqual(links.inspect(direct.token, "g2", "198.51.100.7"), { ok: false, reason: "the link is in use from another address" });
  c.advance(600);
  assert.deepEqual(links.inspect(direct.token, "g2", "203.0.113.5"), { ok: false, reason: "expired" });
  const third = links.issue("g3");
  links.revoke(third.jti);
  assert.deepEqual(links.inspect(third.token, "g3"), { ok: false, reason: "revoked" });
});

test("a guest hears their return with their link from the address they publish from, spending nothing; before they publish, or from elsewhere, they do not", () => {
  const links = new GuestLinks(SECRET);
  const l = links.issue("g1", { maxUses: 2 });
  const read = (path: string, ip: string, token = l.token) => mediaAuthDecision(links, { action: "read", protocol: "webrtc", path, ip, token });
  const early = read("g1-return", "203.0.113.5");
  assert.equal(early.allow, false, "nothing to hear before the guest has joined");
  assert.match(early.why, /has not published yet/);
  assert.equal(links.admit(l.token, "g1", "203.0.113.5").ok, true, "the guest joins (one of two uses)");
  for (let i = 0; i < 4; i++) assert.equal(read("g1-return", "203.0.113.5").allow, true, "their return, as often as they reconnect");
  assert.equal(links.admit(l.token, "g1", "203.0.113.5").ok, true, "the reads spent none: the second use is still there");
  const elsewhere = read("g1-return", "198.51.100.7");
  assert.equal(elsewhere.allow, false, "the link, leaked, hears nothing from another address");
  assert.match(elsewhere.why, /only from the address the guest publishes from/);
  assert.equal(read("g1", "203.0.113.5").allow, false, "the guest's own camera is not theirs to read back");
  assert.equal(read("g1", "127.0.0.1").allow, false, "nor anyone's on this machine with it");
  assert.equal(read("live/first-show", "203.0.113.5").allow, false, "a link hears its own return, not the program");
  const other = links.issue("g2");
  links.admit(other.token, "g2", "198.51.100.7");
  assert.equal(read("g1-return", "198.51.100.7", other.token).allow, false, "another guest's link does not hear g1's return");
  assert.equal(read("g2-return", "198.51.100.7", other.token).allow, true);
  links.revoke(l.jti);
  assert.match(read("g1-return", "203.0.113.5").why, /revoked/, "a kick ends the return too");
  assert.equal(
    mediaAuthDecision(links, { action: "read", protocol: "webrtc", path: "g1-return", ip: "127.0.0.1" }).allow,
    true,
    "this machine's own read (the board, no link) is unchanged",
  );
  // Fail closed: a read that carries a link is the link's to decide, from
  // loopback too (a portal behind a proxy it does not trust sees every
  // stranger as this machine).
  for (const tok of ["junk", other.token, l.token]) {
    const d = mediaAuthDecision(links, { action: "read", protocol: "webrtc", path: "g1-return", ip: "127.0.0.1", token: tok });
    assert.equal(d.allow, false, `a failed link from loopback does not fall through to the loopback read (${tok.slice(0, 4)})`);
    assert.match(d.why, /guest return refused/);
  }
});

// --- Through the control plane's guest listener ---

interface Seen {
  method: string;
  url: string;
  headers: IncomingMessage["headers"];
  body: string;
}

/** A media server answering as MediaMTX's WHIP and WHEP endpoints do; `status` overrides the POST's. */
async function fakeMedia(): Promise<{ base: string; seen: Seen[]; setStatus: (s: number) => void; close: () => Promise<void> }> {
  const seen: Seen[] = [];
  let status = 201;
  const srv = createServer((req, res) => {
    const chunks: Buffer[] = [];
    req.on("data", (c: Buffer) => chunks.push(c));
    req.on("end", () => {
      seen.push({ method: req.method ?? "", url: req.url ?? "", headers: req.headers, body: Buffer.concat(chunks).toString("utf8") });
      const m = /^\/([^/]+)\/(whip|whep)(\/.*)?$/.exec(req.url ?? "");
      if (m === null) {
        res.writeHead(404);
        return res.end();
      }
      if (req.method === "POST" && m[3] === undefined) {
        if (status !== 201) {
          res.writeHead(status);
          return res.end();
        }
        res.writeHead(201, {
          "content-type": "application/sdp",
          location: `/${m[1]}/${m[2]}/5e55-10n-${m[1]}`,
          etag: '"e1"',
          "accept-patch": "application/trickle-ice-sdpfrag",
          link: '<stun:stun.l.google.com:19302>; rel="ice-server"',
        });
        return res.end(ANSWER);
      }
      res.writeHead(req.method === "DELETE" ? 200 : 204);
      res.end();
    });
  });
  await new Promise<void>((r) => srv.listen(0, "127.0.0.1", () => r()));
  return {
    base: `http://127.0.0.1:${(srv.address() as { port: number }).port}`,
    seen,
    setStatus: (s) => void (status = s),
    close: () => new Promise<void>((r) => srv.close(() => r())),
  };
}

function send(ws: WebSocket, command: string, payload: Record<string, unknown>): Promise<Record<string, unknown>> {
  const id = randomUUID();
  return new Promise((resolve) => {
    const on = (raw: Buffer): void => {
      const msg = JSON.parse(raw.toString("utf8")) as Record<string, unknown>;
      if (msg["requestId"] !== id) return;
      ws.off("message", on);
      resolve(msg);
    };
    ws.on("message", on);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

async function portal(t: { after: (fn: () => unknown) => void }, config: Partial<GuestPortalConfig> = {}) {
  const media = await fakeMedia();
  const PRODUCER = `p-${randomUUID()}`;
  const rows: AuditRecord[] = [];
  const log = new AuditLog(join(tempDir("nbe-portal-audit-"), "audit.jsonl"));
  const orig = log.record.bind(log);
  log.record = (rec) => {
    const full = orig(rec);
    rows.push(full);
    return full;
  };
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [PRODUCER]: "producer" } },
    audit: log,
    state: new ControlPlaneState(),
    persistence: { onDirty: () => {}, flushNow: () => {} },
    guestListen: { host: "127.0.0.1", port: 0 },
    guestPortal: { mediaBase: media.base, trustForwardedFor: false, stunUris: [], turn: null, ...config },
  });
  const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, { headers: { authorization: `Bearer ${PRODUCER}`, "x-nbe-role": "producer" } });
  await new Promise<void>((r, j) => {
    ws.once("open", () => r());
    ws.once("error", j);
  });
  t.after(async () => {
    ws.terminate();
    await server.close();
    await media.close();
  });
  assert.ok(server.guestPort !== undefined && server.guestPort !== server.port, "the portal has its own listener");
  const link = async (payload: Record<string, unknown>) => {
    const r = await send(ws, "guest.link", payload);
    assert.equal(r["status"], "ok", JSON.stringify(r));
    return r["data"] as { token: string; jti: string; posture: string; maxUses: number };
  };
  return { base: `http://127.0.0.1:${server.guestPort}`, cp: `http://127.0.0.1:${server.port}`, media, rows, link };
}

const OFFER = "v=0\r\no=- 2 2 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=sendonly\r\n";
const post = (url: string, token: string | null, headers: Record<string, string> = {}, body = OFFER, type = "application/sdp") =>
  fetch(url, { method: "POST", headers: { "content-type": type, ...(token === null ? {} : { authorization: `Bearer ${token}` }), ...headers }, body });

test("the guest listener serves the portal's page and routes and nothing else of the control plane", async (t) => {
  const { base } = await portal(t);
  const page = await fetch(`${base}/guest`);
  assert.equal(page.status, 200);
  assert.match(page.headers.get("content-type") ?? "", /text\/html/);
  const csp = page.headers.get("content-security-policy") ?? "";
  assert.match(csp, /default-src 'none'/);
  assert.match(csp, /script-src 'self'/);
  assert.match(csp, /connect-src 'self'/, "the page talks to this origin only");
  assert.equal(page.headers.get("referrer-policy"), "no-referrer", "the link in the fragment never leaves as a referrer");
  const html = await page.text();
  assert.match(html, /<button id="join"/);
  assert.ok(!/https?:\/\//.test(html), "no third-party asset");
  const js = await fetch(`${base}/guest/portal.js`);
  assert.equal(js.status, 200);
  assert.match(js.headers.get("content-type") ?? "", /javascript/);
  assert.match(await js.text(), /history\.replaceState/, "the page strips the link from the address bar");
  const css = await fetch(`${base}/guest/portal.css`);
  assert.equal(css.status, 200);
  assert.match(await css.text(), /\[hidden\]\s*\{\s*display:\s*none\s*!important/, "a hidden section stays hidden whatever its display rule (MUTE and LEAVE before JOIN)");
  assert.equal((await fetch(`${base}/guest`, { method: "POST" })).status, 405);
  for (const path of ["/status", "/nbe/v0.3/whep/program", "/nbe/v0.3/media/auth", "/nbe/v0.3", "/captions.vtt", "/guest/../status", "/guest/x"]) {
    assert.equal((await fetch(`${base}${path}`)).status, 404, `${path} is not the portal's`);
  }
  const upgrade = new WebSocket(`ws://${base.slice(7)}/nbe/v0.3`);
  const outcome = await new Promise<string>((r) => {
    upgrade.once("open", () => r("open"));
    upgrade.once("error", () => r("refused"));
  });
  assert.equal(outcome, "refused", "no control socket on the guest listener");
});

test("the page's config: a good link's posture and ICE servers, spending nothing; a dead one is a 401 the page stops on", async (t) => {
  const { base, link, media } = await portal(t, { stunUris: ["stun:stun.example.org:3478"], turn: { secret: "s", uris: ["turns:turn.example.org:5349"] } });
  const relay = await link({ guestId: "g1", maxUses: 1 });
  assert.equal(relay.posture, "relay", "guest.link answers with the posture");
  const direct = await link({ guestId: "g2", posture: "direct" });
  assert.equal(direct.posture, "direct");
  const config = (token: string | null, id = "g1") =>
    fetch(`${base}/nbe/v0.3/guest/${id}/config`, { headers: token === null ? {} : { authorization: `Bearer ${token}` } });
  for (let i = 0; i < 3; i++) {
    const r = await config(relay.token);
    assert.equal(r.status, 200);
    const body = (await r.json()) as { posture: string; iceServers: Array<{ urls: string[] }> };
    assert.equal(body.posture, "relay");
    assert.deepEqual(body.iceServers.map((s) => s.urls[0]), ["turns:turn.example.org:5349"]);
  }
  const d = (await (await config(direct.token, "g2")).json()) as { iceServers: Array<{ urls: string[] }> };
  assert.deepEqual(d.iceServers.map((s) => s.urls[0]), ["stun:stun.example.org:3478", "turns:turn.example.org:5349"]);
  assert.equal((await config(null)).status, 401);
  assert.equal((await config("junk")).status, 401);
  assert.equal((await config(direct.token, "g1")).status, 401, "g2's link is not g1's");
  assert.equal((await config(relay.token, "nobody")).status, 404, "no link was issued for that guest");
  assert.equal(media.seen.length, 0, "asking reached the media server not once");
  // The one use, still there after three configs: the publish takes it.
  assert.equal((await post(`${base}/nbe/v0.3/guest/g1/whip`, relay.token)).status, 201);
});

test("a guest's offer reaches their own path with their link and their address; a relay link's answer hides this Mac's addresses, a direct one's does not", async (t) => {
  const { base, link, media, rows } = await portal(t);
  const relay = await link({ guestId: "g1" });
  const r = await post(`${base}/nbe/v0.3/guest/g1/whip`, relay.token);
  assert.equal(r.status, 201);
  assert.equal(r.headers.get("location"), "/nbe/v0.3/guest/g1/whip/5e55-10n-g1", "the session, under the portal");
  assert.equal(r.headers.get("etag"), '"e1"');
  assert.equal(r.headers.get("link"), null, "the media server's own ICE servers are not passed on");
  const answer = await r.text();
  assert.deepEqual(
    answer.split("\r\n").filter((l) => l.startsWith("a=candidate:")).map((l) => l.split(" ")[4]),
    ["127.0.0.1", "203.0.113.9"],
  );
  const up = media.seen[0]!;
  assert.equal(up.url, "/g1/whip");
  assert.equal(up.headers["authorization"], `Bearer ${relay.token}`, "the link goes on to the media server's hook");
  assert.equal(up.headers["x-forwarded-for"], "127.0.0.1", "the guest's address, the connection's");
  assert.equal(up.body, OFFER);

  const direct = await link({ guestId: "g2", posture: "direct" });
  const d = await post(`${base}/nbe/v0.3/guest/g2/whip`, direct.token);
  assert.equal((await d.text()).split("a=candidate:").length - 1, 5, "a direct link's answer, whole");

  const ret = await post(`${base}/nbe/v0.3/guest/g1/return`, relay.token);
  assert.equal(ret.status, 201);
  assert.equal(media.seen.at(-1)!.url, "/g1-return/whep", "the return is the guest's mix-minus path, over WHEP");
  assert.equal(ret.headers.get("location"), "/nbe/v0.3/guest/g1/return/5e55-10n-g1-return");
  assert.equal((await ret.text()).split("a=candidate:").length - 1, 2, "relay: the return's answer is filtered too");

  const patch = await fetch(`${base}/nbe/v0.3/guest/g1/whip/5e55-10n-g1`, {
    method: "PATCH",
    headers: { "content-type": "application/trickle-ice-sdpfrag", "if-match": '"e1"', authorization: `Bearer ${relay.token}` },
    body: "a=candidate:x",
  });
  assert.equal(patch.status, 204);
  assert.equal(media.seen.at(-1)!.url, "/g1/whip/5e55-10n-g1");
  assert.equal(media.seen.at(-1)!.headers["if-match"], '"e1"');
  const del = await fetch(`${base}/nbe/v0.3/guest/g1/return/5e55-10n-g1-return`, { method: "DELETE" });
  assert.equal(del.status, 200);
  assert.equal(media.seen.at(-1)!.url, "/g1-return/whep/5e55-10n-g1-return");

  const audited = rows.filter((x) => x.event === "guest.portal");
  assert.ok(audited.some((x) => x.outcome === "ok" && (x.detail as { route?: string }).route === "whip"));
  const all = JSON.stringify(rows);
  for (const tok of [relay.token, direct.token]) assert.ok(!all.includes(tok) && !all.includes(tok.split(".")[2]!), "no audit row carries a link");
});

test("a proxy's headers on a portal not told to trust one are refused before the media server is asked: every guest would be this machine", async (t) => {
  const { base, link, media, rows } = await portal(t);
  const l = await link({ guestId: "g1" });
  for (const h of ["x-forwarded-for", "forwarded", "x-real-ip", "cf-connecting-ip"]) {
    const r = await post(`${base}/nbe/v0.3/guest/g1/whip`, l.token, { [h]: "198.51.100.66" });
    assert.equal(r.status, 403, h);
    assert.match(await r.text(), /NBE_GUEST_TRUST_PROXY/);
    const c = await fetch(`${base}/nbe/v0.3/guest/g1/config`, { headers: { authorization: `Bearer ${l.token}`, [h]: "198.51.100.66" } });
    assert.equal(c.status, 403, `${h}: the config too`);
  }
  assert.equal(media.seen.length, 0, "nothing reached the media server");
  assert.ok(rows.some((x) => x.event === "guest.portal" && /not told to trust/.test(String(x.reason))));
  assert.equal((await fetch(`${base}/guest`, { headers: { "x-forwarded-for": "198.51.100.66" } })).status, 200, "the page itself is harmless");
  assert.equal((await post(`${base}/nbe/v0.3/guest/g1/whip`, l.token)).status, 201, "without the header, the same link joins");
});

test("behind a trusted tunnel the guest's address is the tunnel's last word", async (t) => {
  const { base, link, media } = await portal(t, { trustForwardedFor: true });
  const l = await link({ guestId: "g1" });
  await post(`${base}/nbe/v0.3/guest/g1/whip`, l.token, { "x-forwarded-for": "127.0.0.1, 203.0.113.5" });
  assert.equal(media.seen[0]!.headers["x-forwarded-for"], "203.0.113.5");
});

test("refusals: no link, a refused link and an unready show each say so; OPTIONS and a wrong type never reach the media server", async (t) => {
  const { base, link, media } = await portal(t);
  const l = await link({ guestId: "g1" });
  const url = `${base}/nbe/v0.3/guest/g1/whip`;
  assert.equal((await fetch(url, { method: "OPTIONS" })).status, 204);
  assert.equal((await post(url, l.token, {}, OFFER, "text/plain")).status, 415);
  assert.equal((await fetch(url, { method: "GET" })).status, 405);
  const none = await post(url, null);
  assert.equal(none.status, 401);
  assert.equal(media.seen.length, 0, "none of those asked the media server");
  assert.equal((await post(url, l.token, {}, "x".repeat(70 * 1024))).status, 413);
  media.setStatus(401);
  const refused = await post(url, l.token);
  assert.equal(refused.status, 401, "the hook's refusal is the page's: it stops and says so");
  assert.match(await refused.text(), /expired, been used up or been withdrawn/);
  media.setStatus(404);
  assert.equal((await post(url, l.token)).status, 503, "the media server has no such path yet");
  media.setStatus(500);
  assert.equal((await post(url, l.token)).status, 502);
});

test("a stranger's refusals at the portal are audited up to the bound per address, the last saying so, and every one is still refused", async (t) => {
  const { base, link, rows } = await portal(t);
  await link({ guestId: "g1" });
  for (let i = 0; i < REFUSALS_PER_WINDOW + 10; i++) {
    const r = await fetch(`${base}/nbe/v0.3/guest/g1/config`, { headers: { authorization: "Bearer junk.junk.junk" } });
    assert.equal(r.status, 401);
  }
  const refused = rows.filter((x) => x.event === "guest.portal" && x.outcome === "rejected");
  assert.equal(refused.length, REFUSALS_PER_WINDOW, "the log does not grow with the stranger's attempts");
  assert.match(String(refused.at(-1)!.reason), /further refusals from 127\.0\.0\.1 .* are not audited one by one/);
});
