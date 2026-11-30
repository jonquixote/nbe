//! The Companion layout generator (2026-11-29): a page export written from
//! the bridge's deck, never from a hand-edited layout. Checked: every key
//! presses a button the bridge has, the guarded keys poll their armed picture, every button
//! has one press action and nothing else, and the output is byte-stable.

import { test } from "node:test";
import assert from "node:assert/strict";

import { bridgeProfile } from "./companion-bridge.js";
import type { ControlBinding } from "./generated/manifest-schema.js";
import { ARMED_RGB } from "./armed-png.js";
import { showCatalog, unknownIds } from "./companion.js";
import {
  ARMED_POLL_MS,
  COLOUR,
  companionPageExport,
  FIRST_DECK,
  keyText,
  layoutSheet,
  RUNDOWN_SLOTS,
  showPlacement,
  SOUND_SLOTS,
  XL_GRID,
} from "./companion-layout.js";

type Control = Record<string, unknown> & { type: string };
type Action = { definitionId: string; connectionId: string; options: Record<string, { value: unknown; isExpression: boolean }> };

function buttons(exp: Record<string, unknown>): Array<{ row: number; column: number; control: Control }> {
  const controls = (exp["page"] as { controls: Record<string, Record<string, Control>> }).controls;
  const out: Array<{ row: number; column: number; control: Control }> = [];
  for (const [r, cols] of Object.entries(controls)) for (const [c, control] of Object.entries(cols)) out.push({ row: Number(r), column: Number(c), control });
  return out;
}

const deck = bridgeProfile("bridge", []).deck;

test("the first deck: a version-12 Companion page export, one legacy button per key, page keys in column 0", () => {
  const exp = companionPageExport(deck, FIRST_DECK);
  assert.equal(exp["version"], 12);
  assert.equal(exp["type"], "page");
  assert.deepEqual((exp["page"] as { gridSize: unknown }).gridSize, XL_GRID);
  const all = buttons(exp);
  assert.deepEqual(
    all.filter((b) => b.column === 0).map((b) => [b.row, b.control.type]).sort(),
    [
      [0, "pageup"],
      [1, "pagenum"],
      [2, "pagedown"],
    ],
  );
  const keyed = all.filter((b) => b.control.type === "button");
  assert.equal(keyed.length, FIRST_DECK.length + 3, "the fixed keys, and the three no-manifest placeholders");
  for (const slot of FIRST_DECK) {
    const b = keyed.find((x) => x.row === slot.row && x.column === slot.column);
    assert.ok(b, `${slot.key} at ${slot.row}/${slot.column}`);
  }
});

test("every key presses a button the bridge's deck has, with one press action and nothing on release, held or rotary", () => {
  const exp = companionPageExport(deck, FIRST_DECK, { bridgeUrl: "http://127.0.0.1:8470/", connectionId: "abc" });
  const deckKeys = new Set(deck.pages.flatMap((p) => p.banks.flatMap((b) => b.buttons.map((x) => `${x.page}/${x.bank}/${x.key}`))));
  for (const { control } of buttons(exp).filter((b) => b.control.type === "button")) {
    const steps = control["steps"] as Record<string, { action_sets: { down: Action[]; up: unknown[] }; options: { runWhileHeld: unknown[] } }>;
    assert.deepEqual(Object.keys(steps), ["0"], "one step");
    const step = steps["0"]!;
    assert.equal(step.action_sets.down.length, 1, "one press action");
    assert.deepEqual(step.action_sets.up, [], "nothing on release");
    assert.deepEqual(step.options.runWhileHeld, [], "nothing while held");
    assert.equal((control["options"] as { rotaryActions: boolean }).rotaryActions, false);
    const a = step.action_sets.down[0]!;
    assert.equal(a.definitionId, "post");
    assert.equal(a.connectionId, "abc");
    const url = a.options["url"]!;
    assert.equal(url.isExpression, false);
    const m = /^http:\/\/127\.0\.0\.1:8470\/press\/(\d+)\/(\d+)\/([^/]+)$/.exec(String(url.value));
    assert.ok(m, `the press URL: ${String(url.value)}`);
    assert.ok(deckKeys.has(`${m[1]}/${m[2]}/${decodeURIComponent(m[3]!)}`), `the bridge has ${String(url.value)}`);
    assert.deepEqual(a.options["body"], { value: "{}", isExpression: false });
  }
  assert.deepEqual(exp["instances"], { abc: { label: "http", moduleId: "generic-http", lastUpgradeIndex: -1 } });
});

test("labels and colours (decision 2): short two-line labels, stop keys red with a 4 Hz armed picture, fallback blue and one press", () => {
  const exp = companionPageExport(deck, FIRST_DECK, { bridgeUrl: "http://127.0.0.1:8470", connectionId: "abc" });
  const at = (key: string) => {
    const s = FIRST_DECK.find((x) => x.key === key)!;
    return buttons(exp).find((b) => b.row === s.row && b.column === s.column)!.control;
  };
  const style = (key: string) => at(key)["style"] as { text: string; bgcolor: number; alignment: string };
  type Feedback = { type: string; definitionId: string; connectionId: string; options: Record<string, { value: unknown; isExpression: boolean }> };
  assert.equal(style("rec-stop").text, "STOP\nREC");
  assert.equal(style("stream-stop").text, "STOP\nSTREAM");
  assert.equal(style("rec-start").text, "START\nREC");
  assert.equal(style("preview-next").text, "PVW\nNEXT");
  for (const key of ["rec-stop", "stream-stop"]) {
    assert.ok(!style(key).text.includes("2x"), "no (PRESS 2x)");
    assert.equal(style(key).bgcolor, COLOUR.guarded);
    assert.equal(style(key).alignment, "center:bottom", "the text sits under the armed picture's CONFIRM");
    const fb = at(key)["feedbacks"] as Feedback[];
    assert.equal(fb.length, 1);
    assert.equal(fb[0]!.type, "feedback");
    assert.equal(fb[0]!.definitionId, "imageFromUrl");
    assert.equal(fb[0]!.connectionId, "abc");
    assert.deepEqual(fb[0]!.options["url"], { value: `http://127.0.0.1:8470/armed/0/1/${key}.png`, isExpression: false });
    assert.deepEqual(fb[0]!.options["interval"], { value: ARMED_POLL_MS, isExpression: false });
  }
  assert.ok(ARMED_POLL_MS >= 200 && ARMED_POLL_MS <= 250, "4 to 5 Hz");
  for (const key of ["rec-start", "stream-start", "take", "fallback", "preview-prev", "preview-next"]) {
    assert.deepEqual(at(key)["feedbacks"], [], `${key}: no feedback`);
    assert.equal(style(key).alignment, "center:center");
  }
  assert.equal(style("fallback").text, "FALLBACK");
  assert.equal(style("take").bgcolor, COLOUR.take);
  const fallback = style("fallback").bgcolor;
  assert.equal(fallback, COLOUR.fallback);
  const amber = (ARMED_RGB[0] << 16) | (ARMED_RGB[1] << 8) | ARMED_RGB[2];
  for (const other of [COLOUR.guarded, COLOUR.take, COLOUR.normal, amber]) assert.notEqual(fallback, other, "the fallback is distinct from red, green, grey and the armed amber");
});

test("the export is byte-stable, and a layout off the grid or with a key twice is refused", () => {
  assert.equal(JSON.stringify(companionPageExport(deck, FIRST_DECK)), JSON.stringify(companionPageExport(deck, FIRST_DECK)));
  assert.throws(() => companionPageExport(deck, [{ key: "take", row: 4, column: 1 }]), /off the XL's grid/);
  assert.throws(() => companionPageExport(deck, [{ key: "take", row: 0, column: 0 }]), /used twice/, "column 0 is the page keys'");
  assert.throws(() => companionPageExport(deck, [{ key: "take", row: 0, column: 1 }, { key: "take", row: 0, column: 2 }]), /twice/);
  assert.throws(() => companionPageExport(deck, [{ key: "nope", row: 0, column: 1 }]), /no default key "nope"/);
});

test("with a manifest that uses page 0, the defaults move and the layout follows them", () => {
  const bindings: ControlBinding[] = [{ id: "take-1", trigger: { kind: "companionKey", page: 0, bank: 1, key: "take" }, action: "view.take", payload: {} }];
  const moved = bridgeProfile("bridge", bindings).deck;
  const exp = companionPageExport(moved, FIRST_DECK);
  const urls = buttons(exp)
    .filter((b) => b.control.type === "button")
    .map((b) => String(((b.control["steps"] as Record<string, { action_sets: { down: Action[] } }>)["0"]!.action_sets.down[0]!.options["url"]!.value)));
  assert.ok(urls.every((u) => u.includes("/press/1/1/")), urls.join("\n"));
  const armed = buttons(exp).flatMap((b) => ((b.control["feedbacks"] as Array<{ options: { url: { value: string } } }> | undefined) ?? []).map((f) => f.options.url.value));
  assert.equal(armed.length, 2);
  assert.ok(armed.every((u) => u.includes("/armed/1/1/")), armed.join("\n"));
});

test("the sheet lists the same keys for building the page by hand", () => {
  const sheet = layoutSheet(deck, FIRST_DECK);
  for (const slot of FIRST_DECK) assert.ok(sheet.includes(`/press/0/1/${slot.key} |`), slot.key);
  assert.ok(sheet.includes("| STOP REC | record.stop |"));
  assert.ok(sheet.startsWith("NO MANIFEST: the rundown and sound keys are PLACEHOLDERS"), sheet.split("\n")[0]);
  assert.ok(sheet.includes("/armed/0/1/rec-stop.png, 250 ms"));
  assert.ok(!sheet.includes("2x"));
  assert.equal(keyText({ page: 0, bank: 1, key: "next", bindingId: null, label: "Next item (placeholder A1)", command: "preview.set", payload: {} }), "NEXT ITEM\nPLACEHOLDER");
});

// ---------------------------------------------------------------------------
// The loaded show's keys (2026-11-30): ids from the manifest, never by hand
// ---------------------------------------------------------------------------

const manifest = (items: Array<[string, string]>, sounds: string[], bindings: ControlBinding[] = []) => ({
  assets: [
    { id: "fallback", kind: "image" },
    ...items.map(([, asset]) => ({ id: asset, kind: "video" })),
    ...sounds.map((id) => ({ id, kind: "audio" })),
  ],
  rundown: { items: items.map(([id, asset]) => ({ id, kind: "clipRef", assetId: asset })) },
  control: { bindings },
});
const showDeck = (m: ReturnType<typeof manifest>) => bridgeProfile("bridge", m.control.bindings, showCatalog(m)).deck;
const pageText = (exp: Record<string, unknown>) =>
  buttons(exp)
    .filter((b) => b.control.type === "button")
    .map((b) => ({ row: b.row, column: b.column, text: (b.control["style"] as { text: string }).text }));

test("with a manifest: one key per rundown item and per sound, named from the manifest, in rundown order; no placeholders", () => {
  const m = manifest([["A1", "intro_clip"], ["A2", "weather-map"], ["B3", "close"]], ["stab_sfx", "applause"]);
  const d = showDeck(m);
  const exp = companionPageExport(d, FIRST_DECK);
  assert.equal((exp["page"] as { name: string }).name, "NBE", "no placeholder note");
  const t = pageText(exp);
  const at = (row: number, column: number) => t.find((x) => x.row === row && x.column === column)?.text;
  assert.equal(at(RUNDOWN_SLOTS[0]!.row, RUNDOWN_SLOTS[0]!.column), "A1\nINTRO CLIP");
  assert.equal(at(RUNDOWN_SLOTS[1]!.row, RUNDOWN_SLOTS[1]!.column), "A2\nWEATHER MAP");
  assert.equal(at(RUNDOWN_SLOTS[2]!.row, RUNDOWN_SLOTS[2]!.column), "B3\nCLOSE");
  assert.equal(at(SOUND_SLOTS[0]!.row, SOUND_SLOTS[0]!.column), "STAB SFX", "rundown order, then the manifest's asset order");
  assert.equal(at(SOUND_SLOTS[1]!.row, SOUND_SLOTS[1]!.column), "APPLAUSE");
  assert.ok(!t.some((x) => /PLACEHOLDER|SFX \d/.test(x.text)), JSON.stringify(t));
  const urls = buttons(exp)
    .filter((b) => b.control.type === "button")
    .map((b) => String(((b.control["steps"] as Record<string, { action_sets: { down: Action[] } }>)["0"]!.action_sets.down[0]!.options["url"]!.value)));
  for (const k of ["item-A1", "item-A2", "item-B3", "sfx-stab_sfx", "sfx-applause"]) assert.ok(urls.some((u) => u.endsWith(`/press/0/1/${k}`)), k);
  const home = d.pages[0]!.banks[0]!.buttons;
  assert.deepEqual(home.find((b) => b.key === "item-A2")!.payload, { itemRef: "A2" });
  assert.deepEqual(home.find((b) => b.key === "sfx-applause")!.payload, { assetId: "applause" });
  assert.equal(home.find((b) => b.key === "sfx-applause")!.command, "soundboard.play");
  assert.ok(!home.some((b) => ["next", "cut", "arm-next", "sfx-1", "sfx-2"].includes(b.key)));
  assert.ok(layoutSheet(d, FIRST_DECK).startsWith("Rundown and sound keys from the loaded show's manifest."));
});

test("more items or sounds than slots: the first ones are placed, the rest listed, never dropped silently", () => {
  const items = Array.from({ length: RUNDOWN_SLOTS.length + 2 }, (_, n): [string, string] => [`A${n + 1}`, `clip_${n + 1}`]);
  const sounds = Array.from({ length: SOUND_SLOTS.length + 1 }, (_, n) => `snd_${n + 1}`);
  const d = showDeck(manifest(items, sounds));
  const p = showPlacement(d);
  assert.equal(p.placed.length, RUNDOWN_SLOTS.length + SOUND_SLOTS.length);
  assert.deepEqual(p.unplaced.map((b) => b.key), [`item-A${RUNDOWN_SLOTS.length + 1}`, `item-A${RUNDOWN_SLOTS.length + 2}`, `sfx-snd_${SOUND_SLOTS.length + 1}`]);
  assert.deepEqual(
    p.placed.filter((x) => x.key.startsWith("item-")).map((x) => x.key),
    items.slice(0, RUNDOWN_SLOTS.length).map(([id]) => `item-${id}`),
    "rundown order, not key order (the deck sorts item-A10 before item-A2)",
  );
  assert.match(layoutSheet(d, FIRST_DECK), /Not on this page \(no free slot\): item-A9, item-A10, sfx-snd_6\./);
  const cells = new Set(buttons(companionPageExport(d, FIRST_DECK)).map((b) => `${b.row}/${b.column}`));
  assert.equal(cells.size, buttons(companionPageExport(d, FIRST_DECK)).length, "no cell used twice");
  assert.ok(!cells.has("3/6"), "the cell beside the fallback stays empty");
});

test("a key bound to an id the manifest does not have fails at generation, not on air", () => {
  const bind = (id: string, action: string, payload: Record<string, unknown>): ControlBinding => ({
    id,
    trigger: { kind: "companionKey", page: 1, bank: 1, key: id },
    action,
    payload,
  });
  const ok = manifest([["A1", "intro_clip"]], ["stab_sfx"], [bind("p", "preview.set", { itemRef: "A1" }), bind("s", "soundboard.play", { assetId: "stab_sfx" })]);
  assert.doesNotThrow(() => showDeck(ok));
  for (const [b, why] of [
    [bind("x", "preview.set", { itemRef: "Z9" }), /binding x \(preview\.set\): itemRef "Z9" is not a rundown item of the loaded show/],
    [bind("y", "item.arm", { itemId: "A7" }), /itemId "A7" is not a rundown item/],
    [bind("z", "soundboard.play", { assetId: "sfx-1" }), /assetId "sfx-1" is not an asset of the loaded show/],
    [bind("w", "soundboard.play", { assetId: "intro_clip" }), /assetId "intro_clip" is not an audio asset/],
  ] as const) {
    const m = manifest([["A1", "intro_clip"]], ["stab_sfx"], [b]);
    assert.throws(() => showDeck(m), why);
    assert.equal(unknownIds([b], showCatalog(m)).length, 1);
  }
});
