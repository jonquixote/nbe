//! The board's transition keys (SPEC v0.4.46 row 61).
//!
//! A key is a kind: the same ones, in the same places, for every show. How a
//! kind goes (how long, from which side, in what shape) is the show's first
//! preset of it, until the operator says otherwise; what they say is kept with
//! the show's running order, and undone as any change of that is. A take that
//! names a kind and nothing more goes the way the key does, from whatever
//! asks for it; one that names a preset goes as the preset was written.

import { isDeepStrictEqual } from "node:util";
import { z } from "zod";
import { DipColorSchema, WipeDirectionSchema, WipeShapeSchema } from "./protocol.js";

/** The kinds whose way can be set, in the keys' order. A sting is its clip, and a cut has no length. */
export const SWITCHES = ["mix", "wipe", "move", "slide", "swipe", "dip"] as const;
export type SwitchKind = (typeof SWITCHES)[number];
export const isSwitch = (kind: string): kind is SwitchKind => (SWITCHES as readonly string[]).includes(kind);

/** How one kind goes, as it is kept. */
export const SwitchSchema = z
  .object({
    durationFrames: z.number().int().min(1).max(600).optional(),
    direction: WipeDirectionSchema.optional(),
    shape: WipeShapeSchema.optional(),
    softness: z.number().min(0).max(1).optional(),
    matteAssetId: z.string().min(1).max(128).optional(),
    color: DipColorSchema.optional(),
  })
  .strict();
export type Switch = z.infer<typeof SwitchSchema>;

/** What each kind has to be set. */
const HAS: Record<SwitchKind, ReadonlyArray<keyof Switch>> = {
  mix: ["durationFrames"],
  wipe: ["durationFrames", "direction", "shape", "softness", "matteAssetId"],
  move: ["durationFrames"],
  slide: ["durationFrames", "direction"],
  swipe: ["durationFrames", "direction"],
  dip: ["durationFrames", "color"],
};
export const has = (kind: SwitchKind, field: string): boolean => (HAS[kind] as readonly string[]).includes(field);

/** The kinds a key is there for in every show; the rest when the show has one. */
export const ALWAYS: ReadonlySet<string> = new Set(["mix", "wipe", "move", "slide", "dip"]);

/** How long a kind takes, in seconds, when the show does not say. */
const SECONDS: Record<SwitchKind, number> = { mix: 0.5, wipe: 2 / 3, move: 2 / 3, slide: 2 / 3, swipe: 2 / 3, dip: 1 };
export const framesOf = (kind: SwitchKind, rate: number): number => Math.min(600, Math.max(1, Math.round(SECONDS[kind] * rate)));

/** What is not said: how a take without it goes. */
const PLAIN: Switch = { direction: "right", shape: "edge", softness: 0, color: "#000000" };
/** Whether two ways of one kind look the same on the air. */
export const sameWay = (kind: SwitchKind, rate: number, a: Switch, b: Switch): boolean => {
  const full = (way: Switch) => ({ durationFrames: framesOf(kind, rate), ...ofPreset(kind, PLAIN), ...way });
  return isDeepStrictEqual(full(a), full(b));
};

/** What of a preset a key goes by: what its kind has, and that alone. */
export function ofPreset(kind: SwitchKind, preset: Readonly<Record<string, unknown>> | undefined): Switch {
  const own = Object.fromEntries(Object.entries(preset ?? {}).filter(([field, v]) => has(kind, field) && v !== undefined));
  const read = SwitchSchema.safeParse(own);
  return read.success ? read.data : {};
}
