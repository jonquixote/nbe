//! Section 16.8 — soundboard/audio commands.

import { CpError } from "../protocol.js";
import { randomUUID } from "node:crypto";
import type { CommandRegistry, DispatchDeps, HandlerOutput } from "../dispatch.js";
import { pageLevelKey } from "../state.js";
import { mustBeOpen } from "./browser.js";

export function audioHandlers(reg: CommandRegistry, deps: DispatchDeps): void {
  reg.set("soundboard.play", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const assetId = String(payload.assetId);
      ctx.state.requireSound(assetId);
      if (!ctx.state.requirePackage().assets.has(assetId)) {
        throw new CpError("E_NOT_FOUND", `no such asset: ${assetId}`);
      }
      const playbackId = randomUUID();
      ctx.state.soundboardPings.push({ playbackId, assetId, gainDb: payload.gainDb as number | undefined });
      return { data: { playbackId } };
    },
  });

  reg.set("soundboard.stop", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const playbackId = payload.playbackId as string | undefined;
      const assetId = payload.assetId as string | undefined;
      const before = ctx.state.soundboardPings.length;
      ctx.state.soundboardPings = ctx.state.soundboardPings.filter(
        (p) => p.playbackId !== playbackId && p.assetId !== assetId,
      );
      if (ctx.state.soundboardPings.length === before) {
        throw new CpError("E_NOT_FOUND", "no matching active playback");
      }
      return {};
    },
  });

  reg.set("soundboard.stopAll", {
    forward: true,
    handler: (ctx): HandlerOutput => {
      ctx.state.soundboardPings = [];
      return {};
    },
  });

  reg.set("audio.bus.set", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const bus = String(payload.bus);
      const guestId = payload.guestId as string | undefined;
      if (bus === "guestReturn" && !guestId) {
        throw new CpError("E_BAD_PAYLOAD", "guestId required for guestReturn bus");
      }
      // v0.4.46 row 8: with a guestId, `guest` is that guest's own voice (in
      // the program and the other guests' returns) and `guestReturn` is what
      // that guest hears. Both are a connected guest's: the engine has their
      // buses only while they are connected, and starts both fresh at each
      // connect, so a level for anyone else would be a belief with nothing
      // under it. A guest's own mute is `guest.mute` (one truth, not two).
      // Other buses ignore a guestId (§16.8).
      const perGuest = (bus === "guest" || bus === "guestReturn") && guestId !== undefined;
      if (perGuest && !ctx.state.guests.has(guestId)) {
        throw new CpError("E_NOT_FOUND", `guest ${guestId} is not connected`);
      }
      if (bus === "guest" && guestId !== undefined && payload.muted !== undefined) {
        throw new CpError("E_BAD_PAYLOAD", `guest ${guestId}'s own mute is guest.mute`);
      }
      // v0.4.46 row 45: a web page's own level lasts as long as the page is
      // open: the engine starts each page at 0 dB.
      const browserId = payload.browserId as string | undefined;
      if (browserId !== undefined) mustBeOpen(ctx.state, browserId);
      const key = browserId !== undefined ? pageLevelKey(browserId) : perGuest ? `${bus}:${guestId}` : bus;
      const existing = ctx.state.audioBuses.get(key) ?? { muted: false };
      ctx.state.audioBuses.set(key, {
        ...existing,
        ...(payload.gainDb !== undefined ? { gainDb: payload.gainDb as number } : {}),
        ...(payload.muted !== undefined ? { muted: payload.muted as boolean } : {}),
      });
      return {};
    },
  });

  // v0.4.46 row 17: the library is in every scene; an item may set its own
  // level for it, which its take moves to over the transition's length. Kept
  // for the loaded show (a load starts every item at the shared level).
  reg.set("audio.sceneLevel.set", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const pkg = ctx.state.pkg;
      if (!pkg) throw new CpError("E_FORBIDDEN_STATE", "audio.sceneLevel.set: no show is loaded");
      const itemId = String(payload.itemId);
      if (!pkg.items.has(itemId)) throw new CpError("E_NOT_FOUND", `audio.sceneLevel.set: no item ${itemId} in the loaded show`);
      const gainDb = payload.gainDb as number | null;
      if (gainDb === null) ctx.state.libraryLevels.delete(itemId);
      else ctx.state.libraryLevels.set(itemId, gainDb);
      return {};
    },
  });

  reg.set("audio.duck", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      ctx.state.ducking = {
        enabled: payload.enabled as boolean,
        depthDb: (payload.depthDb as number | undefined) ?? -6,
        attackMs: (payload.attackMs as number | undefined) ?? 10,
        releaseMs: (payload.releaseMs as number | undefined) ?? 250,
      };
      return {};
    },
  });

  // v0.4.32: the operator's one-click switch for a master dynamics processor
  // (the operator's rule of 2026-12-07: "a visible indicator and one-click
  // bypass"). The engine owns the result: the tick's audioCompressor.bypassed
  // and audioAutoLevel.enabled are the indicator, so nothing is kept here.
  reg.set("audio.dynamics.set", {
    forward: true,
    handler: (ctx): HandlerOutput => {
      ctx.state.requirePackage();
      return {};
    },
  });

  // v0.4.34: the operator's runtime compressor control (the operator's D1 of
  // 2026-12-06: "full compression control as they do on DAWs"). Forwarded;
  // the engine applies it over the settings in force and its line is the truth.
  reg.set("audio.compressor.set", {
    forward: true,
    handler: (ctx): HandlerOutput => {
      ctx.state.requirePackage();
      return {};
    },
  });

  // v0.4.35: the master spectrum analyzer (off by default). Forwarded; the
  // engine's tick carries masterSpectrumDb while it is on.
  reg.set("audio.analyzer.set", {
    forward: true,
    handler: (ctx): HandlerOutput => {
      ctx.state.requirePackage();
      return {};
    },
  });

  reg.set("guest.mute", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      const guest = ctx.state.guests.get(String(payload.guestId));
      if (!guest) throw new CpError("E_NOT_FOUND", `no such guest: ${String(payload.guestId)}`);
      guest.muted = payload.muted as boolean;
      return {};
    },
  });

  // v0.4.46 row 11 (sheet 2 B6): talkback. The mic talks to a guest, or to
  // every guest, off the air; a surface's hold-to-talk and its latch both
  // send this. The engine mixes it (audio.rs set_talkback).
  reg.set("audio.talkback", {
    forward: true,
    handler: (ctx, payload): HandlerOutput => {
      if (payload.on !== true) {
        ctx.state.talkback = null;
        return {};
      }
      const guestId = payload.guestId === undefined ? null : String(payload.guestId);
      if (guestId !== null && !ctx.state.guests.has(guestId)) {
        throw new CpError("E_NOT_FOUND", `no such guest: ${guestId}`);
      }
      ctx.state.talkback = { guestId, by: ctx.connectionId ?? null };
      return {};
    },
  });

  void deps;
}
