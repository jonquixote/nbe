//! R53(a): a recording's file duration against its wall take
//! (docs/soak-protocol.md, R53; the dress's step 11).
//!
//! The bound is about 107 ms: one video frame, three 1024-sample AAC packets
//! and 10 ms of container rounding. It is audio-driven, and the video is
//! exempted because it is sparse by design. The wall take is the measured span
//! from the start applied to the stop sent, not the commanded sleep.
//!
//! A reference-machine claim since the operator's ruling on #356's dress red,
//! the further breach R53's row named: the dress asserts the bound on the
//! normative machine only (R39's lane) and prints this reading on every
//! machine, so a runner's headroom is on record.

export interface WallTakeReading {
  /** The file minus the wall take, in ms: positive when the file is longer. */
  diffMs: number;
  /** The bound either way, in ms. */
  tolMs: number;
  within: boolean;
  /** Printed on every machine. Never starts with `SKIP`: CI counts those lines. */
  line: string;
  /** The assertion's message on the normative machine (the text CI's reds have carried). */
  message: string;
}

export function wallTakeReading(fileSecs: number, wallSecs: number, houseRate: number, aacRate = 48_000): WallTakeReading {
  const tol = 1 / houseRate + (3 * 1024) / aacRate + 0.01;
  const diff = fileSecs - wallSecs;
  return {
    diffMs: diff * 1000,
    tolMs: tol * 1000,
    within: Math.abs(diff) <= tol,
    line:
      `STEP 11 DURATION: file ${fileSecs}s, wall take ${wallSecs.toFixed(3)}s, file minus take ` +
      `${(diff * 1000).toFixed(1)} ms against ±${(tol * 1000).toFixed(1)} ms (R53(a): asserted on the normative machine only)`,
    message:
      `duration ${fileSecs}s must match the ${wallSecs.toFixed(2)}s wall take within ~107ms = 1 video frame + 3 AAC + 10ms, ` +
      `audio-driven, video exempted (tol ${tol.toFixed(3)}s)`,
  };
}
