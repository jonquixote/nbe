//! Section 16.4 — item commands.
//!
//! `sequence.arm` / `sequence.unarm` were removed in SPEC v0.4 along with the
//! `sequenceRef` hook they served: the schema declares exactly one Sequence,
//! `rundown`, so they could only ever resolve that one id. See §16.4.

import { CpError } from "../protocol.js";
import type { CommandRegistry, DispatchDeps, HandlerOutput } from "../dispatch.js";

export function sequenceHandlers(reg: CommandRegistry, _deps: DispatchDeps): void {
  // `item.arm`, `item.unarm` and `item.reset` move an item through §17.3's
  // states, which the control plane keeps: the engine holds no item state
  // and has no route for them, so they forward nothing (SPEC v0.4.44 row 1).
  // They were forwarded and acknowledged as applied. `item.stop` reaches the
  // engine: it ends what is on air.
  reg.set("item.arm", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      ctx.state.armItem(String(payload.itemId));
      return {};
    },
  });

  reg.set("item.unarm", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      ctx.state.unarmItem(String(payload.itemId));
      return {};
    },
  });

  reg.set("item.stop", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      ctx.state.stopItem(String(payload.itemId));
      return {};
    },
  });

  // Section 16.4 (new in SPEC v0.3.2): the command that produces the
  // Section 17.3 `reset` event. Without it DONE/MISSING/ERROR are terminal
  // for every client and a single failed item forces a show reload.
  reg.set("item.reset", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      const itemId = String(payload.itemId);
      ctx.state.resetItem(itemId);
      return { data: { itemId, state: "READY" } };
    },
  });
}
