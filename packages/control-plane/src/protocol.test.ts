//! Quality-bar tests (Standards §1): round-trip every Section 16 command's
//! payload through its zod schema; audit the error-code registry against the
//! Section 16 table.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  CommandPayloadSchemas,
  CommandNames,
  DirectiveRefusedFrameSchema,
  EngineFrameSchema,
  ErrorCodeSchema,
  EnvelopeSchema,
  ResyncPackageSchema,
  ResyncViewItemEndSchema,
  TakeDirectivePayloadSchema,
} from "./protocol.js";

// The Section 16 tables are parsed OUT OF THE SPEC at test time. The lists
// used to be copied here by hand, which meant the spec could move to v0.3.2 —
// adding `item.reset` and `E_RATE_LIMITED` — while every test stayed green.
// Parsing makes spec drift a red build instead of a silent divergence.

const SPEC_PATH = new URL("../../../docs/spec.v0.4.md", import.meta.url);

function section16(): string {
  const spec = readFileSync(SPEC_PATH, "utf8");
  return spec.slice(spec.indexOf("# 16. Command API"), spec.indexOf("# 17. State machine"));
}

/** Command names from the leading cell of every Section 16 table row. */
function specCommands(): string[] {
  const rows = section16().matchAll(/^\|\s*`([a-z][a-zA-Z.]+\.[a-zA-Z.]+)`\s*\|/gm);
  return [...new Set([...rows].map((m) => m[1]!))];
}

/** Error codes from the Section 16 registry table. */
function specErrorCodes(): string[] {
  const rows = section16().matchAll(/^\|\s*`(E_[A-Z_]+)`\s*\|/gm);
  return [...new Set([...rows].map((m) => m[1]!))];
}

test("the spec tables are parseable (guards the two tests below)", () => {
  // A regex that silently matches nothing would make both audits vacuous.
  assert.ok(specCommands().length >= 50, `parsed only ${specCommands().length} commands from Section 16`);
  assert.ok(specErrorCodes().length >= 15, `parsed only ${specErrorCodes().length} error codes`);
});

test("error-code registry matches Section 16 exactly", () => {
  assert.deepEqual([...ErrorCodeSchema.options].sort(), specErrorCodes().sort());
});

test("every Section 16 command has a payload schema", () => {
  assert.deepEqual([...CommandNames].sort(), specCommands().sort());
});

// A canonical sample payload per command family; each must round-trip
// through its zod schema unchanged (defaults applied are part of the shape).
const SAMPLE_PAYLOADS: Record<string, unknown> = {
  "show.load": { packagePath: "./tests/fixtures/valid_show_v0.3" },
  "show.preflight": {},
  "show.start": {},
  "show.stop": {},
  "show.unload": {},
  "show.adopt": { force: true },
  "show.length.set": { lengthFrames: 54000 },
  "show.getState": {},
  "preview.set": { itemRef: "A1" },
  "preview.play": { playing: true },
  "view.tbar": { position: 0.5, transition: "mix" },
  "view.take": { transition: "mix", durationFrames: 15, audio: { transition: "follow" } },
  "view.cut": { itemRef: "A1" },
  "view.fallback": {},
  "view.ftb": { on: true, durationFrames: 30 },
  "scene.arm": { sceneId: "SCN_A1" },
  "scene.apply": { sceneId: "SCN_A1", target: "preview" },
  "item.arm": { itemId: "A1" },
  "item.unarm": { itemId: "A1" },
  "item.stop": { itemId: "A1" },
  "item.reset": { itemId: "A1" },
  "rundown.move": { itemId: "B1", beforeItemId: "A2" },
  "rundown.skip": { itemId: "B1", skip: true },
  "rundown.add": { itemId: "B1", beforeItemId: null },
  "rundown.remove": { itemId: "B1-2" },
  "rundown.graphic": { itemId: "B1", templateId: "lower_third", fields: { text: "Ana" } },
  "scene.set": { sceneId: "SCN_HOST", elements: [{ id: "cam" }] },
  "asset.set": { files: [{ assetId: "CLIP1", file: "storm-1.mp4", name: "Storm" }] },
  "rundown.restore": {},
  "transition.set": { kind: "wipe", shape: "circle" },
  "edit.undo": {},
  "edit.redo": {},
  "element.toggle": { elementId: "lowerThird" },
  "element.set": { elementId: "lowerThird", patch: { opacity: 0.8 } },
  "slides.step": { elementId: "trip", by: 1 },
  "graphic.show": { templateId: "lower_third", fields: { text: "Hello" } },
  "graphic.hide": { elementId: "lowerThird" },
  "graphic.update": { elementId: "lowerThird", fields: { text: "Updated" } },
  "breaking.show": { headline: "BREAKING", subhead: "details" },
  "breaking.hide": {},
  "overlay.show": { overlayId: "ticker" },
  "overlay.hide": { overlayId: "ticker" },
  "ticker.setSource": { source: "manual" },
  "ticker.override": { items: [{ text: "one", priority: 10 }], mode: "replace" },
  "ticker.clearOverride": {},
  "ticker.refreshRss": { feedId: "wire" },
  "ticker.set": { speed: 6, paused: false, way: "scroll" },
  "ticker.skip": { id: "feed-1:a", skipped: true },
  "ticker.feed.set": { url: "https://example.test/rss", on: true },
  "routine.set": { name: "Go to the break", steps: [{ command: "view.cut", payload: { itemRef: "A1" }, afterMs: 500 }], when: { kind: "clock", at: "20:00" } },
  "routine.remove": { routineId: "1" },
  "routine.run": { routineId: "1" },
  "routine.stop": { routineId: "1" },
  "routine.watch": { on: true },
  "soundboard.play": { assetId: "stab", gainDb: -6 },
  "soundboard.stop": { playbackId: "abc" },
  "soundboard.stopAll": {},
  "audio.bus.set": { bus: "music", gainDb: -12 },
  "audio.sceneLevel.set": { itemId: "A1", bus: "sfx", gainDb: -6 },
  "audio.duck": { bus: "music", enabled: true },
  "audio.dynamics.set": { processor: "compressor", active: false },
  "audio.compressor.set": { preset: "voice", ratio: 4 },
  "audio.analyzer.set": { active: true },
  "guest.mute": { guestId: "remote_1", muted: true },
  "guest.backstage": { guestId: "remote_1", backstage: false },
  "guest.message": { guestId: "remote_1", text: "Please wrap up" },
  "audio.talkback": { on: true, guestId: "remote_1" },
  "guest.connect": { guestId: "remote_1", whipUrl: "https://example.test/remote_1/whip" },
  "guest.disconnect": { guestId: "remote_1" },
  "guest.setLayout": { guestId: "remote_1", layout: "pip" },
  "guest.placeholder": { guestId: "remote_1", assetId: "fallback_slate" },
  "guest.configureReturn": { guestId: "remote_1", mode: "programMinusSelf" },
  "guest.getTurn": { guestId: "remote_1" },
  "guest.link": { guestId: "remote_1", ttlSec: 900, maxUses: 2 },
  "guest.revokeLink": { jti: "6f1c1b62-3f5a-4c55-9a7e-2a5bb7a1c0d4" },
  "browser.open": { browserId: "web", url: "https://example.test/story" },
  "webcam.set": { on: true },
  "input.set": { input: "camera:main", device: "0x1420000005ac8600", mirror: true },
  "browser.control": { browserId: "web", action: "back" },
  "browser.close": { browserId: "web" },
  "automation.enable": { ruleId: "rule_1" },
  "automation.disable": { ruleId: "rule_1" },
  "automation.hold": { hold: true },
  "snapshot.save": { name: "pre-show" },
  "snapshot.recall": { name: "pre-show" },
  "marker.add": { name: "segment-b" },
  "caption.cue": { text: "Good evening\nfrom the newsroom", durationMs: 3000, words: [{ word: "Good", frame: 300, frames: 9 }, { word: "evening", frame: 312 }] },
  "captions.set": { on: true, at: "top" },
  "plugin.reload": { pluginId: "lowerthird_anim" },
  "clock.configure": { elementId: "clock", clock: { mode: "showElapsed" } },
  "record.start": {},
  "record.stop": {},
  "stream.start": { url: "rtmp://example.test/live" },
  "stream.stop": {},
  "stream.dump": {},
  "stream.place.set": { place: "twitch", key: "live_1_x", on: true },
  "chat.set": { place: "twitch", channel: "somebody" },
  "system.status": {},
  "system.telemetry.subscribe": { intervalMs: 1000 },
  "system.telemetry.unsubscribe": {},
};

test("every Section 16 command payload round-trips through its zod schema", () => {
  for (const name of CommandNames) {
    const schema = CommandPayloadSchemas[name as keyof typeof CommandPayloadSchemas];
    const sample = SAMPLE_PAYLOADS[name];
    assert.ok(sample !== undefined, `missing sample payload for ${name}`);
    const first = schema.parse(JSON.parse(JSON.stringify(sample)));
    const second = schema.parse(JSON.parse(JSON.stringify(first)));
    assert.deepEqual(second, first, `${name} did not round-trip`);
  }
});

test("malformed envelopes are rejected", () => {
  assert.ok(!EnvelopeSchema.safeParse({}).success);
  assert.ok(!EnvelopeSchema.safeParse({ v: "0.3", id: "not-a-uuid", command: "system.status", payload: {} }).success);
  assert.ok(
    !EnvelopeSchema.safeParse({ v: "0.2", id: crypto.randomUUID(), command: "system.status", payload: {} }).success,
  );
});

test("the take payload fixture, the control plane's half: valid ones parse, invalid ones are refused (SPEC v0.4.8 row 2)", () => {
  // Shared with nbe-protocol's mirror (TakePayload). `durationFrames` is the
  // TRANSITION's length and `itemDurationFrames` the ITEM's own duration; the
  // control plane parses every take payload through this schema before it
  // sends one.
  const fixture = JSON.parse(
    readFileSync(new URL("../../../crates/nbe-protocol/tests/fixtures/take_payloads.json", import.meta.url), "utf8"),
  ) as { valid: Array<{ name: string; payload: unknown }>; invalid: Array<{ name: string; payload: unknown }> };
  assert.ok(fixture.valid.length >= 5 && fixture.invalid.length >= 3, "the fixture is not empty");
  for (const c of fixture.valid) {
    const r = TakeDirectivePayloadSchema.safeParse(c.payload);
    assert.ok(r.success, `${c.name}: must parse — ${JSON.stringify(r.success ? null : r.error.issues)}`);
  }
  for (const c of fixture.invalid) {
    assert.equal(TakeDirectivePayloadSchema.safeParse(c.payload).success, false, `${c.name}: must be refused`);
  }
  // The producer is stricter than the engine on a zero item duration, which
  // the engine's integer would read: that is the control plane's own defect.
  // (§2c, PR #37's fix-forward: this said the engine was lenient on an
  // unknown key too. It refuses one now, and the fixture's invalid cases
  // carry an unknown key to both sides.)
  assert.equal(TakeDirectivePayloadSchema.safeParse({ transition: "cut", itemDuration: 60 }).success, false, "an unknown key");
  assert.equal(TakeDirectivePayloadSchema.safeParse({ transition: "cut", itemDurationFrames: 0 }).success, false, "a zero item duration");
});

test("the resync end fixture, the control plane's half: valid ones parse, invalid ones are refused (SPEC v0.4.8 row 3)", () => {
  // Shared with nbe-protocol's mirror (ResyncViewItemEnd). The control plane
  // parses the end it puts on a `show.resync` through this schema before it
  // sends one; the clamped zero is valid, a negative (unclamped) one is not.
  const fixture = JSON.parse(
    readFileSync(new URL("../../../crates/nbe-protocol/tests/fixtures/resync_view_item_end.json", import.meta.url), "utf8"),
  ) as { valid: Array<{ name: string; end: unknown }>; invalid: Array<{ name: string; end: unknown }> };
  assert.ok(fixture.valid.length >= 2 && fixture.invalid.length >= 6, "the fixture is not empty");
  for (const c of fixture.valid) {
    const r = ResyncViewItemEndSchema.safeParse(c.end);
    assert.ok(r.success, `${c.name}: must parse — ${JSON.stringify(r.success ? null : r.error.issues)}`);
  }
  for (const c of fixture.invalid) {
    assert.equal(ResyncViewItemEndSchema.safeParse(c.end).success, false, `${c.name}: must be refused`);
  }
});

test("the resync package fixture, the control plane's half: valid pairs parse, invalid ones are refused (SPEC v0.4.8 row 5)", () => {
  // Shared with nbe-protocol's mirror (ResyncPackage::read). The control plane
  // parses the package path and load generation it puts on a `show.resync`
  // through this schema; a generation without a path is incoherent.
  const fixture = JSON.parse(
    readFileSync(new URL("../../../crates/nbe-protocol/tests/fixtures/resync_package.json", import.meta.url), "utf8"),
  ) as { valid: Array<{ name: string; pair: unknown }>; invalid: Array<{ name: string; pair: unknown }> };
  assert.ok(fixture.valid.length >= 4 && fixture.invalid.length >= 6, "the fixture is not empty");
  for (const c of fixture.valid) {
    const r = ResyncPackageSchema.safeParse(c.pair);
    assert.ok(r.success, `${c.name}: must parse — ${JSON.stringify(r.success ? null : r.error.issues)}`);
  }
  for (const c of fixture.invalid) {
    assert.equal(ResyncPackageSchema.safeParse(c.pair).success, false, `${c.name}: must be refused`);
  }
});

// ---------------------------------------------------------------------------
// directiveRefused codes (hardening N10 implementation): the receiver
// transforms, never drops. A registered engine code passes through; an
// unregistered one becomes E_ENGINE with the original word preserved in
// the reason — the frame still parses and the refusal still lands.
// ---------------------------------------------------------------------------

test("a directiveRefused frame with a registered code parses unchanged", () => {
  const frame = {
    v: "0.3",
    kind: "directiveRefused",
    stateVersion: 4,
    command: "record.start",
    code: "E_AAC_UNAVAILABLE",
    reason: "no aac",
  };
  const r = DirectiveRefusedFrameSchema.safeParse(frame);
  assert.ok(r.success, JSON.stringify(r.success ? null : r.error.issues));
  if (r.success) {
    assert.equal(r.data.code, "E_AAC_UNAVAILABLE");
    assert.equal(r.data.reason, "no aac");
  }
});

test("a directiveRefused frame with an unregistered code maps to E_ENGINE and keeps the word", () => {
  const frame = {
    v: "0.3",
    kind: "directiveRefused",
    stateVersion: 4,
    command: "record.start",
    code: "E_BOGUS_THING",
    reason: "words",
  };
  const r = EngineFrameSchema.safeParse(frame);
  assert.ok(r.success, JSON.stringify(r.success ? null : r.error.issues));
  if (r.success && r.data.kind === "directiveRefused") {
    assert.equal(r.data.code, "E_ENGINE");
    assert.ok(r.data.reason.includes("E_BOGUS_THING"), r.data.reason);
    assert.ok(r.data.reason.includes("words"), r.data.reason);
  } else {
    assert.fail(`expected a directiveRefused frame, got ${r.success ? JSON.stringify(r.data) : "unparseable"}`);
  }
});

// v0.4.46 row 36: how far each file put into the running show has come.
test("a media frame says how far each file has come, and nothing it is not known by", () => {
  const box = { x: 0.34, y: 0, w: 0.32, h: 1 };
  const frame = (media: unknown) => EngineFrameSchema.safeParse({ v: "0.3", kind: "media", media }).success;
  assert.ok(frame([]), "the last one is out");
  assert.ok(
    frame([
      { id: "media-storm", state: "ready", transform: box, durationFrames: 74, hasAudio: true },
      { id: "media-map", state: "ready", transform: box, hasAudio: false },
      { id: "media-late", state: "loading", hasAudio: false },
      { id: "media-gone", state: "failed", hasAudio: false, reason: "The file is not there any more." },
    ]),
  );
  assert.ok(!frame([{ id: "media-storm", state: "nearly", hasAudio: true }]));
  assert.ok(!frame([{ id: "media-storm", state: "ready", hasAudio: true, durationFrames: 0 }]), "a clip of nothing");
  assert.ok(!frame([{ id: "media-storm", state: "ready", hasAudio: true, file: "/Users/someone/storm.mp4" }]));
});
