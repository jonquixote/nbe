//! SPEC v0.4.46 row 11 (sheet 2 B6): talkback. The operator's microphone talks
//! to one guest, or to every guest, off the air (`audio.talkback`). The
//! control plane says who it is talking to (`talkback`), and ends the talk
//! when the guest leaves, on a resync, and when the connection that began it
//! closes: a board that goes away cannot leave the mic off the air.

import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { join } from "node:path";
import WebSocket from "ws";

import { AuditLog } from "./audit.js";
import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { CpError } from "./protocol.js";
import { MockRenderBridge } from "./render-bridge.js";
import { createControlPlaneServer } from "./server.js";
import { ControlPlaneState } from "./state.js";
import { tempDir } from "./test-tmp.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };

async function run(d: DispatchDeps, command: string, payload: Record<string, unknown>, role = "operator", connectionId = "c1") {
  return dispatch(d, buildRegistry(d), {
    connectionId,
    role: role as never,
    envelope: { v: "0.3", id: randomUUID(), command, payload },
  });
}

/** Guests G and H connected; the bridge emptied. */
async function twoGuests() {
  const state = new ControlPlaneState();
  const bridge = new MockRenderBridge();
  const deps: DispatchDeps = { state, bridge, persistence: noPersist };
  for (const g of ["G", "H"]) {
    await run(deps, "guest.connect", { guestId: g, whipUrl: `http://127.0.0.1:8889/${g}/whip` }, "producer");
  }
  bridge.drain();
  return { deps, state, bridge };
}

const talkSent = (bridge: MockRenderBridge) =>
  bridge
    .drain()
    .filter((d) => d.command === "audio.talkback")
    .map((d) => d.payload);

test("talk to a guest: the engine is told, the state names the guest and who began it, and off ends it", async () => {
  const { deps, state, bridge } = await twoGuests();
  await run(deps, "audio.talkback", { on: true, guestId: "G" });
  assert.deepEqual(talkSent(bridge), [{ on: true, guestId: "G" }]);
  assert.deepEqual(state.talkback, { guestId: "G", by: "c1" });
  assert.deepEqual(
    (state.statusSnapshot() as Record<string, unknown>)["talkback"],
    { guestId: "G" },
    "the snapshot names the guest, not the connection",
  );

  await run(deps, "audio.talkback", { on: false });
  assert.deepEqual(talkSent(bridge), [{ on: false }]);
  assert.equal(state.talkback, null);
  assert.equal((state.statusSnapshot() as Record<string, unknown>)["talkback"], null);
});

test("talk with no guest named is talk to every guest", async () => {
  const { deps, state } = await twoGuests();
  await run(deps, "audio.talkback", { on: true });
  assert.deepEqual(state.talkback, { guestId: null, by: "c1" });
});

test("talk to a guest who is not there is refused and changes nothing", async () => {
  const { deps, state, bridge } = await twoGuests();
  await run(deps, "audio.talkback", { on: true, guestId: "H" });
  bridge.drain();
  await assert.rejects(
    run(deps, "audio.talkback", { on: true, guestId: "nobody" }),
    (e: unknown) => e instanceof CpError && e.code === "E_NOT_FOUND",
  );
  assert.deepEqual(state.talkback, { guestId: "H", by: "c1" }, "the talk before it stands");
  assert.deepEqual(talkSent(bridge), [], "and the engine is told nothing");
});

test("the talked-to guest leaving ends the talk; another guest leaving does not", async () => {
  const { deps, state } = await twoGuests();
  await run(deps, "audio.talkback", { on: true, guestId: "G" });
  await run(deps, "guest.disconnect", { guestId: "H" }, "producer");
  assert.deepEqual(state.talkback, { guestId: "G", by: "c1" });
  await run(deps, "guest.disconnect", { guestId: "G" }, "producer");
  assert.equal(state.talkback, null);
});

test("a resync ends the talk (the engine ends it on the resync)", async () => {
  const { deps, state } = await twoGuests();
  await run(deps, "audio.talkback", { on: true });
  state.resyncSnapshot();
  assert.equal(state.talkback, null);
});

// -- End to end: the connection that began the talk closes ---------------------

const ADMIN = "admin-token";

function send(ws: WebSocket, command: string, payload: Record<string, unknown>): Promise<Record<string, unknown>> {
  const id = randomUUID();
  return new Promise((resolve) => {
    const onMsg = (buf: Buffer) => {
      const msg = JSON.parse(buf.toString("utf8")) as Record<string, unknown>;
      if (msg.requestId !== id) return;
      ws.off("message", onMsg);
      resolve(msg);
    };
    ws.on("message", onMsg);
    ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
  });
}

async function until(check: () => boolean, ms = 3000): Promise<boolean> {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    if (check()) return true;
    await new Promise((r) => setTimeout(r, 10));
  }
  return check();
}

test("end to end: the talk a board began ends when its connection closes, and only that board's", async (t) => {
  const state = new ControlPlaneState();
  const bridge = new MockRenderBridge();
  const server = await createControlPlaneServer({
    port: 0,
    auth: { tokens: { [ADMIN]: "admin" } },
    audit: new AuditLog(join(tempDir("nbe-talkback-"), "audit.jsonl")),
    state,
    persistence: noPersist,
    bridge,
  });
  t.after(() => server.close());
  const open = async (): Promise<WebSocket> => {
    const ws = new WebSocket(`ws://127.0.0.1:${server.port}/nbe/v0.3`, {
      headers: { authorization: `Bearer ${ADMIN}`, "x-nbe-role": "admin" },
    });
    t.after(() => ws.close());
    await new Promise<void>((resolve, reject) => {
      ws.once("open", () => resolve());
      ws.once("error", reject);
    });
    return ws;
  };
  const board = await open();
  const other = await open();
  for (const g of ["G", "H"]) {
    assert.equal((await send(board, "guest.connect", { guestId: g, whipUrl: `http://127.0.0.1:8889/${g}/whip` })).status, "ok");
  }

  // Another surface closing leaves this board's talk alone.
  assert.equal((await send(board, "audio.talkback", { on: true, guestId: "G" })).status, "ok");
  bridge.drain();
  other.close();
  await new Promise((r) => setTimeout(r, 200));
  assert.deepEqual(state.talkback?.guestId, "G", "a surface that did not begin the talk does not end it");
  assert.deepEqual(talkSent(bridge), []);

  // The board that began it closing ends it, through the command path.
  board.close();
  assert.ok(await until(() => state.talkback === null), "the talk ends with the board's connection");
  assert.deepEqual(talkSent(bridge), [{ on: false }], "and the engine is told");
});
