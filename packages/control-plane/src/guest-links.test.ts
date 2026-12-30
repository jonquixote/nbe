//! Guest links (SPEC §9.6.1, §10.7 item 1; B0): the token, the ledger, the
//! media server's admission policy, the commands and the HTTP hook.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createHmac, randomUUID } from "node:crypto";
import { join } from "node:path";
import WebSocket from "ws";

import { AuditLog, type AuditRecord } from "./audit.js";
import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { GuestLinks, linkTokenId, mediaAuthDecision, RefusalAudit, REFUSALS_PER_WINDOW, REFUSAL_WINDOW_MS } from "./guest-links.js";
import { MockRenderBridge } from "./render-bridge.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";

const SECRET = Buffer.alloc(32, 7);
const clock = (start = 1_000_000) => {
  let t = start;
  return { now: () => t, advance: (s: number) => void (t += s) };
};

test("a link admits a publish to its own path, spends a use each time, and stops at its last", () => {
  const c = clock();
  const links = new GuestLinks(SECRET, c.now);
  const l = links.issue("g1", { ttlSec: 600, maxUses: 2 });
  assert.equal(l.maxUses, 2);
  assert.equal(l.expiresAt, new Date((1_000_000 + 600) * 1000).toISOString());
  assert.deepEqual(links.admit(l.token, "g1"), { ok: true, jti: l.jti, guestId: "g1" });
  assert.equal(links.admit(l.token, "g1").ok, true);
  assert.deepEqual(links.admit(l.token, "g1"), { ok: false, reason: "no uses left", jti: l.jti });
});

test("a link is refused for another guest's path, after it expires, and once revoked; a refusal spends nothing", () => {
  const c = clock();
  const links = new GuestLinks(SECRET, c.now);
  const l = links.issue("g1", { ttlSec: 60, maxUses: 1 });
  assert.deepEqual(links.admit(l.token, "g2"), { ok: false, reason: "the link is for g1, not g2", jti: l.jti });
  assert.equal(links.admit(l.token, "g1").ok, true, "the wrong-path try spent no use");

  const e = links.issue("g1", { ttlSec: 60, maxUses: 3 });
  c.advance(59);
  assert.equal(links.admit(e.token, "g1").ok, true, "inside its life");
  c.advance(1);
  assert.deepEqual(links.admit(e.token, "g1"), { ok: false, reason: "expired", jti: e.jti });

  const r = links.issue("g1");
  assert.equal(links.revoke(r.jti), "g1", "whose it was");
  assert.deepEqual(links.admit(r.token, "g1"), { ok: false, reason: "revoked", jti: r.jti });
  assert.equal(links.revoke(randomUUID()), null, "an unknown jti");
});

test("every link of one guest is revoked at once, and no other guest's (v0.4.46 row 79)", () => {
  const c = clock();
  const links = new GuestLinks(SECRET, c.now);
  const old = links.issue("g1", { ttlSec: 60 });
  c.advance(61);
  const [a, b, other] = [links.issue("g1"), links.issue("g1", { posture: "direct" }), links.issue("g2")];
  assert.equal(links.revokeAllOf("g1"), 2, "the one that ran out let nobody in already");
  for (const l of [old, a, b]) assert.equal(links.admit(l.token, "g1").ok, false);
  assert.deepEqual(links.admit(b.token, "g1"), { ok: false, reason: "revoked", jti: b.jti });
  assert.equal(links.admit(other.token, "g2").ok, true);
  assert.equal(links.admit(links.issue("g1").token, "g1").ok, true, "a new one is good");
});

test("a guest who is dropped, or waited for no more, gets in on no invite of theirs from before (v0.4.46 row 79)", async () => {
  const state = new ControlPlaneState();
  const deps: DispatchDeps = { state, bridge: new MockRenderBridge(), persistence: { onDirty: () => {}, flushNow: () => {} } };
  const run = async (command: string, payload: Record<string, unknown>) =>
    dispatch(deps, buildRegistry(deps), { connectionId: "c1", role: "producer", envelope: { v: "0.3", id: randomUUID(), command, payload } });
  const mint = async (guestId: string) => ((await run("guest.link", { guestId })) as unknown as { data: { token: string } }).data.token;
  const connect = (guestId: string) => run("guest.connect", { guestId, whipUrl: `http://127.0.0.1:8889/${guestId}/whip` });
  await connect("g1");
  const [first, second, other] = [await mint("g1"), await mint("g1"), await mint("g2")];
  await run("guest.disconnect", { guestId: "g1" });
  await connect("g1");
  for (const token of [first, second]) assert.equal(state.guestLinks.admit(token, "g1").ok, false, "waited for again, and the old invites are dead");
  assert.equal(state.guestLinks.admit(other, "g2").ok, true, "nobody else's");
  assert.equal(state.guestLinks.admit(await mint("g1"), "g1").ok, true, "the new one lets them in");
});

test("only an HS256 token signed by this control plane verifies: tampered, re-signed elsewhere, alg none and junk are refused", () => {
  const links = new GuestLinks(SECRET);
  const l = links.issue("g1");
  const [h, b, s] = l.token.split(".") as [string, string, string];
  const claims = JSON.parse(Buffer.from(b, "base64url").toString("utf8")) as Record<string, unknown>;

  const forged = Buffer.from(JSON.stringify({ ...claims, path: "g2", maxUses: 99 })).toString("base64url");
  assert.deepEqual(links.verify(`${h}.${forged}.${s}`), { ok: false, reason: "bad signature" });

  const other = new GuestLinks(Buffer.alloc(32, 9)).issue("g1");
  assert.deepEqual(links.admit(other.token, "g1"), { ok: false, reason: "bad signature" });

  const none = Buffer.from(JSON.stringify({ alg: "none", typ: "JWT" })).toString("base64url");
  assert.deepEqual(links.verify(`${none}.${b}.`), { ok: false, reason: "algorithm is not HS256" });

  // Signed correctly but never issued here (the ledger, not only the signature).
  const stray = Buffer.from(JSON.stringify({ ...claims, jti: randomUUID() })).toString("base64url");
  const sig = createHmac("sha256", SECRET).update(`${h}.${stray}`).digest("base64url");
  assert.equal(links.verify(`${h}.${stray}.${sig}`).ok, true);
  assert.equal((links.admit(`${h}.${stray}.${sig}`, "g1") as { reason: string }).reason, "not issued by this control plane");

  assert.deepEqual(links.verify("not-a-token"), { ok: false, reason: "not a JWT" });
  assert.deepEqual(links.verify("a.b.c"), { ok: false, reason: "not a JWT" });
});

test("the media server's admission policy: a guest's WHIP needs a link; loopback RTSP, RTMP and WebRTC reads pass; the rest is refused", () => {
  const links = new GuestLinks(SECRET);
  const l = links.issue("g1");
  const d = (r: Parameters<typeof mediaAuthDecision>[1]) => mediaAuthDecision(links, r);

  assert.equal(d({ action: "publish", protocol: "webrtc", path: "g1", ip: "203.0.113.5", token: l.token }).allow, true, "a guest with its link, from anywhere");
  assert.equal(d({ action: "publish", protocol: "webrtc", path: "g1", ip: "127.0.0.1", token: "" }).allow, false, "no link, even from this machine");
  assert.equal(d({ action: "publish", protocol: "webrtc", path: "g1", ip: "127.0.0.1", user: "a", password: "b" }).allow, false, "user and password are not a link");
  // A browser on the media server's publish page: the link is the password.
  assert.equal(d({ action: "publish", protocol: "webrtc", path: "g1", ip: "203.0.113.5", user: "guest", password: l.token }).allow, true, "the link as the page's password");
  assert.equal(d({ action: "publish", protocol: "webrtc", path: "g2", ip: "203.0.113.5", user: "guest", password: l.token }).allow, false, "as a password, still only its own path");
  assert.equal(d({ action: "publish", protocol: "webrtc", path: "g2", ip: "127.0.0.1", token: l.token }).allow, false, "another guest's path");

  for (const ip of ["127.0.0.1", "::1", "::ffff:127.0.0.1"]) {
    assert.equal(d({ action: "read", protocol: "rtsp", path: "g1", ip }).allow, true, `the engine's pull from ${ip}`);
  }
  assert.equal(d({ action: "publish", protocol: "rtsp", path: "g1-return", ip: "127.0.0.1" }).allow, true, "the engine's return");
  assert.equal(d({ action: "publish", protocol: "rtmp", path: "live/first-show", ip: "127.0.0.1" }).allow, true, "the program");
  assert.equal(d({ action: "read", protocol: "webrtc", path: "live/first-show", ip: "127.0.0.1" }).allow, true, "the board's picture");

  assert.equal(d({ action: "read", protocol: "rtsp", path: "g1", ip: "192.168.1.20" }).allow, false, "RTSP from off the machine");
  assert.equal(d({ action: "publish", protocol: "rtmp", path: "live/first-show", ip: "192.168.1.20" }).allow, false);
  assert.equal(d({ action: "read", protocol: "webrtc", path: "live/first-show", ip: "192.168.1.20" }).allow, false, "remote WHEP is B3's");
  assert.equal(d({ action: "api", protocol: "", ip: "127.0.0.1" }).allow, false);
  assert.equal(d({ action: "read", protocol: "hls", ip: "127.0.0.1" }).allow, false);
});

function send(ws: WebSocket, command: string, payload: Record<string, unknown>): Promise<Record<string, unknown>> {
  const id = randomUUID();
  return new Promise((resolve) => {
    const on = (buf: Buffer): void => {
      const m = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
      if (m["requestId"] !== id) return;
      ws.off("message", on);
      resolve(m);
    };
    ws.on("message", on);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

async function open(url: string, token: string, role: string): Promise<WebSocket> {
  const ws = new WebSocket(url, { headers: { authorization: `Bearer ${token}`, "x-nbe-role": role } });
  await new Promise<void>((resolve, reject) => {
    ws.once("open", () => resolve());
    ws.once("error", reject);
  });
  return ws;
}

test("guest.link and guest.revokeLink through the control plane, and its media auth hook, with the token in no audit row", async (t) => {
  const PRODUCER = `p-${randomUUID()}`;
  const OPERATOR = `o-${randomUUID()}`;
  const state = new ControlPlaneState();
  const rows: AuditRecord[] = [];
  const log = new AuditLog(join(tempDir("nbe-links-audit-"), "audit.jsonl"));
  const orig = log.record.bind(log);
  log.record = (rec) => {
    const full = orig(rec);
    rows.push(full);
    return full;
  };
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [PRODUCER]: "producer", [OPERATOR]: "operator" } },
    audit: log,
    state,
    persistence: { onDirty: () => {}, flushNow: () => {} },
  });
  t.after(() => server.close());
  const url = `ws://127.0.0.1:${server.port}/nbe/v0.3`;
  const producer = await open(url, PRODUCER, "producer");
  const operator = await open(url, OPERATOR, "operator");
  t.after(() => {
    producer.terminate();
    operator.terminate();
  });

  const refused = await send(operator, "guest.link", { guestId: "g1" });
  assert.equal((refused["error"] as { code: string }).code, "E_AUTH", "issuing a link is the producer's (admission is producer-gated)");

  const issued = await send(producer, "guest.link", { guestId: "g1", maxUses: 1 });
  assert.equal(issued["status"], "ok", JSON.stringify(issued));
  const data = issued["data"] as { guestId: string; path: string; jti: string; token: string; maxUses: number; expiresAt: string };
  assert.equal(data.path, "g1");
  assert.equal(data.maxUses, 1);

  const hook = (body: unknown, method = "POST") =>
    fetch(`http://127.0.0.1:${server.port}/nbe/v0.3/media/auth`, { method, ...(method === "POST" ? { body: JSON.stringify(body) } : {}) }).then((r) => r.status);
  const whip = { action: "publish", protocol: "webrtc", path: "g1", ip: "203.0.113.5", token: data.token };
  assert.equal(await hook({ ...whip, token: "" }), 401, "no link");
  assert.equal(await hook(whip), 200, "the link admits its guest");
  assert.equal(await hook(whip), 401, "one use, spent");
  assert.equal(await hook({ action: "read", protocol: "rtsp", path: "g1", ip: "127.0.0.1" }), 200, "the engine's pull");
  assert.equal(await hook({}, "GET"), 405);
  assert.equal(await hook("not json"), 400, "a JSON string is not a request: nothing admitted");

  const second = (await send(producer, "guest.link", { guestId: "g1" }))["data"] as { jti: string; token: string };
  const revoke = await send(operator, "guest.revokeLink", { jti: second.jti });
  assert.equal(revoke["status"], "ok", "the operator can revoke a link (a kick)");
  assert.equal(await hook({ ...whip, token: second.token }), 401, "revocation takes effect at once");
  assert.equal(((await send(operator, "guest.revokeLink", { jti: randomUUID() }))["error"] as { code: string }).code, "E_NOT_FOUND");

  const admissions = rows.filter((r) => r.event === "media.admission");
  assert.deepEqual(
    admissions.map((r) => `${r.outcome} ${r.tokenId === null ? "-" : "link"}`),
    ["rejected -", "ok link", "rejected link", "rejected link"],
    "each guest publish and each refusal audited; the engine's loopback pull is not",
  );
  assert.equal(admissions[1]!.tokenId, linkTokenId(data.jti));
  const all = JSON.stringify(rows);
  for (const tok of [data.token, second.token]) assert.ok(!all.includes(tok), "no audit row carries a link's token");
  for (const tok of [data.token, second.token]) assert.ok(!all.includes(tok.split(".")[2]!), "nor its signature");
});

// SPEC v0.4.45 row 8: hardening before a public show.
test("a link binds to the first address it admits: the guest's reconnects pass, anyone else with it is refused and spends nothing", () => {
  const links = new GuestLinks(SECRET);
  const l = links.issue("g1", { maxUses: 5 });
  const publish = (ip: string) => mediaAuthDecision(links, { action: "publish", protocol: "webrtc", path: "g1", ip, user: "guest", password: l.token });
  assert.equal(publish("203.0.113.5").allow, true, "the guest's first join binds it");
  const other = publish("198.51.100.7");
  assert.equal(other.allow, false, "the leaked link, from elsewhere");
  assert.match(other.why, /in use from another address/);
  assert.equal(publish("203.0.113.5").allow, true, "the guest's reconnect");
  assert.equal(publish("203.0.113.5").allow, true);
  assert.equal(publish("203.0.113.5").allow, true);
  assert.equal(publish("203.0.113.5").allow, true, "the refusal spent none of the five");
  assert.equal(publish("203.0.113.5").allow, false, "and then they are spent");
  // A refusal before the first admission binds nothing: the guest's own first join still binds.
  const m = links.issue("g2");
  assert.equal(links.admit(m.token, "g9", "198.51.100.7").ok, false, "wrong path");
  assert.equal(links.admit(m.token, "g2", "203.0.113.9").ok, true);
});

test("a guest's own camera is never read over WebRTC, even from this machine; their return and the program are", () => {
  const links = new GuestLinks(SECRET);
  const d = (path: string) => mediaAuthDecision(links, { action: "read", protocol: "webrtc", path, ip: "127.0.0.1" });
  assert.equal(d("g1").allow, true, "no link issued for g1 yet: not a guest's path");
  links.issue("g1");
  const g1 = d("g1");
  assert.equal(g1.allow, false, "behind a local tunnel every reader is this machine: a guest before air is no one's to watch");
  assert.match(g1.why, /guest's own camera/);
  assert.equal(d("g1-return").allow, true, "the guest hears the show");
  assert.equal(d("live/first-show").allow, true, "the board's program picture");
  assert.equal(mediaAuthDecision(links, { action: "read", protocol: "rtsp", path: "g1", ip: "127.0.0.1" }).allow, true, "the engine's pull is RTSP");
});

test("an address's refusals are audited one by one up to the bound in a window, the last of them saying so, then again in the next window", () => {
  let now = 0;
  const audit = new RefusalAudit(() => now);
  const seen: string[] = [];
  for (let i = 0; i < REFUSALS_PER_WINDOW + 5; i++) seen.push(audit.refused("198.51.100.7"));
  assert.equal(seen.filter((x) => x === "audit").length, REFUSALS_PER_WINDOW - 1);
  assert.equal(seen[REFUSALS_PER_WINDOW - 1], "audit-last");
  assert.ok(seen.slice(REFUSALS_PER_WINDOW).every((x) => x === "skip"));
  assert.equal(audit.refused("203.0.113.5"), "audit", "another address has its own count");
  now += REFUSAL_WINDOW_MS;
  assert.equal(audit.refused("198.51.100.7"), "audit", "a new window");
});

test("through the server: refusals past the bound write no audit rows, and every request is still decided", async (t) => {
  const PRODUCER = `p-${randomUUID()}`;
  const rows: AuditRecord[] = [];
  const log = new AuditLog(join(tempDir("nbe-links-throttle-"), "audit.jsonl"));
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
  });
  t.after(() => server.close());
  const hook = (body: unknown) =>
    fetch(`http://127.0.0.1:${server.port}/nbe/v0.3/media/auth`, { method: "POST", body: JSON.stringify(body) }).then((r) => r.status);
  const attempts = REFUSALS_PER_WINDOW + 10;
  for (let i = 0; i < attempts; i++) {
    assert.equal(await hook({ action: "publish", protocol: "webrtc", path: "g1", ip: "198.51.100.7", password: `guess-${i}` }), 401);
  }
  // A flood from this machine (a tunnel's address) does not stop the engine's own pull.
  for (let i = 0; i < attempts; i++) await hook({ action: "publish", protocol: "webrtc", path: "g1", ip: "127.0.0.1", password: "x" });
  assert.equal(await hook({ action: "read", protocol: "rtsp", path: "g1", ip: "127.0.0.1" }), 200);
  const refusals = rows.filter((r) => r.event === "media.admission" && r.remote === "198.51.100.7");
  assert.equal(refusals.length, REFUSALS_PER_WINDOW, `${attempts} refused, ${REFUSALS_PER_WINDOW} audited`);
  assert.match(String(refusals.at(-1)!.reason), /further refusals from 198\.51\.100\.7 in this 60 s are not audited one by one/);
});
