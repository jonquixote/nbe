//! Where a news feed is, and one look at it (SPEC v0.4.46 row 71, §16.7a).
//!
//! A feed's server, and whoever answers for its name, are strangers: neither
//! may send this Mac to look around in its own network. So where a name leads
//! is looked at when the connection is made, and not before it, when it could
//! still become another. An address in this network is asked when the operator
//! gave that address itself.

import { lookup as resolve, type LookupAddress } from "node:dns";
import * as http from "node:http";
import * as https from "node:https";
import { BlockList, isIP, type LookupFunction } from "node:net";
import { pipeline, Writable, type Transform } from "node:stream";
import { createBrotliDecompress, createGunzip, createInflate } from "node:zlib";

export const FEED_BYTES_MOST = 4 << 20;

export class IntoThisNetwork extends Error {}
export class TooLong extends Error {}

export interface Answer {
  status: number;
  headers: Record<string, string | undefined>;
  /** Of an answer that has a feed in it; empty for any other. */
  body: Uint8Array;
}
/** `near`: the operator gave an address of this network. */
export type Reach = (url: string, ask: { near: boolean; signal: AbortSignal; headers: Record<string, string> }) => Promise<Answer>;

/** The ways an answer is packed that are asked for. */
const UNPACK = new Map<string, () => Transform[]>([
  ["", () => []],
  ["identity", () => []],
  ["gzip", () => [createGunzip()]],
  ["x-gzip", () => [createGunzip()]],
  ["deflate", () => [createInflate()]],
  ["br", () => [createBrotliDecompress()]],
]);

/** Addresses that are not out there: this Mac, its network, and what is for nobody. */
const NEAR = new BlockList();
for (const [net, bits] of [["0.0.0.0", 8], ["10.0.0.0", 8], ["100.64.0.0", 10], ["127.0.0.0", 8], ["169.254.0.0", 16], ["172.16.0.0", 12], ["192.0.0.0", 24], ["192.168.0.0", 16], ["198.18.0.0", 15], ["224.0.0.0", 3]] as const) {
  NEAR.addSubnet(net, bits, "ipv4");
}
for (const [net, bits] of [["::", 128], ["::1", 128], ["64:ff9b:1::", 48], ["fc00::", 7], ["fe80::", 10], ["fec0::", 10], ["ff00::", 8]] as const) NEAR.addSubnet(net, bits, "ipv6");

/** An address of version 6 that has one of version 4 in it is that one. */
function within(ip: string): string | null {
  const v6 = new URL(`http://[${ip}]/`).hostname.slice(1, -1);
  const four = (hi: string, lo: string): string => [parseInt(hi, 16) >> 8, parseInt(hi, 16) & 255, parseInt(lo, 16) >> 8, parseInt(lo, 16) & 255].join(".");
  const last = /^(?:::ffff:|::|64:ff9b::)([\da-f]{1,4}):([\da-f]{1,4})$/.exec(v6);
  if (last !== null) return four(last[1]!, last[2]!);
  const first = /^2002:([\da-f]{1,4}):([\da-f]{1,4}):/.exec(v6);
  return first === null ? null : four(first[1]!, first[2]!);
}

export function isNearAddress(ip: string): boolean {
  const plain = ip.replace(/%.*$/, "");
  if (isIP(plain) === 4) return NEAR.check(plain, "ipv4");
  if (isIP(plain) !== 6) return true;
  const four = within(plain);
  return NEAR.check(plain, "ipv6") || (four !== null && NEAR.check(four, "ipv4"));
}

const hostOf = (url: string): string => new URL(url).hostname.replace(/^\[|\]$/g, "").replace(/\.+$/, "").toLowerCase();

/** An address of this Mac or of its network, by what it says itself. */
export function isNear(url: string): boolean {
  const host = hostOf(url);
  if (isIP(host) !== 0) return isNearAddress(host);
  return !host.includes(".") || /\.(localhost|local|internal|home\.arpa|lan)$/.test(host);
}

/** An address of a feed, whole; null for what is none. */
export function feedAddress(typed: string): string | null {
  const t = typed.trim().replace(/^feed:(\/\/)?(?=https?:)/i, "").replace(/^feed:\/\//i, "https://");
  if (t === "" || t.length > 2000 || /\s/.test(t)) return null;
  try {
    const whole = /^[a-z][a-z0-9+.-]*:/i.test(t) && !/^[\w.-]+:\d/.test(t);
    const url = new URL(whole ? t : `https://${t}`);
    // One that this Mac serves to itself has no certificate.
    if (!whole && isNear(url.href)) url.protocol = "http:";
    // A name and a password in it would be shown on the board and kept here.
    if ((url.protocol !== "https:" && url.protocol !== "http:") || url.username !== "" || url.password !== "") return null;
    url.hash = "";
    const host = hostOf(url.href);
    return host.includes(".") || host === "localhost" || isIP(host) !== 0 ? url.href : null;
  } catch {
    return null;
  }
}

/** The names as this Mac knows them, without those that lead into its network. */
export const farOnly: LookupFunction = (host, options, done) => {
  resolve(host, { ...options, all: true }, (e: NodeJS.ErrnoException | null, all: LookupAddress[]) => {
    if (e !== null) return done(e, "", 0);
    const first = all[0];
    if (first === undefined || all.some((a) => isNearAddress(a.address))) return done(new IntoThisNetwork(), "", 0);
    if (options.all === true) return done(null, all);
    done(null, first.address, first.family);
  });
};

export const reach: Reach = (url, { near, signal, headers }) =>
  new Promise((done, failed) => {
    // A number for a name is not looked up, so it is looked at here.
    if (!near && isNear(url)) return failed(new IntoThisNetwork());
    const by = new URL(url).protocol === "https:" ? https : http;
    const asked = by.get(url, {
      signal,
      ...(!near && { lookup: farOnly }),
      headers: {
        accept: "application/rss+xml, application/atom+xml, application/rdf+xml, application/feed+json, application/xml;q=0.9, text/xml;q=0.9, */*;q=0.5",
        "accept-encoding": "gzip, deflate, br",
        "user-agent": "nbe-ticker",
        ...headers,
      },
    });
    asked.on("error", failed);
    asked.on("response", (res) => {
      const said = Object.fromEntries(Object.entries(res.headers).map(([k, v]) => [k, Array.isArray(v) ? v[0] : v]));
      const status = res.statusCode ?? 0;
      if (status < 200 || status > 299) {
        res.destroy();
        return done({ status, headers: said, body: new Uint8Array(0) });
      }
      const packed = String(said["content-encoding"] ?? "").trim().toLowerCase();
      const unpack = UNPACK.get(packed);
      if (unpack === undefined) {
        res.destroy();
        return failed(new Error("packed in a way that was not asked for"));
      }
      const parts: Buffer[] = [];
      let size = 0;
      // As it is when it is whole: a small answer can be packed from a large one.
      const whole = new Writable({
        write(part: Buffer, _, next) {
          size += part.length;
          if (size > FEED_BYTES_MOST) return next(new TooLong());
          parts.push(part);
          next();
        },
      });
      // Whichever of them fails, all are ended: no more is unpacked.
      pipeline([res, ...unpack(), whole], (e) => (e ? failed(e) : done({ status, headers: said, body: Buffer.concat(parts) })));
    });
  });
