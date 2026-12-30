//! What the operator says, as captions (SPEC §10.6, v0.4.46 row 85).
//!
//! The render node writes the operator's microphone down (`crates/nbe-engine/
//! src/hear.rs`) and says each word once, with the master frames it was said
//! in. Here the words become captions of one or two rows, and go the way of
//! `caption.cue`: into the take, the live sidecar and the stream's pictures,
//! and out of all three when the operator dumps what was said.
//!
//! A caption is not waited for longer than it has to be: it is whole at the
//! end of a sentence, at a pause, when the next word does not fit, or when it
//! has been long in the making. A word heard is never taken back.

import type { HeardWord } from "./protocol.js";

/** The letters a row of the stream's captions holds, and how many rows. */
const ROW = 32;
const ROWS = 2;
/** A caption that has been so long in the making goes out with what it has. */
const LONGEST_S = 3;
/** A sentence of fewer letters waits for the next: "Yes." alone is gone before it is read. */
const SHORT = 16;
/** How long one stays: by what there is to read, within these. */
const PER_LETTER_MS = 70;
const STAYS_MS = [1500, 5000] as const;

/** A caption as `caption.cue` has it. */
export interface SaidCue {
  text: string;
  durationMs: number;
  words: HeardWord[];
}

/** `words` in rows of `ROW` letters, or null when they are more than fit. */
function rows(words: readonly HeardWord[]): string[] | null {
  const out: string[] = [];
  for (const { word } of words) {
    const last = out[out.length - 1];
    if (last !== undefined && last.length + 1 + word.length <= ROW) out[out.length - 1] = `${last} ${word}`;
    else out.push(word);
  }
  return out.length <= ROWS ? out : null;
}

/** Puts words together until they are a caption. */
export class Captioner {
  private open: HeardWord[] = [];

  /** The captions that are whole with these words, or with the pause after them. */
  hear(words: readonly HeardWord[], pause: boolean, fps: number): SaidCue[] {
    const whole: SaidCue[] = [];
    const close = (): void => {
      if (this.open.length > 0) whole.push(cueOf(this.open));
      this.open = [];
    };
    for (const w of words) {
      const [first, last] = [this.open[0], this.open[this.open.length - 1]];
      const long = first !== undefined && w.frame - first.frame >= LONGEST_S * fps;
      // Said before the last one: the show's clock began again.
      if (long || (last !== undefined && w.frame < last.frame) || rows([...this.open, w]) === null) close();
      this.open.push(w);
      if (/[.!?…]["'”’)]?$/.test(w.word) && lettersOf(this.open) >= SHORT) close();
    }
    if (pause) close();
    return whole;
  }

  /** Whatever was not whole is of what is over: another show, or nobody listens any more. */
  forget(): void {
    this.open = [];
  }
}

const lettersOf = (words: readonly HeardWord[]): number => words.reduce((n, w) => n + w.word.length + 1, -1);

function cueOf(words: HeardWord[]): SaidCue {
  const [least, most] = STAYS_MS;
  return {
    text: rows(words)!.join("\n"),
    durationMs: Math.min(most, Math.max(least, lettersOf(words) * PER_LETTER_MS)),
    words,
  };
}
