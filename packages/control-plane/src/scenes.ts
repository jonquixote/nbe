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
//! Everything here is a pure function; `commands/scene.ts` is the way in.

import { z } from "zod";
import { CpError, ElementBoxSchema, ElementSourceSchema, SCREEN, type AskedElement } from "./protocol.js";
import type { PackageElement } from "./state.js";

/** As the manifest's `Id`: an element's change in one scene is keyed `<scene>/<element>`. */
const id = z.string().regex(/^[A-Za-z0-9][A-Za-z0-9_.-]*$/).max(128);

export type Source = z.infer<typeof ElementSourceSchema>;

/** An element as scene `of` has it, or one made here; `box`, where it is, when that is not where it was, or not the whole View (of a file: its picture, whole). */
const SceneElementSchema = z.union([
  z.object({ id, of: id, box: ElementBoxSchema.optional() }).strict(),
  z.object({ id, source: ElementSourceSchema, box: ElementBoxSchema.optional() }).strict(),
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

/** The source an element shows, of those the board can put in a scene. */
function sourceOf(e: PackageElement, files: (id: string) => boolean): Source | null {
  if (e.kind === "camera" && e.cameraId !== undefined) return { kind: "camera", id: e.cameraId };
  if (e.kind === "guest" && e.guestId !== undefined) return { kind: "guest", id: e.guestId };
  if (e.kind === "browser" && e.browserId !== undefined) return { kind: e.url === SCREEN ? "screen" : "browser", id: e.browserId };
  return e.assetId !== undefined && files(e.assetId) ? { kind: "media", id: e.assetId } : null;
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
      return { kind: "clip", assetId: source.id };
  }
}

/**
 * What is in a scene, as the package would declare it, the lowest first. A
 * thing the package no longer has is not in it.
 */
export function elementsOf(scene: ShowScene, scenes: WrittenScenes): PackageElement[] {
  return scene.elements.flatMap((e, z): PackageElement[] => {
    const at = e.box === undefined ? {} : { transform: e.box };
    if ("source" in e) return [{ id: e.id, z, ...at, ...declared(e.source) }];
    const was = written(scenes, e.of, e.id);
    return was ? [{ ...was, z, ...at }] : [];
  });
}

/** What a command asks for, a file of the media folder being in the show by now. */
export type Wanted = Exclude<AskedElement, { file: string }>;

/**
 * The elements a command asks for, in its order. A new one takes the id the
 * show knows its source by, so that a change to it in every scene and a MOVE
 * between two scenes find it; a second one in the same scene, the next free.
 */
export function asked(want: readonly Wanted[], now: ShowScene | undefined, changed: readonly ShowScene[], scenes: WrittenScenes, files: (id: string) => boolean): SceneElement[] {
  // Every element of the show, by its id, and what it shows.
  const known = new Map<string, Array<Source | null>>();
  const know = (e: PackageElement) => known.set(e.id, [...(known.get(e.id) ?? []), sourceOf(e, files)]);
  for (const s of scenes.values()) s.elements.forEach(know);
  for (const s of changed) elementsOf(s, scenes).forEach(know);

  const out: SceneElement[] = [];
  const taken = new Set(want.flatMap((w) => ("id" in w ? [w.id] : [])));
  for (const w of want) {
    if ("source" in w) {
      if (w.source.kind === "media" && !files(w.source.id)) throw new CpError("E_NOT_FOUND", `no file ${w.source.id} was put into the show`);
      const byIt = [...known].find(([id, shows]) => !taken.has(id) && shows.some((s) => same(s, w.source)));
      const stem = w.source.kind === "media" ? w.source.id.slice(0, 120) : `${w.source.kind}-${w.source.id}`.slice(0, 120);
      let elementId = byIt?.[0] ?? stem;
      for (let n = 2; taken.has(elementId) || (byIt === undefined && known.has(elementId)); n++) elementId = `${stem}-${n}`;
      taken.add(elementId);
      out.push({ id: elementId, source: w.source, ...(w.box === undefined ? {} : { box: w.box }) });
      continue;
    }
    const from = "of" in w ? sceneNow(changed, scenes, w.of) : now;
    if (!from) throw new CpError("E_NOT_FOUND", `the show has no scene ${"of" in w ? w.of : ""}`.trim());
    const e = from.elements.find((e) => e.id === w.id);
    if (!e) throw new CpError("E_NOT_FOUND", `scene ${from.id} has no element ${w.id}`);
    if (out.some((o) => o.id === e.id)) throw new CpError("E_BAD_PAYLOAD", `element ${e.id} is named twice`);
    out.push(e);
  }
  return out;
}

/** What a change of a scene was, in a word, and the element it was about when it was about one. */
export function whatChanged(before: ShowScene, after: ShowScene): { did: "putIn" | "takeOut" | "layers" | "rename" | "scene"; elementId?: string } {
  const ids = (s: ShowScene) => s.elements.map((e) => e.id);
  const came = ids(after).filter((id) => !ids(before).includes(id));
  const went = ids(before).filter((id) => !ids(after).includes(id));
  const renamed = before.name !== after.name;
  if (renamed && JSON.stringify(before.elements) === JSON.stringify(after.elements)) return { did: "rename" };
  if (renamed || (came.length > 0 && went.length > 0)) return { did: "scene" };
  if (came.length > 0) return { did: "putIn", ...(came.length === 1 ? { elementId: came[0]! } : {}) };
  if (went.length > 0) return { did: "takeOut", ...(went.length === 1 ? { elementId: went[0]! } : {}) };
  return { did: "layers" };
}

/** An id for a scene the operator makes, by its name. */
export function sceneIdFor(name: string, taken: (id: string) => boolean): string {
  const words = name.normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
  const stem = `scene-${words.slice(0, 80).replace(/-+$/, "") || "new"}`;
  let out = stem;
  for (let n = 2; taken(out); n++) out = `${stem}-${n}`;
  return out;
}

/**
 * The changed scenes, fitted to the package as it is now: one whose id it has
 * taken since goes, and so does one of its own that it no longer has.
 */
export function fitted(changed: readonly ShowScene[], scenes: WrittenScenes): ShowScene[] {
  return changed.flatMap((s) => {
    if (s.made === scenes.has(s.id)) return [];
    const elements = s.elements.filter((e) => "source" in e || written(scenes, e.of, e.id) !== undefined);
    const kept = elements.length === s.elements.length ? s : { ...s, elements };
    return asWas(kept, scenes) ? [] : [kept];
  });
}

/** Whether a changed scene shows the file `mediaId`. */
export function showsFile(s: ShowScene, mediaId: string): boolean {
  return s.elements.some((e) => ("source" in e ? e.source.kind === "media" && e.source.id === mediaId : e.of === mediaId));
}
