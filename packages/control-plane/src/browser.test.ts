//! SPEC v0.4.46 row 28: a web page in the show.
//!
//! `browser.open` puts an address in a `browser` element's page, and the
//! render node keeps the page. The control plane keeps where it is, so a
//! render node that restarts opens it again (`show.resync`'s `browserPages`,
//! the whole set), a restarted control plane still knows it (the journal), and
//! a load keeps the pages the new show has. The engine's half is
//! `crates/nbe-engine/tests/web_page.rs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { buildRegistry, dispatch, roleAllowed, type DispatchDeps } from "./dispatch.js";
import { ControlPlaneState, type PackageInfo } from "./state.js";
import { MockRenderBridge } from "./render-bridge.js";
import { indexPackage } from "./package.js";
import { journalOf, StatePersistence } from "./persistence.js";
import { buildTick, ingestEngineFrame, newWorldTelemetry, ENGINE_TELEMETRY_TTL_MS } from "./telemetry.js";
import { EngineTelemetryFrameSchema, PROTOCOL_VERSION, SCREEN, isPageAddress, isWebAddress } from "./protocol.js";

const noPersist = { onDirty: () => {}, flushNow: () => {} };

/** A show whose scenes have the web pages `ids`; the first starts from an address. */
function showWith(...ids: string[]): PackageInfo {
  return {
    packagePath: "/tmp/none",
    showId: "show-1",
    houseRate: 30,
    manifestVersion: "0.4",
    qualityProfile: undefined,
    items: new Map([["W", { id: "W", kind: "sceneRef", sceneRef: "S0" }]]),
    sequences: new Set(["R"]),
    scenes: new Map(
      ids.map((browserId, i) => [
        `S${i}`,
        { elements: [{ id: `page${i}`, kind: "browser", browserId, ...(i === 0 ? { url: "https://start.example/" } : {}) }] },
      ]),
    ),
    elements: new Map(ids.map((_, i) => [`page${i}`, { id: `page${i}`, kind: "browser" }])),
    overlays: new Set(),
    browsers: new Map(ids.map((id, i) => [id, i === 0 ? "https://start.example/" : null])),
    templates: new Set(),
    breakingTemplates: new Set(),
    tickerExists: false,
    clockElements: new Set(),
    plugins: new Set(),
    automationRules: new Set(),
    automation: [],
    bindings: new Map(),
    assets: new Map(),
    videoClips: new Set(),
    transitionPresets: new Map(),
    fallbackAssetId: undefined,
  } as unknown as PackageInfo;
}

function makeDeps(...ids: string[]): { deps: DispatchDeps; bridge: MockRenderBridge; state: ControlPlaneState } {
  const state = new ControlPlaneState();
  state.loadPackage(showWith(...ids));
  const bridge = new MockRenderBridge();
  return { deps: { state, bridge, persistence: noPersist }, bridge, state };
}

async function run(d: DispatchDeps, command: string, payload: Record<string, unknown>, byRule = false) {
  return dispatch(d, buildRegistry(d), {
    connectionId: "c1",
    role: "operator" as never,
    byRule,
    envelope: { v: "0.3", id: "00000000-0000-0000-0000-000000000000", command, payload },
  });
}

const sent = (bridge: MockRenderBridge) => bridge.drain().map((d) => ({ command: d.command, payload: d.payload }));
const NEWS = "https://news.example/story?id=4";

test("open, steer and close a page: each reaches the engine as it was asked", async () => {
  const { deps, bridge, state } = makeDeps("WEB");
  await run(deps, "browser.open", { browserId: "WEB", url: NEWS });
  await run(deps, "browser.control", { browserId: "WEB", action: "fill" });
  assert.deepEqual(sent(bridge), [
    { command: "browser.open", payload: { browserId: "WEB", url: NEWS } },
    { command: "browser.control", payload: { browserId: "WEB", action: "fill" } },
  ]);
  assert.deepEqual([...state.pages], [["WEB", NEWS]]);
  await run(deps, "browser.close", { browserId: "WEB" });
  assert.deepEqual([...state.pages], []);
  // Closing it twice is no error, and the engine is told each time.
  await run(deps, "browser.close", { browserId: "WEB" });
  assert.equal(sent(bridge).length, 2);
});

test("what is not in the show, not open or not the web is refused, and changes nothing", async () => {
  const { deps, bridge, state } = makeDeps("WEB");
  const before = state.stateVersion;
  for (const [command, payload, code] of [
    ["browser.open", { browserId: "OTHER", url: NEWS }, "E_NOT_FOUND"],
    ["browser.control", { browserId: "OTHER", action: "back" }, "E_NOT_FOUND"],
    ["browser.close", { browserId: "OTHER" }, "E_NOT_FOUND"],
    ["browser.control", { browserId: "WEB", action: "back" }, "E_FORBIDDEN_STATE"],
    ["browser.open", { browserId: "WEB", url: "file:///etc/passwd" }, "E_BAD_PAYLOAD"],
  ] as const) {
    await assert.rejects(run(deps, command, payload), (e: { code?: string }) => e.code === code, `${command} ${JSON.stringify(payload)}`);
  }
  assert.deepEqual(sent(bridge), []);
  assert.deepEqual([...state.pages], []);
  assert.equal(state.stateVersion, before);
});

test("an address is http or https with a host, and nothing else", () => {
  for (const ok of [NEWS, "http://localhost:8080/", "HTTPS://Example.com", "https://example.com/a%20b#c"]) assert.ok(isWebAddress(ok), ok);
  for (const no of ["", "example.com", "https://", "https:///x", "javascript:alert(1)", "data:text/html,x", "https://e.com/a b", 'https://e.com/\n{"do":"open"}']) {
    assert.ok(!isWebAddress(no), JSON.stringify(no));
    assert.ok(!isPageAddress(no), JSON.stringify(no));
  }
});

test("a window or a screen of this Mac is one address, and names none of them (row 50)", async () => {
  assert.ok(isPageAddress(SCREEN) && !isWebAddress(SCREEN));
  for (const no of ["screen", "screen:1", "screen://main", "Screen:", " screen:"]) assert.ok(!isPageAddress(no), no);
  const { deps, state } = makeDeps("WEB");
  await run(deps, "browser.open", { browserId: "WEB", url: SCREEN });
  await run(deps, "browser.control", { browserId: "WEB", action: "choose" });
  // A render node that restarts has it open again, showing nothing until the operator chooses.
  assert.deepEqual(state.resyncSnapshot().browserPages, { WEB: SCREEN });
  assert.equal(state.notePages([{ browserId: "WEB", url: SCREEN }]), false);
});

test("a page is the operator's: a producer or a monitor cannot touch one that may be on air", () => {
  for (const command of ["browser.open", "browser.control", "browser.close"] as const) {
    assert.ok(roleAllowed("operator", command), command);
    assert.ok(!roleAllowed("producer", command), command);
    assert.ok(!roleAllowed("monitor", command), command);
  }
});

test("a resync carries every open page, where its links have led", async () => {
  const { deps, state } = makeDeps("WEB", "WEB2");
  assert.deepEqual(state.resyncSnapshot().browserPages, {}, "present and empty: the engine closes any it has");
  await run(deps, "browser.open", { browserId: "WEB", url: NEWS });
  assert.ok(state.notePages([{ browserId: "WEB", url: "https://news.example/next" }]), "it moved");
  assert.ok(!state.notePages([{ browserId: "WEB", url: "https://news.example/next" }]), "and stayed");
  // Not where a page is: none yet, not the web, or not one opened here.
  assert.ok(!state.notePages([{ browserId: "WEB", url: "" }, { browserId: "WEB", url: "about:blank" }, { browserId: "WEB2", url: NEWS }]));
  assert.deepEqual(state.resyncSnapshot().browserPages, { WEB: "https://news.example/next" });
});

/** SPEC v0.4.46 row 45: a page's own level, kept while it is open. */
const level = (browserId: string, what: Record<string, unknown>) => ({ bus: "clip", browserId, ...what });

test("a page has its own level and mute, for as long as it is open", async () => {
  const { deps, bridge, state } = makeDeps("WEB", "WEB2");
  await assert.rejects(run(deps, "audio.bus.set", level("WEB", { gainDb: -6 })), { code: "E_FORBIDDEN_STATE" });
  await assert.rejects(run(deps, "audio.bus.set", level("OTHER", { gainDb: -6 })), { code: "E_NOT_FOUND" });
  await run(deps, "browser.open", { browserId: "WEB", url: NEWS });
  for (const no of [{ bus: "mic", browserId: "WEB", gainDb: 0 }, level("WEB", { gainDb: 0, guestId: "g1" })]) {
    await assert.rejects(run(deps, "audio.bus.set", no), { code: "E_BAD_PAYLOAD" }, JSON.stringify(no));
  }
  assert.deepEqual([...state.audioBuses.keys()], [], "nothing is kept of what was refused");
  sent(bridge);

  await run(deps, "audio.bus.set", level("WEB", { gainDb: -6 }));
  await run(deps, "audio.bus.set", level("WEB", { muted: true }));
  assert.deepEqual(sent(bridge), [
    { command: "audio.bus.set", payload: level("WEB", { gainDb: -6 }) },
    { command: "audio.bus.set", payload: level("WEB", { muted: true }) },
  ]);
  assert.deepEqual([...state.audioBuses], [["browser:WEB", { gainDb: -6, muted: true }]], "and the clips' bus is as it was");
  const buses = (state.statusSnapshot() as { audioBuses: Record<string, unknown> }).audioBuses;
  assert.deepEqual(buses["browser:WEB"], { gainDb: -6, muted: true }, "the board has it");

  // Another address in the page that is open is the same page, as loud.
  await run(deps, "browser.open", { browserId: "WEB", url: "https://other.example/" });
  assert.ok(state.audioBuses.has("browser:WEB"));
  // Closed, the next one starts at 0 dB, as the engine's does.
  await run(deps, "browser.close", { browserId: "WEB" });
  assert.deepEqual([...state.audioBuses.keys()], []);
});

test("a resync carries the pages' levels with the pages, and not among the buses", async () => {
  const { deps, state } = makeDeps("WEB", "WEB2");
  assert.deepEqual(state.resyncSnapshot().browserLevels, {}, "present and empty: every page at 0 dB");
  await run(deps, "browser.open", { browserId: "WEB", url: NEWS });
  await run(deps, "browser.open", { browserId: "WEB2", url: NEWS });
  await run(deps, "audio.bus.set", level("WEB", { muted: true }));
  await run(deps, "audio.bus.set", { bus: "clip", gainDb: -3 });
  const r = state.resyncSnapshot();
  assert.deepEqual(r.browserLevels, { WEB: { muted: true } });
  assert.deepEqual(r.audioBuses, { clip: { gainDb: -3, muted: false } });
  // A load keeps the level of a page it keeps, and forgets the others'.
  state.loadPackage(showWith("WEB"));
  assert.deepEqual(state.resyncSnapshot().browserLevels, { WEB: { muted: true } });
  state.loadPackage(showWith("WEB2"));
  assert.deepEqual(state.resyncSnapshot().browserLevels, {});
  await run(deps, "browser.open", { browserId: "WEB2", url: NEWS });
  await run(deps, "audio.bus.set", level("WEB2", { gainDb: -9 }));
  state.unloadPackage();
  assert.deepEqual([...state.audioBuses.keys()], ["clip"]);
});

test("a rule may steer a page, but not ask for it to be heard or which window to show: macOS asks the operator", async () => {
  const { deps, bridge } = makeDeps("WEB");
  await run(deps, "browser.open", { browserId: "WEB", url: NEWS });
  const ask = { browserId: "WEB", action: "hear" };
  sent(bridge);
  await assert.rejects(run(deps, "browser.control", ask, true), { code: "E_AUTH" });
  await assert.rejects(run(deps, "browser.control", { browserId: "WEB", action: "choose" }, true), { code: "E_AUTH" });
  await run(deps, "browser.control", { browserId: "WEB", action: "reload" }, true);
  await run(deps, "browser.control", ask);
  assert.deepEqual(sent(bridge).map((d) => d.payload.action), ["reload", "hear"]);
});

/** SPEC v0.4.46 row 88: a page without its background, and an address that is so whenever it is opened. */
test("a page seen through is so again whenever its address is opened, in any show and after a restart", async () => {
  const ALERTS = "https://alerts.example/box?token=abc";
  const { deps, bridge, state } = makeDeps("WEB", "WEB2");
  const opened = async (browserId: string, url: string): Promise<unknown> => {
    bridge.drain();
    await run(deps, "browser.open", { browserId, url });
    return sent(bridge)[0]?.payload.seeThrough;
  };
  const turn = (action: string, byRule = false) => run(deps, "browser.control", { browserId: "WEB", action }, byRule);
  assert.equal(await opened("WEB", ALERTS), undefined, "an address nobody has said anything of has its background");
  // The site sends it on to another address, and the operator takes its background away there.
  state.notePages([{ browserId: "WEB", url: "https://alerts.example/v4/box" }]);
  bridge.drain();
  await turn("seeThrough");
  assert.deepEqual(sent(bridge), [{ command: "browser.control", payload: { browserId: "WEB", action: "seeThrough" } }]);
  assert.deepEqual(state.resyncSnapshot().browserSeeThrough, ["WEB"], "a render node that restarts has it so");

  // Another address in the same page has its own, and the first is as it was left: anywhere on it, in another page too.
  assert.equal(await opened("WEB", NEWS), undefined);
  assert.deepEqual(state.resyncSnapshot().browserSeeThrough, []);
  assert.equal(await opened("WEB2", `${ALERTS}#top`), true);
  assert.equal(await opened("WEB", "https://alerts.example/v4/box"), true);
  await run(deps, "browser.close", { browserId: "WEB" });
  assert.deepEqual(state.resyncSnapshot().browserSeeThrough, ["WEB2"], "one that is closed is not among them");

  // It is this Mac's: the journal has it, without the address, and the next control plane reads it there.
  const journal = JSON.parse(JSON.stringify(journalOf(state))) as Record<string, unknown>;
  assert.equal((journal.seeThroughAddresses as string[]).length, 2);
  assert.ok(!JSON.stringify(journal.seeThroughAddresses).includes("alerts"));
  const file = join(mkdtempSync(join(tmpdir(), "nbe-see-through-")), "state.json");
  const kept = new StatePersistence(state, file);
  await kept.onCommitted("browser.control");
  await kept.flush();
  const next = new ControlPlaneState();
  new StatePersistence(next, file).restore();
  next.loadPackage(showWith("WEB3"));
  assert.equal(next.openPage("WEB3", ALERTS), true);
  assert.equal(next.openPage("WEB3", NEWS), false);

  // Put back, it has its background the next time.
  assert.equal(await opened("WEB", ALERTS), true);
  await turn("solid");
  assert.deepEqual(state.resyncSnapshot().browserSeeThrough, ["WEB2"]);
  assert.equal(await opened("WEB", ALERTS), undefined);

  // A show's rule does it for now, and does not decide it for the next show.
  await turn("seeThrough", true);
  assert.deepEqual(state.resyncSnapshot().browserSeeThrough, ["WEB2", "WEB"]);
  assert.equal(await opened("WEB", ALERTS), undefined);

  // A window or a screen of this Mac has no background to take away.
  await run(deps, "browser.open", { browserId: "WEB", url: SCREEN });
  await assert.rejects(turn("seeThrough"), { code: "E_FORBIDDEN_STATE" });
});

test("the newest two hundred addresses are kept, and no more", () => {
  const { state } = makeDeps("WEB");
  for (let i = 0; i < 230; i++) {
    state.openPage("WEB", `https://site${i}.example/`);
    state.seePageThrough("WEB", true, true);
  }
  assert.equal(state.seeThroughAddresses.size, 200);
  assert.equal(state.openPage("WEB", "https://site229.example/"), true);
  assert.equal(state.openPage("WEB", "https://site0.example/"), false);
});

test("a load keeps the pages the new show has, as the engine does; an unload closes them all", async () => {
  const { deps, state } = makeDeps("WEB", "WEB2");
  await run(deps, "browser.open", { browserId: "WEB", url: NEWS });
  await run(deps, "browser.open", { browserId: "WEB2", url: NEWS });
  state.loadPackage(showWith("WEB2", "WEB3"));
  assert.deepEqual([...state.pages.keys()], ["WEB2"]);
  state.unloadPackage();
  assert.deepEqual([...state.pages.keys()], []);
});

test("a load ends what is shown of this Mac: it was chosen for the show there was, not for an element's name (row 50)", async () => {
  const { deps, state } = makeDeps("WEB", "WEB2");
  await run(deps, "browser.open", { browserId: "WEB", url: SCREEN });
  await run(deps, "browser.open", { browserId: "WEB2", url: NEWS });
  await run(deps, "audio.bus.set", level("WEB", { gainDb: 3 }));
  state.loadPackage(showWith("WEB", "WEB2"));
  assert.deepEqual(state.resyncSnapshot().browserPages, { WEB2: NEWS });
  assert.deepEqual(state.resyncSnapshot().browserLevels, {});
  // A tick from before the load does not bring it back.
  state.notePages([{ browserId: "WEB", url: SCREEN }]);
  assert.deepEqual(state.resyncSnapshot().browserPages, { WEB2: NEWS });
});

test("the journal keeps the open pages for a control plane that takes over", async () => {
  const { deps, state } = makeDeps("WEB", "WEB2");
  await run(deps, "browser.open", { browserId: "WEB", url: NEWS });
  await run(deps, "audio.bus.set", level("WEB", { muted: true }));
  const journal = JSON.parse(JSON.stringify(journalOf(state))) as Record<string, unknown>;
  assert.deepEqual(journal.pages, { WEB: NEWS });
  const adopted = new ControlPlaneState();
  const hello = {
    v: PROTOCOL_VERSION,
    kind: "engineHello",
    engineInstanceId: "engine-1",
    startedAtMs: Date.now() - 60_000,
    showRunning: true,
    masterFrame: 400,
    lastAppliedStateVersion: 44,
    package: { path: "/tmp/none", loadStateVersion: 5 },
    viewItem: null,
    viewItemStartFrame: null,
    previewItem: null,
    visibleOverlays: [],
    fallbackActive: false,
    recording: false,
    streamTransportState: "none",
  };
  adopted.adopt(
    showWith("WEB", "WEB2", "WEB3"),
    hello as never,
    {
      ...journal,
      pages: { WEB: NEWS, GONE: NEWS, WEB2: "file:///etc/passwd", WEB3: SCREEN },
      seeThroughPages: ["WEB", "GONE", 7],
      audioBuses: { ...(journal.audioBuses as Record<string, unknown>), "browser:GONE": { muted: true } },
    },
    Date.now(),
  );
  // The render node that is taken over goes on with its show, and with what is shown in it.
  assert.deepEqual(adopted.resyncSnapshot().browserPages, { WEB: NEWS, WEB3: SCREEN });
  assert.deepEqual(adopted.resyncSnapshot().browserLevels, { WEB: { muted: true } });
  assert.deepEqual(adopted.resyncSnapshot().browserSeeThrough, ["WEB"]);
});

test("the board is told the show's pages, what each starts from, and which are on a bus", () => {
  const { state } = makeDeps("WEB", "WEB2");
  assert.deepEqual((state.showStateView() as { browsers: unknown }).browsers, [
    { browserId: "WEB", url: "https://start.example/" },
    { browserId: "WEB2", url: null },
  ]);
  assert.deepEqual(state.sourcesOf("W"), ["browser:WEB"]);
  assert.deepEqual(state.sceneElementsView("S1")[0]?.source, { kind: "browser", id: "WEB2" });
});

test("the tick carries the engine's word on each page while it is fresh; a malformed line is refused", () => {
  const { state } = makeDeps("WEB");
  const line = {
    browserId: "WEB",
    state: "open",
    url: NEWS,
    title: "A story",
    loading: false,
    canGoBack: true,
    canGoForward: false,
    filled: false,
    controlsShown: false,
    restarts: 0,
  };
  const frame = (browsers: unknown) => ({
    v: PROTOCOL_VERSION,
    kind: "engineTelemetry",
    ts: 1,
    masterClockFrame: 54000,
    droppedFramesTotal: 0,
    renderGpuTimeMs: 4.7,
    decodeSessions: 4,
    vramUsedMib: 1830,
    textureCacheUsedMib: 512,
    streamBufferMs: -1,
    recordSpaceMib: 512000,
    masterClockDriftMs: 0.2,
    fallbackActive: false,
    degradationRung: 0,
    ...(browsers === undefined ? {} : { browsers }),
  });
  const parsed = EngineTelemetryFrameSchema.safeParse(frame([line, { ...line, browserId: "B", error: "No site has that address.", sound: "ask", playing: true }]));
  assert.ok(parsed.success, JSON.stringify(parsed.error?.issues));
  const world = newWorldTelemetry();
  const now = Date.now();
  ingestEngineFrame(world, parsed.data, now);
  assert.equal(buildTick(state, world, now).browsers.length, 2);
  assert.deepEqual(buildTick(state, world, now + ENGINE_TELEMETRY_TTL_MS + 1).browsers, [], "stale: not claimed");
  assert.ok(!EngineTelemetryFrameSchema.safeParse(frame([{ ...line, restarts: -1 }])).success);
  assert.ok(!EngineTelemetryFrameSchema.safeParse(frame([{ ...line, extra: 1 }])).success);
  assert.ok(!EngineTelemetryFrameSchema.safeParse(frame([{ ...line, sound: "loud" }])).success);
});

test("the index finds a page in a scene or an overlay once, with the first address the show gives it", () => {
  const dir = mkdtempSync(join(tmpdir(), "nbe-browser-pkg-"));
  const page = (id: string, browserId: string, url?: string) => ({ id, kind: "browser", z: 1, browserId, ...(url === undefined ? {} : { url }) });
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
      assets: [{ id: "slate", kind: "image", source: "media/slate.png", format: "png" }],
      scenes: [
        { id: "S1", elements: [page("p", "WEB")] },
        { id: "S2", elements: [page("p", "WEB", NEWS), page("q", "WEB", "https://later.example/")] },
      ],
      overlays: [{ id: "o", elements: [page("corner", "CHAT")] }],
      rundown: { id: "R", items: [{ id: "A", kind: "sceneRef", sceneRef: "S1" }] },
      control: { bindings: [] },
    }),
  );
  assert.deepEqual([...(indexPackage(dir).browsers ?? [])], [["WEB", NEWS], ["CHAT", null]]);
});
