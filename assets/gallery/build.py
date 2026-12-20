#!/usr/bin/env python3
"""Render CudaMgr Product Hunt gallery cards (1270x760) from real CLI output."""
import pathlib
import subprocess

OUT = pathlib.Path("/tmp/cards")
OUT.mkdir(parents=True, exist_ok=True)

CSS = """
@page { size: 1270px 760px; margin: 0; }
html, body { margin:0; padding:0; width:1270px; height:760px; overflow:hidden; }
body {
  background:#0b1220; color:#e6edf3; position:relative;
  font-family:'JetBrainsMono Nerd Font', 'JetBrains Mono', ui-monospace, monospace;
  -webkit-font-smoothing:antialiased;
}
.top { position:absolute; top:0; left:0; right:0; height:4px; background:#76b900; }
.wrap { padding:36px 60px 0 60px; }
.brand { font-size:32px; font-weight:800; letter-spacing:-.6px; }
.brand span { color:#76b900; }
.sub { color:#8b949e; font-size:14.5px; margin-top:7px; letter-spacing:.1px; }
.badge {
  position:absolute; top:48px; right:60px; color:#76b900; font-size:12.5px;
  letter-spacing:1.6px; text-transform:uppercase; font-weight:600;
}
.win {
  margin-top:24px; background:#0f1620; border:1px solid #21262d; border-radius:12px;
  overflow:hidden; box-shadow:0 24px 70px rgba(0,0,0,.5);
  height:596px; display:flex; flex-direction:column;
}
.bar { height:38px; background:#161b22; border-bottom:1px solid #21262d; display:flex; align-items:center; padding:0 16px; gap:8px; }
.dot { width:11px; height:11px; border-radius:50%; }
.title { flex:1; text-align:center; color:#6e7681; font-size:12px; margin-right:40px; }
pre { margin:0; flex:1; padding:22px 26px; font-size:16px; line-height:1.78; white-space:pre; font-family:inherit; }
.emoji { font-family:'Noto Color Emoji', emoji, sans-serif; font-size:15px; }
.cursor { display:inline-block; width:9px; height:18px; background:#76b900; vertical-align:-2px; opacity:.85; }
.foot { position:absolute; bottom:15px; left:0; right:0; text-align:center; color:#4d5566; font-size:12.5px; }
.g { color:#76b900; } .d { color:#8b949e; } .w { color:#e6edf3; } .y { color:#e3b341; }
.b { color:#58a6ff; } .r { color:#f85149; } .ok { color:#7ee787; } .dim2 { color:#5b6472; }
"""


def _emoji(body: str) -> str:
    import re
    return re.sub(r"@@EMOJI:(.+?)@@", r'<span class="emoji">\1</span>', body)


def card(name: str, badge: str, title: str, body: str) -> None:
    body = _emoji(body)
    html = f"""<!doctype html>
<html><head><meta charset="utf-8"><style>{CSS}</style></head>
<body>
<div class="top"></div>
<div class="wrap">
  <div class="brand">cuda<span>mgr</span></div>
  <div class="sub">cross-platform CUDA version manager &middot; Rust &middot; Apache-2.0</div>
  <div class="badge">{badge}</div>
  <div class="win">
    <div class="bar">
      <div class="dot" style="background:#ff5f56"></div>
      <div class="dot" style="background:#ffbd2e"></div>
      <div class="dot" style="background:#27c93f"></div>
      <div class="title">{title}</div>
    </div>
<pre>{body}</pre>
  </div>
</div>
<div class="foot">github.com/cudamgr/cudamgr</div>
</body></html>"""
    html_path = OUT / f"{name}.html"
    html_path.write_text(html)
    subprocess.run(
        [
            "chromium", "--headless", "--disable-gpu", "--no-sandbox",
            "--hide-scrollbars", "--force-device-scale-factor=1",
            "--window-size=1270,760", f"--screenshot={OUT / (name + '.png')}",
            html_path.as_uri(),
        ],
        check=True,
        capture_output=True,
    )
    print("rendered", OUT / f"{name}.png")


SWITCH = """<span class="g">$</span> <span class="w">cudamgr list</span>
<span class="d">Installed CUDA versions</span>
<span class="dim2">──────────────────────────</span>
  <span class="y">12.6.3</span>  <span class="d">~/.cudamgr/versions/12.6.3  <span class="ok">(active)</span></span>
  <span class="y">11.8.0</span>  <span class="d">~/.cudamgr/versions/11.8.0</span>

<span class="g">$</span> <span class="w">cudamgr use 11.8</span>
<span class="ok">✓ Active CUDA version is now 11.8.0</span>

<span class="g">$</span> <span class="w">eval "$(cudamgr env)"</span>
<span class="g">$</span> <span class="w">nvcc --version</span>
<span class="d">Cuda compilation tools, release 11.8, V11.8.89</span>
<span class="d">Build cuda_11.8.r11.8/compiler.31833905_0</span>"""

PROJECT = """<span class="g">$</span> <span class="w">cat legacy-vision/.cuda-version</span>
<span class="y">11.8.0</span>
<span class="g">$</span> <span class="w">cd legacy-vision && cudamgr current</span>
  <span class="d">Version   </span><span class="y">11.8.0</span>
  <span class="d">Selected  pinned by legacy-vision/.cuda-version</span>
<span class="g">$</span> <span class="w">nvcc --version</span>
<span class="d">Cuda compilation tools, release 11.8, V11.8.89</span>

<span class="g">$</span> <span class="w">cd ../llm-finetune && cudamgr current</span>
  <span class="d">Version   </span><span class="y">12.6.3</span>
  <span class="d">Selected  pinned by llm-finetune/.cuda-version</span>
<span class="g">$</span> <span class="w">nvcc --version</span>
<span class="d">Cuda compilation tools, release 12.6, V12.6.85</span>"""

def crate_version() -> str:
    """The version install.sh will actually print, so the card cannot drift from
    the release. It used to be hardcoded and the gallery still said v0.1.0 while
    the installer served 0.5.x."""
    cargo = pathlib.Path(__file__).resolve().parents[2] / "Cargo.toml"
    for line in cargo.read_text().splitlines():
        if line.startswith("version = "):
            return line.split('"')[1]
    raise SystemExit(f"no version in {cargo}")


# install.sh serves the static musl build on Linux (the gnu one needs glibc 2.39,
# which excludes Ubuntu 22.04 and Debian 12). Say what a visitor will see.
INSTALL_TARGET = "x86_64-unknown-linux-musl"

INSTALL = f"""<span class="g">$</span> <span class="w">curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh</span>
<span class="d">Downloading cudamgr v{crate_version()} ({INSTALL_TARGET})...</span>
<span class="d">Verifying checksum...</span>
<span class="ok">Installed cudamgr v{crate_version()} to ~/.local/bin/cudamgr</span>

<span class="g">$</span> <span class="w">cudamgr install 12.6 --minimal -y</span>
<span class="d">Installing CUDA version 12.6</span>
<span class="d">Install plan</span>
  <span class="d">Version    </span><span class="y">12.6.3</span>
  <span class="d">Profile    </span><span class="w">minimal (compiler, runtime, headers)</span>
  <span class="d">Download   </span><span class="w">82.5 MB across 6 components</span>
  <span class="d">[3/6] Downloading cuda_nvcc-linux-x86_64-12.6.85-archive.tar.xz (47.7 MB) ...</span>
<span class="ok">✓ CUDA 12.6.3 installed successfully</span>"""


CURSOR = '\n<span class="g">$</span> <span class="cursor"></span>'

card("02-switch", "switch in one command", "mohak@arch &mdash; cudamgr", SWITCH + CURSOR)
card("03-project", "pin it per project", "mohak@arch &mdash; ~/src", PROJECT + CURSOR)
card("04-install", "no admin, no 3 GB", "mohak@arch &mdash; cudamgr", INSTALL + CURSOR)

DOCTOR = """<span class="g">$</span> <span class="w">cudamgr doctor</span>
<span class="d">Status: </span><span class="y">Compatible (with warnings)</span>
  <span class="d">GPU       </span><span class="w">NVIDIA TU117M [GeForce GTX 1650 Mobile / Max-Q] (Compute 7.5)</span>
  <span class="d">Driver    </span><span class="ok">NVIDIA 620.85.02</span><span class="d"> &#8212; supports CUDA up to 13.5</span>
  <span class="d">Compiler  </span><span class="y">GCC 16.2.1</span><span class="d"> (newer than CUDA 12.x supports)</span>
  <span class="d">Storage   </span><span class="w">41 GB available</span>
  <span class="d">Existing  </span><span class="w">CUDA 13.5 at /opt/cuda</span>

<span class="g">$</span> <span class="w">cudamgr list --available</span>
<span class="d">Available CUDA versions (installable)</span>
  <span class="y">13.5</span>  <span class="y">13.4</span>  <span class="y">13.3</span>  <span class="y">13.2</span>  <span class="y">13.1</span>  <span class="y">13.0</span>
  <span class="y">12.9</span>  <span class="y">12.8</span>  <span class="y">12.6</span>  <span class="y">12.5</span>  <span class="y">12.4</span>  <span class="y">12.3</span>
  <span class="y">12.2</span>  <span class="y">12.1</span>  <span class="y">12.0</span>  <span class="y">11.8</span>  <span class="y">11.7</span>  <span class="y">11.6</span>"""

card("01-doctor", "know before you download", "mohak@arch &mdash; cudamgr doctor", DOCTOR)

CUDNN = """<span class="g">$</span> <span class="w">cudamgr cudnn install 9.5 --cuda 12.6</span>
  <span class="d">cuDNN      </span><span class="y">9.5.1.17 (cuda12)</span>
  <span class="d">Released   </span><span class="w">2024-10-25</span>
  <span class="d">Download   </span><span class="w">710.2 MB (cudnn-linux-x86_64-9.5.1.17_cuda12-archive.tar.xz)</span>
<span class="ok">&#10003; cuDNN 9.5.1.17 (cuda12) installed into CUDA 12.6.3</span>
  <span class="d">cuDNN lives in the toolkit's own include/ and lib/, so the</span>
  <span class="d">activation you already use finds it.</span>

<span class="g">$</span> <span class="w">cudamgr cudnn list</span>
  <span class="d">cuDNN      Variant  Released     CUDA</span>
  <span class="y">9.5.1.17</span>   <span class="w">cuda12</span>   <span class="w">2024-10-25</span>   <span class="w">12.6.3</span>

<span class="g">$</span> <span class="w">nvcc -I$CUDA_HOME/include t.c -L$CUDA_HOME/lib -lcudnn -o t && ./t</span>
<span class="ok">cudnn runtime version: 90501</span>"""

card("05-cudnn", "what pytorch needs", "mohak@arch &mdash; cudamgr", CUDNN)

JSON = """<span class="g">$</span> <span class="w">cudamgr doctor --json | jq -r '.data.compatibility_status'</span>
<span class="w">CompatibleWithWarnings</span>

<span class="g">$</span> <span class="w">cudamgr doctor --json | jq -e '.ok'</span>
<span class="ok">true</span>   <span class="d"># gate CI before spending 700 MB</span>

<span class="g">$</span> <span class="w">cudamgr list --json | jq -r '.installed[].version'</span>
<span class="y">12.6.3</span>
<span class="y">11.8.0</span>

<span class="g">$</span> <span class="w">cudamgr current --json</span>
<span class="d">{</span>
  <span class="b">"schema_version"</span><span class="d">: 1,</span> <span class="b">"tool"</span><span class="d">: "cudamgr",</span>
  <span class="b">"command"</span><span class="d">: "current",</span> <span class="b">"ok"</span><span class="d">: </span><span class="ok">true</span><span class="d">,</span>
  <span class="b">"data"</span><span class="d">: { </span><span class="b">"active"</span><span class="d">: "12.6.3", </span><span class="b">"nvcc_present"</span><span class="d">: </span><span class="ok">true</span><span class="d">,</span>
            <span class="b">"on_path"</span><span class="d">: </span><span class="ok">true</span><span class="d"> }</span>
<span class="d">}</span>

<span class="d">One document on stdout. Traces go to stderr, so a pipe needs no filtering.</span>"""

card("06-json", "for ci, not eyeballs", "mohak@arch &mdash; cudamgr", JSON)
