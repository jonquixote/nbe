//! Preview next / previous from a deck key (2026-11-29).
//!
//! No control-plane command steps the Preview; `preview.set` names an item.
//! The bridge reads the rundown (`show.getState`, read-only) and sends
//! `preview.set` for the neighbouring item, with the read's stateVersion as
//! `baseStateVersion`: if anything changed in between, the control plane
//! refuses it (E_VERSION_CONFLICT) and the operator presses again. The
//! control plane stays the only authority on what can be previewed.
//!
//! The step (the user's rules of 2026-11-29, decision 5, amended by the
//! board session of 2026-12-03):
//! - starts from the item in Preview;
//! - `next` takes the first item after it in rundown order that
//!   `preview.set` accepts (READY or ARMED, SPEC §16), skipping the rest;
//!   with an empty Preview (or a scene in it, not a rundown item) it starts
//!   from the item on the View, and with neither, takes the first such item
//!   in the rundown. A take always empties the Preview, and the item it
//!   replaced goes back to READY: starting from the rundown's top then sent
//!   NEXT backwards (A3 on air → A2; the board expected B1). Amended
//!   2026-12-03; decision 5 had said the View is not a starting point;
//! - `previous` takes the last such item before the Preview; with an empty
//!   Preview it steps back from the item on the View, the same starting
//!   point as `next` (the user's overnight brief of 2026-12-03, item 3; it
//!   had done nothing); with neither, it does nothing;
//! - never wraps: past either end it sends nothing.
//!
//! Skipping is intended: an item `preview.set` would refuse (on air, LIVE or
//! PLAYING; played out, DONE; MISSING; ERROR) is passed over in both
//! directions. At the board on 2026-12-03, NEXT from A3 in Preview went to B2
//! while B1 was on air, and PREV from B2 came back to A3: B1 was PLAYING both
//! times. The bridge's result line names each item passed over and its state
//! (`skipped=B1:PLAYING`), so the operator sees why the step jumped.

export type StepDirection = "next" | "previous";

/** The deck keys, on the default buttons' page and bank, and their direction. */
export const PREVIEW_STEP_KEYS: Readonly<Record<string, StepDirection>> = Object.freeze({
  "preview-next": "next",
  "preview-prev": "previous",
});

/** The bridge-only command name the deck shows for these keys. */
export const PREVIEW_STEP_COMMAND = "preview.step";

/** Item states `preview.set` accepts (SPEC §16: "item exists and READY/ARMED"). */
const STEPPABLE: ReadonlySet<string> = new Set(["READY", "ARMED"]);

/** The parts of `show.getState`'s data the step reads. */
export interface StepView {
  previewItem?: string | null;
  viewItem?: string | null;
  rundown?: { items?: Array<{ id: string; state?: string; skipped?: boolean }> } | null;
}

/** An item the step passed over because `preview.set` would refuse it. */
export interface SkippedItem {
  id: string;
  state: string;
}

export type StepTarget = { itemRef: string; skipped: SkippedItem[] } | { none: string; skipped: SkippedItem[] };

/** `skipped=B1:PLAYING,C1:DONE` for the bridge's result line; empty when nothing was skipped. */
export function formatSkipped(skipped: readonly SkippedItem[]): string {
  return skipped.length === 0 ? "" : `skipped=${skipped.map((i) => `${i.id}:${i.state}`).join(",")}`;
}

export function previewStepTarget(view: StepView, direction: StepDirection): StepTarget {
  const items = view.rundown?.items;
  if (!items || items.length === 0) return { none: "no rundown is loaded", skipped: [] };
  const index = (id: string | null | undefined): number => (id ? items.findIndex((i) => i.id === id) : -1);
  const at = index(view.previewItem);
  // v0.4.46 row 30: what the operator skips tonight is passed over too.
  const ok = (i: { state?: string; skipped?: boolean }): boolean => STEPPABLE.has(i.state ?? "") && i.skipped !== true;
  // Empty Preview (or a scene in it): from the item on the View, if it is a
  // rundown item. Both directions, the same starting point.
  const onAir = at < 0;
  const from = onAir ? index(view.viewItem) : at;
  const fromId = from >= 0 ? items[from]!.id : null;
  const where = (id: string): string => (onAir ? `${id} (on air)` : id);
  const skipped: SkippedItem[] = [];
  const visit = (k: number): boolean => {
    const i = items[k]!;
    if (ok(i)) return true;
    skipped.push({ id: i.id, state: i.skipped ? "SKIPPED" : (i.state ?? "UNKNOWN") });
    return false;
  };
  if (direction === "next") {
    for (let k = from + 1; k < items.length; k++) if (visit(k)) return { itemRef: items[k]!.id, skipped };
    if (fromId === null) return { none: "no item can be previewed", skipped };
    return { none: `no item after ${where(fromId)} can be previewed`, skipped };
  }
  if (fromId === null) return { none: "the Preview is empty and nothing from the rundown is on air: previous does nothing", skipped };
  for (let k = from - 1; k >= 0; k--) if (visit(k)) return { itemRef: items[k]!.id, skipped };
  return { none: `no item before ${where(fromId)} can be previewed`, skipped };
}
