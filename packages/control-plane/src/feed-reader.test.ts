//! The headlines of a feed (SPEC v0.4.46 row 71, §16.7a): what the web has, in
//! the ways it has them, and what must never be on the air of it.

import { test } from "node:test";
import assert from "node:assert/strict";

import { decoded, HEADLINE_CHARS, HEADLINES_MOST, NoFeed, plain, readFeed, shortened } from "./feed-reader.js";

const texts = (body: string) => readFeed(body).lines.map((l) => l.text);
const rss = (items: string, channel = "") => `<?xml version="1.0"?><rss version="2.0"><channel><title>The Harbour Post</title>${channel}${items}</channel></rss>`;

test("RSS 2.0: its name, its stories in its order, by their own ids", () => {
  const read = readFeed(rss(`
    <item><title>Bridge opens after storm</title><link>https://example.org/1</link><guid isPermaLink="false">post-1</guid><description>More of it.</description></item>
    <item><media:title>A picture's name</media:title><title><![CDATA[Ferry & rail share a ticket]]></title><link>https://example.org/2</link></item>`,
  "<image><title>Not the name</title></image><ttl>15</ttl>"));
  assert.deepEqual(read, {
    name: "The Harbour Post",
    lines: [{ id: "post-1", text: "Bridge opens after storm" }, { id: "https://example.org/2", text: "Ferry & rail share a ticket" }],
    minutes: 15,
  });
});

test("RSS 1.0, Atom and JSON Feed are read as well", () => {
  assert.deepEqual(readFeed('<rdf:RDF xmlns="http://purl.org/rss/1.0/"><channel rdf:about="x"><title>Old Post</title></channel><item rdf:about="x"><title>One</title></item><item><title>Two</title></item></rdf:RDF>'),
    { name: "Old Post", lines: [{ id: "One", text: "One" }, { id: "Two", text: "Two" }] });
  assert.deepEqual(readFeed(`<feed xmlns="http://www.w3.org/2005/Atom"><title>City &amp; Sea</title>
      <entry><title type="html">A &lt;em&gt;loud&lt;/em&gt; night</title><id>tag:1</id><link href="https://example.org/a?b=1&amp;c=2>3"/></entry>
      <entry><title type="xhtml"><div>Two <b>words</b></div></title><id>tag:2</id><author><name>Someone</name></author></entry></feed>`),
    { name: "City & Sea", lines: [{ id: "tag:1", text: "A loud night" }, { id: "tag:2", text: "Two words" }] });
  assert.deepEqual(readFeed(JSON.stringify({ version: "https://jsonfeed.org/version/1.1", title: "J", items: [{ id: 7, title: "Seven" }, { url: "u", content_text: "No title, only words" }, null] })),
    { name: "J", lines: [{ id: "7", text: "Seven" }, { id: "u", text: "No title, only words" }] });
});

test("a headline is one line of plain words", () => {
  for (const [said, is] of [
    ["Caf&eacute; &#8217;til late &#x2014; see", "Café ’til late — see"],
    ["Tom &amp;amp; Ana&amp;#39;s boat", "Tom & Ana's boat"],
    ["&lt;b&gt;Now&lt;/b&gt;, 3 &lt; 4", "Now, 3 < 4"],
    ["&lt;script&gt;alert(1)&lt;/script&gt;Storm", "Storm"],
    ["Line\none\t\ttwo", "Line one two"],
    ["Left \u202Etfel\u202C \u200Fright", "Left tfel right"],
    ["Goal! ⚽️ Rain ☔ family 👨‍👩‍👧 flag 🇫🇷 ©2026", "Goal! Rain family flag ©2026"],
    ["نتائج اليوم", "نتائج اليوم"],
    ["می‌خواهم", "می‌خواهم"],
  ] as const) assert.deepEqual(texts(rss(`<item><title>${said}</title></item>`)), [is], said);
});

test("a long one ends at a word, the same one is there once, and there are no more than have a place", () => {
  const long = "The harbour is closed to every ship until the wind has gone down and the pilots have looked at the lights of the outer pier";
  assert.equal(shortened(long, HEADLINE_CHARS), "The harbour is closed to every ship until the wind has gone down and the pilots have looked at the lights of the outer…");
  assert.equal(Array.from(shortened("x".repeat(400), HEADLINE_CHARS)).length, HEADLINE_CHARS);
  const many = Array.from({ length: 90 }, (_, i) => `<item><title>Story ${i >> 1}</title></item><item><title> </title></item>`).join("");
  assert.deepEqual(texts(rss(many)), Array.from({ length: HEADLINES_MOST }, (_, i) => `Story ${i}`));
});

test("a feed that is badly made is read as far as it goes; what is no feed is said to be none", () => {
  assert.deepEqual(texts("<rss><channel><item><title>One</title><item><title>Two</b></title></item><item><title>Three"), ["Two"]);
  assert.deepEqual(texts('<!DOCTYPE rss [<!ENTITY boom "BOOM"> ]><rss><channel><item><title>Quiet &boom; &constructor;</title><__proto__>x</__proto__></item></channel></rss>'), ["Quiet &boom; &constructor;"]);
  assert.deepEqual(readFeed("<rss></rss>"), { name: "", lines: [] });
  for (const not of ["", "hello", "<!doctype html><html><title>Sign in</title></html>", "{", '{"items":3}', "[]"]) assert.throws(() => readFeed(not), NoFeed, not);
});

test("whatever is in it, it is gone through once", () => {
  const from = Date.now();
  for (const body of ["<rss>" + "<a ".repeat(1_000_000), "<rss>" + "<a>".repeat(1_000_000), "<rss>" + "</a>".repeat(800_000), "<rss><channel><item><title>" + "<![CDATA[<]]>".repeat(300_000), "<rss><channel>" + "<item><title>&lt;script&gt;</title></item>".repeat(90_000), "<rss><channel>" + `<item>${["title", "description", "summary", "content"].map((n) => `<${n}><![CDATA[${"<script>".repeat(250)}${"<script".repeat(250)}]]></${n}>`).join("")}</item>`.repeat(200), "<!".repeat(1_500_000)]) {
    try {
      readFeed(body);
    } catch (e) {
      assert.ok(e instanceof NoFeed);
    }
  }
  assert.equal(plain("Storm <script>1</script><STYLE a='b'>2</style > and rain<script>3"), "Storm and rain");
  assert.ok(Date.now() - from < 10_000, `${Date.now() - from} ms`);
});

test("its letters are read as the feed, else its sender, says", () => {
  const latin = Uint8Array.from([...'<?xml version="1.0" encoding="ISO-8859-1"?><rss><channel><item><title>Caf'].map((c) => c.charCodeAt(0)).concat(0xe9, [..."</title></item></channel></rss>"].map((c) => c.charCodeAt(0))));
  assert.deepEqual(texts(decoded(latin, "text/xml")), ["Café"]);
  assert.equal(decoded(Uint8Array.from([0xe9]), "text/xml; charset=windows-1252"), "é");
  assert.equal(decoded(new TextEncoder().encode("é"), "text/xml; charset=nonsense"), "é");
  assert.equal(decoded(Uint8Array.from([0xff, 0xfe, 0x41, 0]), null), "A");
});
