//! Where a feed is (SPEC v0.4.46 row 71, §16.7a): an address as it is typed,
//! and no stranger's name that leads into this network.

import { after, test } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { gzipSync } from "node:zlib";

import { farOnly, FEED_BYTES_MOST, feedAddress, IntoThisNetwork, isNear, reach, TooLong } from "./feed-reach.js";

const server = createServer((req, res) => {
  if (req.url === "/moved") return void res.writeHead(302, { location: "/feed" }).end("gone");
  if (req.url === "/packed") return void res.writeHead(200, { "content-encoding": "gzip", etag: '"1"' }).end(gzipSync("<rss/>"));
  if (req.url === "/bomb") return void res.writeHead(200, { "content-encoding": "gzip" }).end(gzipSync(Buffer.alloc(FEED_BYTES_MOST + 1)));
  if (req.url === "/odd") return void res.writeHead(200, { "content-encoding": "constructor" }).end("<rss/>");
  if (req.url === "/broken") return void res.writeHead(200, { "content-encoding": "gzip" }).end("no gzip");
  if (req.url === "/never") return;
  res.end(JSON.stringify(req.headers));
});
const at = new Promise<string>((ready) => server.listen(0, "127.0.0.1", () => ready(`http://127.0.0.1:${(server.address() as AddressInfo).port}`)));
after(() => {
  server.close();
  server.closeAllConnections();
});
const ask = async (path: string, near = true, signal = AbortSignal.timeout(5000)) => reach(`${await at}${path}`, { near, signal, headers: { "if-none-match": '"0"' } });

test("an address is one of the web, as it is typed or whole", () => {
  assert.equal(feedAddress(" feeds.example.org/news.xml "), "https://feeds.example.org/news.xml");
  assert.equal(feedAddress("feed://example.org/a#top"), "https://example.org/a");
  assert.equal(feedAddress("feed:https://example.org/a"), "https://example.org/a");
  assert.equal(feedAddress("localhost:8080/my.rss"), "http://localhost:8080/my.rss");
  for (const none of ["", "news", "http://router/", "file:///etc/passwd", "javascript:alert(1)", "https://me:word@example.org/", "two words.org", `https://a.b/${"x".repeat(2000)}`]) assert.equal(feedAddress(none), null, none);
});

test("this Mac and its network are known by every way to write them", () => {
  for (const near of ["localhost", "localhost.", "127.0.0.1:8462", "127.0.0.1.", "10.1.2.3", "192.168.0.1", "172.20.0.1", "100.100.1.1", "169.254.169.254", "0.0.0.0", "224.0.0.251", "2130706433", "0x7f.1", "[::1]", "[::]", "[fe80::1]", "[fd00::1]", "[::ffff:127.0.0.1]", "[64:ff9b::10.0.0.1]", "[2002:c0a8:1::]", "studio.local", "studio.local.", "router", "nas.lan"]) assert.ok(isNear(`http://${near}/`), near);
  for (const far of ["example.org", "example.org.", "172.32.0.1", "8.8.8.8", "localhost.example.org", "[2606:4700::1111]", "[64:ff9b::8.8.8.8]"]) assert.ok(!isNear(`https://${far}/`), far);
});

test("a name that leads into this network is no name of a feed out there", async () => {
  const look = (all: boolean) => new Promise((done) => farOnly("localhost", { all }, (e) => done(e)));
  for (const all of [true, false]) assert.ok((await look(all)) instanceof IntoThisNetwork);
  await assert.rejects(ask("/feed", false), IntoThisNetwork);
});

test("one look: what is there, plain or packed, and no more of it than a feed is", async () => {
  const plain = await ask("/feed");
  const { "user-agent": who, "if-none-match": tag, ...sent } = JSON.parse(new TextDecoder().decode(plain.body)) as Record<string, string>;
  assert.deepEqual([plain.status, who, tag], [200, "nbe-ticker", '"0"']);
  assert.deepEqual(Object.keys(sent).sort(), ["accept", "accept-encoding", "connection", "host"], "nothing of the operator's is in it");
  const packed = await ask("/packed");
  assert.deepEqual([new TextDecoder().decode(packed.body), packed.headers["etag"]], ["<rss/>", '"1"']);
  const moved = await ask("/moved");
  assert.deepEqual([moved.status, moved.headers["location"], moved.body.length], [302, "/feed", 0], "it is not followed here");
  await assert.rejects(ask("/bomb"), TooLong);
  await assert.rejects(ask("/broken"));
  await assert.rejects(ask("/odd"), /packed in a way/);
  await assert.rejects(ask("/never", true, AbortSignal.timeout(100)));
});
