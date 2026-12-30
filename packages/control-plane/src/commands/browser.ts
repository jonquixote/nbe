//! Section 16.9a — web pages (v0.4.46 row 28).
//!
//! A `browser` element shows a real web page, which the render node keeps in
//! a helper of its own. The control plane holds where the page is and how loud
//! it is, so a render node that restarts opens it again as it was
//! (`resyncSnapshot`'s `browserPages` and `browserLevels`). What the page is doing (its title, whether it loads, why
//! it did not) is the render node's to say, on the tick's `browsers`.

import { CpError, SCREEN } from "../protocol.js";
import type { CommandRegistry, DispatchDeps, HandlerOutput } from "../dispatch.js";
import type { ControlPlaneState } from "../state.js";

function mustBeInTheShow(state: ControlPlaneState, browserId: string): void {
  if (!state.hasPage(browserId)) {
    throw new CpError("E_NOT_FOUND", `the show has no web page ${browserId}`);
  }
}

export function mustBeOpen(state: ControlPlaneState, browserId: string): void {
  mustBeInTheShow(state, browserId);
  if (!state.pages.has(browserId)) {
    throw new CpError("E_FORBIDDEN_STATE", `the web page ${browserId} is not open`);
  }
}

export function browserHandlers(reg: CommandRegistry, _deps: DispatchDeps): void {
  reg.set("browser.open", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const browserId = String(payload.browserId);
      mustBeInTheShow(ctx.state, browserId);
      return ctx.state.openPage(browserId, String(payload.url)) ? { carries: { seeThrough: true } } : {};
    },
  });

  reg.set("browser.control", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const browserId = String(payload.browserId);
      // v0.4.46 rows 45 and 50: macOS's own question, on the operator's screen.
      if (ctx.byRule && payload.action === "hear") throw new CpError("E_AUTH", "a rule may not ask for a page to be heard");
      if (ctx.byRule && payload.action === "choose") throw new CpError("E_AUTH", "a rule may not ask which window the show has");
      mustBeOpen(ctx.state, browserId);
      // v0.4.46 row 88: a page's background, taken away or put back.
      if (payload.action === "seeThrough" || payload.action === "solid") {
        if (ctx.state.pages.get(browserId) === SCREEN) throw new CpError("E_FORBIDDEN_STATE", "a window or a screen of this Mac is shown as it is");
        ctx.state.seePageThrough(browserId, payload.action === "seeThrough", !ctx.byRule);
      }
      return {};
    },
  });

  // Closing a page that is already closed is no error: it is what was asked.
  reg.set("browser.close", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const browserId = String(payload.browserId);
      mustBeInTheShow(ctx.state, browserId);
      ctx.state.closePages((id) => id !== browserId);
      return {};
    },
  });
}
