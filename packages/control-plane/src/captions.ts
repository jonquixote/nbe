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

/** One cue for the live sidecar: its text, the master frame it starts on, and how long it stays up. */
export interface LiveCue {
  frame: number;
  text: string;
  durationMs: number;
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
      return { start, end: start + c.durationMs, text: payload(c.text) };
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
