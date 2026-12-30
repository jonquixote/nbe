//! The first show's MediaMTX config stays loopback-only (Johnny's ruling of
//! 2026-12-04, GUI PR 2): WebRTC on for the board's program picture, bound
//! to 127.0.0.1, offering no interface address and asking no ICE server;
//! every other protocol and the API off. Guests (2026-12-09, B0): RTSP on,
//! loopback, TCP only, so the engine can pull a guest and publish its
//! return; any other path takes a publisher. Read as flat `key: value` lines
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
    // authHTTPAddress is a URL MediaMTX calls, not a listener: it too must stay on this machine.
    .filter(([k, v]) => (k === "authHTTPAddress" ? !/^http:\/\/127\.0\.0\.1:\d+\//.test(v) : !/^127\.0\.0\.1:\d+$/.test(v)))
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
    rtsp: "true",
    rtspTransports: "[tcp]",
    rtspEncryption: '"no"',
    hls: "false",
    srt: "false",
    moq: "false",
  };
  for (const [k, v] of Object.entries(want)) {
    if (conf.get(k) !== v) p.push(`${k} is ${conf.get(k) ?? "absent"}, want ${v}`);
  }
  p.push(...nonLoopbackAddresses(conf).map((a) => `not loopback: ${a}`));
  for (const k of ["rtmpAddress", "webrtcAddress", "webrtcLocalUDPAddress", "rtspAddress", "rtpAddress", "rtcpAddress"]) {
    if (!conf.has(k)) p.push(`${k} is absent (MediaMTX's default binds every interface)`);
  }
  return p;
}

test("the first show's MediaMTX config: WebRTC on, every listener on 127.0.0.1, nothing offered or asked off the machine", () => {
  const conf = topLevel(readFileSync(CONF, "utf8"));
  assert.deepEqual(loopbackProblems(conf), []);
  assert.equal(conf.get("webrtcAddress"), "127.0.0.1:8889", "the board's reader page");
  assert.equal(conf.get("rtmpAddress"), "127.0.0.1:19350", "the engine's publish target");
  assert.equal(conf.get("rtspAddress"), "127.0.0.1:8554", "the engine's guest pull and return (guest.rs's default NBE_MEDIA_RTSP_PORT)");
});

test("the first show's MediaMTX config asks the control plane about every publish and read (SPEC §9.6.1, B0b)", () => {
  const conf = topLevel(readFileSync(CONF, "utf8"));
  assert.equal(conf.get("authMethod"), "http", "no publish is admitted on MediaMTX's own say");
  assert.equal(conf.get("authHTTPAddress"), "http://127.0.0.1:8462/nbe/v0.3/media/auth", "the control plane's default port, on loopback");
  // v0.4.46 row 81: the API can change the media server's settings. Who may
  // ask it is the hook's to say, wherever it is turned on.
  assert.equal(conf.get("authHTTPExclude"), "[{action: metrics}, {action: pprof}]", "the API is not let past the hook");
});

test("the first show's MediaMTX config takes a guest: any path other than the program's has a publisher", () => {
  const text = readFileSync(CONF, "utf8");
  assert.match(text, /^paths:\n(?:  .*\n|    .*\n)*  all_others:\s*$/m);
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
  assert.deepEqual(bad("rtspTransports", "[udp, multicast, tcp]"), ["rtspTransports is [udp, multicast, tcp], want [tcp]"]);
  assert.deepEqual(bad("rtspAddress", null), ["rtspAddress is absent (MediaMTX's default binds every interface)"]);
  assert.deepEqual(bad("rtspAddress", ":8554"), ["not loopback: rtspAddress: :8554"]);
  assert.deepEqual(bad("authHTTPAddress", "http://10.0.0.5:8462/nbe/v0.3/media/auth"), ["not loopback: authHTTPAddress: http://10.0.0.5:8462/nbe/v0.3/media/auth"]);
  assert.deepEqual(bad("webrtcLocalTCPAddress", ":8189"), ["webrtcLocalTCPAddress is :8189, want \"\"", "not loopback: webrtcLocalTCPAddress: :8189"]);
});
