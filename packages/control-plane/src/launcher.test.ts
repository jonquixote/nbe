//! scripts/nbe, the one-command launcher (the operator's directive of
//! 2026-12-08). Its checks read the machine and never change it; `up` starts
//! the components with fresh tokens that never reach the screen; `down` stops
//! them and deletes the tokens.
//!
//! The functional case starts the REAL control plane on a spare port with a
//! stand-in engine (a shell script that prints the engine's ready line), so the
//! token plumbing is proven end to end: the admin token from its file is the
//! one the control plane accepts. MediaMTX, the bridge, the show load and the
//! board are off (`--no-*`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, writeFileSync, chmodSync, statSync, existsSync, readFileSync, readdirSync } from "node:fs";
import { createServer, type AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { randomUUID } from "node:crypto";
import WebSocket from "ws";

const NBE = fileURLToPath(new URL("../../../scripts/nbe", import.meta.url));

async function freePort(): Promise<number> {
  return new Promise((res) => {
    const s = createServer().listen(0, "127.0.0.1", () => {
      const p = (s.address() as AddressInfo).port;
      s.close(() => res(p));
    });
  });
}

function nbe(args: string[], env: Record<string, string>) {
  const r = spawnSync("bash", [NBE, ...args], {
    env: { ...process.env, ...env },
    encoding: "utf8",
    timeout: 90_000,
  });
  return { code: r.status, out: `${r.stdout}${r.stderr}` };
}

async function sandbox() {
  const home = mkdtempSync(path.join(tmpdir(), "nbe-launcher-"));
  const engine = path.join(home, "fake-engine.sh");
  writeFileSync(engine, "#!/bin/bash\necho 'show.resync applied (stand-in engine)'\nexec sleep 600\n");
  chmodSync(engine, 0o755);
  const env = {
    NBE_HOME: path.join(home, "nbe"),
    NBE_ENGINE_BIN: engine,
    NBE_CP_PORT: String(await freePort()),
    NBE_BRIDGE_PORT: String(await freePort()),
    NBE_RTMP_PORT: String(await freePort()),
  };
  return { home, env };
}

test("check reads the machine and names what is missing, changing nothing", async () => {
  const { env } = await sandbox();
  const r = nbe(["check", "--no-mediamtx", "--no-deck"], { ...env, NBE_ENGINE_BIN: "/nonexistent/nbe-engine" });
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, /FAIL {2}engine binary not found: \/nonexistent\/nbe-engine/);
  assert.match(r.out, /check: 1 fail/);
  assert.ok(!existsSync(env.NBE_HOME), "check creates nothing");
});

test("a port already in use FAILs the check, and up refuses without --force", async () => {
  const { env } = await sandbox();
  const busy = createServer().listen(Number(env.NBE_CP_PORT), "127.0.0.1");
  await new Promise((r) => busy.once("listening", r));
  try {
    const c = nbe(["check", "--no-mediamtx", "--no-deck"], env);
    assert.equal(c.code, 1, c.out);
    assert.match(c.out, new RegExp(`FAIL {2}port ${env.NBE_CP_PORT} is already in use`));
    const u = nbe(["up", "--no-mediamtx", "--no-deck", "--no-board", "--no-load"], env);
    assert.equal(u.code, 1, u.out);
    assert.match(u.out, /fix the FAIL lines above, or pass --force/);
    assert.ok(!existsSync(path.join(env.NBE_HOME, "tokens")), "a refused up makes no tokens");
  } finally {
    busy.close();
  }
});

test("a dry run prints the plan in order and starts nothing", async () => {
  const { env } = await sandbox();
  const r = nbe(["up", "--no-mediamtx", "--no-board"], { ...env, NBE_DRY_RUN: "1" });
  assert.equal(r.code, 0, r.out);
  const plan = r.out.split("\n").filter((l) => l.startsWith("  would"));
  assert.deepEqual(
    plan.map((l) => l.replace(/:.*$/, "")),
    ["  would make fresh tokens in " + path.join(env.NBE_HOME, "tokens"), "  would start cp", "  would start engine", "  would start bridge", "  would load the show"].map((l) =>
      l.replace(/:.*$/, ""),
    ),
  );
  assert.ok(!existsSync(env.NBE_HOME), "a dry run creates nothing");
});

test("up starts the control plane with tokens it accepts and never prints; down stops it and deletes them", async () => {
  const { env } = await sandbox();
  const up = nbe(["up", "--no-mediamtx", "--no-deck", "--no-board", "--no-load", "--no-build"], env);
  try {
    assert.equal(up.code, 0, up.out);
    assert.match(up.out, /started cp/);
    assert.match(up.out, /started engine/);

    const tok = path.join(env.NBE_HOME, "tokens");
    assert.equal(statSync(tok).mode & 0o777, 0o700);
    for (const f of readdirSync(tok)) {
      assert.equal(statSync(path.join(tok, f)).mode & 0o777, 0o600, f);
      const secret = readFileSync(path.join(tok, f), "utf8").trim();
      assert.ok(!up.out.includes(secret), `${f} never reaches the output`);
      for (const log of ["cp.log", "engine.log"]) {
        const text = readFileSync(path.join(env.NBE_HOME, "run", log), "utf8");
        assert.ok(!text.includes(secret), `${f} never reaches ${log}`);
      }
    }

    // The admin token from its file is the one the control plane accepts.
    const admin = readFileSync(path.join(tok, "admin.token"), "utf8").trim();
    const ws = new WebSocket(`ws://127.0.0.1:${env.NBE_CP_PORT}/nbe/v0.3`, {
      headers: { authorization: `Bearer ${admin}`, "x-nbe-role": "admin" },
    });
    const reply = await new Promise<Record<string, unknown>>((res, rej) => {
      const id = randomUUID();
      ws.on("error", rej);
      ws.on("open", () => ws.send(JSON.stringify({ v: "0.3", id, command: "system.status", payload: {} })));
      ws.on("message", (b: Buffer) => {
        const m = JSON.parse(b.toString()) as Record<string, unknown>;
        if (m.requestId === id) res(m);
      });
    });
    ws.close();
    assert.equal(reply.status, "ok", JSON.stringify(reply));

    const st = nbe(["status"], env);
    assert.match(st.out, /cp: running/);
    assert.match(st.out, /engine: running/);
  } finally {
    const down = nbe(["down"], env);
    assert.equal(down.code, 0, down.out);
    assert.match(down.out, /stopped engine/);
    assert.match(down.out, /stopped cp/);
    assert.match(down.out, /tokens deleted/);
    assert.ok(!existsSync(path.join(env.NBE_HOME, "tokens")));
  }
});
