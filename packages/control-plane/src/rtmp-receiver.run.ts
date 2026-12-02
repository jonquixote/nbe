//! A standalone RTMP receiver on loopback for scripts (2026-12-02): the
//! engine's publisher needs something that answers its dialog for its
//! transport to read "live", and since #267 the operator's views say LIVE only
//! then. ffmpeg's own listener refuses the engine's publisher; this is the
//! dress sink's dialog (rtmp-flv-receiver.ts). Prints one line,
//! `rtmp receiver listening on 127.0.0.1:<port>`, then runs until killed,
//! writing the video it receives to the FLV path given.
//!   npx tsx src/rtmp-receiver.run.ts <out.flv>
import { startFlvReceiver } from "./rtmp-flv-receiver.js";

const out = process.argv[2];
if (!out) {
  console.error("usage: rtmp-receiver.run.ts <out.flv>");
  process.exit(2);
}
const r = await startFlvReceiver(out);
console.log(`rtmp receiver listening on 127.0.0.1:${r.port}`);
const report = () => console.log(`rtmp receiver: ${r.videoMessages()} video message(s)${r.parseError() ? `, parse error: ${r.parseError()}` : ""}`);
process.on("SIGTERM", () => {
  report();
  process.exit(0);
});
setInterval(() => {}, 1 << 30);
