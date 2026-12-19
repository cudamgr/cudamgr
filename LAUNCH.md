# Launch plan

Everything here is scoped to what the code does today. Nothing describes a
feature that does not exist — that is the single most common way a dev-tool
launch loses the room in the first ten comments.

## Blocking: publish a release first

There are **no git tags and no releases** yet. The one-line installers fetch
`/releases/latest`, so until you do this, both `install.sh` and `install.ps1`
return 404 and every visitor bounces.

```bash
# 1. Confirm the tree is clean and green
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked

# 2. Tag the version that is in Cargo.toml
git tag -a v0.1.0 -m "CudaMgr 0.1.0"
git push origin main --tags
```

The release workflow then:

1. verifies the tag matches `Cargo.toml`,
2. runs fmt / clippy / tests on the tagged commit,
3. builds `x86_64-unknown-linux-gnu`, `x86_64-unknown-linux-musl` and
   `x86_64-pc-windows-msvc`,
4. generates `SHA256SUMS`,
5. creates a **draft** release with all assets.

Open the draft, check the assets, publish it. Then verify the installer on a
clean machine that has never had a Rust toolchain or CUDA:

```bash
curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh
cudamgr doctor
```

If the installer cannot find `SHA256SUMS`, it refuses to install. That is
intentional.

## Do before launch

| # | Item | Why |
|---|---|---|
| 1 | Tag and publish `v0.1.0` (above) | Nothing else matters if this is not done |
| 2 | Test the Windows path | The PATH registry code has never run on a real Windows box from this branch |
| 3 | Regenerate `data/compatibility.json` | It is dated 2026-02-21 and stops at CUDA 13.1. `doctor` says "13.1 or newer" so it does not lie, but the driver table should cover 13.2–13.5 |
| 4 | Record a 60-second screen capture | Silent, captions, 1080p. It autoplays muted and is the whole pitch |
| 5 | Add repo topics | `cuda`, `nvidia`, `gpu`, `version-manager`, `rust`, `cli`, `devtools`, `cuda-toolkit` |

## Positioning

**Tagline (≤60 chars)**

> nvm for CUDA — install and switch toolkits, no sudo

**One-liner**

> Install CUDA 11.8 and 12.6 side by side in seconds. CudaMgr checks your driver
> before it downloads, pins a toolkit per project with `.cuda-version`, and never
> needs root.

**Be precise about who this is for.** Every Linux+Python+Docker user is
adequately served by `apt install cuda-toolkit-12-6`, conda, or an
`nvidia/cuda` image. The people with no good option are:

- Windows developers (no `switch-cuda`, no `update-alternatives`),
- developers on locked-down machines with no root and no Docker,
- anyone who has ever downloaded 4 GB and *then* discovered their driver caps
  an older CUDA.

Say that, rather than "CUDA version management is broken for everyone".

## The 30-second demo

```console
$ cudamgr doctor
  Driver: ✅ NVIDIA 590.48 — supports CUDA up to 13.1

$ cudamgr install 12.6 --minimal
  Download   82.5 MB across 6 components
  ✅ CUDA 12.6.3 installed at ~/.cudamgr/versions/12.6.3

$ cd ml-project     # .cuda-version: 12.6
$ nvcc --version    # 12.6.85
$ cd ../legacy-cpp  # .cuda-version: 11.8
$ nvcc --version    # 11.8.89
```

Two toolkits, one shell, no `export`, no `sudo`. That is the moment that earns
the upvote; everything before it is setup.

## Gallery (5 frames)

1. **Hero.** `cudamgr doctor` output, cropped to the Driver line.
   *"Know what your driver supports before you download 4 GB."*
2. **Install.** Live progress bar mid-download.
   *"82 MB for a minimal toolkit. In your home directory. No admin."*
3. **The switch.** Split terminal, two project directories, two `nvcc --version`
   results.
   *"Per-project pinning. Like .nvmrc, but for CUDA."*
4. **Windows.** The same three commands in PowerShell.
   *"Same binary, same commands. No bash script, no reboot."*
5. **Comparison + CTA.** The table from the README, then the install command.

The last frame must contain a working install command. Not a logo.

## First comment

> Hey PH 👋 I'm Mohak, a GPU dev who has broken his own CUDA install more times
> than I'd like to admit.
>
> The problem: every project I have wants a different CUDA toolkit. On Linux
> that means a 5 GB `apt` package and hand-edited `LD_LIBRARY_PATH`. On Windows
> it means a 3 GB `.exe` that quietly replaces the last one. And nothing warns
> you that your driver caps an older CUDA until after the download.
>
> CudaMgr is one binary. `doctor` reads your GPU and driver and tells you the
> newest CUDA you can actually run. `install` pulls NVIDIA's own redistributables,
> verifies every SHA256, and unpacks them under `~/.cudamgr` — no root, nothing
> system-wide. `echo 12.6 > .cuda-version` pins it per project.
>
> Being honest about 0.1.0: x86_64 only, no cuDNN/TensorRT yet, and macOS is out
> of scope because CUDA left macOS. `cudamgr uninstall` plus deleting `~/.cudamgr`
> is the whole cleanup.
>
> What do you use today to juggle CUDA versions — `update-alternatives`, conda, or
> Docker? Curious which one I should support best.

## Launch day

- Submit at **00:01 PT** so you get the full window.
- Reply to every comment within 30 minutes for the first six hours. Comments
  carry more ranking weight than upvotes now.
- Have the `install.sh` output and a `doctor` screenshot ready to paste for
  "doesn't build" / "no binaries" comments — those are the two that will arrive.
- Cross-post to Hacker News the **next** day, never the same day.
- Expect the median featured dev-tool launch to land around 120–140 upvotes.
  Being featured is the goal; the top-5 badge is a bonus.

## After launch

In rough priority order, based on what people will actually ask for:

1. **Resumable downloads** — a 3 GB transfer on conference wifi will fail, and
   re-downloading from zero is the #1 complaint to expect.
2. **cuDNN / TensorRT** — same manifest pattern, `libcuvm` already does it.
3. **`--json` on `doctor` and `list`** so CudaMgr can be a CI preflight gate.
4. **Proxy support** — the config keys exist and are currently ignored.
5. **Self-update**.
6. **Mirrors** for users who cannot reach NVIDIA's CDN directly.
7. **Drop `chrono`.** RustSec flags it as unmaintained (RUSTSEC-2026-0543); it is
   currently ignored in `deny.toml` because it only stamps install timestamps
   and never parses untrusted input. Replacing it with epoch seconds changes the
   registry format, so it belongs in a normal release rather than launch week.
