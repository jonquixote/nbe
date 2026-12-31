//! Wire protocol per SPEC v0.3.1 Sections 5.4 and 16.
//! Envelope, roles, error-code registry, and zod payload schemas.

import { LINK_TTL_DEFAULT_SEC, LINK_TTL_MAX_SEC, LINK_USES_DEFAULT, LINK_USES_MAX } from "./guest-links.js";
import { z } from "zod";

export const PROTOCOL_VERSION = "0.3" as const;
export const WS_PATH = "/nbe/v0.3" as const;
export const DEFAULT_PORT = 8462;

// ---------------------------------------------------------------------------
// Roles (SPEC 5.3)
// ---------------------------------------------------------------------------

export const RoleSchema = z.enum(["monitor", "operator", "producer", "admin", "render"]);
export type Role = z.infer<typeof RoleSchema>;

// ---------------------------------------------------------------------------
// Error codes (Section 16 registry — every code, no omissions)
// ---------------------------------------------------------------------------

export const ErrorCodeSchema = z.enum([
  "E_BAD_PAYLOAD",
  "E_FORBIDDEN_STATE",
  "E_NOT_FOUND",
  "E_ASSET_MISSING",
  "E_DECODE",
  "E_ENGINE",
  "E_VERSION_CONFLICT",
  "E_UNSUPPORTED",
  "E_UNSUPPORTED_FEATURE",
  "E_AUTH",
  "E_NO_HARDWARE_ENCODER",
  "E_NETWORK",
  "E_PREFLIGHT_FAILED",
  "E_AUDIO",
  "E_DISK",
  "E_TIMEOUT",
  "E_TURN",
  "E_ICE",
  "E_RATE_LIMITED",
  "E_NO_ZEROCOPY",
  "E_RECOVERING",
  "E_NO_PACKAGE",
  "E_FALLBACK_MISSING",
  "E_IO",
  "E_RECORD_TIMEOUT",
  "E_AAC_UNAVAILABLE",
  "E_RECORD_INPUT",
]);
export type ErrorCode = z.infer<typeof ErrorCodeSchema>;

/** Error thrown by command handlers; becomes the Section 5.4 error response. */
export class CpError extends Error {
  readonly code: ErrorCode;
  /**
   * Machine-readable detail for a caller that must act on the error rather
   * than display it. Additive: the §5.4 envelope defines `error` as
   * `{code, message}`, so a client that ignores this sees no change.
   */
  readonly details?: Record<string, unknown>;
  constructor(code: ErrorCode, message: string, details?: Record<string, unknown>) {
    super(message);
    this.name = "CpError";
    this.code = code;
    if (details !== undefined) this.details = details;
  }
}

// ---------------------------------------------------------------------------
// Envelope (Section 5.4)
// ---------------------------------------------------------------------------

export const EnvelopeSchema = z
  .object({
    v: z.literal(PROTOCOL_VERSION),
    id: z.string().uuid(),
    command: z.string().min(1),
    payload: z.record(z.unknown()),
    baseStateVersion: z.number().int().nonnegative().optional(),
  })
  .strict();
export type Envelope = z.infer<typeof EnvelopeSchema>;

export interface SuccessResponse {
  v: typeof PROTOCOL_VERSION;
  requestId: string;
  status: "ok";
  stateVersion: number;
  data: Record<string, unknown>;
}

export interface ErrorResponse {
  v: typeof PROTOCOL_VERSION;
  requestId: string;
  status: "error";
  stateVersion: number;
  error: { code: ErrorCode; message: string; details?: Record<string, unknown> };
}

export function okResponse(requestId: string, stateVersion: number, data: Record<string, unknown> = {}): SuccessResponse {
  return { v: PROTOCOL_VERSION, requestId, status: "ok", stateVersion, data };
}

export function errorResponse(
  requestId: string,
  stateVersion: number,
  code: ErrorCode,
  message: string,
  details?: Record<string, unknown>,
): ErrorResponse {
  return {
    v: PROTOCOL_VERSION,
    requestId,
    status: "error",
    stateVersion,
    error: details === undefined ? { code, message } : { code, message, details },
  };
}

// ---------------------------------------------------------------------------
// Shared payload fragments
// ---------------------------------------------------------------------------

const gainDb = z.number().min(-60).max(12);
const rampMs = z.number().min(5).max(50);
/**
 * What is in the Preview once a take has emptied it (v0.4.46 row 75): `next`,
 * the scene that comes after the one taken and can be shown, else the one that
 * left the View; `nothing`. Without it a take does as the last one that said,
 * so that a take by a rule or a deck key leaves the board as its own do.
 */
export const ReadySchema = z.enum(["next", "nothing"]);
/** A wipe's edge direction (v0.4.43 row 1): which way the edge travels. */
export const WipeDirectionSchema = z.enum(["right", "left", "down", "up"]);
/** A dip's colour (v0.4.46 row 20): `#rrggbb`. */
/** The form of the opening a wipe makes (v0.4.46 row 61). */
export const WipeShapeSchema = z.enum(["edge", "diagonal", "circle", "clock", "doors", "blinds"]);
export const DipColorSchema = z.string().regex(/^#[0-9a-fA-F]{6}$/);
const id = z.string().min(1);
/**
 * A guest's name is their path at the media server (§9.6.1), so it is one as
 * the manifest writes its ids, and never another's: no path below, and not the
 * return of the guest named before `-return` (v0.4.46 row 81).
 */
const guestName = z.string().regex(/^(?!.*\.\.)(?!.*-return$)[A-Za-z0-9._-]+$/, "a guest's name is letters, numbers, dots, dashes and underscores, and does not end in -return");
/** How long a graphic stays up before it goes by itself, in seconds (v0.4.46 row 34). */
const graphicSeconds = z.number().min(1).max(600).optional();
/**
 * Why the render node could not read `payload` back, or null when it can. Much
 * of what a command brings is held and sent again with every resync, and a
 * resync that does not read leaves a restarted engine with no show. Its JSON
 * reader (serde_json) stops 128 levels down and refuses half a surrogate pair,
 * both of which JavaScript lets through.
 */
export function unreadable(payload: unknown): string | null {
  const left: Array<[value: unknown, depth: number]> = [[payload, 0]];
  while (left.length > 0) {
    const [value, depth] = left.pop()!;
    if (typeof value === "string" && /\p{Surrogate}/u.test(value)) return "its text has half of a surrogate pair in it";
    if (typeof value !== "object" || value === null) continue;
    if (depth >= 64) return "it nests more than 64 levels deep";
    for (const [key, x] of Object.entries(value)) left.push([key, depth], [x, depth + 1]);
  }
  return null;
}

/** Where a graphic stands over the others: a number the render node reads as an integer. */
const graphicZ = z.number().int().min(-100_000).max(100_000).optional();
/** The words of a graphic given to a scene: journaled with the running order, so of a bounded size. */
/** v0.4.46 row 36: a file's name in a show's media folder: one plain name of a kind the show can play. */
export const MEDIA_FILE = /^[A-Za-z0-9][A-Za-z0-9._-]{0,122}\.(mp4|mov|m4v|png|json|csv)$/;
/** v0.4.46 row 44: and a sound's, which stands in for one the show is without. */
export const SOUND_FILE = /^[A-Za-z0-9][A-Za-z0-9._-]{0,122}\.(wav|mp3|m4a|aif|aiff)$/;

const sceneGraphicFields = z.record(z.unknown()).refine((f) => JSON.stringify(f).length <= 4_000, { message: "the words of one graphic are at most 4000 characters" });

const mediaFile = z.string().regex(MEDIA_FILE);
/** What the operator calls it. */
const givenName = z.string().trim().min(1).max(200);

/** v0.4.46 row 37: an id that a command makes something of, as the manifest's `Id`: an element's change in one scene is keyed `<scene>/<element>`. */
const madeId = z.string().regex(/^[A-Za-z0-9][A-Za-z0-9_.-]*$/).max(128);
/** v0.4.46 row 39: an input of the show: its microphone, or one of its cameras. */
const inputId = z
  .string()
  .max(135)
  .regex(/^(mic|camera:[A-Za-z0-9][A-Za-z0-9_.-]*)$/, { message: "an input is `mic` or `camera:<cameraId>`" });
/** One of this Mac's cameras or microphones by its id, `auto` for the one macOS would give, or `none`. */
const deviceId = z.string().min(1).max(256);
/** What the operator set of an input. No `device`: the one the render node was started with. */
/** v0.4.46 row 56: how the microphone sounds. A key left out is as it comes. */
const voiceSound = {
  hissOff: z.boolean().optional(),
  tone: z.enum(["natural", "clear", "warm"]).optional(),
  even: z.enum(["off", "gentle", "firm"]).optional(),
};
export const InputSettingSchema = z.object({ device: deviceId.optional(), mirror: z.boolean(), ...voiceSound }).strict();
export type InputSetting = z.infer<typeof InputSettingSchema>;
/** Where an element is, the whole View being 0 to 1 each way: the manifest's ranges. */
/** How far a box may lie from the frame and how large it may be, in frames: something small in a group is a large part of it, and the other way round (v0.4.46 row 60). */
export const BOX_MOST = 100;
const side = z.number().min(-BOX_MOST).max(BOX_MOST);
const length = z.number().min(0).max(BOX_MOST);
export const ElementBoxSchema = z
  .object({ x: side, y: side, w: length, h: length })
  .strict();
/** What an element made on the board shows: a camera, a guest, a web page, or a window or screen of this Mac by its id, a file put into the show by its own, or (v0.4.46 row 60) another scene of the show by its. */
export const ElementSourceSchema = z.object({ kind: z.enum(["camera", "guest", "browser", "screen", "media", "scene"]), id: madeId }).strict();
/** How loud an element's own sound is in a scene, and whether it is on (SPEC §7.4, v0.4.46 row 67). */
export const soundSchema = z.object({ gainDb: z.number().min(-60).max(12).optional(), muted: z.boolean().optional() }).strict();

/** The most letters of a frame's heading, and of its text. */
export const [HEADING_MOST, FRAME_TEXT_MOST] = [160, 800];
const [colour, part] = [z.string().regex(/^#[0-9a-fA-F]{6}$/), z.number().min(0).max(1)];
/**
 * The frame a picture wears (SPEC §7.19, v0.4.46 row 69), the manifest's
 * `$defs.Frame`: an edge, a ground, and words of its own. A box over a
 * shoulder is a picture in one, or words alone.
 */
export const frameSchema = z
  .object({
    color: colour, // of its edge
    width: part,
    corners: part,
    panel: colour, // of the ground
    opacity: part,
    accent: colour.nullable(), // of the band its heading is on; null: on the ground
    shadow: part,
    heading: z.string().max(HEADING_MOST),
    text: z.string().max(FRAME_TEXT_MOST),
    whole: z.boolean(), // all of the picture is seen; else it fills its place
    font: z.enum(["house", "show"]),
  })
  .strict();
const someOfAFrame = frameSchema.partial();
/** What is said of a frame: the rest is as it was, or not there. */
export type FramePart = z.infer<typeof someOfAFrame>;
export type Frame = z.infer<typeof frameSchema>;
/** A frame of which nothing is there: the manifest's defaults. */
export const NO_FRAME: Frame = {
  color: "#ffffff", width: 0, corners: 0, panel: "#0b0e13", opacity: 0, accent: null, shadow: 0, heading: "", text: "", whole: false, font: "house",
};

/**
 * How a chart is shown (SPEC §7.20, v0.4.46 row 70), the manifest's
 * `$defs.Chart`: each of its lines in a panel of its own, or all of them in
 * one; and which of them, by their ids: null for all.
 */
export const chartSchema = z
  .object({ look: z.enum(["panels", "combined"]), lines: z.array(z.string().min(1).max(200)).min(1).max(8).nullable() })
  .strict();
const someOfAChart = chartSchema.partial();
/** What is said of a chart: the rest is as it was. */
export type ChartPart = z.infer<typeof someOfAChart>;
export type Chart = z.infer<typeof chartSchema>;
/** A chart of which nothing is said: the manifest's defaults. */
export const PLAIN_CHART: Chart = { look: "panels", lines: null };

/** v0.4.46 row 60: what is in a group, by the ids it has in its scene. */
const inGroup = z.array(id).min(1).max(1_000);

/** The most pictures a slideshow has (the manifest's `$defs.Slides`). */
export const SLIDES_MAX = 100;
/** How a slideshow goes (SPEC §7.17), but for which pictures it has. */
const slidesWay = {
  seconds: z.number().min(0.5).max(3_600),
  change: z.enum(["cut", "mix", "slide"]),
  changeSeconds: z.number().min(0).max(10),
  loop: z.boolean(),
  hideWhenDone: z.boolean(),
  byHand: z.boolean(),
  fill: z.boolean(),
};
/** v0.4.46 row 62: a slideshow made or changed on the board, whole. */
export const SlidesSchema = z.object({ assetIds: z.array(madeId).min(1).max(SLIDES_MAX), ...slidesWay }).strict();
export type Slides = z.infer<typeof SlidesSchema>;
/** What a slideshow that says no more goes by: the manifest's defaults. */
export const PLAIN_SLIDES: Omit<Slides, "assetIds"> = { seconds: 5, change: "mix", changeSeconds: 0.5, loop: true, hideWhenDone: false, byHand: false, fill: false };
/** What a command says of a slideshow: its pictures, in their order, each one the show has or a file of its media folder; and how it goes. */
const slidesPictures = z.array(z.union([z.object({ assetId: id }).strict(), z.object({ file: mediaFile, name: givenName }).strict()])).min(1).max(SLIDES_MAX);
const askedSlides = z.object(slidesWay).partial().extend({ pictures: slidesPictures.optional() }).strict();
export type AskedSlides = z.infer<typeof askedSlides>;
/** v0.4.46 row 84, §12.8.2: what a clip does after its last picture. */
export const AtEndSchema = z.enum(["stay", "hide", "again"]);
export type AtEnd = z.infer<typeof AtEndSchema>;
/** How something new comes into a scene; of a file (v0.4.46 row 86), also what a video does after its last picture, and `fill`: its picture covers the whole View, and what is too much of it is outside. */
const asked = {
  box: ElementBoxSchema.optional(),
  audio: soundSchema.optional(),
  frame: someOfAFrame.optional(),
  chart: someOfAChart.optional(),
  atEnd: AtEndSchema.optional(),
  fill: z.literal(true).optional(),
};
/** What a command asks to be in a scene: something that is in it now (a group, with these in it from now on; a slideshow, going this way), some of it as one group, a new slideshow, something another scene has, something new, a file of the show's media folder, or (v0.4.46 row 69) words in a frame. What is new may come in a frame. */
export const AskedElementSchema = z.union([
  z.object({ id, children: inGroup.optional(), slides: askedSlides.optional() }).strict(),
  z.object({ group: inGroup }).strict(),
  z.object({ slides: askedSlides.required({ pictures: true }), box: ElementBoxSchema.optional(), frame: someOfAFrame.optional() }).strict(),
  z.object({ id, of: id }).strict(),
  z.object({ source: ElementSourceSchema, ...asked }).strict(),
  z.object({ file: mediaFile, name: givenName, ...asked }).strict(),
  z.object({ frame: someOfAFrame, box: ElementBoxSchema.optional() }).strict(),
]);
export type AskedElement = z.infer<typeof AskedElementSchema>;
/** The most elements a command may put in one scene. */
export const SCENE_ELEMENTS_MAX = 24;
/** What is in a scene, the lowest first. */
const sceneElements = z.array(AskedElementSchema).max(SCENE_ELEMENTS_MAX);
/** A graphic that comes in with a scene and goes with it (v0.4.46 row 34). */
const sceneGraphic = z.object({ templateId: id, fields: sceneGraphicFields, seconds: graphicSeconds }).strict();
/** The most scenes one story brings (v0.4.46 row 68). */
export const STORY_MAX = 12;

/**
 * Whether `url` is a page on the web (v0.4.46 row 28): http or https, with a
 * host, and nothing a line-based protocol could trip on. Nothing else reaches
 * the web page helper: no file of this Mac's, no script. The render node
 * checks the same (`page::is_web_address`).
 */
export function isWebAddress(url: string): boolean {
  return /^https?:\/\/[^/?#\s]/i.test(url) && !/[\s\u0000-\u001f\u007f-\u009f]/.test(url) && URL.canParse(url);
}
/**
 * The address of what this Mac shows (v0.4.46 row 50): a window, an app or a
 * whole screen, which the operator chooses in macOS's own list. It is the
 * same for all of them: which one it is, only that list can say, so neither a
 * show nor a command can name one.
 */
export const SCREEN = "screen:";
/** What a page may open (the render node's `page::is_page_address`). */
export const isPageAddress = (url: string): boolean => url === SCREEN || isWebAddress(url);
const pageAddress = z.string().max(2048).refine(isPageAddress, { message: "a web page opens http and https addresses" });

/**
 * A caption cue's text (SPEC §16.11 `caption.cue`, v0.4.42 row 2): one or two
 * lines split at "\n", each of 1 to 42 characters once trimmed (42 is the
 * broadcast caption line), and no control character but that "\n". The
 * engine escapes what WebVTT reads as markup; it is never refused for it.
 */
export const CAPTION_LINE_MAX = 42;
export const CAPTION_MIN_MS = 500;
export const CAPTION_MAX_MS = 15_000;
export const CAPTION_DEFAULT_MS = 4000;
const captionText = z
  .string()
  .refine((t) => !/[\u0000-\u0009\u000b-\u001f\u007f-\u009f]/.test(t), {
    message: "caption text carries a control character (only \\n, between two lines, is allowed)",
  })
  .refine((t) => t.split("\n").length <= 2, { message: "a caption is one or two lines" })
  .refine((t) => t.split("\n").every((l) => l.trim().length > 0), { message: "a caption line is empty" })
  .refine((t) => t.split("\n").every((l) => [...l.trim()].length <= CAPTION_LINE_MAX), {
    message: `a caption line is at most ${CAPTION_LINE_MAX} characters`,
  });

const transformSchema = z
  .object({
    x: z.number().optional(),
    y: z.number().optional(),
    w: z.number().optional(),
    h: z.number().optional(),
    crop: z
      .object({
        u: z.number().optional(),
        v: z.number().optional(),
        w: z.number().optional(),
        h: z.number().optional(),
      })
      .strict()
      .optional(),
  })
  .strict();

const boxShape = {
  x: side.optional(),
  y: side.optional(),
  w: length.optional(),
  h: length.optional(),
};

/** What of a picture's background is taken out of it (SPEC §7.11): the manifest's `$defs.ChromaKey`, each key by itself. */
const chromaKeyPatchSchema = z
  .object({
    enabled: z.boolean().optional(),
    color: z.enum(["green", "blue", "custom"]).optional(),
    customColorHex: z.string().regex(/^#[0-9a-fA-F]{6}$/).optional(),
    tolerance: z.number().min(0).max(1).optional(),
    softness: z.number().min(0).max(1).optional(),
    spillSuppression: z.number().min(0).max(1).optional(),
    edgeFeather: z.number().min(0).max(1).optional(),
    garbageMatte: z.object(boxShape).strict().optional(),
  })
  .strict();

/** The part of a picture that is shown (`$defs.Transform.crop`). A side of nothing would show one line of it, drawn out. */
const cropSchema = z
  .object({
    u: z.number().min(0).max(1).optional(),
    v: z.number().min(0).max(1).optional(),
    w: z.number().min(0.01).max(1).optional(),
    h: z.number().min(0.01).max(1).optional(),
  })
  .strict();
export type Crop = z.infer<typeof cropSchema>;

/** How a picture looks beside what is in it (SPEC §7.18, v0.4.46 row 66): the manifest's `$defs.Effects`. One at 0 does nothing. */
const [eitherWay, some] = [z.number().min(-1).max(1).optional(), z.number().min(0).max(1).optional()];
const effectsSchema = z
  .object({ brightness: eitherWay, contrast: eitherWay, saturation: eitherWay, warmth: eitherWay, sharpness: some, blur: some, corners: some })
  .strict();
export type Effects = z.infer<typeof effectsSchema>;

/** How an element comes into a picture, and leaves it the same way (SPEC §7.4, v0.4.46 row 65). */
const entranceShape = { kind: z.enum(["cut", "fade", "slide", "grow"]), durationFrames: z.number().int().min(1).max(600) };
export type Entrance = z.infer<z.ZodObject<typeof entranceShape>>;

/**
 * SPEC v0.4.44 row 5: what `element.toggle` and `element.set` changed on an
 * element, as the control plane keeps it, journals it and sends it in
 * `show.resync`'s `elementPatches`. `transform` is the element's whole box,
 * in the manifest's ranges (`$defs.Transform`), absent keys at its defaults.
 * The part of the picture that is shown is a field of its own, `crop` (row
 * 58 of v0.4.46), so that a move leaves it as it is; `chromaKey` (row 57) is
 * whole, whatever part of it a command named. `effects` (row 66), `audio`
 * (row 67), `frame` (row 69) and `chart` (row 70) have what was changed of
 * them, and no word on the rest.
 * The engine reads the same shape (`scene.rs` `ElementPatch::read`).
 */
export const ElementPatchSchema = z
  .object({
    visible: z.boolean().optional(),
    opacity: z.number().min(0).max(1).optional(),
    transform: z.object(boxShape).strict().optional(),
    crop: cropSchema.optional(),
    chromaKey: chromaKeyPatchSchema.required({ enabled: true }).optional(),
    effects: effectsSchema.optional(),
    audio: soundSchema.optional(),
    frame: someOfAFrame.optional(),
    chart: someOfAChart.optional(),
    entrance: z.object(entranceShape).strict().optional(),
    atEnd: AtEndSchema.optional(),
  })
  .strict();
export type ElementPatch = z.infer<typeof ElementPatchSchema>;
export type ChromaKey = NonNullable<ElementPatch["chromaKey"]>;
/** The fields of a change that are changed part by part: one part says nothing of another. */
export const IN_PARTS = ["effects", "audio", "frame", "chart"] as const satisfies ReadonlyArray<keyof ElementPatch>;

// ---------------------------------------------------------------------------
// Command payload schemas (Section 16 — one entry per command)
// ---------------------------------------------------------------------------

/** Review4 step 2: the ticker's caps (§16.7, the user's ruling of
 * 2026-11-16 23:45). */
export const TICKER_MAX_ITEMS = 30;
export const TICKER_MAX_CHARS = 120;
/** Pixels a frame: faster than this nobody reads it. */
export const TICKER_MOST_SPEED = 24;

/** An overlay's entry or exit animation (SPEC §16.6). The render node reads
 *  `durationFrames`; overlays animate linearly (SPEC §7.10), so `easing`
 *  and `delayFrames` are carried and not yet drawn. */
const OverlayAnimationSchema = z
  .object({
    durationFrames: z.number().int().min(1).optional(),
    delayFrames: z.number().int().min(0).optional(),
    easing: z.string().optional(),
  })
  .passthrough();

// v0.4.46 row 72, §13.6: a routine, as the board makes one and the journal keeps it.
export const ROUTINE_STEPS_MAX = 30;
/** The longest a step waits after the one before it: ten minutes. */
export const WAIT_MAX_MS = 600_000;
/** Its number: the key's, and a deck's. */
export const RoutineIdSchema = z.string().regex(/^[1-9]\d?$/);
export const RoutineNameSchema = z.string().trim().min(1).max(40);
export const RoutineStepSchema = z
  .object({ command: z.string().min(1).max(64), payload: z.record(z.unknown()).default({}), afterMs: z.number().int().min(0).max(WAIT_MAX_MS).optional() })
  .strict();
const whenOff = z.literal(true).optional();
/** What begins it by itself, while the show runs. `off`: not now, and it is kept. */
export const RoutineWhenSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("clock"), at: z.string().regex(/^([01]\d|2[0-3]):[0-5]\d$/), off: whenOff }).strict(),
  z.object({ kind: z.literal("started"), afterMs: z.number().int().min(1).max(86_400_000), off: whenOff }).strict(),
  z.object({ kind: z.literal("onAir"), itemRef: id, off: whenOff }).strict(),
  z.object({ kind: z.literal("ended"), itemRef: id, off: whenOff }).strict(),
  z.object({ kind: z.literal("guest"), guestId: id.optional(), off: whenOff }).strict(),
]);

export const CommandPayloadSchemas = {
  // 16.1 show
  "show.load": z.object({ packagePath: z.string().min(1), mode: z.enum(["load", "reload"]).optional() }).strict(),
  "show.preflight": z.object({ strict: z.boolean().optional() }).strict(),
  "show.start": z
    .object({ startClock: z.boolean().optional(), allowWarnings: z.boolean().optional() })
    .strict(),
  "show.stop": z.object({ quiesceOutputs: z.boolean().default(true), force: z.boolean().default(false) }).strict(),
  "show.unload": z.object({}).strict(),
  // v0.4.46 row 21: the show's planned length, in house frames, which the
  // board's timing lane counts back to (24 h at 120 fps at most); null
  // returns to the manifest's. Nothing ends at it.
  "show.length.set": z.object({ lengthFrames: z.number().int().min(1).max(10_368_000).nullable() }).strict(),
  // Review4 case C: take over a held render node's running show as it is.
  // `force` is the operator saying so: the control plane cannot check it.
  "show.adopt": z.object({ force: z.literal(true) }).strict(),
  // PROPOSAL (operator-shell draft, finding 1; not in SPEC v0.4 §16): the
  // loaded show as an operator surface draws it. Read-only, every role.
  "show.getState": z.object({}).strict(),

  // 16.2 view/preview
  "preview.set": z.object({ itemRef: id }).strict(),
  "preview.play": z.object({ playing: z.boolean() }).strict(),
  "view.take": z
    .object({
      // v0.4.46 row 73: also when the camera or the guest that fills the
      // picture is not there, which is refused without it.
      anyway: z.boolean().optional(),
      ready: ReadySchema.optional(),
      // No default here: an omitted transition takes the preset's kind, and
      // only then "cut" (resolveTransition). A zod default made every
      // preset-only take a cut.
      transition: z.enum(["cut", "mix", "wipe", "sting", "move", "slide", "swipe", "dip", "dve"]).optional(),
      preset: z.string().optional(),
      durationFrames: z.number().int().min(0).max(600).optional(),
      // v0.4.43 row 1: a wipe's edge direction; the payload's wins over the
      // preset's, and `right` when neither names one. A slide's and a
      // swipe's too (v0.4.46 row 20).
      direction: WipeDirectionSchema.optional(),
      // v0.4.46 row 20: a dip's colour, the payload's over the preset's,
      // black when neither names one.
      color: DipColorSchema.optional(),
      // v0.4.46 row 61: the opening a wipe makes, how wide its edge is (0 to
      // 1 of the whole way), and a picture of the show in place of the shape,
      // its dark parts first.
      shape: WipeShapeSchema.optional(),
      softness: z.number().min(0).max(1).optional(),
      matteAssetId: id.optional(),
      // v0.4.43 row 2: a sting's clip and its cut point (the sting's frame
      // the View cuts on), the payload's over the preset's.
      stingAssetId: id.optional(),
      cutPointFrame: z.number().int().min(0).max(600).optional(),
      audio: z
        .object({
          transition: z.enum(["follow", "crossfade", "cut", "mute"]).default("follow"),
          durationFrames: z.number().int().min(1).max(600).optional(),
          rampMs: rampMs.default(10),
        })
        .strict()
        .optional(),
    })
    .strict(),
  "view.cut": z.object({ itemRef: id, anyway: z.boolean().optional(), ready: ReadySchema.optional() }).strict(),
  // v0.4.46 row 9: the T-bar. `position` 0 (the top) to 1 (the end); the
  // first move off the top brings the Preview in as a timed take the hand
  // holds (a mix, a wipe; a move since row 18; a slide, a swipe or a dip
  // since row 20: `transition`, `durationFrames`, `direction` and `color`
  // are read then, the switch in force on the board), later moves carry it
  // on, never back.
  "view.tbar": z
    .object({
      position: z.number().min(0).max(1),
      transition: z.enum(["mix", "wipe", "move", "slide", "swipe", "dip"]).optional(),
      durationFrames: z.number().int().min(1).max(600).optional(),
      direction: WipeDirectionSchema.optional(),
      color: DipColorSchema.optional(),
      // Of the first move, which is the take.
      ready: ReadySchema.optional(),
      // v0.4.46 row 80: the hand has let go there: before half the picture
      // goes back by itself, from half on it is finished.
      letGo: z.literal(true).optional(),
    })
    .strict(),
  // v0.4.46 row 73: `on: false` takes the slate off again, and what was on
  // the View is there as it was.
  "view.fallback": z.object({ on: z.boolean().optional(), reason: z.string().optional() }).strict(),
  // SPEC §16.2, §7.16 (v0.4.20 row 1): fade the whole View to black, or back.
  "view.ftb": z.object({ on: z.boolean(), durationFrames: z.number().int().min(1).max(600).optional() }).strict(),

  // 16.3 scene
  "scene.arm": z.object({ sceneId: id }).strict(),
  "scene.apply": z.object({ sceneId: id, target: z.enum(["view", "preview"]) }).strict(),

  // 16.4 sequence/item
  "item.arm": z.object({ itemId: id }).strict(),
  "item.unarm": z.object({ itemId: id }).strict(),
  "item.stop": z.object({ itemId: id }).strict(),
  "item.reset": z.object({ itemId: id }).strict(),

  // 16.5 element/graphic
  // v0.4.46 row 22: `scope` is a scene id; the change is that scene's own.
  "element.toggle": z.object({ elementId: id, scope: id.optional(), visible: z.boolean().optional() }).strict(),
  "element.set": z
    .object({
      elementId: id,
      scope: id.optional(),
      patch: z
        .object({
          visible: z.boolean().optional(),
          opacity: z.number().min(0).max(1).optional(),
          transform: transformSchema.optional(),
          chromaKey: chromaKeyPatchSchema.optional(),
          effects: effectsSchema.optional(),
          audio: soundSchema.optional(),
          frame: someOfAFrame.optional(),
          chart: someOfAChart.optional(),
          entrance: z.object(entranceShape).partial().strict().optional(),
          atEnd: AtEndSchema.optional(),
        })
        .strict(),
      // v0.4.46 row 65: how long it takes to go to its new place.
      overFrames: z.number().int().min(1).max(600).optional(),
    })
    .strict(),
  // v0.4.46 row 62: a slideshow goes on (1), back (-1), or to a picture of it.
  "slides.step": z
    .object({ elementId: id, scope: id.optional(), by: z.union([z.literal(1), z.literal(-1)]).optional(), assetId: id.optional() })
    .strict()
    .refine((p) => (p.by === undefined) !== (p.assetId === undefined), { message: "say `by`, 1 or -1, or name an assetId, one of them" }),
  "graphic.show": z
    .object({
      templateId: id,
      fields: z.record(z.unknown()),
      elementId: id.optional(),
      z: graphicZ,
      seconds: graphicSeconds,
    })
    .strict(),
  "graphic.hide": z.object({ elementId: id.optional(), templateId: id.optional() }).strict(),
  "graphic.update": z.object({ elementId: id, fields: z.record(z.unknown()) }).strict(),
  "breaking.show": z.object({ headline: z.string().min(1), subhead: z.string().optional(), seconds: graphicSeconds }).strict(),
  "breaking.hide": z.object({}).strict(),

  // 16.6 overlay — animation is the schema's Animation object
  // (manifest $defs/Animation: durationFrames + optional easing etc.),
  // forwarded verbatim; the engine reads durationFrames and ignores easing.
  "overlay.show": z.object({ overlayId: id, animation: OverlayAnimationSchema.optional() }).strict(),
  // SPEC §16.6, v0.4.18 row 1: the exit's animation, as `overlay.show`'s
  // entry. The engine honoured `animation.durationFrames` on a hide all along;
  // the wire could not reach it (the v0.5 outline's §1 item 4).
  "overlay.hide": z.object({ overlayId: id, animation: OverlayAnimationSchema.optional() }).strict(),

  // 16.7 ticker
  "ticker.setSource": z.object({ source: z.enum(["manual", "rss", "mixed"]) }).strict(),
  "ticker.override": z
    .object({
      // Review4 step 2 (the user's ruling of 2026-11-16 23:45): at most 30
      // items of at most 120 characters, refused by name, never truncated.
      items: z
        .array(
          z
            .object({
              text: z.string().min(1).max(TICKER_MAX_CHARS, `a ticker item is at most ${TICKER_MAX_CHARS} characters`),
              language: z.string().optional(),
              priority: z.number().int().min(0).max(100000).default(0),
              ttlSec: z.number().int().min(1).optional(),
              // v0.4.46 row 71: it goes alone, with a red BREAKING before it.
              breaking: z.boolean().optional(),
            })
            .strict(),
        )
        .max(TICKER_MAX_ITEMS, `the ticker holds at most ${TICKER_MAX_ITEMS} items`),
      mode: z.enum(["replace", "prepend", "append"]).default("replace"),
    })
    .strict(),
  "ticker.clearOverride": z.object({ only: z.literal("breaking").optional() }).strict(),
  "ticker.refreshRss": z.object({ feedId: z.string().optional() }).strict(),
  // 16.7a (v0.4.46 row 71): how the ticker goes, a headline left out, and the
  // feeds it follows.
  "ticker.set": z
    .object({ speed: z.number().int().min(1).max(TICKER_MOST_SPEED).nullable().optional(), paused: z.boolean().optional(), way: z.enum(["scroll", "flip"]).optional() })
    .strict()
    .refine((p) => p.speed !== undefined || p.paused !== undefined || p.way !== undefined, { message: "ticker.set needs a speed, paused or a way" }),
  "ticker.skip": z.object({ id: z.string().min(1).max(400), skipped: z.boolean().default(true) }).strict(),
  "ticker.feed.set": z
    .object({ url: z.string().min(1).max(2048), on: z.boolean().optional(), remove: z.literal(true).optional() })
    .strict()
    .refine((p) => p.on === undefined || p.remove === undefined, { message: "a feed is taken out, or it is on or off" }),

  // 16.8 soundboard/audio
  "soundboard.play": z.object({ assetId: id, gainDb: gainDb.optional() }).strict(),
  "soundboard.stop": z.object({ playbackId: id.optional(), assetId: id.optional() }).strict(),
  "soundboard.stopAll": z.object({}).strict(),
  "audio.bus.set": z
    .object({
      bus: z.enum(["mic", "clip", "music", "sfx", "guest", "master", "guestReturn", "ifb"]),
      guestId: id.optional(),
      // v0.4.46 row 45: one web page's own level, under the clips' (its bus).
      browserId: id.optional(),
      gainDb: gainDb.optional(),
      muted: z.boolean().optional(),
      // v0.4.46 row 52: a hand holds it open; muted again when its connection goes.
      held: z.literal(true).optional(),
    })
    .strict()
    .refine((p) => p.browserId === undefined || (p.bus === "clip" && p.guestId === undefined), { message: "a web page's own level is on the clip bus" })
    .refine((p) => p.held === undefined || p.muted === false, { message: "only what is opened is held" }),
  // v0.4.46 row 17: the library's (the soundboard's) own level in one item,
  // or null to return that item to the shared level.
  "audio.sceneLevel.set": z.object({ itemId: id, bus: z.literal("sfx"), gainDb: gainDb.nullable() }).strict(),
  // v0.4.32: the operator's one-click switch for a master dynamics processor.
  "audio.dynamics.set": z.object({ processor: z.enum(["compressor", "autoLevel"]), active: z.boolean() }).strict(),
  // v0.4.35: the master spectrum analyzer, off by default; it reads the
  // program and never changes it.
  "audio.analyzer.set": z.object({ active: z.boolean() }).strict(),
  // v0.4.34: the operator's runtime compressor control, over the settings in
  // force; the bounds are the manifest schema's CompressorSpec.
  "audio.compressor.set": z
    .object({
      preset: z.enum(["gentle", "medium", "strong", "voiceSoft", "voice", "voiceLoud", "instruments", "off"]).optional(),
      thresholdDbfs: z.number().min(-60).max(0).optional(),
      ratio: z.number().min(1).max(20).optional(),
      kneeDb: z.number().min(0).max(24).optional(),
      attackMs: z.number().min(5).max(500).optional(),
      releaseMs: z.number().min(10).max(5000).optional(),
    })
    .strict()
    .refine((p) => Object.keys(p).length > 0, { message: "audio.compressor.set changes nothing" }),
  "audio.duck": z
    .object({
      bus: z.literal("music"),
      // v0.4.46 row 55: `voice` is whether music goes down by itself while
      // somebody speaks. Left out, it goes down now, until this says otherwise.
      trigger: z.literal("voice").optional(),
      enabled: z.boolean(),
      depthDb: z.number().optional(),
      attackMs: z.number().optional(),
      releaseMs: z.number().optional(),
    })
    .strict()
    .refine((p) => p.trigger === undefined || (p.attackMs === undefined && p.releaseMs === undefined && (p.depthDb === undefined || (p.depthDb >= -60 && p.depthDb < 0))), {
      message: "under a voice, music has a depthDb from -60 to under 0, and no times of its own",
    }),
  "guest.mute": z
    .object({ guestId: id, muted: z.boolean(), held: z.literal(true).optional() })
    .strict()
    .refine((p) => p.held === undefined || !p.muted, { message: "only what is opened is held" }),
  // v0.4.46 row 92: heard by the viewers and the other guests, or by nobody
  // but whoever talks to them.
  "guest.backstage": z.object({ guestId: id, backstage: z.boolean() }).strict(),
  // v0.4.46 row 93: words to a guest, on their own page; "" takes them away.
  "guest.message": z.object({ guestId: id, text: z.string().max(200) }).strict(),
  // v0.4.46 row 11: the operator's microphone talks to one guest, or to
  // every guest when none is named, off the air; `on: false` ends it.
  "audio.talkback": z.object({ on: z.boolean(), guestId: id.optional() }).strict(),

  // 16.9 guest
  "guest.connect": z.object({ guestId: guestName, whipUrl: z.string().url(), displayName: z.string().optional() }).strict(),
  "guest.disconnect": z.object({ guestId: id }).strict(),
  "guest.setLayout": z.object({ guestId: id, layout: z.enum(["pip", "full"]) }).strict(),
  // v0.4.46 row 90: `name` is what the viewers read of a guest who sends no
  // picture; "" is nothing.
  "guest.placeholder": z.object({ guestId: id, assetId: id.optional(), name: z.string().max(80).optional() }).strict(),
  "guest.configureReturn": z
    .object({
      guestId: id,
      mode: z.enum(["programMinusSelf", "producerMix", "mute"]).default("programMinusSelf"),
      includeOtherGuests: z.boolean().default(true),
      gainDb: gainDb.optional(),
      muted: z.boolean().optional(),
    })
    .strict(),
  "guest.getTurn": z
    .object({ guestId: id, ttlSec: z.number().int().min(30).max(86400).default(600) })
    .strict(),
  "guest.link": z
    .object({
      guestId: guestName,
      ttlSec: z.number().int().min(60).max(LINK_TTL_MAX_SEC).default(LINK_TTL_DEFAULT_SEC),
      maxUses: z.number().int().min(1).max(LINK_USES_MAX).default(LINK_USES_DEFAULT),
      // v0.4.46 row 19: how the guest's media reaches this Mac; `relay`
      // (the default) keeps its address from the guest.
      posture: z.enum(["direct", "relay"]).default("relay"),
    })
    .strict(),
  "guest.revokeLink": z.object({ jti: z.string().uuid() }).strict(),

  // 16.9a web pages (v0.4.46 row 28)
  "browser.open": z.object({ browserId: id, url: pageAddress }).strict(),
  "browser.control": z
    .object({
      browserId: id,
      action: z.enum(["back", "forward", "reload", "fill", "unfill", "seeThrough", "solid", "bigger", "smaller", "showControls", "hideControls", "hear", "choose"]),
    })
    .strict(),
  "browser.close": z.object({ browserId: id }).strict(),

  // 16.9b the show's inputs (v0.4.46 row 39)
  "input.set": z
    .object({ input: inputId, device: deviceId.optional(), mirror: z.boolean().optional(), ...voiceSound })
    .strict()
    .refine((p) => Object.keys(p).length > 1, { message: "input.set needs a device, a mirror or a sound" })
    .refine((p) => p.input === "mic" || (p.hissOff === undefined && p.tone === undefined && p.even === undefined), { message: "a camera has no voice" })
    .refine((p) => p.mirror === undefined || p.input !== "mic", { message: "a microphone has no picture to mirror" }),
  // 16.9c the show as a camera of this Mac (v0.4.46 row 51)
  "webcam.set": z.object({ on: z.boolean() }).strict(),

  // 16.4a the running order (v0.4.46 row 30). `beforeItemId` is the item it
  // goes in front of; null is the end.
  "rundown.move": z.object({ itemId: id, beforeItemId: id.nullable() }).strict(),
  "rundown.skip": z.object({ itemId: id, skip: z.boolean() }).strict(),
  // Another airing of an item, or of a scene, or a file of the show's media
  // folder as a scene of its own (row 36), by the name it is to have.
  // v0.4.46 row 44: files of the media folder in the place of ones the package is without.
  "asset.set": z
    .object({ files: z.array(z.object({ assetId: id, file: z.string().regex(/./).refine((f) => MEDIA_FILE.test(f) || SOUND_FILE.test(f), { message: "not the name of a video, a picture, a chart or a sound" }), name: givenName }).strict()).min(1).max(100) })
    .strict(),
  "rundown.add": z
    .object({
      itemId: id.optional(),
      sceneId: id.optional(),
      file: mediaFile.optional(),
      name: givenName.optional(),
      scene: z.object({ name: givenName, elements: sceneElements }).strict().optional(),
      // v0.4.46 row 68: a story's, one after the other, each with its graphic:
      // one the show has, shown again, or one that is made for it.
      scenes: z
        .array(
          z.union([
            z.object({ sceneId: id, graphic: sceneGraphic.optional() }).strict(),
            z.object({ name: givenName, elements: sceneElements, graphic: sceneGraphic.optional() }).strict(),
          ]),
        )
        .min(1)
        .max(STORY_MAX)
        .optional(),
      beforeItemId: id.nullable(),
      graphic: sceneGraphic.optional(),
    })
    .strict()
    .refine((p) => [p.itemId, p.sceneId, p.file, p.scene, p.scenes].filter((v) => v !== undefined).length === 1, { message: "name an itemId, a sceneId, a file, a scene or scenes, one of them" })
    .refine((p) => p.scenes === undefined || p.graphic === undefined, { message: "each of the scenes has its own graphic" })
    .refine((p) => (p.name === undefined) === (p.file === undefined), { message: "a file has a name, and only a file" }),
  "scene.set": z
    .object({ sceneId: id, name: givenName.optional(), elements: sceneElements.optional() })
    .strict()
    .refine((p) => p.name !== undefined || p.elements !== undefined, { message: "give the scene a name, or what is in it" }),
  "rundown.remove": z.object({ itemId: id }).strict(),
  "rundown.graphic": z.object({ itemId: id, templateId: id, fields: sceneGraphicFields.nullable(), seconds: graphicSeconds }).strict(),
  // v0.4.46 row 61: how the show's key of a kind goes. What is not named
  // stays; with the kind alone, as the show was written. A shape takes a
  // picture's place, and a picture the shape's.
  "transition.set": z
    .object({
      kind: z.enum(["mix", "wipe", "move", "slide", "swipe", "dip"]),
      durationFrames: z.number().int().min(1).max(600).optional(),
      direction: WipeDirectionSchema.optional(),
      shape: WipeShapeSchema.optional(),
      softness: z.number().min(0).max(1).optional(),
      picture: z.union([z.object({ assetId: id }).strict(), z.object({ file: mediaFile, name: givenName }).strict()]).optional(),
      color: DipColorSchema.optional(),
    })
    .strict(),
  "rundown.restore": z.object({}).strict(),
  "edit.undo": z.object({}).strict(),
  "edit.redo": z.object({}).strict(),

  // 16.10 automation
  "automation.enable": z.object({ ruleId: id }).strict(),
  "automation.disable": z.object({ ruleId: id }).strict(),
  // 16.10a routines (v0.4.46 row 72): without a routineId, a new one.
  "routine.set": z
    .object({ routineId: RoutineIdSchema.optional(), name: RoutineNameSchema.optional(), steps: z.array(RoutineStepSchema).max(ROUTINE_STEPS_MAX).optional(), when: RoutineWhenSchema.nullable().optional() })
    .strict(),
  "routine.remove": z.object({ routineId: RoutineIdSchema }).strict(),
  "routine.run": z.object({ routineId: RoutineIdSchema }).strict(),
  "routine.stop": z.object({ routineId: RoutineIdSchema.optional() }).strict(),
  "routine.watch": z.object({ on: z.boolean(), routineId: RoutineIdSchema.optional() }).strict(),
  "automation.hold": z.object({ hold: z.boolean() }).strict(),

  // 16.11 snapshot/marker
  "snapshot.save": z.object({ name: z.string().min(1) }).strict(),
  "snapshot.recall": z.object({ name: z.string().min(1) }).strict(),
  "marker.add": z.object({ name: z.string().min(1), timecode: z.string().optional() }).strict(),
  "caption.cue": z
    .object({
      text: captionText,
      durationMs: z.number().int().min(CAPTION_MIN_MS).max(CAPTION_MAX_MS).default(CAPTION_DEFAULT_MS),
      // v0.4.46 row 83: when each of its words was said, in master frames.
      words: z
        .array(z.object({ word: z.string().min(1).max(CAPTION_LINE_MAX), frame: z.number().int().min(0), frames: z.number().int().min(0).max(3600).default(0) }).strict())
        .min(1)
        .max(CAPTION_LINE_MAX * 2)
        .refine((words) => words.every((w, i) => i === 0 || w.frame >= words[i - 1]!.frame), { message: "a caption's words come in the order they were said" })
        .optional(),
    })
    .strict(),
  // v0.4.46 row 83: whether the captions go out in the stream, and where they
  // stand; row 85: whether what the operator says is written down for them.
  "captions.set": z
    .object({ on: z.boolean().optional(), at: z.enum(["foot", "top"]).optional(), hear: z.boolean().optional() })
    .strict()
    .refine((p) => Object.values(p).some((v) => v !== undefined), { message: "captions.set needs on, at or hear" }),

  // 16.12 plugin
  "plugin.reload": z.object({ pluginId: id }).strict(),

  // 16.13 clock
  "clock.configure": z
    .object({
      elementId: id,
      clock: z
        .object({
          mode: z.enum(["wall", "showElapsed"]).optional(),
          timezone: z.string().optional(),
          format: z.enum(["HH:mm", "HH:mm:ss", "hh:mm A", "locale"]).optional(),
          locale: z.string().optional(),
          blinkColon: z.boolean().optional(),
        })
        .strict(),
    })
    .strict(),

  // 16.14 output
  "record.start": z.object({ outputId: id.optional() }).strict(),
  "record.stop": z.object({}).strict(),
  "stream.start": z
    .object({
      outputId: id.optional(),
      url: z.string().optional(),
      // v0.4.46 row 14: the audience this far behind, whole seconds; at most a minute.
      delaySeconds: z.number().int().min(0).max(60).optional(),
    })
    .strict(),
  "stream.stop": z.object({}).strict(),
  // v0.4.46 row 14: DUMP. What the stream's delay holds never reaches the audience.
  "stream.dump": z.object({}).strict(),
  // v0.4.46 row 42: where the stream goes. `key` is a credential: it is kept
  // apart (`stream-places.ts`), and nothing gives it back.
  "stream.place.set": z
    .object({
      place: z.enum(["youtube", "twitch", "custom"]),
      on: z.boolean().optional(),
      key: z.string().max(512).optional(),
      url: z.string().max(2048).optional(),
    })
    .strict()
    .refine((p) => p.on !== undefined || p.key !== undefined || p.url !== undefined, { message: "stream.place.set needs on, a key or an address" }),

  // 16.14a: the viewers' chat (v0.4.46 row 48). An empty channel leaves it.
  "chat.set": z
    .object({ place: z.enum(["youtube", "twitch"]), channel: z.string().max(200), key: z.string().max(200).regex(/^[\x21-\x7e]*$/).optional() })
    .strict(),

  // 16.15 system
  "system.status": z.object({}).strict(),
  "system.telemetry.subscribe": z
    .object({
      intervalMs: z.number().int().min(100).max(60000).default(1000),
      // v0.4.46 row 26: a `levels` frame as well, each time the engine sends one.
      levels: z.boolean().default(false),
      // v0.4.46 row 48: and the `chat` frames.
      chat: z.boolean().default(false),
    })
    .strict(),
  "system.telemetry.unsubscribe": z.object({}).strict(),
} as const;

export type CommandName = keyof typeof CommandPayloadSchemas;
export const CommandNames = Object.keys(CommandPayloadSchemas) as CommandName[];

// ---------------------------------------------------------------------------
// Deprecation aliases (Assumption 17): program.* → view.*, layer.* → element.*
// ---------------------------------------------------------------------------

export const DEPRECATED_ALIAS_PREFIXES: ReadonlyArray<readonly [string, string]> = [
  ["program.", "view."],
  ["layer.", "element."],
];

export interface AliasResolution {
  command: CommandName;
  deprecated: boolean;
  warning?: string;
}

/** Resolve a possibly-deprecated command name to its canonical command. */
export function resolveCommand(raw: string): AliasResolution | null {
  if (raw in CommandPayloadSchemas) {
    return { command: raw as CommandName, deprecated: false };
  }
  for (const [from, to] of DEPRECATED_ALIAS_PREFIXES) {
    if (raw.startsWith(from)) {
      const candidate = to + raw.slice(from.length);
      if (candidate in CommandPayloadSchemas) {
        return {
          command: candidate as CommandName,
          deprecated: true,
          warning: `command "${raw}" is deprecated; use "${candidate}" (maps 1:1, removed after one spec version — Assumption 17)`,
        };
      }
    }
  }
  return null;
}

// ---------------------------------------------------------------------------
// Render bridge frames (Addendum 02a §1.1)
//
// Server → render node directive frame (distinct from the Section 5.4
// command envelope).
// ---------------------------------------------------------------------------

export const DirectiveFrameSchema = z
  .object({
    v: z.literal(PROTOCOL_VERSION),
    kind: z.literal("directive"),
    seq: z.number().int().nonnegative(),
    stateVersion: z.number().int().nonnegative(),
    command: z.string().min(1),
    target: z.record(z.unknown()).default({}),
    payload: z.record(z.unknown()),
  })
  .strict();
export type DirectiveFrame = z.infer<typeof DirectiveFrameSchema>;

// ---------------------------------------------------------------------------
// Engine → control plane frames (Addendum 02a §1.1): telemetry, applied
// state version, health, and item lifecycle events. Accepted only from
// render-role sessions.
// ---------------------------------------------------------------------------

/** The tick's device line (the device-audio design record, D5 and D6). Named
 *  here, outside the frame schema, so the wire audit's block ends at the
 *  frame's own `.strict()` (`mirror.rs` reads up to the first one). */
/** The engine's take (`RecordTakeLine`): `"recording"`, `"failed"` (the take's
 *  record thread ended without a stop; `reason` says why), or the `"none"`
 *  stub with no take running. */
export const RecordTakeLineSchema = z
  .object({
    state: z.string(),
    reason: z.string().nullable(),
    // The guests with a file of their own beside the take (v0.4.46 row 94):
    // `ended` says why one's ended before the take, or was never begun.
    guests: z.array(z.object({ guestId: z.string(), ended: z.string().nullable() }).strict()).optional(),
  })
  .strict();
export type RecordTakeLine = z.infer<typeof RecordTakeLineSchema>;

// The board's "sound playing" state (the user's ruling of 2026-12-04, GUI
// PR 4): one soundboard voice playing now.
/** v0.4.46 row 28: one open web page, as the render node's helper last told it. */
export const BrowserLineSchema = z
  .object({
    browserId: z.string(),
    /** "opening", "open" or "restarting". */
    state: z.string(),
    url: z.string(),
    title: z.string(),
    loading: z.boolean(),
    canGoBack: z.boolean(),
    canGoForward: z.boolean(),
    filled: z.boolean(),
    /** v0.4.46 row 88: it is shown without its background. */
    seeThrough: z.boolean().optional(),
    controlsShown: z.boolean(),
    error: z.string().optional(),
    /** v0.4.46 row 45: whether viewers hear what the page plays: "heard", "ask" (macOS has not been asked) or "refused". */
    sound: z.enum(["heard", "ask", "refused"]).optional(),
    /** The page plays something now, in the show or not. */
    playing: z.boolean().optional(),
    restarts: z.number().int().nonnegative(),
  })
  .strict();
export type BrowserLine = z.infer<typeof BrowserLineSchema>;

export const SoundboardVoiceLineSchema = z
  .object({
    playbackId: z.number().int().nonnegative(),
    assetId: z.string(),
    elapsedMs: z.number().int().nonnegative(),
    durationMs: z.number().int().nonnegative(),
  })
  .strict();
export type SoundboardVoiceLine = z.infer<typeof SoundboardVoiceLineSchema>;

export const AudioDeviceLineSchema = z
  .object({
    state: z.string(),
    name: z.string().nullable(),
    rateHz: z.number().int().nullable(),
    reason: z.string().nullable(),
  })
  .strict();

/** The master auto-level (SPEC v0.4.30 row 1; §8.2 #3, U7). */
export const AutoLevelLineSchema = z
  .object({
    enabled: z.boolean(),
    source: z.string(),
    targetLufs: z.number(),
    gainDb: z.number(),
    /** v0.4.39: the target's destination profile; null for an override with
     *  no profile and before any show. An older engine omits it. */
    profile: z.string().nullable().optional(),
    /** v0.4.39: where the target came from: `override`, `profile`, `default`
     *  (streaming-16, chosen, not measured) or `none`. An older engine omits it. */
    targetSource: z.string().optional(),
  })
  .strict();
export type AutoLevelLine = z.infer<typeof AutoLevelLineSchema>;
/** Music under a voice (v0.4.46 row 55): how far down it goes while somebody
 *  speaks, 0 for never, and how far down it is now, in dB. */
export const UnderVoiceLineSchema = z.object({ depthDb: z.number(), nowDb: z.number() }).strict();
export type UnderVoiceLine = z.infer<typeof UnderVoiceLineSchema>;
/** The master compressor in force (SPEC v0.4.29 row 1; §8.2 #1, U6). */
export const CompressorLineSchema = z
  .object({
    preset: z.string(),
    source: z.string(),
    thresholdDbfs: z.number(),
    ratio: z.number(),
    kneeDb: z.number(),
    attackMs: z.number(),
    releaseMs: z.number(),
    /** v0.4.32: the operator's one-click bypass; an older engine omits it. */
    bypassed: z.boolean().optional(),
  })
  .strict();
export type CompressorLine = z.infer<typeof CompressorLineSchema>;
/** The master limiter's ceiling in force (D5's amendment). */
export const LimiterCeilingLineSchema = z.object({ dbtp: z.number(), source: z.string() }).strict();
export const OverlayStateLineSchema = z
  .object({
    overlays: z.array(z.string()),
    graphics: z.array(z.string()),
    breaking: z.boolean(),
    tickerOverrideItems: z.number().int(),
    tickerSource: z.string(),
    clocksConfigured: z.array(z.string()),
    previewItem: z.string().nullable(),
    textPrepMissesTotal: z.number().int(),
  })
  .strict();
export type OverlayStateLine = z.infer<typeof OverlayStateLineSchema>;
export const LiveInputLineSchema = z
  .object({
    source: z.string(),
    framesIn: z.number().int(),
    framesOverwritten: z.number().int(),
    framesUploaded: z.number().int(),
    drawnSeq: z.number().int(),
    repeats: z.number().int(),
    skips: z.number().int(),
    ageMs: z.number(),
    mic: z.boolean(),
    micFramesIn: z.number().int(),
    micUnderrunFrames: z.number().int(),
    micTrimmedFrames: z.number().int(),
    // v0.4.46 row 73: it gives no picture, by the render node's own judgement
    // (what puts the slate up when it fills the View).
    lost: z.boolean().default(false),
  })
  .strict();
export type LiveInputLine = z.infer<typeof LiveInputLineSchema>;

/** SPEC v0.4.27 row 1: the engine's GPU line. */
export const GpuLineSchema = z
  .object({
    setting: z.string(),
    source: z.string(),
    adapter: z.string(),
    kind: z.string(),
  })
  .strict();
export type GpuLine = z.infer<typeof GpuLineSchema>;

export const EngineTelemetryFrameSchema = z
  .object({
    v: z.literal(PROTOCOL_VERSION),
    kind: z.literal("engineTelemetry"),
    ts: z.number(),
    masterClockFrame: z.number().int(),
    // SPEC §11.4, §10.1 (v0.4.15 row 1): the engine's own clock state. Optional:
    // an engine older than v0.4.15 sends none (the control plane then falls back
    // to its showState).
    masterClockState: z.enum(["RUNNING", "STOPPED"]).optional(),
    droppedFramesTotal: z.number().int(),
    renderGpuTimeMs: z.number(),
    decodeSessions: z.number().int(),
    vramUsedMib: z.number(),
    textureCacheUsedMib: z.number(),
    streamBufferMs: z.number(),
    // SPEC §10.6, v0.4.42 row 3: the master frame the live stream's video PTS
    // count from (its first frame). Absent with no stream session, and before
    // its first frame; the live caption sidecar is timed from it.
    streamBaseFrame: z.number().int().nonnegative().optional(),
    // v0.4.46 row 14: the live stream's delay and its DUMPs, while it runs delayed.
    streamDelayMs: z.number().int().nonnegative().optional(),
    streamDumps: z.number().int().nonnegative().optional(),
    // v0.4.46 row 15: a stopped delayed stream still sending its audience the end.
    streamDrainLeftMs: z.number().int().nonnegative().optional(),
    // v0.4.46 row 42: each place the live stream goes to, as its own connection has it.
    streamPlaces: z
      .array(z.object({ id: z.string(), state: z.string(), trouble: z.string().optional(), dropped: z.number().int().nonnegative().default(0) }))
      .optional(),
    recordSpaceMib: z.number(),
    masterClockDriftMs: z.number(),
    fallbackActive: z.boolean(),
    // v0.4.46 row 73: who holds the slate (`held`, `late`, `draw`, `live:<source>`).
    fallbackBy: z.array(z.string()).optional(),
    degradationRung: z.number().int(),
    /** The watchdog's fault counter and its recoveries (SPEC §10.3, v0.4.7). */
    watchdogTripsTotal: z.number().int().nonnegative().default(0),
    watchdogClearsTotal: z.number().int().nonnegative().default(0),
    // SPEC §12.8.1 rule 4, §10.1 (v0.4.8 row 12): the clip read-ahead's misses.
    readAheadMissesTotal: z.number().int().nonnegative().default(0),
    // SPEC §10.1 (v0.4.14 row 1): video assets that failed to decode at
    // show.load, and the subset no rundown Item uses.
    decodeFailuresTotal: z.number().int().nonnegative().default(0),
    unattributableDecodeFailuresTotal: z.number().int().nonnegative().default(0),
    /**
     * The effective profile from the engine's startup probe (SPEC §10.5),
     * capped by the manifest's requested profile (§10.1.1). Optional: absent
     * before the probe has run, in which case the control plane reports the
     * requested profile.
     */
    qualityProfile: z.enum(["potato", "consumer", "pro", "reference"]).optional(),
    /** Audio callbacks the engine could not fill in time (SPEC §8.10). */
    audioUnderrunsTotal: z.number().int().nonnegative().default(0),
    /** Measured audio-to-master-clock drift, ms (SPEC §8.9). */
    audioDriftMs: z.number().default(0),
    /** Per-bus peak level in dBFS (SPEC §10.1). */
    busPeakDbfs: z.record(z.number()).default({}),
    // ZERO-COPY: which frame path the record tap took, and why.
    //
    // `.optional()` is TOLERANCE, not the contract. **The engine never omits
    // these** — since Phase 3b they are always emitted and stubbed `"none"`
    // before any take selects (§10.1.1). This schema is `.strict()` and rejects
    // a frame WHOLE on an unknown key, so it must keep parsing ticks from an
    // engine build that predates the stub rather than refusing every tick from
    // one. A `.default("none")` here would be worse than optional: it would
    // make the control plane fabricate the engine's answer, and the field's
    // entire purpose is reporting what the engine actually did.
    //
    // Superseded reasoning kept per §2c — it argued from a premise §10.1.1
    // forbids:
    //
    // > `.optional()` and NOT `.default()` — the Rust side omits these when no
    // > take has selected a path (`skip_serializing_if = "Option::is_none"`),
    // > and a default here would fabricate a choice that was never made. Absent
    // > means "no take yet", which is the distinction an operator needs.
    //
    // That distinction is now `"none"` against `"cpuReadback"`: both present,
    // both readable, neither a missing key.
    recordTapPath: z.string().optional(),
    recordTapReason: z.string().optional(),
    // SPEC §10.1, ratified v0.4.6: the stream transport's own state — "live",
    // "reconnecting", "closed", or "none" before any stream has started.
    // `.optional()` for the reason `recordTapPath` is, and only that reason:
    // its landing's FINAL shape (Phase 3b), where optional is tolerance of an
    // engine build that predates the field, never the contract — the engine
    // always emits it (§10.1.1), and a `.strict()` schema must not refuse
    // every tick from an older build. Not `.default()`: the control plane
    // must never fabricate what the socket is doing.
    streamTransportState: z.string().optional(),
    // The take: running, failed on its own, or the "none" stub. Optional for
    // the tolerance `streamTransportState` has: the engine always emits it.
    recordTake: RecordTakeLineSchema.optional(),
    // The device-audio design record, D5 and D6: the output device carrying
    // program audio. `state` is "open", "null" (the silent sink by
    // configuration), "absent", "lost", or the "none" stub before the
    // engine's audio driver reports. `.optional()` is tolerance of an older
    // engine build, as for `streamTransportState`: the engine always emits it.
    audioDevice: AudioDeviceLineSchema.optional(),
    // D5's amendment (2026-10-23): the master limiter's ceiling in force, in
    // dBTP, and its source, "show" or "default". Read-only. Optional for the
    // same tolerance.
    audioLimiterCeiling: LimiterCeilingLineSchema.optional(),
    // PR A (sprint 2026-11-12): what the engine itself has on air above the
    // program — overlays, runtime graphics, the banner, the ticker override,
    // configured clocks, the Preview item. Optional for the same tolerance.
    overlayState: OverlayStateLineSchema.optional(),
    // PR C: the live inputs (cameras), one line each. Optional for the same
    // tolerance of an older engine build.
    liveInputs: z.array(LiveInputLineSchema).optional(),
    // v0.4.46 row 28: the open web pages, one line each. Optional for the
    // same tolerance.
    browsers: z.array(BrowserLineSchema).optional(),
    // GUI PR 4 (2026-12-04): the soundboard voices playing now, oldest
    // first; empty when none play. Optional for the same tolerance.
    soundboardVoices: z.array(SoundboardVoiceLineSchema).optional(),
    // Board v2 (SPEC v0.4.26 row 1): the engine's load. CPU percent of one
    // core over the tick window; each frame's work, slowest and mean, ms.
    // -1 is "no measurement" (first tick, no frame). Defaulted to -1 for an
    // older engine build.
    engineCpuPercent: z.number().default(-1),
    frameWorkMsMax: z.number().default(-1),
    frameWorkMsMean: z.number().default(-1),
    // SPEC v0.4.27 row 1: the GPU the engine renders on, and its setting.
    // Optional for an older engine build.
    gpu: GpuLineSchema.optional(),
    // SPEC v0.4.28 row 1 (U7's meter): the program's loudness per
    // BS.1770-4, LUFS (400 ms, 3 s, gated since show.load or record.start),
    // and its highest true peak since the last tick, dBTP. -1 is "no
    // measurement"; defaulted to -1 for an older engine build.
    programMomentaryLufs: z.number().default(-1),
    programShortTermLufs: z.number().default(-1),
    programIntegratedLufs: z.number().default(-1),
    programTruePeakDbtp: z.number().default(-1),
    // SPEC v0.4.29 row 1 (U6): the master compressor in force, and its most
    // gain reduction since the last tick (dB). Optional / 0 for an older
    // engine build.
    audioCompressor: CompressorLineSchema.optional(),
    masterCompressorGrDb: z.number().default(0),
    // SPEC v0.4.30 row 1 (U7): the master auto-level; optional for an older
    // engine build.
    audioAutoLevel: AutoLevelLineSchema.optional(),
    audioUnderVoice: UnderVoiceLineSchema.optional(),
    /** v0.4.39: the engine's one decision on this report's short-term
     *  reading. The loudness alerts count it only when `alertCountsReading`;
     *  the auto-level moves only when `autolevelMayAct`. An older engine omits
     *  both, and the alerts fall back to their own −70 LUFS rule. */
    alertCountsReading: z.boolean().optional(),
    autolevelMayAct: z.boolean().optional(),
    /** v0.4.39 row 4: whether the item on the View plays audio of its own
     *  (a clip or loop with a track, a camera's mic, an unmuted guest), for
     *  `audio.silent`. Absent with nothing on the View, and from an older
     *  engine. */
    viewItemHasAudio: z.boolean().optional(),
    /** v0.4.46 row 38: true while the item on the View has the show's
     *  microphone off, as the show is written. Absent otherwise. */
    micClosed: z.boolean().optional(),
    // SPEC v0.4.35 row 1: the master spectrum, 30 third-octave bands (dB re
    // full scale); absent while the analyzer is off (its default). Without
    // this key this strict schema would refuse every frame while it is on.
    masterSpectrumDb: z.array(z.number()).length(30).optional(),
  })
  .strict();
export type EngineTelemetryFrame = z.infer<typeof EngineTelemetryFrameSchema>;

export const AppliedStateVersionFrameSchema = z
  .object({
    v: z.literal(PROTOCOL_VERSION),
    kind: z.literal("appliedStateVersion"),
    stateVersion: z.number().int().nonnegative(),
  })
  .strict();
export type AppliedStateVersionFrame = z.infer<typeof AppliedStateVersionFrameSchema>;

/**
 * Review4 step 8 (#126): the `detail` prefix of an `itemEvent decodeError`
 * for a clip that stopped decoding mid-play after the engine's retries, the
 * View holding its last frame. Mirrored by `nbe_protocol::HELD_DETAIL_PREFIX`
 * (the mirror audit reads this line).
 */
export const HELD_DETAIL_PREFIX = "held:";

export const ItemLifecycleFrameSchema = z
  .object({
    v: z.literal(PROTOCOL_VERSION),
    kind: z.literal("itemEvent"),
    itemRef: z.string().min(1),
    event: z.enum(["end", "decodeError", "deviceLoss", "missing"]),
    detail: z.string().optional(),
  })
  .strict();
export type ItemLifecycleFrame = z.infer<typeof ItemLifecycleFrameSchema>;

/** SPEC §5.9.3: the engine asks for a fresh snapshot. */
export const ResyncRequestFrameSchema = z
  .object({
    v: z.literal(PROTOCOL_VERSION),
    kind: z.literal("resyncRequest"),
    reason: z.enum(["seqGap", "reconnect", "internal"]),
  })
  .strict();
export type ResyncRequestFrame = z.infer<typeof ResyncRequestFrameSchema>;

/**
 * SPEC v0.4.7 candidate B1 (ratified by the user's merge of Prompt 11's PR,
 * never inside it): a bus level crossed an `audioLevel` rule's threshold. The
 * engine computes the crossing on the audio block — one block per house frame
 * — because the §10.1 tick's `busPeakDbfs` arrives once a second and cannot
 * meet AC-25 #1's one frame. The automation evaluator matches it to rules.
 *
 * `.strict()` and every field required, with NO tolerance rule. The
 * `recordTapPath` precedent's `.optional()` exists so that one tick from an
 * older engine is not refused whole, but a telemetry field is one field
 * among many. This frame IS the event: a crossing missing its bus, threshold
 * or direction cannot be matched to a rule, so accepting it would fire
 * nothing. Refusing it is the honest answer. An older engine simply never
 * sends this kind.
 */
/**
 * The resolved payload of a directive that puts an item on the View:
 * `view.take` (the cut also arrives as one) and `snapshot.recall` (§5.9.1).
 * Mirrored by `nbe_protocol::TakePayload` (the mirror audit reads this block).
 *
 * Two durations, never to be confused again (SPEC v0.4.8 row 2):
 * - `durationFrames` is the TRANSITION's length, §16.2's field, resolved. A
 *   cut has none.
 * - `itemDurationFrames` is the ITEM's own duration, the §16.4
 *   `durationFrames` of a timed item. An untimed item has none.
 *
 * The control plane parses every take payload through this before it sends
 * one (`commands/view.ts` `takePayload`).
 */
export const TakeDirectivePayloadSchema = z
  .object({
    transition: z.enum(["cut", "mix", "wipe", "sting", "move", "slide", "swipe", "dip", "dve"]).optional(),
    durationFrames: z.number().int().min(0).max(600).optional(),
    direction: WipeDirectionSchema.optional(),
    stingAssetId: id.optional(),
    cutPointFrame: z.number().int().min(0).max(600).optional(),
    itemDurationFrames: z.number().int().min(1).optional(),
    audio: z
      .object({
        transition: z.enum(["follow", "crossfade", "cut", "mute"]).optional(),
        durationFrames: z.number().int().min(1).max(600).optional(),
        rampMs: z.number().optional(),
      })
      .strict()
      .optional(),
    visibleOverlays: z.array(z.string()).optional(),
    // v0.4.46 row 9: a take the operator's hand holds (the T-bar): a timed
    // take whose progress is this position, not the clock's.
    handPosition: z.number().min(0).max(1).optional(),
    // v0.4.46 row 18: a move's easing, its preset's (a slide's and a
    // swipe's too, row 20); the engine draws `easeInOut` when none is named.
    easing: z.enum(["linear", "easeIn", "easeOut", "easeInOut"]).optional(),
    // v0.4.46 row 61: the opening a wipe makes; a straight, hard edge when
    // none is named.
    shape: WipeShapeSchema.optional(),
    softness: z.number().min(0).max(1).optional(),
    matteAssetId: id.optional(),
    // v0.4.46 row 20: a dip's colour; the engine dips to black when none is
    // named.
    color: DipColorSchema.optional(),
    // v0.4.46 row 75: the item that is in the Preview from this take on,
    // cued as `preview.set` cues one.
    thenPreview: id.optional(),
  })
  .strict();
export type TakeDirectivePayload = z.infer<typeof TakeDirectivePayloadSchema>;

/**
 * `view.tbar`'s directive (v0.4.46 rows 9 and 80): the take in the hand is at
 * `position`; with `overFrames` it goes there by itself, over as many frames.
 * `back` gives it back: the item that was on the View is there again, its end
 * `remainingFrames` away if it has one, and `thenPreview` is in the Preview.
 */
export const TbarDirectivePayloadSchema = z
  .object({
    position: z.number().min(0).max(1),
    overFrames: z.number().int().min(0).max(600).optional(),
    back: z.object({ itemRef: id.nullable(), remainingFrames: z.number().int().min(0).optional() }).strict().optional(),
    thenPreview: id.optional(),
  })
  .strict();
export type TbarDirectivePayload = z.infer<typeof TbarDirectivePayloadSchema>;

/**
 * `show.resync`'s `viewItemEnd` (SPEC v0.4.8 row 3, §5.9.4): the on-air timed
 * item's end, re-established on a restarted engine. Mirrored by
 * `nbe_protocol::ResyncViewItemEnd` (the mirror audit reads this block).
 *
 * `remainingFrames` is the item's own `itemDurationFrames` less the wall-clock
 * time since the control plane's take, rounded up to a whole frame and clamped
 * at zero (`state.ts` `viewItemEnd`). Zero ends the item on receipt. The
 * control plane parses its own end through this before it sends a resync.
 */
export const ResyncViewItemEndSchema = z
  .object({
    itemRef: z.string(),
    remainingFrames: z.number().int().min(0),
  })
  .strict();
export type ResyncViewItemEnd = z.infer<typeof ResyncViewItemEndSchema>;

/**
 * `show.resync`'s package identity (SPEC v0.4.8 row 5, §5.9.4): the package
 * the show runs on, and the control plane's load generation for it, the
 * `stateVersion` of its last `show.load`. Mirrored by
 * `nbe_protocol::ResyncPackage` (the mirror audit reads this block).
 *
 * The engine compares the pair with the load IT applied: equal, it does
 * nothing; different or none, it reloads before the rest of the resync
 * applies. A generation without a path is refused; a path without a
 * generation names no identity. The control plane parses its own pair
 * through this before it sends a resync (`state.ts` `resyncSnapshot`).
 */
export const ResyncPackageSchema = z
  .object({
    packagePath: z.string().nullable(),
    packageLoadStateVersion: z.number().int().min(0).nullable(),
  })
  .strict()
  .refine((p) => p.packageLoadStateVersion === null || p.packagePath !== null, {
    message: "a load generation with no package path",
  });
export type ResyncPackage = z.infer<typeof ResyncPackageSchema>;

export const AudioLevelCrossingFrameSchema = z
  .object({
    v: z.literal(PROTOCOL_VERSION),
    kind: z.literal("audioLevelCrossing"),
    // Unix ms, fractional: when the engine computed the crossing (v0.4.7).
    ts: z.number(),
    bus: z.string().min(1),
    thresholdDbfs: z.number(),
    direction: z.enum(["rising", "falling"]),
    levelDbfs: z.number(),
    masterFrame: z.number().int().nonnegative(),
  })
  .strict();
export type AudioLevelCrossingFrame = z.infer<typeof AudioLevelCrossingFrameSchema>;

/**
 * Every bus's peak since the last of these, ten times a second (v0.4.46
 * row 26): handed on to the clients that asked for it, and kept nowhere.
 */
export const AudioLevelsFrameSchema = z
  .object({
    v: z.literal(PROTOCOL_VERSION),
    kind: z.literal("audioLevels"),
    busPeakDbfs: z.record(z.string(), z.number()),
    // While the analyzer is on: the tick's bands, over the newest 171 ms.
    masterSpectrumDb: z.array(z.number()).length(30).optional(),
  })
  .strict();
export type AudioLevelsFrame = z.infer<typeof AudioLevelsFrameSchema>;

/**
 * SPEC v0.4.46 row 36: every file put into the show, and how far each has come
 * on the render node, the whole set. Sent at each change and after a resync.
 * `transform` is the picture whole in the View, as large as it fits;
 * `durationFrames` a clip's length in house frames; `chart` what there is to
 * choose of a chart.
 */
const ChartFactsSchema = z
  .object({ title: z.string(), lines: z.array(z.object({ id: z.string(), name: z.string() }).strict()), cases: z.array(z.string()) })
  .strict();
export type ChartFacts = z.infer<typeof ChartFactsSchema>;
export const MediaReportFrameSchema = z
  .object({
    v: z.literal(PROTOCOL_VERSION),
    kind: z.literal("media"),
    media: z.array(
      z
        .object({
          id,
          state: z.enum(["loading", "ready", "failed"]),
          transform: z.object({ x: z.number(), y: z.number(), w: z.number(), h: z.number() }).strict().optional(),
          durationFrames: z.number().int().positive().optional(),
          hasAudio: z.boolean(),
          chart: ChartFactsSchema.optional(),
          reason: z.string().optional(),
        })
        .strict(),
    ),
  })
  .strict();
export type MediaReport = z.infer<typeof MediaReportFrameSchema>["media"][number];

/**
 * SPEC v0.4.46 row 39: this Mac's cameras and microphones, and the device each
 * input of the show has. Sent at each change and after a resync. The names
 * are the operator's own ("Ana's iPhone"): only who may choose one sees them.
 */
const InputDeviceSchema = z.object({ id: z.string(), name: z.string() }).strict();
export const DevicesFrameSchema = z
  .object({
    v: z.literal(PROTOCOL_VERSION),
    kind: z.literal("devices"),
    cameras: z.array(InputDeviceSchema),
    microphones: z.array(InputDeviceSchema),
    inputs: z.array(
      z
        .object({
          input: z.string(),
          device: z.string().optional(),
          name: z.string().optional(),
          state: z.enum(["opening", "on", "unplugged", "failed", "off"]),
          runs: z.boolean(),
          reason: z.string().optional(),
        })
        .strict(),
    ),
    // Row 51: how the show stands as a camera in other programs.
    webcam: z.object({ state: z.enum(["off", "opening", "on", "missing", "failed"]), reason: z.string().optional() }).strict(),
  })
  .strict();
export type DevicesFrame = z.infer<typeof DevicesFrameSchema>;

/**
 * SPEC v0.4.46 row 62: where each slideshow is that is on the View or in the
 * Preview, the whole set. Sent at each change and after a resync. No
 * `sceneId`: an overlay's. No `assetId`: it is over, or has no picture.
 */
export const SlidesFrameSchema = z
  .object({
    v: z.literal(PROTOCOL_VERSION),
    kind: z.literal("slides"),
    slides: z.array(z.object({ on: z.enum(["view", "preview"]), sceneId: z.string().optional(), elementId: z.string(), assetId: z.string().optional() }).strict()),
  })
  .strict();
export type SlidesReport = z.infer<typeof SlidesFrameSchema>["slides"][number];

/**
 * SPEC v0.4.46 row 84: every clip on the View that ends, the whole set: the
 * master frame of its first picture, and how many house frames it lasts. Sent
 * at each change and after a resync, and not when one is over: that is to be
 * reckoned. No `sceneId`: an overlay's.
 */
export const ClipsFrameSchema = z
  .object({
    v: z.literal(PROTOCOL_VERSION),
    kind: z.literal("clips"),
    clips: z.array(
      z.object({ sceneId: z.string().optional(), elementId: z.string(), sinceFrame: z.number().int().nonnegative().safe(), frames: z.number().int().nonnegative().safe() }).strict(),
    ),
  })
  .strict();
export type ClipReport = z.infer<typeof ClipsFrameSchema>["clips"][number];

/**
 * SPEC v0.4.46 row 85: what was said into the microphone since the last one,
 * each word with the master frames it was said in, and how it is with what
 * writes it down. `pause`: whoever spoke has stopped for a moment.
 */
export const HeardFrameSchema = z
  .object({
    v: z.literal(PROTOCOL_VERSION),
    kind: z.literal("heard"),
    hears: z.enum(["off", "missing", "starting", "on", "stopped"]),
    words: z.array(
      z.object({ word: z.string().min(1).max(32), frame: z.number().int().nonnegative().safe(), frames: z.number().int().positive().max(3600) }).strict(),
    ),
    pause: z.boolean(),
  })
  .strict();
export type HeardFrame = z.infer<typeof HeardFrameSchema>;
export type HeardWord = HeardFrame["words"][number];

/**
 * Review4 step 7a (the user's ruling of 2026-11-16 23:45): `engineHello`'s
 * package, the load identity §5.9.4's resync compares. Mirrored by
 * `nbe_protocol::HelloPackage` (the mirror audit reads this block).
 */
export const EngineHelloPackageSchema = z
  .object({
    path: z.string(),
    loadStateVersion: z.number().int().nonnegative(),
  })
  .strict();

/**
 * Review4 step 7a: what a render node holds, its first frame on every
 * connection. A fact the engine does not hold is `null`. Mirrored by
 * `nbe_protocol::EngineHello` (the mirror audit reads this block). The
 * control plane keeps it and tells an engine restart from a reconnect by
 * `engineInstanceId`; adoption (step 7b) reads the rest.
 */
export const EngineHelloFrameSchema = z
  .object({
    v: z.literal(PROTOCOL_VERSION),
    kind: z.literal("engineHello"),
    engineInstanceId: z.string().min(1),
    startedAtMs: z.number(),
    showRunning: z.boolean(),
    masterFrame: z.number().int().nonnegative().nullable(),
    lastAppliedStateVersion: z.number().int().nonnegative(),
    package: EngineHelloPackageSchema.nullable(),
    viewItem: z.string().nullable(),
    viewItemStartFrame: z.number().int().nonnegative().nullable(),
    previewItem: z.string().nullable(),
    visibleOverlays: z.array(z.string()),
    fallbackActive: z.boolean(),
    recording: z.boolean(),
    streamTransportState: z.string(),
  })
  .strict();
export type EngineHelloFrame = z.infer<typeof EngineHelloFrameSchema>;

/**
 * A directive the engine refused (2026-12-02, the user's ruling: the
 * refusal's reason goes back, logged and shown in the shell). Mirrored by
 * `nbe_protocol::EngineFrame::DirectiveRefused`. No `appliedStateVersion`
 * follows it.
 */
export const DirectiveRefusedFrameSchema = z
  .object({
    v: z.literal(PROTOCOL_VERSION),
    kind: z.literal("directiveRefused"),
    stateVersion: z.number().int().nonnegative(),
    command: z.string(),
    code: z.string(),
    reason: z.string(),
  })
  .strict()
  // The receiver transform (hardening N10 implementation): a registered
  // code passes through typed; an unregistered engine word maps to
  // E_ENGINE with the original preserved at the head of the reason AT
  // THIS LAYER — the server's usual reason redaction still bounds its
  // length downstream. Never an unregistered string onward, never a
  // dropped refusal. (A plain enum here would fail the whole frame
  // parse and drop it.)
  .transform((f) => {
    const known = ErrorCodeSchema.safeParse(f.code);
    if (known.success) return { ...f, code: known.data };
    return { ...f, code: "E_ENGINE" as const, reason: `${f.code}: ${f.reason}` };
  });
export type DirectiveRefusedFrame = z.infer<typeof DirectiveRefusedFrameSchema>;

export const EngineFrameSchema = z.union([
  // The refusing frame carries a transform (above), so it cannot sit in
  // the discriminated union (zod rejects transform members there); it
  // leads the union instead, the rest discriminate as before.
  DirectiveRefusedFrameSchema,
  z.discriminatedUnion("kind", [
    EngineTelemetryFrameSchema,
    AppliedStateVersionFrameSchema,
    ItemLifecycleFrameSchema,
    ResyncRequestFrameSchema,
    AudioLevelCrossingFrameSchema,
    AudioLevelsFrameSchema,
    MediaReportFrameSchema,
    SlidesFrameSchema,
    ClipsFrameSchema,
    HeardFrameSchema,
    DevicesFrameSchema,
    EngineHelloFrameSchema,
  ]),
]);

/**
 * SPEC §5.4.1 server-push frames. Not responses: no `requestId`, never
 * confused with the Section 5.4 response shapes.
 */
export interface StateChangeFrame {
  v: typeof PROTOCOL_VERSION;
  kind: "stateChange";
  stateVersion: number;
  changed: string[];
  state: Record<string, unknown>;
}

/**
 * SPEC §5.4.1, v0.4.21 row 1: a rundown item's state changed. One frame per
 * item, after the change's `stateVersion` bump; `from` is null for an item
 * new to the rundown, `to` null for one that left it.
 */
export interface ItemStatusFrame {
  v: typeof PROTOCOL_VERSION;
  kind: "itemStatus";
  itemRef: string;
  from: string | null;
  to: string | null;
  stateVersion: number;
}

/**
 * SPEC §5.4.1, v0.4.44 row 9: a command that replied `applied: false` got
 * its directive's outcome after the reply; sent to its sender only.
 * `forRequest` is the command's request id: no `requestId`, which would make
 * it a response. Refused: the engine's `code` and redacted `reason`, and what
 * was undone (`restored`) and left (`conflicted`).
 */
export type CommandOutcomeFrame = {
  v: typeof PROTOCOL_VERSION;
  kind: "commandOutcome";
  forRequest: string;
  command: string;
  stateVersion: number;
} & (
  | { outcome: "applied" }
  | { outcome: "refused"; code: ErrorCode; reason: string; restored: string[]; conflicted: string[] }
);

/**
 * SPEC §5.9.4: the directive-only command name that carries the full
 * snapshot. Deliberately absent from `CommandPayloadSchemas` — no client may
 * issue it.
 */
export const RESYNC_COMMAND = "show.resync" as const;
/**
 * v0.4.46 row 30, directive-only: the items the operator added, the whole set
 * (`{ added: [{ id, of, sceneRef }] }`). The render node resolves an item by
 * its id, so it is told of these and of nothing else about the running order.
 */
export const RUNDOWN_ITEMS_DIRECTIVE = "rundown.items" as const;

/** v0.4.46 row 33: directive-only. Every element's changes, the whole set, as `show.resync` carries them: what an undo leaves. */
export const ELEMENT_PATCHES_DIRECTIVE = "element.patches" as const;
export type EngineFrame = z.infer<typeof EngineFrameSchema>;
