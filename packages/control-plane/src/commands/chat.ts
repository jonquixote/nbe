//! Section 16.14a — the viewers' chat (v0.4.46 row 48).

import type { ChatPlace } from "../chat.js";
import type { CommandRegistry, DispatchDeps, HandlerOutput } from "../dispatch.js";
import { CpError } from "../protocol.js";

export function chatHandlers(reg: CommandRegistry, deps: DispatchDeps): void {
  reg.set("chat.set", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      // A show can come from anyone: it does not say where this Mac connects to.
      if (ctx.byRule) throw new CpError("E_AUTH", "a rule may not choose the chat");
      if (deps.chat === undefined) throw new CpError("E_UNSUPPORTED", "this control plane reads no chat");
      deps.chat.set(payload.place as ChatPlace, payload.channel as string, payload.key as string | undefined);
      return {};
    },
  });
}
