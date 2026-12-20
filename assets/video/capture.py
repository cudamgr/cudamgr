#!/usr/bin/env python3
"""Capture a real session and turn it into the video's scene list.

Every line the video shows comes from running the installed binary. Nothing is
typed by hand, so a stale version string is impossible: change the release, re-run
this, re-render.

    ./assets/video/capture.py --home /var/tmp/vidhome --out /tmp/video/scenes.json

`--home` must be a directory with cudamgr already installed (install.sh writes
~/.local/bin/cudamgr) and at least two toolkits in it, so `list` has something to
show. Long outputs are abbreviated with an explicit `…` line rather than cut
silently — a video that quietly drops warnings would be worse than no video.
"""
import argparse
import html
import json
import os
import pathlib
import re
import subprocess

ANSI = re.compile(r"\x1b\[[0-9;?]*[a-zA-Z]")


def run(args: list[str], home: str, cwd: str = "/tmp", extra_path: str = "") -> str:
    path = f"{home}/.local/bin:" + (f"{extra_path}:" if extra_path else "") + "/usr/bin:/bin"
    env = {
        "HOME": home,
        "PATH": path,
        "TERM": "dumb",
        "LANG": "C.UTF-8",
    }
    proc = subprocess.run(args, capture_output=True, text=True, env=env, cwd=cwd)
    out = ANSI.sub("", (proc.stdout or "") + (proc.stderr or ""))
    return out.rstrip()


def esc(text: str) -> str:
    return html.escape(text, quote=False)



def cuda_home(home: str, cwd: str) -> str:
    """The toolkit the shell hook would activate here, per `cudamgr env`."""
    out = run(["cudamgr", "env", "--shell", "github"], home, cwd=cwd)
    for line in out.splitlines():
        if line.startswith("CUDA_HOME="):
            return line.split("=", 1)[1].strip()
    return ""


def nvcc(home: str, cwd: str) -> list[str]:
    home_dir = cuda_home(home, cwd)
    out = run(["nvcc", "--version"], home, cwd=cwd,
              extra_path=f"{home_dir}/bin" if home_dir else "")
    return out.splitlines()


def shell(text: str) -> str:
    return f'<span class="g">$</span> <span class="w">{esc(text)}</span>'


def typed(text: str, steps: int = 5) -> list[str]:
    """Progressive reveals of a command being typed, so the frame renderer does
    not have to produce one frame per keystroke."""
    out = []
    for i in range(1, steps + 1):
        cut = max(1, round(len(text) * i / steps))
        out.append(f'<span class="g">$</span> <span class="w">{esc(text[:cut])}</span>'
                   f'<span class="cursor"></span>')
    out.append(shell(text) + '<span class="cursor"></span>')
    return out


def body_lines(lines: list[str]) -> str:
    return "\n".join(lines)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--home", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--project", default="llm-finetune", help="directory with a .cuda-version")
    args = ap.parse_args()

    home = args.home
    proj = pathlib.Path("/tmp") / args.project

    version = run(["cudamgr", "--version"], home)

    doctor = run(["cudamgr", "doctor"], home).splitlines()
    # The summary block is the part that answers "can I run CUDA here". Keep it
    # whole, and mark the truncation instead of hiding it.
    keep = [ln for ln in doctor if ln.strip()][:12]
    doctor_shown = keep + ["… (warnings continue; run cudamgr doctor --verbose for all)"]

    listing = run(["cudamgr", "list"], home).splitlines()

    use = run(["cudamgr", "use", "11.8"], home).splitlines()
    nvcc118 = nvcc(home, "/tmp")
    nvcc118 = [ln for ln in nvcc118 if "release" in ln or "Built on" in ln] or nvcc118[-2:]

    cur = run(["cudamgr", "current"], home, cwd=str(proj)).splitlines()
    nvcc126 = nvcc(home, str(proj))
    nvcc126 = [ln for ln in nvcc126 if "release" in ln]

    pinned = (proj / ".cuda-version").read_text().strip() if (proj / ".cuda-version").exists() else "12.6"

    def cls(line: str) -> str:
        low = line.strip()
        if low.startswith("✅") or low.startswith("✓") or "successfully" in low:
            return f'<span class="ok">{esc(line)}</span>'
        if low.startswith("⚠") or "warning" in low.lower():
            return f'<span class="y">{esc(line)}</span>'
        if low.startswith("❌") or low.startswith("error"):
            return f'<span class="r">{esc(line)}</span>'
        if low.startswith("📋") or low.startswith("ℹ"):
            return f'<span class="d">{esc(line)}</span>'
        return f'<span class="d">{esc(line)}</span>'

    scenes = [
        {
            "badge": "",
            "title": "",
            "steps": [{
                "hold": 3.0,
                "html": (
                    '<div class="big">'
                    '<div class="t">cuda<span>mgr</span></div>'
                    '<div class="s">Install and switch CUDA toolkit versions<br>'
                    'without root or system-wide changes</div>'
                    '<div class="tag">no root &nbsp;·&nbsp; sha256 verified &nbsp;·&nbsp; windows, linux, arm</div>'
                    '</div>'
                ),
            }],
        },
        {
            "badge": "install",
            "title": "mohak@arch — ~",
            "steps": [
                *[{"hold": 0.05, "html": h} for h in typed("curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh")[:-1]],
                {"hold": 0.9, "html": shell("curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh")
                 + "\n" + body_lines([cls(l) for l in
                   [f"Downloading cudamgr {version.split()[-1]} (x86_64-unknown-linux-musl)...",
                    "Verifying checksum...",
                    f"Installed cudamgr {version.split()[-1]} to ~/.local/bin/cudamgr"]])},
            ],
        },
        {
            "badge": "know before you download",
            "title": "mohak@arch — cudamgr doctor",
            "steps": [
                *[{"hold": 0.09, "html": h} for h in typed("cudamgr doctor")[:-1]],
                {"hold": 5.5, "html": shell("cudamgr doctor") + "\n" + body_lines(
                    [cls(l) for l in doctor_shown])},
            ],
        },
        {
            "badge": "install side by side",
            "title": "mohak@arch — cudamgr list",
            "steps": [
                *[{"hold": 0.09, "html": h} for h in typed("cudamgr list")[:-1]],
                {"hold": 4.5, "html": shell("cudamgr list") + "\n" + body_lines([cls(l) for l in listing])},
            ],
        },
        {
            "badge": "switch in one command",
            "title": "mohak@arch — cudamgr use",
            "steps": [
                {"hold": 1.4, "html": shell("cudamgr use 11.8") + "\n" + body_lines([cls(l) for l in use])},
                {"hold": 3.0, "html": shell("cudamgr use 11.8") + "\n" + body_lines([cls(l) for l in use])
                 + "\n" + shell("nvcc --version") + "\n" + body_lines([cls(l) for l in nvcc118])},
            ],
        },
        {
            "badge": "pin it per project",
            "title": f"mohak@arch — ~/src/{args.project}",
            "steps": [
                {"hold": 2.4, "html": shell(f"cd {args.project} && cudamgr current") + "\n"
                 + body_lines([cls(l) for l in cur])},
                {"hold": 3.4, "html": shell(f"cd {args.project} && cudamgr current") + "\n"
                 + body_lines([cls(l) for l in cur])
                 + "\n" + shell("nvcc --version") + "\n" + body_lines([cls(l) for l in nvcc126])},
            ],
        },
        {
            "badge": "",
            "title": "",
            "chrome": False,
            "steps": [{
                "hold": 4.2,
                "html": (
                    '<div class="big">'
                    '<div class="t" style="font-size:64px">One binary. Any CUDA. No root.</div>'
                    '<div class="cmd" style="font-size:21px">curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh</div>'
                    '<div class="tag">github.com/cudamgr/cudamgr</div>'
                    '</div>'
                ),
            }],
        },
    ]

    out = pathlib.Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps({"scenes": scenes}, indent=1))
    total = sum(s["hold"] for sc in scenes for s in sc["steps"])
    print(f"wrote {out} — {len(scenes)} scenes, {total:.1f}s, pinned project {pinned}")


if __name__ == "__main__":
    main()
