//! The deck spec (2026-12-01): a deck declared in one small file, checked
//! against the loaded show, and turned into the bridge's mappings and the
//! Companion page. Checked here: the approved first deck comes out of its
//! spec byte for byte; every id is checked when the deck is generated; the
//! guard cannot be turned off from a spec and follows the command; the
//! bridge run with a spec maps its keys and no others; a spec holds no
//! secret; labels fit; the output is deterministic.

import { test } from "node:test";
import assert from "node:assert/strict";
import { join, resolve } from "node:path";

import { bridgeProfile, packageShow, startCompanionBridge, type PressResult } from "./companion-bridge.js";
import { companionPageExport, FIRST_DECK, specPageExport, specSheet } from "./companion-layout.js";
import type { ShowCatalog } from "./companion.js";
import { GUARDED_COMMANDS } from "./deck-guard.js";
import {
  DECK_ACTIONS,
  DESTRUCTIVE_COMMANDS,
  DeckSpecError,
  fitLabel,
  LABEL_MAX_CHARS,
  LABEL_MAX_LINES,
  labelProblems,
  parseDeckSpec,
  readDeckSpec,
  resolveDeckSpec,
  type DeckSpec,
} from "./deck-spec.js";

const REPO = resolve(import.meta.dirname, "../../..");
const FIRST = resolve(import.meta.dirname, "../decks/first.deck.json");
const FIXTURES = ["dress_show", "valid_show", "valid_show_v0.3", "overlay_show"].map((f) => join(REPO, "tests/fixtures", f));

const SHOW: ShowCatalog = {
  items: [
    { id: "A1", kind: "clip", assetId: "intro" },
    { id: "B3", kind: "scene", sceneRef: "two_shot" },
    { id: "C2", kind: "clip", assetId: "a_very_long_asset_name_indeed" },
  ],
  sounds: ["sting", "applause"],
  assets: ["intro", "a_very_long_asset_name_indeed", "sting", "applause", "logo"],
};

function spec(over: Partial<DeckSpec> = {}): DeckSpec {
  return { deckSpec: 1, name: "T", companionPage: 2, keys: [], fills: [], ...over };
}

function problems(fn: () => unknown): string[] {
  try {
    fn();
  } catch (err) {
    assert.ok(err instanceof DeckSpecError, `a DeckSpecError, got ${String(err)}`);
    return err.problems;
  }
  assert.fail("expected the spec to be refused");
}

test("the first deck's spec gives the approved first deck byte for byte, with and without a manifest", () => {
  const s = readDeckSpec(FIRST);
  for (const pkg of [undefined, ...FIXTURES]) {
    const l = pkg ? packageShow(pkg) : undefined;
    const legacy = JSON.stringify(companionPageExport(bridgeProfile("bridge", l?.bindings ?? [], l?.show).deck, FIRST_DECK));
    const fromSpec = JSON.stringify(specPageExport(resolveDeckSpec(s, l?.show), 0));
    assert.equal(fromSpec, legacy, pkg ?? "no manifest");
  }
});

test("deterministic: the same spec and manifest give byte-identical pages and sheets", () => {
  const s = readDeckSpec(FIRST);
  const a = JSON.stringify(specPageExport(resolveDeckSpec(s, SHOW), 0)) + specSheet(resolveDeckSpec(s, SHOW), 0);
  const b = JSON.stringify(specPageExport(resolveDeckSpec(parseDeckSpec(JSON.stringify(s)), SHOW), 0)) + specSheet(resolveDeckSpec(s, SHOW), 0);
  assert.equal(a, b);
});

test("every id is checked when the deck is generated: unknown items and sounds fail, with every problem listed", () => {
  const p = problems(() =>
    resolveDeckSpec(
      spec({
        keys: [
          { at: [1, 1], press: "preview.set", item: "Z9" },
          { at: [1, 2], press: "soundboard.play", sound: "nope" },
          { at: [1, 3], press: "soundboard.play", sound: "logo" },
          { at: [1, 4], press: "preview.set" },
        ],
        fills: [{ fill: "sounds", slots: [[3, 1]], only: ["sting", "missing"] }],
      }),
      SHOW,
    ),
  );
  assert.equal(p.length, 5, p.join("\n"));
  assert.match(p[0]!, /item "Z9" is not a rundown item of the loaded show/);
  assert.match(p[1]!, /sound "nope" is not an asset of the loaded show/);
  assert.match(p[2]!, /"logo" is an asset of the loaded show but not an audio one/);
  assert.match(p[3]!, /needs an item/);
  assert.match(p[4]!, /"missing" is not a sound/);
});

test("a spec that names ids cannot be generated without the manifest to check them", () => {
  const p = problems(() =>
    resolveDeckSpec(spec({ keys: [{ at: [1, 1], press: "preview.set", item: "A1" }], fills: [{ fill: "rundown", slots: [[2, 1]], only: ["A1"] }] })),
  );
  assert.equal(p.length, 2);
  for (const x of p) assert.match(x, /cannot be checked without the show's manifest/);
});

test("named keys and fills: labelled by the manifest's own ids, fitted to the key, the rest listed", () => {
  const r = resolveDeckSpec(
    spec({
      keys: [
        { at: [0, 1], press: "preview.set", item: "B3" },
        { at: [0, 2], press: "soundboard.play", sound: "applause", label: "CLAP" },
      ],
      fills: [{ fill: "rundown", slots: [[1, 1], [1, 2]], only: ["C2", "A1", "B3"] }],
    }),
    SHOW,
  );
  const at = (row: number, column: number) => r.keys.find((k) => k.row === row && k.column === column)!;
  assert.equal(at(0, 1).text, "B3\nTWO SHOT");
  assert.equal(at(0, 1).key, "item-B3");
  assert.deepEqual(at(0, 1).payload, { itemRef: "B3" });
  assert.equal(at(0, 2).text, "CLAP");
  assert.deepEqual(at(0, 2).payload, { assetId: "applause" });
  assert.equal(at(1, 1).key, "item-C2");
  for (const line of at(1, 1).text.split("\n")) assert.ok(line.length <= LABEL_MAX_CHARS, line);
  assert.ok(r.notes.some((n) => n.startsWith("item-C2: label shortened")), "a shortened label is said");
  assert.equal(at(1, 2).key, "item-A1");
  assert.deepEqual(r.unplaced, [{ fill: "rundown", id: "B3" }], "B3 had no slot left: listed, not dropped");
});

test("B3 twice (a key and a fill) is one action on two keys: refused", () => {
  const p = problems(() =>
    resolveDeckSpec(spec({ keys: [{ at: [0, 1], press: "preview.set", item: "B3" }], fills: [{ fill: "rundown", slots: [[1, 1]], only: ["B3"] }] }), SHOW),
  );
  assert.match(p[0]!, /presses the same thing as keys\[0\]/);
});

test("the grid: column 0 is Companion's page keys, the XL is 4 x 8, a slot holds one key", () => {
  const p = problems(() =>
    resolveDeckSpec(
      spec({
        keys: [
          { at: [0, 0], press: "view.take" },
          { at: [4, 1], press: "record.start" },
          { at: [1, 8], press: "stream.start" },
          { at: [2, 2], press: "view.fallback" },
          { at: [2, 2], press: "breaking.hide" },
        ],
      }),
    ),
  );
  assert.equal(p.length, 4, p.join("\n"));
  assert.match(p[3]!, /\[2, 2\] is already keys\[3\]/);
});

test("labels must fit: at most three lines of twelve characters; generated ones are fitted", () => {
  assert.deepEqual(labelProblems("STOP\nREC"), []);
  assert.equal(labelProblems("A\nB\nC\nD").length, 1);
  assert.equal(labelProblems("THIRTEEN CHAR").length, 1);
  const p = problems(() => resolveDeckSpec(spec({ keys: [{ at: [0, 1], press: "view.take", label: "TAKE IT TO AIR NOW" }] })));
  assert.match(p[0]!, /label "TAKE IT TO AIR NOW" is 18 characters/);
  const f = fitLabel("C2\nA VERY LONG ASSET NAME INDEED");
  assert.equal(f.shortened, true);
  assert.ok(f.text.split("\n").length <= LABEL_MAX_LINES);
  for (const line of f.text.split("\n")) assert.ok(line.length <= LABEL_MAX_CHARS);
  assert.deepEqual(fitLabel("A1\nINTRO"), { text: "A1\nINTRO", shortened: false });
});

test("a spec has no way to turn the guard off, send a free-form command, or hold a token", () => {
  const base = { deckSpec: 1, name: "T", companionPage: 2, keys: [{ at: [1, 2], press: "record.stop" }] };
  assert.doesNotThrow(() => parseDeckSpec(JSON.stringify(base)));
  const refused: Array<[string, unknown]> = [
    ["guard off on the key", { ...base, keys: [{ at: [1, 2], press: "record.stop", guard: false }] }],
    ["a confirm setting", { ...base, keys: [{ at: [1, 2], press: "record.stop", confirm: 0 }] }],
    ["an unguard list", { ...base, unguarded: ["record.stop"] }],
    ["a raw payload", { ...base, keys: [{ at: [1, 2], press: "record.stop", payload: {} }] }],
    ["a colour", { ...base, keys: [{ at: [1, 2], press: "record.stop", colour: 0x00ff00 }] }],
    ["a command off the list", { ...base, keys: [{ at: [1, 2], press: "show.stop" }] }],
    ["show.load", { ...base, keys: [{ at: [1, 2], press: "show.load" }] }],
    ["a token", { ...base, token: "secret" }],
    ["a token on a key", { ...base, keys: [{ at: [1, 2], press: "record.stop", token: "secret" }] }],
    ["a bridge URL with credentials", { ...base, bridge: "http://u:p@127.0.0.1:8470" }],
  ];
  for (const [what, body] of refused) {
    assert.throws(() => parseDeckSpec(JSON.stringify(body)), DeckSpecError, what);
  }
});

test("the guard follows the command: every destructive command is guarded wherever a spec puts it, and the fallback is one press", () => {
  for (const c of DESTRUCTIVE_COMMANDS) assert.ok(GUARDED_COMMANDS.has(c), `${c} is in the bridge's guard`);
  const r = resolveDeckSpec(
    spec({
      keys: (Object.keys(DECK_ACTIONS) as Array<keyof typeof DECK_ACTIONS>).map((press, n) => ({
        at: [Math.floor(n / 7), 1 + (n % 7)] as [number, number],
        press,
        ...(press === "preview.set" ? { item: "A1" } : {}),
        ...(press === "soundboard.play" ? { sound: "sting" } : {}),
      })),
    }),
    SHOW,
  );
  for (const k of r.keys) {
    assert.equal(k.guarded, GUARDED_COMMANDS.has(k.command), k.key);
    if (DESTRUCTIVE_COMMANDS.has(k.command)) assert.equal(k.guarded, true, `${k.key} guarded`);
  }
  assert.equal(r.keys.find((k) => k.command === "view.fallback")!.guarded, false, "the fallback stays a single press");
  const exp = specPageExport(r, 0) as { page: { controls: Record<string, Record<string, { feedbacks?: Array<{ definitionId: string }> }>> } };
  for (const k of r.keys) {
    const fb = exp.page.controls[k.row]![k.column]!.feedbacks ?? [];
    assert.equal(fb.some((f) => f.definitionId === "imageFromUrl"), k.guarded, `${k.key}: the armed picture exactly when guarded`);
  }
});

test("the bridge run with a spec maps its keys and no others, and its guarded keys arm on the first press", async (t) => {
  const r = resolveDeckSpec(
    spec({
      keys: [
        { at: [0, 4], press: "view.take" },
        { at: [1, 2], press: "record.stop" },
        { at: [3, 7], press: "view.fallback" },
        { at: [0, 2], press: "preview.next" },
      ],
      fills: [{ fill: "sounds", slots: [[3, 1]] }],
    }),
    SHOW,
  );
  const { deck, profile } = bridgeProfile("bridge", [], SHOW, r);
  const keys = deck.pages.flatMap((p) => p.banks.flatMap((b) => b.buttons.map((x) => x.key))).sort();
  assert.deepEqual(keys, ["fallback", "preview-next", "rec-stop", "sfx-sting", "take"]);
  assert.deepEqual(profile.entries.map((e) => e.intentId).sort(), ["default-fallback", "default-rec-stop", "default-sfx-sting", "default-take"], "the step key is bridge-only");
  const lines: string[] = [];
  const bridge = await startCompanionBridge({ port: 0, cpUrl: "ws://127.0.0.1:1/nbe/v0.3", token: "unused", requestTimeoutMs: 200, log: (l) => lines.push(l), show: SHOW, spec: r });
  t.after(() => bridge.close());
  const code = (x: PressResult) => (x.body["error"] as { code: string } | undefined)?.code;
  const press = (key: string) => bridge.press({ page: 0, bank: 1, key });
  assert.equal(code(await press("rec-stop")), "BRIDGE_CONFIRM", "guarded: the first press only arms");
  assert.equal(code(await press("fallback")), "BRIDGE_NOT_CONNECTED", "the fallback sends on its first press");
  assert.equal(code(await press("stream-stop")), "BRIDGE_NO_BUTTON", "not in the spec: not mapped");
  assert.equal(code(await press("item-A1")), "BRIDGE_NO_BUTTON", "a show item the spec did not place: not mapped");
  assert.equal(code(await press("preview-prev")), "BRIDGE_NO_BUTTON", "the step key the spec left out: not mapped");
  assert.ok(lines.some((l) => l.includes('deck spec "T": 5 key(s), Companion page 2; no other key is mapped')), lines.join("\n"));
});

test("the generated page and sheet carry no token: the generator never reads one", () => {
  const r = resolveDeckSpec(readDeckSpec(FIRST), SHOW);
  const text = JSON.stringify(specPageExport(r, 0)) + specSheet(r, 0);
  assert.ok(!/token|bearer|authorization/i.test(text), "no token, bearer or authorization anywhere in the output");
});

// ---------------------------------------------------------------------------
// The first show (2026-12-01): shows/first_show, its spec, and a second spec
// for a different show (the dress fixture), both generated, nothing by hand.
// ---------------------------------------------------------------------------

const FIRST_SHOW = join(REPO, "shows/first_show");
const FIRST_SHOW_SPEC = resolve(import.meta.dirname, "../decks/first-show.deck.json");
const DRESS_SPEC = resolve(import.meta.dirname, "../decks/dress.deck.json");

test("the first show's deck: every rundown item and sound placed, labelled by the scene's name and the sound's purpose, all fitting", () => {
  const { show, bindings } = packageShow(FIRST_SHOW);
  const r = resolveDeckSpec(readDeckSpec(FIRST_SHOW_SPEC), show);
  assert.deepEqual(r.unplaced, [], "nothing left off the page");
  assert.equal(r.placeholders, false);
  const items = r.keys.filter((k) => k.role === "rundown").map((k) => k.text.split("\n")[0]);
  assert.deepEqual(items, ["A1", "A2", "A3", "B1", "B2", "B3", "C1"], "rundown ids in the A1/B3 convention, in rundown order");
  for (const id of items) assert.match(id!, /^[A-Z][1-9]$/, "block letter and position, no bare G");
  const a1 = r.keys.find((k) => k.key === "item-A1")!;
  assert.equal(a1.text, "A1\nNEWS OPEN", "the item's title is its scene's name");
  const sounds = r.keys.filter((k) => k.role === "sound").map((k) => k.key);
  assert.deepEqual(sounds, ["sfx-sting_news_open", "sfx-sting_breaking", "sfx-bed_news", "sfx-whoosh", "sfx-hit_soft"]);
  for (const k of r.keys) assert.deepEqual(labelProblems(k.text), [], `${k.key}: ${JSON.stringify(k.text)} fits`);
  const stop = r.keys.find((k) => k.command === "soundboard.stopAll")!;
  assert.equal(stop.text, "STOP\nSOUNDS");
  assert.equal(stop.guarded, false, "stopping sounds is one press");
  const reset = r.keys.find((k) => k.key === "reset-played")!;
  assert.equal(reset.command, "rundown.resetPlayed");
  assert.equal(reset.text, "RESET\nPLAYED");
  assert.equal(reset.guarded, true, "RESET PLAYED needs its second press (the operator's ruling of 2026-12-08, 2)");
  const { deck, profile } = bridgeProfile("bridge", bindings, show, r);
  assert.equal(deck.pages.flatMap((p) => p.banks.flatMap((b) => b.buttons)).length, r.keys.length, "the bridge maps exactly the spec's keys");
  // The bridge-only keys (the preview step, RESET PLAYED) are on the deck but
  // not in the profile: no control-plane command has their names.
  assert.deepEqual(
    profile.entries.filter((e) => e.action === "preview.step" || e.action === "rundown.resetPlayed").map((e) => e.action),
    [],
    "the profile holds control-plane commands only",
  );
  assert.equal(profile.entries.length, r.keys.length - 3, "every spec key but PVW PREV, PVW NEXT and RESET PLAYED");
});

test("a second spec for a different show (the dress fixture) builds from the same rules", () => {
  const { show } = packageShow(join(REPO, "tests/fixtures/dress_show"));
  const r = resolveDeckSpec(readDeckSpec(DRESS_SPEC), show);
  assert.equal(r.companionPage, 3);
  assert.deepEqual(
    r.keys.map((k) => `${k.row},${k.column} ${k.key}`),
    ["0,1 take", "0,3 item-A1", "0,4 item-A3", "1,1 sfx-stab_sfx", "1,2 sfx-stop-all", "3,7 fallback"],
  );
});

test("a manifest without scene names still labels items by what they play", () => {
  const r = resolveDeckSpec(spec({ fills: [{ fill: "rundown", slots: [[1, 1]] }] }), SHOW);
  assert.equal(r.keys[0]!.text, "A1\nINTRO");
});

test("the safety keys keep their own words: no label on a guarded key or the fallback", () => {
  for (const press of ["record.stop", "stream.stop", "rundown.resetPlayed", "view.fallback"] as const) {
    const p = problems(() => resolveDeckSpec(spec({ keys: [{ at: [1, 1], press, label: "TAKE" }] })));
    assert.match(p[0]!, /keeps its own label/, press);
  }
  assert.doesNotThrow(() => resolveDeckSpec(spec({ keys: [{ at: [1, 1], press: "view.take", label: "GO" }] })), "other keys may be relabelled");
});
