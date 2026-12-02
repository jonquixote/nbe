#!/usr/bin/env python3
"""Build shows/first_show: the first show package for the deck (2026-12-01).

Everything in it is synthesised here with ffmpeg's lavfi sources (sine and
expression oscillators, noise, gradients, boxes): no samples, no recordings,
nothing copyrighted. It is separate from tests/fixtures/dress_show, which the
dress rehearsal in CI depends on.

  python3 scripts/make-first-show.py [--ffmpeg /path/to/ffmpeg] [--manifest-only]

Sounds are named by purpose (an asset id is its only name in the manifest)
and matched to the show's audio spec: AAC in .m4a, 48 kHz stereo, gained to
the show's integrated loudness target (-16 LUFS) with the true peak at or
under -1.5 dBTP; the measured values are written into each asset's
`loudness`. One sound (the news bed, 60 s) is long enough to test stopping.

Rundown ids follow the A1/B3 convention (block letter, position). Items have
no title field in the manifest; each item's scene carries its name.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "shows", "first_show")
MEDIA = os.path.join(OUT, "media")
RATE = 48000
TARGET_LUFS = -16.0
TRUE_PEAK = -1.5
W, H, FPS = 1920, 1080, 30
# Local-only output targets (2026-12-01), so STOP REC and STOP STREAM stop
# something real at the board: takes go to a temp directory, and the stream
# publishes to a MediaMTX on loopback (.git/nbe-staged/board/mediamtx-rtmp.yml).
# No real endpoint, no stream key, nothing leaves the machine. The url's last
# segment is the MediaMTX path name, not a credential.
RECORD_DIR = "/tmp/nbe-first-show/rec"
STREAM_URL = "rtmp://127.0.0.1:19350/live/first-show"


def run(ff, args):
    subprocess.run([ff, "-hide_banner", "-loglevel", "error", "-y", *args], check=True)


def measure(ff, path):
    """Integrated loudness (LUFS) and true peak (dBTP) by ffmpeg's EBU R128 scanner."""
    p = subprocess.run(
        [ff, "-hide_banner", "-nostats", "-i", path, "-af", "ebur128=peak=true", "-f", "null", "-"],
        capture_output=True, text=True, check=True,
    )
    tail = p.stderr[p.stderr.rfind("Summary:"):]
    mi = re.search(r"I:\s+(-?[\d.]+|-inf) LUFS", tail)
    mp = re.search(r"Peak:\s+(-?[\d.]+|-inf) dBFS", tail)
    if not mi or not mp:
        raise RuntimeError(f"no EBU R128 summary for {path}")
    return float(mi.group(1)), float(mp.group(1))


# Sound designs: (asset id, seconds, aevalsrc expression for one channel, extra filters).
# Expressions use t (seconds); random() gives noise.
SOUNDS = [
    (
        "sting_news_open", 4.0,
        # A bright rising chord over a low hit: open of the news.
        "(0.30*sin(2*PI*220*t)+0.22*sin(2*PI*277.18*t)+0.20*sin(2*PI*329.63*t)+0.16*sin(2*PI*440*t)+0.08*sin(2*PI*659.26*t))"
        "*min(1,t*12)*exp(-0.7*t)+0.6*sin(2*PI*(70-25*t)*t)*exp(-5*t)",
        "lowpass=f=6000",
    ),
    (
        "sting_breaking", 1.8,
        # Two urgent pulses of a tense chord: breaking news.
        "(0.28*sin(2*PI*466.16*t)+0.24*sin(2*PI*622.25*t)+0.18*sin(2*PI*932.33*t)+0.15*sin(2*PI*233.08*t))"
        "*(lt(t,0.35)+gte(t,0.45)*exp(-2.2*(t-0.45)))*(0.8+0.2*sin(2*PI*14*t))*min(1,t*60)",
        "lowpass=f=7000",
    ),
    (
        "bed_news", 60.0,
        # A steady pad with a soft pulse: music under a segment, long enough to stop.
        "(0.18*sin(2*PI*110*t)+0.14*sin(2*PI*164.81*t)+0.12*sin(2*PI*220*t)+0.08*sin(2*PI*329.63*t))*(0.85+0.15*sin(2*PI*0.25*t))"
        "+0.05*sin(2*PI*880*t)*exp(-30*mod(t,0.5))*min(1,t*2)",
        "lowpass=f=5000,afade=t=in:d=1,afade=t=out:st=58:d=2",
    ),
    (
        "whoosh", 1.0,
        # Shaped noise: a transition.
        "(random(0)*2-1)*sin(PI*t/1.0)^2",
        "highpass=f=300,lowpass=f=4000",
    ),
    (
        "hit_soft", 0.8,
        # A low, soft thump: an accent.
        "0.8*sin(2*PI*(110-60*t)*t)*exp(-7*t)*min(1,t*200)",
        "lowpass=f=1200",
    ),
]


def make_sound(ff, sid, secs, expr, filters):
    raw = os.path.join(MEDIA, f"{sid}.raw.wav")
    run(ff, ["-f", "lavfi", "-i", f"aevalsrc='{expr}':s={RATE}:d={secs}:c=stereo", "-af", filters, "-c:a", "pcm_f32le", raw])
    i, tp = measure(ff, raw)
    gain = TARGET_LUFS - i
    # Never past the true-peak ceiling: lower the gain if the peak would cross it.
    if tp + gain > TRUE_PEAK - 0.3:
        gain = TRUE_PEAK - 0.3 - tp
    out = os.path.join(MEDIA, f"{sid}.m4a")
    run(ff, ["-i", raw, "-af", f"volume={gain:.2f}dB", "-ar", str(RATE), "-ac", "2", "-c:a", "aac", "-b:a", "128k", out])
    os.remove(raw)
    mi, mtp = measure(ff, out)
    return {"integratedLufs": round(mi, 1), "truePeakDbtp": round(mtp, 1), "measuredBy": "ffmpeg ebur128 (make-first-show.py)"}


# Pictures: gradients and boxes only (no text: this ffmpeg has no drawtext).
CLIPS = [
    # (asset id, seconds, video source + filter, audio sound id or None)
    ("open_clip", 5, f"gradients=s={W}x{H}:r={FPS}:c0=0x0b2a4a:c1=0x1f6fb2:c2=0x0b2a4a:x0=0:y0=0:x1={W}:y1={H}:speed=0.02,"
     f"drawbox=x='mod(t*600,{W})':y={H//2-40}:w=360:h=80:color=0xffd166@0.9:t=fill", "sting_news_open"),
    ("field_clip", 10, f"gradients=s={W}x{H}:r={FPS}:c0=0x2d3a2e:c1=0x6b8f71:c2=0x8fb996:speed=0.01,"
     f"drawbox=x={W//10}:y='{H//2}+200*sin(t)':w=200:h=120:color=0xf4f1de@0.8:t=fill", None),
    ("close_clip", 5, f"gradients=s={W}x{H}:r={FPS}:c0=0x1d1d2c:c1=0x3a3a5c:speed=0.015,"
     f"drawbox=x=0:y={H-120}:w='min({W},t*500)':h=60:color=0xffd166@0.9:t=fill", None),
]


def make_clip(ff, cid, secs, vf, sound):
    out = os.path.join(MEDIA, f"{cid}.mp4")
    args = ["-f", "lavfi", "-i", f"{vf}", "-t", str(secs)]
    if sound:
        # The sound padded with silence to the clip's length: the clip keeps every frame.
        args += ["-i", os.path.join(MEDIA, f"{sound}.m4a"), "-map", "0:v", "-map", "1:a", "-af", "apad", "-c:a", "aac", "-b:a", "128k", "-ar", str(RATE), "-t", str(secs)]
    args += ["-c:v", "libx264", "-pix_fmt", "yuv420p", "-profile:v", "high", "-g", str(FPS), "-r", str(FPS), "-crf", "32", "-preset", "slow", out]
    run(ff, args)


def make_loop(ff):
    # A seamless one-second loop: a box sweeping across and back (period 30
    # frames; a VRAM loop must fit the loop budget, 32 frames at RGBA8).
    out = os.path.join(MEDIA, "anchor_loop.mp4")
    run(ff, ["-f", "lavfi", "-i", f"color=c=0x23395b:s={W}x{H}:r={FPS}:d=1,"
             f"drawbox=x='{W//2-300}+300*sin(2*PI*t)':y={H//3}:w=600:h=360:color=0x8ea8c3@0.9:t=fill",
             "-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", str(FPS), "-frames:v", "30", out])


def make_slate(ff):
    out = os.path.join(MEDIA, "fallback.png")
    run(ff, ["-f", "lavfi", "-i", f"color=c=0x101820:s={W}x{H}:d=1,drawbox=x=0:y={H//2-8}:w={W}:h=16:color=0xffd166:t=fill", "-frames:v", "1", out])


def manifest(loudness):
    audio = [{"id": sid, "kind": "audio", "source": f"media/{sid}.m4a", "format": "aac", "loudness": loudness[sid]} for sid, *_ in SOUNDS]
    return {
        "manifestVersion": "0.4",
        "network": {"id": "nbe", "name": "News Broadcasting Engine"},
        "show": {
            "id": "first-show",
            "title": "First Show",
            "video": {"width": W, "height": H, "frameRate": FPS, "colorSpace": "rec709", "aspectRatio": "16:9"},
            "audio": {"sampleRate": RATE, "loudnessTargetLufs": TARGET_LUFS, "truePeakDbtp": TRUE_PEAK},
            "fallbackAssetId": "fallback_slate",
            "outputs": {
                "record": {"directory": RECORD_DIR},
                "stream": {"protocol": "rtmp", "url": STREAM_URL},
            },
        },
        "qualityProfile": "reference",
        "assets": [
            {"id": "fallback_slate", "kind": "image", "source": "media/fallback.png", "format": "png"},
            {"id": "open_clip", "kind": "video", "source": "media/open_clip.mp4", "format": "h264", "expectedDurationFrames": 150},
            {"id": "field_clip", "kind": "video", "source": "media/field_clip.mp4", "format": "h264", "expectedDurationFrames": 300},
            {"id": "close_clip", "kind": "video", "source": "media/close_clip.mp4", "format": "h264", "expectedDurationFrames": 150},
            {"id": "anchor_loop", "kind": "video", "source": "media/anchor_loop.mp4", "format": "h264", "expectedDurationFrames": 30,
             "loop": {"periodFrames": 30, "seamless": True, "cachePolicy": "vram"}},
            *audio,
        ],
        "scenes": [
            {"id": "SCN_OPEN", "name": "News open", "elements": [{"id": "open", "kind": "clip", "z": 1, "assetId": "open_clip"}]},
            {"id": "SCN_HEADLINES", "name": "Headlines", "elements": [{"id": "bg", "kind": "graphic", "z": 1, "templateId": "TPL_GENERIC", "fields": {"color": "#1b3a5c"}}]},
            {"id": "SCN_ANCHOR", "name": "Anchor", "elements": [{"id": "loop", "kind": "videoLoop", "z": 1, "assetId": "anchor_loop", "loop": {"periodFrames": 30, "seamless": True}}]},
            {"id": "SCN_FIELD", "name": "Field report", "elements": [{"id": "field", "kind": "clip", "z": 1, "assetId": "field_clip"}]},
            {"id": "SCN_BREAKING", "name": "Breaking", "elements": [{"id": "bg", "kind": "graphic", "z": 1, "templateId": "TPL_GENERIC", "fields": {"color": "#9b1c1c"}}]},
            {"id": "SCN_WEATHER", "name": "Weather", "elements": [{"id": "bg", "kind": "graphic", "z": 1, "templateId": "TPL_GENERIC", "fields": {"color": "#1f6f6b"}}]},
            {"id": "SCN_CLOSE", "name": "Close", "elements": [{"id": "close", "kind": "clip", "z": 1, "assetId": "close_clip"}]},
        ],
        "rundown": {
            "id": "R",
            "title": "First show rundown",
            "items": [
                {"id": "A1", "kind": "sceneRef", "sceneRef": "SCN_OPEN", "durationFrames": 150},
                {"id": "A2", "kind": "sceneRef", "sceneRef": "SCN_HEADLINES"},
                {"id": "A3", "kind": "sceneRef", "sceneRef": "SCN_ANCHOR"},
                {"id": "B1", "kind": "sceneRef", "sceneRef": "SCN_FIELD", "durationFrames": 300},
                {"id": "B2", "kind": "sceneRef", "sceneRef": "SCN_BREAKING"},
                {"id": "B3", "kind": "sceneRef", "sceneRef": "SCN_WEATHER"},
                {"id": "C1", "kind": "sceneRef", "sceneRef": "SCN_CLOSE", "durationFrames": 150},
            ],
        },
        "control": {"bindings": []},
        "templates": [{"id": "TPL_GENERIC", "kind": "generic", "fields": [{"name": "color", "label": "Background colour"}]}],
    }


def write_manifest(loudness):
    with open(os.path.join(OUT, "manifest.json"), "w") as f:
        json.dump(manifest(loudness), f, indent=2)
        f.write("\n")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ffmpeg", default=shutil.which("ffmpeg") or "ffmpeg")
    ap.add_argument("--manifest-only", action="store_true",
                    help="rewrite manifest.json only, keeping the media and the loudness measured when it was made")
    args = ap.parse_args()
    ff = args.ffmpeg
    if args.manifest_only:
        with open(os.path.join(OUT, "manifest.json")) as f:
            old = json.load(f)
        loudness = {a["id"]: a["loudness"] for a in old["assets"] if a["kind"] == "audio"}
        write_manifest(loudness)
        return 0
    if os.path.isdir(MEDIA):
        shutil.rmtree(MEDIA)
    os.makedirs(MEDIA)
    loudness = {sid: make_sound(ff, sid, secs, expr, flt) for sid, secs, expr, flt in SOUNDS}
    for c in CLIPS:
        make_clip(ff, *c)
    make_loop(ff)
    make_slate(ff)
    write_manifest(loudness)
    for sid, l in loudness.items():
        print(f"{sid}: {l['integratedLufs']} LUFS, true peak {l['truePeakDbtp']} dBTP")
    print(f"wrote {OUT}")


if __name__ == "__main__":
    sys.exit(main())
