//! Files put into the running show (SPEC v0.4.46 row 36).
//!
//! A clip, a picture or a chart dropped on the board joins the show as a scene of its
//! own. The board, on the same Mac, puts the file in the show's media folder;
//! a command names it there by its file name alone, never by a path, so nothing
//! outside that folder can be asked for. The running order's plan keeps which
//! files the show has (`rundown.ts`), and the render node says how far each has
//! come (`MediaReportFrame`).

import { lstatSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { CpError, MEDIA_FILE, SOUND_FILE } from "./protocol.js";

export type MediaKind = "video" | "image" | "chart" | "audio";

/** What a file that makes a scene shows. */
export function pictureKind(file: string): "video" | "image" | "chart" {
  if (/\.(json|csv)$/.test(file)) return "chart";
  return file.endsWith(".png") ? "image" : "video";
}

export function mediaKind(file: string): MediaKind {
  return SOUND_FILE.test(file) ? "audio" : pictureKind(file);
}

const isOurs = (file: string): boolean => MEDIA_FILE.test(file) || SOUND_FILE.test(file);

/** Where a show's files are: under `root`, by the show's id, which is any text. */
export function mediaFolder(root: string, showId: string): string {
  // No separator survives the escape, and no name that is only dots.
  return join(root, `show-${encodeURIComponent(showId)}`.slice(0, 255));
}

/** How long a copy that no scene plays any more is kept, and what a stopped board left half made. */
const KEPT_MS = 7 * 24 * 3600 * 1000;

/**
 * The folder is there from the load on, for the board to put files in: a board
 * that does not find it is not on this Mac, or the disk refuses, and says so.
 * What is in it are the board's own copies: one that is not `inUse`, and came
 * more than a week ago, goes.
 */
export function openFolder(folder: string, inUse: ReadonlySet<string>, now = Date.now()): void {
  try {
    mkdirSync(folder, { recursive: true, mode: 0o700 });
    for (const file of readdirSync(folder)) {
      if (inUse.has(file) || !(isOurs(file) || file.startsWith("."))) continue;
      const facts = lstatSync(join(folder, file));
      // A copy keeps its file's own dates; when it came here is its `ctime`.
      if (facts.isFile() && facts.ctimeMs < now - KEPT_MS) rmSync(join(folder, file));
    }
  } catch {
    // A show plays without it.
  }
}

/** Refuses a name that is not a file of the show's folder: a link, a folder, nothing. */
export function mustBeInFolder(folder: string, file: string): void {
  if (!isOurs(file)) throw new CpError("E_BAD_PAYLOAD", `${file} is not the name of a video, a picture, a chart or a sound`);
  let isFile = false;
  try {
    isFile = lstatSync(join(folder, file)).isFile();
  } catch {
    // Not there: refused below.
  }
  if (!isFile) throw new CpError("E_NOT_FOUND", `the show's media folder has no file ${file}`);
}
