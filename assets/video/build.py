#!/usr/bin/env python3
"""Render the launch video from real CLI output.

The gallery cards and this video share one visual language on purpose: same
palette, same font, same window chrome. Anything else looks like two products.

Why a frame renderer instead of a screen recording: a recording has to be
re-shot whenever the output changes, and it shows whatever happened to be in the
terminal (a `cd` typo, a stale version). Here every string comes from a transcript
captured by `capture.py`, so the video cannot claim something the binary does not
print — and re-rendering after a release is one command.

Output: 1920x1080 H.264 MP4, no audio, plus a poster frame. Product Hunt wants a
hosted link (YouTube/Vimeo) for `videoUrl`, so this file gets uploaded rather than
embedded.
"""
import json
import os
import pathlib
import shutil
import subprocess
import sys

OUT = pathlib.Path("/tmp/video")
W, H = 1920, 1080

CSS = """
@page { size: 1920px 1080px; margin: 0; }
html, body { margin:0; padding:0; width:1920px; height:1080px; overflow:hidden; }
body {
  background:#0b1220; color:#e6edf3; position:relative;
  font-family:'JetBrainsMono Nerd Font', 'JetBrains Mono', ui-monospace, monospace;
  -webkit-font-smoothing:antialiased;
}
.top { position:absolute; top:0; left:0; right:0; height:6px; background:#76b900; }
.wrap { padding:52px 90px 0 90px; }
.brand { font-size:44px; font-weight:800; letter-spacing:-.8px; }
.brand span { color:#76b900; }
.sub { color:#8b949e; font-size:19px; margin-top:10px; letter-spacing:.1px; }
.badge {
  position:absolute; top:64px; right:90px; color:#76b900; font-size:16px;
  letter-spacing:2px; text-transform:uppercase; font-weight:600;
}
.win {
  margin-top:34px; background:#0f1620; border:1px solid #21262d; border-radius:16px;
  overflow:hidden; box-shadow:0 30px 90px rgba(0,0,0,.55);
  height:840px; display:flex; flex-direction:column;
}
.bar { height:52px; background:#161b22; border-bottom:1px solid #21262d; display:flex; align-items:center; padding:0 22px; gap:11px; }
.dot { width:15px; height:15px; border-radius:50%; }
.title { flex:1; text-align:center; color:#6e7681; font-size:16px; margin-right:56px; }
pre { margin:0; flex:1; padding:34px 40px; font-size:26px; line-height:1.72; white-space:pre-wrap; font-family:inherit; }
.cursor { display:inline-block; width:13px; height:26px; background:#76b900; vertical-align:-3px; opacity:.9; }
.foot { position:absolute; bottom:22px; left:0; right:0; text-align:center; color:#4d5566; font-size:17px; }
.g { color:#76b900; } .d { color:#8b949e; } .w { color:#e6edf3; } .y { color:#e3b341; }
.b { color:#58a6ff; } .r { color:#f85149; } .ok { color:#7ee787; } .dim2 { color:#5b6472; }

/* full-bleed title and end cards */
.big { position:absolute; inset:0; display:flex; flex-direction:column;
       align-items:center; justify-content:center; text-align:center; }
.big .t { font-size:104px; font-weight:800; letter-spacing:-2px; }
.big .t span { color:#76b900; }
.big .s { font-size:34px; color:#8b949e; margin-top:26px; line-height:1.5; }
.big .cmd { margin-top:54px; font-size:26px; color:#e6edf3; background:#0f1620;
            border:1px solid #21262d; border-radius:12px; padding:20px 30px; }
.big .tag { margin-top:46px; font-size:22px; color:#76b900; letter-spacing:1.6px; text-transform:uppercase; }
"""


def frame_html(body: str, badge: str = "", title: str = "", chrome: bool = True) -> str:
    """One frame. `chrome=False` is for the full-bleed title and end cards."""
    if chrome:
        inner = (
            f'<div class="brand">cuda<span>mgr</span></div>'
            f'<div class="sub">cross-platform CUDA version manager &middot; Rust &middot; Apache-2.0</div>'
            f'<div class="badge">{badge}</div>'
            f'<div class="win"><div class="bar">'
            f'<div class="dot" style="background:#ff5f56"></div>'
            f'<div class="dot" style="background:#ffbd2e"></div>'
            f'<div class="dot" style="background:#27c93f"></div>'
            f'<div class="title">{title}</div></div>'
            f'<pre>{body}</pre></div>'
            f'<div class="foot">github.com/cudamgr/cudamgr</div>'
        )
        inner = f'<div class="wrap">{inner}</div>'
    else:
        inner = body
    return (
        '<!doctype html><html><head><meta charset="utf-8">'
        f'<style>{CSS}</style></head><body><div class="top"></div>{inner}</body></html>'
    )


def render(html: str, path: pathlib.Path) -> None:
    src = path.with_suffix(".html")
    src.write_text(html)
    subprocess.run(
        [
            "chromium", "--headless", "--disable-gpu", "--no-sandbox",
            "--hide-scrollbars", "--force-device-scale-factor=1",
            f"--window-size={W},{H}", f"--screenshot={path}", src.as_uri(),
        ],
        check=True,
        capture_output=True,
    )


def main() -> None:
    data_path = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "/tmp/scenes.json")
    # Refuse to delete our own input: OUT is wiped on every run, and putting the
    # scenes file inside it made the first crash lose the capture.
    if OUT in data_path.parents:
        raise SystemExit(f"scenes file {data_path} is inside {OUT}, which this script deletes")
    scenes = json.loads(data_path.read_text())["scenes"]
    if OUT.exists():
        shutil.rmtree(OUT)
    OUT.mkdir(parents=True)

    # Each scene is a list of steps; a step is everything visible at once plus how
    # long it holds. The concat demuxer silently flattened these durations on the
    # first attempt (a 22.9s plan became 19.7s and every hold collapsed), so the
    # frames are duplicated into a fixed 30 fps sequence instead. Timing then
    # cannot drift from the plan.
    fps = 30
    seq = OUT / "seq"
    seq.mkdir()
    states: list[pathlib.Path] = []
    n = 0
    for scene in scenes:
        for step in scene["steps"]:
            n += 1
            path = OUT / f"state{n:04d}.png"
            render(frame_html(step["html"], scene.get("badge", ""), scene.get("title", ""),
                              chrome=scene.get("chrome", True)), path)
            states.append(path)

    plan = []
    idx = 0
    for scene in scenes:
        for step in scene["steps"]:
            plan.append((states[idx], float(step["hold"])))
            idx += 1

    slot = 1
    for path, hold in plan:
        for _ in range(max(1, round(hold * fps))):
            os.link(path, seq / f"f{slot:05d}.png")
            slot += 1

    out = OUT / "cudamgr-launch.mp4"
    subprocess.run(
        [
            "ffmpeg", "-y", "-loglevel", "error",
            "-framerate", str(fps), "-i", str(seq / "f%05d.png"),
            "-pix_fmt", "yuv420p", "-c:v", "libx264", "-preset", "slow", "-crf", "18",
            "-movflags", "+faststart", str(out),
        ],
        check=True,
    )
    frames = slot - 1
    shutil.copy(states[0], OUT / "poster.png")
    probe = subprocess.run(
        ["ffprobe", "-v", "error", "-show_entries", "format=duration,size",
         "-of", "json", str(out)],
        capture_output=True, text=True, check=True,
    )
    meta = json.loads(probe.stdout)["format"]
    print(f"rendered {out} — {float(meta['duration']):.1f}s, "
          f"{int(meta['size'])/1e6:.1f} MB, {frames} frames at {fps} fps")


if __name__ == "__main__":
    main()
