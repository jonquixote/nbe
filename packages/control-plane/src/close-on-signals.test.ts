//! The control plane's signal handler (2026-12-19): `scripts/nbe down` and
//! Ctrl-C stop it with SIGTERM or SIGINT. Without a handler Node exited on the
//! spot, `close()` never ran, and a running show's record stayed open
//! (`ended: null`). These pin the handler: it closes the server once, exits 0
//! when the close finishes, and exits 1 when it does not finish in time.

import { test } from "node:test";
import assert from "node:assert/strict";
import { EventEmitter } from "node:events";
import { closeOnSignals, SIGNAL_CLOSE_MS } from "./index.js";

function harness(close: () => Promise<void>) {
  const proc = new EventEmitter();
  const exits: number[] = [];
  const lines: string[] = [];
  let closes = 0;
  closeOnSignals(
    {
      close: () => {
        closes++;
        return close();
      },
    },
    proc as unknown as Pick<NodeJS.Process, "on">,
    (code) => exits.push(code),
    (line) => lines.push(line),
  );
  return { proc, exits, lines, closes: () => closes };
}

test("SIGTERM closes the control plane once and exits 0; a second signal changes nothing", async () => {
  let finish!: () => void;
  const h = harness(() => new Promise<void>((r) => (finish = r)));
  h.proc.emit("SIGTERM");
  h.proc.emit("SIGINT");
  assert.equal(h.closes(), 1, "one close, whatever the number of signals");
  assert.deepEqual(h.exits, [], "no exit before the close finishes");
  finish();
  await new Promise((r) => setImmediate(r));
  assert.deepEqual(h.exits, [0]);
  assert.match(h.lines[0] ?? "", /SIGTERM, closing/);
});

test("SIGINT closes it too", async () => {
  const h = harness(() => Promise.resolve());
  h.proc.emit("SIGINT");
  await new Promise((r) => setImmediate(r));
  assert.equal(h.closes(), 1);
  assert.deepEqual(h.exits, [0]);
});

test("a close that fails exits 1 and says why", async () => {
  const h = harness(() => Promise.reject(new Error("socket stuck")));
  h.proc.emit("SIGTERM");
  await new Promise((r) => setImmediate(r));
  assert.deepEqual(h.exits, [1]);
  assert.ok(h.lines.some((l) => /close failed: Error: socket stuck/.test(l)), h.lines.join("\n"));
});

test("a close that never finishes exits 1 after SIGNAL_CLOSE_MS", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const h = harness(() => new Promise<void>(() => {}));
  h.proc.emit("SIGTERM");
  t.mock.timers.tick(SIGNAL_CLOSE_MS - 1);
  assert.deepEqual(h.exits, []);
  t.mock.timers.tick(1);
  assert.deepEqual(h.exits, [1]);
});
