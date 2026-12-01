//! Companion layout generator (2026-11-29): the deck definition (the bridge's
//! deck: `generateDeck` plus its preview-step keys) is the one source of
//! truth; this writes a Companion page export from it, for the operator to
//! import. It never touches Companion: nothing here talks to it or writes its
//! config.
//!
//! Format: a Companion page export, file version 12, with legacy `button`
//! controls. Companion 5.1.3 exports version 12 and upgrades any imported
//! file through its own `upgradeImport` steps (companion/lib/Data/Upgrade.ts);
//! its v12 -> v13 step turns a legacy `button` (style text/size/colours) into
//! the layered button it stores. Entity options are `{value, isExpression}`
//! from v11 on. The generic-http action is `post` with url/body/header/
//! contenttype (the user's NEXT A1 button, handoff 02 section 10).
//! A guarded key's CONFIRM state is generic-http 3.x's "Image from URL"
//! feedback (`imageFromUrl`: url, header, interval in ms), polling the
//! bridge's GET /armed/<page>/<bank>/<key>.png every 250 ms (`armed-png.ts`;
//! Companion's own interval triggers cannot go below 1 s).
//! UNVERIFIED until a file is imported into Companion: this was written
//! from Companion's source, not checked against an import.
//!
//! Run: npm run companion-layout -- --out <file.companionconfig>
//!        [--spec <deck.json>] [--package <dir>] [--profile bridge] [--bridge http://127.0.0.1:8470]
//!        [--connection-id <id>] [--connection-label http] [--layout first]
//!        [--sheet]   (a plain table of the same layout instead, for building by hand)
//!
//! With --spec, the page is the deck spec's (`deck-spec.ts`): its keys, its
//! name, its labels, checked against --package's manifest; the bridge run
//! with the same --deck and --package maps exactly those keys.
//! Without --spec, the built-in first layout:
//! with --package, the rundown and sound keys are the show's own: one per
//! rundown item and one per audio asset, named by their manifest ids, and a
//! binding naming an id the manifest lacks fails here (exit 2), not on air.
//! Without it, the old placeholders (A1, sfx-1, sfx-2), and the page name,
//! the sheet and the console all say PLACEHOLDERS.

import { writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

import { bridgeProfile, DEFAULT_BRIDGE_PORT, packageShow } from "./companion-bridge.js";
import { homePage, type Deck, type DeckButton } from "./companion.js";
import { fitLabel, readDeckSpec, resolveDeckSpec, type ResolvedDeck } from "./deck-spec.js";
import { GUARDED_COMMANDS } from "./deck-guard.js";

/** Stream Deck XL: 4 rows of 8. Column 0 keeps Companion's page keys. */
export const XL_GRID = Object.freeze({ minColumn: 0, maxColumn: 7, minRow: 0, maxRow: 3 });

export interface LayoutSlot {
  /** The deck key (the default buttons' page and bank 1). */
  key: string;
  row: number;
  column: number;
}

/**
 * The first deck, as the user approved it on 2026-11-29 (decision 1):
 * preview previous/next and TAKE on the top row; record and stream, start
 * then stop, on rows 1 and 2; the fallback alone in the bottom-right corner,
 * away from the stops, one press. Column 0 holds Companion's page up / page
 * number / page down.
 */
export const FIRST_DECK: readonly LayoutSlot[] = Object.freeze([
  { key: "preview-prev", row: 0, column: 1 },
  { key: "preview-next", row: 0, column: 2 },
  { key: "take", row: 0, column: 4 },
  { key: "rec-start", row: 1, column: 1 },
  { key: "rec-stop", row: 1, column: 2 },
  { key: "stream-start", row: 2, column: 1 },
  { key: "stream-stop", row: 2, column: 2 },
  { key: "fallback", row: 3, column: 7 },
]);

export const LAYOUTS: Readonly<Record<string, readonly LayoutSlot[]>> = Object.freeze({ first: FIRST_DECK });

/**
 * Where the loaded show's keys go (2026-11-30): rundown items, in rundown
 * order, to the right of record/stream (rows 1-2, columns 4-7); sounds along
 * the bottom row (columns 1-5), with column 6 left empty beside the
 * fallback. Which items and sounds belong on the first deck is the user's
 * open question; until then every one that fits is placed, the rest listed.
 */
export const RUNDOWN_SLOTS: ReadonlyArray<{ row: number; column: number }> = Object.freeze(
  [1, 2].flatMap((row) => [4, 5, 6, 7].map((column) => ({ row, column }))),
);
export const SOUND_SLOTS: ReadonlyArray<{ row: number; column: number }> = Object.freeze([1, 2, 3, 4, 5].map((column) => ({ row: 3, column })));

/** Whether the deck's rundown and sound keys are the no-manifest placeholders. */
export function usesPlaceholders(deck: Deck): boolean {
  return showKeys(deck, "rundown").concat(showKeys(deck, "sound")).some((b) => /placeholder/i.test(b.label));
}

/** The deck's default-page keys of a role, in rundown / asset order. */
function showKeys(deck: Deck, role: "rundown" | "sound"): DeckButton[] {
  return deck.pages
    .flatMap((p) => p.banks.flatMap((b) => b.buttons))
    .filter((b) => b.bindingId === null && b.bank === 1 && b.role === role)
    .sort((a, b) => (a.seq ?? 0) - (b.seq ?? 0));
}

/** The show's keys placed on the page, and those that did not fit. */
export function showPlacement(deck: Deck): { placed: Array<LayoutSlot & { button: DeckButton }>; unplaced: DeckButton[] } {
  const placed: Array<LayoutSlot & { button: DeckButton }> = [];
  const unplaced: DeckButton[] = [];
  for (const [role, slots] of [["rundown", RUNDOWN_SLOTS], ["sound", SOUND_SLOTS]] as const) {
    showKeys(deck, role).forEach((button, n) => {
      const slot = slots[n];
      if (slot) placed.push({ key: button.key, ...slot, button });
      else unplaced.push(button);
    });
  }
  return { placed, unplaced };
}

export interface LayoutOptions {
  /** The bridge's base URL, no trailing slash. */
  bridgeUrl: string;
  /** The Companion connection id the actions name; on import Companion offers to map it to an existing connection. */
  connectionId: string;
  connectionLabel: string;
  pageName: string;
}

export const DEFAULT_LAYOUT_OPTIONS: Readonly<LayoutOptions> = Object.freeze({
  bridgeUrl: `http://127.0.0.1:${DEFAULT_BRIDGE_PORT}`,
  connectionId: "nbe-bridge-http",
  connectionLabel: "http",
  pageName: "NBE",
});

/** The deck's button for a key on the default buttons' page, bank 1. */
function defaultButton(deck: Deck, key: string): DeckButton {
  for (const page of deck.pages) {
    for (const bank of page.banks) {
      for (const b of bank.buttons) {
        if (b.bindingId === null && b.bank === 1 && b.key === key) return b;
      }
    }
  }
  throw new Error(`the deck has no default key "${key}"`);
}

/**
 * Colours as Companion stores them: 0xRRGGBB (the user's decision 2,
 * 2026-11-29). Stop keys red; their armed state amber (the bridge's picture,
 * `ARMED_RGB`), so it cannot be taken for a tally; TAKE green; the fallback
 * blue, distinct from all three; the rest dark grey.
 */
export const COLOUR = Object.freeze({
  white: 0xffffff,
  black: 0x000000,
  guarded: 0xb00000,
  fallback: 0x1f4e9b,
  take: 0x006400,
  normal: 0x202020,
});

/** How often Companion polls a guarded key's armed picture: 250 ms, 4 Hz. */
export const ARMED_POLL_MS = 250;

/** Short two-line labels (decision 2): no "(PRESS 2x)". Other keys use their deck label. */
export const SHORT_LABELS: Readonly<Record<string, string>> = Object.freeze({
  "preview-prev": "PVW\nPREV",
  "preview-next": "PVW\nNEXT",
  take: "TAKE",
  "rec-start": "START\nREC",
  "rec-stop": "STOP\nREC",
  "stream-start": "START\nSTREAM",
  "stream-stop": "STOP\nSTREAM",
  fallback: "FALLBACK",
});

function background(b: Pick<KeyRow, "command">): number {
  if (GUARDED_COMMANDS.has(b.command)) return COLOUR.guarded;
  if (b.command === "view.fallback") return COLOUR.fallback;
  if (b.command === "view.take") return COLOUR.take;
  return COLOUR.normal;
}

const pretty = (id: string): string => id.replace(/[_-]+/g, " ").trim().toUpperCase();

/**
 * The key's text. Fixed keys: their short label. A placeholder: its label and
 * PLACEHOLDER. A rundown key: the item's id over what it plays; a sound: the
 * asset's id (an asset has no other name in the manifest).
 */
export function keyText(b: DeckButton): string {
  const fixed = SHORT_LABELS[b.key];
  if (fixed !== undefined) return fixed;
  // Generated text is fitted to the key (deck-spec.ts `fitLabel`), as a spec's is.
  if (/\(placeholder/i.test(b.label)) return fitLabel(`${b.label.replace(/\s*\(placeholder[^)]*\)/i, "").toUpperCase()}\nPLACEHOLDER`).text;
  if (b.role === "rundown") {
    const [id, ...rest] = b.label.split(" ");
    return fitLabel(rest.length > 0 ? `${id}\n${pretty(rest.join(" "))}` : (id ?? "")).text;
  }
  if (b.role === "sound") return fitLabel(pretty(b.label)).text;
  return b.label.toUpperCase();
}

const value = <T>(v: T): { value: T; isExpression: false } => ({ value: v, isExpression: false });

/** One key on the page: where, which bridge button it presses, and its text. */
export interface KeyRow {
  row: number;
  column: number;
  page: number;
  bank: number;
  key: string;
  command: string;
  text: string;
}

function pressUrl(o: LayoutOptions, b: Pick<KeyRow, "page" | "bank" | "key">): string {
  return `${o.bridgeUrl}/press/${b.page}/${b.bank}/${encodeURIComponent(b.key)}`;
}

function armedUrl(o: LayoutOptions, b: Pick<KeyRow, "page" | "bank" | "key">): string {
  return `${o.bridgeUrl}/armed/${b.page}/${b.bank}/${encodeURIComponent(b.key)}.png`;
}

/** A deck button at a slot, with its text from `keyText`. */
function rowOf(slot: { row: number; column: number }, b: DeckButton): KeyRow {
  return { row: slot.row, column: slot.column, page: b.page, bank: b.bank, key: b.key, command: b.command, text: keyText(b) };
}

function buttonControl(o: LayoutOptions, b: KeyRow): Record<string, unknown> {
  // The guard is the bridge's rule for the command (deck-guard.ts), so the
  // armed picture follows the command too: never a per-key choice.
  const guarded = GUARDED_COMMANDS.has(b.command);
  return {
    type: "button",
    options: { stepProgression: "auto", rotaryActions: false },
    style: {
      text: b.text,
      textExpression: false,
      size: "auto",
      // A guarded key's text sits low, under the armed picture's CONFIRM.
      alignment: guarded ? "center:bottom" : "center:center",
      pngalignment: "center:center",
      color: COLOUR.white,
      bgcolor: background(b),
      show_topbar: "default",
      png64: null,
    },
    feedbacks: guarded
      ? [
          {
            type: "feedback",
            id: `nbe-armed-${b.page}-${b.bank}-${b.key}`,
            connectionId: o.connectionId,
            definitionId: "imageFromUrl",
            options: { url: value(armedUrl(o, b)), header: value(""), interval: value(ARMED_POLL_MS) },
            isInverted: false,
          },
        ]
      : [],
    // One press action and nothing on release, held or rotary: exactly the
    // shape of the button verified on the deck on 2026-11-28.
    steps: {
      "0": {
        action_sets: {
          down: [
            {
              type: "action",
              id: `nbe-${b.page}-${b.bank}-${b.key}`,
              connectionId: o.connectionId,
              definitionId: "post",
              options: {
                url: value(pressUrl(o, b)),
                body: value("{}"),
                header: value(""),
                contenttype: value("application/json"),
              },
            },
          ],
          up: [],
        },
        options: { runWhileHeld: [] },
      },
    },
    localVariables: [],
  };
}

/** The keys of `layout` over `deck`: the fixed slots, then the show's keys that fit. */
export function layoutRows(deck: Deck, layout: readonly LayoutSlot[]): KeyRow[] {
  const keys = new Set<string>();
  const rows: KeyRow[] = [];
  const add = (key: string, r: KeyRow): void => {
    if (keys.has(key)) throw new Error(`key ${key} is in the layout twice`);
    keys.add(key);
    rows.push(r);
  };
  for (const slot of layout) add(slot.key, rowOf(slot, defaultButton(deck, slot.key)));
  for (const p of showPlacement(deck).placed) add(p.key, rowOf(p, p.button));
  return rows;
}

/** A resolved deck spec's keys, pressing the bridge's buttons on `page` (its home page), bank 1. */
export function specRows(spec: ResolvedDeck, page: number): KeyRow[] {
  return spec.keys.map((k) => ({ row: k.row, column: k.column, page, bank: 1, key: k.key, command: k.command, text: k.text }));
}

function options(opts: Partial<LayoutOptions>): LayoutOptions {
  return { ...DEFAULT_LAYOUT_OPTIONS, ...opts, bridgeUrl: (opts.bridgeUrl ?? DEFAULT_LAYOUT_OPTIONS.bridgeUrl).replace(/\/+$/, "") };
}

/** A Companion page export (version 12) of these keys, page keys in column 0. */
export function pageExport(rows: readonly KeyRow[], placeholders: boolean, opts: Partial<LayoutOptions> = {}): Record<string, unknown> {
  const o = options(opts);
  const controls: Record<number, Record<number, Record<string, unknown>>> = {};
  const put = (row: number, column: number, control: Record<string, unknown>): void => {
    if (row < XL_GRID.minRow || row > XL_GRID.maxRow || column < XL_GRID.minColumn || column > XL_GRID.maxColumn) {
      throw new Error(`row ${row} column ${column} is off the XL's grid`);
    }
    const r = (controls[row] ??= {});
    if (r[column]) throw new Error(`row ${row} column ${column} is used twice`);
    r[column] = control;
  };
  put(0, 0, { type: "pageup" });
  put(1, 0, { type: "pagenum" });
  put(2, 0, { type: "pagedown" });
  for (const r of rows) put(r.row, r.column, buttonControl(o, r));
  // Without a manifest the show's keys are placeholders: the page says so.
  const name = placeholders ? `${o.pageName} (PLACEHOLDERS: no manifest)` : o.pageName;
  return {
    version: 12,
    type: "page",
    companionBuild: "nbe-companion-layout",
    page: { name, controls, gridSize: { ...XL_GRID } },
    instances: { [o.connectionId]: { label: o.connectionLabel, moduleId: "generic-http", lastUpgradeIndex: -1 } },
    connectionCollections: [],
    oldPageNumber: 1,
  };
}

/** A Companion page export (version 12) of `layout` over `deck`. */
export function companionPageExport(deck: Deck, layout: readonly LayoutSlot[], opts: Partial<LayoutOptions> = {}): Record<string, unknown> {
  return pageExport(layoutRows(deck, layout), usesPlaceholders(deck), opts);
}

/** A resolved deck spec's Companion page export, named after the spec. */
export function specPageExport(spec: ResolvedDeck, page: number, opts: Partial<LayoutOptions> = {}): Record<string, unknown> {
  return pageExport(specRows(spec, page), spec.placeholders, { pageName: spec.name, ...opts });
}

/** The keys as a table, for building by hand or reading before a board session. */
export function sheet(rows: readonly KeyRow[], notes: readonly string[], opts: Partial<LayoutOptions> = {}): string {
  const o = options(opts);
  const lines = [...rows]
    .sort((a, b) => a.row - b.row || a.column - b.column)
    .map((b) => {
      const fb = GUARDED_COMMANDS.has(b.command) ? `Image from URL ${armedUrl(o, b)}, ${ARMED_POLL_MS} ms; text bottom` : "";
      return `| ${b.row} | ${b.column} | ${b.text.replace(/\n/g, " ")} | ${b.command} | POST ${pressUrl(o, b)} | ${fb} |`;
    });
  return [
    ...notes,
    "",
    "| row | column | text | command | Press action (generic-http post, body {}) | Feedback (generic-http) |",
    "|---|---|---|---|---|---|",
    "| 0 | 0 | page up | | | |",
    "| 1 | 0 | page number | | | |",
    "| 2 | 0 | page down | | | |",
    ...lines,
  ].join("\n");
}

/** The same layout as a table, for building it by hand. */
export function layoutSheet(deck: Deck, layout: readonly LayoutSlot[], opts: Partial<LayoutOptions> = {}): string {
  const show = showPlacement(deck);
  const notes = [
    usesPlaceholders(deck)
      ? "NO MANIFEST: the rundown and sound keys are PLACEHOLDERS (A1, sfx-1, sfx-2). Pass --package <show> for the show's own ids."
      : "Rundown and sound keys from the loaded show's manifest.",
    ...(show.unplaced.length > 0 ? [`Not on this page (no free slot): ${show.unplaced.map((b) => b.key).join(", ")}.`] : []),
  ];
  return sheet(layoutRows(deck, layout), notes, opts);
}

/** A resolved spec's sheet: the same table, with its placeholders, unplaced ids and shortened labels said. */
export function specSheet(spec: ResolvedDeck, page: number, opts: Partial<LayoutOptions> = {}): string {
  const notes = [
    `Deck spec "${spec.name}", Companion page ${spec.companionPage} (applying replaces that page whole; no other page is touched).`,
    spec.placeholders
      ? "NO MANIFEST: the rundown and sound keys are PLACEHOLDERS (A1, sfx-1, sfx-2). Pass --package <show> for the show's own ids."
      : "Rundown and sound keys from the loaded show's manifest.",
    ...(spec.unplaced.length > 0 ? [`Not on this page (no slot left): ${spec.unplaced.map((u) => `${u.fill} ${u.id}`).join(", ")}.`] : []),
    ...spec.notes.map((n) => `Note: ${n}.`),
  ];
  return sheet(specRows(spec, page), notes, opts);
}

function arg(argv: string[], name: string): string | undefined {
  const i = argv.indexOf(`--${name}`);
  return i >= 0 ? argv[i + 1] : undefined;
}

function main(argv: string[]): void {
  const out = arg(argv, "out");
  const specFile = arg(argv, "spec");
  const layoutName = arg(argv, "layout") ?? "first";
  const layout = LAYOUTS[layoutName];
  if (!specFile && !layout) {
    console.error(`companion-layout: no layout "${layoutName}" (have: ${Object.keys(LAYOUTS).join(", ")})`);
    process.exit(2);
  }
  const pkg = arg(argv, "package");
  const opts: Partial<LayoutOptions> = {};
  const bridge = arg(argv, "bridge");
  const conn = arg(argv, "connection-id");
  const label = arg(argv, "connection-label");
  if (bridge) opts.bridgeUrl = bridge;
  if (conn) opts.connectionId = conn;
  if (label) opts.connectionLabel = label;
  let text: string;
  let summary: string[];
  try {
    const loaded = pkg ? packageShow(pkg) : undefined;
    if (specFile) {
      const spec = resolveDeckSpec(readDeckSpec(specFile), loaded?.show);
      // The bridge, given the same spec and package, maps exactly these keys:
      // building its profile here proves it (and fails as the bridge would).
      bridgeProfile(arg(argv, "profile") ?? "bridge", loaded?.bindings ?? [], loaded?.show, spec);
      const page = homePage(loaded?.bindings ?? []);
      text = argv.includes("--sheet") ? `${specSheet(spec, page, opts)}\n` : `${JSON.stringify(specPageExport(spec, page, opts), null, 2)}\n`;
      summary = [
        `spec ${specFile}, Companion page ${spec.companionPage}, ${spec.keys.length} keys`,
        ...(spec.placeholders ? ["NO MANIFEST: the rundown and sound keys are PLACEHOLDERS (A1, sfx-1, sfx-2)"] : []),
        ...(spec.unplaced.length > 0 ? [`not on this page (no slot left): ${spec.unplaced.map((u) => `${u.fill} ${u.id}`).join(", ")}`] : []),
        ...spec.notes,
      ];
    } else {
      const { deck } = bridgeProfile(arg(argv, "profile") ?? "bridge", loaded?.bindings ?? [], loaded?.show);
      text = argv.includes("--sheet") ? layoutSheet(deck, layout!, opts) : `${JSON.stringify(companionPageExport(deck, layout!, opts), null, 2)}\n`;
      const show = showPlacement(deck);
      summary = [
        `layout ${layoutName}, ${layout!.length} fixed keys, ${show.placed.length} show keys`,
        ...(usesPlaceholders(deck) ? ["NO MANIFEST: the rundown and sound keys are PLACEHOLDERS (A1, sfx-1, sfx-2)"] : []),
        ...(show.unplaced.length > 0 ? [`not on this page (no free slot): ${show.unplaced.map((b) => b.key).join(", ")}`] : []),
      ];
    }
  } catch (err) {
    console.error(`companion-layout: ${(err as Error).message}`);
    process.exit(2);
  }
  if (out) {
    writeFileSync(out, text);
    console.log(`companion-layout: wrote ${out}`);
    for (const line of summary) console.log(`companion-layout: ${line}`);
  } else {
    process.stdout.write(text);
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) main(process.argv.slice(2));
