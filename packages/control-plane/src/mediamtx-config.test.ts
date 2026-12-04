//! The first show's MediaMTX config stays loopback-only (Johnny's ruling of
//! 2026-12-04, GUI PR 2): WebRTC on for the board's program picture, bound
//! to 127.0.0.1, offering no interface address and asking no ICE server;
//! every other protocol and the API off. Read as flat `key: value` lines
//! (the file's top level is flat), so no YAML dependency is added.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";

const REPO = resolve(import.meta.dirname, "../../..");
const CONF = join(REPO, "scripts/mediamtx-first-show.yml");

export function topLevel(text: string): Map<string, string> {
  const out = new Map<string, string>();
  for (const line of text.split("\n")) {
    const m = /^([A-Za-z][A-Za-z0-9]*):\s*(.*?)\s*$/.exec(line);
    if (m) out.set(m[1]!, m[2]!);
  }
  return out;
}

/** Every key ending in `Address` with a value: it must be 127.0.0.1:<port>. */
export function nonLoopbackAddresses(conf: Map<string, string>): string[] {
  return [...conf]
    .filter(([k, v]) => /Address$/.test(k) && v !== "" && v !== '""')
    .filter(([, v]) => !/^127\.0\.0\.1:\d+$/.test(v))
    .map(([k, v]) => `${k}: ${v}`);
}

export function loopbackProblems(conf: Map<string, string>): string[] {
  const p: string[] = [];
  const want: Record<string, string> = {
    webrtc: "true",
    webrtcIPsFromInterfaces: "false",
    webrtcAdditionalHosts: "[127.0.0.1]",
    webrtcICEServers2: "[]",
    webrtcLocalTCPAddress: '""',
    api: "false",
    metrics: "false",
    pprof: "false",
    playback: "false",
    rtsp: "false",
    hls: "false",
    srt: "false",
    moq: "false",
  };
  for (const [k, v] of Object.entries(want)) {
    if (conf.get(k) !== v) p.push(`${k} is ${conf.get(k) ?? "absent"}, want ${v}`);
  }
  p.push(...nonLoopbackAddresses(conf).map((a) => `not loopback: ${a}`));
  for (const k of ["rtmpAddress", "webrtcAddress", "webrtcLocalUDPAddress"]) {
    if (!conf.has(k)) p.push(`${k} is absent (MediaMTX's default binds every interface)`);
  }
  return p;
}

test("the first show's MediaMTX config: WebRTC on, every listener on 127.0.0.1, nothing offered or asked off the machine", () => {
  const conf = topLevel(readFileSync(CONF, "utf8"));
  assert.deepEqual(loopbackProblems(conf), []);
  assert.equal(conf.get("webrtcAddress"), "127.0.0.1:8889", "the board's reader page");
  assert.equal(conf.get("rtmpAddress"), "127.0.0.1:19350", "the engine's publish target");
});

test("the check refuses what MediaMTX's defaults would open (its falsification)", () => {
  const good = topLevel(readFileSync(CONF, "utf8"));
  const bad = (k: string, v: string | null): string[] => {
    const c = new Map(good);
    if (v === null) c.delete(k);
    else c.set(k, v);
    return loopbackProblems(c);
  };
  assert.deepEqual(bad("webrtcAddress", ":8889"), ["not loopback: webrtcAddress: :8889"]);
  assert.deepEqual(bad("webrtcLocalUDPAddress", "0.0.0.0:8189"), ["not loopback: webrtcLocalUDPAddress: 0.0.0.0:8189"]);
  assert.deepEqual(bad("webrtcLocalUDPAddress", null), ["webrtcLocalUDPAddress is absent (MediaMTX's default binds every interface)"]);
  assert.deepEqual(bad("webrtcIPsFromInterfaces", "true"), ["webrtcIPsFromInterfaces is true, want false"]);
  assert.deepEqual(bad("webrtcICEServers2", "[stun:stun.l.google.com:19302]"), ["webrtcICEServers2 is [stun:stun.l.google.com:19302], want []"]);
  assert.deepEqual(bad("hls", "true"), ["hls is true, want false"]);
  assert.deepEqual(bad("webrtcLocalTCPAddress", ":8189"), ["webrtcLocalTCPAddress is :8189, want \"\"", "not loopback: webrtcLocalTCPAddress: :8189"]);
});
