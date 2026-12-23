# YouTube upload. `cudamgr-launch.mp4`

Everything here is checked against the file and the repo. Upload this, then paste
the URL into the Product Hunt listing's `videoUrl` field (still editable while the
launch is `scheduled`). Nothing else about the video needs deciding.

Product Hunt does not accept a video file: `prepare_launch_asset` stages images
only, and `update_launch.videoUrl` takes a public YouTube link
(`youtube.com/watch?v=`, `youtu.be/`, `youtube.com/shorts/`) or a Loom share link.
Every other host is refused, so the upload below is the step that has to happen on
a machine signed in to that account, not through the API.

Measured, not assumed. `update_launch` in preview mode (nothing changes):
`https://www.youtube.com/watch?v=...` is accepted, and these are refused with
*"is not a video link the website can embed"*: `https://vimeo.com/...` (so the
`assets/video/README.md` claim of YouTube-or-Vimeo was wrong), a direct
`https://download.blender.org/.../BigBuckBunny_320x180.mp4`, and
`https://cudamgr.github.io/cudamgr-launch.mp4`. A file hosted anywhere is not a
video link Product Hunt will embed.

## The file, measured

| Property | Value | Source |
|---|---|---|
| Path | `~/Desktop/cudamgr-launch-vedio/cudamgr-launch.mp4` | the 2026-12-22 render |
| Size | 45,764,373 bytes (43.6 MiB) | `ffprobe` |
| Duration | 55.000 s | `ffprobe` |
| Video | H.264, 1920x1080, 60 fps, ~6.6 Mb/s | `ffprobe` |
| Audio | **none, one stream and it is video** | `ffprobe -show_entries stream=codec_type` |
| Container | MP4, `+faststart` | plays before the download finishes |
| SHA-256, first 16 bytes | `e1650cae518add7079d59c6ab7388ee8` | `sha256sum`, 2026-12-22 09:5x |

That digest is here so the upload can be proven to be this render and not a later
one: run `sha256sum ~/Desktop/cudamgr-launch-vedio/cudamgr-launch.mp4` before
uploading and compare the first 16 bytes.

It is silent, and the film carries every line on screen, so it reads with the
sound off, which is how Product Hunt autoplays it anyway. Two things the film's
own `README.md` says that this file does not: it claims 68 s and a 48 kHz stereo
AAC track, and it lists a `soundtrack.wav` that is not in the folder. A 55 s, one
stream render is what exists. If the soundtrack was meant to be muxed, that is the
thing to redo before uploading, because a silent YouTube upload cannot be given
audio afterwards without a new video ID.

`assets/video/cudamgr-launch.mp4` in this repo is the older 412 KB / 29.63 s
terminal capture from `build.py`, not this film. The 45 MB render stays out of git;
this document is how it gets published.

## Title

Pick one. All are under YouTube's 100-character limit:

| Title | Chars |
|---|---|
| `cudamgr, switch CUDA versions in one command` | 45 |
| `cudamgr, nvm for CUDA: switch toolkit versions in one command` | 62 |
| `Stop breaking CUDA: switch toolkit versions in one command with cudamgr` | 71 |

The first matches the Product Hunt tagline exactly, which is worth more than the
extra keywords.

## Description (copy whole block)

```
cudamgr is a version manager for the CUDA toolkit: install, switch, and keep
several CUDA versions side by side, per project, without root and without writing
anything to /opt/cuda. Downloads are checksum-verified and land in ~/.cudamgr.

Under a minute, silent, no narration: every command and every result is on screen.
It opens on the install that breaks, shows the archive of people it broke for, and
then the same three commands working, including a project switch timed at 0.01 s.

Install:
  curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh

Then:
  cudamgr doctor           # GPU, driver, compiler, disk, permissions
  cudamgr install 12.6     # user-scoped, checksum-verified
  eval "$(cudamgr env)"    # activate in this shell
  cudamgr use 12.6.3       # or make it the default

Put a .cuda-version file in a repo and add `eval "$(cudamgr init)"` to your shell
profile; cd into the project and the right toolkit is selected, the same idea as
.nvmrc.

It also manages cuDNN (cudamgr cudnn install) and can install several toolkit
versions at once, which is the case that breaks: a paper needs 11.8, your current
work needs 12.6, and both want nvcc on PATH.

What it does not do: it does not install GPU drivers, and it is not a replacement
for conda or pip. It manages the toolkit itself, nvcc, headers, libraries, cuDNN.

Platforms: Linux x86_64 and Linux aarch64 (the ARM path is verified under
emulation, if you have a Jetson or a Grace box, we want to hear from you),
Windows x86_64 via the PowerShell installer. macOS is not supported: CUDA dropped
it after 10.2 and NVIDIA publishes no modern toolkit for it.

Code:  https://github.com/cudamgr/cudamgr
Site:  https://cudamgr.github.io/
```

## Tags (comma-separated, 144 chars, the cap is 500)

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
2. Check the embed on the listing itself, not just on YouTube. Product Hunt
   renders it in a lightbox at its own size. The terminal body is 26 px in a
   1920×1080 frame and the footer line is 17 px (`assets/video/build.py`), so the
   footer is what to squint at; the commands are comfortably legible.
3. Do not publish the video before the listing goes live. A public upload with no
   listing wastes the only first impression the video gets.

## What the video shows, in order

Measured from the file at 1920x1080, frames at 3, 12, 24, 29, 34, 45 and 52 s:

1. **0-6 s** `sudo apt install nvidia-cuda-toolkit` failing in a cascade (unmet
   dependencies, driver mismatch, unsupported gcc, "Xorg: fatal server error"), with
   the desktop's own context menu over it: *Undo CUDA Install*. Then
   *18 YEARS. ONE PROBLEM.*
2. **6-21 s** The complaint archive: a globe with complaint pins, real posts on the
   frame, and a counter climbing to **17,886 COMPLAINTS** as the wall of screenshots
   zooms out.
3. **21-29 s** The receipt, then the diagonal tear into `cudamgr`, *nvm for CUDA*.
4. **29-40 s** The tool: `cudamgr install 12.6 --minimal` at 82.5 MB and 3.9 s beside
   `apt` at 5,240 MB and 21m 34s, user space against root.
5. **40-50 s** Per-project switching: `cd ~/pytorch-old`, `.cuda-version` detected,
   CUDA 12.1.1 activated in 0.01 s, `nvcc` reporting release 12.1, with four repos
   pinned to four different CUDA lines on the same screen.
6. **50-55 s** The CTA: the real install one-liner, `cudamgr.github.io`,
   `github.com/cudamgr/cudamgr`, Apache-2.0, Linux and Windows.

Every command in the film exists in this binary, and the finale's install line is
the same string `install.sh` is published at, so the video cannot advertise a
command that does not run.
