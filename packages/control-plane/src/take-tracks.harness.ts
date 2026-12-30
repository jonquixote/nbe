import assert from "node:assert/strict";

/** Test support: what a take's file holds (v0.4.46 row 91). One picture, the
 * whole show's sound, which alone is turned on, and a track for each part of
 * the show, the last of them for guests who come later. `streams` is what
 * `ffprobe -show_streams` says; `guests` the names of the show's own. */
export function assertTakeTracks(streams: Array<Record<string, unknown>>, guests: string[] | null): void {
  const of = (kind: string) => streams.filter((s) => s["codec_type"] === kind);
  const [pictures, sounds] = [of("video"), of("audio")];
  assert.deepEqual(pictures.map((s) => s["codec_name"]), ["h264"], "one picture");
  assert.equal(streams.length, 1 + sounds.length, "and sound, nothing else");
  assert.ok(sounds.every((s) => s["codec_name"] === "aac"), "audio must be AAC frames, never PCM-in-MP4");
  const titles = sounds.map((s) => (s["tags"] as Record<string, string> | undefined)?.["handler_name"]);
  const parts = ["The whole show", "Microphone", "Videos and pages", "Music", "Sounds"];
  assert.deepEqual(titles.slice(0, parts.length), parts);
  if (guests) assert.deepEqual(titles.slice(parts.length), guests);
  else assert.match(titles.at(-1) ?? "", /^(Other guests|Guests)$/);
  const on = sounds.map((s) => (s["disposition"] as Record<string, number> | undefined)?.["default"] === 1);
  assert.deepEqual(on, sounds.map((_, n) => n === 0), "a player plays the whole show");
}
