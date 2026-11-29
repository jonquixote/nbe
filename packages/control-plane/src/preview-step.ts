//! Preview next / previous from a deck key (2026-11-29).
//!
//! No control-plane command steps the Preview; `preview.set` names an item.
//! The bridge reads the rundown (`show.getState`, read-only) and sends
//! `preview.set` for the neighbouring item, with the read's stateVersion as
//! `baseStateVersion`: if anything changed in between, the control plane
//! refuses it (E_VERSION_CONFLICT) and the operator presses again. The
//! control plane stays the only authority on what can be previewed.
//!
//! The step:
//! - starts from the item in Preview, or, with an empty Preview (or a scene
//!   armed into it, not a rundown item), the item on the View;
//! - `next` takes the first item after it in rundown order that
//!   `preview.set` accepts (READY or ARMED, SPEC §16), skipping the rest;
//!   with neither a Preview nor an on-air item, the first such item;
//! - `previous` takes the last such item before it; with nothing to start
//!   from there is no previous;
//! - never wraps: past either end it sends nothing.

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
  rundown?: { items?: Array<{ id: string; state?: string }> } | null;
}

export type StepTarget = { itemRef: string } | { none: string };

export function previewStepTarget(view: StepView, direction: StepDirection): StepTarget {
  const items = view.rundown?.items;
  if (!items || items.length === 0) return { none: "no rundown is loaded" };
  const index = (id: string | null | undefined): number => (id ? items.findIndex((i) => i.id === id) : -1);
  const fromPreview = index(view.previewItem);
  const at = fromPreview >= 0 ? fromPreview : index(view.viewItem);
  const anchor = at >= 0 ? items[at]!.id : null;
  const ok = (i: { state?: string }): boolean => STEPPABLE.has(i.state ?? "");
  if (direction === "next") {
    for (let k = at + 1; k < items.length; k++) if (ok(items[k]!)) return { itemRef: items[k]!.id };
    return { none: anchor === null ? "no item can be previewed" : `no item after ${anchor} can be previewed` };
  }
  if (anchor === null) return { none: "no rundown item is in Preview or on air to step back from" };
  for (let k = at - 1; k >= 0; k--) if (ok(items[k]!)) return { itemRef: items[k]!.id };
  return { none: `no item before ${anchor} can be previewed` };
}
