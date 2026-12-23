//! Section 16.9b — the show's inputs (v0.4.46 row 39).
//!
//! Which of this Mac's cameras and microphones each input of the show has.
//! The control plane keeps what the operator chose: it is this Mac's, not the
//! show's, so it holds for the next show and after a restart. Which devices
//! there are, and how each input stands, is the render node's to say
//! (`devices`, protocol.ts).

import type { CommandRegistry, DispatchDeps, HandlerOutput } from "../dispatch.js";
import { CpError, type InputSetting } from "../protocol.js";

export function inputHandlers(reg: CommandRegistry, _deps: DispatchDeps): void {
  reg.set("input.set", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      // A show can come from anyone; whose camera is on is the hand's alone.
      if (ctx.byRule) throw new CpError("E_AUTH", "a rule may not choose a camera or a microphone");
      const { input, ...given } = payload as { input: string } & Partial<InputSetting>;
      const setting: InputSetting = { mirror: false, ...ctx.state.inputSettings.get(input), ...given };
      ctx.state.inputSettings.set(input, setting);
      // The whole of it: the render node keeps no older one to add this to.
      return { carries: { ...setting } };
    },
  });
}
