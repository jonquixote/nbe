//! The deck tool (2026-12-01): build, plan and verify a deck spec against a
//! running Companion, without changing Companion.
//!
//!   npm run deck -- build  --spec <deck.json> [--package <show>] [--out-dir <dir>]
//!                          [--connection-id <Companion connection id>] [--connection-label http] [--bridge-url http://127.0.0.1:8470]
//!   (plan and verify take the same three, so they compare the same page)
//!   npm run deck -- plan   --spec <deck.json> [--package <show>] [--companion http://127.0.0.1:8000] [--state <dir>]
//!                          [--bridge http://127.0.0.1:8470] [--against <earlier.companionconfig>]
//!   npm run deck -- verify --spec <deck.json> [--package <show>]  --companion http://127.0.0.1:8000  [--state <dir>]
//!
//! build: the Companion page export (<name>.companionconfig) and its sheet
//!   (<name>.sheet.md), and the key table on stdout. Deterministic.
//! plan: what importing the page would change on the spec's Companion page,
//!   key by key, read from Companion's own page export (a loopback GET of
//!   /int/export/page/<n>?format=json; nothing is written to Companion).
//!   Hand edits are kept apart: the page belongs to the spec, every other
//!   page is the operator's. A key on the spec's page that differs from what
//!   the last verified import put there (the state dir's snapshot), or any
//!   key there when no import was ever verified, is a hand edit: plan lists
//!   each one and exits 3, because importing would replace them.
//!   `--overwrite-hand-edits` lets plan pass anyway and logs that it did.
//!   With --against, offline: what changes against an earlier build of the
//!   page (a rename in the manifest or the spec, regenerated).
//!   With --bridge, the running bridge's keys (GET /deck) must be exactly the
//!   page's: one spec and one package make both, or plan exits 5.
//! verify: after the operator imports the page (Companion: Import, the
//!   file, into page <n>), the live page must match the generated one key
//!   for key; then the snapshot and a line in deck-apply.jsonl are written.
//!   Anything it cannot read or match fails (exit 4): it never claims an
//!   import it could not see.
//!
//! Companion's own import (`importSinglePage`) resets the whole target page,
//! so there is no partial apply to get wrong: the page is the spec's, whole.
//! No token is read, printed or sent: Companion's admin UI on loopback needs
//! none, and the bridge's token never passes through here.
//!
//! The live format's reading (legacy `button` and 5.x `button-layered`
//! controls) comes from Companion 5.1.3's source; it is checked against a
//! real import by the throwaway-instance run (sprint notes 2026-12-01,
//! [local-emulator]: plan, import, verify and hand-edit refusal on pages 2
//! and 3 of a fresh 5.1.3; page 1 byte-identical throughout).

import { createHash } from "node:crypto";
import { appendFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join } from "node:path";
import { pathToFileURL } from "node:url";

import { bridgeProfile, packageShow } from "./companion-bridge.js";
import { homePage } from "./companion.js";
import { DEFAULT_LAYOUT_OPTIONS, specPageExport, specSheet, type LayoutOptions } from "./companion-layout.js";
import { readDeckSpec, resolveDeckSpec, type ResolvedDeck } from "./deck-spec.js";

/** A key as it looks and acts, whatever format Companion stores it in. */
export interface KeyFace {
  kind: string;
  text?: string | undefined;
  bg?: number | undefined;
  fg?: number | undefined;
  /** Press actions: module action id and URL. */
  down?: Array<{ def: string; url: string }>;
  /** Actions on release, while held, and rotary: counts (a deck key has none). */
  extra?: number;
  feedbacks?: Array<{ def: string; url: string; interval: number }>;
}

const val = (o: unknown): unknown => (o !== null && typeof o === "object" && "value" in (o as object) ? (o as { value: unknown }).value : o);
const num = (o: unknown): number | undefined => {
  const v = val(o);
  return typeof v === "number" ? v : undefined;
};
const str = (o: unknown): string | undefined => {
  const v = val(o);
  return typeof v === "string" ? v : undefined;
};

/** A control from a page export (ours or Companion's) as a KeyFace. Unknown shapes keep only their kind. */
export function keyFace(control: Record<string, unknown>): KeyFace {
  const kind = String(control["type"] ?? "?");
  if (kind !== "button" && kind !== "button-layered") return { kind };
  const face: KeyFace = { kind: "button" };
  const style = (control["style"] ?? {}) as Record<string, unknown>;
  if (kind === "button") {
    face.text = str(style["text"]);
    face.bg = num(style["bgcolor"]);
    face.fg = num(style["color"]);
  } else {
    const layers = (Array.isArray(style["layers"]) ? style["layers"] : []) as Array<Record<string, unknown>>;
    const text = layers.find((l) => l["type"] === "text");
    const box = layers.find((l) => l["type"] === "box");
    face.text = str(text?.["text"]);
    face.fg = num(text?.["color"]);
    face.bg = num(box?.["color"]);
  }
  const steps = (control["steps"] ?? {}) as Record<string, { action_sets?: Record<string, unknown>; options?: { runWhileHeld?: unknown[] } }>;
  const down: KeyFace["down"] = [];
  let extra = Object.keys(steps).length > 1 ? Object.keys(steps).length - 1 : 0;
  for (const step of Object.values(steps)) {
    for (const [set, actions] of Object.entries(step.action_sets ?? {})) {
      const list = (Array.isArray(actions) ? actions : []) as Array<Record<string, unknown>>;
      if (set === "down") for (const a of list) down.push({ def: String(a["definitionId"] ?? "?"), url: str((a["options"] as Record<string, unknown> | undefined)?.["url"]) ?? "" });
      else extra += list.length;
    }
    extra += (step.options?.runWhileHeld ?? []).length;
  }
  face.down = down;
  face.extra = extra;
  face.feedbacks = ((Array.isArray(control["feedbacks"]) ? control["feedbacks"] : []) as Array<Record<string, unknown>>).map((f) => {
    const o = (f["options"] ?? {}) as Record<string, unknown>;
    return { def: String(f["definitionId"] ?? "?"), url: str(o["url"]) ?? "", interval: num(o["interval"]) ?? 0 };
  });
  // One field order whatever the source's, so faces compare as JSON.
  const { text, bg, fg } = face;
  return {
    kind: face.kind,
    ...(text !== undefined ? { text } : {}),
    ...(bg !== undefined ? { bg } : {}),
    ...(fg !== undefined ? { fg } : {}),
    down: face.down,
    extra: face.extra,
    feedbacks: face.feedbacks,
  };
}

/**
 * What on a page export is not carried by the bridge's one connection
 * (2026-12-01, the user's ruling: warn in plan and verify when the page's keys
 * use more than one connection, or any connection other than the bridge).
 * Companion's import makes a new connection unless the dialog links one, so a
 * re-import without "Link to" leaves the page on a second connection; and a
 * hand-added key may drive another module altogether.
 *
 * The bridge's connection: a generic-http one whose actions all go to the
 * bridge's URL. With `expectId` (the `--connection-id` the file was built
 * for), it must also be that one. Companion's own `internal` actions are not
 * a connection. Returns one line per finding; empty when the page is clean.
 */
export function connectionWarnings(exp: unknown, bridgeUrl: string, expectId?: string): string[] {
  const e = exp as {
    page?: { controls?: Record<string, Record<string, Record<string, unknown>>> };
    instances?: Record<string, { moduleId?: string; label?: string } | null>;
  } | null;
  const base = bridgeUrl.replace(/\/+$/, "");
  const uses = new Map<string, { slots: Set<string>; urls: string[] }>();
  for (const [r, cols] of Object.entries(e?.page?.controls ?? {})) {
    for (const [c, control] of Object.entries(cols ?? {})) {
      if (!control) continue;
      const entries: Array<Record<string, unknown>> = [];
      for (const step of Object.values((control["steps"] ?? {}) as Record<string, { action_sets?: Record<string, unknown> }>)) {
        for (const list of Object.values(step.action_sets ?? {})) if (Array.isArray(list)) entries.push(...(list as Array<Record<string, unknown>>));
      }
      if (Array.isArray(control["feedbacks"])) entries.push(...(control["feedbacks"] as Array<Record<string, unknown>>));
      for (const a of entries) {
        const id = String(a["connectionId"] ?? "");
        if (id === "" || id === "internal") continue;
        const u = uses.get(id) ?? { slots: new Set<string>(), urls: [] };
        u.slots.add(`[${r}, ${c}]`);
        u.urls.push(str((a["options"] as Record<string, unknown> | undefined)?.["url"]) ?? "");
        uses.set(id, u);
      }
    }
  }
  const name = (id: string): string => {
    const i = e?.instances?.[id];
    return `"${i?.label ?? "?"}" (${i?.moduleId ?? "unknown module"}, id ${id})`;
  };
  const out: string[] = [];
  if (uses.size > 1) {
    out.push(
      `the page's keys use ${uses.size} connections: ${[...uses.entries()].map(([id, u]) => `${name(id)} on ${u.slots.size} key(s)`).join("; ")}. ` +
        `One connection, the bridge's, should carry the page: re-import with "Link to" the bridge's connection.`,
    );
  }
  for (const [id, u] of uses) {
    const module = e?.instances?.[id]?.moduleId;
    const offBridge = u.urls.filter((x) => x !== base && !x.startsWith(`${base}/`));
    if (module !== "generic-http" || offBridge.length > 0) {
      out.push(
        `connection ${name(id)} on ${[...u.slots].join(" ")} is not the bridge: ` +
          (module !== "generic-http" ? `its module is not generic-http` : `it sends to ${[...new Set(offBridge)].join(", ") || "no URL"}, not ${base}`),
      );
    } else if (expectId !== undefined && id !== expectId) {
      out.push(`connection ${name(id)} on ${[...u.slots].join(" ")} is not the bridge connection the page was built for (--connection-id ${expectId})`);
    }
  }
  return out;
}

/** Every key of a page export, by "row,column". */
export function pageFaces(exp: unknown): Map<string, KeyFace> {
  const page = (exp as { page?: { controls?: Record<string, Record<string, Record<string, unknown>>> } } | null)?.page;
  const out = new Map<string, KeyFace>();
  for (const [r, cols] of Object.entries(page?.controls ?? {})) {
    for (const [c, control] of Object.entries(cols ?? {})) if (control) out.set(`${r},${c}`, keyFace(control));
  }
  return out;
}

const same = (a: KeyFace | undefined, b: KeyFace | undefined): boolean => JSON.stringify(a ?? null) === JSON.stringify(b ?? null);

const describe = (f: KeyFace | undefined): string =>
  !f
    ? "(empty)"
    : f.kind !== "button"
      ? f.kind
      : `${JSON.stringify(f.text ?? "")} ${f.down?.map((d) => `${d.def} ${d.url}`).join(", ") || "no press action"}${f.feedbacks?.length ? ` +${f.feedbacks.length} feedback` : ""}${f.extra ? ` +${f.extra} other action(s)` : ""}`;

export interface KeyChange {
  slot: string;
  from?: KeyFace | undefined;
  to?: KeyFace | undefined;
}

/** What turning page `a` into page `b` changes, slot by slot (sorted by row, then column). */
export function diffFaces(a: Map<string, KeyFace>, b: Map<string, KeyFace>): KeyChange[] {
  const slots = [...new Set([...a.keys(), ...b.keys()])].sort((x, y) => {
    const [xr, xc] = x.split(",").map(Number) as [number, number];
    const [yr, yc] = y.split(",").map(Number) as [number, number];
    return xr - yr || xc - yc;
  });
  return slots.filter((s) => !same(a.get(s), b.get(s))).map((s) => ({ slot: s, from: a.get(s), to: b.get(s) }));
}

export function formatChange(c: KeyChange): string {
  return `[${c.slot.replace(",", ", ")}] ${describe(c.from)} -> ${describe(c.to)}`;
}

/** The snapshot a verified import leaves: the page's faces, and what produced them. */
export interface Snapshot {
  page: number;
  spec: string;
  exportSha256: string;
  faces: Record<string, KeyFace>;
}

export interface Plan {
  /** What importing the generated page would change on the live page. */
  changes: KeyChange[];
  /** Keys on the spec's page that the last verified import did not put there (none verified: every key). */
  handEdits: KeyChange[];
  verifiedBefore: boolean;
}

/** A new Companion page: page up, page number and page down down column 0, nothing else. */
export const FRESH_PAGE: ReadonlyMap<string, KeyFace> = new Map([
  ["0,0", { kind: "pageup" }],
  ["1,0", { kind: "pagenum" }],
  ["2,0", { kind: "pagedown" }],
]);

/**
 * The plan: live page vs generated, and live page vs the last verified
 * import. With none verified, the baseline is a new page, and only keys the
 * live page HAS that a new page lacks count as hand edits: a page made
 * without Companion's page keys has removed nothing anyone customised.
 */
export function plan(live: Map<string, KeyFace>, generated: Map<string, KeyFace>, snapshot: Snapshot | null): Plan {
  const last = snapshot ? new Map(Object.entries(snapshot.faces)) : new Map(FRESH_PAGE);
  const edits = diffFaces(last, live);
  return { changes: diffFaces(live, generated), handEdits: snapshot ? edits : edits.filter((c) => c.to !== undefined), verifiedBefore: snapshot !== null };
}

/** Companion's page export, read over loopback. Refuses any other host. */
export async function readLivePage(companionUrl: string, page: number): Promise<unknown> {
  const u = new URL(`/int/export/page/${page}?format=json`, companionUrl);
  if (!/^(127\.\d+\.\d+\.\d+|localhost|\[::1\])$/.test(u.hostname)) throw new Error(`Companion must be on loopback, not ${u.hostname}`);
  const res = await fetch(u, { headers: { accept: "application/json" } });
  // Companion 5.1.3 throws "Page not found" inside the handler for a page
  // that does not exist, which reaches the client as a bare 500: say so.
  if (!res.ok) throw new Error(`Companion answered ${res.status} for page ${page}'s export${res.status === 500 ? ` (if page ${page} does not exist yet, add it in Companion and plan again)` : ""}`);
  return JSON.parse(await res.text()) as unknown;
}

/** The running bridge's mapped keys (GET /deck on loopback): "page/bank/key command", sorted. */
export async function readBridgeKeys(bridgeUrl: string): Promise<string[]> {
  const u = new URL("/deck", bridgeUrl);
  if (!/^(127\.\d+\.\d+\.\d+|localhost|\[::1\])$/.test(u.hostname)) throw new Error(`the bridge must be on loopback, not ${u.hostname}`);
  const res = await fetch(u);
  if (!res.ok) throw new Error(`the bridge answered ${res.status} for /deck`);
  const deck = (await res.json()) as { pages?: Array<{ page: number; banks: Array<{ bank: number; buttons: Array<{ key: string; command: string; bindingId: string | null }> }> }> };
  return (deck.pages ?? [])
    .flatMap((p) => p.banks.flatMap((b) => b.buttons.filter((x) => x.bindingId === null).map((x) => `${p.page}/${b.bank}/${x.key} ${x.command}`)))
    .sort();
}

/** The keys the spec's page presses, as the bridge would list them. */
export function specBridgeKeys(b: Built): string[] {
  const page = pageFaces(JSON.parse(b.exportJson));
  const out: string[] = [];
  for (const k of b.spec.keys) {
    const url = page.get(`${k.row},${k.column}`)?.down?.[0]?.url ?? "";
    const m = /\/press\/(\d+)\/(\d+)\/([^/]+)$/.exec(url);
    if (m) out.push(`${m[1]}/${m[2]}/${decodeURIComponent(m[3]!)} ${k.command}`);
  }
  return out.sort();
}

export interface Built {
  spec: ResolvedDeck;
  exportJson: string;
  sheet: string;
  sha256: string;
}

/** The spec, checked against the package, as the page export and its sheet (the bridge's profile built too, to fail as it would). */
export function build(specFile: string, pkg: string | undefined, opts: Partial<LayoutOptions> = {}): Built {
  const loaded = pkg ? packageShow(pkg) : undefined;
  const spec = resolveDeckSpec(readDeckSpec(specFile), loaded?.show);
  bridgeProfile("bridge", loaded?.bindings ?? [], loaded?.show, spec);
  const page = homePage(loaded?.bindings ?? []);
  const exportJson = `${JSON.stringify(specPageExport(spec, page, opts), null, 2)}\n`;
  return { spec, exportJson, sheet: `${specSheet(spec, page, opts)}\n`, sha256: createHash("sha256").update(exportJson).digest("hex") };
}

function arg(argv: string[], name: string): string | undefined {
  const i = argv.indexOf(`--${name}`);
  return i >= 0 ? argv[i + 1] : undefined;
}

function snapshotPath(state: string, page: number): string {
  return join(state, `companion-page-${page}.json`);
}

function log(state: string, entry: Record<string, unknown>): void {
  mkdirSync(state, { recursive: true });
  appendFileSync(join(state, "deck-apply.jsonl"), `${JSON.stringify({ at: new Date().toISOString(), ...entry })}\n`);
}

export async function main(argv: string[], out: (l: string) => void = console.log): Promise<number> {
  const cmd = argv[0];
  const specFile = arg(argv, "spec");
  if (!cmd || !["build", "plan", "verify"].includes(cmd) || !specFile) {
    out("usage: deck <build|plan|verify> --spec <deck.json> [--package <show>] [--companion http://127.0.0.1:8000] [--bridge http://127.0.0.1:8470] [--against <file>] [--state <dir>] [--out-dir <dir>]");
    return 2;
  }
  let b: Built;
  try {
    // The Companion connection the page's actions name, and the bridge's URL,
    // as companion-layout takes them. Naming the operator's own connection id
    // does not spare the import dialog's choice: Companion 5.1.3 remaps a
    // page's connections only as the dialog says, and its default is a new
    // connection ([local-emulator] 2026-12-01); the file just reads true.
    const opts: Partial<LayoutOptions> = {};
    const conn = arg(argv, "connection-id");
    const label = arg(argv, "connection-label");
    const bridgeBase = arg(argv, "bridge-url");
    if (conn) opts.connectionId = conn;
    if (label) opts.connectionLabel = label;
    if (bridgeBase) opts.bridgeUrl = bridgeBase;
    b = build(specFile, arg(argv, "package"), opts);
  } catch (err) {
    out(`deck: ${(err as Error).message}`);
    return 2;
  }
  const s = b.spec;
  const name = basename(specFile).replace(/\.deck\.json$|\.json$/, "");
  out(`deck: spec ${specFile} -> Companion page ${s.companionPage} "${s.name}", ${s.keys.length} keys, export sha256 ${b.sha256.slice(0, 12)}`);
  if (s.placeholders) out("deck: NO MANIFEST: the rundown and sound keys are PLACEHOLDERS (A1, sfx-1, sfx-2)");
  if (s.unplaced.length > 0) out(`deck: not on the page (no slot left): ${s.unplaced.map((u) => `${u.fill} ${u.id}`).join(", ")}`);
  for (const n of s.notes) out(`deck: note: ${n}`);
  if (cmd === "build") {
    const dir = arg(argv, "out-dir") ?? ".";
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, `${name}.companionconfig`), b.exportJson);
    writeFileSync(join(dir, `${name}.sheet.md`), b.sheet);
    out(b.sheet.trimEnd());
    out(`deck: wrote ${join(dir, `${name}.companionconfig`)} and ${join(dir, `${name}.sheet.md`)}`);
    return 0;
  }
  const bridgeUrl = arg(argv, "bridge");
  if (bridgeUrl) {
    let have: string[];
    try {
      have = await readBridgeKeys(bridgeUrl);
    } catch (err) {
      out(`deck: could not read the bridge's keys: ${(err as Error).message}`);
      return 5;
    }
    const want = specBridgeKeys(b);
    const missing = want.filter((k) => !have.includes(k));
    const extra = have.filter((k) => !want.includes(k));
    if (missing.length > 0 || extra.length > 0) {
      out(`deck: the running bridge was not started with this spec and package:`);
      for (const k of missing) out(`  the page presses ${k}; the bridge does not map it`);
      for (const k of extra) out(`  the bridge maps ${k}; the page has no key for it`);
      return 5;
    }
    out(`deck: the running bridge maps exactly the page's ${want.length} keys`);
  }
  const companion = arg(argv, "companion");
  const state = arg(argv, "state") ?? join(homedir(), ".nbe", "deck-state");
  const generated = pageFaces(JSON.parse(b.exportJson));
  const against = arg(argv, "against");
  if (against && cmd === "plan") {
    // Offline: what regenerating changes against an earlier build of the page.
    let before: Map<string, KeyFace>;
    try {
      before = pageFaces(JSON.parse(readFileSync(against, "utf8")));
    } catch (err) {
      out(`deck: could not read ${against}: ${(err as Error).message}`);
      return 4;
    }
    const changes = diffFaces(before, generated);
    out(changes.length === 0 ? `deck: no change against ${against}` : `deck: against ${against}, ${changes.length} key(s) change:`);
    for (const c of changes) out(`  ${formatChange(c)}`);
    return 0;
  }
  if (!companion) {
    if (cmd === "verify") {
      out("deck: verify needs --companion (Companion's admin URL on loopback)");
      return 2;
    }
    out(`deck: no --companion: the page would be, key by key:`);
    for (const c of diffFaces(new Map(), generated)) out(`  ${formatChange(c)}`);
    return 0;
  }
  let live: Map<string, KeyFace>;
  let liveExport: unknown;
  try {
    liveExport = await readLivePage(companion, s.companionPage);
    live = pageFaces(liveExport);
  } catch (err) {
    out(`deck: could not read Companion's page ${s.companionPage}: ${(err as Error).message}`);
    return 4;
  }
  // A warning, not a refusal: the keys may still press the bridge, but the
  // page is not on the one connection the operator thinks it is.
  for (const w of connectionWarnings(liveExport, arg(argv, "bridge-url") ?? DEFAULT_LAYOUT_OPTIONS.bridgeUrl, arg(argv, "connection-id")))
    out(`deck: WARNING: page ${s.companionPage}: ${w}`);
  const sp = snapshotPath(state, s.companionPage);
  const snapshot = existsSync(sp) ? (JSON.parse(readFileSync(sp, "utf8")) as Snapshot) : null;
  if (cmd === "plan") {
    const p = plan(live, generated, snapshot);
    out(p.changes.length === 0 ? `deck: page ${s.companionPage} already matches the spec: importing changes nothing` : `deck: importing would change ${p.changes.length} key(s) on page ${s.companionPage}:`);
    for (const c of p.changes) out(`  ${formatChange(c)}`);
    if (p.handEdits.length > 0) {
      out(
        p.verifiedBefore
          ? `deck: ${p.handEdits.length} key(s) on page ${s.companionPage} changed by hand since the last verified import; importing would replace them:`
          : `deck: no import of this page was ever verified, and it holds ${p.handEdits.length} key(s) a new page does not have; importing would replace them:`,
      );
      for (const c of p.handEdits) out(`  ${formatChange(c)}`);
      if (!argv.includes("--overwrite-hand-edits")) {
        out(`deck: refused: move those keys to another page, or put them in the spec, or plan again with --overwrite-hand-edits`);
        return 3;
      }
      log(state, { event: "overwrite-hand-edits", page: s.companionPage, spec: specFile, keys: p.handEdits.map((c) => c.slot) });
      out("deck: --overwrite-hand-edits: logged; importing will replace them");
    }
    // Companion 5.1.3's page import creates a new connection for the page's
    // unless the operator links it ([local-emulator] 2026-12-01: four imports
    // with the dialog's default, four new "http" connections).
    if (p.changes.length > 0)
      out(
        `deck: to apply: in Companion's left sidebar, Import / Export (below Settings; collapse Settings if it is hidden) > Import, the file ${name}.companionconfig (deck build), into page ${s.companionPage}; ` +
          `under "Import Connections Behavior" pick "Link to" the bridge's connection (the default creates a new one); then deck verify`,
      );
    return 0;
  }
  // verify
  const diff = diffFaces(live, generated);
  if (diff.length > 0) {
    out(`deck: page ${s.companionPage} does NOT match the spec (${diff.length} key(s)):`);
    for (const c of diff) out(`  ${formatChange(c)}`);
    return 4;
  }
  mkdirSync(state, { recursive: true });
  const snap: Snapshot = { page: s.companionPage, spec: specFile, exportSha256: b.sha256, faces: Object.fromEntries(live) };
  writeFileSync(sp, `${JSON.stringify(snap, null, 2)}\n`);
  log(state, { event: "verified", page: s.companionPage, spec: specFile, exportSha256: b.sha256, keys: live.size });
  out(`deck: page ${s.companionPage} matches the spec key for key; snapshot ${sp}`);
  return 0;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  main(process.argv.slice(2)).then(
    (code) => process.exit(code),
    (err: unknown) => {
      console.error(`deck: ${String(err)}`);
      process.exit(1);
    },
  );
}
