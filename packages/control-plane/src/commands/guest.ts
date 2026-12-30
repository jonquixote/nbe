//! Section 16.9 — guest commands.

import { CpError } from "../protocol.js";
import { createHmac } from "node:crypto";
import type { CommandRegistry, DispatchDeps, HandlerOutput } from "../dispatch.js";
import { notBuilt } from "./element.js";
import type { LinkPosture } from "../guest-links.js";
import { guestOpenKey } from "../state.js";

export function guestHandlers(reg: CommandRegistry, _deps: DispatchDeps): void {
  reg.set("guest.connect", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const guestId = String(payload.guestId);
      if (ctx.state.guests.has(guestId)) {
        throw new CpError("E_FORBIDDEN_STATE", `guest already connected: ${guestId}`);
      }
      ctx.state.guests.set(guestId, {
        guestId,
        displayName: payload.displayName as string | undefined,
        layout: "full",
        muted: false,
        returnConfig: { mode: "programMinusSelf", includeOtherGuests: true },
      });
      // v0.4.46 row 8: the engine starts the guest's level and return level
      // at 0 dB, open, at each connect; so does the belief.
      forgetGuestLevels(ctx.state, guestId);
      return {};
    },
  });

  reg.set("guest.disconnect", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const guestId = String(payload.guestId);
      if (!ctx.state.guests.delete(guestId)) {
        throw new CpError("E_NOT_FOUND", `no such guest: ${guestId}`);
      }
      // v0.4.46 row 79: nobody is waited for any more, so no invite still out
      // there lets anybody in when this guest is next waited for.
      ctx.state.guestLinks.revokeAllOf(guestId);
      forgetGuestLevels(ctx.state, guestId);
      // v0.4.46 row 11: talk to a guest who left ends (the engine's
      // remove_guest ends it too).
      if (ctx.state.talkback?.guestId === guestId) ctx.state.talkback = null;
      return {};
    },
  });

  // SPEC v0.4.44 row 1: the engine draws a guest where its scene's element
  // puts it, and has no route for a layout or a placeholder. Both answered
  // ok and forwarded a directive the engine acknowledged and ignored. An
  // unknown guest (or placeholder asset) stays E_NOT_FOUND first.
  reg.set("guest.setLayout", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      const guestId = String(payload.guestId);
      mustGuest(ctxStateOf(ctx), guestId);
      throw notBuilt("guest.setLayout", `guest ${guestId}'s layout cannot be changed on air`);
    },
  });

  reg.set("guest.placeholder", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      const guestId = String(payload.guestId);
      mustGuest(ctxStateOf(ctx), guestId);
      const assetId = payload.assetId as string | undefined;
      if (assetId && !ctx.state.requirePackage().assets.has(assetId)) {
        throw new CpError("E_NOT_FOUND", `no such asset: ${assetId}`);
      }
      throw notBuilt("guest.placeholder", `guest ${guestId}'s placeholder cannot be set`);
    },
  });

  // SPEC v0.4.44 row 1: the engine's return is one fixed mix, the program
  // without the guest (§8.6; `audio.rs` `render_guest_return`), with the
  // other guests in it, at unity, unmuted. A configuration that asks for
  // exactly that is true and is kept; one that asks for anything else was
  // answered ok while the return did not change, and is refused naming what
  // cannot be done. Nothing is forwarded: the engine has no route for it.
  reg.set("guest.configureReturn", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      const guestId = String(payload.guestId);
      const g = mustGuest(ctxStateOf(ctx), guestId);
      const unbuilt: string[] = [];
      if (payload.mode !== undefined && payload.mode !== "programMinusSelf") unbuilt.push(`mode ${String(payload.mode)}`);
      if (payload.includeOtherGuests === false) unbuilt.push("includeOtherGuests false");
      if (payload.gainDb !== undefined && payload.gainDb !== 0) unbuilt.push(`gainDb ${String(payload.gainDb)}`);
      if (payload.muted === true) unbuilt.push("muted true");
      if (unbuilt.length > 0) {
        // v0.4.46 row 8: the return has a level and a mute of its own now,
        // set by audio.bus.set; this command stays the configuration it
        // can keep, and says where the level is.
        const level = payload.gainDb !== undefined || payload.muted !== undefined
          ? `; its level and mute are audio.bus.set {bus: "guestReturn", guestId: "${guestId}"}`
          : "";
        throw notBuilt(
          "guest.configureReturn",
          `guest ${guestId}'s return is always the program without the guest, other guests in; ${unbuilt.join(", ")} cannot be set here${level}`,
        );
      }
      g.returnConfig = { mode: "programMinusSelf", includeOtherGuests: true };
      return {};
    },
  });

  // SPEC §9.6.1, §10.7 item 1 (`guest-links.ts`): a guest link is the bearer
  // token the guest's WHIP client publishes with. The token is in this reply
  // only: the audit records no reply data, and no log line carries it.
  reg.set("guest.link", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      const guestId = String(payload.guestId);
      const link = ctx.state.guestLinks.issue(guestId, {
        ttlSec: payload.ttlSec as number,
        maxUses: payload.maxUses as number,
        posture: payload.posture as LinkPosture,
      });
      return { data: { guestId, path: guestId, ...link } };
    },
  });

  reg.set("guest.revokeLink", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      const jti = String(payload.jti);
      if (!ctx.state.guestLinks.revoke(jti)) throw new CpError("E_NOT_FOUND", `no guest link ${jti} was issued by this control plane`);
      return { data: { jti, revoked: true } };
    },
  });

  reg.set("guest.getTurn", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      mustGuest(ctxStateOf(ctx), String(payload.guestId));
      const ttlSec = (payload.ttlSec as number) ?? 600;
      const secret = process.env.NBE_TURN_SECRET;
      const uris = (process.env.NBE_TURN_URIS ?? "").split(",").map((u) => u.trim()).filter(Boolean);
      // SPEC §9.6.2: without a configured shared secret there is no credential
      // that any TURN server would accept. Failing here is honest; vending a
      // placeholder defers the failure to ICE, mid-show, where it is
      // indistinguishable from a network fault.
      if (!secret || uris.length === 0) {
        throw new CpError(
          "E_UNSUPPORTED_FEATURE",
          "TURN vending is not configured (set NBE_TURN_SECRET and NBE_TURN_URIS)",
        );
      }
      // coturn long-term-credential REST convention.
      const expiry = Math.floor(Date.now() / 1000) + ttlSec;
      const username = `${expiry}:${String(payload.guestId)}`;
      const credential = createHmac("sha1", secret).update(username).digest("base64");
      return { data: { uris, username, credential, ttlSec } };
    },
  });
}

import type { ControlPlaneState } from "../state.js";
import type { HandlerCtx } from "../dispatch.js";

function ctxStateOf(ctx: HandlerCtx): ControlPlaneState {
  return ctx.state;
}

type GuestState = ControlPlaneState["guests"] extends Map<string, infer G> ? G : never;

function mustGuest(state: ControlPlaneState, guestId: string): GuestState {
  const g = state.guests.get(guestId);
  if (!g) throw new CpError("E_NOT_FOUND", `no such guest: ${guestId}`);
  return g;
}

/** A guest's own level and return level (`guest:<id>`, `guestReturn:<id>`), and a hand on their mute, forgotten. */
function forgetGuestLevels(state: ControlPlaneState, guestId: string): void {
  state.audioBuses.delete(`guest:${guestId}`);
  state.audioBuses.delete(`guestReturn:${guestId}`);
  state.heldOpen.delete(guestOpenKey(guestId));
}
