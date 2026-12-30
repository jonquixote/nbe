//! The live caption sidecar (SPEC §10.6, v0.4.42 row 3): the cues of the
//! stream on air, as WebVTT, timed from the stream's first frame.
//!
//! The control plane stamps each accepted `caption.cue` with its estimate of
//! the engine's master frame (`estimatedMasterFrame`: the last report,
//! advanced at the house rate), and the engine reports the master frame its
//! stream's video PTS count from (`streamBaseFrame`). A cue at frame F reads
//! `(F - base) / houseRate` on the stream's timeline, the zero a player of the
//! stream shows. The take's own sidecar is the engine's (`record/captions.rs`),
//! stamped on the engine's clock; this is the same document shape.
//!
//! Package cues (v0.4.42 row 4): an item's `captions[]` air with the item.
//! Every change of what is on the View is noted in a per-show airing log (a
//! take, a recall, the operator's fallback, `item.stop`; an adoption starts
//! the log with the engine's item); an item's cue at `atFrame` becomes a cue
//! at `start + atFrame` for each airing that reached it, cut where the airing
//! ended or where a timed item ends. The engine derives the take's the same
//! way (`record/captions.rs` `package_cues`).
//!
//! In the stream (v0.4.46 row 83) the engine puts the same cues inside the
//! pictures, when `captions.set` has them on. What the operator dumped is in
//! neither, whenever it is heard of.

/** One cue for the live sidecar: its text, the master frame it starts on, and how long it stays up. */
export interface LiveCue {
  frame: number;
  text: string;
  durationMs: number;
  /** A package cue's item left the air on this frame: the cue ends there if that is sooner. */
  untilFrame?: number;
  /** When each of its words was said, where that is known (v0.4.46 row 83). */
  words?: readonly { frame: number; frames: number }[];
}

/** How the captions go out in the stream (v0.4.46 row 83). */
export interface CaptionsOut {
  on: boolean;
  /** At the foot of the picture, or at its top, clear of a lower third and a ticker. */
  at: "foot" | "top";
  /** What the operator says is written down for them (v0.4.46 row 85). */
  hear: boolean;
}

/** What a journal says of it; as it begins when that does not read. */
export function captionsOutOf(v: unknown): CaptionsOut {
  const { on, at, hear } = (v ?? {}) as Partial<CaptionsOut>;
  return { on: on === true, at: at === "top" ? "top" : "foot", hear: hear === true };
}

/** Frames that never reached the audience: from the first up to the second. */
export type Stretch = readonly [from: number, until: number];

/** Dumps remembered: speech is in words long before so many more. */
export const DUMPED_MAX = 16;

/**
 * Whether any of it was said in the stretch: by its words' times, or, with
 * none, while it would have been on the screen. As the engine has it
 * (`record/captions.rs` `said_in`).
 */
export function saidIn(c: LiveCue, [from, until]: Stretch, fps: number): boolean {
  const touches = (frame: number, frames: number): boolean => frame < until && frame + Math.max(1, frames) > from;
  return c.words?.some((w) => touches(w.frame, w.frames)) ?? touches(c.frame, Math.floor((c.durationMs * fps) / 1000));
}

/** One caption of a package item (`Item.captions`, v0.4.42 row 4). */
export interface PackageCaption {
  atFrame: number;
  text: string;
  durationFrames?: number | undefined;
}

/** An item's captions and, for a timed item, its length in frames. */
export interface ItemCaptions {
  cues: readonly PackageCaption[];
  itemDurationFrames?: number | undefined;
}

/**
 * One change of what is on the View: from master frame `from`, `item` is on
 * air on a timeline that started at `start`, or no item (`null`).
 */
export interface Airing {
  from: number;
  item: string | null;
  start: number;
}

/** Airings retained per show; past it the oldest sheds. */
export const AIRINGS_MAX = 4096;

/** Note a change of what is on the View; the same airing noted again adds nothing. */
export function pushAiring(log: Airing[], item: string | null, start: number, from: number): void {
  const last = log[log.length - 1];
  if (last !== undefined && last.item === item && (item === null || last.start === start)) return;
  if (log.length >= AIRINGS_MAX) log.shift();
  log.push({ from, item, start });
}

/**
 * Each airing's item cues as master-frame cues: a cue at `start + atFrame`
 * is kept when it falls in the airing (`from` up to the next entry, and
 * before a timed item's end) and no later than `now`; it carries the
 * airing's end as `untilFrame`. A cue's own length is its `durationFrames`,
 * or four seconds.
 */
export function packageCues(
  airings: readonly Airing[],
  captions: ReadonlyMap<string, ItemCaptions>,
  fps: number,
  now: number,
): LiveCue[] {
  const rate = Math.max(1, fps);
  const out: LiveCue[] = [];
  for (let i = 0; i < airings.length; i++) {
    const airing = airings[i]!;
    if (airing.item === null) continue;
    const ic = captions.get(airing.item);
    if (ic === undefined) continue;
    const next = airings[i + 1]?.from;
    const itemEnd = ic.itemDurationFrames === undefined ? undefined : airing.start + ic.itemDurationFrames;
    const until = next === undefined ? itemEnd : itemEnd === undefined ? next : Math.min(next, itemEnd);
    for (const c of ic.cues) {
      const frame = airing.start + c.atFrame;
      if (frame < airing.from || frame > now || (until !== undefined && frame >= until)) continue;
      const cue: LiveCue = {
        frame,
        text: c.text,
        durationMs: c.durationFrames === undefined ? 4000 : Math.floor((c.durationFrames * 1000) / rate),
      };
      if (until !== undefined) cue.untilFrame = until;
      out.push(cue);
    }
  }
  return out;
}

/** Cues retained for the live sidecar; past it the oldest sheds (as the engine's take store does). */
export const LIVE_CUES_MAX = 4096;

/** `HH:MM:SS.mmm`, WebVTT's cue timestamp (hours always present). */
export function vttTimestamp(ms: number): string {
  const h = Math.floor(ms / 3_600_000);
  const m = Math.floor((ms % 3_600_000) / 60_000);
  const s = Math.floor((ms % 60_000) / 1000);
  const milli = ms % 1000;
  const p = (n: number, w: number): string => String(n).padStart(w, "0");
  return `${p(h, 2)}:${p(m, 2)}:${p(s, 2)}.${p(milli, 3)}`;
}

/** A cue's text made safe for a WebVTT payload: `&`, `<`, `>` escaped, lines trimmed, blank lines dropped. */
function payload(text: string): string {
  return text
    .split("\n")
    .map((l) => l.trim())
    .filter((l) => l.length > 0)
    .map((l) => l.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;"))
    .join("\n");
}

/**
 * The WebVTT document for `cues` on a stream whose video counts from master
 * frame `base` at `fps`: cues before the base are left out, each cue ends at
 * its duration or at the next cue's start, whichever is first, and a cue
 * replaced on the frame it began is never shown. No cue: the bare header, a
 * valid empty document.
 */
export function renderVtt(cues: readonly LiveCue[], base: number, fps: number): string {
  const rate = Math.max(1, fps);
  const timed = cues
    .filter((c) => c.frame >= base)
    .map((c) => {
      const start = Math.floor(((c.frame - base) * 1000) / rate);
      let end = start + c.durationMs;
      if (c.untilFrame !== undefined) end = Math.min(end, Math.floor((Math.max(0, c.untilFrame - base) * 1000) / rate));
      return { start, end, text: payload(c.text) };
    })
    .filter((c) => c.text.length > 0)
    .sort((a, b) => a.start - b.start); // stable: arrival order within a frame
  let out = "WEBVTT\n";
  let shown = 0;
  for (let i = 0; i < timed.length; i++) {
    const c = timed[i]!;
    const next = timed[i + 1];
    const end = next === undefined ? c.end : Math.min(c.end, next.start);
    if (end <= c.start) continue;
    shown += 1;
    out += `\n${shown}\n${vttTimestamp(c.start)} --> ${vttTimestamp(end)}\n${c.text}\n`;
  }
  return out;
}
