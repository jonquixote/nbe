#!/usr/bin/env python3
"""Build shows/live_show: the show package the operator runs (2026-12-18).

The first package that carries every MVP element of SPEC section 20 at once:
the camera, a WHIP guest, a web page, three clips, a background loop, an alpha
logo loop as the bug, a lower third (headline and name), a breaking banner, a
manual ticker, a clock, and the soundboard. It reuses shows/first_show's synthesised
media (clips, loop, sounds, slate: nothing recorded, nothing copyrighted) and
tests/fixtures/overlay_show's Amiri font (SIL OFL, its licence copied
alongside), and synthesises one new asset here: the logo loop, a ProRes 4444
clip with an alpha plane.

  python3 scripts/make-live-show.py [--ffmpeg /path/to/ffmpeg] [--manifest-only]

Names are placeholders. Which sounds and rundown items belong on the show,
and what they are called, is the operator's call; this package is the
working set until then.

Outputs stay on this Mac: takes go to `recordings/` inside the package
(resolved against the package root, SPEC section 9.3.2; git-ignored), and
the stream publishes to the launcher's MediaMTX on loopback.
"""

import argparse
import json
import os
import shutil
import subprocess

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "shows", "live_show")
MEDIA = os.path.join(OUT, "media")
FIRST = os.path.join(ROOT, "shows", "first_show")
FONT_SRC = os.path.join(ROOT, "tests", "fixtures", "overlay_show", "media")
W, H, FPS = 1920, 1080, 30
# The logo loop: one second, seamless. Drawn small and padded onto a
# transparent full frame: preflight holds every video asset to the house
# format, so the bug sits in its corner of a 1920x1080 alpha clip.
LOGO_W, LOGO_H, LOGO_FRAMES = 320, 180, 30
LOGO_X, LOGO_Y = W - LOGO_W - 40, 30
RECORD_DIR = "recordings"
# The launcher's MediaMTX path: what the board plays and WHEP serves.
STREAM_URL = "rtmp://127.0.0.1:19350/live/first-show"

COPIED = [
    "fallback.png", "open_clip.mp4", "field_clip.mp4", "close_clip.mp4", "anchor_loop.mp4",
    "sting_news_open.m4a", "sting_breaking.m4a", "bed_news.m4a", "whoosh.m4a", "hit_soft.m4a",
]
SOUNDS = ["sting_news_open", "sting_breaking", "bed_news", "whoosh", "hit_soft"]


def run(ff, args):
    subprocess.run([ff, "-hide_banner", "-loglevel", "error", "-y", *args], check=True)


def make_logo_loop(ff):
    """A one-second seamless loop with alpha: a gold disc with a ring that
    breathes, top right on a transparent full frame (ProRes 4444)."""
    out = os.path.join(MEDIA, "logo_loop.mov")
    cx, cy, r = LOGO_W // 2, LOGO_H // 2, LOGO_H // 2 - 8
    # Alpha: inside the disc opaque; a ring whose radius follows sin(2*pi*t).
    alpha = (
        f"if(lte(hypot(X-{cx},Y-{cy}),{r - 22}),255,"
        f"if(lte(abs(hypot(X-{cx},Y-{cy})-({r - 10}+6*sin(2*PI*T))),3),255,0))"
    )
    vf = (
        f"color=c=0xffd166:s={LOGO_W}x{LOGO_H}:r={FPS}:d=1,format=rgba,"
        f"geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='{alpha}',"
        f"pad={W}:{H}:{LOGO_X}:{LOGO_Y}:color=black@0"
    )
    run(ff, ["-f", "lavfi", "-i", vf, "-frames:v", str(LOGO_FRAMES),
             "-c:v", "prores_ks", "-profile:v", "4444", "-pix_fmt", "yuva444p10le", out])


def first_show_loudness():
    m = json.load(open(os.path.join(FIRST, "manifest.json")))
    return {a["id"]: a["loudness"] for a in m["assets"] if a.get("kind") == "audio"}


def manifest(loudness):
    font = ["amiri"]
    assets = [
        {"id": "fallback_slate", "kind": "image", "source": "media/fallback.png", "format": "png"},
        {"id": "open_clip", "kind": "video", "source": "media/open_clip.mp4", "format": "h264", "expectedDurationFrames": 150},
        {"id": "field_clip", "kind": "video", "source": "media/field_clip.mp4", "format": "h264", "expectedDurationFrames": 300},
        {"id": "close_clip", "kind": "video", "source": "media/close_clip.mp4", "format": "h264", "expectedDurationFrames": 150},
        {"id": "anchor_loop", "kind": "video", "source": "media/anchor_loop.mp4", "format": "h264",
         "expectedDurationFrames": 30, "loop": {"periodFrames": 30, "seamless": True, "cachePolicy": "vram"}},
        {"id": "logo_loop", "kind": "alphaVideo", "source": "media/logo_loop.mov", "format": "prores4444",
         "expectedDurationFrames": LOGO_FRAMES, "loop": {"periodFrames": LOGO_FRAMES, "seamless": True, "cachePolicy": "vram"}},
        {"id": "amiri", "kind": "font", "source": "media/Amiri-Regular.ttf"},
    ] + [
        {"id": s, "kind": "audio", "source": f"media/{s}.m4a", "format": "aac", "loudness": loudness[s]}
        for s in SOUNDS
    ]
    loop = {"periodFrames": 30, "seamless": True}
    bg = {"id": "bg", "kind": "videoLoop", "z": 0, "assetId": "anchor_loop", "loop": loop}
    scenes = [
        {"id": "SCN_OPEN", "name": "Open", "elements": [{"id": "open", "kind": "clip", "z": 1, "assetId": "open_clip"}]},
        {"id": "SCN_HOST", "name": "Host camera", "elements": [{"id": "cam", "kind": "camera", "z": 1, "cameraId": "main"}]},
        {"id": "SCN_TWO_SHOT", "name": "Host and guest", "elements": [
            bg,
            {"id": "cam", "kind": "camera", "z": 1, "cameraId": "main", "transform": {"x": 0.03, "y": 0.2, "w": 0.46, "h": 0.46}},
            {"id": "guest", "kind": "guest", "z": 2, "guestId": "g1", "transform": {"x": 0.51, "y": 0.2, "w": 0.46, "h": 0.46}},
        ]},
        {"id": "SCN_GUEST", "name": "Guest", "elements": [{"id": "guest", "kind": "guest", "z": 1, "guestId": "g1"}]},
        {"id": "SCN_FIELD", "name": "Field report", "elements": [{"id": "field", "kind": "clip", "z": 1, "assetId": "field_clip"}]},
        {"id": "SCN_HOLD", "name": "Holding loop", "elements": [bg]},
        # v0.4.46 row 28: a news site, a streamed clip, a page a guest asks
        # to show, over the whole frame. Its address is typed on the board.
        {"id": "SCN_WEB", "name": "Web page", "elements": [{"id": "page", "kind": "browser", "z": 1, "browserId": "web"}]},
        {"id": "SCN_CLOSE", "name": "Close", "elements": [{"id": "close", "kind": "clip", "z": 1, "assetId": "close_clip"}]},
        # Not in the rundown: where each runtime graphic sits and how it looks.
        # A `graphic.show` or `breaking.show` names a template and its text;
        # the engine draws it in the first declared element that names the
        # template (its box, colour and backing), else a bare default band.
        {"id": "SCN_GFX_LAYOUT", "name": "Graphics layout", "elements": [
            {"id": "lt_name_box", "kind": "graphic", "z": 50, "templateId": "tpl_name",
             "fields": {"color": "#ffffff", "backingColor": "#0b2a4a", "backingOpacity": 0.92, "backingPadding": 24},
             "transform": {"x": 0.06, "y": 0.7, "w": 0.42, "h": 0.16}},
            {"id": "lt_headline_box", "kind": "graphic", "z": 50, "templateId": "tpl_lower_third",
             "fields": {"color": "#ffffff", "backingColor": "#0b2a4a", "backingOpacity": 0.92, "backingPadding": 24},
             "transform": {"x": 0.06, "y": 0.7, "w": 0.88, "h": 0.18}},
            {"id": "banner_box", "kind": "graphic", "z": 60, "templateId": "tpl_banner",
             "fields": {"color": "#ffffff", "backingColor": "#b3261e", "backingOpacity": 1.0, "backingPadding": 28},
             "transform": {"x": 0.0, "y": 0.7, "w": 1.0, "h": 0.18}},
        ]},
    ]
    text = {"direction": "auto"}
    templates = [
        {"id": "tpl_lower_third", "kind": "lowerThirdHeadline", "fontAssetIds": font, "fields": [
            {"name": "headline", "label": "Headline", "maxLength": 120, **text},
            {"name": "subhead", "label": "Subhead", "maxLength": 160, **text}]},
        {"id": "tpl_name", "kind": "lowerThirdName", "fontAssetIds": font, "fields": [
            {"name": "name", "label": "Name", "maxLength": 80, **text},
            {"name": "role", "label": "Role / location", "maxLength": 120, **text}]},
        {"id": "tpl_banner", "kind": "breakingBanner", "fontAssetIds": font, "fields": [
            {"name": "headline", "label": "Headline", "maxLength": 120, **text},
            {"name": "subhead", "label": "Subhead", "maxLength": 160, **text}]},
        {"id": "tpl_ticker", "kind": "ticker", "fontAssetIds": font, "fields": [
            {"name": "text", "label": "Item text", "maxLength": 120, **text}]},
    ]
    overlays = [
        {"id": "ol_logo", "elements": [{"id": "logo_bug", "kind": "videoLoop", "z": 1, "assetId": "logo_loop",
                                        "loop": {"periodFrames": LOGO_FRAMES, "seamless": True}}]},
        {"id": "ol_ticker", "elements": [{"id": "ticker", "kind": "ticker", "z": 1, "templateId": "tpl_ticker",
                                          "fields": {"text": "Welcome to the show", "color": "#c0392b",
                                                     "backingColor": "#101820", "backingOpacity": 0.85},
                                          "transform": {"x": 0.0, "y": 0.925, "w": 1.0, "h": 0.075}}]},
        {"id": "ol_clock", "elements": [{"id": "clock", "kind": "clock", "z": 1,
                                         "fields": {"color": "#ffffff", "backingColor": "#101820", "backingOpacity": 0.7},
                                         "transform": {"x": 0.03, "y": 0.03, "w": 0.1, "h": 0.06},
                                         "clock": {"mode": "wall", "format": "HH:mm", "blinkColon": True}}]},
    ]
    items = [
        ("A1", "SCN_OPEN", 150), ("A2", "SCN_HOST", None), ("A3", "SCN_TWO_SHOT", None),
        ("B1", "SCN_GUEST", None), ("B2", "SCN_FIELD", 300), ("B3", "SCN_HOLD", None),
        ("B4", "SCN_WEB", None),
        ("C1", "SCN_HOST", None), ("C2", "SCN_CLOSE", 150),
    ]
    rundown = {"id": "R", "title": "Live show rundown", "items": [
        {"id": i, "kind": "sceneRef", "sceneRef": s, **({"durationFrames": d} if d else {})} for i, s, d in items
    ]}
    return {
        "manifestVersion": "0.4",
        "network": {"id": "nbe", "name": "News Broadcasting Engine"},
        "show": {
            "id": "live-show",
            "title": "Live Show",
            "video": {"width": W, "height": H, "frameRate": FPS, "colorSpace": "rec709", "aspectRatio": "16:9"},
            "audio": {"sampleRate": 48000, "loudnessTargetLufs": -16.0, "truePeakDbtp": -1.5},
            "fallbackAssetId": "fallback_slate",
            "outputs": {"record": {"directory": RECORD_DIR}, "stream": {"protocol": "rtmp", "url": STREAM_URL}},
        },
        "qualityProfile": "reference",
        "assets": assets,
        "templates": templates,
        "scenes": scenes,
        "overlays": overlays,
        "transitions": [
            {"id": "mix", "kind": "mix", "durationFrames": 15},
            {"id": "wipe", "kind": "wipe", "durationFrames": 20},
            # v0.4.46 row 18: the host's camera moves from the whole frame
            # into the two-shot's box, and the guest fades in beside it.
            {"id": "move", "kind": "move", "durationFrames": 20},
            # v0.4.46 row 20: the next scene pushes the one on air out of
            # the frame; or the show goes through black between two.
            {"id": "slide", "kind": "slide", "durationFrames": 20},
            {"id": "dip", "kind": "dip", "durationFrames": 30},
        ],
        "rundown": rundown,
        "control": {"bindings": []},
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ffmpeg", default=shutil.which("ffmpeg") or "ffmpeg")
    ap.add_argument("--manifest-only", action="store_true")
    a = ap.parse_args()
    os.makedirs(MEDIA, exist_ok=True)
    if not a.manifest_only:
        for f in COPIED:
            shutil.copyfile(os.path.join(FIRST, "media", f), os.path.join(MEDIA, f))
        for f in ["Amiri-Regular.ttf", "Amiri-OFL.txt"]:
            shutil.copyfile(os.path.join(FONT_SRC, f), os.path.join(MEDIA, f))
        make_logo_loop(a.ffmpeg)
    with open(os.path.join(OUT, "manifest.json"), "w") as f:
        json.dump(manifest(first_show_loudness()), f, indent=2, ensure_ascii=False)
        f.write("\n")
    print(f"wrote {OUT}")


if __name__ == "__main__":
    main()
