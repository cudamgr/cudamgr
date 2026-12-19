# Launch plan

Everything here is scoped to what the code does today. Nothing describes a
feature that does not exist — that is the single most common way a dev-tool
launch loses the room in the first ten comments.

## Release status: published

`v0.1.0` is tagged, built and published:
<https://github.com/cudamgr/cudamgr/releases/tag/v0.1.0>

Assets: `cudamgr-x86_64-unknown-linux-gnu`, `...-linux-musl`,
`...-pc-windows-msvc.exe`, each with a `.tar.gz`/`.zip`, plus `SHA256SUMS`.
Both installers were verified against the live release: the Linux one downloads,
checks the checksum, installs and runs.

What is still true: **no macOS build** (CUDA left macOS) and **aarch64 is
refused**, because NVIDIA's redistributables are x86_64.

For reference, the steps that produced it:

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

## Timing (from Product Hunt's own data)

The listing (launch id 1371497) is **scheduled for Wednesday 23 December 2026,
00:01 PT**, under the category *Command Line Tools*, priced as free. Before
booking, `suggest_launch_days` returned:

| Day | Fit | Why |
|---|---|---|
| **Tue 2026-12-23** | **recommended** | peak traffic |
| Mon 2026-12-21 | good | — |
| Tue 2026-12-22 | good | peak traffic, but a busy day site-wide |

Caveat worth weighing: those dates sit in the Christmas week, when a lot of
developers are offline regardless of Product Hunt's model. If you can wait,
early January is usually the better trade for a developer tool. If you launch in
this window, 23 December is the pick.

Whoever launches needs to be free for roughly six hours from 00:01 PT to answer
comments — that is worth more than any line item below.

## Launch day

- Submit at **00:01 PT** so you get the full window.
- Reply to every comment within 30 minutes for the first six hours. Comments
  carry more ranking weight than upvotes now.
- Have the `install.sh` output and a `doctor` screenshot ready to paste for
  "doesn't build" / "no binaries" comments — those are the two that will arrive.
- Cross-post to Hacker News the **next** day, never the same day.

### Calibrating expectations

Comparable developer tools on Product Hunt, pulled from the API:

| Product | Points |
|---|---|
| Kilo Code | 474 |
| DepsHub (dependency management) | 346 |
| pkgx (run anything, anywhere) | 293 |
| Docker | 277 |
| Glasskube (package manager) | 250 |
| Claude Code | 169 |
| NixOS | 78 |
| Yarn | 68 |

A niche CLI in this category landing between **100 and 250 points** is a normal,
respectable result, and it is enough to be featured. Being featured is the goal;
the top-five badge is a bonus, not the plan.

## Where $300 actually goes

$300 is a demo-and-domain budget, not an advertising budget. At this size the
only defensible spend is removing a risk that would waste the traffic you are
about to get, plus one small distribution push. Everything else is earned.

**Already done (free):**
- Published `v0.1.0` with verified binaries.
- Product Hunt listing is **scheduled for 2026-12-23, 00:01 PT**, category
  *Command Line Tools*, pricing recorded as free, topics set to Open Source /
  Developer Tools / Artificial Intelligence.

| # | Item | Cost | Why |
|---|---|---|---|
| 1 | **Windows verification** — a few hours on a cloud Windows VM | ~$20 | The PATH registry code has never run on Windows, and Windows is where you have no competitor. Fixing a broken Windows install costs days; finding it costs $20 |
| 2 | **Domain** (`cudamgr.dev`) pointed at a GitHub Pages one-pager | ~$15 | Product Hunt needs a URL. A single page with the install command and one GIF converts better than the README |
| 3 | **One distribution slot** — a small developer newsletter, or 5–7 days of narrowly targeted Reddit ads on r/cuda and r/LocalLLaMA | ~$120–180 | One channel that reaches people who compile things. Confirm current rates before paying; do not spread $150 across three things |
| 4 | **Reserve** | ~$40 | Something will need money on the day |

**Do not spend it on:** Product Hunt upvote services (terms violation, and the
comments will notice), "hunters for hire", a generic PR agency, or Google Ads on
"cuda" — the intent there is documentation, and the CPC eats the budget in a day.

**The $0 items that matter more than the $300:**

1. **A first comment.** The listing currently has none, so anyone visiting hears
   nothing from you. This is the highest-value thing you can add, and Product
   Hunt flags it as a gap. Draft is above — edit it into your own words.
2. **Three or more gallery images.** There is one. Product Hunt recommends 3+.
   Screenshots of `doctor`, `install` progress, and the two-project switch are
   enough — no design work needed.
3. **A 60-second screen recording.** OBS and DaVinci Resolve are free. You do
   not need an editor at this budget; you need captions and a clean terminal.
4. **Resumable downloads.** With four days left, do not start this. Ship 0.1.0
   and make it the first post-launch release.

### Four days, concretely

| Day | Work |
|---|---|
| 1 (today) | Record the demo footage. Take 5 screenshots. Write the first comment in your own words |
| 2 | Windows VM: install, `doctor`, `install --minimal`, `use`, `env` in PowerShell. Fix whatever breaks |
| 3 | Domain + one-page site. Upload gallery images and the first comment to the listing |
| 4 (23 Dec) | Launch at 00:01 PT. Be in the comments for six hours. Cross-post to Hacker News **the 24th** |

### The honest summary

$300 buys a verified Windows build, a domain, and one small push. That is not
what makes this launch succeed. What does is that **CudaMgr is the only
cross-platform binary in a category full of bash scripts**, it needs no root,
and it verifies every download — and that on launch day you are present in the
comments answering real questions about CUDA, which almost nobody launching a
dev tool actually does well.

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
