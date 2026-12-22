# Launch video

`cudamgr-launch.mp4`, 1920×1080, 30 fps, 29.6 s, no audio, ~0.4 MB.

Product Hunt's `videoUrl` wants a hosted link, so this file gets uploaded, not
embedded. Measured against the listing on 2026-12-22 with `update_launch` in
preview mode, which changes nothing: a YouTube watch link is accepted, while
Vimeo, a direct `.mp4` URL on any host, and a GitHub Pages path are all refused
with "is not a video link the website can embed". YouTube is the host that works.
The poster frame is `poster.png`.

## Rebuilding it

Two scripts, in this order:

```sh
# 1. capture a real session into a scene list
./assets/video/capture.py --home /var/tmp/vidhome --out /var/tmp/scenes.json

# 2. render frames + encode
./assets/video/build.py /var/tmp/scenes.json     # -> /tmp/video/cudamgr-launch.mp4
```

`--home` needs cudamgr installed at `~/.local/bin/cudamgr` and at least two
toolkits, so `list` has something to show:

```sh
export HOME=/var/tmp/vidhome
curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh
export PATH="$HOME/.local/bin:$PATH"
cudamgr install 11.8 --minimal -y
cudamgr install 12.6 --minimal -y
mkdir -p /tmp/llm-finetune && echo 12.6 > /tmp/llm-finetune/.cuda-version
```

## Why it is generated rather than screen-recorded

Every line on screen is produced by running the installed binary. Nothing is
typed by hand into a transcript, so the video cannot claim output the tool does
not print, and re-rendering after a release is one command instead of a re-shoot.
That property paid for itself immediately: the first render showed
`Admin: user, no sudo` on a machine whose user is in `wheel`, because the
capture runs under `env -i` and the binary keyed its group lookup off `$USER`.
The video was right and the code was wrong, fixed in `0.6.1`, and the test for it
is `username_prefers_the_environment_then_passwd`.

## How the timing works

`build.py` renders one PNG per *state*, then hard-links each into a fixed 30 fps
sequence for as many frames as its `hold` says, and encodes the sequence. The
first attempt used ffmpeg's concat demuxer with per-file `duration`; it silently
flattened every hold (a 22.9 s plan became 19.7 s and the middle of the video sat
on a half-typed command). Timing now cannot drift from the plan.

Long output is abbreviated with a visible `… (warnings continue; run cudamgr
doctor --verbose for all)` line rather than cut silently.

## What the video says

1. Title. *Install and switch CUDA toolkit versions without root*
2. The one-liner, then `Installed cudamgr 0.6.1`
3. `cudamgr doctor`, driver 620.85.02 supports up to 13.5, real warnings included
4. `cudamgr list`, two toolkits side by side plus `/opt/cuda`
5. `cudamgr use 11.8` → `nvcc --version` reports 11.8
6. `cd llm-finetune` → `cudamgr current` reports the pin → `nvcc` reports 12.6 in the same shell
7. *One binary. Any CUDA. No root.* + the install command

Captions are not burned in, every asset is a terminal window whose text is
already the message, and burned-in subtitles would fight the gallery cards. If a
version with audio is ever made, add real captions then; do not autoplay silence
with a music bed instead.
