// Helpers for scripts/nbe. Tokens are read from their files and never printed.
//
//   node scripts/nbe-helper.mjs token-map <tokenDir>
//       The control plane's NBE_TOKENS map, on stdout, for the caller to put
//       straight into the control plane's environment.
//   node scripts/nbe-helper.mjs load <packageDir> <cpPort> <adminTokenFile>
//       show.load as admin, then wait until the engine has applied it (the
//       control plane leaves LOADING). Prints status, showState and error
//       codes only. Exit 1 on a refusal.
import { readFileSync, existsSync, readdirSync } from "node:fs";
import { createRequire } from "node:module";
import { randomUUID } from "node:crypto";
import { fileURLToPath } from "node:url";
import path from "node:path";

const here = path.dirname(fileURLToPath(import.meta.url));
const [cmd, ...args] = process.argv.slice(2);
const read = (p) => readFileSync(p, "utf8").trim();

if (cmd === "token-map") {
  const dir = args[0];
  const map = {};
  for (const role of ["operator", "admin", "render", "monitor"]) {
    const f = path.join(dir, `${role}.token`);
    if (existsSync(f)) map[read(f)] = role;
  }
  process.stdout.write(JSON.stringify(map));
} else if (cmd === "load") {
  const [pkg, port, tokenFile] = args;
  const require = createRequire(path.join(here, "../packages/control-plane/package.json"));
  const WebSocket = require("ws");
  const base = `127.0.0.1:${port}/nbe/v0.3`;
  const ws = new WebSocket(`ws://${base}`, {
    headers: { authorization: `Bearer ${read(tokenFile)}`, "x-nbe-role": "admin" },
  });
  const send = (command, payload = {}) =>
    new Promise((res, rej) => {
      const id = randomUUID();
      const t = setTimeout(() => rej(new Error(`no answer to ${command} in 60 s`)), 60000);
      const on = (b) => {
        const m = JSON.parse(b.toString());
        if (m.requestId !== id) return;
        clearTimeout(t);
        ws.off("message", on);
        res(m);
      };
      ws.on("message", on);
      ws.send(JSON.stringify({ v: "0.3", id, command, payload }));
    });
  const showState = async () => (await (await fetch(`http://${base}/status`)).json()).showState;
  ws.on("error", (e) => {
    console.log(`  load: cannot reach the control plane: ${e.message}`);
    process.exit(1);
  });
  ws.on("open", async () => {
    try {
      const l = await send("show.load", { packagePath: pkg });
      if (l.status !== "ok") {
        console.log(`  load refused: ${l.error?.code} ${l.error?.message ?? ""}`);
        process.exit(1);
      }
      // show.start is refused until the engine has applied the load (#262).
      const end = Date.now() + 60000;
      let s = await showState();
      while (s === "LOADING" && Date.now() < end) {
        await new Promise((r) => setTimeout(r, 250));
        s = await showState();
      }
      console.log(`  loaded ${path.basename(pkg)}: show ${s}`);
      process.exit(s === "LOADING" ? 1 : 0);
    } catch (e) {
      console.log(`  load: ${String(e)}`);
      process.exit(1);
    }
  });
} else if (cmd === "show-record") {
  // AC-5: the last show's dropped-frame record line (control-plane
  // show-record.ts writes it). `down` reads a record the control plane never
  // closed (it stopped before show.stop) as not proven.
  const [dir, when] = args;
  let files = [];
  try {
    files = readdirSync(dir).filter((f) => f.endsWith(".json")).sort();
  } catch {}
  if (files.length > 0) {
    const file = path.join(dir, files[files.length - 1]);
    try {
      const r = JSON.parse(readFileSync(file, "utf8"));
      const line =
        r.ended === null && when === "down"
          ? String(r.summary).replace(/\(running;[^)]*\)$/, "(NOT proven: the control plane stopped before show.stop)")
          : String(r.summary);
      console.log(`  ${r.ended === null && when !== "down" ? "this show" : "last show"}: ${line}`);
      console.log(`  its record: ${file}`);
    } catch {
      console.log(`  the last show's record could not be read: ${file}`);
    }
  }
} else {
  console.error("usage: nbe-helper.mjs token-map <dir> | load <pkg> <port> <adminTokenFile> | show-record <dir> [status|down]");
  process.exit(2);
}
