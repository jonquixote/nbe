//! The Companion layout generator (2026-11-29): a page export written from
//! the bridge's deck, never from a hand-edited layout. Checked: every key
//! presses a button the bridge has, the guarded keys poll their armed picture, every button
//! has one press action and nothing else, and the output is byte-stable.

import { test } from "node:test";
import assert from "node:assert/strict";

import { bridgeProfile } from "./companion-bridge.js";
import type { ControlBinding } from "./generated/manifest-schema.js";
import { ARMED_RGB } from "./armed-png.js";
import { ARMED_POLL_MS, COLOUR, companionPageExport, FIRST_DECK, keyText, layoutSheet, XL_GRID } from "./companion-layout.js";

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
  assert.equal(keyed.length, FIRST_DECK.length);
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
  assert.ok(sheet.includes("/armed/0/1/rec-stop.png, 250 ms"));
  assert.ok(!sheet.includes("2x"));
  assert.equal(keyText({ page: 0, bank: 1, key: "next", bindingId: null, label: "Next item (placeholder A1)", command: "preview.set", payload: {} }), "NEXT ITEM");
});
