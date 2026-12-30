//! SPEC v0.4.40 rows 2 and 3: commands answer what this build did.
//!
//! - A take resolves its preset's kind when the payload names none. A zod
//!   default of "cut" on `view.take` made every preset-only take a cut.
//! - DVE is not drawn: a take through one resolves as the cut it airs as,
//!   and its result says so. (The wipe is drawn since v0.4.43 row 1: it
//!   resolves as itself, with its direction; the sting since row 2, with its
//!   clip and cut point; the move since v0.4.46 row 18, with its length.)
//! - `plugin.reload` is refused: there is no plugin runtime.
//! - `ticker.refreshRss` answers `refreshed: false` when it follows no feed.
//!
//! Through the same dispatch pipeline every command uses (no binary needed).

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { buildRegistry, dispatch, type DispatchDeps } from "./dispatch.js";
import { ControlPlaneState, type PackageInfo } from "./state.js";
import { MockRenderBridge } from "./render-bridge.js";
import { indexPackage } from "./package.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };

function makeDeps(): { deps: DispatchDeps; bridge: MockRenderBridge } {
  const state = new ControlPlaneState();
  const pkg: PackageInfo = {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: undefined,
    items: new Map([["A", { id: "A", kind: "sceneRef", sceneRef: "S" }]]),
    sequences: new Set(["R"]),
    scenes: new Map(),
    elements: new Map(),
    overlays: new Set(),
    templates: new Set(),
    breakingTemplates: new Set(),
    tickerExists: true,
    clockElements: new Set(),
    plugins: new Set(["fx"]),
    automationRules: new Set(),
    automation: [],
    bindings: new Map(),
    assets: new Map([
      ["STING", "media/sting.mov"],
      ["STING2", "media/sting2.mov"],
      ["LOOP", "media/loop.mp4"],
    ]),
    videoClips: new Set(["STING", "STING2"]),
    transitionPresets: new Map<string, Record<string, unknown>>([
      ["P_MIX", { kind: "mix", durationFrames: 12 }],
      ["P_WIPE", { kind: "wipe", durationFrames: 20 }],
      ["P_WIPE_UP", { kind: "wipe", durationFrames: 10, direction: "up" }],
      ["P_STING", { kind: "sting", durationFrames: 20, stingAssetId: "STING", cutPointFrame: 12 }],
      ["P_STING_BARE", { kind: "sting" }],
      ["P_MOVE", { kind: "move", durationFrames: 20 }],
      ["P_DVE", { kind: "dve", durationFrames: 20 }],
      ["P_MOVE_OUT", { kind: "move", durationFrames: 30, easing: "easeOut" }],
      ["P_MOVE_SPRING", { kind: "move", durationFrames: 30, easing: "spring" }],
      ["P_SLIDE_UP", { kind: "slide", durationFrames: 24, direction: "up", easing: "linear" }],
      ["P_SWIPE", { kind: "swipe", durationFrames: 18 }],
      ["P_DIP_WHITE", { kind: "dip", durationFrames: 30, color: "#ffffff" }],
      ["P_PLAIN", { durationFrames: 9 }],
    ]),
    fallbackAssetId: undefined,
  };
  state.loadPackage(pkg);
  const bridge = new MockRenderBridge();
  return { deps: { state, bridge, persistence: noPersist }, bridge };
}

async function run(d: DispatchDeps, command: string, payload: Record<string, unknown>, role = "operator") {
  return dispatch(d, buildRegistry(d), {
    connectionId: "c1",
    role: role as never,
    envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
  });
}

/** Take item A with `payload`; the take's result data and the directive payload the engine got. */
async function take(payload: Record<string, unknown>) {
  const { deps, bridge } = makeDeps();
  await run(deps, "preview.set", { itemRef: "A" });
  bridge.drain();
  const res = await run(deps, "view.take", payload);
  const sent = bridge.drain().filter((d) => d.command === "view.take");
  assert.equal(sent.length, 1, "one take directive");
  return { data: res.data as Record<string, unknown>, directive: sent[0]!.payload as Record<string, unknown> };
}

test("a preset-only take airs the preset's kind and length, not a cut", async () => {
  const { data, directive } = await take({ preset: "P_MIX" });
  assert.equal(directive.transition, "mix");
  assert.equal(directive.durationFrames, 12);
  assert.equal(data.transition, undefined, "a built kind carries no note");
});

test("the payload's transition still wins over the preset's kind", async () => {
  const { directive } = await take({ preset: "P_MIX", transition: "cut" });
  assert.equal(directive.transition, "cut");
});

test("a take naming neither a transition nor a preset kind is a cut", async () => {
  for (const payload of [{}, { preset: "P_PLAIN" }]) {
    const { data, directive } = await take(payload);
    assert.equal(directive.transition, "cut", JSON.stringify(payload));
    assert.equal(data.transition, undefined, JSON.stringify(payload));
  }
});

test("an unbuilt transition resolves as the cut it airs as, and the result says so", async () => {
  for (const kind of ["dve"]) {
    const { data, directive } = await take({ transition: kind, durationFrames: 30 });
    assert.equal(directive.transition, "cut", kind);
    assert.equal(directive.durationFrames, undefined, `${kind}: a cut carries no transition length`);
    const note = data.transition as Record<string, unknown> | undefined;
    assert.equal(note?.requested, kind);
    assert.equal(note?.aired, "cut");
    assert.match(String(note?.reason), /not built yet \(SPEC §7\.9\)/);
  }
});

test("an unbuilt preset kind resolves the same way", async () => {
  const { data, directive } = await take({ preset: "P_DVE" });
  assert.equal(directive.transition, "cut");
  assert.equal((data.transition as Record<string, unknown>).requested, "dve");
});

// v0.4.46 row 18: the move is drawn. It resolves as itself, with its length,
// and its audio follows over that length; a 0-frame move is a cut.
test("a move is drawn: it resolves as itself with its length, its audio follows, and a 0-frame move is a cut", async () => {
  {
    const { data, directive } = await take({ preset: "P_MOVE" });
    assert.deepEqual([directive.transition, directive.durationFrames], ["move", 20], "the preset's kind and length");
    assert.equal((directive.audio as Record<string, unknown>).durationFrames, 20, "the audio follows over the move");
    assert.equal(data.transition, undefined, "nothing to say: it airs as asked");
    assert.equal(directive.easing, undefined, "no easing named: the engine's easeInOut");
  }
  {
    const { directive } = await take({ preset: "P_MOVE_OUT" });
    assert.equal(directive.easing, "easeOut", "the preset's easing");
  }
  {
    const { directive } = await take({ preset: "P_MOVE_SPRING" });
    assert.equal(directive.easing, undefined, "a spring names nothing to draw it by: unsent, drawn easeInOut");
  }
  {
    const { directive } = await take({ preset: "P_MIX", transition: "mix" });
    assert.equal(directive.easing, undefined, "only a move carries one");
  }
  {
    const { directive } = await take({ transition: "move", durationFrames: 0 });
    assert.equal(directive.transition, "cut");
    assert.equal(directive.durationFrames, undefined);
  }
});

// v0.4.46 row 20 (sheet 1 C3): the slide, the swipe and the dip are drawn.
test("a slide, a swipe and a dip are drawn: each resolves as itself with its length, its audio follows, and a 0-frame one is a cut", async () => {
  {
    const { data, directive } = await take({ preset: "P_SLIDE_UP" });
    assert.deepEqual(
      [directive.transition, directive.durationFrames, directive.direction, directive.easing],
      ["slide", 24, "up", "linear"],
      "the preset's kind, length, direction and easing",
    );
    assert.equal((directive.audio as Record<string, unknown>).durationFrames, 24, "the audio follows over the slide");
    assert.equal(data.transition, undefined, "nothing to say: it airs as asked");
    assert.equal(directive.color, undefined, "only a dip carries a colour");
  }
  {
    const { directive } = await take({ preset: "P_SLIDE_UP", direction: "left" });
    assert.equal(directive.direction, "left", "the payload's direction wins");
  }
  {
    const { directive } = await take({ preset: "P_SWIPE" });
    assert.deepEqual(
      [directive.transition, directive.durationFrames, directive.direction, directive.easing],
      ["swipe", 18, "right", undefined],
      "no direction named: rightward; no easing named: the engine's easeInOut",
    );
  }
  {
    const { directive } = await take({ preset: "P_DIP_WHITE" });
    assert.deepEqual([directive.transition, directive.durationFrames, directive.color], ["dip", 30, "#ffffff"], "the preset's colour");
    assert.equal(directive.direction, undefined, "a dip travels nowhere");
    assert.equal(directive.easing, undefined, "nor eases");
  }
  {
    const { directive } = await take({ transition: "dip", durationFrames: 12 });
    assert.deepEqual([directive.durationFrames, directive.color], [12, "#ffffff"], "no colour named: the show's own dip's (v0.4.46 row 61)");
  }
  {
    const { deps, bridge } = makeDeps();
    deps.state.pkg!.transitionPresets.delete("P_DIP_WHITE");
    await run(deps, "preview.set", { itemRef: "A" });
    bridge.drain();
    await run(deps, "view.take", { transition: "dip", durationFrames: 12 });
    assert.equal((bridge.drain()[0]!.payload as Record<string, unknown>).color, "#000000", "and the show has none: black");
  }
  {
    const { directive } = await take({ preset: "P_DIP_WHITE", color: "#102030" });
    assert.equal(directive.color, "#102030", "the payload's colour wins");
  }
  for (const kind of ["slide", "swipe", "dip"]) {
    const { directive } = await take({ transition: kind, durationFrames: 0 });
    assert.equal(directive.transition, "cut", `a 0-frame ${kind} is a cut`);
  }
  await assert.rejects(() => take({ transition: "dip", color: "white" }), "a colour that is not #rrggbb is refused");
});

// v0.4.43 row 2 (build order C2): the sting is drawn.
test("a sting is drawn: it carries its clip and cut point, the payload's over the preset's, and no length", async () => {
  {
    const { data, directive } = await take({ preset: "P_STING" });
    assert.deepEqual(
      [directive.transition, directive.stingAssetId, directive.cutPointFrame, directive.durationFrames],
      ["sting", "STING", 12, undefined],
      "the preset's clip and cut point; a sting's length is its clip's",
    );
    assert.equal(data.transition, undefined, "a built kind carries no note");
  }
  {
    const { directive } = await take({ preset: "P_STING", cutPointFrame: 3 });
    assert.equal(directive.cutPointFrame, 3, "the payload's cut point wins");
  }
  {
    const { directive } = await take({ preset: "P_STING", stingAssetId: "STING2" });
    assert.equal(directive.stingAssetId, "STING2", "the payload's clip wins");
  }
  {
    const { directive } = await take({ transition: "mix", durationFrames: 10, stingAssetId: "STING", cutPointFrame: 3 });
    assert.deepEqual([directive.stingAssetId, directive.cutPointFrame], [undefined, undefined], "only a sting carries them");
  }
});

test("behind a sting the item goes on air at the cut point: its start and its airing are stamped there", async () => {
  const starts: Record<string, number | null> = {};
  for (const payload of [{ transition: "cut" }, { preset: "P_STING" }]) {
    const { deps } = makeDeps();
    await run(deps, "preview.set", { itemRef: "A" });
    await run(deps, "view.take", payload);
    starts[JSON.stringify(payload)] = deps.state.viewItemStartFrame;
  }
  const cut = starts[JSON.stringify({ transition: "cut" })]!;
  assert.equal(starts[JSON.stringify({ preset: "P_STING" })], cut + 12, "the preset's cut point, 12 frames on");
});

test("a sting with no clip, no cut point, an unknown clip, or one that is not a plain clip is refused, and nothing is sent", async () => {
  for (const [payload, code] of [
    [{ transition: "sting", cutPointFrame: 10 }, "E_BAD_PAYLOAD"],
    [{ preset: "P_STING_BARE" }, "E_BAD_PAYLOAD"],
    [{ transition: "sting", stingAssetId: "STING" }, "E_BAD_PAYLOAD"],
    [{ transition: "sting", stingAssetId: "NOPE", cutPointFrame: 10 }, "E_NOT_FOUND"],
    [{ transition: "sting", stingAssetId: "LOOP", cutPointFrame: 10 }, "E_BAD_PAYLOAD"],
  ] as const) {
    const { deps, bridge } = makeDeps();
    // A show with a sting of its own lends a bare one its clip (v0.4.46 row 61).
    deps.state.pkg!.transitionPresets.delete("P_STING");
    await run(deps, "preview.set", { itemRef: "A" });
    bridge.drain();
    await assert.rejects(run(deps, "view.take", payload), (e: unknown) => (e as { code?: string }).code === code, JSON.stringify(payload));
    assert.deepEqual(bridge.drain(), [], JSON.stringify(payload));
  }
});

// v0.4.43 row 1 (build order C1): the wipe is drawn.
test("a wipe is drawn: it resolves as itself with its direction, the payload's over the preset's, right by default", async () => {
  {
    const { data, directive } = await take({ transition: "wipe", durationFrames: 20 });
    assert.equal(directive.transition, "wipe");
    assert.equal(directive.durationFrames, 20);
    assert.equal(directive.direction, "right", "neither names one: right");
    assert.equal((directive.audio as Record<string, unknown>).durationFrames, 20, "its audio follows over its length, as a mix's does");
    assert.equal(data.transition, undefined, "a built kind carries no note");
  }
  {
    const { directive } = await take({ preset: "P_WIPE_UP" });
    assert.deepEqual([directive.transition, directive.durationFrames, directive.direction], ["wipe", 10, "up"], "the preset's");
  }
  {
    const { directive } = await take({ preset: "P_WIPE_UP", direction: "left" });
    assert.equal(directive.direction, "left", "the payload's wins");
  }
  {
    const { directive } = await take({ transition: "wipe", durationFrames: 0 });
    assert.equal(directive.transition, "cut", "a 0-frame wipe is a cut");
    assert.equal(directive.direction, undefined);
  }
  {
    const { directive } = await take({ transition: "mix", durationFrames: 15, direction: "up" });
    assert.equal(directive.direction, undefined, "only a wipe carries a direction");
  }
  const { deps } = makeDeps();
  await run(deps, "preview.set", { itemRef: "A" });
  await assert.rejects(run(deps, "view.take", { transition: "wipe", direction: "sideways" }), (e: unknown) => (e as { code?: string }).code === "E_BAD_PAYLOAD");
});

test("a mix is drawn, so it is neither downgraded nor noted", async () => {
  const { data, directive } = await take({ transition: "mix", durationFrames: 15 });
  assert.equal(directive.transition, "mix");
  assert.equal(directive.durationFrames, 15);
  assert.equal(data.transition, undefined);
});

test("plugin.reload is refused as unbuilt for a declared plugin, and sends nothing", async () => {
  const { deps, bridge } = makeDeps();
  bridge.drain();
  await assert.rejects(run(deps, "plugin.reload", { pluginId: "fx" }, "admin"), (e: unknown) => {
    const err = e as { code?: string; message?: string };
    return err.code === "E_UNSUPPORTED_FEATURE" && /SPEC §14/.test(String(err.message));
  });
  await assert.rejects(run(deps, "plugin.reload", { pluginId: "nope" }, "admin"), (e: unknown) => {
    return (e as { code?: string }).code === "E_NOT_FOUND";
  });
  assert.deepEqual(bridge.drain(), []);
});

test("ticker.refreshRss answers that no feed was asked", async () => {
  const { deps } = makeDeps();
  const res = await run(deps, "ticker.refreshRss", {});
  const data = res.data as Record<string, unknown>;
  assert.equal(data.refreshed, false);
  assert.match(String(data.reason), /follows no feed/);
});

// ---------------------------------------------------------------------------
// SPEC v0.4.44 row 1: a command the engine has no route for is refused, or,
// when it changes only what the control plane keeps, forwards nothing. Each
// was answered ok and forwarded a directive the engine acknowledged and
// ignored.
// ---------------------------------------------------------------------------

function makeShowDeps(): { deps: DispatchDeps; bridge: MockRenderBridge; state: ControlPlaneState } {
  const { deps, bridge } = makeDeps();
  const state = deps.state;
  const pkg = state.requirePackage();
  pkg.elements.set("E1", { id: "E1", kind: "graphic" });
  pkg.scenes.set("S", { elements: [{ id: "E1", kind: "graphic" }] });
  pkg.assets.set("IMG", "image");
  pkg.automationRules.add("R1");
  state.guests.set("G1", {
    guestId: "G1",
    layout: "full",
    letIn: false,
    muted: false,
    returnConfig: { mode: "programMinusSelf", includeOtherGuests: true },
  });
  bridge.drain();
  return { deps, bridge, state };
}

const UNBUILT: Array<[string, Record<string, unknown>, Record<string, unknown>]> = [
  ["scene.arm", { sceneId: "S" }, { sceneId: "NOPE" }],
  ["scene.apply", { sceneId: "S", target: "view" }, { sceneId: "NOPE", target: "view" }],
  ["scene.apply", { sceneId: "S", target: "preview" }, { sceneId: "NOPE", target: "preview" }],
  ["guest.setLayout", { guestId: "G1", layout: "pip" }, { guestId: "NOPE", layout: "pip" }],
  ["guest.placeholder", { guestId: "G1", assetId: "IMG" }, { guestId: "NOPE", assetId: "IMG" }],
];

for (const [command, payload, unknown] of UNBUILT) {
  test(`${command} ${JSON.stringify(payload)} is refused as unbuilt, changes nothing and sends nothing; an unknown id is E_NOT_FOUND first`, async () => {
    const { deps, bridge, state } = makeShowDeps();
    const before = state.stateVersion;
    const previewBefore = state.previewItem;
    await assert.rejects(run(deps, command, payload), (e: unknown) => {
      const err = e as { code?: string; message?: string };
      return err.code === "E_UNSUPPORTED_FEATURE" && /no render route in this build, so nothing would air/.test(String(err.message));
    });
    await assert.rejects(run(deps, command, unknown), (e: unknown) => (e as { code?: string }).code === "E_NOT_FOUND");
    assert.equal(state.stateVersion, before, "no bump");
    assert.deepEqual(bridge.drain(), [], "no directive");
    assert.equal(state.elementOverrides.size, 0, "no override recorded");
    assert.equal(state.previewItem, previewBefore, "the preview is not a scene");
    assert.deepEqual([...state.sceneStates.values()].filter((s) => s !== "IDLE"), [], "no scene state moved");
    const g = state.guests.get("G1")!;
    assert.equal(g.layout, "full");
    assert.equal(g.placeholderAssetId, undefined);
  });
}

test("guest.placeholder naming an undeclared asset is E_NOT_FOUND before the refusal", async () => {
  const { deps } = makeShowDeps();
  await assert.rejects(run(deps, "guest.placeholder", { guestId: "G1", assetId: "NOPE" }), (e: unknown) => {
    const err = e as { code?: string; message?: string };
    return err.code === "E_NOT_FOUND" && /no such asset/.test(String(err.message));
  });
});

test("v0.4.46 row 90: a guest's name goes to the viewers at once, and an empty one is none", async () => {
  const { deps, bridge, state } = makeShowDeps();
  await run(deps, "guest.placeholder", { guestId: "G1", name: " Ana Ruiz " });
  assert.equal(state.guests.get("G1")!.displayName, "Ana Ruiz");
  assert.deepEqual(bridge.drain().map((d) => [d.command, d.payload]), [["guest.placeholder", { guestId: "G1", name: " Ana Ruiz " }]]);
  await run(deps, "guest.placeholder", { guestId: "G1", name: "" });
  assert.equal(state.guests.get("G1")!.displayName, undefined);
  bridge.drain();
  for (const [payload, code] of [
    [{ guestId: "NOPE", name: "Ana" }, "E_NOT_FOUND"],
    [{ guestId: "G1", name: "Ana", assetId: "IMG" }, "E_UNSUPPORTED_FEATURE"],
    [{ guestId: "G1" }, "E_UNSUPPORTED_FEATURE"],
  ] as const) {
    await assert.rejects(run(deps, "guest.placeholder", payload), (e: unknown) => (e as { code?: string }).code === code);
  }
  assert.deepEqual([state.guests.get("G1")!.displayName, bridge.drain()], [undefined, []], "nothing of a refused one");
});

test("the item and automation commands change the control plane's state and forward nothing", async () => {
  const { deps, bridge, state } = makeShowDeps();
  const steps: Array<[string, Record<string, unknown>, () => void]> = [
    ["item.arm", { itemId: "A" }, () => assert.equal(state.itemStateOf("A"), "ARMED")],
    ["item.unarm", { itemId: "A" }, () => assert.equal(state.itemStateOf("A"), "READY")],
    ["item.reset", { itemId: "A" }, () => assert.equal(state.itemStateOf("A"), "READY")],
    ["automation.disable", { ruleId: "R1" }, () => assert.equal(state.automationRules.get("R1"), false)],
    ["automation.enable", { ruleId: "R1" }, () => assert.equal(state.automationRules.get("R1"), true)],
    ["automation.hold", { hold: true }, () => assert.equal(state.automationHold, true)],
  ];
  for (const [command, payload, check] of steps) {
    if (command === "item.reset") state.itemStates.set("A", "DONE");
    const before = state.stateVersion;
    const res = await run(deps, command, payload);
    assert.equal(res.stateVersion, before + 1, `${command}: one bump`);
    check();
    assert.deepEqual(bridge.drain(), [], `${command}: no directive`);
  }
});

test("guest.configureReturn keeps the one return the engine renders and refuses any other, naming it", async () => {
  const { deps, bridge, state } = makeShowDeps();
  for (const payload of [
    { guestId: "G1" },
    { guestId: "G1", mode: "programMinusSelf", includeOtherGuests: true, gainDb: 0, muted: false },
  ]) {
    const before = state.stateVersion;
    await run(deps, "guest.configureReturn", payload);
    assert.equal(state.stateVersion, before + 1);
    assert.deepEqual(state.guests.get("G1")!.returnConfig, { mode: "programMinusSelf", includeOtherGuests: true });
  }
  assert.deepEqual(bridge.drain(), [], "the engine has no route: nothing is forwarded");
  const refused: Array<[Record<string, unknown>, RegExp]> = [
    [{ mode: "producerMix" }, /mode producerMix cannot be set/],
    [{ mode: "mute" }, /mode mute cannot be set/],
    [{ includeOtherGuests: false }, /includeOtherGuests false cannot be set/],
    [{ gainDb: -6 }, /gainDb -6 cannot be set/],
    [{ muted: true }, /muted true cannot be set/],
    [{ mode: "producerMix", gainDb: 3 }, /mode producerMix, gainDb 3 cannot be set/],
  ];
  for (const [extra, words] of refused) {
    const before = state.stateVersion;
    await assert.rejects(run(deps, "guest.configureReturn", { guestId: "G1", ...extra }), (e: unknown) => {
      const err = e as { code?: string; message?: string };
      return err.code === "E_UNSUPPORTED_FEATURE" && words.test(String(err.message));
    });
    assert.equal(state.stateVersion, before, `${JSON.stringify(extra)}: no bump`);
    assert.deepEqual(state.guests.get("G1")!.returnConfig, { mode: "programMinusSelf", includeOtherGuests: true });
  }
  await assert.rejects(run(deps, "guest.configureReturn", { guestId: "NOPE", mode: "mute" }), (e: unknown) => {
    return (e as { code?: string }).code === "E_NOT_FOUND";
  });
  assert.deepEqual(bridge.drain(), []);
});

/** The engine's router (`directive.rs` `apply`): every command it routes. */
function engineRoutes(): Set<string> {
  const src = readFileSync(join(import.meta.dirname, "../../../crates/nbe-engine/src/directive.rs"), "utf8");
  const start = src.indexOf("pub async fn apply(&self, d: &DirectiveFrame)");
  const end = src.indexOf("other => {", start);
  assert.ok(start > 0 && end > start, "the router is where this test reads it");
  const body = src
    .slice(start, end)
    .split("\n")
    .map((l) => l.replace(/\/\/.*$/, ""))
    .join("\n");
  const routes = new Set<string>([...body.matchAll(/"([a-z][A-Za-z]*\.[A-Za-z.]+)"\s*(?==>|\|)/g)].map((m) => m[1]!));
  if (body.includes("nbe_protocol::command::RESYNC =>")) routes.add("show.resync");
  return routes;
}

/**
 * Commands the control plane still forwards with no engine route, each a
 * recorded gap: the engine refuses it (`directiveRefused`, v0.4.44 row 1).
 * None today: `show.unload`, §10.3's stated gap, has its route (v0.4.44 row
 * 3). A new entry needs a spec line that states the gap.
 */
const KNOWN_UNROUTED = new Set<string>([]);

test("every directive the control plane sends has an engine route (or is a recorded gap)", () => {
  const routes = engineRoutes();
  assert.ok(routes.has("view.take") && routes.has("soundboard.stopAll") && routes.has("show.resync"), [...routes].join(" "));
  const { deps } = makeDeps();
  const forwarded = [...buildRegistry(deps)].filter(([, def]) => def.forward).map(([c]) => c);
  const extras = readdirSync(join(import.meta.dirname, "commands"))
    .filter((f) => f.endsWith(".ts"))
    .flatMap((f) => [...readFileSync(join(import.meta.dirname, "commands", f), "utf8").matchAll(/command:\s*"([a-z][A-Za-z]*\.[A-Za-z.]+)"/g)].map((m) => m[1]!));
  const sent = new Set([...forwarded, ...extras]);
  assert.ok(sent.has("overlay.show") && sent.has("view.take") && sent.has("ticker.override"), [...sent].join(" "));
  const unrouted = [...sent].filter((c) => !routes.has(c) && !KNOWN_UNROUTED.has(c));
  assert.deepEqual(unrouted, [], "forwarded with no engine route: route it, refuse it, or stop forwarding it");
  for (const c of KNOWN_UNROUTED) {
    assert.ok(!routes.has(c), `${c} is routed now: take it off the known gaps`);
    assert.ok(sent.has(c), `${c} is no longer sent: take it off the known gaps`);
  }
});

/**
 * A harness that waits for the engine's acknowledgement (`server.awaitApplied`)
 * sends through its `applied` helper only commands that reach the engine, and
 * through `accepted` (answered ok, done when answered) only commands the control
 * plane keeps. #339 stopped forwarding `item.reset` (v0.4.44 row 1) while the R42
 * soak still waited on its acknowledgement through `applied`: every show of the
 * 2026-12-16 soak timed out at 120 s and kept no show-minutes
 * (docs/soak-protocol.md section 8).
 */
test("a harness waits for the engine's acknowledgement only of commands that reach the engine", () => {
  const { deps } = makeDeps();
  const reg = [...buildRegistry(deps)];
  const known = new Set<string>(reg.map(([c]) => c));
  const reaches = new Set<string>(reg.filter(([, def]) => def.forward || def.sends === true).map(([c]) => c));
  const calls = (src: string, helper: string): string[] =>
    [...src.matchAll(new RegExp(`\\b${helper}\\(\\s*"([a-z][A-Za-z]*\\.[A-Za-z.]+)"`, "g"))].map((m) => m[1]!);
  const dir = import.meta.dirname;
  const seen = new Set<string>();
  const wrong: string[] = [];
  for (const f of readdirSync(dir).filter((n) => n.endsWith(".ts") && !n.endsWith(".test.ts"))) {
    const src = readFileSync(join(dir, f), "utf8");
    // The helper `applied` that waits: an async one whose body calls awaitApplied.
    const def = src.search(/const applied = async \(/);
    if (def < 0 || !src.slice(def, def + 400).includes("awaitApplied(")) continue;
    for (const c of calls(src, "applied")) {
      seen.add(`${f} applied ${c}`);
      if (!reaches.has(c)) wrong.push(`${f}: applied("${c}") waits for an acknowledgement of a directive the engine is never sent`);
    }
    for (const c of calls(src, "accepted")) {
      seen.add(`${f} accepted ${c}`);
      if (!known.has(c) || reaches.has(c)) wrong.push(`${f}: accepted("${c}") is not a command the control plane keeps to itself`);
    }
  }
  assert.deepEqual(wrong, []);
  assert.ok(
    seen.has("r42-soak.measure.ts accepted item.reset") && seen.has("r42-soak.measure.ts applied view.take") && seen.has("first-show.check.ts applied show.load"),
    `the harnesses are where this test reads them: ${[...seen].join(", ")}`,
  );
});

// v0.4.43 row 2: what a sting may play, read from a real package.
test("a package's plain clips are what a sting may play: video and alphaVideo, no loop", () => {
  const dir = mkdtempSync(join(tmpdir(), "nbe-sting-pkg-"));
  writeFileSync(
    join(dir, "manifest.json"),
    JSON.stringify({
      manifestVersion: "0.4",
      network: { id: "n", name: "T" },
      show: {
        id: "s",
        title: "T",
        video: { width: 640, height: 360, frameRate: 30, colorSpace: "rec709" },
        audio: { sampleRate: 48000, loudnessTargetLufs: -16, truePeakDbtp: -1.5 },
        fallbackAssetId: "slate",
      },
      assets: [
        { id: "slate", kind: "image", source: "media/slate.png", format: "png" },
        { id: "CLIP", kind: "video", source: "media/clip.mp4" },
        { id: "ALPHA", kind: "alphaVideo", source: "media/alpha.mov" },
        { id: "LOOP", kind: "video", source: "media/loop.mp4", loop: { periodFrames: 10, seamless: true } },
      ],
      scenes: [{ id: "SCN", elements: [] }],
      rundown: { id: "R", items: [{ id: "A1", kind: "sceneRef", sceneRef: "SCN" }] },
      control: { bindings: [] },
    }),
  );
  const pkg = indexPackage(dir);
  assert.deepEqual([...(pkg.videoClips ?? [])].sort(), ["ALPHA", "CLIP"]);
});

// ---------------------------------------------------------------------------
// SPEC v0.4.46 row 8: a guest's own level (`guest` + guestId) and their
// return's (`guestReturn` + guestId) are a connected guest's, kept under
// their own keys and forgotten when the engine forgets them (connect, drop).
// ---------------------------------------------------------------------------

test("audio.bus.set keeps a connected guest's own level and return level apart, and forwards the guestId", async () => {
  const { deps, bridge, state } = makeShowDeps();
  await run(deps, "audio.bus.set", { bus: "guest", guestId: "G1", gainDb: -6 });
  await run(deps, "audio.bus.set", { bus: "guestReturn", guestId: "G1", gainDb: -12, muted: true });
  await run(deps, "audio.bus.set", { bus: "guest", gainDb: -3 });
  assert.deepEqual(state.audioBuses.get("guest:G1"), { muted: false, gainDb: -6 });
  assert.deepEqual(state.audioBuses.get("guestReturn:G1"), { muted: true, gainDb: -12 });
  assert.deepEqual(state.audioBuses.get("guest"), { muted: false, gainDb: -3 }, "the guest bus without a guestId is the bus");
  const sent = bridge.drain().filter((d) => d.command === "audio.bus.set").map((d) => d.payload);
  assert.deepEqual(sent, [
    { bus: "guest", guestId: "G1", gainDb: -6 },
    { bus: "guestReturn", guestId: "G1", gainDb: -12, muted: true },
    { bus: "guest", gainDb: -3 },
  ]);
});

test("audio.bus.set refuses a level for a guest who is not connected, and a guest's own mute (that is guest.mute)", async () => {
  const { deps, bridge, state } = makeShowDeps();
  for (const bus of ["guest", "guestReturn"]) {
    const before = state.stateVersion;
    await assert.rejects(run(deps, "audio.bus.set", { bus, guestId: "NOPE", gainDb: -6 }), (e: unknown) => {
      const err = e as { code?: string; message?: string };
      return err.code === "E_NOT_FOUND" && /guest NOPE is not connected/.test(String(err.message));
    });
    assert.equal(state.stateVersion, before, `${bus}: no bump`);
    assert.equal(state.audioBuses.has(`${bus}:NOPE`), false);
  }
  await assert.rejects(run(deps, "audio.bus.set", { bus: "guest", guestId: "G1", muted: true }), (e: unknown) => {
    const err = e as { code?: string; message?: string };
    return err.code === "E_BAD_PAYLOAD" && /guest\.mute/.test(String(err.message));
  });
  assert.equal(state.audioBuses.has("guest:G1"), false);
  assert.equal(state.guests.get("G1")!.muted, false);
  await run(deps, "audio.bus.set", { bus: "guestReturn", guestId: "G1", muted: true });
  assert.equal(state.audioBuses.get("guestReturn:G1")!.muted, true, "the return's own mute is allowed");
  await run(deps, "audio.bus.set", { bus: "music", guestId: "NOPE", gainDb: -6 });
  assert.equal(state.audioBuses.get("music")!.gainDb, -6, "other buses ignore a guestId (§16.8)");
  assert.equal(bridge.drain().filter((d) => d.command === "audio.bus.set").length, 2, "refusals send nothing");
});

test("a guest's levels are forgotten when they drop and start at 0 dB when they connect again, as the engine's do", async () => {
  const { deps, state } = makeShowDeps();
  await run(deps, "audio.bus.set", { bus: "guest", guestId: "G1", gainDb: -6 });
  await run(deps, "audio.bus.set", { bus: "guestReturn", guestId: "G1", gainDb: -12 });
  await run(deps, "audio.bus.set", { bus: "mic", gainDb: -4 });
  await run(deps, "guest.disconnect", { guestId: "G1" }, "producer");
  assert.equal(state.audioBuses.has("guest:G1"), false);
  assert.equal(state.audioBuses.has("guestReturn:G1"), false);
  assert.equal(state.audioBuses.get("mic")!.gainDb, -4, "a drop forgets only that guest's levels");
  // A stale belief left by an older control plane is cleared at connect too.
  state.audioBuses.set("guest:G1", { muted: false, gainDb: -20 });
  await run(deps, "guest.connect", { guestId: "G1", whipUrl: "http://127.0.0.1:8889/G1/whip" }, "producer");
  assert.equal(state.audioBuses.has("guest:G1"), false);
});
