import { test } from "node:test";
import assert from "node:assert/strict";
import { inflateSync } from "node:zlib";

import { ARMED_PNG, ARMED_RGB, IDLE_PNG, encodePng } from "./armed-png.js";

/** Read back a PNG this module wrote: size, and the RGBA rows (filter byte 0). */
function decode(png: Buffer): { width: number; height: number; px: (x: number, y: number) => number[] } {
  assert.deepEqual([...png.subarray(0, 8)], [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], "PNG signature");
  let off = 8;
  let width = 0;
  let height = 0;
  const idat: Buffer[] = [];
  const types: string[] = [];
  while (off < png.length) {
    const len = png.readUInt32BE(off);
    const type = png.toString("ascii", off + 4, off + 8);
    const data = png.subarray(off + 8, off + 8 + len);
    types.push(type);
    if (type === "IHDR") {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      assert.equal(data[8], 8);
      assert.equal(data[9], 6);
    }
    if (type === "IDAT") idat.push(data);
    off += 12 + len;
  }
  assert.deepEqual(types, ["IHDR", "IDAT", "IEND"]);
  const raw = inflateSync(Buffer.concat(idat));
  assert.equal(raw.length, (width * 4 + 1) * height);
  return {
    width,
    height,
    px: (x, y) => [...raw.subarray(y * (width * 4 + 1) + 1 + x * 4, y * (width * 4 + 1) + 1 + x * 4 + 4)],
  };
}

test("idle: one fully transparent pixel", () => {
  const d = decode(IDLE_PNG);
  assert.equal(d.width, 1);
  assert.deepEqual(d.px(0, 0), [0, 0, 0, 0]);
});

test("armed: 96x96 amber, CONFIRM in black in the top third, the rest amber", () => {
  const d = decode(ARMED_PNG);
  assert.deepEqual([d.width, d.height], [96, 96]);
  const amber = [...ARMED_RGB, 255];
  let black = 0;
  for (let y = 0; y < 96; y++) {
    for (let x = 0; x < 96; x++) {
      const p = d.px(x, y);
      if (p.join() === "0,0,0,255") {
        black++;
        assert.ok(y < 32, `black at ${x},${y}: the word stays in the top third`);
      } else {
        assert.deepEqual(p, amber, `pixel ${x},${y}`);
      }
    }
  }
  assert.ok(black > 200, `the word is drawn (${black} black pixels)`);
  assert.deepEqual(d.px(0, 0), amber);
  assert.deepEqual(d.px(95, 95), amber);
});

test("encodePng refuses a buffer of the wrong size", () => {
  assert.throws(() => encodePng(2, 2, new Uint8Array(4)), /expected 16 bytes/);
});
