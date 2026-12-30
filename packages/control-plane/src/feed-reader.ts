//! The headlines of a news feed (SPEC v0.4.46 row 71, §16.7a): RSS 2.0 and
//! 1.0, Atom and JSON Feed, as the web has them, well made or not.
//!
//! A feed is somebody else's text on this show's air. What is taken of it is
//! its name and one line of plain words for each story: no markup, no address,
//! no marks that turn the direction of what follows, no pictures among the
//! letters. Nothing it declares is expanded or fetched, and it is gone through
//! once, from its beginning to its end, whatever is in it.

/** One story. `id` is the feed's own, else its words: the same story has it again. */
export interface Headline {
  id: string;
  text: string;
}

export interface FeedRead {
  name: string;
  lines: Headline[];
  /** How long the feed says it stays as it is. */
  minutes?: number;
}

/** The first stories of a feed, in the feed's own order. */
export const HEADLINES_MOST = 20;
/** As long as a line of the ticker may be. */
export const HEADLINE_CHARS = 120;
const NAME_CHARS = 40;
/** What a story says of itself is not read further than this. */
const WORDS_MOST = 4000;

export class NoFeed extends Error {}

export function readFeed(text: string): FeedRead {
  const body = text.replace(/^\uFEFF/, "").trimStart();
  const read = body.startsWith("{") ? jsonFeed(body) : xmlFeed(body);
  const lines: Headline[] = [];
  const seen = new Set<string>();
  for (const { id, says } of read.stories) {
    // The first of its fields that has words; the others are not looked at.
    let words = "";
    for (const s of says) if ((words = plain(s)) !== "") break;
    const text = shortened(words, HEADLINE_CHARS);
    if (text === "" || seen.has(text)) continue;
    seen.add(text);
    lines.push({ id: (plain(id) || text).slice(0, 300), text });
    if (lines.length === HEADLINES_MOST) break;
  }
  return { name: shortened(read.name, NAME_CHARS), lines, ...(read.minutes !== undefined && { minutes: read.minutes }) };
}

interface Raw {
  name: string;
  minutes?: number;
  /** `says`: its title, and what stands in for one that has none. */
  stories: Array<{ id: string; says: string[] }>;
}

function jsonFeed(body: string): Raw {
  let v: unknown;
  try {
    v = JSON.parse(body);
  } catch {
    throw new NoFeed();
  }
  const { title, items } = v as { title?: unknown; items?: unknown };
  if (!Array.isArray(items)) throw new NoFeed();
  const word = (x: unknown): string => (typeof x === "string" ? x.slice(0, WORDS_MOST) : "");
  const stories = items.slice(0, 10 * HEADLINES_MOST).flatMap((i: unknown) => {
    if (typeof i !== "object" || i === null) return [];
    const { id, url, title, summary, content_text } = i as Record<string, unknown>;
    return [{ id: String(id ?? url ?? ""), says: [title, summary, content_text].map(word) }];
  });
  return { name: plain(word(title)), stories };
}

const STORY = new Set(["item", "entry"]);
const WHOLE = new Set(["channel", "feed"]);

/** What stands between the tags, as it is read: an element's name, and what it is in. */
function xmlFeed(body: string): Raw {
  const read: Raw = { name: "", stories: [] };
  const open: string[] = [];
  let feed = false;
  let story: Record<string, string> | null = null;
  let words = "";
  const said = (more: string): void => {
    if (words.length < WORDS_MOST) words += more.slice(0, WORDS_MOST);
  };
  const ends = (name: string): void => {
    if (story !== null && STORY.has(name)) {
      const { title, description, summary, content, guid, id, link } = story;
      read.stories.push({ id: guid || id || link || "", says: [title, description, summary, content].filter((w) => w !== undefined) });
      story = null;
      return;
    }
    const inside = open[open.length - 1] ?? "";
    if (story !== null && STORY.has(inside)) story[name] ??= words;
    else if (story === null && WHOLE.has(inside)) {
      if (name === "title") read.name ||= plain(words);
      const n = Number(words.trim());
      if (name === "ttl" && Number.isInteger(n) && n > 0) read.minutes ??= n;
    }
  };

  for (let at = 0; at < body.length && read.stories.length < 10 * HEADLINES_MOST; ) {
    const tag = body.indexOf("<", at);
    if (tag < 0) break;
    // Markup inside a title (Atom's xhtml) is let go of; its words stay.
    if (tag > at) said(entities(body.slice(at, Math.min(tag, at + WORDS_MOST))));
    const past = (end: string, from: number): number => {
      const i = body.indexOf(end, from);
      return i < 0 ? body.length : i + end.length;
    };
    if (body.startsWith("<![CDATA[", tag)) {
      at = past("]]>", tag + 9);
      said(body.slice(tag + 9, Math.min(at - 3, tag + 9 + WORDS_MOST)));
    } else if (body.startsWith("<!--", tag)) at = past("-->", tag + 4);
    else if (body.startsWith("<?", tag)) at = past("?>", tag + 2);
    else if (body.startsWith("<!", tag)) at = declared(body, tag);
    else {
      at = tagEnd(body, tag);
      const name = local(body.slice(tag + 1, Math.min(at, tag + 80)));
      if (body[tag + 1] === "/") {
        // An end without a beginning is none; one that was left open ends here too.
        const i = open.lastIndexOf(name);
        if (i < 0) continue;
        open.length = i;
        ends(name);
        continue;
      }
      if (name === "") continue;
      feed ||= name === "rss" || name === "rdf" || WHOLE.has(name);
      if (!feed) throw new NoFeed();
      if (STORY.has(name)) story = Object.create(null) as Record<string, string>;
      if (body[at - 2] === "/") continue;
      // What it is in counts for its own words alone, not for what is in it.
      if (story === null || STORY.has(open[open.length - 1] ?? "") || STORY.has(name)) words = "";
      if (open.length < 100) open.push(name);
    }
  }
  if (!feed) throw new NoFeed();
  return read;
}

/** Behind the `>` of a tag: one between quotes is not it. */
function tagEnd(body: string, from: number): number {
  let quote = "";
  for (let i = from + 1; i < body.length; i++) {
    const c = body[i]!;
    if (quote !== "") {
      if (c === quote) quote = "";
    } else if (c === '"' || c === "'") quote = c;
    else if (c === ">") return i + 1;
  }
  return body.length;
}

/** Behind a DOCTYPE, with what it declares: nothing of it is used. */
function declared(body: string, from: number): number {
  let depth = 0;
  for (let i = from + 2; i < body.length; i++) {
    const c = body[i];
    if (c === "[") depth += 1;
    else if (c === "]") depth -= 1;
    else if (c === ">" && depth <= 0) return i + 1;
  }
  return body.length;
}

/**
 * `title` of `<title …>`. A name of another vocabulary keeps its prefix
 * (`media:title` is a picture's), but for the two a feed itself may have.
 */
function local(tag: string): string {
  const name = /^\/?([\p{L}_][\p{L}\p{N}_.:-]*)/u.exec(tag)?.[1]?.toLowerCase() ?? "";
  return name.replace(/^(atom|rss|rdf):/, "");
}

/** U+00A0 to U+00FF, by their names in HTML. */
const LATIN = ("nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg plusmn sup2 sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 iquest " +
  "Agrave Aacute Acirc Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash Ugrave Uacute Ucirc Uuml Yacute THORN szlig " +
  "agrave aacute acirc atilde auml aring aelig ccedil egrave eacute ecirc euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave uacute ucirc uuml yacute thorn yuml").split(" ");
const NAMED = new Map<string, string>([
  ...LATIN.map((name, i): [string, string] => [name, String.fromCharCode(0xa0 + i)]),
  ["amp", "&"], ["lt", "<"], ["gt", ">"], ["quot", '"'], ["apos", "'"],
  ["ndash", "–"], ["mdash", "—"], ["hellip", "…"], ["bull", "•"], ["euro", "€"], ["trade", "™"],
  ["lsquo", "‘"], ["rsquo", "’"], ["sbquo", "‚"], ["ldquo", "“"], ["rdquo", "”"], ["bdquo", "„"], ["lsaquo", "‹"], ["rsaquo", "›"],
  ["OElig", "Œ"], ["oelig", "œ"], ["Scaron", "Š"], ["scaron", "š"], ["ensp", " "], ["emsp", " "], ["thinsp", " "],
]);

function entities(s: string): string {
  return s.replace(/&(?:#(\d{1,7})|#[xX]([0-9a-fA-F]{1,6})|(\w{2,8}));/g, (whole, dec?: string, hex?: string, name?: string) => {
    if (name !== undefined) return NAMED.get(name) ?? whole;
    const n = dec !== undefined ? Number(dec) : parseInt(hex!, 16);
    return n > 0 && n <= 0x10ffff && (n < 0xd800 || n > 0xdfff) ? String.fromCodePoint(n) : "";
  });
}

/**
 * One line of plain words. A title is often HTML inside of XML, so its tags
 * and its entities are looked for once more.
 */
export function plain(s: string): string {
  return entities(scriptless(s.slice(0, WORDS_MOST))
    // Letters go on through a change of their look; any other tag parts them.
    .replace(/<\/?(?:a|abbr|b|em|font|i|mark|s|small|span|strong|sub|sup|u)\b[^<>]*>/gi, "").replace(/<\/?[a-z!][^<>]*>/gi, " "))
    .replace(/(?![©®™])\p{Extended_Pictographic}[\uFE0F\u{1F3FB}-\u{1F3FF}]?(?:\u200D\p{Extended_Pictographic}[\uFE0F\u{1F3FB}-\u{1F3FF}]?)*|[\u{1F1E6}-\u{1F1FF}]/gu, " ")
    .replace(/[\u0000-\u001F\u007F-\u009F\u00AD\u200B\u200E\u200F\u2028\u2029\u202A-\u202E\u2060-\u2069\uFEFF\uFFF0-\uFFFF]+/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

/** Without what is between `<script>` or `<style>` and its end; what has no end goes to the last of it. */
function scriptless(s: string): string {
  const [begins, ends] = [/<(?:script|style)\b[^<>]*>/gi, /<\/(?:script|style)\s*>/gi];
  let kept = "";
  for (let at = 0; ; at = ends.lastIndex) {
    begins.lastIndex = at;
    const from = begins.exec(s);
    if (from === null) return kept + s.slice(at);
    kept += `${s.slice(at, from.index)} `;
    ends.lastIndex = begins.lastIndex;
    if (ends.exec(s) === null) return kept;
  }
}

/** Its first words, as many as there is room for. */
export function shortened(s: string, most: number): string {
  const all = Array.from(s);
  if (all.length <= most) return s;
  const cut = all.slice(0, most - 1).join("");
  const word = cut.lastIndexOf(" ");
  return `${(word > most / 2 ? cut.slice(0, word) : cut).replace(/[\s,.;:–—-]+$/, "")}…`;
}

/** The bytes as text: in what they, else their sender, say they are in. */
export function decoded(bytes: Uint8Array, contentType: string | null): string {
  const head = new TextDecoder("latin1").decode(bytes.subarray(0, 200));
  const marked = bytes[0] === 0xfe && bytes[1] === 0xff ? "utf-16be" : bytes[0] === 0xff && bytes[1] === 0xfe ? "utf-16le" : bytes[0] === 0xef && bytes[1] === 0xbb ? "utf-8" : undefined;
  const label = marked ?? /charset=["']?([\w.:-]+)/i.exec(contentType ?? "")?.[1] ?? /^\s*<\?xml[^>]*encoding=["']([\w.:-]+)["']/i.exec(head)?.[1] ?? "utf-8";
  try {
    return new TextDecoder(label).decode(bytes);
  } catch {
    return new TextDecoder().decode(bytes);
  }
}
