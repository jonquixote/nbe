//! Companion WS adapter, Stream Deck XL (Prompt 08, WS-only).
//!
//! The adapter translates button presses into §5.4 envelopes and runs them
//! through the existing `dispatch()` with the caller's role (token auth
//! happens at the WS upgrade in `server.ts` — there is no second auth path).
//! It NEVER mutates state directly. Identity travels as
//! `companion/<profile>:<intent>` on the audit path only (see `server.ts`).
//!
//! Deck layout is generated from the manifest's `control.bindings`
//! (trigger page/bank/key -> pages/banks/buttons; action + payload -> §16
//! command). Generation is deterministic: bindings sort by id (code-unit
//! order), pages/banks/buttons sort numerically/lexically, so the JSON is
//! byte-identical across runs. The default deck always ships alongside the
//! manifest buttons on a page the manifest does not use, so defaults never
//! overwrite manifest keys and empty bindings still leave a drivable deck.

import { z } from "zod";

import { dispatch, type CommandRegistry, type DispatchDeps, type DispatchResult } from "./dispatch.js";
import {
  intentToEnvelope,
  resolveIntent,
  TriggerKind,
  type IntentProfile,
  type InputIntent,
  type ResolvedIntent,
} from "./intent.js";
import type { ControlBinding } from "./generated/manifest-schema.js";
import type { Envelope, Role } from "./protocol.js";
import { CpError } from "./protocol.js";

// ---------------------------------------------------------------------------
// Button -> intent
// ---------------------------------------------------------------------------

export const CompanionButtonSchema = z
  .object({
    page: z.number().int().nonnegative(),
    bank: z.number().int().nonnegative(),
    key: z.string().min(1),
  })
  .strict();
export type CompanionButton = z.infer<typeof CompanionButtonSchema>;

/** Distinct adapter identity for the audit path: `companion/<profile>:<intent>` —
 * profile id + binding/intent id (spec §10.7.1 `intentSource` example), never
 * the physical key: two bindings may share a key across pages/banks. */
export function companionIntentSource(profileId: string, intentId: string): string {
  return `companion/${profileId}:${intentId}`;
}

function specificity(e: InputIntent): number {
  return (e.trigger?.page !== undefined ? 1 : 0) + (e.trigger?.bank !== undefined ? 1 : 0) + (e.trigger?.key !== undefined ? 1 : 0);
}

/**
 * Find the profile entry a button actuates: CompanionKey entries whose
 * defined coordinates all match. Omitted page/bank/key are wildcards on that
 * axis; most-specific match wins, profile order breaks ties (deterministic,
 * and pinned by test — overlapping triggers that tie identically are a
 * preflight `duplicateBindingTrigger` error, so ties here are always won on
 * specificity, never silently). Triggerless entries never match: they are
 * API-only intents (preflight allows them, the deck skips them).
 */
export function findCompanionEntry(profile: IntentProfile, button: CompanionButton): InputIntent | null {
  let best: InputIntent | null = null;
  let bestScore = -1;
  for (const e of profile.entries) {
    const t = e.trigger;
    if (!t || t.kind !== TriggerKind.CompanionKey) continue;
    if (t.page !== undefined && t.page !== button.page) continue;
    if (t.bank !== undefined && t.bank !== button.bank) continue;
    if (t.key !== undefined && t.key !== button.key) continue;
    const score = specificity(e);
    if (score > bestScore) {
      best = e;
      bestScore = score;
    }
  }
  return best;
}

export interface FireCompanionOpts {
  profile: IntentProfile;
  button: CompanionButton;
  role?: Role;
  connectionId?: string;
  baseStateVersion?: number;
}

export interface FiredIntent {
  intent: InputIntent;
  intentSource: string;
  envelope: Envelope;
  resolved: ResolvedIntent;
  result: DispatchResult;
}

/**
 * Press a Companion button: resolve the intent, build the §5.4 envelope,
 * run it through `dispatch()`. No direct state mutation — the single bump
 * happens inside dispatch, exactly like a UI command.
 *
 * Audit note: this helper executes the pipeline but records no audit row —
 * audit is the transport's job. Over WS, `server.ts` records the row
 * (including `intentSource`); embedded callers own their audit trail.
 */
export async function fireCompanionButton(
  deps: DispatchDeps,
  registry: CommandRegistry,
  opts: FireCompanionOpts,
): Promise<FiredIntent> {
  const intent = findCompanionEntry(opts.profile, opts.button);
  if (!intent) {
    throw new CpError(
      "E_NOT_FOUND",
      `no intent for companion button ${opts.button.page}:${opts.button.bank}:${opts.button.key}`,
    );
  }
  const resolved = resolveIntent(intent);
  const envelope = intentToEnvelope(resolved, opts.baseStateVersion);
  const result = await dispatch(deps, registry, {
    connectionId: opts.connectionId ?? `companion/${opts.profile.profileId}`,
    role: opts.role ?? "operator",
    envelope,
  });
  return {
    intent,
    intentSource: companionIntentSource(opts.profile.profileId, intent.intentId),
    envelope,
    resolved,
    result,
  };
}

// ---------------------------------------------------------------------------
// Deck generation (deterministic)
// ---------------------------------------------------------------------------

export interface DeckButton {
  page: number;
  bank: number;
  key: string;
  /** Manifest binding id, or null for a built-in default button. */
  bindingId: string | null;
  label: string;
  command: string;
  payload: Record<string, unknown>;
  /** A key built from the loaded show (or its no-manifest placeholder): a rundown item or a sound. */
  role?: "rundown" | "sound";
  /** With `role`: the key's place in the rundown, or in the manifest's asset list. */
  seq?: number;
}

/**
 * What a loaded show offers the deck (the user's direction of 2026-11-30):
 * its rundown items, in rundown order, and its soundboard sounds. Ids come
 * from the manifest, never by hand. The engine makes every `audio` asset
 * soundboard-resident at show load (SPEC §8.4; `audio_driver.rs`
 * `sync_library`), so the sounds are exactly the manifest's audio assets.
 * The manifest has no name field: an item's or asset's id is its name.
 */
export interface ShowCatalog {
  /** `title`: the item's scene's `name`, the manifest's only human name for an item. */
  items: Array<{ id: string; kind: string; assetId?: string; sceneRef?: string; title?: string }>;
  sounds: string[];
  /** Every asset id, of any kind. */
  assets: string[];
}

/** The catalog of a parsed manifest (`manifest.json`). */
export function showCatalog(manifest: {
  assets?: Array<{ id: string; kind: string }>;
  scenes?: Array<{ id: string; name?: string }>;
  rundown?: { items?: Array<{ id: string; kind: string; assetId?: string; sceneRef?: string }> };
}): ShowCatalog {
  const assets = manifest.assets ?? [];
  const sceneNames = new Map((manifest.scenes ?? []).filter((sc) => typeof sc.name === "string" && sc.name.trim() !== "").map((sc) => [sc.id, sc.name!.trim()]));
  return {
    items: (manifest.rundown?.items ?? []).map((i) => {
      const title = i.sceneRef !== undefined ? sceneNames.get(i.sceneRef) : undefined;
      return {
        id: i.id,
        kind: i.kind,
        ...(i.assetId !== undefined ? { assetId: i.assetId } : {}),
        ...(i.sceneRef !== undefined ? { sceneRef: i.sceneRef } : {}),
        ...(title !== undefined ? { title } : {}),
      };
    }),
    sounds: assets.filter((a) => a.kind === "audio").map((a) => a.id),
    assets: assets.map((a) => a.id),
  };
}

/** Payload fields that name a rundown item, and those that name an asset. */
const ITEM_FIELDS = ["itemRef", "itemId"] as const;
const ASSET_FIELDS = ["assetId"] as const;

/**
 * Every id a binding's payload names must be in the show: a missing or
 * unknown id fails here, when the deck is generated, not on air. A
 * `soundboard.play` must name an audio asset.
 */
export function unknownIds(bindings: readonly ControlBinding[], show: ShowCatalog): string[] {
  const items = new Set(show.items.map((i) => i.id));
  const assets = new Set(show.assets);
  const sounds = new Set(show.sounds);
  const bad: string[] = [];
  for (const b of bindings) {
    const p = (b.payload ?? {}) as Record<string, unknown>;
    for (const f of ITEM_FIELDS) {
      if (f in p && !(typeof p[f] === "string" && items.has(p[f] as string))) {
        bad.push(`binding ${b.id} (${b.action}): ${f} ${JSON.stringify(p[f])} is not a rundown item of the loaded show`);
      }
    }
    for (const f of ASSET_FIELDS) {
      if (!(f in p)) continue;
      const v = p[f];
      if (!(typeof v === "string" && assets.has(v))) {
        bad.push(`binding ${b.id} (${b.action}): ${f} ${JSON.stringify(v)} is not an asset of the loaded show`);
      } else if (b.action === "soundboard.play" && !sounds.has(v)) {
        bad.push(`binding ${b.id} (${b.action}): ${f} ${JSON.stringify(v)} is not an audio asset`);
      }
    }
  }
  return bad;
}

export interface DeckBank {
  bank: number;
  buttons: DeckButton[];
}

export interface DeckPage {
  page: number;
  banks: DeckBank[];
}

export interface Deck {
  pages: DeckPage[];
}

function cmpStr(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

function homeButton(
  page: number,
  key: string,
  label: string,
  command: string,
  payload: Record<string, unknown>,
  role?: "rundown" | "sound",
  seq?: number,
): DeckButton {
  return { page, bank: 1, key, bindingId: null, label, command, payload, ...(role ? { role, seq: seq ?? 0 } : {}) };
}

/** A rundown item's key: `item-<id>`, `preview.set` that item, labelled with its id and what it plays. */
export function itemKey(page: number, item: ShowCatalog["items"][number], seq: number): DeckButton {
  return homeButton(page, `item-${item.id}`, `${item.id} ${item.title ?? item.assetId ?? item.sceneRef ?? item.kind}`, "preview.set", { itemRef: item.id }, "rundown", seq);
}

/** A sound's key: `sfx-<id>`, `soundboard.play` that audio asset, labelled with its id. */
export function soundKey(page: number, id: string, seq: number): DeckButton {
  return homeButton(page, `sfx-${id}`, id, "soundboard.play", { assetId: id }, "sound", seq);
}

/** One key per rundown item (rundown order) and per sound (asset order). */
export function showKeys(page: number, show: ShowCatalog): DeckButton[] {
  return [...show.items.map((i, n) => itemKey(page, i, n)), ...show.sounds.map((id, n) => soundKey(page, id, n))];
}

/** Without a manifest: the old placeholders, labelled as such (A1, sfx-1, sfx-2). */
export function placeholderShowKeys(page: number): DeckButton[] {
  return [
    homeButton(page, "next", "Next item (placeholder A1)", "preview.set", { itemRef: "A1" }, "rundown", 0),
    homeButton(page, "sfx-1", "SFX 1 (placeholder)", "soundboard.play", { assetId: "sfx-1" }, "sound", 0),
    homeButton(page, "sfx-2", "SFX 2 (placeholder)", "soundboard.play", { assetId: "sfx-2" }, "sound", 1),
  ];
}

/**
 * The page the built-in (or a spec's) keys live on: page 0, unless the
 * manifest's triggered bindings already use it, then the page after the last.
 */
export function homePage(bindings: readonly ControlBinding[]): number {
  const pages = new Set(bindings.filter((b) => b.trigger).map((b) => b.trigger!.page ?? 1));
  return pages.has(0) ? Math.max(...pages) + 1 : 0;
}

/** Built-in defaults: always present, always schema-valid payloads.
 *
 * With a loaded show (`show`), the id-requiring keys come from it: one
 * `item-<id>` key per rundown item (`preview.set` that item, labelled with
 * the item's id and what it plays) and one `sfx-<id>` key per sound
 * (`soundboard.play`, labelled with the asset's id). Without one, the old
 * placeholders (`A1`, `sfx-1`, `sfx-2`), labelled as such. `view.take`,
 * `breaking.*`, `record.*`, `stream.*` and `view.fallback` need no ids. */
function defaultButtons(page: number, show?: ShowCatalog): DeckButton[] {
  const b = (
    key: string,
    label: string,
    command: string,
    payload: Record<string, unknown>,
    role?: "rundown" | "sound",
    seq?: number,
  ): DeckButton => ({ page, bank: 1, key, bindingId: null, label, command, payload, ...(role ? { role, seq: seq ?? 0 } : {}) });
  const idKeys: DeckButton[] = show
    ? showKeys(page, show)
    : [
        b("cut", "CUT (placeholder A1)", "view.cut", { itemRef: "A1" }),
        b("arm-next", "Arm next (placeholder A1)", "item.arm", { itemId: "A1" }),
        ...placeholderShowKeys(page),
      ];
  return [
    b("take", "TAKE", "view.take", {}),
    ...idKeys,
    b("breaking-show", "Breaking show", "breaking.show", { headline: "Breaking" }),
    b("breaking-hide", "Breaking hide", "breaking.hide", {}),
    b("rec-start", "Record start", "record.start", {}),
    b("rec-stop", "Record stop", "record.stop", {}),
    b("stream-start", "Stream start", "stream.start", {}),
    b("stream-stop", "Stream stop", "stream.stop", {}),
    b("fallback", "Fallback", "view.fallback", {}),
  ];
}

/**
 * Manifest bindings -> deck. Sorted-by-id stable: the same bindings always
 * produce byte-identical JSON. Bindings without a trigger are skipped — they
 * are API-only intents (preflight allows them) that no button can fire;
 * emitting a dead button would lie to the operator. Bindings with a trigger
 * auto-place missing axes on page 1 / bank 1 / first free numeric key.
 * Defaults live on page 0 unless the manifest already uses it, then on
 * maxPage + 1 — never overwriting keys, though on a large manifest that page
 * may sit far from page 0 (documented tradeoff, not a bug: manifest wins).
 */
export function generateDeck(
  bindings: ControlBinding[],
  show?: ShowCatalog,
  /** The home page's keys in place of the built-in defaults (a deck spec's, `deck-spec.ts`). */
  homeKeys?: (page: number) => DeckButton[],
): Deck {
  if (show) {
    const bad = unknownIds(bindings, show);
    if (bad.length > 0) throw new Error(`the deck names ids the loaded show does not have:\n- ${bad.join("\n- ")}`);
  }
  const sorted = [...bindings].sort((a, b) => cmpStr(a.id, b.id));
  const used = new Set<string>();
  const buttons: DeckButton[] = [];
  const pagesUsed = new Set<number>();
  let autoKey = 0;

  const claim = (page: number, bank: number, key: string): string => {
    let k = key;
    let n = 2;
    while (used.has(`${page}:${bank}:${k}`)) {
      k = `${key}-${n}`;
      n += 1;
    }
    used.add(`${page}:${bank}:${k}`);
    pagesUsed.add(page);
    return k;
  };

  for (const binding of sorted) {
    const t = binding.trigger;
    if (!t) continue; // API-only intent: no button can fire it, emit none.
    const page = t.page ?? 1;
    const bank = t.bank ?? 1;
    let key = t.key;
    if (key === undefined) {
      do {
        autoKey += 1;
        key = String(autoKey);
      } while (used.has(`${page}:${bank}:${key}`));
    }
    const finalKey = claim(page, bank, key);
    buttons.push({
      page,
      bank,
      key: finalKey,
      bindingId: binding.id,
      label: binding.description ?? binding.id,
      command: binding.action,
      payload: (binding.payload ?? {}) as Record<string, unknown>,
    });
  }

  const defaultPage = pagesUsed.has(0) ? Math.max(...pagesUsed) + 1 : 0;
  for (const d of homeKeys ? homeKeys(defaultPage) : defaultButtons(defaultPage, show)) {
    d.key = claim(d.page, d.bank, d.key);
    buttons.push(d);
  }

  const byPage = new Map<number, Map<number, DeckButton[]>>();
  for (const btn of buttons) {
    let banks = byPage.get(btn.page);
    if (!banks) {
      banks = new Map();
      byPage.set(btn.page, banks);
    }
    let list = banks.get(btn.bank);
    if (!list) {
      list = [];
      banks.set(btn.bank, list);
    }
    list.push(btn);
  }
  const pages: DeckPage[] = [...byPage.entries()]
    .sort(([a], [b]) => a - b)
    .map(([page, banks]) => ({
      page,
      banks: [...banks.entries()]
        .sort(([a], [b]) => a - b)
        .map(([bank, list]) => ({
          bank,
          buttons: list.sort((a, b) => cmpStr(a.key, b.key)),
        })),
    }));
  return { pages };
}

/** The default deck alone (empty bindings still drivable). */
export function defaultDeck(): Deck {
  return generateDeck([]);
}

/** Stable serialization: construction order is fully sorted, so this is byte-stable. */
export function deckToJson(deck: Deck): string {
  return JSON.stringify(deck);
}
