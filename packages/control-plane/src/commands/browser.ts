//! Section 16.9a — web pages (v0.4.46 row 28).
//!
//! A `browser` element shows a real web page, which the render node keeps in
//! a helper of its own. The control plane holds one thing about it: where the
//! page is, so a render node that restarts opens it again (`resyncSnapshot`'s
//! `browserPages`). What the page is doing (its title, whether it loads, why
//! it did not) is the render node's to say, on the tick's `browsers`.

import { CpError } from "../protocol.js";
import type { CommandRegistry, DispatchDeps, HandlerOutput } from "../dispatch.js";
import type { ControlPlaneState } from "../state.js";

function mustBeInTheShow(state: ControlPlaneState, browserId: string): void {
  if (!state.pkg?.browsers?.has(browserId)) {
    throw new CpError("E_NOT_FOUND", `the show has no web page ${browserId}`);
  }
}

export function browserHandlers(reg: CommandRegistry, _deps: DispatchDeps): void {
  reg.set("browser.open", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const browserId = String(payload.browserId);
      mustBeInTheShow(ctx.state, browserId);
      ctx.state.pages.set(browserId, String(payload.url));
      return {};
    },
  });

  reg.set("browser.control", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const browserId = String(payload.browserId);
      mustBeInTheShow(ctx.state, browserId);
      if (!ctx.state.pages.has(browserId)) {
        throw new CpError("E_FORBIDDEN_STATE", `the web page ${browserId} is not open`);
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
      ctx.state.pages.delete(browserId);
      return {};
    },
  });
}
