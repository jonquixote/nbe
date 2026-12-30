//! PR #34's fix round — §13.4.1's same-dispatch `stateChange` cells, checked
//! STATICALLY against every command handler.
//!
//! The two-key pass of 2026-09-29 found two edges missing from
//! `crates/nbe-core/src/automation_effects.json`: `scene.arm` writes
//! `previewItem` (only when the preview is empty) and `show.stop` writes
//! `streamState` and `recordState`. WU5's runtime row check had passed them,
//! because a probe sees only the path it takes. "No missing edge" needs a
//! mechanism, not a probe. This file reads the source: every handler's writes
//! to the fields a `stateChange` rule can name — directly, through the
//! `ControlPlaneState` methods it calls, and through its file's local helpers,
//! each followed transitively — set-compared against the effects data, the
//! shape of `protocol.test.ts`'s §16 parse. A conditional write counts: cycle
//! detection asks what a command CAN cause.
//!
//! Over-approximating, deliberately: a name match is a call. A write the
//! scanner cannot see (a new indirection) is its blind spot; the vacuity test
//! pins that it still sees the writes it must.
//!
//! WHICH commands: the server's own dispatch table. The re-pass of 2026-09-29
//! (S-1) found the scan enumerating `commands/*.ts` instead, so a command
//! wired into `buildRegistry` from anywhere else — and missing from the
//! effects data — was invisible to both. The key set is now read from
//! `buildRegistry` (dispatch.ts, what `createControlPlaneServer` dispatches
//! through), handler bodies are found in every non-test source file under
//! `src/`, and the vacuity test holds scanned == registry == effects data,
//! three ways: a command registered anywhere fails the scan until its
//! effects row exists.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";

import { buildRegistry, type DispatchDeps } from "./dispatch.js";

const SRC = new URL("./", import.meta.url);
const read = (rel: string): string => readFileSync(new URL(rel, SRC), "utf8");

/** The fields a `stateChange` rule can name (§13.2's params table). */
const FIELDS = ["showState", "viewItem", "previewItem", "streamState", "recordState", "automationHold", "fallbackActive"];
const WRITE = new RegExp(`\\.(${FIELDS.join("|")})\\s*=(?!=)`, "g");
const ITEM_STATE_WRITE = /itemStates\s*=(?!=)|itemStates\.(?:set|clear|delete)\(/;

interface Unit {
  writes: Set<string>;
  calls: Set<string>;
}

function unitOf(body: string, callPattern: RegExp): Unit {
  const writes = new Set<string>([...body.matchAll(WRITE)].map((m) => m[1]!));
  if (ITEM_STATE_WRITE.test(body)) writes.add("itemState");
  const calls = new Set<string>([...body.matchAll(callPattern)].map((m) => m[1]!));
  return { writes, calls };
}

/** The body of the block whose `{` is at `open`, by brace matching. */
function block(src: string, open: number): string {
  let depth = 0;
  for (let i = open; i < src.length; i++) {
    if (src[i] === "{") depth++;
    else if (src[i] === "}" && --depth === 0) return src.slice(open, i + 1);
  }
  return src.slice(open);
}

/** Writes of every `ControlPlaneState` method, closed over the methods it calls. */
function stateMethods(): Map<string, Set<string>> {
  const src = read("state.ts");
  const units = new Map<string, Unit>();
  for (const m of src.matchAll(/\n {2}(?:async )?(\w+)\([^)]*\)[^{;=]*\{/g)) {
    const body = block(src, m.index! + m[0].length - 1);
    units.set(m[1]!, unitOf(body, /this\.(\w+)\(/g));
  }
  return close(units);
}

function close(units: Map<string, Unit>): Map<string, Set<string>> {
  const out = new Map<string, Set<string>>();
  const visit = (name: string, seen: Set<string>): Set<string> => {
    const u = units.get(name);
    if (!u || seen.has(name)) return new Set();
    seen.add(name);
    const w = new Set(u.writes);
    for (const c of u.calls) for (const f of visit(c, seen)) w.add(f);
    return w;
  };
  for (const name of units.keys()) out.set(name, visit(name, new Set()));
  return out;
}

/** Every registered command → the rule-nameable fields its handler can write. */
function handlerWrites(): Map<string, Set<string>> {
  const methods = stateMethods();
  const out = new Map<string, Set<string>>();
  // Every non-test source file under src/: a handler may be registered from
  // anywhere `buildRegistry` reaches, not only commands/.
  const files = (readdirSync(SRC, { recursive: true }) as string[]).filter(
    (f) => f.endsWith(".ts") && !/\.(test|e2e|measure|d)\.ts$/.test(f),
  );
  for (const file of files) {
    const src = read(file);
    if (!/reg\.set\("/.test(src)) continue;
    // The file's local helpers (top-level functions), followed transitively.
    const helpers = new Map<string, Unit>();
    for (const m of src.matchAll(/\n(?:export )?(?:async )?function (\w+)\([^)]*\)[^{]*\{/g)) {
      const body = block(src, m.index! + m[0].length - 1);
      if (/reg\.set\("/.test(body)) continue; // the registering function itself
      helpers.set(m[1]!, unitOf(body, /(?<![.\w])(\w+)\(/g));
    }
    const helperWrites = close(helpers);
    // Each handler: from its `reg.set("…"` to the next one, or to the close of
    // the registering function — never into the helpers after it.
    const starts = [...src.matchAll(/reg\.set\("([a-zA-Z.]+)"/g)];
    starts.forEach((m, i) => {
      const from = m.index!;
      const nextReg = starts[i + 1]?.index ?? src.length;
      const fnClose = src.indexOf("\n}\n", from);
      const body = src.slice(from, Math.min(nextReg, fnClose === -1 ? src.length : fnClose));
      const u = unitOf(body, /\.(\w+)\(/g);
      const w = new Set(u.writes);
      for (const c of u.calls) for (const f of methods.get(c) ?? []) w.add(f);
      for (const h of body.matchAll(/(?<![.\w])(\w+)\(/g)) for (const f of helperWrites.get(h[1]!) ?? []) w.add(f);
      out.set(m[1]!, w);
    });
  }
  return out;
}

const EFFECTS = JSON.parse(
  readFileSync(new URL("../../../crates/nbe-core/src/automation_effects.json", import.meta.url), "utf8"),
) as { commands: Record<string, { stateChange?: string[] }> };

/**
 * Commands whose handler writes a field no rule can hear, and why. Each is a
 * claim about the tree the test re-checks, so an exception cannot outlive its
 * reason.
 */
const EXCEPTIONS: Record<string, { why: string; premise: () => boolean }> = {
  "show.unload": {
    why: "its rules unload in the same turn, before the diff (server.ts afterAccepted), so nothing is left to hear the writes",
    premise: () => {
      const s = read("server.ts");
      const unload = s.indexOf('else if (command === "show.unload") automation.unload();');
      const diff = s.indexOf("for (const e of stateChanges(before, after)) automation.fire(e, cause, observedAt);");
      return unload !== -1 && diff !== -1 && unload < diff;
    },
  },
};

test("the scanner reads every registered handler and sees the writes it must (guards the test below)", () => {
  const writes = handlerWrites();
  // Three ways: what the scanner found in the source, what the server
  // actually dispatches, and what §13.4.1's data covers. Each difference is
  // named, with the side it is missing from.
  const scanned = new Set(writes.keys());
  const registry = new Set<string>(buildRegistry({} as DispatchDeps).keys());
  const data = new Set(Object.keys(EFFECTS.commands));
  const differences: string[] = [];
  for (const [name, set] of [["the scan", scanned], ["the registry", registry], ["the effects data", data]] as const) {
    for (const k of new Set([...scanned, ...registry, ...data])) if (!set.has(k)) differences.push(`${k}: missing from ${name}`);
  }
  assert.deepEqual(differences.sort(), [], "scanned handlers, the dispatch registry and the effects data disagree");
  assert.equal(registry.size, 100, "§16's 99 commands (guest.message: v0.4.46 row 93; guest.backstage: v0.4.46 row 92; captions.set: v0.4.46 row 83; routine.set, routine.remove, routine.run, routine.stop, routine.watch: v0.4.46 row 72; ticker.set, ticker.skip, ticker.feed.set: v0.4.46 row 71; slides.step: v0.4.46 row 62; transition.set: v0.4.46 row 61; show.adopt: v0.4.10 row 6; view.ftb: v0.4.20 row 1; audio.dynamics.set: v0.4.32 row 1; audio.compressor.set: v0.4.34 row 1; audio.analyzer.set: v0.4.35 row 1; guest.link, guest.revokeLink: v0.4.40 row 7; caption.cue: v0.4.42 row 2; preview.play: v0.4.46 row 4; view.tbar: v0.4.46 row 9; audio.talkback: v0.4.46 row 11; stream.dump: v0.4.46 row 14; audio.sceneLevel.set: v0.4.46 row 17; show.length.set: v0.4.46 row 21; the running order's seven: v0.4.46 row 30; rundown.graphic: v0.4.46 row 34; scene.set: v0.4.46 row 37; input.set: v0.4.46 row 39; stream.place.set: v0.4.46 row 42; asset.set: v0.4.46 row 44; chat.set: v0.4.46 row 48; webcam.set: v0.4.46 row 51), and show.getState (PROPOSED, the operator-shell draft)");
  // Writes reached each way: directly, through a state method, through a
  // method conditionally — the pass's two finds among them.
  const must: Record<string, string[]> = {
    "automation.hold": ["automationHold"], // direct
    "view.take": ["viewItem", "previewItem", "fallbackActive", "itemState"], // state.take
    // `scene.arm` (state.armScene, conditional) was the pass's other find;
    // it is refused in this build (v0.4.44 row 1) and writes nothing, so
    // view.take's conditional clear of `previewItem` stands for that path.
    "show.stop": ["showState", "streamState", "recordState"], // direct
    "snapshot.recall": ["viewItem", "previewItem", "automationHold", "itemState"], // state.recallSnapshot
  };
  for (const [cmd, fields] of Object.entries(must)) {
    for (const f of fields) assert.ok(writes.get(cmd)?.has(f), `${cmd} must be seen writing ${f}; saw ${[...(writes.get(cmd) ?? [])]}`);
  }
});

test("§13.4.1, statically: every handler's writes to rule-nameable fields are exactly its row's stateChange cell", () => {
  const writes = handlerWrites();
  const wrong: string[] = [];
  for (const [cmd, row] of Object.entries(EFFECTS.commands)) {
    const declared = new Set(row.stateChange ?? []);
    const seen = writes.get(cmd) ?? new Set<string>();
    const exception = EXCEPTIONS[cmd];
    if (exception) {
      assert.ok(exception.premise(), `${cmd}'s exception no longer holds in the tree: ${exception.why}`);
      continue;
    }
    const missing = [...seen].filter((f) => !declared.has(f));
    const extra = [...declared].filter((f) => !seen.has(f));
    if (missing.length) wrong.push(`${cmd}: writes ${missing.join(", ")} but its row does not name it — a missing edge`);
    if (extra.length) wrong.push(`${cmd}: its row names ${extra.join(", ")} but no handler path writes it`);
  }
  assert.deepEqual(wrong, [], "handlers and the effects data disagree");
});
