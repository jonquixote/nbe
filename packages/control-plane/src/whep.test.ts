//! SPEC §9.6.4, AC-20 (v0.4.42 row 5; build order B3a): the program over
//! WHEP behind a controller token. A fake media server stands in for
//! MediaMTX's WHEP endpoint here (its status codes, `Location`, `ETag` and
//! `Accept-Patch`); `whep-mediamtx.e2e.ts` runs the real one.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createServer, type IncomingMessage } from "node:http";
import { readFileSync } from "node:fs";
import { WebSocket } from "ws";

import { AuditLog } from "./audit.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";
import { parseListen, whepConfig, whepTokenRole } from "./whep.js";

interface Seen {
  method: string;
  url: string;
  headers: IncomingMessage["headers"];
  body: string;
}

/** A media server answering as MediaMTX's WHEP endpoint does; `publishing` false makes the path unknown (404). */
async function fakeMedia(): Promise<{
  base: string;
  seen: Seen[];
  setPublishing: (on: boolean) => void;
  setNameless: (on: boolean) => void;
  close: () => Promise<void>;
}> {
  const seen: Seen[] = [];
  let publishing = true;
  let nameless = false;
  const srv = createServer((req, res) => {
    const chunks: Buffer[] = [];
    req.on("data", (c: Buffer) => chunks.push(c));
    req.on("end", () => {
      seen.push({ method: req.method ?? "", url: req.url ?? "", headers: req.headers, body: Buffer.concat(chunks).toString("utf8") });
      if (!publishing) {
        res.writeHead(404);
        return res.end();
      }
      if (req.method === "POST" && req.url === "/live/first-show/whep" && nameless) {
        res.writeHead(201, { "content-type": "application/sdp", location: "/live/first-show/whep/../../x?y" });
        return res.end("v=0\r\n");
      }
      if (req.method === "POST" && req.url === "/live/first-show/whep") {
        res.writeHead(201, {
          "content-type": "application/sdp",
          location: "/live/first-show/whep/0b7e1c2a-55aa-4e0b-9d1e-6f1a2b3c4d5e",
          etag: '"abc"',
          "accept-patch": "application/trickle-ice-sdpfrag",
        });
        return res.end("v=0\r\no=answer\r\n");
      }
      if (req.method === "PATCH" && req.url === "/live/first-show/whep/0b7e1c2a-55aa-4e0b-9d1e-6f1a2b3c4d5e") {
        res.writeHead(204);
        return res.end();
      }
      if (req.method === "DELETE" && req.url === "/live/first-show/whep/0b7e1c2a-55aa-4e0b-9d1e-6f1a2b3c4d5e") {
        res.writeHead(200);
        return res.end();
      }
      res.writeHead(400);
      res.end();
    });
  });
  await new Promise<void>((r) => srv.listen(0, "127.0.0.1", () => r()));
  const port = (srv.address() as { port: number }).port;
  return {
    base: `http://127.0.0.1:${port}`,
    seen,
    setPublishing: (on) => {
      publishing = on;
    },
    setNameless: (on) => {
      nameless = on;
    },
    close: () => new Promise<void>((r) => srv.close(() => r())),
  };
}

const TOKENS = { "admin-tok": "admin", "mon-tok": "monitor", "render-tok": "render" } as const;

async function serve(whep: { mediaBase: string; programPath: string } | null, lan = true) {
  const auditPath = `${tempDir("nbe-whep-audit-")}/audit.jsonl`;
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { ...TOKENS } },
    audit: new AuditLog(auditPath),
    state: new ControlPlaneState(),
    persistence: { onDirty: () => {}, flushNow: () => {} },
    warn: () => {},
    whep,
    ...(lan ? { whepListen: { host: "127.0.0.1", port: 0 } } : {}),
  });
  const audit = (): Record<string, unknown>[] =>
    readFileSync(auditPath, "utf8")
      .split("\n")
      .filter((l) => l.length > 0)
      .map((l) => JSON.parse(l) as Record<string, unknown>)
      .filter((r) => r["event"] === "whep.session");
  return { server, audit };
}

const OFFER = "v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=recvonly\r\n";

function offer(base: string, token: string | null, body = OFFER, type = "application/sdp") {
  return fetch(`${base}/nbe/v0.3/whep/program`, {
    method: "POST",
    headers: { "content-type": type, ...(token === null ? {} : { authorization: `Bearer ${token}` }) },
    body,
  });
}

test("a controller's offer reaches the program's WHEP feed; the answer comes back with the session under /nbe/v0.3/whep", async () => {
  const media = await fakeMedia();
  const { server, audit } = await serve({ mediaBase: media.base, programPath: "live/first-show" });
  try {
    const base = `http://127.0.0.1:${server.port}`;
    const r = await offer(base, "mon-tok");
    assert.equal(r.status, 201);
    assert.equal(r.headers.get("content-type"), "application/sdp");
    assert.equal(r.headers.get("location"), "/nbe/v0.3/whep/program/0b7e1c2a-55aa-4e0b-9d1e-6f1a2b3c4d5e");
    assert.equal(r.headers.get("etag"), '"abc"');
    assert.equal(r.headers.get("accept-patch"), "application/trickle-ice-sdpfrag");
    assert.equal(r.headers.get("access-control-allow-origin"), "*");
    assert.equal(await r.text(), "v=0\r\no=answer\r\n");
    const post = media.seen.at(-1)!;
    assert.equal(post.url, "/live/first-show/whep");
    assert.equal(post.body, OFFER, "the offer as sent");
    assert.equal(post.headers["content-type"], "application/sdp");
    assert.equal(post.headers["authorization"], undefined, "the client's token is never forwarded");

    // The session's trickle and teardown, under the same check.
    const session = `${base}/nbe/v0.3/whep/program/0b7e1c2a-55aa-4e0b-9d1e-6f1a2b3c4d5e`;
    const patch = await fetch(session, {
      method: "PATCH",
      headers: { authorization: "Bearer mon-tok", "content-type": "application/trickle-ice-sdpfrag", "if-match": '"abc"' },
      body: "a=candidate:1 1 udp 1 192.0.2.1 9 typ host\r\n",
    });
    assert.equal(patch.status, 204);
    assert.equal(media.seen.at(-1)!.method, "PATCH");
    assert.equal(media.seen.at(-1)!.headers["if-match"], '"abc"');
    assert.equal(media.seen.at(-1)!.body, "a=candidate:1 1 udp 1 192.0.2.1 9 typ host\r\n");
    assert.equal((await fetch(session, { method: "DELETE" })).status, 401, "a teardown needs the token too");
    const del = await fetch(session, { method: "DELETE", headers: { authorization: "Bearer admin-tok" } });
    assert.equal(del.status, 200);
    assert.equal(media.seen.at(-1)!.method, "DELETE");

    const rows = audit();
    assert.ok(rows.some((r) => r["outcome"] === "ok" && r["reason"] === "session opened" && r["role"] === "monitor"), JSON.stringify(rows));
    assert.ok(rows.some((r) => r["reason"] === "session closed"), JSON.stringify(rows));
    assert.ok(!JSON.stringify(rows).includes("mon-tok"), "no token in the audit log");
  } finally {
    await server.close();
    await media.close();
  }
});

test("no token, an unknown one, or the render node's: 401 and the media server is not asked", async () => {
  const media = await fakeMedia();
  const { server, audit } = await serve({ mediaBase: media.base, programPath: "live/first-show" });
  try {
    const base = `http://127.0.0.1:${server.port}`;
    for (const token of [null, "nope", "render-tok"]) {
      const r = await offer(base, token);
      assert.equal(r.status, 401, String(token));
      assert.equal(r.headers.get("www-authenticate"), "Bearer");
    }
    assert.equal(media.seen.length, 0);
    assert.equal(audit().filter((r) => r["outcome"] === "rejected").length, 3);
    assert.equal(whepTokenRole({ ...TOKENS }, "admin-tok"), "admin");
    assert.equal(whepTokenRole({ ...TOKENS }, "render-tok"), null);
    assert.equal(whepTokenRole({ ...TOKENS }, ""), null);
  } finally {
    await server.close();
    await media.close();
  }
});

test("the program not publishing is 503; no feed configured is 503; the media server down is 502; the Preview is 503 until it has a feed", async () => {
  const media = await fakeMedia();
  const { server } = await serve({ mediaBase: media.base, programPath: "live/first-show" });
  const unconfigured = await serve(null, false);
  const down = await serve({ mediaBase: "http://127.0.0.1:9", programPath: "live/first-show" }, false);
  try {
    const base = `http://127.0.0.1:${server.port}`;
    media.setPublishing(false);
    const r = await offer(base, "admin-tok");
    assert.equal(r.status, 503);
    assert.match(await r.text(), /not publishing/);
    assert.equal((await offer(`http://127.0.0.1:${unconfigured.server.port}`, "admin-tok")).status, 503);
    assert.equal((await offer(`http://127.0.0.1:${down.server.port}`, "admin-tok")).status, 502);
    const pv = await fetch(`${base}/nbe/v0.3/whep/preview`, {
      method: "POST",
      headers: { authorization: "Bearer admin-tok", "content-type": "application/sdp" },
      body: OFFER,
    });
    assert.equal(pv.status, 503);
    assert.match(await pv.text(), /no Preview feed/);
    assert.equal((await offer(base, "admin-tok", OFFER, "text/plain")).status, 415);
    assert.equal((await offer(base, "admin-tok", "x".repeat(70 * 1024))).status, 413);
    const get = await fetch(`${base}/nbe/v0.3/whep/program`, { headers: { authorization: "Bearer admin-tok" } });
    assert.equal(get.status, 405);
    const pre = await fetch(`${base}/nbe/v0.3/whep/program`, { method: "OPTIONS" });
    assert.equal(pre.status, 204, "a browser's preflight needs no token");
    assert.match(pre.headers.get("access-control-allow-headers") ?? "", /authorization/);
  } finally {
    await server.close();
    await unconfigured.server.close();
    await down.server.close();
    await media.close();
  }
});

test("the LAN listener serves the WHEP routes and nothing else: no status, no control socket", async () => {
  const media = await fakeMedia();
  const { server } = await serve({ mediaBase: media.base, programPath: "live/first-show" });
  try {
    assert.ok(server.whepPort !== undefined && server.whepPort !== server.port);
    const lan = `http://127.0.0.1:${server.whepPort}`;
    assert.equal((await offer(lan, "mon-tok")).status, 201, "the program, from the LAN listener");
    assert.equal((await fetch(`${lan}/nbe/v0.3/status`)).status, 404);
    assert.equal((await fetch(`${lan}/nbe/v0.3/media/auth`, { method: "POST", body: "{}" })).status, 404);
    const ws = new WebSocket(`ws://127.0.0.1:${server.whepPort}/nbe/v0.3`, {
      headers: { authorization: "Bearer admin-tok", "x-nbe-role": "admin" },
    });
    const outcome = await new Promise<string>((res) => {
      ws.once("open", () => res("open"));
      ws.once("error", () => res("refused"));
    });
    assert.equal(outcome, "refused", "no control socket on the LAN listener");
    // The main listener still serves the routes, and its status.
    assert.equal((await fetch(`http://127.0.0.1:${server.port}/nbe/v0.3/status`)).status, 200);
  } finally {
    await server.close();
    await media.close();
  }
});

test("the environment names the feed and the LAN listener", () => {
  assert.equal(whepConfig({}), null, "no path, no feed");
  assert.deepEqual(whepConfig({ NBE_WHEP_PROGRAM_PATH: "/live/first-show/" }), {
    mediaBase: "http://127.0.0.1:8889",
    programPath: "live/first-show",
  });
  assert.deepEqual(whepConfig({ NBE_WHEP_PROGRAM_PATH: "p", NBE_WHEP_MEDIA: "http://127.0.0.1:18889/" }), {
    mediaBase: "http://127.0.0.1:18889",
    programPath: "p",
  });
  assert.deepEqual(parseListen("0.0.0.0:8463"), { host: "0.0.0.0", port: 8463 });
  assert.deepEqual(parseListen("[::]:8463"), { host: "::", port: 8463 });
  for (const bad of [undefined, "", "8463", "host:", "host:0", "host:70000", "a:b"]) {
    assert.equal(parseListen(bad), null, String(bad));
  }
});

test("a session id is a plain token both ways: a request naming anything else is 404 unasked, and an answer naming none is 502", async () => {
  const media = await fakeMedia();
  const { server } = await serve({ mediaBase: media.base, programPath: "live/first-show" }, false);
  try {
    const base = `http://127.0.0.1:${server.port}`;
    for (const bad of ["a.b", "a%2F..%2F..%2Fv3%2Fpaths", "x".repeat(129)]) {
      const r = await fetch(`${base}/nbe/v0.3/whep/program/${bad}`, { method: "DELETE", headers: { authorization: "Bearer admin-tok" } });
      assert.equal(r.status, 404, bad);
    }
    assert.equal(media.seen.length, 0, "the media server is not asked about a session id that is not one");
    media.setNameless(true);
    const r = await offer(base, "admin-tok");
    assert.equal(r.status, 502);
    assert.match(await r.text(), /named no session/);
  } finally {
    await server.close();
    await media.close();
  }
});
