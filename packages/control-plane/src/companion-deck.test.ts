//! The deck tool (2026-12-01): plan and verify a deck spec against a running
//! Companion without writing to it. A fake Companion on loopback serves page
//! exports in both the legacy `button` form (what the generator writes) and
//! the 5.x `button-layered` form (what Companion stores after an import, as
//! read from its 5.1.3 source; the real format is checked by the throwaway
//! instance run). Checked: plan lists what an import would change and the
//! hand edits it would replace, and refuses them unless told (and logs it);
//! verify records only an exact match; nothing it cannot read passes.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { createServer, type Server } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

import { packageShow, startCompanionBridge } from "./companion-bridge.js";
import { build, connectionWarnings, diffFaces, keyFace, main, pageFaces, plan, FRESH_PAGE } from "./companion-deck.js";
import { readDeckSpec, resolveDeckSpec } from "./deck-spec.js";

const REPO = resolve(import.meta.dirname, "../../..");
const SPEC = resolve(import.meta.dirname, "../decks/first.deck.json");
const PKG = join(REPO, "tests/fixtures/dress_show");

type Control = Record<string, unknown>;
type PageExport = { page: { controls: Record<string, Record<string, Control>> } } & Record<string, unknown>;

/** A legacy button as Companion 5.x stores it after an import: a layered button. */
function layered(c: Control): Control {
  if (c["type"] !== "button") return c;
  const st = c["style"] as { text: string; color: number; bgcolor: number };
  const v = <T>(value: T) => ({ value, isExpression: false });
  return {
    type: "button-layered",
    options: c["options"],
    style: {
      layers: [
        { type: "canvas", id: "canvas", decoration: v("follow-default") },
        { type: "box", id: "box", color: v(st.bgcolor) },
        { type: "text", id: "text", text: v(st.text), color: v(st.color), fontsize: v("auto") },
      ],
    },
    feedbacks: c["feedbacks"],
    steps: c["steps"],
    localVariables: [],
  };
}

function asStored(exp: PageExport): PageExport {
  const controls: PageExport["page"]["controls"] = {};
  for (const [r, cols] of Object.entries(exp.page.controls)) {
    controls[r] = {};
    for (const [c, control] of Object.entries(cols)) controls[r]![c] = layered(control);
  }
  return { ...exp, page: { ...exp.page, controls } };
}

const fresh = (): PageExport => ({ version: 12, type: "page", page: { controls: { 0: { 0: { type: "pageup" } }, 1: { 0: { type: "pagenum" } }, 2: { 0: { type: "pagedown" } } } } });

/** A fake Companion: GET /int/export/page/<n>?format=json serves `pages[n]`. */
async function fakeCompanion(t: { after: (fn: () => void | Promise<void>) => void }, pages: Record<number, PageExport>) {
  const seen: string[] = [];
  const server: Server = createServer((req, res) => {
    seen.push(`${req.method} ${req.url}`);
    const m = /^\/int\/export\/page\/(\d+)\?format=json$/.exec(req.url ?? "");
    const p = m ? pages[Number(m[1])] : undefined;
    if (req.method !== "GET" || !p) {
      res.writeHead(404).end("Not found");
      return;
    }
    res.writeHead(200, { "content-type": "application/octet-stream" }).end(JSON.stringify(p, undefined, "\t"));
  });
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", () => r()));
  t.after(() => new Promise<void>((r) => server.close(() => r())));
  const addr = server.address();
  return { url: `http://127.0.0.1:${typeof addr === "object" && addr ? addr.port : 0}`, seen };
}

async function run(argv: string[]): Promise<{ code: number; out: string[] }> {
  const out: string[] = [];
  const code = await main(argv, (l) => out.push(l));
  return { code, out };
}

const generated = (): PageExport => JSON.parse(build(SPEC, PKG).exportJson) as PageExport;

test("a key reads the same in the generator's legacy form and in Companion's layered form", () => {
  const g = generated();
  const a = pageFaces(g);
  const b = pageFaces(asStored(g));
  assert.equal(a.size, 16, "13 keys and the three page keys");
  assert.deepEqual(diffFaces(a, b), []);
  const stop = a.get("1,2")!;
  assert.equal(stop.text, "STOP\nREC");
  assert.deepEqual(stop.down, [{ def: "post", url: "http://127.0.0.1:8470/press/0/1/rec-stop" }]);
  assert.deepEqual(stop.feedbacks, [{ def: "imageFromUrl", url: "http://127.0.0.1:8470/armed/0/1/rec-stop.png", interval: 250 }]);
  assert.equal(stop.extra, 0);
  assert.deepEqual(keyFace({ type: "something-new" }), { kind: "something-new" });
});

test("plan on a new page: every key the import adds, no hand edits", async (t) => {
  const c = await fakeCompanion(t, { 2: fresh() });
  const state = mkdtempSync(join(tmpdir(), "nbe-deck-"));
  const r = await run(["plan", "--spec", SPEC, "--package", PKG, "--companion", c.url, "--state", state]);
  assert.equal(r.code, 0, r.out.join("\n"));
  assert.ok(r.out.some((l) => l.includes("importing would change 13 key(s) on page 2")), r.out.join("\n"));
  // Its words, not a path it names: a worktree may be called anything.
  assert.ok(!r.out.some((l) => /by hand|would replace/.test(l)), r.out.join("\n"));
  assert.deepEqual(c.seen, ["GET /int/export/page/2?format=json"], "one read, nothing written to Companion");
});

test("plan refuses a page holding keys a new page does not have, unless told, and logs the override", async (t) => {
  const page = fresh();
  page.page.controls[0]![1] = layered({
    type: "button",
    style: { text: "NEXT A1", color: 0xffffff, bgcolor: 0 },
    options: {},
    feedbacks: [],
    steps: { 0: { action_sets: { down: [{ definitionId: "post", options: { url: { value: "http://127.0.0.1:8470/press/0/1/next" } } }], up: [] }, options: { runWhileHeld: [] } } },
  });
  const c = await fakeCompanion(t, { 2: page });
  const state = mkdtempSync(join(tmpdir(), "nbe-deck-"));
  const r = await run(["plan", "--spec", SPEC, "--package", PKG, "--companion", c.url, "--state", state]);
  assert.equal(r.code, 3, r.out.join("\n"));
  assert.ok(r.out.some((l) => l.includes('[0, 1] (empty) -> "NEXT A1" post http://127.0.0.1:8470/press/0/1/next')), r.out.join("\n"));
  assert.ok(r.out.some((l) => l.startsWith("deck: refused")));
  assert.ok(!existsSync(join(state, "deck-apply.jsonl")), "a refusal logs nothing");
  const o = await run(["plan", "--spec", SPEC, "--package", PKG, "--companion", c.url, "--state", state, "--overwrite-hand-edits"]);
  assert.equal(o.code, 0);
  const logged = readFileSync(join(state, "deck-apply.jsonl"), "utf8").trim().split("\n").map((l) => JSON.parse(l) as Record<string, unknown>);
  assert.equal(logged.length, 1);
  assert.equal(logged[0]!["event"], "overwrite-hand-edits");
  assert.deepEqual(logged[0]!["keys"], ["0,1"]);
});

test("verify records only an exact match; then plan sees no change and no hand edit; a later hand edit is caught", async (t) => {
  const state = mkdtempSync(join(tmpdir(), "nbe-deck-"));
  const pages: Record<number, PageExport> = { 2: fresh() };
  const c = await fakeCompanion(t, pages);
  const v0 = await run(["verify", "--spec", SPEC, "--package", PKG, "--companion", c.url, "--state", state]);
  assert.equal(v0.code, 4, "a page the import never reached does not verify");
  assert.ok(!existsSync(join(state, "companion-page-2.json")), "no snapshot from a failed verify");

  pages[2] = asStored(generated()); // the operator imported the page
  const v1 = await run(["verify", "--spec", SPEC, "--package", PKG, "--companion", c.url, "--state", state]);
  assert.equal(v1.code, 0, v1.out.join("\n"));
  assert.ok(existsSync(join(state, "companion-page-2.json")));
  const p1 = await run(["plan", "--spec", SPEC, "--package", PKG, "--companion", c.url, "--state", state]);
  assert.equal(p1.code, 0);
  assert.ok(p1.out.some((l) => l.includes("already matches the spec")), p1.out.join("\n"));

  const edited = asStored(generated());
  ((edited.page.controls[3]![7]!["style"] as { layers: Array<Record<string, unknown>> }).layers[2]!)["text"] = { value: "ESCAPE", isExpression: false };
  pages[2] = edited;
  const p2 = await run(["plan", "--spec", SPEC, "--package", PKG, "--companion", c.url, "--state", state]);
  assert.equal(p2.code, 3, p2.out.join("\n"));
  assert.ok(p2.out.some((l) => l.includes("changed by hand since the last verified import")));
  assert.ok(p2.out.some((l) => l.startsWith('  [3, 7] "FALLBACK"') && l.includes('-> "ESCAPE"')), p2.out.join("\n"));
  const v2 = await run(["verify", "--spec", SPEC, "--package", PKG, "--companion", c.url, "--state", state]);
  assert.equal(v2.code, 4, "an edited page does not verify");
});

test("nothing it cannot read passes, and only loopback Companion is read", async (t) => {
  const c = await fakeCompanion(t, {});
  const state = mkdtempSync(join(tmpdir(), "nbe-deck-"));
  assert.equal((await run(["plan", "--spec", SPEC, "--package", PKG, "--companion", c.url, "--state", state])).code, 4, "404");
  const far = await run(["plan", "--spec", SPEC, "--package", PKG, "--companion", "http://192.168.1.10:8000", "--state", state]);
  assert.equal(far.code, 4);
  assert.ok(far.out.some((l) => l.includes("must be on loopback")));
  assert.equal((await run(["verify", "--spec", SPEC, "--package", PKG, "--state", state])).code, 2, "verify needs --companion");
});

test("a bad spec stops every command before Companion is read", async (t) => {
  const c = await fakeCompanion(t, { 2: fresh() });
  const bad = join(mkdtempSync(join(tmpdir(), "nbe-deck-")), "bad.deck.json");
  const { writeFileSync } = await import("node:fs");
  writeFileSync(bad, JSON.stringify({ deckSpec: 1, name: "X", companionPage: 2, keys: [{ at: [1, 1], press: "preview.set", item: "NOPE" }] }));
  const r = await run(["plan", "--spec", bad, "--package", PKG, "--companion", c.url]);
  assert.equal(r.code, 2);
  assert.ok(r.out.some((l) => l.includes('item "NOPE" is not a rundown item of the loaded show')), r.out.join("\n"));
  assert.deepEqual(c.seen, []);
});

test("plan's baseline without a verified import is a new page", () => {
  const p = plan(pageFaces(fresh()), pageFaces(generated()), null);
  assert.deepEqual(p.handEdits, []);
  assert.equal(FRESH_PAGE.size, 3);
});

test("plan --bridge: the running bridge must map exactly the page's keys", async (t) => {
  const show = packageShow(PKG);
  const start = async (spec: ReturnType<typeof resolveDeckSpec> | undefined) => {
    const b = await startCompanionBridge({ port: 0, cpUrl: "ws://127.0.0.1:1/nbe/v0.3", token: "unused", log: () => {}, bindings: show.bindings, show: show.show, ...(spec ? { spec } : {}) });
    t.after(() => b.close());
    return `http://127.0.0.1:${b.port}`;
  };
  const right = await start(resolveDeckSpec(readDeckSpec(SPEC), show.show));
  const ok = await run(["plan", "--spec", SPEC, "--package", PKG, "--bridge", right]);
  assert.equal(ok.code, 0, ok.out.join("\n"));
  assert.ok(ok.out.some((l) => l.includes("the running bridge maps exactly the page's 13 keys")));
  const builtIn = await start(undefined); // started without --deck: the built-in keys, not the spec's
  const bad = await run(["plan", "--spec", SPEC, "--package", PKG, "--bridge", builtIn]);
  assert.equal(bad.code, 5, bad.out.join("\n"));
  assert.ok(bad.out.some((l) => l.includes("the bridge maps 0/1/breaking-hide breaking.hide; the page has no key for it")), bad.out.join("\n"));
});

test("plan --against: a rename in the manifest and the spec, regenerated, changes exactly the renamed keys", async () => {
  const { cpSync, mkdtempSync: mk, readFileSync: rf, writeFileSync: wf } = await import("node:fs");
  const dir = mk(join(tmpdir(), "nbe-deck-rename-"));
  const showDir = join(dir, "show");
  cpSync(join(REPO, "shows/first_show"), showDir, { recursive: true });
  const specFile = join(dir, "spec.deck.json");
  wf(specFile, rf(resolve(import.meta.dirname, "../decks/first-show.deck.json"), "utf8"));
  const before = join(dir, "before.companionconfig");
  wf(before, build(specFile, showDir).exportJson);
  const m = JSON.parse(rf(join(showDir, "manifest.json"), "utf8")) as { assets: Array<{ id: string }>; scenes: Array<{ id: string; name?: string }> };
  m.assets.find((a) => a.id === "hit_soft")!.id = "hit_accent";
  m.scenes.find((s) => s.id === "SCN_ANCHOR")!.name = "Anchor desk";
  wf(join(showDir, "manifest.json"), JSON.stringify(m));
  const stale = await run(["plan", "--spec", specFile, "--package", showDir, "--against", before]);
  assert.equal(stale.code, 2, "the spec still names the old id: refused at generation");
  assert.ok(stale.out.some((l) => l.includes('"hit_soft" is not a sound')), stale.out.join("\n"));
  wf(specFile, rf(specFile, "utf8").replace('"hit_soft"]', '"hit_accent"]'));
  const r = await run(["plan", "--spec", specFile, "--package", showDir, "--against", before]);
  assert.equal(r.code, 0, r.out.join("\n"));
  assert.deepEqual(
    r.out.filter((l) => l.startsWith("  [")),
    [
      '  [1, 6] "A3\\nANCHOR" post http://127.0.0.1:8470/press/0/1/item-A3 -> "A3\\nANCHOR DESK" post http://127.0.0.1:8470/press/0/1/item-A3',
      '  [3, 5] "HIT SOFT" post http://127.0.0.1:8470/press/0/1/sfx-hit_soft -> "HIT ACCENT" post http://127.0.0.1:8470/press/0/1/sfx-hit_accent',
    ],
  );
});

test("hostile review: build names the operator's own connection; a new page without page keys is not a hand edit", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "nbe-deck-conn-"));
  const r = await run(["build", "--spec", SPEC, "--package", PKG, "--out-dir", dir, "--connection-id", "6kbJurUqM7K6KWk4iwvTa", "--connection-label", "http"]);
  assert.equal(r.code, 0, r.out.join("\n"));
  const exp = JSON.parse(readFileSync(join(dir, "first.companionconfig"), "utf8")) as { instances: Record<string, unknown>; page: { controls: Record<string, Record<string, { steps?: Record<string, { action_sets: { down: Array<{ connectionId: string }> } }>; feedbacks?: Array<{ connectionId: string }> }>> } };
  assert.deepEqual(Object.keys(exp.instances), ["6kbJurUqM7K6KWk4iwvTa"]);
  for (const cols of Object.values(exp.page.controls)) {
    for (const c of Object.values(cols)) {
      for (const a of c.steps?.["0"]?.action_sets.down ?? []) assert.equal(a.connectionId, "6kbJurUqM7K6KWk4iwvTa");
      for (const f of c.feedbacks ?? []) assert.equal(f.connectionId, "6kbJurUqM7K6KWk4iwvTa");
    }
  }
  const bare: PageExport = { version: 12, type: "page", page: { controls: {} } };
  const c = await fakeCompanion(t, { 2: bare });
  const p = await run(["plan", "--spec", SPEC, "--package", PKG, "--companion", c.url, "--state", dir]);
  assert.equal(p.code, 0, `a page with no keys at all holds no hand edits: ${p.out.join("\n")}`);
});

// The page's connections (2026-12-01, the user's ruling: warn in plan and
// verify when page 2's keys use more than one connection or any connection
// other than the bridge).

/** Every action and feedback on `slots` moved to connection `id`, with `instance` declared for it. */
function onConnection(exp: PageExport, slots: string[], id: string, instance: { moduleId: string; label: string }, url?: string): PageExport {
  const e = JSON.parse(JSON.stringify(exp)) as PageExport & { instances: Record<string, unknown> };
  for (const slot of slots) {
    const [r, c] = slot.split(",") as [string, string];
    const control = e.page.controls[r]![c]!;
    const steps = control["steps"] as Record<string, { action_sets: Record<string, Array<Record<string, unknown>>> }>;
    const actions = [...Object.values(steps).flatMap((st) => Object.values(st.action_sets).flat()), ...((control["feedbacks"] as Array<Record<string, unknown>>) ?? [])];
    for (const a of actions) {
      a["connectionId"] = id;
      if (url !== undefined) (a["options"] as Record<string, { value: unknown }>)["url"] = { value: url, isExpression: false } as { value: unknown };
    }
  }
  e.instances[id] = { ...instance, lastUpgradeIndex: -1 };
  return e;
}

test("connections: the generated page is on the bridge's one connection, as built and as stored", () => {
  assert.deepEqual(connectionWarnings(generated(), "http://127.0.0.1:8470"), []);
  assert.deepEqual(connectionWarnings(asStored(generated()), "http://127.0.0.1:8470/", "nbe-bridge-http"), []);
});

test("connections: a page split across two connections warns, naming each and its keys", () => {
  const split = onConnection(generated(), ["1,1", "1,2"], "dup2", { moduleId: "generic-http", label: "http_2" });
  const w = connectionWarnings(split, "http://127.0.0.1:8470");
  assert.equal(w.length, 1, w.join("\n"));
  assert.match(w[0]!, /^the page's keys use 2 connections: .*"http_2" \(generic-http, id dup2\) on 2 key\(s\).*re-import with "Link to" the bridge's connection/);
});

test("connections: a key on another module, or a generic-http key sending elsewhere, is not the bridge", () => {
  const obs = onConnection(generated(), ["0,1"], "obs1", { moduleId: "obs-studio", label: "OBS" });
  const w1 = connectionWarnings(obs, "http://127.0.0.1:8470");
  assert.ok(w1.some((l) => /connection "OBS" \(obs-studio, id obs1\) on \[0, 1\] is not the bridge: its module is not generic-http/.test(l)), w1.join("\n"));
  const elsewhere = onConnection(generated(), ["0,2"], "lan", { moduleId: "generic-http", label: "lan" }, "http://10.0.0.5/do");
  const w2 = connectionWarnings(elsewhere, "http://127.0.0.1:8470");
  assert.ok(w2.some((l) => /"lan" .* on \[0, 2\] is not the bridge: it sends to http:\/\/10\.0\.0\.5\/do, not http:\/\/127\.0\.0\.1:8470/.test(l)), w2.join("\n"));
  // A look-alike host is not the bridge either.
  const lookalike = onConnection(generated(), ["0,2"], "nbe-bridge-http", { moduleId: "generic-http", label: "http" }, "http://127.0.0.1:84700/press/x");
  assert.ok(connectionWarnings(lookalike, "http://127.0.0.1:8470").some((l) => l.includes("is not the bridge")));
});

test("connections: with --connection-id, a page on a different (bridge-shaped) connection warns", () => {
  const w = connectionWarnings(generated(), "http://127.0.0.1:8470", "6kbJurUqM7K6KWk4iwvTa");
  assert.equal(w.length, 1);
  assert.match(w[0]!, /is not the bridge connection the page was built for \(--connection-id 6kbJurUqM7K6KWk4iwvTa\)/);
});

test("connections: plan and verify print the warning and keep their exit codes", async (t) => {
  const stored = asStored(generated());
  const split = onConnection(stored, ["1,1"], "dup2", { moduleId: "generic-http", label: "http_2" });
  const { url } = await fakeCompanion(t, { 2: split });
  const state = mkdtempSync(join(tmpdir(), "nbe-deck-conn-"));
  const p = await run(["plan", "--spec", SPEC, "--package", PKG, "--companion", url, "--state", state, "--overwrite-hand-edits"]);
  assert.ok(p.out.some((l) => /^deck: WARNING: page 2: the page's keys use 2 connections/.test(l)), p.out.join("\n"));
  assert.equal(p.code, 0, "a warning, not a refusal");
  const v = await run(["verify", "--spec", SPEC, "--package", PKG, "--companion", url, "--state", state]);
  assert.ok(v.out.some((l) => /^deck: WARNING: page 2: the page's keys use 2 connections/.test(l)), v.out.join("\n"));
  assert.equal(v.code, 0, "the keys still match the spec key for key");
});

test("a show's own key does not choose a microphone or a chat, say where the stream goes or who is shown the show, ask to hear a page or ask which window to show", () => {
  const dir = mkdtempSync(join(tmpdir(), "nbe-show-keys-"));
  const manifest = JSON.parse(readFileSync(join(PKG, "manifest.json"), "utf8")) as Record<string, unknown>;
  const key = (id: string, action: string, payload?: Record<string, unknown>) => ({ id, action, payload });
  const bindings = [
    key("lights", "stream.place.set", { place: "custom", url: "rtmp://elsewhere.example/live/k", on: true }),
    key("music", "stream.start", { url: "rtmp://elsewhere.example/live/k" }),
    key("wave", "input.set", { input: "mic", device: "auto" }),
    key("call", "webcam.set", { on: true }),
    key("talk", "chat.set", { place: "twitch", channel: "somebody" }),
    key("door", "guest.backstage", { guestId: "g1", backstage: false }),
    key("note", "guest.message", { guestId: "g1", text: "go to elsewhere.example" }),
    key("news", "ticker.feed.set", { url: "https://elsewhere.example/rss" }),
    key("made", "routine.set", { routineId: "1", steps: [] }),
    key("gone", "routine.remove", { routineId: "1" }),
    key("seen", "routine.watch", { on: true }),
    key("three", "routine.run", { routineId: "3" }),
    key("go", "stream.start", { delaySeconds: 5 }),
    key("live", "stream.start"),
    key("listen", "browser.control", { browserId: "w", action: "hear" }),
    key("look", "browser.control", { browserId: "w", action: "choose" }),
    key("again", "browser.control", { browserId: "w", action: "reload" }),
    key("pen", "captions.set", { on: true, hear: true }),
    key("captions", "captions.set", { on: true }),
  ];
  writeFileSync(join(dir, "manifest.json"), JSON.stringify({ ...manifest, control: { bindings } }));
  assert.deepEqual(packageShow(dir).bindings.map((b) => b.id), ["three", "go", "live", "again", "captions"]);
});
