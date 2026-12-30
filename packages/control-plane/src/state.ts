//! Control plane state (Section 5.1, 17): show state, item/scene state
//! machines, crash recovery, automationHold.
//!
//! Semantics (Addendum 02a §2):
//! - Mutators in this file NEVER bump `stateVersion`. Mutations are applied
//!   freely; the dispatcher bumps exactly once per accepted command, and once
//!   per detection transaction (engine-driven lifecycle events).
//! - No mutate-then-throw: every precondition check runs before any write.
//! - Persistance lives in `persistence.ts` (async, dirty-flag + debounce).

import { asWrittenTicker, tickerJournal, tickerOf, tickerView, tickerWhole, type TickerItem, type TickerLook, type TickerNews, type TickerSource, type TickerState } from "./ticker.js";
import { createHash } from "node:crypto";
import { isDeepStrictEqual } from "node:util";
import { basename, join } from "node:path";
import { GuestLinks } from "./guest-links.js";
import type { Stand } from "./guest-stand.js";
import {
  DUMPED_MAX,
  LIVE_CUES_MAX,
  packageCues,
  pushAiring,
  renderVtt,
  saidIn,
  type Airing,
  type CaptionsOut,
  type ItemCaptions,
  type LiveCue,
  type PackageCaption,
  type Stretch,
} from "./captions.js";
import {
  CpError,
  PLAIN_SLIDES,
  type Slides,
  type SlidesReport,
  type AtEnd,
  type ClipReport,
  ElementPatchSchema,
  ResyncPackageSchema,
  ResyncViewItemEndSchema,
  SCREEN,
  isPageAddress,
  type ElementPatch,
  type EngineHelloFrame,
  type ErrorCode,
  type DevicesFrame,
  type HeardFrame,
  type InputSetting,
  type MediaReport,
  type ResyncViewItemEnd,
  type ChromaKey,
  type Entrance,
  type Effects,
  IN_PARTS,
  NO_FRAME,
  PLAIN_CHART,
  type Chart,
  type ChartFacts,
  type ChartPart,
  type Frame,
  type FramePart,
  type Crop,
  type RecordTakeLine,
} from "./protocol.js";
import type { Alert } from "./alerts.js";
import { Captioner, type SaidCue } from "./heard.js";
import { mediaFolder, openFolder, type MediaKind } from "./media.js";
import { BOX_FIXED_KINDS } from "./package.js";
import { ALWAYS, framesOf, isSwitch, ofPreset, SWITCHES, type Switch, type SwitchKind } from "./transitions.js";
import { emptyDesk } from "./routines.js";
import { asWritten, fitPlan, itemsOf, sameOrder, samePlan, withFiles, type AddedItem, type RundownPlan, type SceneGraphic, type ShowMedia } from "./rundown.js";
import { elementsOf, filesOf, groupsOf, picturesIn, sceneNow, scenesIn, type Look, type ShowScene, type Source, type WrittenScenes } from "./scenes.js";

export type ItemState = "READY" | "ARMED" | "LIVE" | "PLAYING" | "DONE" | "MISSING" | "ERROR";
export type SceneState = "IDLE" | "ARMED" | "VIEW" | "TRANSITIONING";
export type ShowState = "UNLOADED" | "LOADED" | "RUNNING" | "STOPPED";
/**
 * The control plane's belief about the stream (SPEC §13.2's domain).
 * `held` is §5.9.5's limbo: a stop was commanded and the stream's state is
 * unknown (v0.4.8 row 11). Every consumer switches over all three, with a
 * `never` default, so a fourth value fails `tsc` where it is read.
 */
export type StreamState = "idle" | "live" | "held";
export type RecordState = "idle" | "recording";

/**
 * What an operator is shown for the stream (2026-12-01, the user's ruling:
 * STREAM must not show live until the engine reports it is actually
 * publishing; STARTING, then LIVE, and FAILED with a reason on timeout or
 * error, as with LOADING). `streamState` stays the commanded belief that
 * automation, the journal and adoption read; this is derived from it and the
 * engine's own report. `reconnecting`: a stream that was live and whose
 * transport is redialling.
 */
export type PublicStreamState = "idle" | "starting" | "live" | "reconnecting" | "failed" | "held";
/** The record counterpart: RECORDING only once the engine reports its take recording. */
export type PublicRecordState = "idle" | "starting" | "recording" | "failed";
/** A public output state and, when FAILED, why. */
export interface PublicOutput<S extends string> {
  state: S;
  reason: string | null;
}

/** Exhaustiveness: a `switch`'s default that `tsc` refuses unless every case is handled. */
export function unreachable(x: never): never {
  throw new Error(`unreachable: ${String(x)}`);
}

/** Whether the stream counts as active: `live`, or `held` (its stop's outcome unknown). */
export function streamActive(s: StreamState): boolean {
  switch (s) {
    case "live":
    case "held":
      return true;
    case "idle":
      return false;
    default:
      return unreachable(s);
  }
}
export type AudioMode = "follow" | "crossfade" | "cut" | "mute";

// ---------------------------------------------------------------------------
// Show package — the slice of the manifest the control plane indexes.
// Type information is generated from schemas/manifest.v0.4.json via
// scripts/gen-manifest-types.mjs (see addendum 1.4); validation of a package
// is ALWAYS done by shelling out to nbe-preflight, never re-implemented here.
// ---------------------------------------------------------------------------

export interface PackageItem {
  id: string;
  kind: string;
  sceneRef?: string | undefined;
  assetId?: string | undefined;
  sourceId?: string | undefined;
  durationFrames?: number | undefined;
  /** SPEC v0.4.46 row 21: a live item's planned length, for the timing lane; it never ends the item. */
  plannedFrames?: number | undefined;
  autoFollow?: boolean | undefined;
  audioPolicy?: string | undefined;
  /** SPEC v0.4.42 row 4: the item's captions, in frames from its start. */
  captions?: readonly PackageCaption[] | undefined;
  /** SPEC v0.4.46 row 10: the preset this scene comes on air by when no switch is pressed for it. */
  transitionIn?: string | undefined;
  /** SPEC v0.4.46 row 10: pair presets, the on-air item's id to a preset's id; wins over `transitionIn`. */
  transitionFrom?: Readonly<Record<string, string>> | undefined;
}

/**
 * SPEC v0.4.46 row 22: the key, in `elementPatches`, of one scene's own change
 * to an element. No id can hold a `/` (the manifest's `Id` pattern), so it
 * never meets an element id; the render node builds the same key
 * (`scene::scene_patch_key`).
 */
export function scenePatchKey(sceneId: string, elementId: string): string {
  return `${sceneId}/${elementId}`;
}

export interface PackageElement {
  id: string;
  kind: string;
  /** SPEC v0.4.44 row 5: `visible` as declared (absent: true). */
  visible?: boolean | undefined;
  /**
   * SPEC v0.4.44 row 5: an element with this id is a graphic, a ticker or a
   * clock, whose box cannot move on air in this build (`element.set`'s
   * `transform` is refused). Absent: read off `kind`.
   */
  boxFixed?: boolean | undefined;
  /** A camera element's live source (`camera:<id>` on the engine's lines). */
  cameraId?: string | undefined;
  /** A guest element's live source (`guest:<id>`). */
  guestId?: string | undefined;
  /** A web page element's live source (`browser:<id>`; v0.4.46 row 28), and the address the show gives it to start from. */
  browserId?: string | undefined;
  url?: string | undefined;
  /** What the show gives a graphic or a ticker to say, and how. */
  fields?: Record<string, unknown> | undefined;
  /**
   * As a scene declares it (the manifest's own element, which a scene's
   * entry is; v0.4.46 row 23, the inspector): its z, opacity, box and source.
   */
  z?: number | undefined;
  opacity?: number | undefined;
  transform?: { x?: number; y?: number; w?: number; h?: number; crop?: Crop } | undefined;
  chromaKey?: ChromaKey | undefined;
  /** v0.4.46 row 66: its colours and its edges. */
  effects?: Effects | undefined;
  /** v0.4.46 row 67: its own sound. */
  audio?: { gainDb?: number | undefined; muted?: boolean | undefined } | undefined;
  /** v0.4.46 row 69: the frame it wears; of a `card`, words in one are all it is. */
  frame?: FramePart | undefined;
  /** v0.4.46 row 70: how a `chart` is shown. */
  chart?: ChartPart | undefined;
  assetId?: string | undefined;
  templateId?: string | undefined;
  /** v0.4.46 row 36: a `clip` element whose file is a picture: nothing of it plays. */
  still?: boolean | undefined;
  /** v0.4.46 row 64: one of the package's files put into a scene on the board: its picture is shown whole in its place. */
  whole?: boolean | undefined;
  /** v0.4.46 row 86: a file put into a scene on the board to be behind somebody: its picture covers its place. */
  fill?: boolean | undefined;
  /** v0.4.46 row 60: the scene a `sceneRef` shows, and what is in a `group`, by id. */
  sceneRef?: string | undefined;
  children?: readonly string[] | undefined;
  /** v0.4.46 row 62: the pictures of a `slideshow`, and what it says of how it goes. */
  slides?: (Partial<Slides> & Pick<Slides, "assetIds">) | undefined;
  /** v0.4.46 row 65: how it comes and goes, or the length its older animations have. */
  entrance?: (Partial<Entrance> & Pick<Entrance, "kind">) | undefined;
  /** v0.4.46 row 84: what a clip does after its last picture. */
  atEnd?: AtEnd | undefined;
  enterAnimation?: { durationFrames?: number | undefined } | undefined;
  exitAnimation?: { durationFrames?: number | undefined } | undefined;
}

/** What is waited for when all of it is: something on its way before what failed; nothing when one of them is there, or there are none. */
function firstOf(waits: ReadonlyArray<NotReady | undefined>): NotReady | undefined {
  return waits.includes(undefined) ? undefined : (waits.find((f) => f!.state === "loading") ?? waits[0]);
}

/** What a package names things by, to which the operator adds. */
type Declarations = Pick<PackageInfo, "scenes" | "elements" | "assets"> & { browsers: Map<string, string | null> };

/** A video, a picture or a chart of the package: what it is, and as preflight measured it, a still's shape (its own box in the whole View; a video has the View's), a clip's length in house frames, and what there is to choose of a chart. */
export interface OwnMedia {
  is: "clip" | "loop" | "still" | "chart";
  chart?: ChartFacts | undefined;
  shape?: ElementBox | undefined;
  frames?: number | undefined;
}

/** An element's box, its absent keys at the manifest's defaults (the render node's `rect_of`). */
export interface ElementBox {
  x: number;
  y: number;
  w: number;
  h: number;
}
/** A picture of `shape` (its own box in the whole View) in the middle of `area`: as large as it goes in it, or, where it `fill`s it, as large as nothing of `area` is left: the render node's `placed_in`. */
function placedIn(area: ElementBox, shape: ElementBox, fill = false): ElementBox {
  const scale = (fill ? Math.max : Math.min)(area.w / shape.w, area.h / shape.h);
  if (!Number.isFinite(scale)) return area;
  const [w, h] = [shape.w * scale, shape.h * scale];
  return { x: area.x + (area.w - w) / 2, y: area.y + (area.h - h) / 2, w, h };
}
export function boxOf(t: { x?: number | undefined; y?: number | undefined; w?: number | undefined; h?: number | undefined } | undefined): ElementBox {
  return { x: t?.x ?? 0, y: t?.y ?? 0, w: t?.w ?? 1, h: t?.h ?? 1 };
}
/** The part of a picture that is shown, kept inside it (the render node's `crop_of`): all of it by default. */
export function cropOf(c: Crop | undefined): Required<Crop> {
  const [u, v] = [Math.min(c?.u ?? 0, 0.99), Math.min(c?.v ?? 0, 0.99)];
  return { u, v, w: Math.min(c?.w ?? 1, 1 - u), h: Math.min(c?.h ?? 1, 1 - v) };
}
/** A change to an element with `over` laid on it: its fields replace, and of the ones that are in parts each part. */
function laidOver(patch: ElementPatch | undefined, over: ElementPatch): ElementPatch {
  const parts = IN_PARTS.filter((f) => patch?.[f] && over[f]).map((f) => [f, { ...patch![f], ...over[f] }]);
  return { ...patch, ...over, ...Object.fromEntries(parts) };
}
/**
 * What is left of a change when `goes` is taken out of it: a field that is in
 * parts loses those parts alone, so a scene that blurs somebody goes on
 * blurring them when every scene is made warmer (SPEC §7.18).
 */
function leftOf(patch: ElementPatch, goes: (field: keyof ElementPatch, part?: string) => boolean): ElementPatch {
  const inParts = new Set<string>(IN_PARTS);
  return Object.fromEntries(
    Object.entries(patch).flatMap(([field, value]): Array<[string, unknown]> => {
      const f = field as keyof ElementPatch;
      if (!inParts.has(field)) return goes(f) ? [] : [[field, value]];
      const kept = Object.entries(value as object).filter(([part]) => !goes(f, part));
      return kept.length === 0 ? [] : [[field, Object.fromEntries(kept)]];
    }),
  ) as ElementPatch;
}
/** The files that are pictures, by their names. */
const IMAGE_FILE = /\.(png|jpe?g|webp)$/i;
/** An element whose file can have sound of its own: a video, not a picture. */
const hasSound = (e: PackageElement, assets: ReadonlyMap<string, string>): boolean =>
  (e.kind === "clip" || e.kind === "videoLoop") && e.still !== true && !IMAGE_FILE.test(assets.get(e.assetId ?? "") ?? "");

/** Whether `e` is a video that comes to an end (row 84): a loop goes round, and a picture stays. */
const hasAnEnd = (e: PackageElement, pkg: Pick<PackageInfo, "assets" | "media">): boolean =>
  e.kind === "clip" && e.still !== true && (pkg.media?.get(e.assetId ?? "")?.is ?? "clip") === "clip" && !IMAGE_FILE.test(pkg.assets.get(e.assetId ?? "") ?? "");
/** The effects that do anything (SPEC §7.18): one at 0 is none. */
export function whatIsSet(effects: Effects | undefined): Effects {
  return Object.fromEntries(Object.entries(effects ?? {}).filter(([, much]) => much !== 0));
}
/** An element that a frame can go round (SPEC §7.19): a picture, or words in one. */
const wearsFrame = (e: PackageElement): boolean => !(e.boxFixed ?? BOX_FIXED_KINDS.has(e.kind)) && e.kind !== "group";
/** The frame it has, each part as the last of `said` that names it; null when nothing was ever said of one. */
function frameOf(e: PackageElement, ...said: Array<FramePart | undefined>): Frame | null {
  // As JSON has it: a part that is named says something.
  const all: Partial<Frame> = Object.assign({}, e.frame, ...said);
  return wearsFrame(e) && Object.keys(all).length > 0 ? { ...NO_FRAME, ...all } : null;
}
/** How a chart is shown, each part as the last of `said` that names it; null for what is none. */
function chartOf(e: PackageElement, ...said: Array<ChartPart | undefined>): Chart | null {
  return e.kind === "chart" ? Object.assign({ ...PLAIN_CHART }, e.chart, ...said) : null;
}
/** Whether its box is all of a frame, which the picture fills as the frame has it, rather than a place its picture is shown whole in: there is something to see of the frame it was made with (the render node's `Frame::is_there`). */
function boxIsFrames(e: PackageElement): boolean {
  const f = frameOf(e);
  return f !== null && (f.width > 0 || f.opacity > 0 || f.shadow > 0 || f.heading !== "" || f.text !== "");
}
/** How an element comes and goes as the show has it: a fade of 0.3 s when it says nothing (the render node's `Entrance::usual`). */
export function entranceAs(e: PackageElement | undefined, houseRate: number): Entrance {
  const frames = e?.entrance?.durationFrames ?? e?.enterAnimation?.durationFrames ?? e?.exitAnimation?.durationFrames;
  return { kind: e?.entrance?.kind ?? "fade", durationFrames: frames ?? Math.max(1, Math.round(0.3 * houseRate)) };
}
/** What is taken out of a picture's background: null for nothing. Which colour, its own one for any that is not named, and how much of it (SPEC §7.11's default). */
export function wallOf(k: ChromaKey | undefined): { color: string; tolerance: number } | null {
  if (k?.enabled !== true) return null;
  const color = k.color ?? (k.customColorHex === undefined ? "green" : "custom");
  return { color: color === "custom" ? k.customColorHex! : color, tolerance: k.tolerance ?? 0.3 };
}

/**
 * SPEC v0.4.46 row 23: one element of a scene as it airs in that scene, for
 * the board's inspector: its values with the changes laid on (the scene's
 * own over every element's over the declaration), the declaration, and which
 * fields each change holds.
 */
export interface SceneElementView {
  id: string;
  kind: string;
  /** Where it comes from (principle 7): an asset, a camera, a guest, a web page, a template; null for none. */
  source: { kind: "asset" | "camera" | "guest" | "browser" | "template" | "scene"; id: string } | null;
  /** The group it is in (v0.4.46 row 60), by its id; null for none. Its box is a part of that one's. */
  group: string | null;
  visible: boolean;
  opacity: number;
  box: ElementBox;
  /** The part of its picture that is shown (row 58), and what is taken out of the picture's background (row 57). */
  crop: Required<Crop>;
  wall: ReturnType<typeof wallOf>;
  /** Its colours and its edges, those that are not as they came (row 66). */
  effects: Effects;
  /** Its own sound in the scene: how loud, and whether it is on (row 67); null for what has none. */
  sound: { gainDb: number; muted: boolean } | null;
  /** The frame round it (row 69); null for one that never had any. */
  frame: Frame | null;
  /** How a chart is shown (row 70); null for what is none. */
  chart: Chart | null;
  /** How it comes into the scene, and leaves it (row 65). */
  entrance: Entrance;
  /** Its box cannot move on air in this build (a graphic, a ticker, a clock). */
  boxFixed: boolean;
  /** How a slideshow goes, and its pictures in their order, each with where it is on this Mac (row 62); null for what is none. */
  slides: (Omit<Slides, "assetIds"> & { pictures: Array<{ id: string; name: string; state: MissingFile["state"]; path: string }> }) | null;
  /** What a clip does after its last picture (row 84); null for what has none. */
  atEnd: AtEnd | null;
  declared: Pick<SceneElementView, "visible" | "opacity" | "box" | "crop" | "wall" | "effects" | "sound" | "frame" | "chart" | "entrance" | "atEnd">;
  /** The fields this scene's own change holds, and those the change to every element with the id holds. */
  changedHere: string[];
  changedEverywhere: string[];
}

/** A file the operator put into the show (v0.4.46 row 36), as the board is told of it. */
export type ShowFile = Pick<ShowMedia, "id" | "name" | "file" | "kind"> & { state: MediaReport["state"]; reason: string | null };

/** v0.4.46 row 44: a file the package names and did not have when it was loaded. */
export interface MissingAsset {
  kind: "video" | "alphaVideo" | "image" | "chart" | "audio";
  /** Where the package has it, relative to its root. */
  source: string;
}

/** A file that something in the show is, or waits for. */
export type NotReady = Pick<ShowFile, "id" | "name" | "file" | "reason"> & { state: MissingFile["state"] };

/** One of them, and what was found for it: its name, how far the render node has come with it, and why it failed. */
export interface MissingFile extends MissingAsset {
  id: string;
  found: string | null;
  state: "missing" | MediaReport["state"];
  reason: string | null;
}

export interface PackageInfo {
  packagePath: string;
  showId: string;
  /** SPEC §7.15: `show.video.frameRate` as declared by the manifest. */
  houseRate: number;
  /** The manifest's own `manifestVersion`, for §10.4's identity block. */
  manifestVersion: string;
  /** Section 10.1 telemetry field, declared by the manifest. */
  qualityProfile: string | undefined;
  items: Map<string, PackageItem>;
  sequences: Set<string>;
  /** SPEC v0.4.46 row 21: the show's planned length from the manifest, in house frames. */
  lengthFrames?: number | undefined;
  /** Each scene's elements, and its `name` when the manifest gives one. */
  scenes: Map<string, { elements: PackageElement[]; name?: string }>;
  elements: Map<string, PackageElement>;
  overlays: Set<string>;
  /** Each overlay's files, by asset id. */
  overlayFiles?: Map<string, string[]>;
  /** And what is in each overlay, by its id. */
  overlayElements?: Map<string, readonly PackageElement[]>;
  /** The scenes in each overlay (v0.4.46 row 60). */
  overlayScenes?: Map<string, string[]>;
  /** v0.4.46 row 28: each web page the show has, in manifest order, and the address it starts from, if the show gives one. */
  browsers?: Map<string, string | null>;
  templates: Set<string>;
  /** template id → its §6.5 class, for an operator surface's graphics buttons. */
  templateKinds?: Map<string, string>;
  /** Each template's declared fields, name and label, in manifest order: an
   *  operator surface's inputs for a graphic of it. */
  templateFields?: Map<string, Array<{ name: string; label: string | null }>>;
  breakingTemplates: Set<string>;
  tickerExists: boolean;
  clockElements: Set<string>;
  plugins: Set<string>;
  automationRules: Set<string>;
  /** The package's automation rules, parsed and validated at load, in
   *  manifest order (Prompt 11 WU1). A rule that did not read refused the load. */
  automation: import("./automation.js").ParsedRule[];
  /** control.bindings: id → trigger kind, for `hotkey` rules. */
  bindings: Map<string, string | undefined>;
  /** asset id → source path relative to package root */
  assets: Map<string, string>;
  /** The files the package was loaded without (v0.4.46 row 44), by asset id. */
  missing?: Map<string, MissingAsset>;
  /** The package's audio assets in manifest order: what the soundboard can play. */
  sounds?: string[];
  /** The package's plain video clips (`video` or `alphaVideo`, no `loop`):
   *  what a sting may play (v0.4.43 row 2). Absent, any asset passes. */
  videoClips?: Set<string>;
  /** The package's pictures, in manifest order: what a wipe may go by (v0.4.46 row 61). */
  pictures?: string[];
  /** v0.4.46 row 64: what the package has to put into a scene, in manifest order: its videos and pictures, but for the slate and what its transitions are made of. */
  media?: Map<string, OwnMedia>;
  /** transition preset id → preset config (Section 16.2) */
  transitionPresets: Map<string, Record<string, unknown>>;
  fallbackAssetId: string | undefined;
  /** v0.4.46 row 42: where a stream goes with no place on: the show's own
   *  address, by its server's name alone. Absent when it has none. */
  streamOwn?: { host: string; thisMac: boolean } | undefined;
}

export interface GuestState {
  guestId: string;
  displayName?: string | undefined;
  layout: "pip" | "full";
  muted: boolean;
  /** v0.4.46 row 92: the viewers and the other guests hear them. Until then they are backstage. */
  letIn: boolean;
  /** v0.4.46 row 93: what the operator wrote to them, on their page until it is taken away. */
  message?: string | undefined;
  placeholderAssetId?: string | undefined;
  returnConfig: {
    mode: "programMinusSelf" | "producerMix" | "mute";
    includeOtherGuests: boolean;
    gainDb?: number | undefined;
    muted?: boolean | undefined;
  };
}

export interface SnapshotState {
  viewItem: string | null;
  previewItem: string | null;
  itemStates: Record<string, ItemState>;
  visibleOverlays: string[];
  automationHold: boolean;
}

export interface DeprecationRecord {
  command: string;
  resolvedTo: string;
  stateVersionAtTime: number;
}

export interface ManifestIdentity {
  packagePath: string;
  showId: string;
  manifestVersion: string;
}

const SHOW_STATES: readonly ShowState[] = ["UNLOADED", "LOADED", "RUNNING", "STOPPED"];

// ---------------------------------------------------------------------------
// Control plane state — plain data + guard-checked mutators. No version bumps
// happen here (single-bump rule), no I/O, no timers.
// ---------------------------------------------------------------------------

/** How long past the engine's last report the take's start frame is
 * extrapolated: the telemetry's freshness window (ENGINE_TELEMETRY_TTL_MS). */
const START_FRAME_EXTRAPOLATION_MS = 2000;

/** Field name → its canonical JSON (`ControlPlaneState.captureOnAir`). */
export type OnAirCapture = Map<string, string>;

/** The state by its top-level keys at one moment (`ControlPlaneState.captureKeys`). */
export interface StateKeys {
  keys: Map<string, string>;
  pkg: PackageInfo | null;
}

/**
 * What a change touched, as it stood on one side of it: the running order with
 * the scenes and files of the plan, or elements' patches by their keys (null:
 * none), or, of the whole show put back as written, both.
 */
interface EditSide {
  plan?: RundownPlan;
  patches?: ReadonlyArray<readonly [string, ElementPatch | null]>;
}

/** One change `edit.undo` takes back (v0.4.46 rows 30 and 33). */
export interface Edit {
  did: "routine" | "routineOff" | "move" | "skip" | "unskip" | "add" | "story" | "remove" | "restore" | "graphic" | "graphicOff" | "place" | "crop" | "wall" | "effects" | "sound" | "frame" | "chart" | "entrance" | "atEnd" | "opacity" | "show" | "hide" | "element" | "putIn" | "takeOut" | "layers" | "rename" | "scene" | "group" | "slides" | "find" | "transition";
  /** The item it was about; null for the whole order, for a scene and for an element. */
  itemId: string | null;
  /** The element it was about, else null, and the scene it, or the scene itself, was changed in (null: every scene). */
  elementId: string | null;
  sceneId: string | null;
  before: EditSide;
  after: EditSide;
  at: number;
}
/** How many changes can be taken back. */
const EDITS_MAX = 100;
/** A drag is one change: the same thing moved again within this long goes on with it. */
const EDIT_GOES_ON_MS = 1000;

/** A graphic up over every scene (`graphic.show`), until it is taken down or its time is up (v0.4.46 row 34). */
export interface HeldGraphic {
  templateId: string;
  fields: Record<string, unknown>;
  z?: number;
  untilMs?: number;
}

/**
 * SPEC v0.4.44 row 7: the state an on-air command changes and a refusal
 * undoes, each field read as a plain JSON value and written back from one.
 * The load, the unload, the stop and the outputs' starts and stops are not
 * here: they keep their own lanes (`OUTCOME_EXEMPT`), so the package, the
 * outputs and their start claims never need undoing.
 * Control-plane-only state (snapshots, rules, guest links) is not either: no
 * render node can refuse it.
 */
interface OnAirField {
  get: (s: ControlPlaneState) => unknown;
  set: (s: ControlPlaneState, v: never) => void;
  /** A map or a set, read as `[key, value]` entries: undone key by key. */
  keyed?: true;
}
/** What was on the monitors before the T-bar's first move (v0.4.46 row 80). */
export interface BeforeTbar {
  view: { item: string; state: ItemState } | null;
  viewItemStartFrame: number | null;
  viewItemTakenAtMs: number | null;
  previewWas: string | null;
  /** What went into the Preview with it. */
  next: { item: string; state: ItemState } | null;
  /** How long its switch takes. */
  frames: number;
  /** Which guests were in the show (v0.4.46 row 92). */
  doors: Map<string, boolean>;
}

const ON_AIR_FIELDS: Record<string, OnAirField> = {
  showState: { get: (s) => s.showState, set: (s, v: ShowState) => void (s.showState = v) },
  viewItem: { get: (s) => s.viewItem, set: (s, v: string | null) => void (s.viewItem = v) },
  viewItemStartFrame: { get: (s) => s.viewItemStartFrame, set: (s, v: number | null) => void (s.viewItemStartFrame = v) },
  viewItemTakenAtMs: { get: (s) => s.viewItemTakenAtMs, set: (s, v: number | null) => void (s.viewItemTakenAtMs = v) },
  previewItem: { get: (s) => s.previewItem, set: (s, v: string | null) => void (s.previewItem = v) },
  fallbackActive: { get: (s) => s.fallbackActive, set: (s, v: boolean) => void (s.fallbackActive = v) },
  ftbActive: { get: (s) => s.ftbActive, set: (s, v: boolean) => void (s.ftbActive = v) },
  itemStates: { keyed: true, get: (s) => [...s.itemStates], set: (s, v: Array<[string, ItemState]>) => void (s.itemStates = new Map(v)) },
  heldFailures: { keyed: true, get: (s) => [...s.heldFailures], set: (s, v: Array<[string, string]>) => void (s.heldFailures = new Map(v)) },
  sceneStates: { keyed: true, get: (s) => [...s.sceneStates], set: (s, v: Array<[string, SceneState]>) => void (s.sceneStates = new Map(v)) },
  elementOverrides: {
    keyed: true,
    get: (s) => [...s.elementOverrides],
    set: (s, v: Array<[string, Record<string, unknown>]>) => void (s.elementOverrides = new Map(v)),
  },
  elementPatches: {
    keyed: true,
    get: (s) => [...s.elementPatches],
    set: (s, v: Array<[string, ElementPatch]>) => {
      s.elementPatches = new Map(v);
      s.keepByHand(s.keysByHand());
    },
  },
  graphics: {
    keyed: true,
    get: (s) => [...s.graphics],
    set: (s, v: Array<[string, HeldGraphic]>) => void (s.graphics = new Map(v)),
  },
  breakingVisible: { get: (s) => s.breakingVisible, set: (s, v: boolean) => void (s.breakingVisible = v) },
  breakingFields: { get: (s) => s.breakingFields, set: (s, v: ControlPlaneState["breakingFields"]) => void (s.breakingFields = v) },
  visibleOverlays: {
    keyed: true,
    get: (s) => [...s.visibleOverlays].map((id) => [id, true]),
    set: (s, v: Array<[string, true]>) => void (s.visibleOverlays = new Set(v.map(([id]) => id))),
  },
  overlayAnimation: { keyed: true, get: (s) => [...s.overlayAnimation], set: (s, v: Array<[string, string]>) => void (s.overlayAnimation = new Map(v)) },
  tickerSource: { get: (s) => s.tickerSource, set: (s, v: ControlPlaneState["tickerSource"]) => void (s.tickerSource = v) },
  tickerItems: { get: (s) => s.tickerItems, set: (s, v: ControlPlaneState["tickerItems"]) => void (s.tickerItems = v) },
  tickerSkipped: { get: (s) => s.tickerSkipped, set: (s, v: string[]) => void (s.tickerSkipped = v) },
  tickerLook: { get: (s) => s.tickerLook, set: (s, v: TickerLook) => void (s.tickerLook = v) },
  audioBuses: {
    keyed: true,
    get: (s) => [...s.audioBuses],
    set: (s, v: Array<[string, { gainDb?: number; muted: boolean }]>) => void (s.audioBuses = new Map(v)),
  },
  // With the mutes: a mute that was refused leaves it open, and still held.
  heldOpen: { keyed: true, get: (s) => [...s.heldOpen], set: (s, v: Array<[string, HeldOpen]>) => void (s.heldOpen = new Map(v)) },
  libraryLevels: {
    keyed: true,
    get: (s) => [...s.libraryLevels],
    set: (s, v: Array<[string, number]>) => void (s.libraryLevels = new Map(v)),
  },
  ducking: { get: (s) => s.ducking, set: (s, v: ControlPlaneState["ducking"]) => void (s.ducking = v) },
  soundboardPings: { get: (s) => s.soundboardPings, set: (s, v: ControlPlaneState["soundboardPings"]) => void (s.soundboardPings = v) },
  guests: { keyed: true, get: (s) => [...s.guests], set: (s, v: Array<[string, GuestState]>) => void (s.guests = new Map(v)) },
  pages: { keyed: true, get: (s) => [...s.pages], set: (s, v: Array<[string, string]>) => void (s.pages = new Map(v)) },
  seeThroughPages: {
    keyed: true,
    get: (s) => [...s.seeThroughPages].map((id) => [id, true]),
    set: (s, v: Array<[string, true]>) => void (s.seeThroughPages = new Set(v.map(([id]) => id))),
  },
  seeThroughAddresses: { get: (s) => [...s.seeThroughAddresses], set: (s, v: string[]) => void (s.seeThroughAddresses = new Set(v)) },
  inputSettings: {
    keyed: true,
    get: (s) => [...s.inputSettings],
    set: (s, v: Array<[string, InputSetting]>) => void (s.inputSettings = new Map(v)),
  },
  webcam: { get: (s) => s.webcam, set: (s, v: boolean) => void (s.webcam = v) },
  // Without the elements' changes it keeps: those are undone key by key, above.
  rundown: {
    get: (s) => {
      const plan = s.rundownPlan();
      return plan && { ...plan, patches: {} };
    },
    set: (s, v: RundownPlan | null) => void (v && s.setRundownPlan({ ...v, patches: s.rundownPlan()!.patches })),
  },
  automationHold: { get: (s) => s.automationHold, set: (s, v: boolean) => void (s.automationHold = v) },
  markers: { get: (s) => s.markers, set: (s, v: ControlPlaneState["markers"]) => void (s.markers = v) },
  liveCaptions: { get: (s) => s.liveCaptions, set: (s, v: LiveCue[]) => void (s.liveCaptions = v) },
  airings: { get: (s) => s.airings, set: (s, v: Airing[]) => void (s.airings = v) },
  captionsOut: { get: (s) => s.captionsOut, set: (s, v: CaptionsOut) => void (s.captionsOut = v) },
};

/** A web page's own level is kept beside the buses' (v0.4.46 row 45), as a guest's is, by this and the page's id. */
const PAGE_LEVEL = "browser:";
/** The most addresses kept as without their background; the oldest goes first. */
const ADDRESSES_KEPT = 200;

/** A web address as it is kept: a digest, since one may hold a private link. The place on the page is no part of it. */
function addressMark(url: string): string {
  return createHash("sha256").update(url.replace(/#.*$/s, "")).digest("hex").slice(0, 32);
}
/** How far music goes down while somebody speaks, unless the operator chooses otherwise: the render node's own (`under_voice::DEPTH_DB`). */
export const UNDER_VOICE_DB = -14;

export const pageLevelKey = (browserId: string): string => PAGE_LEVEL + browserId;

/** What a hand holds open (v0.4.46 row 52): the connection it is on, and what mutes it again. */
export interface HeldOpen {
  by: string | null;
  command: "audio.bus.set" | "guest.mute";
  payload: Record<string, unknown>;
}
/** What is held open, by a key (`ControlPlaneState.heldOpen`): a bus by its own, a guest by this. */
export const guestOpenKey = (guestId: string): string => `guest.mute:${guestId}`;

export class ControlPlaneState {
  stateVersion = 0;

  showState: ShowState = "UNLOADED";
  pkg: PackageInfo | null = null;
  preflightPassed = false;
  /** Warnings from the last preflight (exit 1); gates show.start per §16.1. */
  preflightWarnings: string[] = [];
  /**
   * SPEC §10.4 item 7, superseded (v0.4.8 row 8): one slot that only
   * preflight writes, one error overwriting another. It is kept, written by
   * preflight alone, for compatibility; the operator-signal lane (`alerts`) is
   * the general surface.
   */
  lastError: string | null = null;
  /**
   * SPEC §10.1.2 (v0.4.8 row 8): the operator-signal lane, a live view the
   * server's evaluator keeps (`alerts.ts`). Never persisted: after a restart
   * it is rebuilt from the state as it then stands.
   */
  alerts: Alert[] = [];
  /** SPEC §10.1.2: R18's fallback flag; false while the audit sink cannot be written. */
  health: { auditSinkOk: boolean } = { auditSinkOk: true };
  /**
   * SPEC v0.4.44 row 2: directives a connected render node did not take
   * (backpressure), since this control plane started. Each one is audited
   * (`render.directiveDropped`), raises the alert of that name, and is
   * healed by a resync of that render node.
   */
  directivesDropped = 0;

  viewItem: string | null = null;
  /**
   * SPEC §5.9.4: the master frame at which `viewItem` went on air — §12.1's
   * `t0`. `null` whenever `viewItem` is `null`.
   *
   * The snapshot said WHAT was on air and not SINCE WHEN, so a reconnecting
   * engine had to guess an origin, and guessed "now": a clip forty seconds in
   * jumped back to zero, on air. The control plane sources this from the
   * engine's last reported `masterClockFrame`, which is at worst one telemetry
   * tick stale — against an outage of arbitrary length, that is the difference
   * between bounded and unbounded error.
   */
  viewItemStartFrame: number | null = null;
  /** Board v2 (2026-12-04): when REC and STREAM went live as the operator
   *  sees them (the engine reported the take recording, the publisher live),
   *  ms since the epoch; null while not live. Kept by `noteOutputs`. */
  recordLiveSinceMs: number | null = null;
  streamLiveSinceMs: number | null = null;
  /**
   * Wall-clock time (`Date.now()`) of the take that put `viewItem` on air: the
   * control plane's own apply point. A resync computes the timed item's
   * remaining time from it (`viewItemEnd`, SPEC v0.4.8 row 3). The engine
   * applies the take a local hop later and airs it at master+1, so the
   * estimate is good to about a frame.
   */
  viewItemTakenAtMs: number | null = null;
  /**
   * The load generation: the `stateVersion` at which `show.load` applied the
   * current package (`commands/show.ts` sets it; a load and an unload reset
   * it). The `show.load` directive is forwarded at that same version, so the
   * engine knows the generation of the load it applied, and a resync compares
   * the two (SPEC v0.4.8 row 5). `null` with no package, or a package loaded
   * outside the command path (a test calling `loadPackage` directly).
   */
  packageLoadStateVersion: number | null = null;
  /**
   * Set by the server (`createControlPlaneServer`): whether a render node is
   * connected, and the highest stateVersion one has applied. `null` where no
   * server runs (dispatch-level tests): then nothing is gated on the engine.
   */
  engineStatus:
    | (() => {
        connected: boolean;
        applied: number | null;
        /** The engine's latest report while fresh (null when stale or absent): its own view of the outputs. */
        outputs?: {
          streamTransportState: string;
          recordTake: RecordTakeLine;
          /** v0.4.42 row 3: the master frame the stream's video PTS count from, once it has one. */
          streamBaseFrame?: number | null;
        } | null;
      })
    | null = null;

  /**
   * The accepted `stream.start` / `record.start` the public output states
   * measure from: its stateVersion and when it was accepted. `null` when the
   * output was not started on this control plane's command path (a restored
   * journal). `seenLive`: the engine reported this start's stream live once.
   */
  streamStart: { version: number; at: number; seenLive: boolean } | null = null;
  /**
   * v0.4.46 row 14: how far behind the audience the commanded stream runs,
   * whole seconds (0: live). Set by the accepted `stream.start`; the status
   * shows it only while the stream is commanded live.
   */
  streamDelaySeconds = 0;
  recordStart: { version: number; at: number } | null = null;
  /** How long an output may stay STARTING before it is shown FAILED. */
  outputStartTimeoutMs = 10_000;
  /**
   * The engine's last `directiveRefused` (2026-12-02): which directive, at
   * which stateVersion, its token and words, and when it arrived. Shown to
   * the operator (status, telemetry) and read by the output views below.
   */
  engineRefusal: { command: string; stateVersion: number; code: ErrorCode; reason: string; at: number } | null = null;
  /** The latest refusal per command, so one command's refusal never hides another's. */
  readonly engineRefusals = new Map<string, { command: string; stateVersion: number; code: ErrorCode; reason: string; at: number }>();

  /** Record an engine refusal (the server, on `directiveRefused`). */
  noteEngineRefusal(r: { command: string; stateVersion: number; code: ErrorCode; reason: string; at: number }): void {
    this.engineRefusal = r;
    this.engineRefusals.set(r.command, r);
  }

  /** The engine's refusal of this start, if it refused this one. */
  private refusalOf(command: string, version: number | undefined): string | null {
    const r = this.engineRefusals.get(command);
    if (r === undefined || version === undefined || r.stateVersion !== version) return null;
    return `the engine refused ${command}: ${r.code}: ${r.reason}`;
  }

  /** The stream as an operator is shown it (see `PublicStreamState`). */
  publicStream(now: number = Date.now()): PublicOutput<PublicStreamState> {
    switch (this.streamState) {
      case "idle":
        return { state: "idle", reason: null };
      case "held":
        return { state: "held", reason: null };
      case "live":
        break;
      default:
        return unreachable(this.streamState);
    }
    // No server (dispatch-level use): nothing reports, the belief is all there is.
    if (this.engineStatus === null) return { state: "live", reason: null };
    const e = this.engineStatus();
    const start = this.streamStart;
    const applied = start === null || (e.applied !== null && e.applied >= start.version);
    const transport = e.connected ? (e.outputs?.streamTransportState ?? null) : null;
    const refused = this.refusalOf("stream.start", start?.version);
    if (refused !== null) return { state: "failed", reason: refused };
    if (applied && transport === "live") {
      if (start !== null) start.seenLive = true;
      return { state: "live", reason: null };
    }
    if (start === null || start.seenLive) return { state: "reconnecting", reason: null };
    if (now - start.at < this.outputStartTimeoutMs) return { state: "starting", reason: null };
    const secs = Math.round(this.outputStartTimeoutMs / 1000);
    const reason = !e.connected
      ? `no engine is connected to publish the stream (stream.start at stateVersion ${start.version}, ${secs} s ago)`
      : !applied
        ? `the engine has not applied stream.start (stateVersion ${start.version}) after ${secs} s; it refused or is stuck (its log says why)`
        : `the engine applied stream.start but its publisher is not live after ${secs} s (transport: ${transport ?? "no fresh report"})`;
    return { state: "failed", reason };
  }

  /** The record as an operator is shown it (see `PublicRecordState`). */
  publicRecord(now: number = Date.now()): PublicOutput<PublicRecordState> {
    switch (this.recordState) {
      case "idle":
        return { state: "idle", reason: null };
      case "recording":
        break;
      default:
        return unreachable(this.recordState);
    }
    if (this.engineStatus === null) return { state: "recording", reason: null };
    const e = this.engineStatus();
    const start = this.recordStart;
    const applied = start === null || (e.applied !== null && e.applied >= start.version);
    const take = e.connected ? (e.outputs?.recordTake ?? null) : null;
    const refused = this.refusalOf("record.start", start?.version);
    if (refused !== null) return { state: "failed", reason: refused };
    if (applied && take?.state === "failed") return { state: "failed", reason: `the engine's take ended: ${take.reason ?? "no reason given"}` };
    if (applied && take?.state === "recording") return { state: "recording", reason: null };
    if (start === null || now - start.at < this.outputStartTimeoutMs) return { state: "starting", reason: null };
    const secs = Math.round(this.outputStartTimeoutMs / 1000);
    const reason = !e.connected
      ? `no engine is connected to record (record.start at stateVersion ${start.version}, ${secs} s ago)`
      : !applied
        ? `the engine has not applied record.start (stateVersion ${start.version}) after ${secs} s; it refused or is stuck (its log says why)`
        : `the engine applied record.start but reports no take recording after ${secs} s (take: ${take?.state ?? "no fresh report"})`;
    return { state: "failed", reason };
  }

  /**
   * Why `show.start` must wait for the engine, or null (2026-12-01, the
   * user's ruling: a control plane that says RUNNING while the engine's
   * clock says STOPPED is a lie the operator would act on). The engine acks
   * `show.load` only once its render loop has synced the package (#245/#248)
   * and applies directives one at a time, so a `show.start` accepted before
   * that ack waited behind it for seconds on a slow machine (CI: 1.3-6.4 s)
   * while the control plane already said RUNNING.
   */
  engineNotLoaded(): { reason: "loading"; message: string } | null {
    if (this.engineStatus === null || this.showState !== "LOADED" || this.packageLoadStateVersion === null) return null;
    const e = this.engineStatus();
    // No render node at all is a designed mode, not this lie: a node that
    // joins later is sent the show's state by its resync, which starts its
    // clock where the show's is (SPEC §5.9.4).
    if (!e.connected) return null;
    if (e.applied === null || e.applied < this.packageLoadStateVersion) {
      return {
        reason: "loading",
        message: `the engine is still loading the show (show.load at stateVersion ${this.packageLoadStateVersion}; the engine has applied ${e.applied ?? "nothing"} so far): start it once the engine has`,
      };
    }
    return null;
  }

  /** The show state an operator is shown: LOADING while a connected engine has not yet applied the load. */
  publicShowState(): ShowState | "LOADING" {
    return this.showState === "LOADED" && this.engineNotLoaded() !== null ? "LOADING" : this.showState;
  }
  /** Last `masterClockFrame` the engine reported, for the field above. */
  lastKnownMasterFrame = 0;
  /** When the engine reported `lastKnownMasterFrame` (ms), and whether its
   * clock had advanced since its report before. */
  lastKnownMasterFrameAtMs: number | null = null;
  masterClockAdvancing = false;

  /** The engine's master clock, as its telemetry reports it. */
  noteMasterFrame(frame: number, nowMs: number): void {
    this.masterClockAdvancing = this.lastKnownMasterFrameAtMs !== null && frame > this.lastKnownMasterFrame;
    this.lastKnownMasterFrame = frame;
    this.lastKnownMasterFrameAtMs = nowMs;
  }

  /**
   * The engine's master frame now, estimated: its last report, advanced by
   * the time since at the house rate while its clock was advancing, for at
   * most the telemetry's freshness window (past it the report is all there
   * is). The take's start frame is this: the last report alone trailed the
   * engine by up to a telemetry interval (1 s), and a resync of a healthy
   * engine sets its start from it, so the item on air jumped forward.
   */
  estimatedMasterFrame(nowMs: number = Date.now()): number {
    const at = this.lastKnownMasterFrameAtMs;
    if (!this.masterClockAdvancing || at === null || this.pkg === null) return this.lastKnownMasterFrame;
    const elapsed = nowMs - at;
    if (elapsed < 0 || elapsed > START_FRAME_EXTRAPOLATION_MS) return this.lastKnownMasterFrame;
    return this.lastKnownMasterFrame + Math.floor((elapsed * this.pkg.houseRate) / 1000);
  }

  /**
   * The frame the show's clock reads now if it kept running: the engine's
   * last report, advanced at the house rate by ALL the wall time since (SPEC
   * §5.9.4, v0.4.16 row 1). `null` unless the show is RUNNING and that clock
   * was advancing.
   *
   * Uncapped, unlike `estimatedMasterFrame()`. That cap (two seconds, the
   * telemetry's freshness window) keeps a take from extrapolating a clock that
   * may have stopped. A restart does not stop the show's clock: the engine's
   * clock is wall time since its epoch, and the dead engine's last report
   * still names where that epoch was. The failover drill's outage (1.7–2.7 s
   * to the resync, on a report up to 1 s old) runs past the window, so a
   * capped estimate would put the resumed clock up to about 50 frames behind.
   */
  continuedMasterFrame(nowMs: number = Date.now()): number | null {
    const at = this.lastKnownMasterFrameAtMs;
    if (this.showState !== "RUNNING" || !this.masterClockAdvancing || at === null || this.pkg === null) return null;
    const elapsed = Math.max(0, nowMs - at);
    return this.lastKnownMasterFrame + Math.floor((elapsed * this.pkg.houseRate) / 1000);
  }
  previewItem: string | null = null;
  /**
   * v0.4.46 row 4: the Preview item whose clip the operator set running
   * (`preview.play`). A clip staged on the Preview waits on its first frame;
   * staging any item again cues it afresh, so this names the item it was
   * played for and reads false once another is staged.
   */
  previewPlayingItem: string | null = null;
  /**
   * v0.4.46 row 9: the take the operator's hand holds on the T-bar: the item
   * it brings in and how far, 0 to 1. Null when no take is in the hand: any
   * other take, a cut, a recall, a load or an unload lets it go, and so does
   * a resync (the engine then shows the View's item whole).
   */
  tbar: { item: string; position: number } | null = null;
  /** v0.4.46 row 80: what the bar's first move changed, for a bar that is let go early. */
  private beforeTbar: BeforeTbar | null = null;
  /** The items takes have taken off the View, and when no transition can show each any more: a take may come in on the one before. */
  private leaving = new Map<string, number>();
  /**
   * v0.4.46 row 11: talkback. The operator's microphone talks to `guestId`,
   * or to every guest when null, off the air. `by` is the connection that
   * began it: when that connection closes, the talk ends (a board that goes
   * away cannot leave the mic off the air). Null when no one is talking. A
   * resync ends it: the engine turns talkback off on a resync.
   */
  talkback: { guestId: string | null; by: string | null } | null = null;
  /**
   * v0.4.46 row 52: what a hand holds open that was muted, by its key
   * (`openKey`), and the connection the hand is on. When that connection goes,
   * or this process does, it is muted again: a lost release leaves no
   * microphone open.
   */
  heldOpen = new Map<string, HeldOpen>();
  fallbackActive = false;
  /** SPEC §7.16 (v0.4.20 row 1): the View faded to black (`view.ftb`). */
  ftbActive = false;

  itemStates = new Map<string, ItemState>();
  /** itemRef → the engine's words for a clip that failed on air, held. */
  heldFailures = new Map<string, string>();
  sceneStates = new Map<string, SceneState>();
  elementOverrides = new Map<string, Record<string, unknown>>();
  /**
   * SPEC v0.4.44 row 5: what `element.toggle` and `element.set` changed, by
   * element id, until the next load or unload. Sent whole in every
   * `show.resync` and journaled, so a restarted engine and an adopting
   * control plane air the same picture.
   */
  elementPatches = new Map<string, ElementPatch>();
  graphics = new Map<string, HeldGraphic>();
  breakingVisible = false;
  breakingFields: { headline: string; subhead?: string; untilMs?: number } | null = null;
  visibleOverlays = new Set<string>();
  /** overlay id → the animation phase of its most recent show/hide command. It
   *  is command-moment state, not a live clock: a shown overlay reports "enter"
   *  until further notice, a hidden one is simply absent from the snapshot's
   *  `overlays[]` (which derives from `visibleOverlays`). */
  overlayAnimation = new Map<string, string>();

  tickerSource: TickerSource = "manual";
  /** The operator's lines, in their order. `expiresAtMs` is the control
   * plane's own (acceptance + ttlSec): the engine never sees a TTL (review4
   * step 2). */
  tickerItems: TickerItem[] = [];
  /** v0.4.46 row 71: what the feeds say, what of it the operator left out, and
   * how the ticker goes. Of the show it was set for (`tickerShow`): another
   * one starts as it is written. */
  tickerNews: TickerNews[] = [];
  tickerSkipped: string[] = [];
  tickerLook: TickerLook = { paused: false, way: "scroll" };
  tickerShow: string | null = null;

  audioBuses = new Map<string, { gainDb?: number; muted: boolean }>();
  /** v0.4.46 row 17: the library's own level in each item that sets one
   *  (`audio.sceneLevel.set`), item id to dB. A load clears them. */
  libraryLevels = new Map<string, number>();
  /** v0.4.46 row 21: the show's planned length the operator set
   *  (`show.length.set`), over the manifest's; null: the manifest's. A load
   *  clears it. */
  showLength: number | null = null;
  /** Music down by the operator's hand; and, by itself, while somebody speaks
   *  (v0.4.46 row 55: 0 never), which holds for the next show too. */
  ducking = { enabled: false, depthDb: -6, attackMs: 10, releaseMs: 250, underVoiceDb: UNDER_VOICE_DB };
  soundboardPings: Array<{ playbackId: string; assetId: string; gainDb?: number | undefined }> = [];
  guests = new Map<string, GuestState>();
  /**
   * v0.4.46 row 28: the open web pages, `browserId` to where the page is: the
   * address opened, then wherever its links have led (`notePages`). A page
   * stays open across a load of a show that has it, as the engine keeps it.
   */
  pages = new Map<string, string>();
  /** The address each was opened at, for `seePageThrough`: a site may have sent it on. */
  private asked = new Map<string, string>();
  /** v0.4.46 row 88: the open pages shown without their background. */
  seeThroughPages = new Set<string>();
  /**
   * The addresses the operator wants shown so whenever they are opened, in any
   * show (`addressMark`), the last one pressed last. This Mac's, as its
   * cameras are: another show keeps them, and so does a restart.
   */
  seeThroughAddresses = new Set<string>();
  /**
   * v0.4.46 row 39: the device the operator gave each input (`mic`,
   * `camera:<id>`), and whether its picture is mirrored. This Mac's, not the
   * show's: another show keeps them, and so does a restart.
   */
  inputSettings = new Map<string, InputSetting>();
  /**
   * v0.4.46 row 51: whether the show is a camera in other programs. This
   * Mac's too: it stays on, or off, until the operator says otherwise.
   */
  webcam = false;
  /** This Mac's cameras and microphones, as the render node last said. Never journaled. */
  private devices: Pick<DevicesFrame, "cameras" | "microphones" | "inputs" | "webcam"> = { cameras: [], microphones: [], inputs: [], webcam: { state: "off" } };
  /**
   * v0.4.46 row 30: the operator's running orders, by show id, for each show
   * they changed. Journaled and read back at every start, so a show opens as
   * it was left; the package itself is never written.
   */
  rundownPlans = new Map<string, RundownPlan>();
  /** v0.4.46 row 72: the routines that run, and the one being watched. Of this run. */
  readonly routineDesk = emptyDesk();
  /** The loaded package's items as it has them; `pkg.items` holds them as the operator does. */
  private writtenItems: Map<string, PackageItem> = new Map();
  /** And its scenes, elements and assets, to which a file put into the show (row 36) adds its own. */
  private written: Declarations = { scenes: new Map(), elements: new Map(), assets: new Map(), browsers: new Map() };
  /** v0.4.46 row 36: where the shows' own media folders are; null when this control plane keeps none. */
  mediaRoot: string | null = null;
  /** How far the render node has each file of the show, by id, as it last said. Never journaled. */
  private mediaReports: ReadonlyMap<string, MediaReport> = new Map();
  /** v0.4.46 row 62: which picture each slideshow is at that is on the View or in the Preview. */
  private slidesAt: readonly SlidesReport[] = [];

  /** v0.4.46 row 84: which clips are on the View, and since when. */
  private clipsOnAir: readonly ClipReport[] = [];
  /** What can be undone and redone (`edit.undo`, `edit.redo`), the latest last. Of this run. */
  private undoList: Edit[] = [];
  private redoList: Edit[] = [];
  /**
   * Guest links (SPEC §9.6.1, §10.7 item 1; `guest-links.ts`): the signing
   * secret and the ledger. Never persisted or snapshotted: links die with
   * the run.
   */
  readonly guestLinks = new GuestLinks();

  automationHold = false;
  automationRules = new Map<string, boolean>();

  snapshots = new Map<string, SnapshotState>();
  markers: Array<{ name: string; timecode?: string | undefined }> = [];
  /**
   * The live caption sidecar's cues (SPEC §10.6, v0.4.42 row 3): each
   * `caption.cue` accepted while a stream is active, stamped with the
   * estimated master frame. Per show (a load or unload empties it); not
   * journaled, so a restarted control plane serves the cues since its start.
   */
  liveCaptions: LiveCue[] = [];

  /** v0.4.46 row 83: whether the captions go out in the stream. The operator's, of no show. */
  captionsOut: CaptionsOut = { on: false, at: "foot", hear: false };
  /** How it is with what writes down what is said, as the render node says (v0.4.46 row 85). */
  hears: HeardFrame["hears"] = "off";
  /** Whether it is news. */
  noteHears(hears: HeardFrame["hears"]): boolean {
    const news = hears !== this.hears;
    this.hears = hears;
    return news;
  }
  private readonly captioner = new Captioner();

  /**
   * Words the render node heard: the captions that are whole with them. None
   * while there is nothing for one to be beside, neither a take nor a stream.
   */
  captionsHeard(frame: HeardFrame): SaidCue[] {
    if (!this.captionsOut.hear || this.showState !== "RUNNING") {
      this.captioner.forget();
      return [];
    }
    const over = frame.pause || frame.hears !== "on";
    const whole = this.captioner.hear(frame.words, over, this.pkg?.houseRate ?? 30);
    return this.outputsActive() ? whole : [];
  }
  /** What the operator dumped, of this show. */
  private dumped: Stretch[] = [];

  /**
   * DUMP: what was said in what the delay held is in no caption, not even in
   * one that is heard of later. A second more on each side, for this is the
   * control plane's estimate of the engine's frame.
   */
  dumpCaptions(): void {
    const fps = this.pkg?.houseRate ?? 30;
    const now = this.estimatedMasterFrame();
    this.dumped = [...this.dumped, [now - (this.streamDelaySeconds + 1) * fps, now + fps] as const].slice(-DUMPED_MAX);
    this.liveCaptions = this.liveCaptions.filter((c) => !this.wasDumped(c));
  }

  private wasDumped(cue: LiveCue): boolean {
    return this.dumped.some((d) => saidIn(cue, d, this.pkg?.houseRate ?? 30));
  }

  /** A caption, for the live file while a stream runs; when it was said, or now. */
  captionSaid(said: Omit<LiveCue, "frame">): void {
    if (streamActive(this.streamState)) this.addLiveCaption({ frame: said.words?.[0]?.frame ?? this.estimatedMasterFrame(), ...said });
  }

  addLiveCaption(cue: LiveCue): void {
    if (this.wasDumped(cue)) return;
    if (this.liveCaptions.length >= LIVE_CUES_MAX) this.liveCaptions.shift();
    this.liveCaptions.push(cue);
  }

  /**
   * The live caption sidecar as WebVTT, timed from the stream's first frame,
   * or `null` while no stream reports one (no engine, a stale report, no
   * stream session, or none of its frames encoded yet).
   */
  /**
   * The show's airing log (v0.4.42 row 4): each change of what is on the
   * View, for the package's item captions.
   */
  airings: Airing[] = [];

  noteAiring(item: string | null, start: number, from: number): void {
    pushAiring(this.airings, item, start, from);
  }

  /** The package cues that aired up to now (the estimated master frame). */
  airedPackageCues(): LiveCue[] {
    if (this.pkg === null) return [];
    const captions = new Map<string, ItemCaptions>();
    for (const [id, item] of this.pkg.items) {
      if (item.captions !== undefined && item.captions.length > 0) {
        captions.set(id, { cues: item.captions, itemDurationFrames: item.durationFrames });
      }
    }
    return packageCues(this.airings, captions, this.pkg.houseRate, this.estimatedMasterFrame()).filter((c) => !this.wasDumped(c));
  }

  liveCaptionsVtt(): string | null {
    const base = this.engineStatus?.()?.outputs?.streamBaseFrame ?? null;
    if (base === null || this.pkg === null) return null;
    return renderVtt([...this.liveCaptions, ...this.airedPackageCues()], base, this.pkg.houseRate);
  }

  recordState: RecordState = "idle";
  streamState: StreamState = "idle";

  /** Deprecation warnings to surface on the next telemetry tick. */
  pendingDeprecations: DeprecationRecord[] = [];

  /** Set when polling listeners need a nudge; cleared by the dispatcher. */
  changed = false;

  // -- cheap shared helpers ---------------------------------------------------

  bump(): number {
    this.stateVersion += 1;
    this.changed = true;
    return this.stateVersion;
  }

  noteDeprecation(command: string, resolvedTo: string): void {
    this.pendingDeprecations.push({ command, resolvedTo, stateVersionAtTime: this.stateVersion });
  }

  drainDeprecations(): DeprecationRecord[] {
    const out = this.pendingDeprecations;
    this.pendingDeprecations = [];
    return out;
  }

  /** An output is active while it is live, recording, or `held` (D3: held is output-active). */
  outputsActive(): boolean {
    return this.recordState === "recording" || streamActive(this.streamState);
  }

  requirePackage(): PackageInfo {
    if (!this.pkg) throw new CpError("E_FORBIDDEN_STATE", "no show package loaded");
    return this.pkg;
  }

  requireItem(itemRef: string): PackageItem {
    const item = this.requirePackage().items.get(itemRef);
    if (!item) throw new CpError("E_NOT_FOUND", `no such item: ${itemRef}`);
    return item;
  }

  requireElement(elementId: string): void {
    if (!this.requirePackage().elements.has(elementId)) {
      throw new CpError("E_NOT_FOUND", `no such element: ${elementId}`);
    }
  }

  /**
   * SPEC v0.4.44 row 5: whether element `elementId` is visible now, as
   * `element.toggle` or `element.set` left it, else as declared. In scene
   * `sceneId` (v0.4.46 row 22): the scene's own change first, then the change
   * to every element with the id, then the scene's declaration.
   */
  elementVisible(elementId: string, sceneId?: string): boolean {
    const pkg = this.requirePackage();
    if (sceneId === undefined) {
      return this.elementPatches.get(elementId)?.visible ?? pkg.elements.get(elementId)?.visible ?? true;
    }
    return (
      this.elementPatches.get(scenePatchKey(sceneId, elementId))?.visible ??
      this.elementPatches.get(elementId)?.visible ??
      pkg.scenes.get(sceneId)?.elements.find((e) => e.id === elementId)?.visible ??
      true
    );
  }

  /** What is taken out of the background of element `elementId`, whether or not it is on: as `elementVisible` finds its own. */
  chromaKeyOf(elementId: string, sceneId?: string): ChromaKey | undefined {
    const scenes = this.requirePackage().scenes;
    const as = (sc: { elements: PackageElement[] } | undefined) => sc?.elements.find((e) => e.id === elementId)?.chromaKey;
    const own = sceneId === undefined ? undefined : this.elementPatches.get(scenePatchKey(sceneId, elementId))?.chromaKey;
    const written = sceneId === undefined ? [...scenes.values()].map(as).find((k) => k !== undefined) : as(scenes.get(sceneId));
    return own ?? this.elementPatches.get(elementId)?.chromaKey ?? written;
  }

  /** How element `elementId` comes and goes, found in the same way. */
  entranceOf(elementId: string, sceneId?: string): Entrance {
    const pkg = this.requirePackage();
    const own = sceneId === undefined ? undefined : this.elementPatches.get(scenePatchKey(sceneId, elementId))?.entrance;
    const scenes = sceneId === undefined ? [...pkg.scenes.values()] : [pkg.scenes.get(sceneId)];
    const written = scenes.flatMap((sc) => sc?.elements ?? []).find((e) => e.id === elementId);
    return own ?? this.elementPatches.get(elementId)?.entrance ?? entranceAs(written, pkg.houseRate);
  }

  /**
   * SPEC v0.4.44 row 5: lay `patch` over what element `elementId` already has
   * changed. In scene `sceneId` only (v0.4.46 row 22), keyed by
   * `scenePatchKey`; or, with no scene, in every scene and overlay, where it
   * is the last word on what it changes: each scene's own change gives way
   * field by field, and one left changing nothing is dropped.
   */
  patchElement(elementId: string, patch: ElementPatch, sceneId?: string): void {
    this.layPatch(elementId, patch, sceneId);
    if (patch.atEnd !== undefined) this.layPlan();
  }

  private layPatch(elementId: string, patch: ElementPatch, sceneId?: string): void {
    if (sceneId !== undefined) {
      const key = scenePatchKey(sceneId, elementId);
      this.elementPatches.set(key, laidOver(this.elementPatches.get(key), patch));
      return;
    }
    const suffix = `/${elementId}`;
    for (const [key, own] of [...this.elementPatches]) {
      if (!key.endsWith(suffix)) continue;
      const kept = leftOf(own, (field, part) => (part === undefined ? field in patch : part in (patch[field] as object | undefined ?? {})));
      if (Object.keys(kept).length === 0) this.elementPatches.delete(key);
      else this.elementPatches.set(key, kept);
    }
    this.elementPatches.set(elementId, laidOver(this.elementPatches.get(elementId), patch));
  }

  /**
   * The engine's word on where the open pages are now: their links move them.
   * Only a page this control plane has open; whether anything changed. No
   * version bump, as `noteMasterFrame`'s.
   */
  notePages(lines: readonly { browserId: string; url: string }[]): boolean {
    let changed = false;
    for (const { browserId, url } of lines) {
      if (!this.pages.has(browserId) || !isPageAddress(url) || this.pages.get(browserId) === url) continue;
      this.pages.set(browserId, url);
      changed = true;
    }
    return changed;
  }

  /** Open an address in a page: whether it is without its background, as the operator last had that address. */
  openPage(browserId: string, url: string): boolean {
    this.pages.set(browserId, url);
    this.asked.set(browserId, url);
    const clear = url !== SCREEN && this.seeThroughAddresses.has(addressMark(url));
    if (clear) this.seeThroughPages.add(browserId);
    else this.seeThroughPages.delete(browserId);
    return clear;
  }

  /** The open page is shown without its background, or with it; and so the next time, when the operator says so. */
  seePageThrough(browserId: string, clear: boolean, byHand: boolean): void {
    if (clear) this.seeThroughPages.add(browserId);
    else this.seeThroughPages.delete(browserId);
    if (!byHand) return;
    for (const url of [this.asked.get(browserId), this.pages.get(browserId)]) {
      if (url === undefined) continue;
      this.seeThroughAddresses.delete(addressMark(url));
      if (clear) this.seeThroughAddresses.add(addressMark(url));
    }
    this.seeThroughAddresses = new Set([...this.seeThroughAddresses].slice(-ADDRESSES_KEPT));
  }

  /** Whether the show has the web page, or it is open: it stays open when it is taken out of its scene. */
  hasPage(browserId: string): boolean {
    return this.pages.has(browserId) || this.pkg?.browsers?.has(browserId) === true;
  }

  /**
   * The cameras, or the guests, that the show's scenes have, and those they
   * had as written: one taken out of its only scene can be put back. Read off
   * the scenes' own elements, as `sourcesOf` reads them: the element index
   * keeps one entry per id and no live source.
   */
  private sourcesInShow(kind: "camera" | "guest"): string[] {
    const key = `${kind}Id` as const;
    const scenes = [...this.written.scenes.values(), ...(this.pkg?.scenes.values() ?? [])];
    return [...new Set(scenes.flatMap((sc) => sc.elements.flatMap((e) => (e.kind === kind && e[key] ? [e[key]] : []))))];
  }

  /** A load keeps the pages the new show has and forgets the rest, as the engine does. */
  private keepPagesInShow(): void {
    this.closePages((id) => this.pkg?.browsers?.has(id) === true);
  }

  /** Close every page `keep` does not want. A page's own level (v0.4.46 row 45) goes with it. */
  closePages(keep: (browserId: string) => boolean): void {
    for (const id of [...this.pages.keys()]) if (!keep(id)) this.pages.delete(id);
    for (const id of [...this.seeThroughPages]) if (!this.pages.has(id)) this.seeThroughPages.delete(id);
    for (const id of [...this.asked.keys()]) if (!this.pages.has(id)) this.asked.delete(id);
    for (const key of [...this.audioBuses.keys()]) {
      if (key.startsWith(PAGE_LEVEL) && !this.pages.has(key.slice(PAGE_LEVEL.length))) this.audioBuses.delete(key);
    }
  }

  /** The open pages' own levels, for a resync: one it does not name is at 0 dB. */
  private pageLevels(): Record<string, { gainDb?: number; muted: boolean }> {
    const own = [...this.audioBuses].filter(([key]) => key.startsWith(PAGE_LEVEL));
    return Object.fromEntries(own.map(([key, level]) => [key.slice(PAGE_LEVEL.length), level]));
  }

  /**
   * SPEC v0.4.46 row 23: scene `sceneId`'s elements as they air in it, top
   * first (z high to low; at the same z, the later declared, which draws
   * over). Empty for a scene the show does not have.
   */
  sceneElementsView(sceneId: string): SceneElementView[] {
    const elements = this.pkg?.scenes.get(sceneId)?.elements ?? [];
    const groups = groupsOf(elements);
    return elements
      .map((e, i) => ({ e, i }))
      .sort((a, b) => (b.e.z ?? 0) - (a.e.z ?? 0) || b.i - a.i)
      .map(({ e }) => {
        const all = this.elementPatches.get(e.id) ?? {};
        const own = this.elementPatches.get(scenePatchKey(sceneId, e.id)) ?? {};
        const plays = hasSound(e, this.pkg!.assets);
        const declared = {
          visible: e.visible ?? true,
          opacity: e.opacity ?? 1,
          box: boxOf(e.transform),
          crop: cropOf(e.transform?.crop),
          wall: wallOf(e.chromaKey),
          effects: whatIsSet(e.effects),
          sound: plays ? { gainDb: e.audio?.gainDb ?? 0, muted: e.audio?.muted ?? false } : null,
          frame: frameOf(e),
          chart: chartOf(e),
          entrance: entranceAs(e, this.pkg!.houseRate),
          atEnd: hasAnEnd(e, this.pkg!) ? (e.atEnd ?? "stay") : null,
        };
        const transform = own.transform ?? all.transform;
        const source: SceneElementView["source"] = e.cameraId !== undefined
          ? { kind: "camera", id: e.cameraId }
          : e.guestId !== undefined
            ? { kind: "guest", id: e.guestId }
            : e.browserId !== undefined
              ? { kind: "browser", id: e.browserId }
              : e.assetId !== undefined
                ? { kind: "asset", id: e.assetId }
                : e.templateId !== undefined
                  ? { kind: "template", id: e.templateId }
                  : e.sceneRef !== undefined
                    ? { kind: "scene", id: e.sceneRef }
                    : null;
        return {
          id: e.id,
          kind: e.kind,
          source,
          group: groups.get(e.id) ?? null,
          visible: own.visible ?? all.visible ?? declared.visible,
          opacity: own.opacity ?? all.opacity ?? declared.opacity,
          box: transform !== undefined ? boxOf(transform) : declared.box,
          crop: cropOf(own.crop ?? all.crop ?? e.transform?.crop),
          wall: wallOf(own.chromaKey ?? all.chromaKey ?? e.chromaKey),
          effects: whatIsSet({ ...e.effects, ...all.effects, ...own.effects }),
          sound: declared.sound && {
            gainDb: own.audio?.gainDb ?? all.audio?.gainDb ?? declared.sound.gainDb,
            muted: own.audio?.muted ?? all.audio?.muted ?? declared.sound.muted,
          },
          frame: frameOf(e, all.frame, own.frame),
          chart: chartOf(e, all.chart, own.chart),
          entrance: own.entrance ?? all.entrance ?? declared.entrance,
          atEnd: declared.atEnd && (own.atEnd ?? all.atEnd ?? declared.atEnd),
          boxFixed: e.boxFixed ?? BOX_FIXED_KINDS.has(e.kind),
          slides: this.slidesView(e),
          declared,
          changedHere: Object.keys(own),
          changedEverywhere: Object.keys(all),
        };
      });
  }

  /** How the slideshow `e` goes, and its pictures; null for what is none. */
  private slidesView(e: PackageElement): SceneElementView["slides"] {
    if (e.kind !== "slideshow" || !e.slides) return null;
    const { assetIds, ...way } = { ...PLAIN_SLIDES, ...e.slides };
    const [there, files, away] = [this.pictures(), this.files(), this.away()];
    const picture = (id: string) => {
      const f = files.find((f) => f.id === id) ?? away.find((f) => f.id === id);
      const own = this.pkg!.assets.get(id) ?? id;
      const put = files.find((f) => f.id === id) ?? this.rundownPlan()?.found.find((f) => f.id === id);
      return {
        id,
        name: f?.name ?? there.find((p) => p.id === id)?.name ?? basename(own),
        state: f?.state ?? ("ready" as const),
        path: put ? join(this.mediaFolder() ?? "", put.file) : join(this.pkg!.packagePath, own),
      };
    };
    return { ...way, pictures: assetIds.map(picture) };
  }

  /**
   * Whether a change to the sound of `elementId`, in scene `scope` or in every
   * one, is a video's (v0.4.46 row 67). One that would reach a camera, a guest
   * or a page of the same name is not: it is not to open anybody's microphone.
   */
  playsSound(elementId: string, scope?: string): boolean {
    const pkg = this.requirePackage();
    const of = scope === undefined ? [...[...pkg.scenes.values()].map((s) => s.elements), ...(pkg.overlayElements?.values() ?? [])] : [pkg.scenes.get(scope)?.elements ?? []];
    const named = of.flat().filter((e) => e.id === elementId);
    return named.some((e) => hasSound(e, pkg.assets)) && !named.some((e) => ["camera", "guest", "browser"].includes(e.kind));
  }

  /** Whether every element with this id, or the one scene `scope` has, is a video that ends (v0.4.46 row 84). */
  isClip(elementId: string, scope?: string): boolean {
    const pkg = this.requirePackage();
    const of = scope === undefined ? [...[...pkg.scenes.values()].map((s) => s.elements), ...(pkg.overlayElements?.values() ?? [])] : [pkg.scenes.get(scope)?.elements ?? []];
    const named = of.flat().filter((e) => e.id === elementId);
    return named.length > 0 && named.every((e) => hasAnEnd(e, pkg));
  }

  /** What an element of the show is, or the one scene `scope` has. */
  kindOf(elementId: string, scope?: string): string | undefined {
    const pkg = this.requirePackage();
    const e = scope === undefined ? pkg.elements.get(elementId) : pkg.scenes.get(scope)?.elements.find((e) => e.id === elementId);
    return e?.kind;
  }

  /**
   * The pictures of a slideshow the operator takes on or back: one that is on
   * the View or in the Preview, by itself, in a scene there or over it. Any
   * other is refused: it begins anew when it comes on.
   */
  slidesShown(elementId: string, scope?: string): string[] {
    if (this.kindOf(elementId, scope) !== "slideshow") throw new CpError("E_BAD_PAYLOAD", `element ${elementId} is not a slideshow`);
    const inPreview = this.previewItem === null ? undefined : this.pkg!.items.get(this.previewItem)?.sceneRef;
    const scenes = [...this.scenesOnAir(this.look), ...(inPreview ? scenesIn(this.look, inPreview) : [])].filter((id) => scope === undefined || id === scope);
    const seen = scenes.flatMap((id) => this.look(id) ?? []);
    if (scope === undefined) seen.push(...[...this.visibleOverlays].flatMap((id) => this.pkg!.overlayElements?.get(id) ?? []));
    const shown = seen.filter((e) => e.id === elementId && e.slides);
    if (shown.length === 0) throw new CpError("E_FORBIDDEN_STATE", `slideshow ${elementId} is neither on the View nor in the Preview`);
    return shown.flatMap((e) => e.slides!.assetIds);
  }

  /** SPEC v0.4.46 row 22: whether scene `sceneId` declares element `elementId`. */
  sceneDeclares(sceneId: string, elementId: string): boolean {
    return this.requirePackage().scenes.get(sceneId)?.elements.some((e) => e.id === elementId) ?? false;
  }

  requireOverlay(overlayId: string): void {
    if (!this.requirePackage().overlays.has(overlayId)) {
      throw new CpError("E_NOT_FOUND", `no such overlay: ${overlayId}`);
    }
  }

  // -- Section 17.3 item transitions ------------------------------------------
  // Reads of the transition table below must hold before any write happens.

  itemStateOf(itemRef: string): ItemState {
    return this.itemStates.get(itemRef) ?? "READY";
  }

  /**
   * PROPOSAL (operator-shell draft, finding 1): the loaded show as an
   * operator surface draws it: the rundown's items in manifest order with
   * their §17.1 states, the elements and overlays, and the buses. `rundown`
   * and `elements` are null with no package loaded.
   */
  showStateView(): Record<string, unknown> {
    const pkg = this.pkg;
    const plan = this.rundownPlan();
    const edit = (e: Edit | undefined) => (e ? { did: e.did, itemId: e.itemId, elementId: e.elementId, sceneId: e.sceneId } : null);
    return {
      stateVersion: this.stateVersion,
      showState: this.publicShowState(),
      package: pkg
        ? { path: pkg.packagePath, showId: pkg.showId, houseRate: pkg.houseRate, manifestVersion: pkg.manifestVersion }
        : null,
      viewItem: this.viewItem,
      previewItem: this.previewItem,
      previewPlaying: this.previewPlaying(),
      // v0.4.46 row 9: the take in the hand on the T-bar, if any.
      tbar: this.tbar,
      rundown: pkg
        ? {
            id: [...pkg.sequences][0] ?? null,
            // v0.4.46 row 21: the show's planned length, the operator's
            // (show.length.set) over the manifest's; null without either.
            lengthFrames: this.showLength ?? pkg.lengthFrames ?? null,
            // v0.4.46 row 30: the running order differs from the show as
            // written, and what `edit.undo` and `edit.redo` would do.
            changed: !samePlan(plan!, asWritten(this.writtenItems, plan!)),
            undo: edit(this.nextEdit("undo")),
            redo: edit(this.nextEdit("redo")),
            items: [...pkg.items.values()].map((i) => ({
              id: i.id,
              skipped: plan?.skipped.includes(i.id) ?? false,
              added: plan?.added.some((a) => a.id === i.id) ?? false,
              kind: i.kind,
              durationFrames: i.durationFrames ?? null,
              // v0.4.46 row 21: a live item's planned length, for the lane.
              plannedFrames: i.plannedFrames ?? null,
              autoFollow: i.autoFollow ?? false,
              // Board v2: the scene the item plays, by its id.
              sceneRef: i.sceneRef ?? null,
              // v0.4.46 row 4: the item plays a clip, so on the Preview it
              // waits on its first frame and `preview.play` runs it.
              clip: this.playsClip(i),
              state: this.itemStateOf(i.id),
              // The engine's words for a clip that failed on air and is held
              // (the View keeps its last frame); null otherwise.
              heldFailure: this.heldFailures.get(i.id) ?? null,
              // v0.4.46 row 10: how the scene comes on air when no switch is
              // pressed for it: its pairs (by the on-air item), else its own.
              transitionIn: i.transitionIn ?? null,
              transitionFrom: i.transitionFrom ?? null,
              // v0.4.46 row 36: the file put into the show that it plays, and
              // whether it can be shown yet.
              media: this.mediaOf(i),
              // v0.4.46 row 34: the graphics that come in with it.
              graphics: (plan?.graphics ?? []).filter((g) => g.itemId === i.id).map(({ templateId, fields, seconds }) => ({ templateId, fields, seconds })),
            })),
          }
        : null,
      elements: pkg ? [...pkg.elements.values()].map((e) => ({ id: e.id, kind: e.kind })) : null,
      // The package's graphic templates and what is on air from them, so a
      // shell can offer a lower third per template (sprint E, AC-16 item 6).
      templates: pkg
        ? [...(pkg.templateKinds ?? new Map<string, string>())].map(([id, kind]) => ({
            id,
            kind,
            fields: pkg.templateFields?.get(id) ?? [],
          }))
        : null,
      graphics: [...this.graphics].map(([elementId, g]) => ({ elementId, templateId: g.templateId, fields: g.fields })),
      breakingVisible: this.breakingVisible,
      breakingFields: this.breakingFields && { headline: this.breakingFields.headline, ...(this.breakingFields.subhead === undefined ? {} : { subhead: this.breakingFields.subhead }) },
      ftbActive: this.ftbActive,
      // v0.4.46 row 72: the routines, each with where it is while it runs.
      routines: pkg
        ? {
            list: plan!.routines.map((r) => ({ ...r, now: this.routineDesk.running.get(r.id) ?? null, stopped: this.routineDesk.stopped.get(r.id) ?? null })),
            watching: this.routineDesk.watching,
            held: this.automationHold,
          }
        : null,
      // v0.4.46 row 71: what the ticker says and how it goes.
      ticker: pkg?.tickerExists ? { ...tickerView(this), ...this.tickerInShow() } : null,
      overlays: pkg ? [...pkg.overlays] : null,
      visibleOverlays: Array.from(this.visibleOverlays),
      // An operator surface's sound pads and guest controls (the goal of
      // 2026-12-18: the operator runs the show from the app): the audio
      // assets in manifest order, and every guest a scene or overlay names.
      sounds: pkg ? (pkg.sounds ?? []) : null,
      // Board v3 (the goal of 2026-12-19: operating by intuition): each
      // scene by its own name, in manifest order, so a scene is offered by
      // what it shows rather than by its item's id; and the package's
      // transition presets, so the transition switches carry their lengths.
      // v0.4.46 row 23: each scene's elements as they air in it, for the
      // board's inspector.
      scenes: pkg ? [...pkg.scenes].map(([id, sc]) => ({ id, name: sc.name ?? null, elements: this.sceneElementsView(id) })) : null,
      transitions: pkg
        ? [...pkg.transitionPresets].map(([id, t]) => ({
            id,
            kind: typeof t.kind === "string" ? t.kind : null,
            durationFrames: typeof t.durationFrames === "number" ? t.durationFrames : null,
          }))
        : null,
      // v0.4.46 row 61: the transition keys, each with the way it goes now,
      // and the pictures of the show a wipe can go by.
      switches: pkg ? this.switches() : null,
      // Row 62: which picture each slideshow is at that is on the View or in
      // the Preview, as the render node says.
      slides: this.slidesAt.map(({ on, sceneId, elementId, assetId }) => ({ on, sceneId: sceneId ?? null, elementId, assetId: assetId ?? null })),
      // Row 84: since which master frame each clip on the View plays, and how
      // many house frames it lasts, as the render node says.
      clips: this.clipsOnAir.map(({ sceneId, ...c }) => ({ sceneId: sceneId ?? null, ...c })),
      pictures: pkg ? this.pictures() : null,
      // v0.4.46 row 37: a guest who is connected stays in the list when the
      // last scene that shows them is changed, and a page that is open too:
      // each can be put back in a scene, or let go.
      guestIds: pkg ? [...new Set([...this.sourcesInShow("guest"), ...this.guests.keys()])] : null,
      cameraIds: pkg ? this.sourcesInShow("camera") : null,
      // v0.4.46 row 36: the files put into the show, by the names they were
      // given, and where a board on this Mac puts one.
      files: pkg ? this.files() : null,
      // v0.4.46 row 64: all there is to put into a scene, for the library.
      media: pkg ? this.mediaView() : null,
      // v0.4.46 row 44: the files the show was opened without.
      missing: pkg ? this.missingFiles() : null,
      warnings: pkg ? this.startWarnings() : null,
      mediaFolder: this.mediaFolder(),
      // v0.4.46 row 28: the web pages the show has, each with the address it
      // is given to start from, if any.
      browsers: pkg ? [...new Set([...(pkg.browsers?.keys() ?? []), ...this.pages.keys()])].map((browserId) => ({
        browserId,
        // Out of its last scene, one that is open is still a screen or a page.
        url: pkg.browsers?.get(browserId) ?? (this.pages.get(browserId) === SCREEN ? SCREEN : null),
      })) : null,
    };
  }

  /** READY/DONE -> ARMED. Guard: asset valid (checked by the caller against on-disk facts). */
  armItem(itemRef: string): void {
    this.requireItem(itemRef);
    const cur = this.itemStateOf(itemRef);
    if (cur !== "READY" && cur !== "DONE") {
      throw new CpError("E_FORBIDDEN_STATE", `item ${itemRef} is ${cur}, cannot arm`);
    }
    this.itemStates.set(itemRef, "ARMED");
  }

  /** Whether a take that says nothing of it leaves the next scene in the Preview (v0.4.46 row 75): as the last take that did. */
  private keepsNext = false;

  /**
   * What a take of `itemRef` puts into the Preview, which it would leave empty:
   * the first scene after it in the running order that can be shown now; after
   * the last one, the scene that leaves the View. Null when the Preview keeps
   * what it has, or there is nothing. Changes nothing (the take invariant).
   */
  nextUp(itemRef: string, ready: unknown): string | null {
    if (ready === undefined ? !this.keepsNext : ready !== "next") return null;
    if (this.previewItem !== null && this.previewItem !== itemRef) return null;
    const pkg = this.pkg;
    if (!pkg) return null;
    const skipped = this.rundownPlan()?.skipped ?? [];
    const order = [...pkg.items.keys()];
    const after = order.slice(order.indexOf(itemRef) + 1).find((id) => id !== this.viewItem && !skipped.includes(id) && this.couldAir(id));
    return after ?? (this.viewItem !== null && this.viewItem !== itemRef && this.couldAir(this.viewItem) ? this.viewItem : null);
  }

  /** Whether an item could go on the air now: its files are here, and the guests and pages it needs are there. */
  private couldAir(id: string): boolean {
    const item = this.pkg?.items.get(id);
    const cur = this.itemStateOf(id);
    if (!item || cur === "MISSING" || cur === "ERROR") return false;
    if (item.assetId && !this.pkg!.assets.has(item.assetId)) return false;
    return this.waitsFor(item) === undefined && this.notThere(id).length === 0;
  }

  /** What was in the Preview before what is there now. */
  private previewWas: string | null = null;

  /** Whether `next` is without the item in the Preview (v0.4.46 row 78). */
  leavesPreview(next: RundownPlan): boolean {
    return this.previewItem !== null && this.pkg!.items.has(this.previewItem) && !next.order.includes(this.previewItem);
  }

  /**
   * The item in the Preview leaves the show with `next`: what was there before
   * it comes back, else the nearest one that can be shown, those after it
   * first; with none, the Preview is empty. Returns what is there now.
   */
  leavePreview(next: RundownPlan): string | null {
    const leaving = this.previewItem!;
    const order = this.rundownPlan()!.order;
    const at = order.indexOf(leaving);
    const nearest = [this.previewWas, ...order.slice(at + 1), ...order.slice(0, at).reverse()];
    const instead = nearest.find((id) => id !== null && id !== leaving && id !== this.viewItem && next.order.includes(id) && !next.skipped.includes(id) && this.couldAir(id)) ?? null;
    if (instead !== null) this.stage(instead);
    else {
      if (this.itemStateOf(leaving) === "ARMED") this.itemStates.set(leaving, "READY");
      this.previewItem = null;
      this.previewPlayingItem = null;
    }
    this.previewWas = null;
    return instead;
  }

  /** `next` (of `nextUp`) is in the Preview, the take done. */
  keepNext(next: string | null, ready: unknown): void {
    if (ready !== undefined) this.keepsNext = ready === "next";
    if (next !== null) this.stage(next);
  }

  /** An item into the Preview, armed; the one that was there is ready again. */
  stage(itemRef: string): void {
    if (this.itemStateOf(itemRef) !== "ARMED") this.armItem(itemRef);
    if (this.previewItem && this.previewItem !== itemRef && this.itemStateOf(this.previewItem) === "ARMED") {
      this.itemStates.set(this.previewItem, "READY");
    }
    if (this.previewItem !== itemRef) this.previewWas = this.previewItem;
    this.previewItem = itemRef;
    // v0.4.46 row 4: staged, a clip waits on its first frame.
    this.previewPlayingItem = null;
  }

  /** ARMED -> READY. */
  unarmItem(itemRef: string): void {
    this.requireItem(itemRef);
    const cur = this.itemStateOf(itemRef);
    if (cur !== "ARMED") throw new CpError("E_FORBIDDEN_STATE", `item ${itemRef} is ${cur}, cannot unarm`);
    this.itemStates.set(itemRef, "READY");
  }

  /** ARMED -> LIVE (untimed) or PLAYING (timed). Previous live item -> READY.
   *  `airDelayFrames`: a sting puts the item on air at its cut point, that
   *  many frames after the take (v0.4.43 row 2); its start and its airing
   *  are stamped there, as the engine stamps them. `overFrames`: how long the
   *  transition shows the one it takes off after that. */
  take(itemRef: string, airDelayFrames = 0, overFrames = 0): ItemState {
    this.requireShowable(itemRef);
    const cur = this.itemStateOf(itemRef);
    if (cur !== "ARMED") throw new CpError("E_FORBIDDEN_STATE", `item ${itemRef} is ${cur}, cannot take`);
    const pkgItem = this.requireItem(itemRef);
    const next: ItemState = pkgItem.durationFrames != null ? "PLAYING" : "LIVE";
    if (this.viewItem && this.viewItem !== itemRef) {
      const prev = this.itemStateOf(this.viewItem);
      if (prev === "LIVE" || prev === "PLAYING") this.itemStates.set(this.viewItem, "READY");
      // A second for the render node to have begun.
      const untilMs = Date.now() + 1_000 + ((airDelayFrames + overFrames) * 1_000) / (this.pkg?.houseRate ?? 30);
      this.leaving = new Map(this.itemsOnAir().map((item) => [item, Math.max(untilMs, this.leaving.get(item) ?? 0)]));
    }
    this.itemStates.set(itemRef, next);
    this.viewItem = itemRef;
    this.viewItemStartFrame = this.estimatedMasterFrame() + airDelayFrames;
    this.viewItemTakenAtMs = Date.now() + (this.pkg ? (airDelayFrames * 1000) / this.pkg.houseRate : 0);
    this.noteAiring(itemRef, this.viewItemStartFrame, this.viewItemStartFrame);
    if (this.previewItem === itemRef) this.previewItem = null;
    this.fallbackActive = false;
    // A take lets go of the one in the hand (the T-bar's own first move sets
    // it again after this).
    this.tbar = null;
    return next;
  }

  /** The take in the hand goes on, or (null) is through, `overFrames` from now: what it took off is seen a moment longer. */
  moveTbar(to: ControlPlaneState["tbar"], overFrames = 0): void {
    this.tbar = to;
    if (to === null) for (const item of this.leaving.keys()) this.leaving.set(item, this.seenUntil(overFrames));
  }

  /** When a picture that goes over `overFrames` is certainly gone. */
  private seenUntil(overFrames: number): number {
    return Date.now() + 1_000 + (overFrames * 1_000) / (this.pkg?.houseRate ?? 30);
  }

  /** What the T-bar's first move is about to change: `next` goes into the Preview with it. */
  noteBeforeTbar(next: string | null, frames: number): BeforeTbar {
    const { viewItem, viewItemStartFrame, viewItemTakenAtMs, previewWas } = this;
    const stateOf = (item: string | null) => (item === null ? null : { item, state: this.itemStateOf(item) });
    return { view: stateOf(viewItem), viewItemStartFrame, viewItemTakenAtMs, previewWas, next: stateOf(next), frames, doors: this.doors() };
  }

  /** The T-bar has begun its take, and holds it at `position`. */
  holdTbar(item: string, position: number, before: BeforeTbar): void {
    this.tbar = { item, position };
    this.beforeTbar = before;
  }

  /** How long the take in the hand goes on by itself when it is let go: as long as its switch takes for the way that is left, a second at most. */
  tbarFrames(way: number): number {
    return Math.max(1, Math.min(this.pkg?.houseRate ?? 30, Math.round((this.beforeTbar?.frames ?? 15) * way)));
  }

  /**
   * The take in the hand is given back (v0.4.46 row 80): what was on the View
   * is there again as if it had never left, since when it was, and what was
   * coming waits in the Preview, unless something else was put there since.
   */
  giveBackTbar(overFrames: number): void {
    const [was, taken] = [this.beforeTbar!, this.tbar!.item];
    this.viewItem = was.view?.item ?? null;
    this.viewItemStartFrame = was.viewItemStartFrame;
    this.viewItemTakenAtMs = was.viewItemTakenAtMs;
    if (was.view) this.itemStates.set(was.view.item, was.view.state);
    const [now, is] = [this.estimatedMasterFrame(), was.view?.state];
    const dead = this.itemStateOf(taken) === "ERROR" || this.itemStateOf(taken) === "MISSING";
    if (!dead && (this.previewItem === null || this.previewItem === was.next?.item || this.previewItem === this.viewItem)) {
      if (was.next && this.itemStateOf(was.next.item) === "ARMED") this.itemStates.set(was.next.item, was.next.state);
      this.itemStates.set(taken, "ARMED");
      this.previewItem = taken;
      this.previewPlayingItem = null;
      this.previewWas = was.previewWas;
    } else if (!dead) this.itemStates.set(taken, "READY");
    // A guest who came with it was not in the show before it.
    for (const guest of this.guestsSeenIn(taken)) guest.letIn = was.doors.get(guest.guestId) ?? false;
    this.tbar = null;
    this.beforeTbar = null;
    this.leaving = new Map([[taken, this.seenUntil(overFrames)]]);
    // Under the slate, or stopped, it says nothing (`liftSlate`, `stopItem`).
    const aired = !this.fallbackActive && (is === "LIVE" || is === "PLAYING");
    this.noteAiring(aired ? this.viewItem : null, aired ? (this.viewItemStartFrame ?? now) : now, now);
  }

  /**
   * What the take in the hand took off the View can be shown again: not a
   * scene that is missing or whose clip has failed since.
   */
  tbarCanGoBack(): boolean {
    const was = this.beforeTbar?.view;
    if (!was) return true;
    const is = this.itemStateOf(was.item);
    return is !== "MISSING" && is !== "ERROR";
  }

  /** The items the viewers can see: the View's, and any a transition is taking off it. */
  itemsOnAir(nowMs: number = Date.now()): string[] {
    const still = [...this.leaving].filter(([, untilMs]) => this.tbar !== null || nowMs < untilMs).map(([item]) => item);
    return [...new Set([...(this.viewItem === null ? [] : [this.viewItem]), ...still])];
  }

  /** v0.4.46 row 4: the Preview's clip runs (`preview.play`), else it waits. */
  previewPlaying(): boolean {
    return this.previewItem !== null && this.previewPlayingItem === this.previewItem;
  }

  /**
   * v0.4.46 row 4: the item plays a clip that runs once through (an asset of
   * its own, or a `clip` element in its scene), so the engine cues it on the
   * Preview. A loop or a live input always runs.
   */
  playsClip(item: PackageItem): boolean {
    const pkg = this.pkg;
    if (pkg === null) return false;
    if (item.assetId !== undefined) return pkg.videoClips?.has(item.assetId) ?? false;
    return this.picturesOf(item.sceneRef).some((e) => e.kind === "clip" && e.still !== true);
  }

  /** PLAYING -> READY. */
  stopItem(itemRef: string): void {
    this.requireItem(itemRef);
    const cur = this.itemStateOf(itemRef);
    if (cur !== "PLAYING") throw new CpError("E_FORBIDDEN_STATE", `item ${itemRef} is ${cur}, cannot stop`);
    this.itemStates.set(itemRef, "READY");
    // A stopped item's captions stop with it (v0.4.42 row 4).
    if (this.viewItem === itemRef) {
      const at = this.estimatedMasterFrame();
      this.noteAiring(null, at, at);
    }
  }

  /** PLAYING -> DONE (engine mediaEnd lifecycle event). */
  markDone(itemRef: string): void {
    const cur = this.itemStateOf(itemRef);
    if (cur !== "PLAYING") return; // idempotent for engine replays
    this.itemStates.set(itemRef, "DONE");
  }

  /**
   * v0.4.46 row 73: the slate goes, and the item it was over is on air as it
   * was. Not over one that has nothing to show.
   */
  liftSlate(): void {
    const item = this.viewItem;
    const is = item === null ? null : this.itemStateOf(item);
    if (is === "MISSING" || is === "ERROR") {
      throw new CpError("E_FORBIDDEN_STATE", "what was on air cannot be shown any more: put another scene on");
    }
    if (!this.fallbackActive) return;
    this.fallbackActive = false;
    const now = this.estimatedMasterFrame();
    if (is === "LIVE" || is === "PLAYING") this.noteAiring(item, this.viewItemStartFrame ?? now, now);
  }

  /** Detection transition -> MISSING (own transaction per 02a §2.2). */
  markMissing(itemRef: string): void {
    this.itemStates.set(itemRef, "MISSING");
    if (this.viewItem === itemRef) this.fallbackActive = true;
  }

  /** Detection/error transition -> ERROR. */
  markError(itemRef: string): void {
    this.itemStates.set(itemRef, "ERROR");
    if (this.viewItem === itemRef) this.fallbackActive = true;
  }

  /**
   * A clip that failed while playing, with the View holding its last frame
   * (the engine's `decodeError` with a `held` detail; review4 step 8, design
   * (c), hold only): ERROR, but no fallback, because the slate is not up. The
   * engine's words are kept for the operator's alert (`item.failed`).
   */
  markErrorHeld(itemRef: string, detail: string): void {
    this.itemStates.set(itemRef, "ERROR");
    this.heldFailures.set(itemRef, detail);
  }

  /** The engine's words for an item in ERROR from a held clip failure. */
  heldFailureOf(itemRef: string): string | null {
    if (this.itemStateOf(itemRef) !== "ERROR") return null;
    return this.heldFailures.get(itemRef) ?? null;
  }

  /**
   * DONE/MISSING/ERROR -> READY (Section 16.4 `item.reset`, Section 17.3
   * `reset` rows). An item marked unrecoverable stays in ERROR — the
   * "unrecoverable / remains ERROR / require reload" row.
   */
  resetItem(itemRef: string): void {
    this.requireItem(itemRef);
    const cur = this.itemStateOf(itemRef);
    if (cur !== "DONE" && cur !== "MISSING" && cur !== "ERROR") {
      throw new CpError("E_FORBIDDEN_STATE", `item ${itemRef} is ${cur}, nothing to reset`);
    }
    if (this.unrecoverableItems.has(itemRef)) {
      throw new CpError("E_FORBIDDEN_STATE", `item ${itemRef} is unrecoverable; reload the show`);
    }
    this.itemStates.set(itemRef, "READY");
  }

  /** Items the engine reported as unrecoverable; reset cannot clear them. */
  unrecoverableItems = new Set<string>();

  /**
   * SPEC §5.9.4: the authoritative snapshot sent as `show.resync` on every
   * render-role connection. This — not a replayed backlog — is how a render
   * node recovers.
   */
  /**
   * The on-air timed item's end, for a resync (SPEC v0.4.8 row 3): the item's
   * own duration less the wall-clock time since the take, rounded UP to a
   * whole frame (so rounding never ends it early) and clamped to
   * `[0, duration]`. Zero means the duration elapsed while the engine was away,
   * and the end fires on receipt, late by the outage, on purpose. `undefined`
   * unless the item is timed and still `PLAYING`: an untimed item never ends,
   * and an item that already ended is not ended again. Parsed through
   * `ResyncViewItemEndSchema` before it is sent.
   */
  viewItemEnd(nowMs: number = Date.now()): ResyncViewItemEnd | undefined {
    const itemRef = this.viewItem;
    if (itemRef === null || this.viewItemTakenAtMs === null || this.itemStateOf(itemRef) !== "PLAYING") return undefined;
    const durationFrames = this.pkg?.items.get(itemRef)?.durationFrames;
    if (durationFrames == null) return undefined;
    const rate = this.requirePackage().houseRate;
    const remainingMs = (durationFrames * 1000) / rate - (nowMs - this.viewItemTakenAtMs);
    const remainingFrames = Math.min(durationFrames, Math.max(0, Math.ceil((remainingMs * rate) / 1000)));
    return ResyncViewItemEndSchema.parse({ itemRef, remainingFrames });
  }

  /** Each connected guest's own mute and level, and those of what they hear (v0.4.46 rows 8 and 52). */
  private guestLevels(): Record<string, unknown> {
    const of = (id: string, g: GuestState): Record<string, unknown> => {
      const { gainDb } = this.audioBuses.get(`guest:${id}`) ?? {};
      const heard = this.audioBuses.get(`guestReturn:${id}`);
      return { muted: g.muted, letIn: g.letIn, ...(gainDb !== undefined && { gainDb }), ...(heard && { return: heard }) };
    };
    return Object.fromEntries([...this.guests].map(([id, g]) => [id, of(id, g)]));
  }

  /** Who is in the show and who is backstage (v0.4.46 row 92). */
  doors(): Map<string, boolean> {
    return new Map([...this.guests].map(([id, g]) => [id, g.letIn]));
  }

  /**
   * A guest who is on the View is in the show, whatever brought them there,
   * and stays in it when the View goes on to something else. The doors that
   * are not as they were at `before`: the command's own directive carries them.
   */
  openDoors(before: Map<string, boolean>): Record<string, boolean> {
    for (const guest of this.guestsSeenIn(this.viewItem)) guest.letIn = true;
    return Object.fromEntries([...this.doors()].filter(([id, now]) => (before.get(id) ?? false) !== now));
  }

  /** What the guest's own page says (v0.4.46 row 93): of themselves, and nothing else of the show. */
  guestStand(guestId: string): Stand {
    const g = this.guests.get(guestId);
    const muted = g !== undefined && (g.muted || [`guest:${guestId}`, "master"].some((bus) => this.audioBuses.get(bus)?.muted === true));
    const air = !this.fallbackActive && !this.ftbActive && this.isOnView(guestId);
    return {
      air,
      next: !air && this.guestsSeenIn(this.previewItem).some((s) => s.guestId === guestId),
      heard: g?.letIn === true && !muted,
      muted,
      talk: this.talkback !== null && (this.talkback.guestId === null || this.talkback.guestId === guestId),
      recorded: g !== undefined && this.isRecorded(guestId, g.letIn),
      message: g?.message ?? null,
    };
  }

  /**
   * Whether a recording has the guest (v0.4.46 row 94): the show's has who is
   * in the show, and their own file has them backstage too. What the engine
   * has not said yet counts as yes: they are not told "no" while it may be so.
   */
  private isRecorded(guestId: string, inShow: boolean): boolean {
    const take = this.engineStatus?.().outputs?.recordTake;
    if (this.recordState !== "recording" || take?.state === "failed") return false;
    const own = take?.guests?.find((g) => g.guestId === guestId);
    return inShow || (own?.ended ?? null) === null;
  }

  /** Whether the viewers see the guest now. */
  isOnView(guestId: string): boolean {
    return this.guestsSeenIn(this.viewItem).some((g) => g.guestId === guestId);
  }

  /** What was held open is muted again, and nobody holds it (v0.4.46 row 52). */
  shut(key: string): void {
    this.heldOpen.delete(key);
    const bus = this.audioBuses.get(key);
    if (bus) this.audioBuses.set(key, { ...bus, muted: true });
    for (const g of this.guests.values()) if (guestOpenKey(g.guestId) === key) g.muted = true;
  }

  /** The buses and the guests as a restart is to find them: no hand is on a key any more. */
  withNoHands(): { audioBuses: Map<string, { gainDb?: number; muted: boolean }>; guests: Map<string, GuestState> } {
    return {
      audioBuses: new Map([...this.audioBuses].map(([key, b]) => [key, this.heldOpen.has(key) ? { ...b, muted: true } : b])),
      guests: new Map([...this.guests].map(([id, g]) => [id, this.heldOpen.has(guestOpenKey(id)) ? { ...g, muted: true } : g])),
    };
  }

  resyncSnapshot(nowMs: number = Date.now()): Record<string, unknown> {
    // v0.4.46 row 9: a resync shows the View's item whole, so building one
    // lets go of a take in the hand on the T-bar.
    this.tbar = null;
    // v0.4.46 row 11: and the engine ends talkback on a resync.
    this.talkback = null;
    const viewItemEnd = this.viewItemEnd(nowMs);
    // The package identity (SPEC v0.4.8 row 5): the path and the load
    // generation travel as a pair, parsed before they are sent.
    const pkg = ResyncPackageSchema.parse({
      packagePath: this.pkg?.packagePath ?? null,
      packageLoadStateVersion: this.pkg ? this.packageLoadStateVersion : null,
    });
    return {
      showState: this.showState,
      // SPEC §5.9.4 (v0.4.16 row 1): where the show's clock is now. A render
      // node whose clock is stopped (a restarted engine) starts it here.
      masterFrame: this.continuedMasterFrame(nowMs),
      packagePath: pkg.packagePath,
      packageLoadStateVersion: pkg.packageLoadStateVersion,
      viewItem: this.viewItem,
      viewItemStartFrame: this.viewItem === null ? null : this.viewItemStartFrame,
      ...(viewItemEnd === undefined ? {} : { viewItemEnd }),
      previewItem: this.previewItem,
      // v0.4.46 row 4: the engine cues the Preview's clip afresh on a
      // resync, running only when this says it runs.
      previewPlaying: this.previewPlaying(),
      itemStates: Object.fromEntries(this.itemStates),
      sceneStates: Object.fromEntries(this.sceneStates),
      visibleOverlays: Array.from(this.visibleOverlays),
      overlays: Array.from(this.visibleOverlays).map((id) => ({
        id,
        onAir: true,
        animationState: this.overlayAnimation.get(id) ?? "steady",
      })),
      automationHold: this.automationHold,
      // SPEC v0.4.44 row 5: the elements' on-air changes, the whole set: a
      // present map (even an empty one) replaces what the engine holds.
      elementPatches: Object.fromEntries(this.elementPatches),
      // v0.4.46 row 30: the items the operator added, the whole set.
      addedItems: this.addedItems(),
      // v0.4.46 row 36: and the files put into the show; row 44: and what it was opened without.
      addedMedia: this.addedMedia(),
      ...this.missingAssets(),
      // v0.4.46 row 37: and the scenes that are not as written.
      changedScenes: this.changedScenes(),
      // v0.4.46 row 34: the graphics that come with an item, and the ones up
      // over every scene, each the whole set. A restarted engine had none of
      // them, while the board said they were up.
      sceneGraphics: this.sceneGraphics(),
      ...this.heldGraphics(nowMs),
      // v0.4.46 row 38: the faders and the mutes, and the library's level in
      // the items that have their own. A restarted engine has every bus open
      // at unity: a muted microphone was open on the air. A guest's own come
      // after their `guest.connect`, which makes their buses.
      audioBuses: Object.fromEntries([...this.audioBuses].filter(([bus]) => !bus.includes(":"))),
      libraryLevels: Object.fromEntries(this.libraryLevels),
      // Row 55: what music does under a voice, or by the operator's hand.
      ducking: { ...this.ducking },
      // Row 71: what the ticker has on, and how it goes.
      ticker: tickerWhole(this),
      // Row 52: but a render node that stayed has the guest, and hears of
      // their mute and their levels here.
      guestLevels: this.guestLevels(),
      // v0.4.46 row 28: the open web pages, the whole set. The engine leaves
      // one it has where it is, opens one it lacks, and closes any other.
      // Row 45: and how loud each is.
      browserPages: Object.fromEntries(this.pages),
      browserLevels: this.pageLevels(),
      // Row 88: and which are without their background.
      browserSeeThrough: [...this.seeThroughPages],
      // v0.4.46 row 39: the devices the operator chose, the whole set.
      inputs: Object.fromEntries(this.inputSettings),
      webcam: this.webcam,
      // Row 83: and whether the captions go out in the stream.
      captions: { ...this.captionsOut },
      // v0.4.46 row 62: a render node that starts anew has each slideshow on
      // the View at the picture it was at.
      slides: this.slidesAt.filter((s) => s.on === "view").map(({ on: _, ...s }) => s),
      // Row 84: and each clip on it plays on from where it was.
      clips: this.clipsOnAir,
      fallbackActive: this.fallbackActive,
      // SPEC §5.9.4, §7.16 (v0.4.20 row 1): a resynced render node lands at
      // the faded state at once, with no ramp.
      ftbActive: this.ftbActive,
      stateVersion: this.stateVersion,
    };
  }

  // -- Section 17.2 scene states ------------------------------------------------

  requireScene(sceneId: string): void {
    if (!this.requirePackage().scenes.has(sceneId)) throw new CpError("E_NOT_FOUND", `no such scene: ${sceneId}`);
  }

  armScene(sceneId: string): void {
    this.requireScene(sceneId);
    this.sceneStates.set(sceneId, "ARMED");
    if (this.previewItem == null) this.previewItem = sceneId;
  }

  applyScene(sceneId: string, target: "view" | "preview"): void {
    this.requireScene(sceneId);
    this.sceneStates.set(sceneId, target === "view" ? "VIEW" : "ARMED");
  }

  // -- snapshots ----------------------------------------------------------------

  saveSnapshot(name: string): void {
    this.snapshots.set(name, {
      viewItem: this.viewItem,
      previewItem: this.previewItem,
      itemStates: Object.fromEntries(this.itemStates),
      visibleOverlays: Array.from(this.visibleOverlays),
      automationHold: this.automationHold,
    });
  }

  /** The snapshot `name`, read only. `snapshot.recall` builds its directive from it before `recallSnapshot` mutates anything. */
  requireSnapshot(name: string): SnapshotState {
    const snap = this.snapshots.get(name);
    if (!snap) throw new CpError("E_NOT_FOUND", `no such snapshot: ${name}`);
    return snap;
  }

  // -- the running order (v0.4.46 row 30, `rundown.ts`) --------------------------

  /** The running order in force; null with no show loaded. */
  rundownPlan(): RundownPlan | null {
    if (!this.pkg) return null;
    return this.rundownPlans.get(this.pkg.showId) ?? asWritten(this.writtenItems);
  }

  /** The loaded package's items as it was written. */
  itemsAsWritten(): ReadonlyMap<string, PackageItem> {
    return this.writtenItems;
  }

  /** Put a plan in force. */
  setRundownPlan(plan: RundownPlan): void {
    this.keepPlan(plan);
    this.layPlan();
  }

  /** A plan is kept for the show unless it is the show as written. */
  private keepPlan(plan: RundownPlan): void {
    const { showId } = this.requirePackage();
    if (samePlan(plan, asWritten(this.writtenItems))) this.rundownPlans.delete(showId);
    else this.rundownPlans.set(showId, plan);
  }

  /**
   * The elements' changes made by hand are kept with the show (v0.4.46 row
   * 37), as its order is: `keys`, just changed by hand, and those kept before,
   * as they are now. What a rule changed is tonight's.
   */
  keepByHand(keys: readonly string[]): void {
    const plan = this.rundownPlan();
    if (!plan) return;
    const patches: Record<string, ElementPatch> = {};
    for (const key of new Set([...Object.keys(plan.patches), ...keys])) {
      const patch = this.thatChanges(key, this.elementPatches.get(key) ?? {});
      if (Object.keys(patch).length > 0) patches[key] = patch;
    }
    this.keepPlan({ ...plan, patches });
  }

  /**
   * What of a change makes a difference to the show as written: an element put
   * back by hand to where it was is not changed any more. An element's `all`
   * change is measured by `visible` alone: what an overlay says of the rest is
   * not at hand here.
   */
  private thatChanges(key: string, patch: ElementPatch): ElementPatch {
    const slash = key.indexOf("/");
    const id = key.slice(slash + 1);
    const inScene = (sc: { elements: PackageElement[] } | undefined) => (sc?.elements ?? []).filter((e) => e.id === id);
    const all = slash < 0 ? undefined : (this.elementPatches.get(id) ?? {});
    const declared = all ? inScene(this.pkg!.scenes.get(key.slice(0, slash))) : [...this.pkg!.scenes.values()].flatMap(inScene);
    const anywhere = this.pkg!.elements.get(id);
    const shown = all || !anywhere ? declared : [...declared, anywhere];
    const same: Record<Exclude<keyof ElementPatch, (typeof IN_PARTS)[number]>, () => boolean> = {
      visible: () => shown.every((e) => (e.visible ?? true) === patch.visible),
      opacity: () => all !== undefined && declared.every((e) => (e.opacity ?? 1) === patch.opacity),
      transform: () => all !== undefined && declared.every((e) => isDeepStrictEqual(boxOf(e.transform), boxOf(patch.transform))),
      crop: () => all !== undefined && declared.every((e) => isDeepStrictEqual(cropOf(e.transform?.crop), cropOf(patch.crop))),
      chromaKey: () => all !== undefined && patch.chromaKey?.enabled === false && declared.every((e) => e.chromaKey?.enabled !== true),
      entrance: () => all !== undefined && declared.every((e) => isDeepStrictEqual(entranceAs(e, this.pkg!.houseRate), patch.entrance)),
      atEnd: () => all !== undefined && declared.every((e) => (e.atEnd ?? "stay") === patch.atEnd),
    };
    // One that was not written is 0, of a sound, on, of a frame, not there, and of a chart, plain.
    const plain: Record<(typeof IN_PARTS)[number], Record<string, unknown>> = { effects: {}, audio: { muted: false }, frame: NO_FRAME, chart: PLAIN_CHART };
    const part = (field: (typeof IN_PARTS)[number], name: string, of: Partial<Record<string, unknown>> | undefined) =>
      of?.[name] ?? (name in plain[field] ? plain[field][name] : 0);
    return leftOf(patch, (field, name) => {
      if (name === undefined) return !(all !== undefined && field in all) && same[field as keyof typeof same]();
      const f = field as (typeof IN_PARTS)[number];
      return all !== undefined && !(name in (all[f] ?? {})) && declared.every((e) => isDeepStrictEqual(part(f, name, e[f]), part(f, name, patch[f])));
    });
  }

  /** The keys of the elements' changes that were made by hand since the load. */
  keysByHand(): string[] {
    return [...this.undoList, ...this.redoList].flatMap((e) => [e.before, e.after].flatMap((s) => (s.patches ?? []).map(([key]) => key)));
  }

  /** Whether an id for a scene is one the show has, or had tonight: a change kept for one scene must not come to another. */
  sceneIdTaken(id: string): boolean {
    const had = (s: EditSide) => s.plan?.scenes.some((sc) => sc.id === id) ?? false;
    return (
      this.requirePackage().scenes.has(id) ||
      [...this.elementPatches.keys()].some((key) => key.startsWith(`${id}/`)) ||
      [...this.undoList, ...this.redoList].some((e) => had(e.before) || had(e.after))
    );
  }

  /** Whether the show has the element, or the one scene's, that a patch's key names. */
  private hasPatched(key: string): boolean {
    const slash = key.indexOf("/");
    return slash < 0 ? this.pkg!.elements.has(key) : this.sceneDeclares(key.slice(0, slash), key.slice(slash + 1));
  }

  /** The loaded show as the plan in force has it: its items, and the files put into it with what the render node says of them. */
  private layPlan(): void {
    const pkg = this.pkg!;
    const plan = this.rundownPlans.get(pkg.showId);
    const media = plan?.media ?? [];
    const report = (m: { id: string }) => this.mediaReports.get(m.id);
    const lengths = new Map<string, number>();
    for (const m of media) {
      const frames = report(m)?.durationFrames;
      if (frames !== undefined) lengths.set(m.id, frames);
    }
    const changed = plan?.scenes ?? [];
    // A scene made on the board is as long as the clip it lies on, if any,
    // and one that plays again has no end (row 84).
    for (const s of changed) {
      const e = s.made ? s.elements[0] : undefined;
      if (!e || !("source" in e) || e.source.kind !== "media" || e.box) continue;
      if ((this.elementPatches.get(scenePatchKey(s.id, e.id)) ?? this.elementPatches.get(e.id))?.atEnd === "again") continue;
      const frames = report(e.source)?.durationFrames ?? (e.source.own === "clip" ? pkg.media?.get(e.source.id)?.frames : undefined);
      if (frames !== undefined) lengths.set(s.id, frames);
    }
    pkg.items = plan ? itemsOf(plan, this.writtenItems, lengths) : this.writtenItems;
    const found = plan?.found ?? [];
    if (media.length === 0 && changed.length === 0 && found.length === 0) {
      Object.assign(pkg, this.written);
      return;
    }
    const files = new Map([...media, ...found].map((m) => [m.id, m]));
    // A file's picture is shown whole in its place, once its shape is known.
    const whole = (e: PackageElement): PackageElement => {
      const m = e.assetId === undefined ? undefined : files.get(e.assetId);
      const shape = m && !boxIsFrames(e) ? report(m)?.transform : undefined;
      return m ? { ...e, still: m.kind === "image", transform: shape && (e.transform || e.fill) ? placedIn(boxOf(e.transform), shape, e.fill) : (shape ?? e.transform) } : this.inPlace(e);
    };
    const was = this.writtenScenes();
    const now = new Map<string, { elements: PackageElement[]; name?: string }>();
    const shows = this.showingFound();
    for (const [id, s] of was) now.set(id, (shows.has(id) ? undefined : this.written.scenes.get(id)) ?? { ...(s.name === undefined ? {} : { name: s.name }), elements: s.elements.map(whole) });
    for (const s of changed) {
      const name = s.name ?? was.get(s.id)?.name;
      now.set(s.id, { ...(name === undefined ? {} : { name }), elements: elementsOf(s, was).map(whole) });
    }
    pkg.scenes = now;
    const all = [...now.values()].flatMap((s) => s.elements);
    pkg.elements = new Map(this.written.elements);
    for (const e of all) if (!pkg.elements.has(e.id)) pkg.elements.set(e.id, { id: e.id, kind: e.kind, visible: true, boxFixed: BOX_FIXED_KINDS.has(e.kind) });
    pkg.assets = new Map([...this.written.assets, ...media.map((m) => [m.id, m.file] as const)]);
    pkg.browsers = new Map(this.written.browsers);
    for (const e of all) if (e.browserId !== undefined && !pkg.browsers.has(e.browserId)) pkg.browsers.set(e.browserId, e.url ?? null);
  }

  /** Whether the show is not as its package was written. */
  showChanged(): boolean {
    return this.pkg !== null && this.rundownPlans.has(this.pkg.showId);
  }

  /** What the render node is told with a load: the inputs' devices, and of a show that is not as written what a resync says of the same. */
  changesForLoad(): Record<string, unknown> {
    const always = {
      ...(this.inputSettings.size > 0 ? { inputs: Object.fromEntries(this.inputSettings) } : {}),
      ...(this.pkg?.tickerExists ? { ticker: tickerWhole(this) } : {}),
      ...this.missingAssets(),
    };
    if (!this.showChanged()) return always;
    return {
      ...always,
      addedItems: this.addedItems(),
      addedMedia: this.addedMedia(),
      sceneGraphics: this.sceneGraphics(),
      changedScenes: this.changedScenes(),
      elementPatches: Object.fromEntries(this.elementPatches),
    };
  }

  /** The scenes before the operator made or changed any: the package's, and each file's own. */
  writtenScenes(): WrittenScenes {
    return withFiles(this.written.scenes, this.rundownPlan()?.media ?? []);
  }

  /** Scene `sceneId` as the list of what is in it now; undefined when the show has none. */
  sceneAsList(sceneId: string): ShowScene | undefined {
    return sceneNow(this.rundownPlan()?.scenes ?? [], this.writtenScenes(), sceneId);
  }

  /** The scenes that are not as written, as the render node is sent them: the whole set, each element as a manifest declares it. */
  changedScenes(): Array<{ id: string; elements: PackageElement[] }> {
    const was = this.writtenScenes();
    const changed = this.rundownPlan()?.scenes ?? [];
    // A found file is shown whole, in the place of the one that is missing.
    const found = [...this.showingFound()].filter((id) => !changed.some((s) => s.id === id)).map((id) => sceneNow([], was, id)!);
    return [...changed, ...found].map((s) => ({ id: s.id, elements: elementsOf(s, was).map((e) => this.inPlace(e)).map(({ still: _, whole: __, ...e }) => e) }));
  }

  /** A picture of the package's that was put into a scene on the board, whole in its place, or covering it; anything else as it is. A found file is shaped as the files put into the show are. */
  private inPlace(e: PackageElement): PackageElement {
    const shape = e.whole && !boxIsFrames(e) && !this.rundownPlan()?.found.some((f) => f.id === e.assetId) ? this.pkg?.media?.get(e.assetId!)?.shape : undefined;
    return shape ? { ...e, transform: placedIn(boxOf(e.transform), shape, e.fill) } : e;
  }

  /** The package's scenes, as written, that show a file found for one it is without (v0.4.46 row 44). */
  private showingFound(): Set<string> {
    const found = new Set((this.rundownPlan()?.found ?? []).map((f) => f.id));
    return new Set([...this.written.scenes].filter(([, s]) => s.elements.some((e) => e.assetId !== undefined && found.has(e.assetId))).map(([id]) => id));
  }

  /** What the render node is told of the files the package was loaded without; nothing when it had them all. */
  private missingAssets(): { missingAssets?: string[] } {
    const ids = [...(this.pkg?.missing?.keys() ?? [])];
    return ids.length === 0 ? {} : { missingAssets: ids };
  }

  /** The files the package was loaded without, and what was found for each (v0.4.46 row 44). */
  missingFiles(): MissingFile[] {
    const found = this.rundownPlan()?.found ?? [];
    return [...(this.pkg?.missing ?? [])].map(([id, a]) => {
      const f = found.find((f) => f.id === id);
      const report = f && this.mediaReports.get(id);
      return { id, ...a, found: f?.name ?? null, state: f ? (report?.state ?? "loading") : "missing", reason: report?.reason ?? null };
    });
  }

  /** What the loaded package names things by, without what the operator put into the show. */
  declared(): Declarations {
    return this.written;
  }

  /** v0.4.46 row 36: the folder of the loaded show's own files; null with none. */
  mediaFolder(): string | null {
    return this.pkg && this.mediaRoot !== null ? mediaFolder(this.mediaRoot, this.pkg.showId) : null;
  }

  /** The files put into the show, and those found for missing ones, as the render node is sent them: the whole set. */
  addedMedia(): Array<{ id: string; file: string; kind: MediaKind }> {
    const folder = this.mediaFolder();
    if (folder === null) return [];
    const plan = this.rundownPlan();
    return [...(plan?.media ?? []), ...(plan?.found ?? [])].map(({ id, file, kind }) => ({ id, file: join(folder, file), kind }));
  }

  /**
   * What the render node has of the show's files; whether anything changed. One
   * it is getting ready again (it started anew) is as long as it was, so a
   * clip on the air still ends where it did.
   */
  noteMedia(reports: readonly MediaReport[]): boolean {
    const next = new Map(reports.map((r) => [r.id, r.state === "loading" ? { ...this.mediaReports.get(r.id), ...r } : r] as const));
    if (JSON.stringify([...next]) === JSON.stringify([...this.mediaReports])) return false;
    this.mediaReports = next;
    if (this.pkg) this.layPlan();
    return true;
  }

  /** Where the render node says each slideshow is; whether it is news. */
  noteSlides(slides: readonly SlidesReport[]): boolean {
    if (JSON.stringify(slides) === JSON.stringify(this.slidesAt)) return false;
    this.slidesAt = slides;
    return true;
  }

  /** Which clips the render node says are on the View, and since when; whether it is news. */
  noteClips(clips: readonly ClipReport[]): boolean {
    if (JSON.stringify(clips) === JSON.stringify(this.clipsOnAir)) return false;
    this.clipsOnAir = clips;
    return true;
  }

  /**
   * Whether clip `elementId`, in scene `sceneId` or in every one, has played
   * to its end on the View and gone, as it is to (row 84). It is on, and there
   * is nothing of it to be seen: who shows it again wants it to play.
   */
  hasGoneAtItsEnd(elementId: string, sceneId?: string): boolean {
    const its = this.clipsOnAir.filter((c) => c.elementId === elementId && c.sceneId !== undefined && (sceneId === undefined || c.sceneId === sceneId));
    const now = this.estimatedMasterFrame();
    const gone = (c: ClipReport) => now >= c.sinceFrame + c.frames && this.sceneElementsView(c.sceneId!).find((e) => e.id === elementId)?.atEnd === "hide";
    return its.length > 0 && its.every(gone);
  }

  /** What the render node says of this Mac's cameras and microphones; whether it is news. */
  noteDevices({ cameras, microphones, inputs, webcam }: DevicesFrame): boolean {
    const next = { cameras, microphones, inputs, webcam };
    if (JSON.stringify(next) === JSON.stringify(this.devices)) return false;
    this.devices = next;
    return true;
  }

  /** The devices there are, and of each input the one it has and what the operator set. */
  devicesView(): Record<string, unknown> {
    const { cameras, microphones, inputs, webcam } = this.devices;
    return {
      cameras,
      microphones,
      webcam: { on: this.webcam, state: webcam.state, reason: webcam.reason ?? null },
      inputs: inputs.map(({ input, device, name, state, reason, runs }) => {
        const set = this.inputSettings.get(input);
        return { input, device: device ?? null, name: name ?? null, state, reason: reason ?? null, runs, asked: set?.device ?? null, mirror: set?.mirror ?? false, ...(input === "mic" ? { sound: { hissOff: set?.hissOff ?? false, tone: set?.tone ?? "natural", even: set?.even ?? "off" } } : {}) };
      }),
    };
  }

  /** The files put into the show: what each is called, how far the render node has come with it, and why it failed. */
  files(): ShowFile[] {
    return (this.rundownPlan()?.media ?? []).map(({ id, name, file, kind }) => {
      const report = this.mediaReports.get(id);
      return { id, name, file, kind, state: report?.state ?? "loading", reason: report?.reason ?? null };
    });
  }

  /** The file an item waits for: it shows files alone, and none of them can be shown yet. */
  private waitsFor(item: PackageItem): NotReady | undefined {
    const files: NotReady[] = [...this.files(), ...this.away()];
    // Of a slideshow, one picture that is there is something to see.
    const waits = this.picturesOf(item.sceneRef).map((e) => firstOf(filesOf(e).map((id) => files.find((f) => f.id === id && f.state !== "ready"))));
    return firstOf(waits);
  }

  /** The file an item is of, or is held up by; null for one that has nothing to wait for. */
  mediaOf(item: PackageItem): NotReady | null {
    const f = this.waitsFor(item) ?? this.files().find((f) => f.id === item.sceneRef && f.state === "ready");
    return f ? { id: f.id, name: f.name, file: f.file, state: f.state, reason: f.reason } : null;
  }

  /** Refuses an item that waits for its file: the viewers would see nothing. */
  requireShowable(itemRef: string): void {
    const f = this.waitsFor(this.requireItem(itemRef));
    if (f) this.refuse(f);
  }

  /** Refuses a sound the show is without (v0.4.46 row 44): nobody would hear anything. */
  requireSound(assetId: string): void {
    const f = this.away().find((f) => f.id === assetId);
    if (f) this.refuse(f);
  }

  /** Nothing stands between the loaded show and the air (SPEC §16.1). */
  airReady(): boolean {
    return this.preflightPassed && this.away().length === 0;
  }

  /** What the operator is told before the show starts, and may start it with: the files it is without now, then preflight's own warnings. */
  startWarnings(): string[] {
    const is = { missing: "is missing", failed: "cannot be shown", loading: "is still getting ready", ready: "" };
    return [...this.away().map((f) => `${f.name} ${is[f.state]}`), ...this.preflightWarnings];
  }

  /** How the show was written to have a kind go: its first preset of it (v0.4.46 row 61). */
  private presetOf(kind: string): Record<string, unknown> | undefined {
    return [...(this.pkg?.transitionPresets.values() ?? [])].find((p) => p.kind === kind);
  }

  /** The way the show was written to have its key of a kind go. */
  writtenSwitch(kind: SwitchKind): Switch {
    return ofPreset(kind, this.presetOf(kind));
  }

  /**
   * What a take of a kind goes by when it names nothing more: the way the
   * operator set, over the show's first preset of it. A wipe's picture that is
   * not in the show any more is the shape under it.
   */
  switchOf(kind: string): Record<string, unknown> {
    const preset = this.presetOf(kind) ?? {};
    if (!isSwitch(kind) || !this.pkg) return preset;
    const { matteAssetId, ...way } = this.rundownPlan()?.switches[kind] ?? this.writtenSwitch(kind);
    const there = matteAssetId !== undefined && this.pictures().some((p) => p.id === matteAssetId);
    return { kind, durationFrames: framesOf(kind, this.pkg!.houseRate), ...(preset.easing === undefined ? {} : { easing: preset.easing }), ...way, ...(there ? { matteAssetId } : {}) };
  }

  /** The transition keys, in their places: a cut has nothing to it, so it is not among them. */
  private switches(): Array<Record<string, unknown>> {
    const set = this.rundownPlan()?.switches ?? {};
    const keys = SWITCHES.filter((k) => ALWAYS.has(k) || this.presetOf(k)).map((kind) => {
      const { easing: _curve, ...way } = this.switchOf(kind);
      return { ...way, changed: set[kind] !== undefined };
    });
    const clip = this.presetOf("sting")?.stingAssetId;
    return typeof clip === "string" && !this.hasNoClip(clip) ? [...keys, { kind: "sting", changed: false }] : keys;
  }

  /** The pictures of the show there are now, but for the slate; each by what it is called. */
  pictures(): Array<{ id: string; name: string }> {
    const found = new Map((this.rundownPlan()?.found ?? []).map((f) => [f.id, f]));
    const away = new Set(this.away().map((f) => f.id));
    const written = (this.pkg?.pictures ?? []).filter((id) => id !== this.pkg!.fallbackAssetId && !away.has(id) && (found.get(id)?.kind ?? "image") === "image");
    const put = this.files().filter((f) => f.kind === "image" && f.state !== "failed");
    return [...written.map((id) => ({ id, name: found.get(id)?.name ?? basename(this.pkg!.assets.get(id) ?? id) })), ...put.map(({ id, name }) => ({ id, name }))];
  }

  /** Refuses what is not a picture of the show. */
  requirePicture(id: string): void {
    if (this.pictures().some((p) => p.id === id)) return;
    throw this.pkg?.assets.has(id) ? new CpError("E_BAD_PAYLOAD", `${id} is not a picture`) : new CpError("E_NOT_FOUND", `the show has no picture ${id}`);
  }

  /** A video, a picture or a chart of the package's, as an element made on the board shows it (v0.4.46 row 64); null for what is none. */
  ownMedia(id: string): Source | null {
    const m = this.pkg?.media?.get(id);
    return m ? { kind: "media", id, own: m.is } : null;
  }

  /** Refuses a file that is missing: nobody would see it. */
  requireThere(id: string): void {
    const gone = this.away().find((f) => f.id === id && f.state === "missing");
    if (gone) this.refuse(gone);
  }

  /** Every video, picture and chart the show has, its own first (v0.4.46 row 64): what each is, where it is on this Mac, how far it has come, how long a clip is, how high its picture is by its width, 1 for one shaped as the View (null until it is measured, and of a chart, which takes the shape of its box), and what there is to choose of a chart. `name` is null for one of the package's own: it goes by its id. */
  mediaView(): Array<{ id: string; name: string | null; kind: "video" | "image" | "chart"; state: string; path: string; durationFrames: number | null; shape: number | null; chart: ChartFacts | null }> {
    const shape = (box: { w?: number | undefined; h?: number | undefined } | undefined) => (box?.w && box.h ? box.h / box.w : null);
    const [folder, found, away] = [this.mediaFolder() ?? "", this.rundownPlan()?.found ?? [], this.away()];
    const own = [...(this.pkg?.media ?? [])].map(([id, m]) => {
      const f = found.find((f) => f.id === id);
      const kind = m.is === "chart" ? ("chart" as const) : (f ? f.kind === "image" : m.is === "still") ? ("image" as const) : ("video" as const);
      return { id, name: f?.name ?? null, kind, state: away.find((f) => f.id === id)?.state ?? "ready", path: f ? join(folder, f.file) : join(this.pkg!.packagePath, this.pkg!.assets.get(id) ?? id), durationFrames: (f ? this.mediaReports.get(id)?.durationFrames : m.frames) ?? null, shape: f ? shape(this.mediaReports.get(id)?.transform) : m.is === "still" ? shape(m.shape) : m.is === "chart" ? null : 1, chart: (f ? this.mediaReports.get(id)?.chart : m.chart) ?? null };
    });
    return [...own, ...this.files().map(({ id, name, kind, state, file }) => ({ id, name, kind, state, path: join(folder, file), durationFrames: this.mediaReports.get(id)?.durationFrames ?? null, shape: shape(this.mediaReports.get(id)?.transform), chart: this.mediaReports.get(id)?.chart ?? null }))];
  }

  /** Whether the show was loaded without this clip and has none ready in its place. */
  hasNoClip(assetId: string): boolean {
    const found = this.rundownPlan()?.found.find((f) => f.id === assetId);
    return this.away().some((f) => f.id === assetId) || (found !== undefined && found.kind !== "video");
  }

  /** The files the package was loaded without, but for the ones that were found and are ready. */
  private away(): NotReady[] {
    return this.missingFiles().filter((f) => f.state !== "ready").map((f) => ({ ...f, name: f.found ?? basename(f.source), file: f.source }));
  }

  private refuse(f: NotReady): never {
    if (f.state === "missing") throw new CpError("E_ASSET_MISSING", `${f.name} is missing: find it first`);
    throw f.state === "failed"
      ? new CpError("E_ASSET_MISSING", `${f.name} cannot be shown. ${f.reason ?? ""}`.trim())
      : new CpError("E_FORBIDDEN_STATE", `${f.name} is still getting ready`);
  }

  /**
   * One change of the running order, which `edit.undo` takes back. An item on
   * the View or in the Preview cannot leave the show by it.
   */
  changeRundown(did: Edit["did"], about: { itemId?: string; elementId?: string; sceneId?: string }, next: RundownPlan, patches: ReadonlyArray<readonly [string, ElementPatch | null]> = []): void {
    const before = this.rundownPlan()!;
    if (samePlan(before, next)) return;
    // The show as written has its elements as written too. `patches`: what of
    // the elements' own changes goes with this one.
    const goes = did === "restore" ? Object.keys(before.patches).map((k) => [k, null] as const) : patches;
    const byHand = goes.map(([k]) => k);
    const after: EditSide = { plan: next, ...(byHand.length === 0 ? {} : { patches: goes }) };
    const was: EditSide = { plan: before, ...(byHand.length === 0 ? {} : this.patchesNow(byHand)) };
    this.setSide(after);
    this.noteEdit({ did, itemId: about.itemId ?? null, elementId: about.elementId ?? null, sceneId: about.sceneId ?? null, before: was, after, at: Date.now() });
  }

  /**
   * An element changed by hand (v0.4.46 row 33): `patchElement`, as one change
   * `edit.undo` takes back. A drag sends many values and is one change.
   */
  changeElement(elementId: string, patch: ElementPatch, sceneId?: string): void {
    // A change to every element with the id also clears each scene's own.
    const keys =
      sceneId !== undefined
        ? [scenePatchKey(sceneId, elementId)]
        : [elementId, ...[...this.pkg!.scenes.keys()].map((id) => scenePatchKey(id, elementId))];
    const before = this.patchesNow(keys);
    this.patchElement(elementId, patch, sceneId);
    this.keepByHand(keys);
    const fields = Object.keys(patch);
    const one = fields.length === 1;
    // The edge of a picture moves with the part of it that is shown.
    const did = patch.crop && fields.every((f) => f === "crop" || f === "transform") ? "crop"
      : !one ? "element"
      : patch.transform ? "place"
      : patch.chromaKey ? "wall"
      : patch.effects ? "effects"
      : patch.audio ? "sound"
      : patch.frame ? "frame"
      : patch.chart ? "chart"
      : patch.entrance ? "entrance"
      : patch.atEnd ? "atEnd"
      : patch.opacity !== undefined ? "opacity"
      : patch.visible ? "show" : "hide";
    this.noteEdit({ did, itemId: null, elementId, sceneId: sceneId ?? null, before, after: this.patchesNow(keys), at: Date.now() });
  }

  private patchesNow(keys: readonly string[]) {
    return { patches: keys.map((k) => [k, this.elementPatches.get(k) ?? null] as const) };
  }

  /** Whether what `side` holds is what stands now. */
  private stands(side: EditSide): boolean {
    if (side.plan && !sameOrder(side.plan, this.rundownPlan()!)) return false;
    return !side.patches || JSON.stringify(this.patchesNow(side.patches.map(([k]) => k)).patches) === JSON.stringify(side.patches);
  }

  private setSide(side: EditSide): void {
    if (side.plan) {
      this.mustKeepOnAir(side.plan);
      this.setRundownPlan({ ...side.plan, patches: this.rundownPlan()!.patches });
    }
    if (!side.patches) return;
    for (const [key, patch] of side.patches) {
      if (patch === null) this.elementPatches.delete(key);
      else this.elementPatches.set(key, patch);
    }
    this.layPlan();
    this.keepByHand(side.patches.map(([key]) => key));
  }

  private noteEdit(edit: Edit): void {
    if (JSON.stringify(edit.before) === JSON.stringify(edit.after)) return;
    const last = this.undoList.at(-1);
    // It begins where the last one ended. A side names its keys, so that is
    // also the same element in the same scope.
    const goesOn =
      last !== undefined &&
      this.redoList.length === 0 &&
      ["place", "crop", "wall", "opacity"].includes(edit.did) &&
      last.did === edit.did &&
      edit.at - last.at < EDIT_GOES_ON_MS &&
      JSON.stringify(last.after) === JSON.stringify(edit.before);
    if (goesOn) {
      last.after = edit.after;
      last.at = edit.at;
      return;
    }
    this.undoList.push(edit);
    if (this.undoList.length > EDITS_MAX) this.undoList.shift();
    this.redoList = [];
  }

  /** The files the item's scene shows. */
  private shownBy(itemRef: string): string[] {
    return this.picturesOf(this.pkg?.items.get(itemRef)?.sceneRef).flatMap(filesOf);
  }

  /** The files the viewers see: of the scenes on the View, the one the T-bar brings in too, and of the overlays over them. */
  filesOnAir(): string[] {
    const items = [...this.itemsOnAir(), ...(this.tbar ? [this.tbar.item] : [])];
    const inOverlays = this.overlayScenes().flatMap((id) => this.picturesOf(id)).flatMap(filesOf);
    return [...items.flatMap((id) => this.shownBy(id)), ...[...this.visibleOverlays].flatMap((id) => this.pkg?.overlayFiles?.get(id) ?? []), ...inOverlays];
  }

  /** What a scene of the loaded show has in it. */
  private readonly look: Look = (id) => this.pkg?.scenes.get(id)?.elements;

  /** The pictures of a scene, and of the scenes in it (v0.4.46 row 60). */
  private picturesOf(sceneRef: string | null | undefined): PackageElement[] {
    return picturesIn(this.look, sceneRef);
  }

  /** The scenes that are in the overlays the viewers see. */
  private overlayScenes(): string[] {
    return [...this.visibleOverlays].flatMap((id) => this.pkg?.overlayScenes?.get(id) ?? []);
  }

  /** The scenes the viewers see (v0.4.46 row 60: what is in one is seen with it), as `look` has them. */
  scenesOnAir(look: Look): string[] {
    const seen = [...this.itemsOnAir().flatMap((id) => this.pkg?.items.get(id)?.sceneRef ?? []), ...this.overlayScenes()];
    return [...new Set(seen.flatMap((id) => scenesIn(look, id)))];
  }

  mustKeepOnAir(next: RundownPlan, preview: "stays" | "may leave" = "stays"): void {
    // A found file the viewers see stays, whatever would come in its place.
    const seen = this.filesOnAir();
    const gone = this.rundownPlan()!.found.find((f) => seen.includes(f.id) && this.mediaReports.get(f.id)?.state === "ready" && !next.found.some((n) => n.id === f.id && n.file === f.file));
    if (gone) throw new CpError("E_FORBIDDEN_STATE", `${gone.name} is on air: it cannot leave the show now`);
    for (const [id, where] of [[this.viewItem, "on air"], [this.previewItem, "in the Preview"]] as const) {
      if (where === "in the Preview" && preview === "may leave") continue;
      if (id !== null && this.pkg!.items.has(id) && !next.order.includes(id)) {
        throw new CpError("E_FORBIDDEN_STATE", `${id} is ${where}: it cannot leave the show now`);
      }
    }
  }

  /**
   * What `edit.undo` or `edit.redo` would do now. A change the render node
   * refused was already put back, so stepping over it would do nothing: it is
   * passed over.
   */
  nextEdit(which: "undo" | "redo"): Edit | undefined {
    if (!this.pkg) return undefined;
    const list = which === "undo" ? this.undoList : this.redoList;
    return [...list].reverse().find((e) => !this.stands(which === "undo" ? e.before : e.after));
  }

  /** Take the latest change back, or do it again; what it was. */
  stepEdit(which: "undo" | "redo"): Edit {
    this.requirePackage();
    const edit = this.nextEdit(which);
    if (!edit) throw new CpError("E_FORBIDDEN_STATE", `nothing to ${which}`);
    this.setSide(which === "undo" ? edit.before : edit.after);
    const [from, to] = which === "undo" ? [this.undoList, this.redoList] : [this.redoList, this.undoList];
    from.length = from.lastIndexOf(edit);
    to.push(edit);
    return edit;
  }

  /** Whether an item id is spoken for: it has aired or been made ready, or an undo could bring it back. */
  itemIdTaken(id: string): boolean {
    return this.itemStates.has(id) || [...this.undoList, ...this.redoList].some((e) => [e.before, e.after].some((s) => s.plan?.order.includes(id)));
  }

  /** The items the operator added, as the render node is sent them: the whole set. */
  addedItems(): AddedItem[] {
    return this.rundownPlan()?.added ?? [];
  }

  /** The graphics the operator gave to items (v0.4.46 row 34), as the render node is sent them: the whole set. */
  sceneGraphics(): SceneGraphic[] {
    return this.rundownPlan()?.graphics ?? [];
  }

  /**
   * Let go of the graphics whose time is up (v0.4.46 row 34); the state's keys
   * that changed. The render node takes each one down itself, on its frame.
   */
  expireGraphics(nowMs: number): string[] {
    const gone = [...this.graphics].filter(([, g]) => g.untilMs !== undefined && g.untilMs <= nowMs);
    for (const [id] of gone) this.graphics.delete(id);
    const breaking = this.breakingFields?.untilMs !== undefined && this.breakingFields.untilMs <= nowMs;
    if (breaking) {
      this.breakingVisible = false;
      this.breakingFields = null;
    }
    return [...(gone.length > 0 ? ["graphics"] : []), ...(breaking ? ["breakingVisible", "breakingFields"] : [])];
  }

  /** The graphics up over every scene, as a resync carries them: what is left of each one's time, not when it ends. */
  private heldGraphics(nowMs: number): Record<string, unknown> {
    const left = (untilMs: number | undefined) => (untilMs === undefined ? {} : { seconds: Math.max(0, (untilMs - nowMs) / 1000) });
    return {
      graphics: [...this.graphics].map(([elementId, { templateId, fields, z, untilMs }]) => ({ elementId, templateId, fields, ...(z === undefined ? {} : { z }), ...left(untilMs) })),
      breaking: this.breakingVisible && this.breakingFields ? { headline: this.breakingFields.headline, ...(this.breakingFields.subhead === undefined ? {} : { subhead: this.breakingFields.subhead }), ...left(this.breakingFields.untilMs) } : null,
    };
  }

  /**
   * What plays after `itemRef` when it ends or the next scene is asked for: the
   * first item after it that is neither skipped, nor known to be broken, nor a
   * file still getting ready.
   */
  itemAfter(itemRef: string): string | undefined {
    const plan = this.rundownPlan();
    if (!plan) return undefined;
    const at = plan.order.indexOf(itemRef);
    if (at < 0) return undefined;
    return plan.order.slice(at + 1).find((id) => !plan.skipped.includes(id) && !["MISSING", "ERROR"].includes(this.itemStateOf(id)) && this.canShow(id));
  }

  private canShow(itemRef: string): boolean {
    const item = this.pkg?.items.get(itemRef);
    return ((item && this.mediaOf(item)?.state) ?? "ready") === "ready";
  }

  recallSnapshot(name: string): void {
    const snap = this.requireSnapshot(name);
    // The engine applies a recall as a cut (`directive.rs` `on_recall`), so a
    // recalled item that is not already on air starts NOW, as a take's does
    // (`take`, above) — not at the snapshot's old start, which a later resync
    // would replay as a seek into the item. The item already on air keeps
    // its start: the recall leaves it playing. (The snapshot no longer saves
    // a start frame: nothing reads one.)
    if (snap.viewItem !== this.viewItem) {
      this.viewItemStartFrame = snap.viewItem === null ? null : this.estimatedMasterFrame();
      this.viewItemTakenAtMs = snap.viewItem === null ? null : Date.now();
      const at = this.estimatedMasterFrame();
      this.noteAiring(snap.viewItem, at, at);
    }
    this.viewItem = snap.viewItem;
    this.previewItem = snap.previewItem;
    this.tbar = null;
    this.itemStates = new Map(Object.entries(snap.itemStates));
    this.visibleOverlays = new Set(snap.visibleOverlays);
    // The snapshot snapshots WHAT is on air, not the transient animation
    // phase; a recalled overlay comes back steady rather than mid-enter/exit.
    this.overlayAnimation.clear();
    this.automationHold = snap.automationHold;
  }

  // -- a refused directive's undo (SPEC v0.4.44 row 7) ---------------------------

  /**
   * The fields an on-air command changes, each as canonical JSON. Taken before
   * a command's handler and again once its directive is sent; a refusal
   * restores from the pair (`restoreOnAir`).
   */
  captureOnAir(): OnAirCapture {
    const capture: OnAirCapture = new Map();
    for (const [field, io] of Object.entries(ON_AIR_FIELDS)) capture.set(field, JSON.stringify(io.get(this)));
    return capture;
  }

  /**
   * The state by its top-level keys, to name what changed between two moments
   * (§5.4.1's `changed`): the shared snapshot's keys, and the on-air fields
   * only `show.getState` draws from (`itemStates`, `elementPatches`,
   * `rundown`). What the render node reports is not a change of state.
   */
  captureKeys(): StateKeys {
    const { stateVersion: _version, renderNode: _node, masterClockState: _clock, ...shared } = this.statusSnapshot();
    const keys = this.captureOnAir();
    for (const [key, value] of Object.entries(shared)) keys.set(key, JSON.stringify(value));
    keys.set("rundown", JSON.stringify([this.rundownPlan(), this.showLength]));
    return { keys, pkg: this.pkg };
  }

  /** The keys whose values are not what they were at `before`. */
  keysChangedSince(before: StateKeys): string[] {
    const now = this.captureKeys();
    const changed = [...now.keys].filter(([key, value]) => before.keys.get(key) !== value).map(([key]) => key);
    // A reload of the same folder is another package at the same path.
    if (now.pkg !== before.pkg && !changed.includes("package")) changed.push("package");
    return changed;
  }

  /**
   * Undo what a command the render node refused changed (SPEC v0.4.44 row 7),
   * field by field, and a map or a set key by key: what it changed (`before`
   * to `after`) goes back to `before` when nothing has changed it since, and
   * is named in `restored` (`viewItem`, `itemStates[A1]`). What something
   * later changed again (another connection's command, an automation action,
   * an engine event) to a third value is left as it stands, and named in
   * `conflicted`: restoring it would undo that later change. What is already
   * back at `before` is neither. The caller bumps once for the undo.
   */
  restoreOnAir(before: OnAirCapture, after: OnAirCapture): { restored: string[]; conflicted: string[] } {
    const now = this.captureOnAir();
    const restored: string[] = [];
    const conflicted: string[] = [];
    const wereHeld = [...this.heldOpen.keys()];
    for (const [field, io] of Object.entries(ON_AIR_FIELDS)) {
      const b = before.get(field)!;
      const a = after.get(field)!;
      if (a === b) continue;
      if (io.keyed) {
        // A map (or a set) is undone key by key: a later change to another
        // item, overlay or bus is not a reason to keep this command's.
        const keys = (json: string): Map<string, string> =>
          new Map((JSON.parse(json) as Array<[string, unknown]>).map(([k, v]) => [k, JSON.stringify(v)]));
        const [bk, ak, nk] = [keys(b), keys(a), keys(now.get(field)!)];
        let undone = false;
        for (const key of new Set([...bk.keys(), ...ak.keys()])) {
          const bv = bk.get(key);
          const av = ak.get(key);
          if (av === bv || nk.get(key) === bv) continue; // untouched, or already back
          if (nk.get(key) !== av) {
            conflicted.push(`${field}[${key}]`);
            continue;
          }
          if (bv === undefined) nk.delete(key);
          else nk.set(key, bv);
          restored.push(`${field}[${key}]`);
          undone = true;
        }
        if (undone) io.set(this, [...nk].map(([k, v]) => [k, JSON.parse(v) as unknown]) as never);
      } else if (now.get(field) === b) {
        continue; // already back
      } else if (now.get(field) === a) {
        io.set(this, JSON.parse(b) as never);
        restored.push(field);
      } else conflicted.push(field);
    }
    // v0.4.46 row 52: an opening that is undone was of something muted. It is
    // muted again though its fader has moved since, now that nobody holds it.
    for (const key of wereHeld) if (!this.heldOpen.has(key)) this.shut(key);
    return { restored, conflicted };
  }

  // -- show lifecycle -----------------------------------------------------------

  loadPackage(pkg: PackageInfo): void {
    this.pkg = pkg;
    // v0.4.46 row 30: the running order as the operator left this show.
    this.writtenItems = pkg.items;
    this.written = { scenes: pkg.scenes, elements: pkg.elements, assets: pkg.assets, browsers: pkg.browsers ?? new Map() };
    this.mediaReports = new Map();
    this.slidesAt = [];
    this.clipsOnAir = [];
    this.undoList = [];
    this.redoList = [];
    const kept = this.rundownPlans.get(pkg.showId);
    if (kept) this.setRundownPlan(fitPlan(kept, pkg.items, pkg));
    const folder = this.mediaFolder();
    if (folder !== null) openFolder(folder, new Set([...this.rundownPlan()!.media, ...this.rundownPlan()!.found].map((m) => m.file)));
    this.showState = "LOADED";
    this.preflightPassed = false;
    this.viewItem = null;
    this.tbar = null;
    this.viewItemTakenAtMs = null;
    this.packageLoadStateVersion = null;
    this.previewItem = null;
    this.itemStates.clear();
    this.sceneStates.clear();
    // Each element as the package has it, but for what was changed by hand
    // the last time (v0.4.46 row 37), of what the show still has.
    this.elementPatches = new Map(Object.entries(this.rundownPlan()!.patches).filter(([key]) => this.hasPatched(key)));
    this.layPlan();
    this.keepByHand([]);
    this.takeGraphicsDown();
    if (this.tickerShow !== pkg.showId) this.setTicker({ ...asWrittenTicker(), tickerNews: this.tickerNews }, pkg.showId);
    this.libraryLevels.clear();
    this.showLength = null;
    this.fallbackActive = false;
    this.ftbActive = false;
    this.liveCaptions = [];
    this.dumped = [];
    this.airings = [];
    this.qualityProfile = pkg.qualityProfile ?? null;
    // Row 50: what the operator chose to show of this Mac was for the show
    // they had, not for whichever is loaded and calls an element the same.
    this.closePages((id) => this.pages.get(id) !== SCREEN);
    this.keepPagesInShow();
    this.unrecoverableItems.clear();
    // `enabled` is honoured (Prompt 11 WU1). It used to be ignored: every
    // rule loaded enabled, whatever the manifest said.
    for (const r of pkg.automation) this.automationRules.set(r.id, r.enabled);
  }

  /**
   * Review4 step 7b (the user's ruling of 2026-11-16 23:45 on step 7): a
   * restarted control plane adopts the show a running engine is playing.
   * Review4 1.2's split: the engine's hello is the truth for what is on air
   * (the clock, the View and Preview items, the overlays, the slate, whether
   * it records); the journal for the rundown (item states, graphics, ticker,
   * buses, guests, automation, snapshots, markers, the commanded stream).
   * Corrections: the View item is PLAYING (LIVE if the journal had it so);
   * any other PLAYING item is DONE, since its end may have passed unheard.
   * The version is max(journal, engine's last applied) + 1, so it never goes
   * back for the shell, the bridge or the audit log. Returns what it
   * corrected, for the adoption's audit row.
   */
  adopt(pkg: PackageInfo, hello: EngineHelloFrame, journal: Record<string, unknown>, nowMs: number): {
    correctedToDone: string[];
    recordMismatch: boolean;
  } {
    const j = journal;
    const journalVersion = this.stateVersion;
    // v0.4.46 row 44: what the engine was loaded without, wherever those files are now.
    if (Array.isArray(j.missing)) pkg.missing = new Map((j.missing as Array<[string, MissingAsset]>).filter(([id]) => pkg.assets.has(id)));
    this.loadPackage(pkg);
    this.showState = "RUNNING";
    this.packageLoadStateVersion = hello.package?.loadStateVersion ?? null;
    this.preflightWarnings = ["preflight not re-run: the show was adopted from a running engine after a control-plane restart"];
    // On air: the engine's.
    this.viewItem = hello.viewItem;
    this.viewItemStartFrame = hello.viewItem === null ? null : hello.viewItemStartFrame;
    // v0.4.42 row 4: the log starts with the engine's item, on its own timeline.
    if (hello.viewItem !== null && hello.viewItemStartFrame !== null) {
      this.noteAiring(hello.viewItem, hello.viewItemStartFrame, hello.viewItemStartFrame);
    }
    this.previewItem = hello.previewItem;
    this.visibleOverlays = new Set(hello.visibleOverlays);
    this.fallbackActive = hello.fallbackActive;
    if (hello.masterFrame !== null) {
      this.lastKnownMasterFrame = hello.masterFrame;
      this.lastKnownMasterFrameAtMs = nowMs;
      this.masterClockAdvancing = hello.showRunning;
    }
    // The take's wall time, back-computed from the engine's clock, so a
    // later resync's viewItemEnd is right (the adopting one sends none).
    this.viewItemTakenAtMs =
      hello.viewItem !== null && hello.masterFrame !== null && hello.viewItemStartFrame !== null
        ? nowMs - ((hello.masterFrame - hello.viewItemStartFrame) * 1000) / pkg.houseRate
        : null;
    // The rundown: the journal's, corrected.
    const correctedToDone: string[] = [];
    const states = (j.itemStates ?? {}) as Record<string, ItemState>;
    for (const [id, st] of Object.entries(states)) {
      if (!pkg.items.has(id) || id === hello.viewItem) continue;
      if (st === "PLAYING") {
        this.itemStates.set(id, "DONE");
        correctedToDone.push(id);
      } else this.itemStates.set(id, st);
    }
    if (hello.viewItem !== null && pkg.items.has(hello.viewItem)) {
      this.itemStates.set(hello.viewItem, states[hello.viewItem] === "LIVE" ? "LIVE" : "PLAYING");
    }
    const map = <V>(v: unknown): Map<string, V> => new Map(Object.entries((v ?? {}) as Record<string, V>));
    this.graphics = map(j.graphics);
    // SPEC v0.4.44 row 5: the elements' on-air changes are the journal's (the
    // hello does not carry them). The adopting resync sends them, so the
    // engine keeps what it airs. One that does not read, or names an element
    // this package does not declare, is dropped.
    // A scene's own (`<scene>/<element>`, v0.4.46 row 22) is kept when that
    // scene declares the element.
    for (const [id, patch] of Object.entries((j.elementPatches ?? {}) as Record<string, unknown>)) {
      const parsed = ElementPatchSchema.safeParse(patch);
      if (parsed.success && this.hasPatched(id)) this.elementPatches.set(id, parsed.data);
    }
    this.layPlan();
    this.breakingVisible = j.breakingVisible === true;
    this.ftbActive = j.ftbActive === true;
    this.breakingFields = (j.breakingFields ?? null) as typeof this.breakingFields;
    this.setTicker(tickerOf(j), pkg.showId);
    this.audioBuses = map(j.audioBuses);
    // v0.4.46 row 17: kept by the adopted engine; one naming no item of this
    // package, or no level, is dropped.
    for (const [id, db] of Object.entries((j.libraryLevels ?? {}) as Record<string, unknown>)) {
      if (pkg.items.has(id) && typeof db === "number" && Number.isFinite(db) && db >= -60 && db <= 12) this.libraryLevels.set(id, db);
    }
    // v0.4.46 row 21: the operator's planned length, if it reads as one.
    if (typeof j.showLength === "number" && Number.isInteger(j.showLength) && j.showLength >= 1) this.showLength = j.showLength;
    this.guests = map(j.guests);
    // Kept by a control plane from before row 92, when who joined was heard.
    for (const g of this.guests.values()) g.letIn ??= true;
    // v0.4.46 row 28: the pages the adopted engine has open.
    for (const [id, url] of Object.entries((j.pages ?? {}) as Record<string, unknown>)) {
      if (typeof url === "string" && isPageAddress(url)) this.pages.set(id, url);
    }
    for (const id of Array.isArray(j.seeThroughPages) ? j.seeThroughPages : []) if (this.pages.has(id)) this.seeThroughPages.add(id);
    this.keepPagesInShow();
    this.automationHold = j.automationHold === true;
    for (const [id, on] of Object.entries((j.automationRules ?? {}) as Record<string, boolean>)) {
      if (this.automationRules.has(id)) this.automationRules.set(id, on === true);
    }
    this.snapshots = map(j.snapshots);
    if (Array.isArray(j.markers)) this.markers = j.markers as typeof this.markers;
    // Outputs: what the engine does is the truth for recording; the stream's
    // commanded state is the journal's, and §10.1.4's correction reconciles
    // it against the engine's reports as it would any belief.
    const journalRecording = j.recordState === "recording";
    this.recordState = hello.recording ? "recording" : "idle";
    if (j.streamState === "idle" || j.streamState === "live" || j.streamState === "held") this.streamState = j.streamState as StreamState;
    this.stateVersion = Math.max(journalVersion, hello.lastAppliedStateVersion) + 1;
    return { correctedToDone, recordMismatch: journalRecording !== hello.recording };
  }

  /** Where the show has its ticker: the overlays it is in, and the speed it
   * gives it (§6.5: 4 pixels a frame where it says none). */
  private tickerInShow(): { overlays: string[]; showSpeed: number } {
    const at = [...(this.pkg?.overlayElements ?? [])].filter(([, els]) => els.some((e) => e.kind === "ticker"));
    const all = [...at.flatMap(([, els]) => els), ...[...(this.pkg?.scenes.values() ?? [])].flatMap((s) => s.elements ?? [])].filter((e) => e.kind === "ticker");
    const speed = all.map((e) => e.fields?.speedPxPerFrame).find((v): v is number => typeof v === "number" && v > 0);
    return { overlays: at.map(([id]) => id), showSpeed: speed ?? 4 };
  }

  /** The ticker as it was left, or as a show is written, for the show it is of. */
  setTicker(t: TickerState, showId: string | null): void {
    Object.assign(this, tickerJournal(t));
    this.tickerShow = showId;
  }

  /** A load and an unload leave the render node with no graphic up. */
  private takeGraphicsDown(): void {
    this.graphics.clear();
    this.breakingVisible = false;
    this.breakingFields = null;
  }

  unloadPackage(): void {
    this.pkg = null;
    this.writtenItems = new Map();
    this.written = { scenes: new Map(), elements: new Map(), assets: new Map(), browsers: new Map() };
    this.mediaReports = new Map();
    this.slidesAt = [];
    this.clipsOnAir = [];
    this.undoList = [];
    this.redoList = [];
    this.showState = "UNLOADED";
    this.liveCaptions = [];
    this.dumped = [];
    this.airings = [];
    this.viewItem = null;
    this.tbar = null;
    this.viewItemTakenAtMs = null;
    this.packageLoadStateVersion = null;
    this.previewItem = null;
    this.itemStates.clear();
    this.sceneStates.clear();
    this.elementOverrides.clear();
    this.elementPatches.clear();
    this.libraryLevels.clear();
    this.showLength = null;
    this.closePages(() => false);
    this.takeGraphicsDown();
    this.visibleOverlays.clear();
    this.overlayAnimation.clear();
    this.automationRules.clear();
    this.fallbackActive = false;
    this.ftbActive = false;
  }

  // -- status / snapshots for persistence and the health endpoint ---------------

  /**
   * SPEC §10.4 requires seven things: show load state, master clock state,
   * render node health, stream health, recording health, preflight state,
   * last error. `renderNode` is supplied by the caller because the engine
   * report lives in the telemetry cache, not in this object.
   */
  /**
   * The live sources an item puts on air (board v2): a live item's own
   * source, and every camera, guest and web page element of its scene, as the
   * engine names them on its `liveInputs` lines (`camera:<id>`, `guest:<id>`,
   * `browser:<id>`).
   */
  sourcesOf(itemId: string | null): string[] {
    if (itemId === null || !this.pkg) return [];
    const item = this.pkg.items.get(itemId);
    if (!item) return [];
    const out = new Set<string>();
    if (item.sourceId) out.add(item.sourceId);
    for (const el of this.picturesOf(item.sceneRef)) {
      if (el.cameraId) out.add(`camera:${el.cameraId}`);
      if (el.guestId) out.add(`guest:${el.guestId}`);
      if (el.browserId) out.add(`browser:${el.browserId}`);
    }
    return [...out];
  }

  /**
   * v0.4.46 row 73: the live sources there are, as the render node's last
   * report has them, each with whether it is lost; null with no report.
   */
  private live: ReadonlyMap<string, boolean> | null = null;

  /** What the render node says of its live sources; null when it is not there to say. */
  noteLive(inputs: ReadonlyArray<{ source: string; lost: boolean }> | null): void {
    this.live = inputs && new Map(inputs.map((i) => [i.source, i.lost]));
  }

  /** The cameras and guests that fill the picture of each item that has one, until the show changes. */
  private filling: { at: number; of: Map<string, string[]> } = { at: -1, of: new Map() };

  /** The cameras and guests that fill an item's picture: what the slate is for when they are lost (SPEC §10.3). */
  private filledBy(itemId: string): string[] {
    if (this.filling.at !== this.stateVersion) this.filling = { at: this.stateVersion, of: new Map() };
    const known = this.filling.of.get(itemId);
    if (known) return known;
    const out = this.whoIsSeenIn(itemId).filter((s) => s.full);
    this.filling.of.set(itemId, [...new Set(out.map((s) => s.source))]);
    return this.filling.of.get(itemId)!;
  }

  /** The cameras and guests the viewers would see in an item, in the scenes in its scene too, each with whether it is all of the picture. */
  private whoIsSeenIn(itemId: string): Array<{ source: string; full: boolean }> {
    const item = this.pkg?.items.get(itemId);
    const out: Array<{ source: string; full: boolean }> = [];
    if (item?.sourceId && /^(camera|guest):/.test(item.sourceId)) out.push({ source: item.sourceId, full: true });
    const add = (sceneId: string, [x, y, w, h]: readonly [number, number, number, number], deep: number): void => {
      for (const e of deep > 8 ? [] : this.sceneElementsView(sceneId)) {
        if (!e.visible || e.opacity <= 0 || !e.source) continue;
        const at = [x + e.box.x * w, y + e.box.y * h, e.box.w * w, e.box.h * h] as const;
        if (e.source.kind === "scene") add(e.source.id, at, deep + 1);
        const full = at[0] <= 0.01 && at[1] <= 0.01 && at[0] + at[2] >= 0.99 && at[1] + at[3] >= 0.99;
        if (e.source.kind === "camera" || e.source.kind === "guest") out.push({ source: `${e.source.kind}:${e.source.id}`, full });
      }
    };
    if (item?.sceneRef) add(item.sceneRef, [0, 0, 1, 1], 0);
    return out;
  }

  /** The guests who are here and the viewers see in an item. */
  private guestsSeenIn(itemId: string | null): GuestState[] {
    const seen = itemId === null ? [] : this.whoIsSeenIn(itemId);
    return seen.flatMap(({ source }) => (source.startsWith("guest:") ? (this.guests.get(source.slice("guest:".length)) ?? []) : []));
  }

  /**
   * The cameras and guests that fill the item's picture and are not there. None
   * while nobody can say. A guest nothing is known of has not joined.
   */
  notThere(itemId: string): string[] {
    const live = this.live;
    return live === null ? [] : this.filledBy(itemId).filter((source) => live.get(source) ?? source.startsWith("guest:"));
  }

  /** The items that would put the slate up now, for the board to say so on them. */
  itemsNotThere(): { itemId: string; sources: string[] }[] {
    if (this.live === null) return [];
    return [...(this.pkg?.items.keys() ?? [])].map((itemId) => ({ itemId, sources: this.notThere(itemId) })).filter((i) => i.sources.length > 0);
  }

  /**
   * Refuses an item that would interrupt the show with the slate (v0.4.46 row
   * 73): the camera or the guest that is all of its picture is not there. The
   * one that is on the air already is not asked again.
   */
  requireLiveThere(itemRef: string): void {
    const [source] = this.notThere(itemRef);
    if (source === undefined || itemRef === this.viewItem) return;
    const id = source.slice(source.indexOf(":") + 1);
    const why = source.startsWith("guest:")
      ? `${this.guests.get(id)?.displayName ?? "the guest"} is not connected`
      : "the camera gives no picture";
    throw new CpError("E_FORBIDDEN_STATE", `${why}: this would put the slate on air`, { notThere: this.notThere(itemRef) });
  }

  /** Board v2: start or clear the outputs' live-since clocks from the
   *  operator's view of them. Idempotent; the tick calls it. */
  noteOutputs(now: number = Date.now()): void {
    const rec = this.publicRecord(now).state === "recording";
    const live = this.publicStream(now).state === "live";
    if (rec && this.recordLiveSinceMs === null) this.recordLiveSinceMs = now;
    if (!rec) this.recordLiveSinceMs = null;
    if (live && this.streamLiveSinceMs === null) this.streamLiveSinceMs = now;
    if (!live) this.streamLiveSinceMs = null;
  }

  /**
   * The snapshot for `GET /status`, which asks for no token: without what the
   * operator wrote to a guest (v0.4.46 row 93). It goes to who has signed in.
   */
  publicStatus(renderNode?: Parameters<ControlPlaneState["statusSnapshot"]>[0]): Record<string, unknown> {
    const all = this.statusSnapshot(renderNode);
    return { ...all, guests: (all["guests"] as Array<Record<string, unknown>>).map(({ message: _, ...g }) => g) };
  }

  statusSnapshot(
    renderNode: { connected: boolean; clockState: string; lastAppliedStateVersion: number | null } = {
      connected: false,
      clockState: "UNKNOWN",
      lastAppliedStateVersion: null,
    },
  ): Record<string, unknown> {
    return {
      showState: this.publicShowState(),
      package: this.pkg ? { path: this.pkg.packagePath } : null,
      preflightPassed: this.airReady(),
      masterClockState: renderNode.clockState,
      renderNode,
      directivesDropped: this.directivesDropped,
      stateVersion: this.stateVersion,
      viewItem: this.viewItem,
      // SPEC §5.9.4's start frame, for an operator surface's on-air clock
      // (board v2; the render node's resync already carried it).
      viewItemStartFrame: this.viewItem === null ? null : this.viewItemStartFrame,
      previewItem: this.previewItem,
      previewPlaying: this.previewPlaying(),
      // v0.4.46 row 9: the take in the hand on the T-bar, if any.
      tbar: this.tbar,
      // v0.4.46 row 11: who the mic is talking to, off the air, if anyone.
      talkback: this.talkback === null ? null : { guestId: this.talkback.guestId },
      // v0.4.46 row 14: how far behind the audience is (0: live, or no stream).
      streamDelaySeconds: this.streamState === "live" ? this.streamDelaySeconds : 0,
      // v0.4.46 row 83: whether the captions go out in the stream; row 85: and
      // how it is with what writes down what is said.
      captions: { ...this.captionsOut, hears: this.hears },
      // Board v2: the live sources on the View and in the Preview, and the
      // buses' and guests' mutes (an open mic in the View's scene is on air).
      viewSources: this.sourcesOf(this.viewItem),
      previewSources: this.sourcesOf(this.previewItem),
      audioBuses: Object.fromEntries([...this.audioBuses].map(([bus, b]) => [bus, { muted: b.muted, gainDb: b.gainDb ?? null }])),
      // v0.4.46 row 17: the library's own level in each item that sets one.
      libraryLevels: Object.fromEntries(this.libraryLevels),
      guests: [...this.guests.values()].map((g) => ({ guestId: g.guestId, displayName: g.displayName ?? null, muted: g.muted, letIn: g.letIn, message: g.message ?? null })),
      visibleOverlays: Array.from(this.visibleOverlays),
      fallbackActive: this.fallbackActive,
      // The operator's view (2026-12-01): STARTING until the engine reports
      // the output, FAILED with a reason; the commanded belief is beside it.
      recordState: this.publicRecord().state,
      streamState: this.publicStream().state,
      recordFailure: this.publicRecord().reason,
      streamFailure: this.publicStream().reason,
      commandedRecordState: this.recordState,
      commandedStreamState: this.streamState,
      engineRefusal: this.engineRefusal === null ? null : { ...this.engineRefusal },
      automationHold: this.automationHold,
      qualityProfile: this.qualityProfile,
      lastError: this.lastError,
      alerts: this.alerts.map((a) => ({ ...a })),
      health: { ...this.health },
    };
  }

  /** Section 10.1 control-plane-owned field, read from the loaded manifest. */
  qualityProfile: string | null = null;

  manifestIdentity(): ManifestIdentity | null {
    if (!this.pkg) return null;
    return {
      packagePath: this.pkg.packagePath,
      showId: this.pkg.showId,
      // The LOADED package's version, not a constant. This reported "0.3"
      // for every package, including v0.4 ones — /status is where an operator
      // checks what is actually loaded, so a constant there is a lie with an
      // audience.
      manifestVersion: this.pkg.manifestVersion,
    };
  }

  static isShowState(v: string): v is ShowState {
    return (SHOW_STATES as readonly string[]).includes(v);
  }
}
