//! scripts/nbe, the one-command launcher (the operator's directive of
//! 2026-12-08). Its checks read the machine and never change it; `up` starts
//! the components with fresh tokens that never reach the screen; `down` stops
//! them and deletes the tokens.
//!
//! The functional case starts the REAL control plane on a spare port with a
//! stand-in engine (a shell script that prints the engine's ready line), so the
//! token plumbing is proven end to end: the admin token from its file is the
//! one the control plane accepts. MediaMTX is a stand-in too, printing the
//! MTX_ overrides it was started with, so its auth hook is proven to follow
//! the control plane's port. The bridge, the show load and the board are off
//! (`--no-*`).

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
  writeFileSync(
    engine,
    "#!/bin/bash\necho \"NBE_MEDIA_RTSP_PORT=$NBE_MEDIA_RTSP_PORT\"\necho \"NBE_PREVIEW_PUBLISH=${NBE_PREVIEW_PUBLISH:-}\"\necho 'show.resync applied (stand-in engine)'\nexec sleep 600\n",
  );
  chmodSync(engine, 0o755);
  const mediamtx = path.join(home, "fake-mediamtx.sh");
  writeFileSync(mediamtx, "#!/bin/bash\nenv | grep '^MTX_' | sort\necho \"config $1\"\necho '[RTMP] started (stand-in)'\nexec sleep 600\n");
  chmodSync(mediamtx, 0o755);
  const env = {
    NBE_HOME: path.join(home, "nbe"),
    NBE_ENGINE_BIN: engine,
    NBE_MEDIAMTX_BIN: mediamtx,
    NBE_CP_PORT: String(await freePort()),
    NBE_BRIDGE_PORT: String(await freePort()),
    NBE_RTMP_PORT: String(await freePort()),
    NBE_RTSP_PORT: String(await freePort()),
    NBE_WEBRTC_PORT: String(await freePort()),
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

test("MediaMTX's guest ports are checked only when MediaMTX is to start", async () => {
  const { env } = await sandbox();
  for (const key of ["NBE_RTSP_PORT", "NBE_WEBRTC_PORT"] as const) {
    const port = env[key];
    const busy = createServer().listen(Number(port), "127.0.0.1");
    await new Promise((r) => busy.once("listening", r));
    try {
      const on = nbe(["check", "--no-deck"], env);
      assert.equal(on.code, 1, on.out);
      assert.match(on.out, new RegExp(`FAIL {2}port ${port} is already in use`), key);
      const off = nbe(["check", "--no-deck", "--no-mediamtx"], env);
      assert.equal(off.code, 0, off.out);
      assert.ok(!off.out.includes(`port ${port}`), `${key} is not MediaMTX-less up's business`);
    } finally {
      busy.close();
    }
  }
});

test("a dry run starts MediaMTX first, its auth hook and listeners on this session's ports", async () => {
  const { env } = await sandbox();
  const r = nbe(["up", "--no-deck", "--no-board", "--no-load"], { ...env, NBE_DRY_RUN: "1" });
  assert.equal(r.code, 0, r.out);
  const plan = r.out.split("\n").filter((l) => l.startsWith("  would start"));
  assert.match(plan[0] ?? "", /^ {2}would start mediamtx: env /);
  const line = plan[0] ?? "";
  for (const want of [
    `MTX_AUTHHTTPADDRESS=http://127.0.0.1:${env.NBE_CP_PORT}/nbe/v0.3/media/auth`,
    `MTX_RTMPADDRESS=127.0.0.1:${env.NBE_RTMP_PORT}`,
    `MTX_RTSPADDRESS=127.0.0.1:${env.NBE_RTSP_PORT}`,
    `MTX_WEBRTCADDRESS=127.0.0.1:${env.NBE_WEBRTC_PORT}`,
    `MTX_WEBRTCALLOWORIGINS=http://127.0.0.1:${env.NBE_WEBRTC_PORT}`,
  ]) {
    assert.ok(line.includes(` ${want} `), `${want} in: ${line}`);
  }
  assert.match(line, /scripts\/mediamtx-first-show\.yml$/);
  assert.ok(!existsSync(env.NBE_HOME), "a dry run creates nothing");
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
  const up = nbe(["up", "--no-deck", "--no-board", "--no-load", "--no-build"], env);
  try {
    assert.equal(up.code, 0, up.out);
    assert.match(up.out, /started mediamtx/);
    assert.match(up.out, /started cp/);
    assert.match(up.out, /started engine/);

    // MediaMTX's auth hook is this control plane, and the engine reads guests
    // from this MediaMTX's RTSP port (SPEC §9.6.1).
    const mtxLog = readFileSync(path.join(env.NBE_HOME, "run", "mediamtx.log"), "utf8");
    assert.match(mtxLog, new RegExp(`^MTX_AUTHHTTPADDRESS=http://127\\.0\\.0\\.1:${env.NBE_CP_PORT}/nbe/v0\\.3/media/auth$`, "m"));
    assert.match(mtxLog, new RegExp(`^MTX_RTSPADDRESS=127\\.0\\.0\\.1:${env.NBE_RTSP_PORT}$`, "m"));
    assert.match(mtxLog, /^config .*scripts\/mediamtx-first-show\.yml$/m);
    const engineLog = readFileSync(path.join(env.NBE_HOME, "run", "engine.log"), "utf8");
    assert.match(engineLog, new RegExp(`^NBE_MEDIA_RTSP_PORT=${env.NBE_RTSP_PORT}$`, "m"));
    assert.match(engineLog, /^NBE_PREVIEW_PUBLISH=$/m, "no --lan: the engine publishes no Preview");

    const tok = path.join(env.NBE_HOME, "tokens");
    assert.equal(statSync(tok).mode & 0o777, 0o700);
    for (const f of readdirSync(tok)) {
      assert.equal(statSync(path.join(tok, f)).mode & 0o777, 0o600, f);
      const secret = readFileSync(path.join(tok, f), "utf8").trim();
      assert.ok(!up.out.includes(secret), `${f} never reaches the output`);
      for (const log of ["cp.log", "engine.log", "mediamtx.log"]) {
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
    assert.match(st.out, /mediamtx: running/);
    assert.match(st.out, /cp: running/);
    assert.match(st.out, /engine: running/);
  } finally {
    const down = nbe(["down"], env);
    assert.equal(down.code, 0, down.out);
    assert.match(down.out, /stopped engine/);
    assert.match(down.out, /stopped cp/);
    assert.match(down.out, /stopped mediamtx/);
    assert.match(down.out, /tokens deleted/);
    assert.ok(!existsSync(path.join(env.NBE_HOME, "tokens")));
  }
});

// SPEC §9.6.4 (v0.4.42 row 5; build order B3a): --lan.
test("--lan opens MediaMTX's WebRTC media to the network in the plan; without it the media stays on loopback; it needs MediaMTX", async () => {
  const { env } = await sandbox();
  const mtxLine = (args: string[]) => {
    const r = nbe(["up", "--no-deck", "--no-board", "--no-load", ...args], { ...env, NBE_DRY_RUN: "1" });
    assert.equal(r.code, 0, r.out);
    return r.out.split("\n").find((l) => l.startsWith("  would start mediamtx")) ?? "";
  };
  assert.ok(mtxLine(["--lan"]).includes(" MTX_WEBRTCLOCALUDPADDRESS=:8189 "), mtxLine(["--lan"]));
  assert.ok(!mtxLine([]).includes("MTX_WEBRTCLOCALUDPADDRESS"), mtxLine([]));
  const both = nbe(["up", "--lan", "--no-mediamtx"], { ...env, NBE_DRY_RUN: "1" });
  assert.equal(both.code, 1, both.out);
  assert.match(both.out, /--lan serves the program from MediaMTX: it cannot go with --no-mediamtx/);
});

// The operator's flag of 2026-12-14: --lan's WHEP listener is plain HTTP.
test("--lan warns that a viewer's token crosses the network in cleartext; without --lan nothing is said", async () => {
  const { env } = await sandbox();
  const port = String(await freePort());
  const on = nbe(["check", "--no-deck", "--lan"], { ...env, NBE_WHEP_PORT: port });
  assert.equal(on.code, 0, on.out);
  assert.match(
    on.out,
    new RegExp(`WARN {2}--lan: the WHEP listener on port ${port} is plain HTTP, not TLS: each viewer's controller token crosses this network in cleartext`),
  );
  assert.match(on.out, /Give a remote viewer the monitor token \(it can watch, not command\)/);
  const off = nbe(["check", "--no-deck"], { ...env, NBE_WHEP_PORT: port });
  assert.equal(off.code, 0, off.out);
  assert.ok(!off.out.includes("cleartext"), off.out);
});

test("the WHEP port is checked only with --lan", async () => {
  const { env } = await sandbox();
  const port = String(await freePort());
  const busy = createServer().listen(Number(port), "127.0.0.1");
  await new Promise((r) => busy.once("listening", r));
  try {
    const on = nbe(["check", "--no-deck", "--lan"], { ...env, NBE_WHEP_PORT: port });
    assert.equal(on.code, 1, on.out);
    assert.match(on.out, new RegExp(`FAIL {2}port ${port} is already in use`));
    const off = nbe(["check", "--no-deck"], { ...env, NBE_WHEP_PORT: port });
    assert.equal(off.code, 0, off.out);
    assert.ok(!off.out.includes(`port ${port}`), off.out);
  } finally {
    busy.close();
  }
});

test("up gives the control plane the program's WHEP feed; --lan adds the WHEP-only listener, behind a controller token", async () => {
  const { env } = await sandbox();
  // The stand-in MediaMTX answers nothing on its WebRTC port, so a configured
  // feed is a 502 (the media server did not answer), an unconfigured one a 503.
  const whepPort = String(await freePort());
  const lanEnv = { ...env, NBE_WHEP_PORT: whepPort, NBE_WHEP_HOST: "127.0.0.1" };
  const up = nbe(["up", "--lan", "--no-deck", "--no-board", "--no-load", "--no-build"], lanEnv);
  try {
    assert.equal(up.code, 0, up.out);
    assert.match(
      up.out,
      new RegExp(`the program and the Preview over WHEP on this network: POST http://<this Mac's address>:${whepPort}/nbe/v0\\.3/whep/program \\(or /whep/preview\\)`),
    );
    // SPEC v0.4.42 row 6: the engine publishes its Preview to this MediaMTX, on loopback.
    const engineLog = readFileSync(path.join(env.NBE_HOME, "run", "engine.log"), "utf8");
    assert.match(engineLog, new RegExp(`^NBE_PREVIEW_PUBLISH=rtmp://127\\.0\\.0\\.1:${env.NBE_RTMP_PORT}/nbe/preview$`, "m"));
    const cpLog = readFileSync(path.join(env.NBE_HOME, "run", "cp.log"), "utf8");
    assert.match(cpLog, new RegExp(`WHEP only, on 127\\.0\\.0\\.1:${whepPort}`));
    const monitor = readFileSync(path.join(env.NBE_HOME, "tokens", "monitor.token"), "utf8").trim();
    const offer = (port: string, token: string | null, feed = "program") =>
      fetch(`http://127.0.0.1:${port}/nbe/v0.3/whep/${feed}`, {
        method: "POST",
        headers: { "content-type": "application/sdp", ...(token === null ? {} : { authorization: `Bearer ${token}` }) },
        body: "v=0\r\n",
      });
    for (const port of [whepPort, env.NBE_CP_PORT]) {
      assert.equal((await offer(port, null)).status, 401, port);
      const r = await offer(port, monitor);
      assert.equal(r.status, 502, `${port}: ${await r.text()}`);
      // The Preview's feed is configured too: asked of the media server, not refused unasked.
      const pv = await offer(port, monitor, "preview");
      assert.equal(pv.status, 502, `${port} preview: ${await pv.text()}`);
    }
    assert.equal((await fetch(`http://127.0.0.1:${whepPort}/nbe/v0.3/status`)).status, 404, "the LAN listener serves WHEP only");
    assert.ok(!up.out.includes(monitor) && !cpLog.includes(monitor), "the token is never printed");
  } finally {
    const down = nbe(["down"], lanEnv);
    assert.equal(down.code, 0, down.out);
  }
});
