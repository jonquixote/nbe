//! SPEC v0.4.46 row 71, §16.7a: whose lines the ticker says, and what of a
//! change goes at once.

import { test } from "node:test";
import assert from "node:assert/strict";
import { join } from "node:path";

import { AuditLog } from "./audit.js";
import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import type { Answer } from "./feed-reach.js";
import { News } from "./news.js";
import { journalOf, StatePersistence } from "./persistence.js";
import { CpError } from "./protocol.js";
import { MockRenderBridge } from "./render-bridge.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState, type PackageInfo } from "./state.js";
import { tempDir } from "./test-tmp.js";
import { NEWS_MOST, takeNews, tickerLine, tickerOf } from "./ticker.js";

const show = (showId = "show-1", tickerExists = true): PackageInfo => ({
  packagePath: "/tmp/none",
  showId,
  houseRate: 30,
  manifestVersion: "0.4",
  qualityProfile: undefined,
  items: new Map(),
  sequences: new Set(["R"]),
  scenes: new Map(),
  elements: new Map(),
  overlays: new Set(["ol_ticker"]),
  templates: new Set(["tpl_ticker"]),
  breakingTemplates: new Set(),
  tickerExists,
  clockElements: new Set(),
  plugins: new Set(),
  automationRules: new Set(),
  automation: [],
  bindings: new Map(),
  assets: new Map(),
  transitionPresets: new Map(),
  fallbackAssetId: undefined,
});

const headline = (id: string, text = `The story of ${id}`) => ({ id: `f:${id}`, text, feed: "f", from: "The Post" });

function desk(news?: News) {
  const state = new ControlPlaneState();
  state.loadPackage(show());
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: { onDirty: () => {}, flushNow: () => {} }, ...(news && { news }) };
  const registry = buildRegistry(deps);
  let n = 0;
  return {
    state,
    /** Runs a command; what the render node was told of it. */
    run: async (command: string, payload: Record<string, unknown> = {}, as: { role?: string; byRule?: boolean } = {}) => {
      const envelope = { v: "0.3" as const, id: `00000000-0000-0000-0000-${String(n++).padStart(12, "0")}`, command, payload };
      const { data } = await dispatch(deps, registry, { connectionId: "c", role: (as.role ?? "operator") as never, envelope, ...(as.byRule && { byRule: true }) });
      const told = bridge.drain();
      assert.ok(told.length <= 1, "one directive at the most");
      return { data, command: told[0]?.command, told: told[0]?.payload as { items: Array<{ id?: string; text: string; breaking?: true }>; atOnce: boolean; source: string } };
    },
    says: () => tickerLine(state).map((l) => l.text),
  };
}

const refusal = (code: string) => (e: unknown) => e instanceof CpError && e.code === code;

test("my lines, the news, or both; with none of them the show's own words", async () => {
  const d = desk();
  assert.deepEqual(d.says(), []);
  takeNews(d.state, [headline("a"), headline("b")]);
  assert.deepEqual(d.says(), [], "the news is not on until it is asked for");
  await d.run("ticker.override", { items: [{ text: "Mine" }] });
  assert.deepEqual(d.says(), ["Mine"]);
  const both = await d.run("ticker.setSource", { source: "mixed" });
  assert.deepEqual(both.told, { items: [{ text: "Mine" }, { id: "f:a", text: "The story of a" }, { id: "f:b", text: "The story of b" }], source: "mixed", atOnce: false });
  const news = await d.run("ticker.setSource", { source: "rss" });
  assert.deepEqual(news.told.items.map((i) => i.id), ["f:a", "f:b"]);
  assert.equal(news.told.atOnce, true, "mine was taken off");
  assert.equal(d.state.tickerItems.length, 1, "and is not forgotten");
});

test("a line that is given is seen, with the news too", async () => {
  const d = desk();
  takeNews(d.state, [headline("a")]);
  await d.run("ticker.setSource", { source: "rss" });
  const given = await d.run("ticker.override", { items: [{ text: "Mine" }], mode: "append" });
  assert.deepEqual([d.state.tickerSource, d.says()], ["mixed", ["Mine", "The story of a"]]);
  assert.equal(given.told.atOnce, false, "it waits for its turn");
});

test("breaking goes alone, at once, and what there was is back after it", async () => {
  const d = desk();
  takeNews(d.state, [headline("a")]);
  await d.run("ticker.setSource", { source: "rss" });
  const on = await d.run("ticker.override", { items: [{ text: "The harbour is shut", breaking: true }], mode: "prepend" });
  assert.deepEqual(on.told, { items: [{ text: "The harbour is shut", breaking: true }], source: "rss", atOnce: true });
  takeNews(d.state, [headline("b"), headline("a")]);
  assert.deepEqual(d.says(), ["The harbour is shut"], "the news waits");
  const off = await d.run("ticker.clearOverride", { only: "breaking" });
  assert.deepEqual([off.told.items.map((i) => i.id), off.told.atOnce], [["f:b", "f:a"], true]);
});

test("the first line comes at once, more of them wait, and one that is taken out goes", async () => {
  const d = desk();
  assert.equal((await d.run("ticker.override", { items: [{ text: "One" }] })).told.atOnce, true);
  assert.equal((await d.run("ticker.override", { items: [{ text: "Two" }], mode: "append" })).told.atOnce, false);
  assert.equal((await d.run("ticker.override", { items: [{ text: "One" }, { text: "Two" }, { text: "Three" }] })).told.atOnce, false);
  assert.equal((await d.run("ticker.override", { items: [{ text: "One" }, { text: "Three" }] })).told.atOnce, true);
  assert.equal((await d.run("ticker.clearOverride")).told.atOnce, true);
});

test("a headline is left out until its feed has it no more, or it is put back", async () => {
  const d = desk();
  takeNews(d.state, [headline("a"), headline("b")]);
  await d.run("ticker.setSource", { source: "rss" });
  assert.equal((await d.run("ticker.skip", { id: "f:a" })).told.atOnce, true);
  assert.deepEqual(d.says(), ["The story of b"]);
  takeNews(d.state, [headline("c"), headline("a", "The story of a, anew"), headline("b")]);
  assert.deepEqual(d.says(), ["The story of c", "The story of b"], "written anew it is the same story");
  await d.run("ticker.skip", { id: "f:a", skipped: false });
  assert.deepEqual(d.says(), ["The story of c", "The story of a, anew", "The story of b"]);
  await d.run("ticker.skip", { id: "f:a" });
  takeNews(d.state, [headline("c")]);
  assert.deepEqual(d.state.tickerSkipped, []);
  await assert.rejects(d.run("ticker.skip", { id: "f:a" }), refusal("E_NOT_FOUND"));
});

test("as many headlines go as go round in a few minutes", () => {
  const d = desk();
  d.state.tickerSource = "rss";
  takeNews(d.state, Array.from({ length: 50 }, (_, i) => headline(String(i))));
  assert.equal(d.says().length, NEWS_MOST);
  d.state.tickerSkipped = ["f:0"];
  assert.deepEqual([d.says().length, d.says().at(-1)], [NEWS_MOST, `The story of ${NEWS_MOST}`], "the next takes the place of one that is left out");
});

test("how it goes: what is said changes, the rest stays, and all of it is sent", async () => {
  const d = desk();
  const fast = await d.run("ticker.set", { speed: 9 });
  assert.deepEqual([fast.command, fast.told], ["ticker.set", { speed: 9, paused: false, way: "scroll" }]);
  assert.deepEqual((await d.run("ticker.set", { paused: true, way: "flip" })).told, { speed: 9, paused: true, way: "flip" });
  assert.deepEqual((await d.run("ticker.set", { speed: null, paused: false })).told, { paused: false, way: "flip" });
  await assert.rejects(d.run("ticker.set", {}), refusal("E_BAD_PAYLOAD"));
});

test("a load and a resync say all of it, and another show starts as it is written", async () => {
  const d = desk();
  takeNews(d.state, [headline("a")]);
  await d.run("ticker.setSource", { source: "rss" });
  await d.run("ticker.set", { speed: 9 });
  const whole = { items: [{ id: "f:a", text: "The story of a" }], source: "rss", atOnce: true, speed: 9, paused: false, way: "scroll" };
  assert.deepEqual(d.state.resyncSnapshot(0).ticker, whole);
  d.state.loadPackage(show());
  assert.deepEqual(d.state.changesForLoad().ticker, whole, "the same show, as it was left");
  d.state.loadPackage(show("another"));
  assert.deepEqual(d.state.changesForLoad().ticker, { items: [], source: "manual", atOnce: true, paused: false, way: "scroll" });
  assert.equal(d.state.tickerNews.length, 1, "the news is this Mac's");
  d.state.loadPackage(show("without", false));
  assert.equal("ticker" in d.state.changesForLoad(), false);
});

test("a control plane that starts again has the ticker of the show it had", async () => {
  const path = join(tempDir("nbe-ticker-journal-"), "state.json");
  const d = desk();
  takeNews(d.state, [headline("a"), headline("b")]);
  await d.run("ticker.setSource", { source: "mixed" });
  await d.run("ticker.override", { items: [{ text: "Mine" }] });
  await d.run("ticker.skip", { id: "f:a" });
  await d.run("ticker.set", { way: "flip" });
  d.state.bump();
  const kept = new StatePersistence(d.state, path);
  kept.onDirty();
  await kept.flush();
  const again = new ControlPlaneState();
  new StatePersistence(again, path).restore();
  again.loadPackage(show());
  assert.deepEqual(tickerLine(again).map((l) => l.text), ["Mine", "The story of b"]);
  assert.deepEqual(again.tickerLook, { paused: false, way: "flip" });
  // What does not read is as a show is written.
  const journal = { ...journalOf(d.state), tickerItems: [{ text: 7 }], tickerLook: "fast" };
  const other = new ControlPlaneState();
  other.loadPackage(show());
  other.setTicker(tickerOf(journal), "show-1");
  assert.deepEqual([tickerLine(other).map((l) => l.text), other.tickerLook], [["The story of b"], { paused: false, way: "scroll" }]);
});

test("a board is told what there is, where it is from, what goes, and where the show has its ticker", async () => {
  const d = desk();
  const ticker = { id: "t", kind: "ticker", fields: { text: "Welcome", speedPxPerFrame: 3 } };
  d.state.loadPackage({ ...show(), overlayElements: new Map([["ol_logo", [{ id: "logo", kind: "image" }]], ["ol_ticker", [ticker]]]) });
  takeNews(d.state, [headline("a"), headline("b")]);
  await d.run("ticker.setSource", { source: "mixed" });
  await d.run("ticker.override", { items: [{ text: "Mine" }] });
  await d.run("ticker.skip", { id: "f:a" });
  const view = d.state.showStateView().ticker as Record<string, unknown>;
  assert.deepEqual(view, {
    source: "mixed", mine: [{ text: "Mine", breaking: false, endsAtMs: null }],
    news: [{ ...headline("a"), skipped: true, on: false }, { ...headline("b"), skipped: false, on: true }],
    lines: 2, breaking: false, speed: null, paused: false, way: "scroll", overlays: ["ol_ticker"], showSpeed: 3,
  });
  d.state.loadPackage(show());
  assert.equal((d.state.showStateView().ticker as { showSpeed: number }).showSpeed, 4, "one that says none goes as the engine has it");
  d.state.loadPackage(show("without", false));
  assert.equal(d.state.showStateView().ticker, null);
});

test("the feeds are the operator's: no rule and no producer sets one, and only who may sees an address", async () => {
  const reach = async (): Promise<Answer> => { throw new Error("ENOTFOUND"); };
  const news = new News(null, reach);
  const d = desk(news);
  const url = "https://post.example/rss?key=mine";
  await assert.rejects(d.run("ticker.feed.set", { url }, { byRule: true }), refusal("E_AUTH"));
  await assert.rejects(d.run("ticker.feed.set", { url }, { role: "producer" }), refusal("E_AUTH"));
  assert.deepEqual(news.view(), []);
  const { data } = await d.run("ticker.feed.set", { url });
  assert.equal((data as { feed: string }).feed, news.view()[0]!.id);
  assert.match(JSON.stringify((await d.run("show.getState")).data), /key=mine/);
  assert.doesNotMatch(JSON.stringify((await d.run("show.getState", {}, { role: "producer" })).data), /key=mine/);
  await d.run("ticker.feed.set", { url, on: false });
  assert.equal(news.view()[0]!.on, false);
  await d.run("ticker.feed.set", { url, remove: true });
  await assert.rejects(d.run("ticker.feed.set", { url, remove: true }), refusal("E_NOT_FOUND"));
  await assert.rejects(d.run("ticker.feed.set", { url: "file:///etc/passwd" }), refusal("E_BAD_PAYLOAD"));
  news.close();
});

test("what a feed says goes on the ticker by itself, behind what is on, and the boards hear of it", async (t) => {
  let titles = ["Storm", "Bridge"];
  const body = () => new TextEncoder().encode(`<rss><channel><title>The Post</title>${titles.map((x) => `<item><title>${x}</title></item>`).join("")}</channel></rss>`);
  const news = new News(null, async () => ({ status: 200, headers: {}, body: body() }), { everyMs: 20, mostMs: 40, againMs: 10, patienceMs: 500 });
  const state = new ControlPlaneState();
  const bridge = new MockRenderBridge();
  const server = await createControlPlaneServer({
    port: 0, auth: { tokens: {} }, audit: new AuditLog(join(tempDir("nbe-ticker-news-"), "audit.jsonl")),
    state, bridge, persistence: { onDirty: () => {}, flushNow: () => {} }, news,
  });
  t.after(() => server.close());
  state.loadPackage(show());
  state.tickerSource = "rss";
  const v0 = state.stateVersion;
  const until = async (is: () => boolean, what: string) => {
    for (const end = Date.now() + 5000; !is(); ) {
      assert.ok(Date.now() < end, what);
      await new Promise((r) => setTimeout(r, 5));
    }
  };
  news.set("https://post.example/rss");
  await until(() => tickerLine(state).length === 2, "the news is on");
  titles = ["Ferry", "Storm", "Bridge"];
  await until(() => tickerLine(state).length === 3, "and what is new");
  await new Promise((r) => setTimeout(r, 100));
  const told = bridge.drain().filter((x) => x.command === "ticker.override");
  assert.deepEqual(told.map((x) => (x.payload as { items: Array<{ text: string }> }).items.map((i) => i.text)), [["Storm", "Bridge"], ["Ferry", "Storm", "Bridge"]], "once for each change of the words, and not for a look that found none");
  assert.ok(told.every((x) => (x.payload as { atOnce: boolean }).atOnce === false));
  assert.equal(state.stateVersion, v0 + 2, "a version for each");
});
