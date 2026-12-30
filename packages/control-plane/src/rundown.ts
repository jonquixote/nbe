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
//! A file can be put into the show (row 36): a clip or a picture, which is then
//! a scene of its own that items play as they play any other, and leaves the
//! show with the last item that plays it.
//!
//! A scene can be made on the board, or one of the show's changed (row 37,
//! `scenes.ts`), and what is changed by hand of an element is kept with them:
//! the show opens the way it was left.
//!
//! A graphic can be given to an item (row 34): the operator's words in one of
//! the package's templates, up exactly while that item is, as if its scene had
//! been written with it.

import { isDeepStrictEqual } from "node:util";
import { z } from "zod";
import { pictureKind } from "./media.js";
import { CpError, ElementPatchSchema, MEDIA_FILE, SLIDES_MAX, SOUND_FILE } from "./protocol.js";
import { fitted, needs, SCENES_MAX, ShowSceneSchema, type ShowScene, type WrittenScenes } from "./scenes.js";
import { RoutineSchema, ROUTINES_MAX } from "./routines.js";
import type { PackageItem } from "./state.js";
import { SWITCHES, SwitchSchema, type Switch, type SwitchKind } from "./transitions.js";

const itemId = z.string().min(1).max(128);

/** An item the operator added: its id, the item it is a copy of (null: a scene no item plays), and its scene. */
const AddedItemSchema = z.object({ id: itemId, of: itemId.nullable(), sceneRef: itemId.nullable() }).strict();
export type AddedItem = z.infer<typeof AddedItemSchema>;

/** A graphic given to an item: up while the item is on air, or for its first `seconds` (null: all of it). */
const SceneGraphicSchema = z
  .object({ itemId, templateId: itemId, fields: z.record(z.unknown()), seconds: z.number().min(1).max(600).nullable() })
  .strict();
export type SceneGraphic = z.infer<typeof SceneGraphicSchema>;

/** A file in the show: its id, which is its scene's, its element's and its asset's too; its name in the media folder; and what the operator calls it. */
const ShowMediaSchema = z.object({ id: itemId, file: z.string().regex(MEDIA_FILE), name: z.string().min(1).max(200), kind: z.enum(["video", "image", "chart"]) }).strict();
export type ShowMedia = z.infer<typeof ShowMediaSchema>;

/** A file in the place of one the package is without (row 44), by the asset's own id. */
const FoundFileSchema = z.object({ id: itemId, file: z.string().refine((f) => MEDIA_FILE.test(f) || SOUND_FILE.test(f)), name: z.string().min(1).max(200), kind: z.enum(["video", "image", "chart", "audio"]) }).strict();
export type FoundFile = z.infer<typeof FoundFileSchema>;

/** As journaled. The lists are bounded as a manifest's are not: a plan is made by hand. */
export const RundownPlanSchema = z
  .object({
    order: z.array(itemId).max(10_000),
    skipped: z.array(itemId).max(10_000),
    added: z.array(AddedItemSchema).max(1_000),
    graphics: z.array(SceneGraphicSchema).max(1_000).default([]),
    media: z.array(ShowMediaSchema).max(1_000).default([]),
    found: z.array(FoundFileSchema).max(1_000).default([]),
    scenes: z.array(ShowSceneSchema).max(1_000).default([]),
    patches: z.record(ElementPatchSchema).default({}),
    switches: z.record(z.enum(SWITCHES), SwitchSchema).default({}),
    routines: z.array(RoutineSchema).max(ROUTINES_MAX).default([]),
  })
  .strict();
/** The operator's running order: every item by id in the order it plays, which of them are skipped, which were added, the graphics given to them, the files put into the show, the ones found for files the package is without, the scenes made or changed, and what was changed by hand of an element (its key as `elementPatches` has it). With it, the routines made for the show. */
export type RundownPlan = z.infer<typeof RundownPlanSchema>;

/** The most items one show may have added to it by hand. */
export const ADDED_MAX = 200;
/** The most videos one show may have been given: each one's first second stays on the graphics card. */
export const VIDEOS_MAX = 40;
/** And pictures, each of which stays there whole: enough for a slideshow of as many as it may have, and the show's others (row 62). */
export const PICTURES_MAX = SLIDES_MAX + 50;
/** And charts, which are small, and drawn as they are needed (row 70). */
export const CHARTS_MAX = 40;
/** The most graphics one show's items may have been given: the render node keeps each one's picture ready. */
export const GRAPHICS_MAX = 200;

type Items = ReadonlyMap<string, PackageItem>;
type Ids = { has(id: string): boolean };
/** What a package names things by, which a file put into the show may not take. */
interface Declared {
  scenes: WrittenScenes;
  elements: Ids;
  assets: Ids;
}
const declares = (pkg: Declared, id: string) => pkg.scenes.has(id) || pkg.elements.has(id) || pkg.assets.has(id);

/** The show as the package has it, with what of a plan is no change to it: the files found for the ones it is without, and the routines, which are the operator's tools. */
export function asWritten(items: Items, { found, routines }: Partial<Pick<RundownPlan, "found" | "routines">> = {}): RundownPlan {
  return { order: [...items.keys()], skipped: [], added: [], graphics: [], media: [], found: [...(found ?? [])], scenes: [], patches: {}, switches: {}, routines: [...(routines ?? [])] };
}

export function samePlan(a: RundownPlan, b: RundownPlan): boolean {
  return isDeepStrictEqual(a, b);
}

/** The same show but for what was changed of its elements by hand, whose undo is its own. */
export function sameOrder(a: RundownPlan, b: RundownPlan): boolean {
  return samePlan({ ...a, patches: {} }, { ...b, patches: {} });
}

/**
 * A kept plan, fitted to the package as it is now: what the package no longer
 * has goes, and what it has gained since stands after the item it follows in
 * the package. A file that is back where the package has it is that one again.
 */
export function fitPlan(plan: RundownPlan, items: Items, pkg: Declared & { templates: Ids; missing?: Ids }): RundownPlan {
  const files = plan.media.filter((m) => !declares(pkg, m.id));
  const all = withFiles(pkg.scenes, files);
  const scenes = fitted(plan.scenes, all, (id) => pkg.assets.has(id) || files.some((m) => m.id === id));
  const added = plan.added.flatMap((a): AddedItem[] => {
    if (items.has(a.id)) return []; // the package has taken the id since
    const of = a.of === null ? undefined : items.get(a.of);
    if (of) return [{ id: a.id, of: of.id, sceneRef: of.sceneRef ?? null }];
    const has = (id: string) => all.has(id) || scenes.some((s) => s.id === id);
    return a.sceneRef !== null && has(a.sceneRef) ? [{ id: a.id, of: null, sceneRef: a.sceneRef }] : [];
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
    ...played({ ...plan, media: files, scenes, added }, all),
    found: plan.found.filter((f) => pkg.missing?.has(f.id)),
    patches: plan.patches,
    switches: plan.switches,
    routines: plan.routines,
  };
}

/** What an element that shows a file of this kind is. */
const showing = (kind: ShowMedia["kind"]) => (kind === "chart" ? { kind: "chart" } : { kind: "clip", still: kind === "image" });

/** The package's scenes, and each file's own: the picture by itself. */
export function withFiles(scenes: WrittenScenes, media: readonly ShowMedia[]): WrittenScenes {
  if (media.length === 0) return scenes;
  return new Map([...scenes, ...media.map((m) => [m.id, { name: m.name, elements: [{ id: m.id, ...showing(m.kind), z: 0, assetId: m.id }] }] as const)]);
}

/**
 * What is still in the show of the files and the scenes the operator put into
 * it: a scene of theirs, and a file's own, while an item plays it or it is in
 * a scene that stays; and so a file, or while a wipe goes by it (row 61).
 */
function played({ media: files, scenes: changed, added, switches }: Pick<RundownPlan, "media" | "scenes" | "added" | "switches">, scenes: WrittenScenes): { media: ShowMedia[]; scenes: ShowScene[] } {
  const ours = (s: ShowScene) => s.made || files.some((m) => m.id === s.id);
  const stays = new Set([...added.flatMap((a) => a.sceneRef ?? []), ...changed.filter((s) => !ours(s)).map((s) => s.id)]);
  for (const id of stays) for (const of of changed.filter((s) => s.id === id)) needs(of, scenes).forEach((n) => stays.add(n));
  for (const s of Object.values(switches)) if (s.matteAssetId !== undefined) stays.add(s.matteAssetId);
  return { media: files.filter((m) => stays.has(m.id)), scenes: changed.filter((s) => stays.has(s.id)) };
}

/** The items a plan plays, in its order, added ones made from what they are of. A clip put into the show is as long as `lengths` has it, by its id. */
export function itemsOf(plan: RundownPlan, items: Items, lengths: ReadonlyMap<string, number> = new Map()): Map<string, PackageItem> {
  const added = new Map(plan.added.map((a) => [a.id, a]));
  const out = new Map<string, PackageItem>();
  for (const id of plan.order) {
    const a = added.get(id);
    const of = a ? (a.of === null ? undefined : items.get(a.of)) : items.get(id);
    if (of) out.set(id, a ? { ...of, id } : of);
    else if (a && a.sceneRef !== null) {
      const durationFrames = lengths.get(a.sceneRef);
      out.set(id, { id, kind: "sceneRef", sceneRef: a.sceneRef, ...(durationFrames === undefined ? {} : { durationFrames }) });
    }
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

/**
 * With `file` in the show under `name`, and its scene's id. A file that is in
 * it already keeps the scene it has.
 */
export function withMedia(plan: RundownPlan, pkg: Declared, file: string, name: string): { plan: RundownPlan; sceneId: string } {
  const has = plan.media.find((m) => m.file === file);
  if (has) return { plan, sceneId: has.id };
  const kind = pictureKind(file);
  const [most, what] = kind === "image" ? [PICTURES_MAX, "pictures"] : kind === "chart" ? [CHARTS_MAX, "charts"] : [VIDEOS_MAX, "videos"];
  if (plan.media.filter((m) => m.kind === kind).length >= most) {
    throw new CpError("E_FORBIDDEN_STATE", `the show already has ${most} ${what} put into it: remove some first`);
  }
  const words = name.normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
  const stem = `media-${words.slice(0, 80).replace(/-+$/, "") || kind}`;
  let id = stem;
  for (let n = 2; declares(pkg, id) || plan.media.some((m) => m.id === id); n++) id = `${stem}-${n}`;
  return { sceneId: id, plan: { ...plan, media: [...plan.media, { id, file, name, kind }] } };
}

/** With these in the place of files the package is without, each instead of the one found for it before. */
export function withFound(plan: RundownPlan, files: readonly FoundFile[]): RundownPlan {
  const kept = plan.found.filter((f) => !files.some((n) => n.id === f.id));
  return { ...plan, found: [...kept, ...files] };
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
export function removing(plan: RundownPlan, id: string, scenes: WrittenScenes): RundownPlan {
  mustHave(plan, id);
  if (!plan.added.some((a) => a.id === id)) {
    throw new CpError("E_FORBIDDEN_STATE", `${id} is part of the show as written: skip it instead`);
  }
  const added = plan.added.filter((a) => a.id !== id);
  return {
    order: plan.order.filter((o) => o !== id),
    skipped: plan.skipped.filter((o) => o !== id),
    added,
    graphics: plan.graphics.filter((g) => g.itemId !== id),
    ...played({ ...plan, added }, scenes),
    found: plan.found,
    patches: plan.patches,
    switches: plan.switches,
    routines: plan.routines,
  };
}

function roomForScene(plan: RundownPlan): void {
  if (plan.scenes.length >= SCENES_MAX) {
    throw new CpError("E_FORBIDDEN_STATE", `the show already has ${SCENES_MAX} scenes made or changed: take some out first`);
  }
}

/** With a scene of the operator's making, which the item that plays it is added with. */
export function withNewScene(plan: RundownPlan, scene: ShowScene): RundownPlan {
  roomForScene(plan);
  return { ...plan, scenes: [...plan.scenes, scene] };
}

/** With `scene` as it is given, in place of what it was; or as the package has it, when that is what it now is (`same`). */
export function withScene(plan: RundownPlan, scene: ShowScene, same: boolean, scenes: WrittenScenes): RundownPlan {
  const at = plan.scenes.findIndex((s) => s.id === scene.id);
  if (at < 0 && !same) roomForScene(plan);
  const rest = plan.scenes.filter((s) => s.id !== scene.id);
  if (!same) rest.splice(at < 0 ? rest.length : at, 0, scene);
  return { ...plan, ...played({ ...plan, scenes: rest }, scenes) };
}

/** With the key of a kind going this way; as the show was written, with none. */
export function withSwitch(plan: RundownPlan, kind: SwitchKind, way: Switch | null, scenes: WrittenScenes): RundownPlan {
  const { [kind]: _was, ...rest } = plan.switches;
  const next = { ...plan, switches: way === null ? rest : { ...rest, [kind]: way } };
  return { ...next, ...played(next, scenes) };
}
