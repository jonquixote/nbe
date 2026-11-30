//! The armed key's picture for Companion (the user's decision 3, 2026-11-29:
//! "poll GET /armed at about 4 to 5 Hz").
//!
//! Companion's own interval triggers fire at most once a second (its event
//! `interval` has `min: 1` seconds), so they cannot poll at 4-5 Hz. The
//! generic-http module (3.x) has one feedback that polls on a millisecond
//! interval: "Image from URL" (`imageFromUrl`, option `interval` in ms). The
//! bridge therefore serves each guarded key's armed state as a picture at
//! GET /armed/<page>/<bank>/<key>.png, polled every 250 ms (4 Hz):
//! - armed: an amber square with CONFIRM in black across its top third;
//!   Companion draws the key's own text over it (bottom-aligned), so the key
//!   reads CONFIRM / STOP REC, plainly not the red of a tally or a stop;
//! - not armed (or the bridge unreachable, when the feedback shows nothing):
//!   a transparent pixel, so the key's own red style shows.
//!
//! A tiny PNG writer (RGBA, one IDAT, zlib from node) and a 5x7 font holding
//! only the letters of CONFIRM: no image library.

import { deflateSync } from "node:zlib";

/** Amber, the armed state: not red (stop) and not green (take). */
export const ARMED_RGB: readonly [number, number, number] = [0xff, 0xb0, 0x00];

const FONT: Readonly<Record<string, readonly string[]>> = {
  C: [".###.", "#...#", "#....", "#....", "#....", "#...#", ".###."],
  O: [".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."],
  N: ["#...#", "##..#", "#.#.#", "#..##", "#...#", "#...#", "#...#"],
  F: ["#####", "#....", "#....", "####.", "#....", "#....", "#...."],
  I: [".###.", "..#..", "..#..", "..#..", "..#..", "..#..", ".###."],
  R: ["####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#"],
  M: ["#...#", "##.##", "#.#.#", "#.#.#", "#...#", "#...#", "#...#"],
};

const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();

function crc32(buf: Buffer): number {
  let c = 0xffffffff;
  for (const b of buf) c = CRC_TABLE[(c ^ b) & 0xff]! ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type: string, data: Buffer): Buffer {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const td = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(td));
  return Buffer.concat([len, td, crc]);
}

/** A PNG of `width` x `height` RGBA pixels (row-major, 4 bytes each). */
export function encodePng(width: number, height: number, rgba: Uint8Array): Buffer {
  if (rgba.length !== width * height * 4) throw new Error(`expected ${width * height * 4} bytes of RGBA, got ${rgba.length}`);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // colour type: RGBA
  const raw = Buffer.alloc((width * 4 + 1) * height);
  for (let y = 0; y < height; y++) {
    raw[y * (width * 4 + 1)] = 0; // filter: none
    Buffer.from(rgba.buffer, rgba.byteOffset + y * width * 4, width * 4).copy(raw, y * (width * 4 + 1) + 1);
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(raw)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

/** The picture while the key is armed: 96x96 amber, CONFIRM in black across the top third. */
export function armedPng(): Buffer {
  const size = 96;
  const scale = 2;
  const word = "CONFIRM";
  const px = new Uint8Array(size * size * 4);
  for (let i = 0; i < size * size; i++) px.set([...ARMED_RGB, 0xff], i * 4);
  const glyphW = 5 * scale;
  const gap = scale;
  const textW = word.length * glyphW + (word.length - 1) * gap;
  const x0 = Math.floor((size - textW) / 2);
  const y0 = 14;
  [...word].forEach((ch, n) => {
    const rows = FONT[ch]!;
    rows.forEach((row, gy) => {
      [...row].forEach((cell, gx) => {
        if (cell !== "#") return;
        for (let dy = 0; dy < scale; dy++) {
          for (let dx = 0; dx < scale; dx++) {
            const x = x0 + n * (glyphW + gap) + gx * scale + dx;
            const y = y0 + gy * scale + dy;
            px.set([0, 0, 0, 0xff], (y * size + x) * 4);
          }
        }
      });
    });
  });
  return encodePng(size, size, px);
}

/** The picture while the key is not armed: one transparent pixel. */
export function idlePng(): Buffer {
  return encodePng(1, 1, new Uint8Array(4));
}

export const ARMED_PNG: Buffer = armedPng();
export const IDLE_PNG: Buffer = idlePng();
