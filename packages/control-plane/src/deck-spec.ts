//! The deck spec (2026-12-01): a deck is declared, not hand-built. One small
//! JSON file says which keys exist, where each sits, what it presses and, if
//! it must, what it says; `resolveDeckSpec` checks it against the loaded
//! show's manifest and turns it into the keys that both the bridge's mappings
//! (`bridgeProfile(..., spec)`) and the Companion page (`companion-layout.ts`)
//! are generated from. The same spec and manifest give byte-identical output.
//!
//! What a spec cannot do, by construction:
//! - name a command that is not on the deck's list (`DECK_ACTIONS`): no
//!   free-form command or payload, so no show.stop, no show.load, nothing an
//!   operator key was never meant to send;
//! - turn the guard off: whether a key needs its confirming second press is
//!   the bridge's rule for the command (`GUARDED_COMMANDS`, `deck-guard.ts`),
//!   checked at every press; the spec has no field for it, and any field it
//!   does not know is an error. Changing the rule is a code change to
//!   `deck-guard.ts` under review, with its tests, not a spec edit;
//! - hold a token or any secret: no field takes one (the bridge reads its
//!   token from a file at start; nothing here ever reads it);
//! - name a rundown item or a sound the show does not have: the ids are
//!   checked against the manifest here, when the deck is generated, and an
//!   unknown id fails with every problem listed. A spec that names ids and is
//!   given no manifest fails too (they cannot be checked).
//!
//! The keys' colours follow the command (decision 2, 2026-11-29: stops red,
//! TAKE green, the fallback blue, the rest grey) and are not in the spec
//! either. A label may be set per key; it must fit (`fitLabel`).

import { readFileSync } from "node:fs";
import { z } from "zod";

import {
  itemKey,
  placeholderShowKeys,
  soundKey,
  type DeckButton,
  type ShowCatalog,
} from "./companion.js";
import { GUARDED_COMMANDS } from "./deck-guard.js";
import { PREVIEW_STEP_COMMAND } from "./preview-step.js";
import { RESET_PLAYED_COMMAND } from "./reset-played.js";

/** Stream Deck XL: rows 0-3, columns 1-7 (column 0 holds Companion's page up / number / down). */
export const SPEC_GRID = Object.freeze({ minRow: 0, maxRow: 3, minColumn: 1, maxColumn: 7 });

/** A label: at most three lines of at most twelve characters (checked on the XL's 96 px keys in Companion). */
export const LABEL_MAX_LINES = 3;
export const LABEL_MAX_CHARS = 12;

/** The commands that stop the show's outputs: they must be guarded wherever they appear. */
export const DESTRUCTIVE_COMMANDS: ReadonlySet<string> = new Set(["record.stop", "stream.stop"]);

/**
 * Every action a deck key may take. `key` is the bridge's key name (the press
 * URL's last part); fixed actions have fixed names, the press URLs the
 * approved first deck already uses.
 */
export const DECK_ACTIONS = Object.freeze({
  "preview.next": { key: "preview-next", command: PREVIEW_STEP_COMMAND, payload: { direction: "next" }, text: "PVW\nNEXT", label: "Preview next" },
  "preview.previous": { key: "preview-prev", command: PREVIEW_STEP_COMMAND, payload: { direction: "previous" }, text: "PVW\nPREV", label: "Preview previous" },
  "view.take": { key: "take", command: "view.take", payload: {}, text: "TAKE", label: "TAKE" },
  "record.start": { key: "rec-start", command: "record.start", payload: {}, text: "START\nREC", label: "Record start" },
  "record.stop": { key: "rec-stop", command: "record.stop", payload: {}, text: "STOP\nREC", label: "Record stop" },
  "stream.start": { key: "stream-start", command: "stream.start", payload: {}, text: "START\nSTREAM", label: "Stream start" },
  "stream.stop": { key: "stream-stop", command: "stream.stop", payload: {}, text: "STOP\nSTREAM", label: "Stream stop" },
  "view.fallback": { key: "fallback", command: "view.fallback", payload: {}, text: "FALLBACK", label: "Fallback" },
  "breaking.hide": { key: "breaking-hide", command: "breaking.hide", payload: {}, text: "BREAKING\nHIDE", label: "Breaking hide" },
  "soundboard.stopAll": { key: "sfx-stop-all", command: "soundboard.stopAll", payload: {}, text: "STOP\nSOUNDS", label: "Stop all sounds" },
  /** Bridge-only: resets every played (DONE) item; guarded (`reset-played.ts`). */
  "rundown.resetPlayed": { key: "reset-played", command: RESET_PLAYED_COMMAND, payload: {}, text: "RESET\nPLAYED", label: "Reset played items" },
  /** Needs `item`: a rundown item's id. */
  "preview.set": { key: null, command: "preview.set", payload: null, text: null, label: null },
  /** Needs `sound`: an audio asset's id. */
  "soundboard.play": { key: null, command: "soundboard.play", payload: null, text: null, label: null },
} as const);
export type DeckAction = keyof typeof DECK_ACTIONS;

const Slot = z.tuple([z.number().int(), z.number().int()]);

const KeySpec = z
  .object({
    /** [row, column] on the XL. */
    at: Slot,
    press: z.enum(Object.keys(DECK_ACTIONS) as [DeckAction, ...DeckAction[]]),
    /** preview.set: the rundown item's id (A1/B3 convention), from the manifest. */
    item: z.string().min(1).optional(),
    /** soundboard.play: the audio asset's id, from the manifest. */
    sound: z.string().min(1).optional(),
    /** The key's text; lines split on "\n". Default: the action's own. */
    label: z.string().min(1).optional(),
  })
  .strict();

const FillSpec = z
  .object({
    /** Fill these slots, in order, with the show's rundown items or its sounds. */
    fill: z.enum(["rundown", "sounds"]),
    slots: z.array(Slot).min(1),
    /** Only these ids, in this order (default: all, in manifest order). */
    only: z.array(z.string().min(1)).min(1).optional(),
  })
  .strict();

export const DeckSpecSchema = z
  .object({
    /** The spec format's version. */
    deckSpec: z.literal(1),
    /** The Companion page's name. */
    name: z.string().min(1).max(40),
    /**
     * The one Companion page this spec owns (1-based, as Companion numbers
     * pages). Applying replaces that page whole and touches no other.
     */
    companionPage: z.number().int().min(1).max(99),
    keys: z.array(KeySpec),
    fills: z.array(FillSpec).default([]),
  })
  .strict();
export type DeckSpec = z.infer<typeof DeckSpecSchema>;

/** One key of a resolved deck: where it sits, what the bridge sends, what it shows. */
export interface PlacedKey {
  row: number;
  column: number;
  /** The bridge's key name. */
  key: string;
  command: string;
  payload: Record<string, unknown>;
  /** The deck's label (the bridge's /deck, the audit's description). */
  label: string;
  /** The key's text, as fitted. */
  text: string;
  /** Needs the confirming second press: the bridge's rule for the command, never the spec's. */
  guarded: boolean;
  from: "key" | "fill";
  role?: "rundown" | "sound";
  seq?: number;
}

export interface ResolvedDeck {
  name: string;
  companionPage: number;
  /** No manifest was given: the fills are the old placeholders (A1, sfx-1, sfx-2). */
  placeholders: boolean;
  keys: PlacedKey[];
  /** Fill ids with no slot left: listed, never dropped silently. */
  unplaced: Array<{ fill: "rundown" | "sounds"; id: string }>;
  /** Generated labels shortened to fit. */
  notes: string[];
}

export class DeckSpecError extends Error {
  constructor(readonly problems: string[]) {
    super(`the deck spec is not valid:\n- ${problems.join("\n- ")}`);
    this.name = "DeckSpecError";
  }
}

const pretty = (id: string): string => id.replace(/[_-]+/g, " ").trim().toUpperCase();

/** Problems with a label: too many lines, or a line too long. */
export function labelProblems(text: string): string[] {
  const lines = text.split("\n");
  const out: string[] = [];
  if (lines.length > LABEL_MAX_LINES) out.push(`${lines.length} lines (at most ${LABEL_MAX_LINES})`);
  for (const l of lines) if (l.length > LABEL_MAX_CHARS) out.push(`"${l}" is ${l.length} characters (at most ${LABEL_MAX_CHARS})`);
  return out;
}

/**
 * A generated label made to fit: words wrapped greedily into lines of at most
 * LABEL_MAX_CHARS, at most LABEL_MAX_LINES lines; a word longer than a line
 * is cut, and text past the last line is dropped (the result says so).
 */
export function fitLabel(text: string): { text: string; shortened: boolean } {
  const out: string[] = [];
  let shortened = false;
  for (const para of text.split("\n")) {
    let line = "";
    for (let word of para.split(/\s+/).filter((w) => w !== "")) {
      if (word.length > LABEL_MAX_CHARS) {
        word = word.slice(0, LABEL_MAX_CHARS);
        shortened = true;
      }
      if (line === "") line = word;
      else if (line.length + 1 + word.length <= LABEL_MAX_CHARS) line = `${line} ${word}`;
      else {
        out.push(line);
        line = word;
      }
    }
    out.push(line);
  }
  if (out.length > LABEL_MAX_LINES) {
    out.length = LABEL_MAX_LINES;
    shortened = true;
  }
  return { text: out.join("\n"), shortened };
}

/** The text a show key shows by default: an item's id over what it plays; a sound's id. */
function showKeyText(b: DeckButton): string {
  if (/\(placeholder/i.test(b.label)) return `${b.label.replace(/\s*\(placeholder[^)]*\)/i, "").toUpperCase()}\nPLACEHOLDER`;
  if (b.role === "rundown") {
    const [id, ...rest] = b.label.split(" ");
    return rest.length > 0 ? `${id}\n${pretty(rest.join(" "))}` : (id ?? "");
  }
  return pretty(b.label);
}

/** Parse a spec file's text: JSON, checked against the schema. */
export function parseDeckSpec(text: string): DeckSpec {
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch (err) {
    throw new DeckSpecError([`not JSON: ${(err as Error).message}`]);
  }
  const parsed = DeckSpecSchema.safeParse(raw);
  if (!parsed.success) {
    throw new DeckSpecError(parsed.error.issues.map((i) => `${i.path.join(".") || "(top)"}: ${i.message}`));
  }
  return parsed.data;
}

export function readDeckSpec(path: string): DeckSpec {
  return parseDeckSpec(readFileSync(path, "utf8"));
}

/**
 * The spec against the loaded show: every key's command and ids checked,
 * every slot on the grid and used once, every bridge key name used once.
 * Throws a DeckSpecError listing every problem; returns keys sorted by row,
 * then column.
 */
export function resolveDeckSpec(spec: DeckSpec, show?: ShowCatalog): ResolvedDeck {
  const problems: string[] = [];
  const notes: string[] = [];
  const keys: PlacedKey[] = [];
  const unplaced: ResolvedDeck["unplaced"] = [];
  const slots = new Map<string, string>();
  const names = new Map<string, string>();

  const place = (where: string, [row, column]: [number, number], k: Omit<PlacedKey, "row" | "column">): void => {
    if (row < SPEC_GRID.minRow || row > SPEC_GRID.maxRow || column < SPEC_GRID.minColumn || column > SPEC_GRID.maxColumn) {
      problems.push(`${where}: [${row}, ${column}] is off the deck (rows ${SPEC_GRID.minRow}-${SPEC_GRID.maxRow}, columns ${SPEC_GRID.minColumn}-${SPEC_GRID.maxColumn}; column 0 is Companion's page keys)`);
      return;
    }
    const s = `${row},${column}`;
    const taken = slots.get(s);
    if (taken) {
      problems.push(`${where}: [${row}, ${column}] is already ${taken}`);
      return;
    }
    const other = names.get(k.key);
    if (other) {
      problems.push(`${where}: presses the same thing as ${other} (bridge key ${k.key}); one key per action`);
      return;
    }
    slots.set(s, where);
    names.set(k.key, where);
    keys.push({ row, column, ...k });
  };

  const items = new Map((show?.items ?? []).map((i) => [i.id, i]));
  const sounds = new Set(show?.sounds ?? []);

  spec.keys.forEach((k, n) => {
    const where = `keys[${n}] (${k.press})`;
    const a = DECK_ACTIONS[k.press];
    const wantItem = k.press === "preview.set";
    const wantSound = k.press === "soundboard.play";
    if (!wantItem && k.item !== undefined) problems.push(`${where}: takes no item`);
    if (!wantSound && k.sound !== undefined) problems.push(`${where}: takes no sound`);
    if (k.label !== undefined) for (const p of labelProblems(k.label)) problems.push(`${where}: label ${p}`);
    // The safety keys keep their own words: a relabelled stop ("TAKE" on
    // record.stop) would be a lie the guard does not catch, and the fallback
    // must read as the fallback.
    const fixedText = GUARDED_COMMANDS.has(a.command) || a.command === "view.fallback";
    if (k.label !== undefined && fixedText) problems.push(`${where}: a guarded key or the fallback keeps its own label (${JSON.stringify(a.text)})`);
    let button: DeckButton | null = null;
    if (wantItem) {
      if (k.item === undefined) problems.push(`${where}: needs an item (a rundown item's id)`);
      else if (!show) problems.push(`${where}: names item ${JSON.stringify(k.item)}, which cannot be checked without the show's manifest (--package)`);
      else if (!items.has(k.item)) problems.push(`${where}: item ${JSON.stringify(k.item)} is not a rundown item of the loaded show`);
      else button = itemKey(0, items.get(k.item)!, 0);
    } else if (wantSound) {
      if (k.sound === undefined) problems.push(`${where}: needs a sound (an audio asset's id)`);
      else if (!show) problems.push(`${where}: names sound ${JSON.stringify(k.sound)}, which cannot be checked without the show's manifest (--package)`);
      else if (!sounds.has(k.sound)) {
        problems.push(
          show.assets.includes(k.sound)
            ? `${where}: ${JSON.stringify(k.sound)} is an asset of the loaded show but not an audio one`
            : `${where}: sound ${JSON.stringify(k.sound)} is not an asset of the loaded show`,
        );
      } else button = soundKey(0, k.sound, 0);
    }
    if (button) {
      const fitted = fitLabel(showKeyText(button));
      place(where, k.at, {
        key: button.key,
        command: button.command,
        payload: button.payload,
        label: button.label,
        text: k.label ?? fitted.text,
        guarded: GUARDED_COMMANDS.has(button.command),
        from: "key",
      });
    } else if (a.key !== null) {
      place(where, k.at, {
        key: a.key,
        command: a.command,
        payload: { ...a.payload },
        label: a.label,
        text: k.label ?? a.text,
        guarded: GUARDED_COMMANDS.has(a.command),
        from: "key",
      });
    }
  });

  spec.fills.forEach((f, n) => {
    const where = `fills[${n}] (${f.fill})`;
    let buttons: DeckButton[];
    if (!show) {
      if (f.only) problems.push(`${where}: names ids (only), which cannot be checked without the show's manifest (--package)`);
      buttons = placeholderShowKeys(0).filter((b) => b.role === (f.fill === "rundown" ? "rundown" : "sound"));
    } else {
      const all =
        f.fill === "rundown"
          ? show.items.map((i, s) => itemKey(0, i, s))
          : show.sounds.map((id, s) => soundKey(0, id, s));
      if (f.only) {
        const byId = new Map(all.map((b) => [String(b.payload["itemRef"] ?? b.payload["assetId"]), b]));
        buttons = [];
        for (const id of f.only) {
          const b = byId.get(id);
          if (b) buttons.push(b);
          else problems.push(`${where}: ${JSON.stringify(id)} is not ${f.fill === "rundown" ? "a rundown item" : "a sound (an audio asset)"} of the loaded show`);
        }
      } else buttons = all;
    }
    buttons.forEach((b, s) => {
      const slot = f.slots[s];
      const id = String(b.payload["itemRef"] ?? b.payload["assetId"]);
      if (!slot) {
        unplaced.push({ fill: f.fill, id });
        return;
      }
      const fitted = fitLabel(showKeyText(b));
      if (fitted.shortened) notes.push(`${b.key}: label shortened to ${JSON.stringify(fitted.text)}`);
      place(`${where} ${id}`, slot, {
        key: b.key,
        command: b.command,
        payload: b.payload,
        label: b.label,
        text: fitted.text,
        guarded: GUARDED_COMMANDS.has(b.command),
        from: "fill",
        ...(b.role ? { role: b.role, seq: b.seq ?? s } : {}),
      });
    });
  });

  // Belt and braces: a destructive command is guarded wherever it lands.
  for (const k of keys) {
    if (DESTRUCTIVE_COMMANDS.has(k.command) && !k.guarded) problems.push(`${k.key}: ${k.command} would be unguarded`);
  }
  if (problems.length > 0) throw new DeckSpecError(problems);
  keys.sort((a, b) => a.row - b.row || a.column - b.column);
  return { name: spec.name, companionPage: spec.companionPage, placeholders: !show, keys, unplaced, notes };
}

/** The resolved keys as the bridge's home-page buttons (bank 1 of `page`). */
export function specHomeKeys(resolved: ResolvedDeck): (page: number) => DeckButton[] {
  return (page) =>
    resolved.keys.map((k) => ({
      page,
      bank: 1,
      key: k.key,
      bindingId: null,
      label: k.label,
      command: k.command,
      payload: { ...k.payload },
      ...(k.role ? { role: k.role, seq: k.seq ?? 0 } : {}),
    }));
}
