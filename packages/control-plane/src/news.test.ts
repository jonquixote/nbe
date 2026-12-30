//! The feeds the ticker follows (SPEC v0.4.46 row 71, §16.7a): asked by turns,
//! kept over a fault, and never led into this network by a server out there.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { IntoThisNetwork, TooLong, type Answer, type Reach } from "./feed-reach.js";
import { FEEDS_MOST, News } from "./news.js";
import { tempDir } from "./test-tmp.js";

const POST = "https://post.example/rss";
const CITY = "https://city.example/atom";
const rss = (name: string, ...titles: string[]) => `<rss><channel><title>${name}</title>${titles.map((t) => `<item><title>${t}</title></item>`).join("")}</channel></rss>`;
const QUICK = { everyMs: 30, mostMs: 60, againMs: 10, patienceMs: 200 };

const says = (body: string, headers: Record<string, string> = {}): Answer => ({ status: 200, headers, body: new TextEncoder().encode(body) });
const only = (status: number, headers: Record<string, string> = {}): Answer => ({ status, headers, body: new Uint8Array(0) });

/** What each address answers now, and how it was asked. */
function web(says: Record<string, () => Answer | Promise<Answer>>) {
  const asked: Array<{ url: string; near: boolean; headers: Record<string, string> }> = [];
  const reach: Reach = async (url, { near, headers, signal }) => {
    asked.push({ url, near, headers });
    const answer = says[url];
    if (answer === undefined) throw new Error("ENOTFOUND");
    return await Promise.race([answer(), new Promise<never>((_, no) => signal.addEventListener("abort", () => no(signal.reason as Error)))]);
  };
  return { asked, reach, says };
}

async function until(is: () => boolean, what: string): Promise<void> {
  for (const end = Date.now() + 5000; !is(); ) {
    assert.ok(Date.now() < end, what);
    await new Promise((r) => setTimeout(r, 5));
  }
}

test("the headlines of the feeds that are on, by turns, and the same words once", async () => {
  const { reach } = web({ [POST]: () => says(rss("The Post", "Storm", "Bridge", "Ferry")), [CITY]: () => says(rss("City", "Storm", "Fair")) });
  const news = new News(null, reach, QUICK);
  let told = 0;
  news.to(() => told++);
  assert.deepEqual(news.headlines(), []);
  news.set("post.example/rss");
  assert.equal(news.headlines(), null, "it is being read");
  news.set(CITY);
  await until(() => news.headlines() !== null, "both are read");
  assert.deepEqual(news.headlines()!.map((h) => h.text), ["Storm", "Bridge", "Fair", "Ferry"]);
  assert.deepEqual(news.view().map((f) => [f.name, f.on, f.state, f.headlines]), [["The Post", true, "open", 3], ["City", true, "open", 2]]);
  news.set(POST, false);
  assert.deepEqual(news.headlines()!.map((h) => h.text), ["Storm", "Fair"]);
  await new Promise((r) => setTimeout(r, 0));
  const then = told;
  await new Promise((r) => setTimeout(r, 100));
  assert.equal(told, then, "nothing new is no news");
  news.remove(CITY);
  assert.deepEqual(news.view().map((f) => f.name), ["The Post"]);
  assert.throws(() => news.remove(CITY), /does not follow/);
  news.close();
});

test("a feed is asked for what is new, and keeps its headlines when it cannot be reached", async () => {
  const w = web({ [POST]: () => says(rss("The Post", "Storm"), { etag: '"1"', "last-modified": "Sun, 27 Dec 2026 10:00:00 GMT" }) });
  const news = new News(null, w.reach, QUICK);
  news.to(() => {});
  news.set(POST);
  await until(() => news.view()[0]!.state === "open", "it is read");
  assert.deepEqual(w.asked[0]!.headers, {});
  w.says[POST] = () => only(304);
  const n = w.asked.length;
  await until(() => w.asked.length > n + 1, "it is asked again");
  assert.deepEqual([w.asked.at(-1)!.headers["if-none-match"], w.asked.at(-1)!.headers["if-modified-since"]], ['"1"', "Sun, 27 Dec 2026 10:00:00 GMT"]);
  assert.equal(news.view()[0]!.state, "open");
  for (const [answer, why] of [
    [() => only(404), "there is no feed at its address"],
    [() => only(403), "it does not let this Mac read it"],
    [() => only(503), "its server has a fault (503)"],
    [() => says("<!doctype html><html></html>"), "what is there is no news feed"],
    [() => Promise.reject(new TooLong()), "it is too long for a ticker"],
    [() => Promise.reject(new IntoThisNetwork()), "its address leads into this network"],
    [() => new Promise<Answer>(() => {}), "it cannot be reached"],
  ] as const) {
    w.says[POST] = answer;
    await until(() => news.view()[0]!.why === why, why);
    assert.deepEqual([news.view()[0]!.state, news.headlines()!.map((h) => h.text)], ["away", ["Storm"]]);
  }
  w.says[POST] = () => says(rss("The Post", "Calm"));
  await until(() => news.view()[0]!.state === "open", "it is back");
  assert.deepEqual([news.view()[0]!.why, news.headlines()!.map((h) => h.text)], [undefined, ["Calm"]]);
  news.close();
});

test("a server out there does not lead this Mac into its own network; one that has moved is followed", async () => {
  const to = (location: string) => () => only(302, { location });
  const w = web({ [POST]: to("/moved"), "https://post.example/moved": () => says(rss("The Post", "Storm")) });
  const news = new News(null, w.reach, QUICK);
  news.to(() => {});
  news.set(POST);
  await until(() => news.view()[0]!.state === "open", "it is followed");
  for (const [location, why] of [["http://127.0.0.1:8462/", "its address leads into this network"], ["file:///etc/passwd", "its address leads nowhere"], [POST, "its address leads nowhere"]] as const) {
    w.says[POST] = to(location);
    await until(() => news.view()[0]!.why === why, `${location}: ${why}`);
  }
  assert.ok(w.asked.every((a) => a.url.startsWith("https://post.example/") && !a.near), JSON.stringify(w.asked));
  news.close();
  // The operator's own address in it is another matter.
  const own = web({ "http://localhost:8080/my.rss": to("/other.rss"), "http://localhost:8080/other.rss": () => says(rss("Mine", "Hello")) });
  const mine = new News(null, own.reach, QUICK);
  mine.to(() => {});
  mine.set("localhost:8080/my.rss");
  await until(() => mine.view()[0]!.state === "open", "it is read");
  assert.ok(own.asked.every((a) => a.near));
  // It speaks for itself, and for nothing else in here; out there it is as any other.
  own.says["http://localhost:8080/my.rss"] = to("http://192.168.0.1/admin");
  await until(() => mine.view()[0]!.why === "its address leads into this network", "it leads elsewhere in here");
  own.says["http://localhost:8080/my.rss"] = to(POST);
  own.says[POST] = to("http://localhost:8080/other.rss");
  await until(() => mine.view()[0]!.state === "open", "it leads out and back to itself");
  assert.deepEqual([...new Set(own.asked.map((a) => `${new URL(a.url).host} ${a.near}`))].sort(), ["localhost:8080 true", "post.example false"]);
  mine.close();
});

test("the addresses are kept for the operator alone, and read again", async () => {
  const file = join(tempDir("news"), "nbe", "news.json");
  const { reach } = web({ [POST]: () => says(rss("The Post", "Storm")) });
  const news = new News(file, reach, QUICK);
  news.to(() => {});
  news.set(POST);
  news.set(CITY, false);
  await until(() => news.view()[0]!.state === "open", "it is read");
  assert.equal(statSync(file).mode & 0o777, 0o600);
  assert.deepEqual(JSON.parse(readFileSync(file, "utf8")), { feeds: [{ url: POST, on: true, name: "The Post" }, { url: CITY, on: false }] });
  assert.throws(() => news.set("ftp://x.example/"), /not the address of a news feed/);
  for (let i = 2; i < FEEDS_MOST; i++) news.set(`https://f${i}.example/`, false);
  assert.throws(() => news.set("https://more.example/"), /up to 6 feeds/);
  news.close();
  const again = new News(file, reach, QUICK);
  assert.deepEqual(again.view().map((f) => [f.name, f.on, f.state]).slice(0, 2), [["The Post", true, "reading"], ["city.example", false, "reading"]]);
  assert.equal(again.headlines(), null, "what there was stays until it has been read");
  again.close();
  writeFileSync(file, '{"feeds":[{"url":"file:///etc/passwd"},null,{"url":"https://a.example/"}]}');
  const some = new News(file, reach, QUICK);
  assert.deepEqual(some.view().map((f) => f.url), ["https://a.example/"]);
  some.close();
});

test("with nothing given it asks over the network itself", async () => {
  const news = new News(null);
  assert.deepEqual(news.view(), []);
  news.close();
});
