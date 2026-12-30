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
import { spawn, spawnSync } from "node:child_process";
import { cpSync, mkdtempSync, mkdirSync, rmSync, writeFileSync, chmodSync, statSync, existsSync, readFileSync, readdirSync, realpathSync, symlinkSync, utimesSync } from "node:fs";
import { createServer, type AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createHash, randomUUID } from "node:crypto";
import WebSocket from "ws";

import { encodePng } from "./armed-png.js";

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
  const r = spawnSync("/bin/bash", [NBE, ...args], {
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
    "#!/bin/bash\necho \"NBE_MEDIA_RTSP_PORT=$NBE_MEDIA_RTSP_PORT\"\necho \"NBE_PREVIEW_PUBLISH=${NBE_PREVIEW_PUBLISH:-}\"\necho \"NBE_MICS=${NBE_MICS-unset}\"\necho \"NBE_PREVIEW_THUMBS=${NBE_PREVIEW_THUMBS:-}\"\necho \"NBE_VIEW_THUMBS=${NBE_VIEW_THUMBS:-}\"\necho \"NBE_PAGE_BIN=${NBE_PAGE_BIN-unset}\"\necho 'show.resync applied (stand-in engine)'\nexec sleep 600\n",
  );
  chmodSync(engine, 0o755);
  const mediamtx = path.join(home, "fake-mediamtx.sh");
  writeFileSync(mediamtx, "#!/bin/bash\nenv | grep '^MTX_' | sort\necho \"config $1\"\necho '[RTMP] started (stand-in)'\nexec sleep 600\n");
  chmodSync(mediamtx, 0o755);
  // The web page helper: named, so nothing here builds the real one.
  const page = path.join(home, "fake-page.sh");
  writeFileSync(page, "#!/bin/bash\nexec sleep 600\n");
  chmodSync(page, 0o755);
  const env = {
    NBE_HOME: path.join(home, "nbe"),
    NBE_ENGINE_BIN: engine,
    NBE_PAGE_BIN: page,
    NBE_MEDIAMTX_BIN: mediamtx,
    NBE_CP_PORT: String(await freePort()),
    NBE_BRIDGE_PORT: String(await freePort()),
    NBE_RTMP_PORT: String(await freePort()),
    NBE_RTSP_PORT: String(await freePort()),
    NBE_WEBRTC_PORT: String(await freePort()),
    NBE_GUEST_PORT: String(await freePort()),
    NBE_MEDIA_API_PORT: String(await freePort()),
    NBE_PREVIEW_PORT: String(await freePort()),
    NBE_VIEW_PORT: String(await freePort()),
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

/** A checkout with the launcher in it and programs of these ages, in seconds; none: it was not built. */
function checkout(ages: { engine?: number; checker?: number; sources: number }) {
  const repo = mkdtempSync(path.join(tmpdir(), "nbe-checkout-"));
  const put = (file: string, words: string, age: number, mode = 0o644) => {
    const at = path.join(repo, file);
    mkdirSync(path.dirname(at), { recursive: true });
    writeFileSync(at, words, { mode });
    const then = Date.now() / 1000 - age;
    utimesSync(at, then, then);
  };
  put("crates/a/src/lib.rs", "", ages.sources);
  if (ages.engine !== undefined) put("target/release/nbe-engine", "#!/bin/bash\n", ages.engine, 0o755);
  if (ages.checker !== undefined) put("target/release/nbe-preflight", "#!/bin/bash\n", ages.checker, 0o755);
  put("packages/control-plane/node_modules/there", "", 0);
  put("shows/live_show/manifest.json", "{}", 0);
  cpSync(NBE, path.join(repo, "scripts/nbe"));
  return repo;
}

test("the show checker is built with the engine: up does not open a show with an old one or with none", async () => {
  const { env } = await sandbox();
  const run = (ages: Parameters<typeof checkout>[0], ...args: string[]) => {
    const r = spawnSync("/bin/bash", [path.join(checkout(ages), "scripts/nbe"), ...args, "--no-mediamtx", "--no-deck", "--no-board"], {
      env: { ...process.env, ...env, NBE_ENGINE_BIN: "", NBE_PREFLIGHT_BIN: "", NBE_DRY_RUN: "1" }, encoding: "utf8", timeout: 60_000,
    });
    return { code: r.status, out: `${r.stdout}${r.stderr}` };
  };
  const both = /would build: cargo build --release -p nbe-engine -p nbe-preflight/;
  assert.doesNotMatch(run({ engine: 5, checker: 5, sources: 50 }, "up").out, both, "both are newer than their sources");
  assert.match(run({ engine: 5, checker: 90, sources: 50 }, "up").out, both, "an old checker");
  assert.match(run({ engine: 90, checker: 5, sources: 50 }, "up").out, both, "an old engine");
  assert.match(run({ engine: 5, sources: 50 }, "up").out, both, "no checker");
  const never = run({ engine: 5, sources: 50 }, "check", "--no-build");
  assert.equal(never.code, 1, never.out);
  assert.match(never.out, /FAIL {2}the show checker is not built/);
});

test("nbe-stable and nbe-latest say which build they are and run that one, building nothing", async () => {
  const home = realpathSync(mkdtempSync(path.join(tmpdir(), "nbe-builds-")));
  const build = path.join(home, "builds/stable-0123abcd");
  mkdirSync(path.join(build, "scripts"), { recursive: true });
  mkdirSync(path.join(home, "bin"));
  // A subject is anybody's words: it is said, never run.
  writeFileSync(path.join(build, "BUILD"), `stable 0123abcd\n2026-12-27 20:58, "A box $(touch ${home}/ran) \`touch ${home}/ran\`"\n${"0".repeat(40)}\n2026-12-28 00:10\n${home}\n`);
  writeFileSync(path.join(build, "scripts/nbe"), '#!/bin/bash\necho "ran $0 $*"\necho "name $NBE_BUILD_NAME, checker $NBE_PREFLIGHT_BIN, home $NBE_HOME, as $NBE_SAID_AS"\n');
  symlinkSync("stable-0123abcd", path.join(home, "builds/stable"));
  for (const name of ["stable", "latest"]) cpSync(path.join(path.dirname(NBE), "nbe-run"), path.join(home, "bin", `nbe-${name}`));
  const run = (name: string, ...args: string[]) => {
    const r = spawnSync("/bin/bash", [path.join(home, "bin", `nbe-${name}`), ...args], { encoding: "utf8", cwd: "/" });
    return { code: r.status, out: `${r.stdout}${r.stderr}` };
  };
  const up = run("stable", "--audio", "null");
  assert.match(up.out, /^NBE STABLE, main as merged\n {2}build 0123abcd of 2026-12-27 20:58, "A box/, "it says so before anything else");
  assert.ok(up.out.includes(`ran ${build}/scripts/nbe up --no-build --audio null`), up.out);
  assert.ok(up.out.includes(`name stable 0123abcd, checker ${build}/target/release/nbe-preflight, home ${home}, as ${home}/bin/nbe-stable\n`), up.out);
  // The board's work is one for both: it is put aside when the build changes, and only then.
  const state = path.join(home, "run/state");
  mkdirSync(state, { recursive: true });
  writeFileSync(path.join(state, "control-plane-state.json"), "the work");
  const aside = () => (existsSync(path.join(state, "aside")) ? readdirSync(path.join(state, "aside")) : []);
  run("stable");
  assert.deepEqual(aside(), [], "the same build again");
  writeFileSync(path.join(home, "run/last-build"), "latest 4567cdef\n");
  run("stable");
  assert.equal(aside().length, 1);
  assert.match(aside()[0]!, /-latest-4567cdef\.json$/);
  assert.equal(readFileSync(path.join(state, "aside", aside()[0]!), "utf8"), "the work");
  assert.ok(run("stable", "down").out.includes(`ran ${build}/scripts/nbe down\n`));
  assert.ok(!existsSync(path.join(home, "ran")));
  const none = run("latest");
  assert.equal(none.code, 1);
  assert.match(none.out, /there is no build called latest/);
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

test("MediaMTX's guest ports, and the guest portal's, are checked only when MediaMTX is to start", async () => {
  const { env } = await sandbox();
  for (const key of ["NBE_RTSP_PORT", "NBE_WEBRTC_PORT", "NBE_MEDIA_API_PORT", "NBE_GUEST_PORT"] as const) {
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
    "MTX_API=yes",
    `MTX_APIADDRESS=127.0.0.1:${env.NBE_MEDIA_API_PORT}`,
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
    // The operator's session: the host's voice from the default input, and
    // the board's Preview thumbnails on.
    assert.match(engineLog, /^NBE_MICS=main=default$/m, "the camera takes the default mic");
    assert.match(engineLog, new RegExp(`^NBE_PREVIEW_THUMBS=${env.NBE_PREVIEW_PORT}$`, "m"));
    // The View's thumbnails too (2026-12-19): the board's View is visible
    // with no stream running.
    assert.match(engineLog, new RegExp(`^NBE_VIEW_THUMBS=${env.NBE_VIEW_PORT}$`, "m"));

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
    // down asks this session's control plane first (no show here, so
    // nothing is stopped), and the control plane closes on its SIGTERM.
    assert.match(down.out, /^  show: .*nothing to stop$/m);
    assert.match(down.out, /stopped engine/);
    assert.match(down.out, /stopped cp/);
    assert.match(down.out, /stopped mediamtx/);
    assert.match(down.out, /tokens deleted/);
    assert.ok(!existsSync(path.join(env.NBE_HOME, "tokens")));
    const cpLog = readFileSync(path.join(env.NBE_HOME, "run", "cp.log"), "utf8");
    assert.match(cpLog, /nbe control plane: SIGTERM, closing/, "the control plane closed itself, record and all");
  }
});

// 2026-12-19: `down` without STOP SHOW left a running show's record open
// (`ended: null`, read as NOT proven). `down` now stops a RUNNING show with
// show.stop, its outputs quiesced, before it stops anything. A stand-in
// control plane answers /status and the WebSocket, so the RUNNING case runs
// without an engine.
test("stop-show stops a RUNNING show with show.stop (outputs quiesced) and leaves any other state alone", async () => {
  const { createServer: createHttp } = await import("node:http");
  const { WebSocketServer } = await import("ws");
  const dir = mkdtempSync(path.join(tmpdir(), "nbe-stop-show-"));
  const tokenFile = path.join(dir, "admin.token");
  writeFileSync(tokenFile, "secret-admin-token\n", { mode: 0o600 });
  let showState = "RUNNING";
  const received: Array<{ command: string; payload: unknown; auth: string | undefined }> = [];
  const http = createHttp((req, res) => {
    if (req.url === "/nbe/v0.3/status") {
      res.setHeader("content-type", "application/json");
      res.end(JSON.stringify({ showState }));
    } else {
      res.statusCode = 404;
      res.end();
    }
  });
  const wss = new WebSocketServer({ server: http, path: "/nbe/v0.3" });
  wss.on("connection", (ws, req) => {
    ws.on("message", (b: Buffer) => {
      const m = JSON.parse(b.toString()) as { id: string; command: string; payload: unknown };
      received.push({ command: m.command, payload: m.payload, auth: req.headers.authorization });
      if (m.command === "show.stop") showState = "STOPPED";
      ws.send(JSON.stringify({ v: "0.3", requestId: m.id, status: "ok", data: {} }));
    });
  });
  await new Promise<void>((r) => http.listen(0, "127.0.0.1", () => r()));
  const port = (http.address() as AddressInfo).port;
  const helper = fileURLToPath(new URL("../../../scripts/nbe-helper.mjs", import.meta.url));
  const run = () =>
    new Promise<{ code: number | null; out: string }>((res) => {
      const c = spawn(process.execPath, [helper, "stop-show", String(port), tokenFile]);
      let out = "";
      c.stdout.on("data", (d) => (out += d));
      c.stderr.on("data", (d) => (out += d));
      c.on("close", (code) => res({ code, out }));
    });
  try {
    const running = await run();
    assert.equal(running.code, 0, running.out);
    assert.match(running.out, /show: stopped \(show\.stop, outputs first\); its record is closed/);
    assert.deepEqual(
      received.map((r) => [r.command, r.payload]),
      [["show.stop", { quiesceOutputs: true }]],
    );
    assert.equal(received[0]?.auth, "Bearer secret-admin-token", "as admin, from the token file");
    assert.ok(!running.out.includes("secret-admin-token"), "the token is never printed");

    const again = await run();
    assert.equal(again.code, 0, again.out);
    assert.match(again.out, /show: STOPPED, nothing to stop/);
    assert.equal(received.length, 1, "a show that is not running is left alone");
  } finally {
    wss.close();
    http.close();
  }
  // No control plane at all: said, exit 0, so down goes on.
  const none = await run();
  assert.equal(none.code, 0, none.out);
  assert.match(none.out, /show: the control plane did not answer/);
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

// ---------------------------------------------------------------------------
// Hardening (N2): a stale pid is never signalled, a TERM-proof component is
// escalated to KILL before tokens are deleted, token generation failure
// stops `up` by name, MediaMTX is a pinned fetch (never an unverified
// sibling binary), and Ctrl-C during `up` stops what started.
// ---------------------------------------------------------------------------

const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

function pidAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

async function until(check: () => boolean, ms: number): Promise<boolean> {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    if (check()) return true;
    await sleep(100);
  }
  return check();
}

test("down will not signal a pid that is not this session's", async () => {
  const { env } = await sandbox();
  const run = path.join(env.NBE_HOME, "run");
  mkdirSync(run, { recursive: true });
  const tok = path.join(env.NBE_HOME, "tokens");
  mkdirSync(tok, { recursive: true });
  writeFileSync(path.join(tok, "admin.token"), "x\n");
  const innocent = spawn("sleep", ["600"], { stdio: "ignore" });
  try {
    assert.ok(innocent.pid, "the innocent process started");
    // A legacy pid-only file naming a `sleep`, and a current-format file
    // whose recorded start time is not this process's (a reused pid).
    writeFileSync(path.join(run, "mediamtx.pid"), `${innocent.pid}\n`);
    writeFileSync(path.join(run, "engine.pid"), `${innocent.pid}\nMon Jan  1 00:00:00 2000\n`);
    const st = nbe(["status"], env);
    assert.ok(!st.out.includes("mediamtx: running"), st.out);
    const down = nbe(["down"], env);
    assert.equal(down.code, 0, down.out);
    assert.match(down.out, /not signalling|stale/i);
    assert.ok(pidAlive(innocent.pid), "the innocent process was signalled");
    assert.ok(!existsSync(path.join(run, "mediamtx.pid")), "stale pid file cleared");
    assert.ok(!existsSync(tok), "tokens deleted once nothing of the session is alive");
  } finally {
    innocent.kill("SIGKILL");
  }
});

test("down escalates TERM to KILL and deletes tokens only after the component is gone", async () => {
  const { env } = await sandbox();
  const engine = path.join(path.dirname(env.NBE_HOME), "fake-engine.sh");
  writeFileSync(
    engine,
    "#!/bin/bash\ntrap '' TERM\necho 'show.resync applied (stand-in engine)'\nwhile true; do sleep 1; done\n",
  );
  chmodSync(engine, 0o755);
  const up = nbe(["up", "--no-mediamtx", "--no-deck", "--no-board", "--no-load", "--no-build"], env);
  let enginePid = -1;
  try {
    assert.equal(up.code, 0, up.out);
    enginePid = Number(readFileSync(path.join(env.NBE_HOME, "run", "engine.pid"), "utf8").split("\n")[0]);
    assert.ok(pidAlive(enginePid), "the TERM-proof engine is running");
    const down = nbe(["down"], env);
    assert.equal(down.code, 0, down.out);
    assert.match(down.out, /KILL/);
    assert.ok(await until(() => !pidAlive(enginePid), 5_000), "the engine survived down");
    assert.ok(!existsSync(path.join(env.NBE_HOME, "tokens")), "tokens deleted after exit confirmed");
  } finally {
    if (enginePid > 0 && pidAlive(enginePid)) process.kill(enginePid, "SIGKILL");
    nbe(["down"], env);
  }
});

test("token generation failure stops up by name and leaves nothing half-made", async () => {
  const { home, env } = await sandbox();
  const stub = path.join(home, "stubbin");
  mkdirSync(stub, { recursive: true });
  writeFileSync(
    path.join(stub, "node"),
    `#!/bin/bash\ncase " $* " in *randomBytes*) echo "stub node: refusing" >&2; exit 3;; esac\nexec ${JSON.stringify(process.execPath)} "$@"\n`,
  );
  chmodSync(path.join(stub, "node"), 0o755);
  const r = nbe(["up", "--no-mediamtx", "--no-deck", "--no-board", "--no-load", "--no-build"], {
    ...env,
    PATH: `${stub}:${process.env.PATH ?? ""}`,
  });
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, /token generation failed/);
  assert.ok(!existsSync(path.join(env.NBE_HOME, "tokens")), "the half-made token dir was cleaned up");
  assert.ok(!existsSync(path.join(env.NBE_HOME, "run", "cp.pid")), "nothing was started");
});

test("without a MediaMTX binary, check names the pinned fetch, not a sibling spike path", async (t) => {
  if (spawnSync("which", ["mediamtx"]).status === 0) {
    t.skip("this machine has mediamtx on PATH, so the not-found line is unreachable");
    return;
  }
  const { env } = await sandbox();
  const bare: Record<string, string> = { ...env };
  delete bare.NBE_MEDIAMTX_BIN;
  const r = nbe(["check", "--no-deck"], bare);
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, /FAIL {2}MediaMTX not found/);
  assert.match(r.out, /fetch-mediamtx/);
  assert.ok(!r.out.includes("nbe-spike"), r.out);
});

test("fetch-mediamtx refuses a download whose sha256 is not the pinned one, installing nothing", async () => {
  const { home, env } = await sandbox();
  const stub = path.join(home, "stubbin");
  mkdirSync(stub, { recursive: true });
  writeFileSync(
    path.join(stub, "curl"),
    `#!/bin/bash\nout=""\nprev=""\nfor a in "$@"; do if [ "$prev" = "-o" ]; then out=$a; fi; prev=$a; done\nprintf 'not the pinned tarball' > "$out"\n`,
  );
  chmodSync(path.join(stub, "curl"), 0o755);
  const r = nbe(["fetch-mediamtx"], { ...env, PATH: `${stub}:${process.env.PATH ?? ""}` });
  assert.notEqual(r.code, 0, r.out);
  assert.match(r.out, /sha256/i);
  const cache = path.join(env.NBE_HOME, "cache");
  const installed = existsSync(cache) ? readdirSync(cache, { recursive: true }) : [];
  assert.ok(!installed.some((p) => String(p).endsWith("mediamtx")), `nothing installed: ${installed}`);
});

test("Ctrl-C during up stops what started and deletes the session tokens", async () => {
  const { env } = await sandbox();
  const engine = path.join(path.dirname(env.NBE_HOME), "fake-engine.sh");
  writeFileSync(engine, "#!/bin/bash\necho 'stand-in engine starting'\nsleep 60\necho 'show.resync applied (stand-in engine)'\nexec sleep 600\n");
  chmodSync(engine, 0o755);
  const proc = spawn("/bin/bash", [NBE, "up", "--no-mediamtx", "--no-deck", "--no-board", "--no-load", "--no-build"], {
    env: { ...process.env, ...env },
    stdio: ["ignore", "pipe", "pipe"],
    detached: true,
  });
  let out = "";
  proc.stdout?.on("data", (d: Buffer) => (out += d.toString()));
  proc.stderr?.on("data", (d: Buffer) => (out += d.toString()));
  const pids: number[] = [];
  try {
    const readPid = (n: string): number => {
      try {
        const pid = Number(readFileSync(path.join(env.NBE_HOME, "run", `${n}.pid`), "utf8").split("\n")[0]);
        return Number.isInteger(pid) && pid > 0 ? pid : -1;
      } catch {
        return -1;
      }
    };
    const started = await until(() => readPid("cp") > 0 && readPid("engine") > 0, 30_000);
    assert.ok(started, `up never reached the slow engine:\n${out}`);
    pids.push(readPid("cp"), readPid("engine"));
    // A terminal Ctrl-C signals the whole foreground process group.
    process.kill(-proc.pid!, "SIGINT");
    const code = await Promise.race([
      new Promise<number | null>((res) => proc.once("exit", (c) => res(c))),
      sleep(30_000).then(() => -1),
    ]);
    assert.notEqual(code, 0, out);
    assert.match(out, /interrupt/i);
    assert.ok(await until(() => !existsSync(path.join(env.NBE_HOME, "tokens")), 5_000), "tokens survived Ctrl-C");
    for (const pid of pids) {
      assert.ok(await until(() => !pidAlive(pid), 5_000), `component ${pid} survived Ctrl-C`);
    }
  } finally {
    if (proc.exitCode === null) proc.kill("SIGKILL");
    for (const pid of pids) if (pidAlive(pid)) process.kill(pid, "SIGKILL");
    nbe(["down"], env);
  }
});

test("a legacy pid-only file naming an innocent node process is never signalled", async () => {
  const { env } = await sandbox();
  const run = path.join(env.NBE_HOME, "run");
  mkdirSync(run, { recursive: true });
  const innocent = spawn(process.execPath, ["-e", "setTimeout(() => {}, 600000)"], { stdio: "ignore" });
  try {
    assert.ok(innocent.pid, "the innocent node started");
    // The shape every pid file written before start-times had: pid only.
    writeFileSync(path.join(run, "cp.pid"), `${innocent.pid}\n`);
    const st = nbe(["status"], env);
    assert.ok(!st.out.includes("cp: running"), st.out);
    const down = nbe(["down"], env);
    assert.equal(down.code, 0, down.out);
    assert.match(down.out, /not signalling/);
    assert.ok(pidAlive(innocent.pid), "the innocent node was signalled");
  } finally {
    innocent.kill("SIGKILL");
  }
});

test("up refuses when a token directory already exists, leaving it untouched", async () => {
  const { env } = await sandbox();
  const tok = path.join(env.NBE_HOME, "tokens");
  mkdirSync(tok, { recursive: true });
  writeFileSync(path.join(tok, "admin.token"), "keep-me\n");
  const r = nbe(["up", "--no-mediamtx", "--no-deck", "--no-board", "--no-load", "--no-build"], env);
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, /exists: a session is up/);
  assert.equal(readFileSync(path.join(tok, "admin.token"), "utf8"), "keep-me\n");
});

test("Ctrl-C during fetch-mediamtx removes its temp download", async () => {
  const { home, env } = await sandbox();
  const stub = path.join(home, "stubbin");
  mkdirSync(stub, { recursive: true });
  writeFileSync(path.join(stub, "curl"), "#!/bin/bash\nsleep 60\n");
  chmodSync(path.join(stub, "curl"), 0o755);
  const scratchTmp = path.join(home, "tmp");
  mkdirSync(scratchTmp, { recursive: true });
  const proc = spawn("/bin/bash", [NBE, "fetch-mediamtx"], {
    env: { ...process.env, ...env, PATH: `${stub}:${process.env.PATH ?? ""}`, TMPDIR: scratchTmp },
    stdio: ["ignore", "pipe", "pipe"],
    detached: true,
  });
  let out = "";
  proc.stdout?.on("data", (d: Buffer) => (out += d.toString()));
  proc.stderr?.on("data", (d: Buffer) => (out += d.toString()));
  try {
    const started = await until(() => readdirSync(scratchTmp).some((n) => n.startsWith("nbe-mediamtx.")), 15_000);
    assert.ok(started, `fetch never created its temp dir:\n${out}`);
    process.kill(-proc.pid!, "SIGINT");
    const code = await Promise.race([
      new Promise<number | null>((res) => proc.once("exit", (c) => res(c))),
      sleep(15_000).then(() => -1),
    ]);
    assert.notEqual(code, 0, out);
    assert.ok(
      await until(() => readdirSync(scratchTmp).length === 0, 5_000),
      `temp download survived Ctrl-C: ${readdirSync(scratchTmp)}`,
    );
  } finally {
    if (proc.exitCode === null) {
      try {
        process.kill(-proc.pid!, "SIGKILL");
      } catch {
        proc.kill("SIGKILL");
      }
    }
  }
});

// The goal of 2026-12-18: the operator runs the show from the board window.
test("up loads the live show and opens the one board window as admin; the old read-only board is gone", async () => {
  const { env } = await sandbox();
  const plan = (args: string[]) => {
    const r = nbe(["up", "--no-deck", "--no-mediamtx", ...args], { ...env, NBE_DRY_RUN: "1" });
    assert.equal(r.code, 0, r.out);
    return r.out;
  };
  const operating = plan([]);
  assert.match(operating, /would load the show: .*\/shows\/live_show$/m, "the operator's show by default");
  assert.match(operating, /would open the board window \(admin role\)/);
  const gone = nbe(["up", "--read-only-board"], { ...env, NBE_DRY_RUN: "1" });
  assert.notEqual(gone.code, 0, "one window only (2026-12-21)");
  assert.match(gone.out, /unknown option: --read-only-board/);
  // With no command it prints every option, to the last.
  assert.match(nbe([], env).out, /--no-board .*\n.*--no-load .*\n.*--force /);
  assert.match(plan(["--show", fileURLToPath(new URL("../../../shows/first_show", import.meta.url))]), /would load the show: .*\/shows\/first_show$/m);
});

test("--no-mic leaves the camera with no mic, even with NBE_MICS in the environment; --no-preview and --no-view turn the thumbnails off", async () => {
  const { env } = await sandbox();
  const up = nbe(["up", "--no-deck", "--no-board", "--no-load", "--no-build", "--no-mic", "--no-preview", "--no-view"], { ...env, NBE_MICS: "main=default" });
  try {
    assert.equal(up.code, 0, up.out);
    const engineLog = readFileSync(path.join(env.NBE_HOME, "run", "engine.log"), "utf8");
    assert.match(engineLog, /^NBE_MICS=unset$/m);
    assert.match(engineLog, /^NBE_PREVIEW_THUMBS=$/m);
    assert.match(engineLog, /^NBE_VIEW_THUMBS=$/m);
  } finally {
    nbe(["down"], env);
  }
});

// The board's launch, as `up` makes it (the operator's path since 2026-12-18):
// this session's control plane and media server, the admin token.
// A stand-in board echoes what it was given; the token only as a digest.
test("up opens the board on this session's control plane with the admin token; down closes it", async () => {
  const { home, env } = await sandbox();
  const board = path.join(home, "fake-board.sh");
  writeFileSync(
    board,
    "#!/bin/bash\n" +
      'echo "args=$*"\n' +
      'echo "NBE_SHELL_URL=$NBE_SHELL_URL"\n' +
      'echo "NBE_SHELL_ROLE=$NBE_SHELL_ROLE"\n' +
      'echo "token_sha=$(printf %s "$NBE_SHELL_TOKEN" | shasum -a 256 | cut -c1-64)"\n' +
      'echo "NBE_MONITOR_URL=$NBE_MONITOR_URL"\n' +
      'echo "NBE_PREVIEW_THUMBS=${NBE_PREVIEW_THUMBS:-}"\n' +
      'echo "NBE_GUEST_PORT=${NBE_GUEST_PORT:-}"\n' +
      'echo "NBE_VIEW_THUMBS=${NBE_VIEW_THUMBS:-}"\n' +
      'echo "NBE_DOWN_ON_QUIT=${NBE_DOWN_ON_QUIT:-}"\n' +
      'echo "NBE_DOWN_ON_QUIT_LOG=${NBE_DOWN_ON_QUIT_LOG:-}"\n' +
      "exec sleep 600\n",
  );
  chmodSync(board, 0o755);
  const e = { ...env, NBE_BOARD_BIN: board };
  const up = nbe(["up", "--no-deck", "--no-load", "--no-build"], e);
  try {
    assert.equal(up.code, 0, up.out);
    assert.match(up.out, /started board/);
    const log = (): string => readFileSync(path.join(env.NBE_HOME, "run", "board.log"), "utf8");
    for (let i = 0; i < 50 && !log().includes("NBE_VIEW_THUMBS="); i++) await new Promise((r) => setTimeout(r, 100));
    const out = log();
    assert.match(out, /^args=$/m, "one window: no mode to name");
    assert.match(out, new RegExp(`^NBE_SHELL_URL=ws://127\\.0\\.0\\.1:${env.NBE_CP_PORT}/nbe/v0\\.3$`, "m"), "this session's control plane, not 8462");
    assert.match(out, /^NBE_SHELL_ROLE=admin$/m);
    const admin = readFileSync(path.join(env.NBE_HOME, "tokens", "admin.token"), "utf8").trim();
    assert.match(out, new RegExp(`^token_sha=${createHash("sha256").update(admin).digest("hex")}$`, "m"), "the admin token");
    assert.ok(!out.includes(admin) && !up.out.includes(admin), "the token is never printed");
    assert.match(out, new RegExp(`^NBE_MONITOR_URL=http://127\\.0\\.0\\.1:${env.NBE_WEBRTC_PORT}/live/first-show/$`, "m"), "this session's media server");
    assert.match(out, new RegExp(`^NBE_PREVIEW_THUMBS=${env.NBE_PREVIEW_PORT}$`, "m"));
    assert.match(out, new RegExp(`^NBE_VIEW_THUMBS=${env.NBE_VIEW_PORT}$`, "m"), "the board reads the View from the engine");
    // Row 19: the guest portal is up on this session's port, and the board
    // is told it (its invite is that address).
    assert.match(out, new RegExp(`^NBE_GUEST_PORT=${env.NBE_GUEST_PORT}$`, "m"));
    const portal = await fetch(`http://127.0.0.1:${env.NBE_GUEST_PORT}/guest`);
    assert.equal(portal.status, 200, "the guest portal answers on its port");
    assert.equal((await fetch(`http://127.0.0.1:${env.NBE_GUEST_PORT}/status`)).status, 404, "and serves nothing else");
    // The operator's word of 2026-12-21: quitting the board turns the session off.
    assert.ok(out.split("\n").includes(`NBE_DOWN_ON_QUIT=${path.resolve(path.dirname(NBE), "..", "scripts", "nbe")}`), "this session's own script");
    assert.ok(out.split("\n").includes(`NBE_DOWN_ON_QUIT_LOG=${path.join(env.NBE_HOME, "run", "down-on-quit.log")}`));
  } finally {
    const down = nbe(["down"], e);
    assert.match(down.out, /stopped board/);
  }
});

// The operator's word of 2026-12-21: "make it turn off when the app closes".
// A stand-in board quits as the real one does (DownOnQuit's own shell line:
// `scripts/nbe down`, detached, into the log) a moment after it opens. The
// whole session goes: the engine (the camera and the microphone with it),
// the control plane, the media server, and the tokens.
test("a board that quits turns its session off: engine, control plane, media server, tokens", async () => {
  const { home, env } = await sandbox();
  const board = path.join(home, "quitting-board.sh");
  writeFileSync(
    board,
    "#!/bin/bash\n" +
      "sleep 1\n" +
      // DownOnQuit.arguments(script:log:), as the board's quit runs it.
      `/bin/sh -c 'nohup "$0" down >>"$1" 2>&1 </dev/null &' "$NBE_DOWN_ON_QUIT" "$NBE_DOWN_ON_QUIT_LOG"\n` +
      "exit 0\n",
  );
  chmodSync(board, 0o755);
  const e = { ...env, NBE_BOARD_BIN: board };
  const up = nbe(["up", "--no-deck", "--no-load", "--no-build"], e);
  try {
    assert.equal(up.code, 0, up.out);
    const log = path.join(env.NBE_HOME, "run", "down-on-quit.log");
    const read = (): string => (existsSync(log) ? readFileSync(log, "utf8") : "");
    for (let i = 0; i < 150 && !read().includes("down: tokens deleted"); i++) await new Promise((r) => setTimeout(r, 100));
    const out = read();
    assert.match(out, /stopped engine/, out);
    assert.match(out, /stopped cp/, out);
    assert.match(out, /stopped mediamtx/, out);
    assert.match(out, /down: tokens deleted/, out);
    assert.ok(!existsSync(path.join(env.NBE_HOME, "tokens")), "the tokens are gone");
    assert.match(nbe(["status"], e).out, /nothing is running/);
  } finally {
    nbe(["down"], e);
  }
});

// SPEC v0.4.45 row 6: START STREAM's target from the operator's key file.
test("up hands the control plane the stream key file and never shows its contents", async () => {
  const { env } = await sandbox();
  const key = "rtmps://live.example.com/app/live_0123456789abcdefghijklmnop";
  mkdirSync(env.NBE_HOME, { recursive: true, mode: 0o700 });
  const keyFile = path.join(env.NBE_HOME, "stream-url");
  writeFileSync(keyFile, `${key}\n`, { mode: 0o600 });
  const up = nbe(["up", "--no-deck", "--no-board", "--no-load", "--no-build"], env);
  try {
    assert.equal(up.code, 0, up.out);
    assert.ok(up.out.includes(`the key file ${keyFile} is the Custom place until one is set on the board (its contents are never shown)`), up.out);
    assert.ok(!up.out.includes(key), "the target never reaches the screen");
    assert.ok(!readFileSync(path.join(env.NBE_HOME, "run", "cp.log"), "utf8").includes(key), "nor the control plane's log");
  } finally {
    nbe(["down"], env);
  }
});

// v0.4.46 row 42: what is set on the board outlives `down`, and is not among
// the run's files, which are there to be looked through.
test("up keeps the board's stream keys beside the operator's own files, shut to others", async () => {
  const { env } = await sandbox();
  const key = "live_0123456789abcdefghijklmnop";
  mkdirSync(env.NBE_HOME, { recursive: true, mode: 0o700 });
  const file = path.join(env.NBE_HOME, "stream-places.json");
  writeFileSync(file, JSON.stringify({ twitch: { key, on: true } }));
  chmodSync(file, 0o644);
  const up = nbe(["up", "--no-deck", "--no-board", "--no-load", "--no-build"], env);
  try {
    assert.equal(up.code, 0, up.out);
    assert.equal(statSync(file).mode & 0o777, 0o600, "the control plane has this file, and shut it");
    assert.ok(!up.out.includes(key));
    assert.ok(!readFileSync(path.join(env.NBE_HOME, "run", "cp.log"), "utf8").includes(key));
  } finally {
    nbe(["down"], env);
  }
  assert.ok(readFileSync(file, "utf8").includes(key), "it is there tomorrow");
});

test("up builds the web page helper and gives it to the engine; without one the show still comes up", async () => {
  const { env } = await sandbox();
  const { NBE_PAGE_BIN: _named, ...unnamed } = env;
  const plan = nbe(["up", "--no-board"], { ...unnamed, NBE_DRY_RUN: "1" });
  assert.match(plan.out, /would build: swift build --product nbe-page/);
  assert.doesNotMatch(nbe(["up", "--no-board"], { ...env, NBE_DRY_RUN: "1" }).out, /nbe-page/, "a helper named is a helper built");

  const cases: [string, string][] = [[env.NBE_PAGE_BIN, env.NBE_PAGE_BIN], [path.join(env.NBE_HOME, "nowhere"), "unset"]];
  for (const [bin, given] of cases) {
    const up = nbe(["up", "--no-deck", "--no-board", "--no-load", "--no-build"], { ...env, NBE_PAGE_BIN: bin });
    try {
      assert.equal(up.code, 0, up.out);
      const log = readFileSync(path.join(env.NBE_HOME, "run", "engine.log"), "utf8");
      assert.ok(log.includes(`NBE_PAGE_BIN=${given}\n`), log);
    } finally {
      nbe(["down"], env);
    }
  }
});

// SPEC v0.4.46 row 49: nbe.app. What its window reads of a start, in order.
const started = (home: string): string[] => {
  const file = path.join(home, "run", "start");
  return existsSync(file) ? readFileSync(file, "utf8").split("\n").filter(Boolean) : [];
};

test("up --app tells the app's window how it is getting on, and how to join; down leaves nothing to join", async () => {
  const { home, env } = await sandbox();
  const board = path.join(home, "no-board.sh");
  writeFileSync(board, "#!/bin/bash\nexec sleep 600\n");
  chmodSync(board, 0o755);
  const e = { ...env, NBE_BOARD_BIN: board };
  const up = nbe(["up", "--app", "--no-deck", "--no-load", "--no-build"], e);
  const run = path.join(env.NBE_HOME, "run");
  try {
    assert.equal(up.code, 0, up.out);
    const said = started(env.NBE_HOME);
    assert.match(said[0] ?? "", /^by \d+$/);
    assert.deepEqual(said.filter((l) => !/^(by|warn) /.test(l)), ["step check", "step media", "step control", "step engine", "up"]);
    assert.ok(!existsSync(path.join(run, "board.pid")), "the app's own window is the board");
    const given = readFileSync(path.join(run, "board.env"), "utf8").split("\n");
    assert.ok(given.includes(`NBE_SHELL_URL=ws://127.0.0.1:${env.NBE_CP_PORT}/nbe/v0.3`));
    assert.ok(given.includes(`NBE_DOWN_ON_QUIT=${path.resolve(path.dirname(NBE), "..", "scripts", "nbe")}`), "quitting the app turns the session off too");
    const token = given.find((l) => l.startsWith("NBE_SHELL_TOKEN_FILE="))?.slice("NBE_SHELL_TOKEN_FILE=".length) ?? "";
    const admin = readFileSync(token, "utf8").trim();
    assert.ok(admin.length > 20);
    assert.ok(!given.join("\n").includes(admin) && !said.join("\n").includes(admin), "it names the token's file, not the token");
  } finally {
    nbe(["down"], e);
  }
  assert.ok(!existsSync(path.join(run, "board.env")));
});

test("up --app says why it does not start, and clears what a dead session left", async () => {
  const { env } = await sandbox();
  const busy = createServer().listen(Number(env.NBE_CP_PORT), "127.0.0.1");
  await new Promise((r) => busy.once("listening", r));
  const go = (e: Record<string, string>) => nbe(["up", "--app", "--no-deck", "--no-load", "--no-build"], e);
  try {
    assert.equal(go(env).code, 1);
    const said = started(env.NBE_HOME);
    assert.ok(said.some((l) => l.startsWith(`fail port ${env.NBE_CP_PORT} is already in use`)), said.join("\n"));
    assert.match(said.at(-1) ?? "", /^end /);
  } finally {
    busy.close();
  }

  // The Mac lost its power: tokens and pid files, and nobody there.
  const run = path.join(env.NBE_HOME, "run");
  rmSync(path.join(run, "start"));
  mkdirSync(path.join(env.NBE_HOME, "tokens"));
  writeFileSync(path.join(env.NBE_HOME, "tokens", "admin.token"), "old\n");
  writeFileSync(path.join(run, "cp.pid"), "999999\nThu Jan  1 00:00:00 1970\n");
  const plain = nbe(["up", "--no-board", "--no-deck", "--no-load", "--no-build"], env);
  assert.equal(plain.code, 1, "a terminal's up leaves it to its reader");
  const up = go(env);
  try {
    assert.equal(up.code, 0, up.out);
    assert.deepEqual(started(env.NBE_HOME).slice(1, 3), ["step leftover", "step check"]);
    assert.notEqual(readFileSync(path.join(env.NBE_HOME, "tokens", "admin.token"), "utf8"), "old\n");
  } finally {
    nbe(["down"], env);
  }

  const broken = path.join(env.NBE_HOME, "broken-engine.sh");
  writeFileSync(broken, "#!/bin/bash\necho no\nexit 3\n");
  chmodSync(broken, 0o755);
  rmSync(path.join(run, "start"));
  assert.equal(go({ ...env, NBE_ENGINE_BIN: broken }).code, 1);
  assert.deepEqual(started(env.NBE_HOME).slice(-3), ["step engine", "fail engine did not start", "end nbe up failed"]);
});

test("nbe app makes an app that keeps its signature, and its helper starts the session and stays with the engine", { skip: process.platform !== "darwin" }, async () => {
  const { home, env } = await sandbox();
  const picture = path.join(home, "icon.png");
  writeFileSync(picture, encodePng(16, 16, new Uint8Array(16 * 16 * 4).fill(0xff)));
  const board = path.join(home, "icon-board.sh");
  writeFileSync(board, `#!/bin/bash\n[ "$1" = --icon ] && mkdir -p "$2" && cp '${picture}' "$2/icon_16x16.png"\n`);
  chmodSync(board, 0o755);
  const dir = path.join(home, "Applications");
  const plain = { ...env, NBE_BOARD_BIN: board, NBE_APP_DIR: dir };
  const e = { ...plain, NBE_APP_ENV: "kept" };
  const app = path.join(dir, "nbe.app");
  const helper = path.join(app, "Contents", "Helpers", "nbe.app");
  const identity = (of: string): string => {
    const r = spawnSync("codesign", ["-dvvv", of], { encoding: "utf8" });
    return /^CDHash=(\w+)$/m.exec(r.stderr)?.[1] ?? `none: ${r.stderr}`;
  };

  mkdirSync(app, { recursive: true });
  const other = nbe(["app"], e);
  assert.equal(other.code, 1);
  assert.match(other.out, /is another app: move it away first/);
  rmSync(app, { recursive: true });

  const made = nbe(["app"], plain);
  assert.equal(made.code, 0, made.out);
  assert.equal(spawnSync("codesign", ["--verify", "--deep", "--strict", app]).status, 0, "signed whole");
  assert.equal(readFileSync(path.join(env.NBE_HOME, "path"), "utf8").trim(), process.env["PATH"], "a Dock's app is told where node is");
  const words = (key: string): string => spawnSync("plutil", ["-extract", key, "raw", path.join(helper, "Contents", "Info.plist")], { encoding: "utf8" }).stdout;
  assert.match(words("NSCameraUsageDescription"), /camera/, "macOS asks with these words, and refuses without");
  assert.match(words("NSMicrophoneUsageDescription"), /microphone/);
  const first = identity(helper);
  assert.match(first, /^[0-9a-f]{40}$/);
  assert.match(nbe(["app"], plain).out, /there already/);
  assert.equal(identity(helper), first, "what macOS allowed is allowed still");

  // It has the camera to lend: nobody who opens it says what it runs.
  const signature = spawnSync("codesign", ["-dvvv", "--entitlements", "-", helper], { encoding: "utf8" });
  assert.match(signature.stderr, /flags=0x\w+\(adhoc,runtime\)/, "no library is put into it");
  assert.match(signature.stdout, /com\.apple\.security\.device\.camera/);
  assert.match(signature.stdout, /com\.apple\.security\.device\.audio-input/);
  assert.doesNotMatch(readFileSync(path.join(helper, "Contents", "Resources", "nbe.conf"), "utf8"), /env kept/);
  const lent = path.join(home, "lent.app");
  cpSync(helper, lent, { recursive: true });
  const repo = path.join(home, "repo");
  mkdirSync(path.join(repo, "scripts"), { recursive: true });
  const told = path.join(home, "told");
  writeFileSync(path.join(repo, "scripts", "nbe"), `#!/bin/bash\necho "ran $*" > '${told}'\nenv >> '${told}'\nexit 1\n`);
  const lentHome = path.join(home, "lent");
  writeFileSync(path.join(lent, "Contents", "Resources", "nbe.conf"), `role show\nrepo ${repo}\nhome ${lentHome}\nask no\n`);
  const trap = path.join(home, "trap.sh");
  writeFileSync(trap, `echo trapped >> '${told}'\n`);
  const lending = spawnSync(path.join(lent, "Contents", "MacOS", "nbe"), [], {
    env: { ...process.env, NBE_HOME: home, NBE_ENGINE_BIN: "/nowhere", BASH_ENV: trap, NODE_OPTIONS: "--no-warnings", NBE_APP_ENV: "kept" },
  });
  assert.equal(lending.status, 1);
  const heard = readFileSync(told, "utf8");
  assert.match(heard, /^ran up --app$/m);
  assert.match(heard, new RegExp(`^NBE_HOME=${lentHome}$`, "m"), "the home it was made for");
  assert.doesNotMatch(heard, /trapped|NBE_ENGINE_BIN|BASH_ENV|NODE_OPTIONS|NBE_APP_ENV/);

  assert.equal(nbe(["app"], e).code, 0, "made again, for this test");

  // The helper, with a session's plan in place of a session.
  mkdirSync(path.join(env.NBE_HOME, "run"), { recursive: true });
  const engine = spawn("sleep", ["60"]);
  writeFileSync(path.join(env.NBE_HOME, "run", "engine.pid"), `${engine.pid}\n`);
  const show = spawn(path.join(helper, "Contents", "MacOS", "nbe"), [], { env: { ...process.env, ...e, NBE_DRY_RUN: "1", PATH: "/usr/bin:/bin" }, stdio: "ignore" });
  const gone = new Promise<number | null>((r) => show.once("exit", (code) => r(code)));
  try {
    const log = path.join(env.NBE_HOME, "run", "up.log");
    for (let i = 0; i < 300 && !(existsSync(log) && readFileSync(log, "utf8").includes("would start engine")); i++) await new Promise((r) => setTimeout(r, 100));
    const out = readFileSync(log, "utf8");
    assert.match(out, /would start engine/);
    assert.match(out, /ok {4}node:/, "node is found where the terminal finds it");
    assert.doesNotMatch(out, /would start board/);
    assert.equal(statSync(log).mode & 0o777, 0o600);
    assert.deepEqual(started(env.NBE_HOME), [`by ${show.pid}`], "no question asked of macOS");
    await new Promise((r) => setTimeout(r, 1500));
    assert.equal(show.exitCode, null, "it stays: the engine's camera is its own to lend");
    engine.kill();
    assert.equal(await gone, 0, "and goes with the engine");
  } finally {
    engine.kill();
    show.kill();
  }

  // The app itself, moved to a repository with a board that says what it got.
  const copy = path.join(home, "copy.app");
  cpSync(app, copy, { recursive: true });
  const built = path.join(repo, "apps", "nbe-macos", ".build", "debug");
  mkdirSync(built, { recursive: true });
  writeFileSync(path.join(built, "nbe-operator-shell"), '#!/bin/bash\necho "$* $NBE_REPO $NBE_APP $PATH"\n');
  chmodSync(path.join(built, "nbe-operator-shell"), 0o755);
  writeFileSync(path.join(copy, "Contents", "Resources", "nbe.conf"), `role board\nrepo ${repo}\nhome ${env.NBE_HOME}\n`);
  const window = spawnSync(path.join(copy, "Contents", "MacOS", "nbe"), [], { env: { ...process.env, ...e, PATH: "/usr/bin:/bin" }, encoding: "utf8" });
  const [flag, from, itself, found] = window.stdout.trim().split(" ");
  assert.equal(flag, "--app");
  assert.equal(from, repo);
  assert.ok(itself?.endsWith("/copy.app"), itself);
  assert.equal(found, process.env["PATH"]?.split(" ")[0]);
});
