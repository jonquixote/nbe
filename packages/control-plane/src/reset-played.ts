//! RESET PLAYED from a deck key (the operator's ruling of 2026-12-08, 2:
//! "yes", with a second-press guard; known limit 1 of 2026-12-04).
//!
//! A timed item turns DONE once it has played (§17.3), and `preview.set`
//! takes READY or ARMED only, so a played item cannot be picked again until
//! it is reset. `item.reset` names one item; the deck had no key for it, and
//! only a reload reset the rundown. This key resets every played item at
//! once, the way PVW NEXT reads the rundown:
//!
//! - the bridge reads the rundown (`show.getState`, read-only) and sends
//!   `item.reset` for each item in DONE, in rundown order, each carrying the
//!   stateVersion the one before it answered (the first, the read's): if
//!   anything else changed in between, the control plane refuses it
//!   (E_VERSION_CONFLICT), the bridge stops there and says which items it had
//!   already reset, and the operator presses again;
//! - only DONE: an item in MISSING or ERROR is a fault the operator must see,
//!   and a reset would hide it. Those stay as they are; `item.reset` from the
//!   board still resets one by name;
//! - guarded (`GUARDED_COMMANDS`, `deck-guard.ts`): the first press arms the
//!   key and sends nothing; a second press of the same key inside the window
//!   sends. Re-airing a played clip then takes the reset's two presses plus
//!   the pick and the take, a deliberate gate;
//! - nothing played: nothing is sent, and the bridge says so
//!   (BRIDGE_NO_ITEM).
//!
//! The control plane stays the only authority: `item.reset` is an operator
//! command with its own precondition (§16.4), checked on each send.

/** The bridge-only command name the deck shows for this key. */
export const RESET_PLAYED_COMMAND = "rundown.resetPlayed";

/** The parts of `show.getState`'s data the reset reads. */
export interface PlayedView {
  rundown?: { items?: Array<{ id: string; state?: string }> } | null;
}

/** The ids of the rundown's played (DONE) items, in rundown order. */
export function playedItems(view: PlayedView): string[] {
  return (view.rundown?.items ?? []).filter((i) => i.state === "DONE").map((i) => i.id);
}
