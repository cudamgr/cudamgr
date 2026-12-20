# YouTube upload — `cudamgr-launch.mp4`

Everything here is checked against the file and the repo. Upload this, then paste
the URL into the Product Hunt listing's `videoUrl` field (still editable while the
launch is `scheduled`). Nothing else about the video needs deciding.

## The file, measured

| Property | Value | Source |
|---|---|---|
| Path | `assets/video/cudamgr-launch.mp4` | — |
| Size | 421,376 bytes (412 KB) | `ffprobe` |
| Duration | 29.63 s | `ffprobe` |
| Video | H.264, 1920×1080, 30 fps | `ffprobe` |
| **Audio** | **none — the file has no audio stream** | `ffprobe` lists video only |

It is silent on purpose. Every command and every result is burned into the frame,
so it reads with the sound off — which is how Product Hunt autoplays it anyway,
and why there are no chapters: a 30-second clip cannot carry three 10-second
chapters. If you want sound on YouTube, add a licensed track you actually hold
rights to; do not add music you cannot license, because a copyright claim mutes
the video on the day it matters.

## Title

Pick one. All are under YouTube's 100-character limit:

| Title | Chars |
|---|---|
| `cudamgr — switch CUDA versions in one command` | 45 |
| `cudamgr — nvm for CUDA: switch toolkit versions in one command` | 62 |
| `Stop breaking CUDA: switch toolkit versions in one command with cudamgr` | 71 |

The first matches the Product Hunt tagline exactly, which is worth more than the
extra keywords.

## Description (copy whole block)

```
cudamgr is a version manager for the CUDA toolkit: install, switch, and keep
several CUDA versions side by side, per project, without root and without writing
anything to /opt/cuda. Downloads are checksum-verified and land in ~/.cudamgr.

This is 30 seconds of the real tool. No narration — every command and result is on
screen, exactly as printed.

Install:
  curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh

Then:
  cudamgr doctor           # GPU, driver, compiler, disk, permissions
  cudamgr install 12.6     # user-scoped, checksum-verified
  eval "$(cudamgr env)"    # activate in this shell
  cudamgr use 12.6.3       # or make it the default

Put a .cuda-version file in a repo and add `eval "$(cudamgr init)"` to your shell
profile; cd into the project and the right toolkit is selected — the same idea as
.nvmrc.

It also manages cuDNN (cudamgr cudnn install) and can install several toolkit
versions at once, which is the case that breaks: a paper needs 11.8, your current
work needs 12.6, and both want nvcc on PATH.

What it does not do: it does not install GPU drivers, and it is not a replacement
for conda or pip. It manages the toolkit itself — nvcc, headers, libraries, cuDNN.

Platforms: Linux x86_64 and Linux aarch64 (the ARM path is verified under
emulation — if you have a Jetson or a Grace box, we want to hear from you),
Windows x86_64 via the PowerShell installer. macOS is not supported: CUDA dropped
it after 10.2 and NVIDIA publishes no modern toolkit for it.

Code:  https://github.com/cudamgr/cudamgr
Site:  https://cudamgr.github.io/
```

## Tags (comma-separated, 144 chars — the cap is 500)

```
cuda, cuda toolkit, nvidia, nvcc, cudnn, cuda version manager, nvm for cuda,
gpu, jetson, machine learning, developer tools, command line, linux
```

## Settings

| Field | Value | Why |
|---|---|---|
| Visibility | Public (or Unlisted until 13:31 IST, then flip) | Product Hunt embeds it; an unlisted link still plays |
| Audience | **Not** made for kids | Required declaration |
| Category | Science & Technology | Closest to a developer tooling video |
| Thumbnail | `assets/video/poster.png` (1920×1080, 68 KB) | Meets the 1280×720 minimum and the 2 MB cap; same 16:9, so no letterboxing. Custom thumbnails need your channel phone-verified |
| Playlist | none | One video; a playlist adds a click for nothing |
| Comments | on | Launch-day questions land here as well as on the listing |

## After the upload

1. Set `videoUrl` on listing `1371497`.
2. Check the embed on the listing itself, not just on YouTube — Product Hunt
   renders it in a lightbox at its own size. The terminal body is 26 px in a
   1920×1080 frame and the footer line is 17 px (`assets/video/build.py`), so the
   footer is what to squint at; the commands are comfortably legible.
3. Do not publish the video before the listing goes live. A public upload with no
   listing wastes the only first impression the video gets.

## What the video shows, in order

Real output, captured by `assets/video/capture.py` on this machine:

1. `cudamgr --version`, `cudamgr list` — two versions installed, one selected.
2. `cudamgr doctor` — first twelve non-empty lines: Arch, the GTX 1650 at compute
   7.5, driver 620.85.02 supporting up to CUDA 13.5, and the two genuine warnings
   (glibc 2.44 cannot parse CUDA 12 headers; GCC 16 is past what CUDA 12 accepts).
   The tail is elided with `… (warnings continue; run cudamgr doctor --verbose for
   all)` rather than cut silently.
3. `cudamgr install 12.6 --minimal -y` — six archives, checksums verified.
4. `eval "$(cudamgr env)"` then `nvcc --version` — 12.6.85 on PATH.
