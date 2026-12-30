//! What the ticker says, and how it goes (SPEC §16.7, §16.7a, v0.4.46 row 71).
//!
//! The control plane says every line: the operator's own, the news of the feeds
//! they follow, or both, without the headlines they left out. The render node is
//! given the lines as they are to go, and nothing of where they are from
//! (§5.9.1). With none the ticker says what the show gives it.

import { z } from "zod";

import type { Headline } from "./feed-reader.js";
import { TICKER_MAX_ITEMS } from "./protocol.js";

/** As many headlines as go round in a few minutes. */
export const NEWS_MOST = 20;

export type TickerSource = "manual" | "rss" | "mixed";

/** A line of the operator's own. */
export interface TickerItem {
  text: string;
  language?: string | undefined;
  priority: number;
  ttlSec?: number | undefined;
  /** Acceptance + ttlSec, on the control plane's clock. */
  expiresAtMs?: number | undefined;
  /** It goes alone, a red BREAKING before it, until it is taken off. */
  breaking?: boolean | undefined;
}

export interface TickerNews extends Headline {
  feed: string;
  /** What that feed calls itself. */
  from: string;
}

export interface TickerLook {
  /** Pixels a frame; none: as the show has it. */
  speed?: number;
  paused: boolean;
  /** All in a row that goes by, or one at a time. */
  way: "scroll" | "flip";
}

/** All of it, as the state has it. */
export interface TickerState {
  tickerSource: TickerSource;
  tickerItems: TickerItem[];
  tickerNews: TickerNews[];
  /** The headlines the operator left out, by their ids. */
  tickerSkipped: string[];
  tickerLook: TickerLook;
}

/** One line as the render node has it. */
export interface TickerLine {
  /** A headline's: a story that is written anew keeps its place. */
  id?: string;
  text: string;
  breaking?: true;
}

export const asWrittenTicker = (): TickerState => ({ tickerSource: "manual", tickerItems: [], tickerNews: [], tickerSkipped: [], tickerLook: { paused: false, way: "scroll" } });

/** The lines as they go now. None: the show's own words. */
export function tickerLine(s: TickerState): TickerLine[] {
  const breaking = s.tickerItems.filter((i) => i.breaking);
  if (breaking.length > 0) return breaking.map(({ text }) => ({ text, breaking: true }));
  const mine = s.tickerSource === "rss" ? [] : s.tickerItems.map(({ text }) => ({ text }));
  const news = s.tickerSource === "manual" ? [] : newsOn(s).map(({ id, text }) => ({ id, text }));
  return [...mine, ...news];
}

/** The headlines that go when the news does. */
export function newsOn(s: TickerState): TickerNews[] {
  return s.tickerNews.filter((n) => !s.tickerSkipped.includes(n.id)).slice(0, NEWS_MOST);
}

/**
 * The lines, for the render node. `before`: what it had when the operator
 * changed them. What they took out goes at once, and their first line comes at
 * once; anything else comes behind what a viewer is reading.
 */
export function tickerPayload(s: TickerState, before?: TickerLine[]): Record<string, unknown> {
  const items = tickerLine(s);
  const same = (a: TickerLine) => (b: TickerLine) => a.id === b.id && a.text === b.text && a.breaking === b.breaking;
  const atOnce = before !== undefined && (before.length === 0 || before.some((b) => !items.some(same(b))));
  return { items, source: s.tickerSource, atOnce };
}

/** All a render node is told with a load and with a resync: it stands so at once. */
export function tickerWhole(s: TickerState): Record<string, unknown> {
  return { items: tickerLine(s), source: s.tickerSource, atOnce: true, ...s.tickerLook };
}

/** What the feeds say now. A headline that was left out and is in none any more is forgotten. */
export function takeNews(s: TickerState, news: TickerNews[]): void {
  s.tickerNews = news;
  s.tickerSkipped = s.tickerSkipped.filter((id) => news.some((n) => n.id === id));
}

/** Removes the lines whose TTL has run out at `nowMs`. Returns how many went. */
export function expireTickerItems(s: TickerState, nowMs: number): number {
  const before = s.tickerItems.length;
  s.tickerItems = s.tickerItems.filter((it) => it.expiresAtMs === undefined || it.expiresAtMs > nowMs);
  return before - s.tickerItems.length;
}

/** For a board: the operator's lines, the headlines with those left out, and what of them goes. */
export function tickerView(s: TickerState): Record<string, unknown> {
  const on = new Set(newsOn(s).map((n) => n.id));
  return {
    source: s.tickerSource,
    mine: s.tickerItems.map(({ text, breaking, expiresAtMs }) => ({ text, breaking: breaking === true, endsAtMs: expiresAtMs ?? null })),
    news: s.tickerNews.map((n) => ({ ...n, skipped: s.tickerSkipped.includes(n.id), on: on.has(n.id) })),
    lines: tickerLine(s).length,
    breaking: s.tickerItems.some((i) => i.breaking),
    speed: s.tickerLook.speed ?? null,
    paused: s.tickerLook.paused,
    way: s.tickerLook.way,
  };
}

const Text = z.string().min(1).max(1000);
const TickerStateSchema = z.object({
  tickerSource: z.enum(["manual", "rss", "mixed"]).catch("manual"),
  tickerItems: z
    .array(z.object({ text: Text, language: z.string().optional(), priority: z.number(), ttlSec: z.number().optional(), expiresAtMs: z.number().optional(), breaking: z.boolean().optional() }))
    .max(TICKER_MAX_ITEMS)
    .catch([]),
  tickerNews: z.array(z.object({ id: Text, text: Text, feed: Text, from: Text })).max(500).catch([]),
  tickerSkipped: z.array(Text).max(500).catch([]),
  tickerLook: z.object({ speed: z.number().min(0).max(64).optional(), paused: z.boolean(), way: z.enum(["scroll", "flip"]) }).catch({ paused: false, way: "scroll" }),
});

/** The ticker of a journal; what of it does not read is as a show is written. */
export function tickerOf(journal: Record<string, unknown>): TickerState {
  return TickerStateSchema.parse(journal) as TickerState;
}

/** For the journal: where `tickerOf` reads it. */
export function tickerJournal(s: TickerState): TickerState {
  const { tickerSource, tickerItems, tickerNews, tickerSkipped, tickerLook } = s;
  return { tickerSource, tickerItems, tickerNews, tickerSkipped, tickerLook };
}
