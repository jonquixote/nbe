//! The running order as the operator has it (SPEC v0.4.46 row 30).
//!
//! The package says how the show was written: its items, in order. A live show
//! does not stay as written: a scene moves up, one is skipped tonight, one is
//! played twice. Those changes are a plan laid over the package, never written
//! into it: the order, the items skipped, and the items added. Everything here
//! is a pure function of a plan and the package's items; `state.ts` holds the
//! plan in force and its history, and `commands/rundown.ts` is the way in.
//!
//! An added item is another airing of something the show already has: a copy of
//! one of its items, or a scene no item plays. It names what it is of, and takes
//! its length, sound and way on air from there, so it follows the package when
//! that is edited between runs.
//!
//! A graphic can be given to an item (row 34): the operator's words in one of
//! the package's templates, up exactly while that item is, as if its scene had
//! been written with it.

import { z } from "zod";
import { CpError } from "./protocol.js";
import type { PackageItem } from "./state.js";

const itemId = z.string().min(1).max(128);

/** An item the operator added: its id, the item it is a copy of (null: a scene no item plays), and its scene. */
const AddedItemSchema = z.object({ id: itemId, of: itemId.nullable(), sceneRef: itemId.nullable() }).strict();
export type AddedItem = z.infer<typeof AddedItemSchema>;

/** A graphic given to an item: up while the item is on air, or for its first `seconds` (null: all of it). */
const SceneGraphicSchema = z
  .object({ itemId, templateId: itemId, fields: z.record(z.unknown()), seconds: z.number().min(1).max(600).nullable() })
  .strict();
export type SceneGraphic = z.infer<typeof SceneGraphicSchema>;

/** As journaled. The lists are bounded as a manifest's are not: a plan is made by hand. */
export const RundownPlanSchema = z
  .object({
    order: z.array(itemId).max(10_000),
    skipped: z.array(itemId).max(10_000),
    added: z.array(AddedItemSchema).max(1_000),
    graphics: z.array(SceneGraphicSchema).max(1_000).default([]),
  })
  .strict();
/** The operator's running order: every item by id in the order it plays, which of them are skipped, which were added, and the graphics given to them. */
export type RundownPlan = z.infer<typeof RundownPlanSchema>;

/** The most items one show may have added to it by hand. */
export const ADDED_MAX = 200;
/** The most graphics one show's items may have been given: the render node keeps each one's picture ready. */
export const GRAPHICS_MAX = 200;

type Items = ReadonlyMap<string, PackageItem>;

/** The show as the package has it. */
export function asWritten(items: Items): RundownPlan {
  return { order: [...items.keys()], skipped: [], added: [], graphics: [] };
}

export function samePlan(a: RundownPlan, b: RundownPlan): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/**
 * A kept plan, fitted to the package as it is now: what the package no longer
 * has goes, and what it has gained since stands after the item it follows in
 * the package.
 */
export function fitPlan(plan: RundownPlan, items: Items, pkg: { scenes: { has(id: string): boolean }; templates: { has(id: string): boolean } }): RundownPlan {
  const added = plan.added.flatMap((a): AddedItem[] => {
    if (items.has(a.id)) return []; // the package has taken the id since
    const of = a.of === null ? undefined : items.get(a.of);
    if (of) return [{ id: a.id, of: of.id, sceneRef: of.sceneRef ?? null }];
    return a.sceneRef !== null && pkg.scenes.has(a.sceneRef) ? [{ id: a.id, of: null, sceneRef: a.sceneRef }] : [];
  });
  const has = new Set([...items.keys(), ...added.map((a) => a.id)]);
  const order = [...new Set(plan.order)].filter((id) => has.has(id));
  let previous: string | null = null;
  for (const id of items.keys()) {
    if (!order.includes(id)) order.splice(previous === null ? 0 : order.indexOf(previous) + 1, 0, id);
    previous = id;
  }
  // An added item the order does not name (a plan edited by hand) plays last.
  for (const a of added) if (!order.includes(a.id)) order.push(a.id);
  return {
    order,
    skipped: order.filter((id) => plan.skipped.includes(id)),
    added,
    graphics: plan.graphics.filter((g) => has.has(g.itemId) && pkg.templates.has(g.templateId)),
  };
}

/** The items a plan plays, in its order, added ones made from what they are of. */
export function itemsOf(plan: RundownPlan, items: Items): Map<string, PackageItem> {
  const added = new Map(plan.added.map((a) => [a.id, a]));
  const out = new Map<string, PackageItem>();
  for (const id of plan.order) {
    const a = added.get(id);
    const of = a ? (a.of === null ? undefined : items.get(a.of)) : items.get(id);
    if (of) out.set(id, a ? { ...of, id } : of);
    else if (a && a.sceneRef !== null) out.set(id, { id, kind: "sceneRef", sceneRef: a.sceneRef });
  }
  return out;
}

function mustHave(plan: RundownPlan, id: string): void {
  if (!plan.order.includes(id)) throw new CpError("E_NOT_FOUND", `the show has no item ${id}`);
}

/** `order` with `id` put before `before` (null: at the end). */
function put(order: readonly string[], id: string, before: string | null): string[] {
  const rest = order.filter((o) => o !== id);
  rest.splice(before === null ? rest.length : rest.indexOf(before), 0, id);
  return rest;
}

export function moved(plan: RundownPlan, id: string, before: string | null): RundownPlan {
  mustHave(plan, id);
  if (before !== null) mustHave(plan, before);
  return before === id ? plan : { ...plan, order: put(plan.order, id, before) };
}

export function skipping(plan: RundownPlan, id: string, skip: boolean): RundownPlan {
  mustHave(plan, id);
  return { ...plan, skipped: plan.order.filter((o) => (o === id ? skip : plan.skipped.includes(o))) };
}

/**
 * Another airing, before `before` (null: at the end): of the item `what.itemId`,
 * or of a scene, by the show's first item that plays it when one does, so it
 * comes with that item's length and sound. A copy has the graphics of the item
 * it was made from, and `graphic` with them. `taken` says which ids are spoken for.
 */
export function adding(
  plan: RundownPlan,
  items: Items,
  scenes: { has(id: string): boolean },
  what: { itemId: string } | { sceneId: string },
  before: string | null,
  taken: (id: string) => boolean,
  graphic?: Omit<SceneGraphic, "itemId">,
): { plan: RundownPlan; id: string } {
  if (before !== null) mustHave(plan, before);
  if (plan.added.length >= ADDED_MAX) {
    throw new CpError("E_FORBIDDEN_STATE", `the show already has ${ADDED_MAX} added scenes: remove some first`);
  }
  let of: PackageItem | undefined;
  let sceneRef: string | null;
  let base: string;
  if ("itemId" in what) {
    mustHave(plan, what.itemId);
    // A copy of a copy is a copy of what that one is of.
    const again = plan.added.find((a) => a.id === what.itemId);
    of = items.get(again ? (again.of ?? "") : what.itemId);
    sceneRef = of?.sceneRef ?? again?.sceneRef ?? null;
    base = of?.id ?? sceneRef ?? what.itemId;
  } else {
    if (!scenes.has(what.sceneId)) throw new CpError("E_NOT_FOUND", `the show has no scene ${what.sceneId}`);
    of = [...items.values()].find((i) => i.sceneRef === what.sceneId);
    sceneRef = what.sceneId;
    base = of?.id ?? what.sceneId;
  }
  // The manifest's ids end at 128 characters; so do these.
  const stem = base.slice(0, 120);
  let n = 2;
  while (plan.order.includes(`${stem}-${n}`) || items.has(`${stem}-${n}`) || taken(`${stem}-${n}`)) n++;
  const id = `${stem}-${n}`;
  // The copies count as graphics given one by one do.
  const copied = "itemId" in what ? plan.graphics.filter((g) => g.itemId === what.itemId).map((g) => ({ ...g, itemId: id })) : [];
  if (copied.length > 0) roomFor(plan, copied.length);
  const next: RundownPlan = {
    ...plan,
    order: put(plan.order, id, before),
    added: [...plan.added, { id, of: of?.id ?? null, sceneRef }],
    graphics: [...plan.graphics, ...copied],
  };
  return { id, plan: graphic ? withGraphic(next, { ...graphic, itemId: id }) : next };
}

function roomFor(plan: RundownPlan, more: number): void {
  if (plan.graphics.length + more > GRAPHICS_MAX) {
    throw new CpError("E_FORBIDDEN_STATE", `the show's scenes may have ${GRAPHICS_MAX} graphics between them: take some off first`);
  }
}

/** With `graphic` on its item, in place of the one that item had from the same template. */
export function withGraphic(plan: RundownPlan, graphic: SceneGraphic): RundownPlan {
  mustHave(plan, graphic.itemId);
  const at = plan.graphics.findIndex((g) => g.itemId === graphic.itemId && g.templateId === graphic.templateId);
  if (at < 0) roomFor(plan, 1);
  return { ...plan, graphics: at < 0 ? [...plan.graphics, graphic] : plan.graphics.map((g, i) => (i === at ? graphic : g)) };
}

/** Without the graphic the item has from a template. */
export function withoutGraphic(plan: RundownPlan, id: string, templateId: string): RundownPlan {
  mustHave(plan, id);
  const graphics = plan.graphics.filter((g) => g.itemId !== id || g.templateId !== templateId);
  if (graphics.length === plan.graphics.length) throw new CpError("E_NOT_FOUND", `${id} has no graphic from ${templateId}`);
  return { ...plan, graphics };
}

/** Without an added item. What the show was written with is skipped, never removed. */
export function removing(plan: RundownPlan, id: string): RundownPlan {
  mustHave(plan, id);
  if (!plan.added.some((a) => a.id === id)) {
    throw new CpError("E_FORBIDDEN_STATE", `${id} is part of the show as written: skip it instead`);
  }
  return {
    order: plan.order.filter((o) => o !== id),
    skipped: plan.skipped.filter((o) => o !== id),
    added: plan.added.filter((a) => a.id !== id),
    graphics: plan.graphics.filter((g) => g.itemId !== id),
  };
}
