//! Section 16.3 — scene commands.

import type { CommandRegistry, DispatchDeps, HandlerOutput } from "../dispatch.js";
import { notBuilt } from "./element.js";

export function sceneHandlers(reg: CommandRegistry, _deps: DispatchDeps): void {
  // SPEC v0.4.44 row 1: the engine draws a scene only as an item's, through
  // a take; it has no route that arms or applies a scene by itself. Both
  // answered ok and moved the scene's state here while the buses did not
  // change (and `scene.arm` could name a scene as the preview item). An
  // undeclared scene stays E_NOT_FOUND first.
  reg.set("scene.arm", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      const sceneId = String(payload.sceneId);
      ctx.state.requireScene(sceneId);
      throw notBuilt("scene.arm", `scene ${sceneId} cannot be armed on its own; take an item that uses it`);
    },
  });

  reg.set("scene.apply", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      const sceneId = String(payload.sceneId);
      ctx.state.requireScene(sceneId);
      throw notBuilt("scene.apply", `scene ${sceneId} cannot be applied on its own; take an item that uses it`);
    },
  });
}
