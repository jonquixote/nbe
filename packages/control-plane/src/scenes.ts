//! Scenes made and changed on the board (SPEC v0.4.46 row 37).
//!
//! The package says how the show's scenes were written. The operator makes one
//! from what the show has (a camera, a guest, a web page, a file put into it),
//! or changes one of the show's own: something more in it, something out,
//! something in front of something else, another name. A scene that is not as
//! written is kept in the plan (`rundown.ts`) as the list of what is in it,
//! the lowest first. What it has from a scene of the package it has by
//! reference, so it follows the package when that is edited between runs.
//!
//! A scene can be in another one, and things of a scene can be one group (row
//! 60). How far scenes go into one another is the render node's own rule
//! (`nbe-core`'s `scene_graph`), asked here before it is. Pictures of the show
//! can be a slideshow (row 62): one element, whose list of them is its own.
//!
//! Everything here is a pure function; `commands/scene.ts` is the way in.

import { isDeepStrictEqual } from "node:util";
import { z } from "zod";
import { AtEndSchema, BOX_MOST, CpError, ElementBoxSchema, ElementSourceSchema, PLAIN_SLIDES, SCREEN, SlidesSchema, chartSchema, frameSchema, soundSchema, type AskedElement, type ChartPart, type FramePart, type Slides } from "./protocol.js";
import type { ElementBox, PackageElement } from "./state.js";

/** As the manifest's `Id`: an element's change in one scene is keyed `<scene>/<element>`. */
const id = z.string().regex(/^[A-Za-z0-9][A-Za-z0-9_.-]*$/).max(128);


/** As a show keeps what an element made on the board shows: of a file, which kind of the package's own it is (v0.4.46 row 64), or that it is a chart (row 70); another one put into the show says nothing more. */
const SourceSchema = ElementSourceSchema.extend({ own: z.enum(["clip", "loop", "still", "chart"]).optional() });
export type Source = z.infer<typeof SourceSchema>;
/** The file of the show by an id, as an element made on the board shows it; null for what is none. */
export type Media = (id: string) => Source | null;

/** What is in a group, when that is not what the package has in it. */
const children = z.array(id).min(1).max(1_000);

/** The frame of an element made here (row 69), as it was said. */
const frame = frameSchema.partial();

/** How a chart made here is shown (row 70), as it was said. */
const chart = chartSchema.partial();

/** An element as scene `of` has it, one made here, a slideshow, a group or words in a frame made here; `box`, where it is, when that is not where it was, or not the whole View (of a file: its picture, whole, or, as `fill` has it, covering the View); `audio`, how a video made part of a story is heard in it (row 68); `atEnd`, what it does after its last picture (row 86). */
const SceneElementSchema = z.union([
  z.object({ id, of: id, box: ElementBoxSchema.optional(), children: children.optional(), slides: SlidesSchema.optional() }).strict(),
  z.object({ id, source: SourceSchema, box: ElementBoxSchema.optional(), audio: soundSchema.optional(), frame: frame.optional(), chart: chart.optional(), atEnd: AtEndSchema.optional(), fill: z.literal(true).optional() }).strict(),
  z.object({ id, slides: SlidesSchema, box: ElementBoxSchema.optional(), frame: frame.optional() }).strict(),
  z.object({ id, children }).strict(),
  z.object({ id, frame, box: ElementBoxSchema.optional() }).strict(),
]);
export type SceneElement = z.infer<typeof SceneElementSchema>;

/** The most scenes a show may have made or changed. */
export const SCENES_MAX = 200;

/**
 * A scene that is not as written: its name (null: as written), and what is in
 * it, the lowest first. `made`: the operator's own, and in the show while an
 * item plays it; else one of the package's, changed.
 */
export const ShowSceneSchema = z
  .object({ id, name: z.string().min(1).max(200).nullable(), made: z.boolean(), elements: z.array(SceneElementSchema).max(1_000) })
  .strict();
export type ShowScene = z.infer<typeof ShowSceneSchema>;

/** The scenes as they were before the operator made or changed any: the package's, and each file's own. */
export type WrittenScenes = ReadonlyMap<string, { name?: string | undefined; elements: readonly PackageElement[] }>;

function written(scenes: WrittenScenes, sceneId: string, elementId: string): PackageElement | undefined {
  return scenes.get(sceneId)?.elements.find((e) => e.id === elementId);
}

/** A scene as it is now, whether or not anything of it was changed. */
export function sceneNow(changed: readonly ShowScene[], scenes: WrittenScenes, sceneId: string): ShowScene | undefined {
  const has = changed.find((s) => s.id === sceneId);
  if (has) return has;
  const was = scenes.get(sceneId);
  // The lowest first, as they are drawn: by z, and at one z as declared.
  const elements = was?.elements.map((e, i) => ({ e, i })).sort((a, b) => (a.e.z ?? 0) - (b.e.z ?? 0) || a.i - b.i);
  return elements && { id: sceneId, name: null, made: false, elements: elements.map(({ e }) => ({ id: e.id, of: sceneId })) };
}

/** Nothing of it differs from the scene the package has. */
export function asWas(scene: ShowScene, scenes: WrittenScenes): boolean {
  if (scene.made || (scene.name !== null && scene.name !== scenes.get(scene.id)?.name)) return false;
  return JSON.stringify(sceneNow([], scenes, scene.id)?.elements) === JSON.stringify(scene.elements);
}

/** The files an element shows: a slideshow has several. */
export const filesOf = (e: PackageElement): string[] => [...(e.assetId === undefined ? [] : [e.assetId]), ...(e.slides?.assetIds ?? [])];

/** What a scene of the show has in it, by the scene's id. */
export type Look = (sceneId: string) => readonly PackageElement[] | undefined;

/** The scenes that are in `sceneId`, itself first, each once (the render node's `scenes_in`). */
export function scenesIn(look: Look, sceneId: string): string[] {
  const out = new Set([sceneId]);
  for (const id of out) for (const e of look(id) ?? []) if (e.sceneRef !== undefined) out.add(e.sceneRef);
  return [...out];
}

/** The pictures of `sceneId` and of every scene in it: a scene and a group show nothing by themselves. */
export function picturesIn(look: Look, sceneId: string | null | undefined): PackageElement[] {
  if (sceneId == null) return [];
  return scenesIn(look, sceneId).flatMap((id) => look(id) ?? []).filter((e) => e.kind !== "sceneRef" && e.kind !== "group");
}

/** How many scenes may be in one another below the one that is shown, and how many scenes and groups in one with those in them (SPEC §7.7). */
const DEEPEST = 4;
const MOST = 8;

/** Why the show's scenes cannot be in one another as `look` has them; null when they can. */
export function nestingFault(sceneIds: Iterable<string>, look: Look): { is: "circle" | "deep" | "many"; sceneId: string } | null {
  const known = new Map<string, { deep: number; many: number }>();
  const open = new Set<string>();
  let circle: string | null = null;
  const size = (id: string): { deep: number; many: number } => {
    const has = known.get(id);
    if (has) return has;
    if (open.has(id)) {
      circle ??= id;
      return { deep: 0, many: 0 };
    }
    open.add(id);
    let [deep, many] = [0, 0];
    for (const e of look(id) ?? []) {
      if (e.kind === "group") many += 1;
      if (e.sceneRef === undefined) continue;
      const of = size(e.sceneRef);
      deep = Math.max(deep, of.deep + 1);
      many += of.many + 1;
    }
    open.delete(id);
    known.set(id, { deep, many });
    return { deep, many };
  };
  for (const sceneId of sceneIds) {
    const { deep, many } = size(sceneId);
    if (circle !== null) return { is: "circle", sceneId: circle };
    if (deep > DEEPEST) return { is: "deep", sceneId };
    if (many > MOST) return { is: "many", sceneId };
  }
  return null;
}

/** The source an element shows, of those the board can put in a scene. */
function sourceOf(e: PackageElement, media: Media): Source | null {
  if (e.kind === "camera" && e.cameraId !== undefined) return { kind: "camera", id: e.cameraId };
  if (e.kind === "guest" && e.guestId !== undefined) return { kind: "guest", id: e.guestId };
  if (e.kind === "browser" && e.browserId !== undefined) return { kind: e.url === SCREEN ? "screen" : "browser", id: e.browserId };
  if (e.kind === "sceneRef" && e.sceneRef !== undefined) return { kind: "scene", id: e.sceneRef };
  // A graphic may name a file it does not show.
  return e.assetId !== undefined && (e.kind === "clip" || e.kind === "videoLoop" || e.kind === "chart") ? media(e.assetId) : null;
}

const same = (a: Source | null, b: Source): boolean => a !== null && a.kind === b.kind && a.id === b.id;

/** An element made on the board, as a manifest would declare it. */
function declared(source: Source): Partial<PackageElement> & { kind: string } {
  switch (source.kind) {
    case "camera":
      return { kind: "camera", cameraId: source.id };
    case "guest":
      return { kind: "guest", guestId: source.id };
    case "browser":
      return { kind: "browser", browserId: source.id };
    case "screen":
      return { kind: "browser", browserId: source.id, url: SCREEN };
    case "media":
      if (source.own === "chart") return { kind: "chart", assetId: source.id };
      return { kind: source.own === "loop" ? "videoLoop" : "clip", assetId: source.id, ...(source.own === undefined ? {} : { whole: true, still: source.own === "still" }) };
    case "scene":
      return { kind: "sceneRef", sceneRef: source.id };
  }
}

/**
 * What is in a scene, as the package would declare it, the lowest first. A
 * thing the package no longer has is not in it.
 */
export function elementsOf(scene: ShowScene, scenes: WrittenScenes): PackageElement[] {
  let out = scene.elements.flatMap((e, z): PackageElement[] => {
    if ("of" in e) {
      const was = written(scenes, e.of, e.id);
      return was ? [{ ...was, z, ...(e.box && { transform: e.box }), ...(e.children && { children: e.children }), ...(e.slides && { slides: e.slides }) }] : [];
    }
    if ("children" in e) return [{ id: e.id, z, kind: "group", children: e.children }];
    const own = { id: e.id, z, ...(e.box && { transform: e.box }), ...(e.frame && { frame: e.frame }) };
    if ("source" in e) return [{ ...own, ...(e.audio && { audio: e.audio }), ...(e.chart && { chart: e.chart }), ...(e.atEnd && { atEnd: e.atEnd }), ...(e.fill && { fill: true }), ...declared(e.source) }];
    return [{ ...own, ...("slides" in e ? { kind: "slideshow", slides: e.slides } : { kind: "card" }) }];
  });
  // What was taken out of the scene is in no group of it, and a group with
  // nothing in it is none.
  for (let before = -1; before !== out.length; ) {
    before = out.length;
    const there = new Set(out.map((e) => e.id));
    out = out
      .map((e) => (e.children?.every((id) => there.has(id)) === false ? { ...e, children: e.children.filter((id) => there.has(id)) } : e))
      .filter((e) => e.kind !== "group" || (e.children ?? []).length > 0);
  }
  return out;
}

/** Which group each element is in, by its id. */
export function groupsOf(elements: readonly PackageElement[]): Map<string, string> {
  const out = new Map<string, string>();
  for (const g of elements) for (const child of g.kind === "group" ? (g.children ?? []) : []) if (!out.has(child)) out.set(child, g.id);
  return out;
}

const WHOLE: ElementBox = { x: 0, y: 0, w: 1, h: 1 };
/** `box`, a part of `of`, as a part of what `of` is a part of; and the way back. */
const partOf = (of: ElementBox, box: ElementBox): ElementBox => ({ x: of.x + box.x * of.w, y: of.y + box.y * of.h, w: box.w * of.w, h: box.h * of.h });
const outOf = (of: ElementBox, seen: ElementBox): ElementBox => ({ x: (seen.x - of.x) / of.w, y: (seen.y - of.y) / of.h, w: seen.w / of.w, h: seen.h / of.h });

/**
 * The new boxes of what goes into a group or out of one, so that it stays
 * where it is seen: `now` is the scene as it airs, `next` as it will be. One
 * whose box cannot move goes with its group.
 */
export function stayingPut(now: ReadonlyArray<{ id: string; group: string | null; box: ElementBox; boxFixed: boolean }>, next: readonly PackageElement[]): Map<string, ElementBox> {
  const boxes = new Map(now.map((e) => [e.id, e.box]));
  const [was, will] = [new Map(now.flatMap((e) => (e.group === null ? [] : [[e.id, e.group]]))), groupsOf(next)];
  const frame = (id: string, groups: ReadonlyMap<string, string>): ElementBox => {
    const g = groups.get(id);
    return g === undefined ? WHOLE : partOf(frame(g, groups), boxes.get(g) ?? WHOLE);
  };
  const out = new Map<string, ElementBox>();
  for (const e of now) {
    if (e.boxFixed || !next.some((n) => n.id === e.id)) continue;
    const [from, to] = [frame(e.id, was), frame(e.id, will)];
    // A group as small as nothing shows nothing to keep in its place.
    if (isDeepStrictEqual(from, to) || to.w <= 0 || to.h <= 0) continue;
    const at = outOf(to, partOf(from, e.box));
    const near = (v: number, least: number) => Math.min(BOX_MOST, Math.max(least, Math.round(v * 100_000) / 100_000));
    out.set(e.id, { x: near(at.x, -BOX_MOST), y: near(at.y, -BOX_MOST), w: near(at.w, 0), h: near(at.h, 0) });
  }
  return out;
}

/** What a command says of a slideshow, the files among its pictures being in the show by now. */
export type SlidesChange = Partial<Slides>;
/** What a command asks for, its files being in the show by now. */
export type Wanted =
  | Exclude<AskedElement, { file: string } | { slides?: unknown }>
  | { id: string; children?: string[] | undefined; slides?: SlidesChange | undefined }
  | { slides: SlidesChange & Pick<Slides, "assetIds">; box?: ElementBox | undefined; frame?: FramePart | undefined };

/** Where something new is, and the frame it comes in, when either is said. */
const placed = (w: { box?: ElementBox | undefined; frame?: FramePart | undefined }) => ({ ...(w.box && { box: w.box }), ...(w.frame && { frame: w.frame }) });

/**
 * The elements a command asks for, in its order. A new one takes the id the
 * show knows its source by, so that a change to it in every scene and a MOVE
 * between two scenes find it; a second one in the same scene, the next free.
 */
export function asked(want: readonly Wanted[], now: ShowScene | undefined, changed: readonly ShowScene[], scenes: WrittenScenes, media: Media, isVideo: (source: Source) => boolean): SceneElement[] {
  // Every element of the show, by its id, and what it shows.
  const known = new Map<string, Array<Source | null>>();
  const know = (e: PackageElement) => known.set(e.id, [...(known.get(e.id) ?? []), sourceOf(e, media)]);
  for (const s of scenes.values()) s.elements.forEach(know);
  for (const s of changed) elementsOf(s, scenes).forEach(know);

  const out: SceneElement[] = [];
  const taken = new Set(want.flatMap((w) => ("id" in w ? [w.id] : [])));
  const free = (stem: string): string => {
    let id = stem;
    for (let n = 2; taken.has(id) || known.has(id); n++) id = `${stem}-${n}`;
    return id;
  };
  for (const w of want) {
    if ("source" in w) {
      const source = w.source.kind === "media" ? media(w.source.id) : w.source;
      if (!source) throw new CpError("E_NOT_FOUND", `the show has no video or picture ${w.source.id}`);
      if (w.audio && source.kind !== "media") throw new CpError("E_BAD_PAYLOAD", "only a video comes with its sound set: a microphone is the show's");
      if (w.source.kind === "scene" && !sceneNow(changed, scenes, w.source.id)) throw new CpError("E_NOT_FOUND", `the show has no scene ${w.source.id}`);
      const isChart = "own" in source && source.own === "chart";
      if (w.audio && isChart) throw new CpError("E_BAD_PAYLOAD", "a chart has no sound");
      if (w.chart && !isChart) throw new CpError("E_BAD_PAYLOAD", `${source.id} is no chart`);
      if (w.atEnd && !isVideo(source)) throw new CpError("E_BAD_PAYLOAD", "only a video does something after its last picture");
      if (w.fill && (source.kind !== "media" || isChart || w.box || w.frame)) throw new CpError("E_BAD_PAYLOAD", "a video or a picture covers the whole View, in no box and no frame");
      const byIt = [...known].find(([id, shows]) => !taken.has(id) && shows.some((s) => same(s, w.source)));
      const stem = w.source.kind === "media" ? w.source.id.slice(0, 120) : `${w.source.kind}-${w.source.id}`.slice(0, 120);
      const elementId = byIt?.[0] ?? free(stem);
      taken.add(elementId);
      out.push({ id: elementId, source, ...(w.audio === undefined ? {} : { audio: w.audio }), ...(w.chart === undefined ? {} : { chart: w.chart }),
        // One the show has as a loop goes round by itself.
        ...(w.atEnd === undefined || ("own" in source && source.own === "loop") ? {} : { atEnd: w.atEnd }), ...(w.fill && { fill: w.fill }), ...placed(w) });
      continue;
    }
    if ("group" in w) {
      const elementId = free("group");
      taken.add(elementId);
      out.push({ id: elementId, children: w.group });
      continue;
    }
    if (!("id" in w)) {
      const elementId = free("slides" in w ? "slideshow" : "words");
      taken.add(elementId);
      out.push("slides" in w ? { id: elementId, slides: { ...PLAIN_SLIDES, ...w.slides }, ...placed(w) } : { id: elementId, frame: w.frame, ...placed(w) });
      continue;
    }
    const from = "of" in w ? sceneNow(changed, scenes, w.of) : now;
    if (!from) throw new CpError("E_NOT_FOUND", `the show has no scene ${"of" in w ? w.of : ""}`.trim());
    const e = from.elements.find((e) => e.id === w.id);
    if (!e) throw new CpError("E_NOT_FOUND", `scene ${from.id} has no element ${w.id}`);
    if (out.some((o) => o.id === e.id)) throw new CpError("E_BAD_PAYLOAD", `element ${e.id} is named twice`);
    const as = "children" in w && w.children !== undefined ? regrouped(e, w.children, scenes) : e;
    out.push("slides" in w && w.slides !== undefined ? going(as, w.slides, scenes) : as);
  }
  return grouped(out, want, scenes);
}

/** The group `e` with `children` in it. */
function regrouped(e: SceneElement, children: string[], scenes: WrittenScenes): SceneElement {
  const was = "of" in e ? written(scenes, e.of, e.id) : undefined;
  if ("of" in e ? was?.kind !== "group" : !("children" in e)) throw new CpError("E_BAD_PAYLOAD", `element ${e.id} is not a group`);
  if (!("of" in e)) return { id: e.id, children };
  const { children: _, ...rest } = e;
  return isDeepStrictEqual(was?.children, children) ? rest : { ...rest, children };
}

/** How the slideshow `e` goes now, all of it; undefined for what is none. */
export function slidesIn(e: SceneElement, scenes: WrittenScenes): Slides | undefined {
  const slides = "slides" in e && e.slides ? e.slides : "of" in e ? written(scenes, e.of, e.id)?.slides : undefined;
  return slides && { ...PLAIN_SLIDES, ...slides };
}

/** The slideshow `e` with `change` made to it: as it was written, when that is what it now is. */
function going(e: SceneElement, change: SlidesChange, scenes: WrittenScenes): SceneElement {
  const now = slidesIn(e, scenes);
  if (!now) throw new CpError("E_BAD_PAYLOAD", `element ${e.id} is not a slideshow`);
  const slides: Slides = { ...now, ...change };
  if (!("of" in e)) return "slides" in e ? { ...e, slides } : e;
  const { slides: _, ...rest } = e;
  return isDeepStrictEqual(slidesIn(rest, scenes), slides) ? rest : { ...rest, slides };
}

/** What is in the group `e`, of what the scene has in it; nothing for what is no group. */
function inGroup(e: SceneElement, scenes: WrittenScenes, there: ReadonlySet<string>): string[] {
  const all = "children" in e && e.children ? e.children : "of" in e ? (written(scenes, e.of, e.id)?.children ?? []) : [];
  return all.filter((id) => there.has(id));
}

/** `elements`, a group that was made or changed here with nothing left in it not among them; refuses one that names what is not in the scene, one thing in two groups, and a group in itself. */
function grouped(elements: SceneElement[], want: readonly Wanted[], scenes: WrittenScenes): SceneElement[] {
  const there = new Set(elements.map((e) => e.id));
  const named = want.flatMap((w) => ("group" in w ? w.group : "children" in w ? (w.children ?? []) : []));
  const gone = named.find((id) => !there.has(id));
  if (gone !== undefined) throw new CpError("E_NOT_FOUND", `the scene has no element ${gone}`);
  const group = new Map<string, string>();
  const out = elements.flatMap((e): SceneElement[] => {
    const children = inGroup(e, scenes, there);
    for (const child of children) {
      if (group.has(child)) throw new CpError("E_BAD_PAYLOAD", `element ${child} cannot be in ${group.get(child)} and in ${e.id}`);
      group.set(child, e.id);
    }
    if (!("children" in e) || e.children === undefined) return [e];
    return children.length === 0 ? [] : [{ ...e, children }];
  });
  for (const id of group.keys()) {
    let at = group.get(id);
    for (let n = 0; at !== undefined && n <= group.size; n++) {
      if (at === id) throw new CpError("E_BAD_PAYLOAD", `group ${id} cannot be in itself`);
      at = group.get(at);
    }
  }
  return out;
}

/** What a change of a scene was, in a word, and the element it was about when it was about one. */
export function whatChanged(before: ShowScene, after: ShowScene, scenes: WrittenScenes): { did: "putIn" | "takeOut" | "layers" | "rename" | "scene" | "group" | "slides"; elementId?: string } {
  const pictures = (s: ShowScene) => elementsOf(s, scenes).filter((e) => e.kind !== "group").map((e) => e.id);
  const groups = (s: ShowScene) => JSON.stringify([...groupsOf(elementsOf(s, scenes))].sort());
  const came = pictures(after).filter((id) => !pictures(before).includes(id));
  const went = pictures(before).filter((id) => !pictures(after).includes(id));
  const renamed = before.name !== after.name;
  if (renamed && JSON.stringify(before.elements) === JSON.stringify(after.elements)) return { did: "rename" };
  if (renamed || (came.length > 0 && went.length > 0)) return { did: "scene" };
  if (came.length > 0) return { did: "putIn", ...(came.length === 1 ? { elementId: came[0]! } : {}) };
  if (went.length > 0) return { did: "takeOut", ...(went.length === 1 ? { elementId: went[0]! } : {}) };
  if (groups(before) !== groups(after)) return { did: "group" };
  const shows = (s: ShowScene, id: string) => elementsOf(s, scenes).find((e) => e.id === id)?.slides;
  const other = pictures(after).filter((id) => !isDeepStrictEqual(shows(before, id), shows(after, id)));
  return other.length > 0 ? { did: "slides", ...(other.length === 1 ? { elementId: other[0]! } : {}) } : { did: "layers" };
}

/** An id for a scene the operator makes, by its name. */
export function sceneIdFor(name: string, taken: (id: string) => boolean): string {
  const words = name.normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
  const stem = `scene-${words.slice(0, 80).replace(/-+$/, "") || "new"}`;
  let out = stem;
  for (let n = 2; taken(out); n++) out = `${stem}-${n}`;
  return out;
}

/** The scene an element of a changed scene is, when it is one. */
function sceneOf(e: SceneElement, scenes: WrittenScenes): string | undefined {
  if ("of" in e) return written(scenes, e.of, e.id)?.sceneRef;
  return "source" in e && e.source.kind === "scene" ? e.source.id : undefined;
}

/**
 * The changed scenes, fitted to the package as it is now: one whose id it has
 * taken since goes, and so does one of its own that it no longer has. A scene
 * that is gone is in no other, and neither is one that the package's own
 * changes would have in itself, or too deep. A file the show has no more
 * (`has`) goes, out of a slideshow too, and one with none of them left is none.
 */
export function fitted(changed: readonly ShowScene[], scenes: WrittenScenes, has: (assetId: string) => boolean): ShowScene[] {
  const stays = changed.filter((s) => s.made !== scenes.has(s.id));
  const there = (id: string | undefined) => id === undefined || scenes.has(id) || stays.some((s) => s.id === id);
  const out: ShowScene[] = [];
  const now: Look = (id) => {
    const s = out.find((s) => s.id === id);
    return s ? elementsOf(s, scenes) : scenes.get(id)?.elements;
  };
  const pictured = (e: SceneElement): SceneElement[] => {
    if ("source" in e) return e.source.kind !== "media" || has(e.source.id) ? [e] : [];
    if (!("slides" in e) || !e.slides || e.slides.assetIds.every(has)) return [e];
    const { slides, ...rest } = e;
    const assetIds = slides.assetIds.filter(has);
    if (assetIds.length > 0) return [{ ...e, slides: { ...slides, assetIds } }];
    return "of" in rest ? [rest] : [];
  };
  for (const as of stays) {
    const s = as.elements.every((e) => pictured(e)[0] === e) ? as : { ...as, elements: as.elements.flatMap(pictured) };
    const having = (keep: (e: SceneElement) => boolean): ShowScene => {
      const elements = s.elements.filter(keep);
      return elements.length === s.elements.length ? s : { ...s, elements };
    };
    out.push(having((e) => (!("of" in e) || written(scenes, e.of, e.id) !== undefined) && there(sceneOf(e, scenes))));
    if (nestingFault([...scenes.keys(), ...out.map((o) => o.id)], now)) {
      out[out.length - 1] = having((e) => (!("of" in e) || written(scenes, e.of, e.id) !== undefined) && sceneOf(e, scenes) === undefined);
    }
  }
  return out.filter((s) => !asWas(s, scenes));
}

/** The scenes and the files a changed scene has in it, by their ids. */
export function needs(s: ShowScene, scenes: WrittenScenes): string[] {
  return s.elements.flatMap((e) => {
    if ("slides" in e && e.slides) return ["of" in e ? e.of : [], e.slides.assetIds].flat();
    if ("of" in e) return [e.of, sceneOf(e, scenes) ?? []].flat();
    return "source" in e && (e.source.kind === "media" || e.source.kind === "scene") ? [e.source.id] : [];
  });
}
