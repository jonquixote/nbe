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
//!        [--package <dir>] [--profile bridge] [--bridge http://127.0.0.1:8470]
//!        [--connection-id <id>] [--connection-label http] [--layout first]
//!        [--sheet]   (a plain table of the same layout instead, for building by hand)

import { writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

import { bridgeProfile, DEFAULT_BRIDGE_PORT, packageBindings } from "./companion-bridge.js";
import type { Deck, DeckButton } from "./companion.js";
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

function background(b: DeckButton): number {
  if (GUARDED_COMMANDS.has(b.command)) return COLOUR.guarded;
  if (b.command === "view.fallback") return COLOUR.fallback;
  if (b.command === "view.take") return COLOUR.take;
  return COLOUR.normal;
}

/** The key's text: its short label, else its deck label in capitals. */
export function keyText(b: DeckButton): string {
  return SHORT_LABELS[b.key] ?? b.label.replace(/\s*\(placeholder[^)]*\)/i, "").toUpperCase();
}

const value = <T>(v: T): { value: T; isExpression: false } => ({ value: v, isExpression: false });

function pressUrl(o: LayoutOptions, b: DeckButton): string {
  return `${o.bridgeUrl}/press/${b.page}/${b.bank}/${encodeURIComponent(b.key)}`;
}

function armedUrl(o: LayoutOptions, b: DeckButton): string {
  return `${o.bridgeUrl}/armed/${b.page}/${b.bank}/${encodeURIComponent(b.key)}.png`;
}

function buttonControl(o: LayoutOptions, b: DeckButton): Record<string, unknown> {
  const guarded = GUARDED_COMMANDS.has(b.command);
  return {
    type: "button",
    options: { stepProgression: "auto", rotaryActions: false },
    style: {
      text: keyText(b),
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

/** A Companion page export (version 12) of `layout` over `deck`. */
export function companionPageExport(deck: Deck, layout: readonly LayoutSlot[], opts: Partial<LayoutOptions> = {}): Record<string, unknown> {
  const o: LayoutOptions = { ...DEFAULT_LAYOUT_OPTIONS, ...opts, bridgeUrl: (opts.bridgeUrl ?? DEFAULT_LAYOUT_OPTIONS.bridgeUrl).replace(/\/+$/, "") };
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
  const keys = new Set<string>();
  for (const slot of layout) {
    if (keys.has(slot.key)) throw new Error(`key ${slot.key} is in the layout twice`);
    keys.add(slot.key);
    put(slot.row, slot.column, buttonControl(o, defaultButton(deck, slot.key)));
  }
  return {
    version: 12,
    type: "page",
    companionBuild: "nbe-companion-layout",
    page: { name: o.pageName, controls, gridSize: { ...XL_GRID } },
    instances: { [o.connectionId]: { label: o.connectionLabel, moduleId: "generic-http", lastUpgradeIndex: -1 } },
    connectionCollections: [],
    oldPageNumber: 1,
  };
}

/** The same layout as a table, for building it by hand. */
export function layoutSheet(deck: Deck, layout: readonly LayoutSlot[], opts: Partial<LayoutOptions> = {}): string {
  const o: LayoutOptions = { ...DEFAULT_LAYOUT_OPTIONS, ...opts };
  const rows = [...layout]
    .sort((a, b) => a.row - b.row || a.column - b.column)
    .map((s) => {
      const b = defaultButton(deck, s.key);
      const fb = GUARDED_COMMANDS.has(b.command) ? `Image from URL ${armedUrl(o, b)}, ${ARMED_POLL_MS} ms; text bottom` : "";
      return `| ${s.row} | ${s.column} | ${keyText(b).replace("\n", " ")} | ${b.command} | POST ${pressUrl(o, b)} | ${fb} |`;
    });
  return [
    "| row | column | text | command | Press action (generic-http post, body {}) | Feedback (generic-http) |",
    "|---|---|---|---|---|---|",
    "| 0 | 0 | page up | | | |",
    "| 1 | 0 | page number | | | |",
    "| 2 | 0 | page down | | | |",
    ...rows,
  ].join("\n");
}

function arg(argv: string[], name: string): string | undefined {
  const i = argv.indexOf(`--${name}`);
  return i >= 0 ? argv[i + 1] : undefined;
}

function main(argv: string[]): void {
  const out = arg(argv, "out");
  const layoutName = arg(argv, "layout") ?? "first";
  const layout = LAYOUTS[layoutName];
  if (!layout) {
    console.error(`companion-layout: no layout "${layoutName}" (have: ${Object.keys(LAYOUTS).join(", ")})`);
    process.exit(2);
  }
  const pkg = arg(argv, "package");
  const { deck } = bridgeProfile(arg(argv, "profile") ?? "bridge", pkg ? packageBindings(pkg) : []);
  const opts: Partial<LayoutOptions> = {};
  const bridge = arg(argv, "bridge");
  const conn = arg(argv, "connection-id");
  const label = arg(argv, "connection-label");
  if (bridge) opts.bridgeUrl = bridge;
  if (conn) opts.connectionId = conn;
  if (label) opts.connectionLabel = label;
  const text = argv.includes("--sheet")
    ? layoutSheet(deck, layout, opts)
    : `${JSON.stringify(companionPageExport(deck, layout, opts), null, 2)}\n`;
  if (out) {
    writeFileSync(out, text);
    console.log(`companion-layout: wrote ${out} (layout ${layoutName}, ${layout.length} keys)`);
  } else {
    process.stdout.write(text);
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) main(process.argv.slice(2));
