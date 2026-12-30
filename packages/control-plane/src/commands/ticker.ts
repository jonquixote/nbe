//! Section 16.7 — ticker commands.

import { CpError, TICKER_MAX_ITEMS } from "../protocol.js";
import { tickerLine, tickerPayload, type TickerItem, type TickerLook, type TickerSource } from "../ticker.js";
import type { CommandDef, CommandRegistry, DispatchDeps, HandlerCtx, HandlerOutput } from "../dispatch.js";

function requireTicker(ctx: HandlerCtx): void {
  if (!ctx.state.requirePackage().tickerExists) {
    throw new CpError("E_NOT_FOUND", "no ticker declared in this package");
  }
}

/**
 * A command that changes what the ticker says. The render node gets the lines
 * RESOLVED (SPEC §5.9.1): whose they are, their order and their time are the
 * control plane's. Repeating the merge there would be a second implementation
 * of one rule, and two chances to disagree.
 */
function says(change: (ctx: HandlerCtx, payload: Record<string, unknown>) => Record<string, unknown>): CommandDef {
  return {
    forward: false,
    sends: true,
    handler: (ctx, payload): HandlerOutput => {
      requireTicker(ctx);
      const before = tickerLine(ctx.state);
      const data = change(ctx, payload as Record<string, unknown>);
      return { data, extraDirectives: [{ command: "ticker.override", payload: tickerPayload(ctx.state, before) }] };
    },
  };
}

export function tickerHandlers(reg: CommandRegistry, deps: DispatchDeps): void {
  reg.set("ticker.setSource", says((ctx, { source }) => {
    ctx.state.tickerSource = source as TickerSource;
    return {};
  }));

  reg.set("ticker.override", says(({ state }, payload) => {
    const accepted = Date.now();
    // A TTL counts from acceptance, on the control plane's clock.
    const items = (payload.items as TickerItem[]).map((it) => (it.ttlSec === undefined ? it : { ...it, expiresAtMs: accepted + it.ttlSec * 1000 }));
    const mode = payload.mode as "replace" | "prepend" | "append";
    const existing = state.tickerItems;
    const next = mode === "replace" ? items : mode === "prepend" ? [...items, ...existing] : [...existing, ...items];
    if (next.length > TICKER_MAX_ITEMS) {
      throw new CpError("E_BAD_PAYLOAD", `the ticker holds at most ${TICKER_MAX_ITEMS} items; this ${mode} would make ${next.length}`);
    }
    // Section 16.7 ordering: priority desc, insertion order preserved (stable sort).
    state.tickerItems = stablePriorityOrder(next);
    // A line that is given is seen, with the news too. One that is breaking goes alone anyway.
    if (state.tickerSource === "rss" && items.some((i) => !i.breaking)) state.tickerSource = "mixed";
    return { count: next.length, source: state.tickerSource };
  }));

  reg.set("ticker.clearOverride", says(({ state }, { only }) => {
    state.tickerItems = only === "breaking" ? state.tickerItems.filter((i) => !i.breaking) : [];
    return {};
  }));

  reg.set("ticker.skip", says(({ state }, { id, skipped }) => {
    if (!state.tickerNews.some((n) => n.id === id)) throw new CpError("E_NOT_FOUND", "that headline is not in the news any more");
    const others = state.tickerSkipped.filter((s) => s !== id);
    state.tickerSkipped = skipped ? [...others, id as string] : others;
    return {};
  }));

  reg.set("ticker.set", {
    forward: false,
    sends: true,
    handler: (ctx, payload): HandlerOutput => {
      requireTicker(ctx);
      const { speed, ...rest } = payload as { speed?: number | null; paused?: boolean; way?: TickerLook["way"] };
      const { speed: was, ...look } = { ...ctx.state.tickerLook, ...rest };
      const now = speed === undefined ? was : (speed ?? undefined);
      ctx.state.tickerLook = { ...look, ...(now !== undefined && { speed: now }) };
      return { extraDirectives: [{ command: "ticker.set", payload: { ...ctx.state.tickerLook } }] };
    },
  });

  reg.set("ticker.refreshRss", {
    forward: false, // what the feeds say reaches the ticker when they have said it
    handler: (ctx): HandlerOutput => {
      requireTicker(ctx);
      const asked = deps.news?.refresh() ?? 0;
      return { data: asked > 0 ? { refreshed: true, feeds: asked } : { refreshed: false, feeds: 0, reason: "the ticker follows no feed" } };
    },
  });

  reg.set("ticker.feed.set", {
    forward: false,
    handler: (ctx, payload): HandlerOutput => {
      // A show can come from anyone: it does not say where this Mac connects to.
      if (ctx.byRule) throw new CpError("E_AUTH", "a rule may not choose the ticker's feeds");
      if (deps.news === undefined) throw new CpError("E_UNSUPPORTED", "this control plane reads no feeds");
      const { url, on, remove } = payload as { url: string; on?: boolean; remove?: boolean };
      if (remove) deps.news.remove(url);
      else return { data: { feed: deps.news.set(url, on) } };
      return {};
    },
  });
}

function stablePriorityOrder(items: TickerItem[]): TickerItem[] {
  return items
    .map((it, idx) => ({ it, idx }))
    .sort((a, b) => b.it.priority - a.it.priority || a.idx - b.idx)
    .map(({ it }) => it);
}
