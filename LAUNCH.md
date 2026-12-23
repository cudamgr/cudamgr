# Launch plan

Everything here is scoped to what the code does today. Nothing describes a
feature that does not exist, that is the single most common way a dev-tool
launch loses the room in the first ten comments.

## Release status: v0.56.0 published

<https://github.com/cudamgr/cudamgr/releases/tag/v0.56.0> is the release
`releases/latest` resolves to, so the one-liner installs the build the listing
describes. Verified on this host against the published assets: `cudamgr 0.56.0`,
`readelf -d` reports **no `NEEDED` entries** in the musl build, and the gnu build
asks for `GLIBC_2.39`.

| Surface | State |
|---|---|
| `v0.56.0` binaries | gnu and musl for `x86_64` and `aarch64`, Windows `x86_64`, each with its archive, plus `SHA256SUMS` and `SHA256SUMS.sig` (10 assets) |
| `install.sh` | Serves the **static musl** build: `readelf -d` on the released file reports zero `NEEDED`, so it starts on any Linux. The gnu build needs glibc 2.39 and `liblzma`, so it will not start on Ubuntu 22.04, Debian 12 or RHEL 9. `CUDAMGR_LIBC=gnu` opts back in |
| Linux aarch64 | Published and supported. The platform key is chosen per component: `linux-aarch64` for Jetson, `linux-sbsa` for Grace and Hopper. Verified under emulation, and a Jetson or Grace report is worth more than the emulation (see the platforms table in `README.md`) |
| `install.ps1` | Preserves a `REG_EXPAND_SZ` PATH, sets TLS 1.2, and the documented one-liner carries `-UseBasicParsing` |
| Landing page | <https://cudamgr.github.io>, served from the org-root Pages repo and linked from the listing |
| Product Hunt | Listing 1371497, scheduled, revision `8ae375fe`, six gallery images ready and attached, zero blockers (checked with `get_launch` on 22 December 2026), `videoUrl` still empty because Product Hunt refuses a file and wants a YouTube or Loom link (`launch/youtube-upload.md`) |
| `--json` | Every command that prints facts, including `doctor`, `current`, `verify --all` and `env`; contract in `docs/kb/json-schema.md`, held by `tests/json_schema_test.rs` |
| GitHub Action | <https://github.com/cudamgr/setup-cudamgr>. `uses: cudamgr/setup-cudamgr@v1`, green on linux-latest and windows-latest |

What is still true: **no macOS build**, because CUDA left macOS after 10.2 and
NVIDIA publishes no modern toolkit for it.

Until 0.26.0 this section still said v0.4.0 and that **aarch64 was refused**, which
had stopped being true when the ARM release landed. The version is now held by
`tests/launch_status_test.rs`, so the next twenty releases cannot leave this page
naming a build from last month.

Two release-workflow rules learned the hard way, both now encoded in
`.github/workflows/release.yml`:

1. **Releases publish, they do not draft.** `install.sh` reads
   `/releases/latest`; a draft silently leaves every installer on the previous
   build, which is exactly how `v0.1.1` sat unpublished behind its own install
   fix.
2. **The tag must match `Cargo.toml`**, or the verify job stops the run.

Verified on a clean machine, not asserted:

```bash
curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh
cudamgr --version          # cudamgr 0.56.0
readelf -d ~/.local/bin/cudamgr | grep NEEDED   # nothing: fully static
```

If the installer cannot find `SHA256SUMS`, it refuses to install. That is
intentional.

## Windows: read this before launch

`docs/audits/windows.md` records 25 defects found by reading the code, because
CudaMgr has never run on a Windows machine with a GPU. The five that made the
advertised workflow impossible are fixed and pinned by tests, the PowerShell
`| Invoke-Expression` pipe, the stale PATH filter, the `2>/dev/null` hook, the
`REG_EXPAND_SZ` PATH rewrite, and TLS on PowerShell 5.1.

Twenty remain, ranked by severity, the most consequential being disk-space and
`wmic` fallbacks that are removed in Windows 11 24H2, and a `bin\x64` layout
question that needs one real redist archive to settle. Nothing else here should
be described as verified on Windows until it has run on the VM the budget buys.

## Do before launch

| # | Item | State |
|---|---|---|
| 1 | Tag and publish a release the installer resolves | **Done**. `v0.4.0` is `releases/latest`, and the installer serves it |
| 2 | Test the Windows path on a real machine | **Blocked on hardware.** Never executed on Windows with a GPU. Appendix C of `docs/audits/windows.md` is the 13-command matrix; the budget line is ~$90 |
| 3 | Regenerate `data/compatibility.json` | **Done**, 33 entries, `last_updated` 2026-12-19, embedded via `include_str!` so a JSON edit cannot drift from the binary |
| 4 | Record a 60-second screen capture | **Done**. `assets/demo/switch.{tape,gif,mp4}` plus `site/demo-poster.png` |
| 5 | Add repo topics | **Done** |
| 6 | Set the listing's product URL and paste the maker comment | **Needs the web editor.** The API refuses `url`, and `commentBody` is not in `editable_fields`. Both are in `launch/first-comment.md` |
| 7 | Publish the landing-page `--json` card | **Done**, live at <https://cudamgr.github.io>, five cards, verified in a browser |

## Positioning

**Tagline (≤60 chars)**

> nvm for CUDA, install and switch toolkits, no sudo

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

## Gallery (attached)

Four frames are live on the listing, all rendered at 1270×760 from real
sessions against real NVIDIA archives:

1. **The switch.** `cudamgr list` showing two installed toolkits, then
   `use 11.8`, `eval "$(cudamgr env)"`, and `nvcc` reporting 11.8.
   *"Switch toolkit versions in one command."*
2. **Per-project pinning.** Two repositories, two `.cuda-version` files, and
   `cudamgr current` reporting `pinned by <repo>/.cuda-version` in each, with
   `nvcc` reporting a different version in the same shell.
   *"Like .nvmrc, but for CUDA."*
3. **Install.** The one-line installer verifying a checksum, then
   `install 12.6 --minimal` reporting 82.5 MB across 6 components.
   *"No admin, no 3 GB."*
4. **`doctor`.** Driver, GPU compute capability, compiler, free space.
   *"Know what your driver supports before you download 4 GB."*

Still worth recording: **the 60-second video**, which is the only format that
shows a switch happening in real time. Two frames that would be nice but need a
Windows machine: the same commands in PowerShell, and the comparison table
followed by a working install command.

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
> verifies every SHA256, and unpacks them under `~/.cudamgr`, no root, nothing
> system-wide. `echo 12.6 > .cuda-version` pins it per project.
>
> Being honest about 0.4.0: x86_64 only, no TensorRT yet, cuDNN now installs
> (`cudamgr cudnn install 9.5 --cuda 12.6`), though it is verified on Linux x86_64 only, for both the cuda11 and cuda12 builds, and the Windows cuDNN path is written but unverified.
> macOS is out of scope because CUDA left macOS. `cudamgr uninstall` plus deleting
> `~/.cudamgr` is the whole cleanup.
>
> What do you use today to juggle CUDA versions. `update-alternatives`, conda, or
> Docker? Curious which one I should support best.

## Timing (from Product Hunt's own data)

The listing (launch id 1371497) is **scheduled for Wednesday 23 December 2026,
00:01 PT**, under the category *Command Line Tools*, priced as free. Before
booking, `suggest_launch_days` returned:

| Day | Fit | Why |
|---|---|---|
| **Tue 2026-12-23** | **recommended** | peak traffic |
| Mon 2026-12-21 | good |, |
| Tue 2026-12-22 | good | peak traffic, but a busy day site-wide |

Caveat worth weighing: those dates sit in the Christmas week, when a lot of
developers are offline regardless of Product Hunt's model. If you can wait,
early January is usually the better trade for a developer tool. If you launch in
this window, 23 December is the pick.

Whoever launches needs to be free for roughly six hours from 00:01 PT to answer
comments, that is worth more than any line item below.

## Launch day

- Submit at **00:01 PT** so you get the full window.
- Reply to every comment within 30 minutes for the first six hours. Comments
  carry more ranking weight than upvotes now.
- Have the `install.sh` output and a `doctor` screenshot ready to paste for
  "doesn't build" / "no binaries" comments, those are the two that will arrive.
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

## Where $3,000 goes

$3,000 is enough to buy down the two risks that actually cost a launch, and one
real distribution push. It is not enough to buy attention at scale, and any
budget that goes to paid ads on "cuda" is wasted: that traffic wants
documentation, and the CPCs are set by cloud vendors.

Split: **~$1,260 engineering (42%)**, **~$1,540 marketing (51%)**,
**$200 reserve (7%)**. Marketing gets the larger share because the product is
already shippable; what it lacks is reach.

**Already done (free):** `v0.1.1` published with verified binaries; listing
scheduled for **2026-12-23, 00:01 PT**, category *Command Line Tools*, pricing
free, topics set, and four gallery images attached.

### Engineering and risk, ~$1,260

| # | Item | Cost | Why |
|---|---|---|---|
| 1 | **Windows 11 GPU VM**, 3 days (Azure NV-series or Paperspace) | ~$90 | The registry, PATH and PowerShell paths have never run on a machine with a driver. Windows is also where you have no competitor, so a broken install there is the most expensive bug you can ship |
| 2 | **GPU generation sweep**, one hour each on T4, A10, L4, H100 | ~$60 | The compatibility check maps driver versions to toolkit versions. Wrong in either direction means "cudamgr told me this would work" and it did not |
| 3 | **Self-hosted GPU CI runner**, one month | ~$180 | GitHub's hosted runners have no GPU, so every release is currently tested on a machine that cannot run CUDA. One month of a small GPU box closes that permanently |
| 4 | **Independent security review** of the download and extract path | ~$400 | CudaMgr downloads archives from NVIDIA and unpacks them into your home directory. That is the crown-jewel risk, and the zip-slip and checksum tests are yours, not a second pair of eyes'. A focused 1–2 day review by a Rust developer is the highest-value $400 here |
| 5 | **`cudamgr.dev` + a mailbox**, one year | ~$75 | Product Hunt needs a URL that is not a GitHub repo. A one-pager with the install command and one GIF converts better than the README, and press needs an address that is not a personal Gmail |
| 6 | **Windows code signing** (Azure Trusted Signing, one year) | ~$120 | Unsigned `.exe` downloads show a SmartScreen warning that most people never click through. This is the cheapest conversion win available, subject to identity verification clearing before launch |
| 7 | **Driver-matrix repro box**, one week | ~$120 | For when someone reports "does not work on 535.104". Being able to reproduce beats asking them for logs |
| 8 | Engineering buffer | ~$215 | A VM that runs over, a second review day, a signing verification that needs a paid identity check |

### Marketing and distribution, ~$1,540

| # | Item | Cost | Why |
|---|---|---|---|
| 9 | **90-second demo video**: edit, captions, thumbnail frames | ~$350 | The listing has no video, and a video is the only asset that shows a *switch* happening in real time. Script it and record the terminal yourself; pay only for the edit and captions |
| 10 | **Thumbnail and social card design** | ~$150 | The thumbnail is the single most-seen pixel of the launch. It is also the one asset a designer improves more than you will in four days |
| 11 | **Two newsletter slots**. ML/Python developer newsletters | ~$700 | The only paid channel where the audience already compiles CUDA. Rates are quoted per slot and change monthly; confirm before paying, and do not spread this across five cheap placements |
| 12 | **Reddit ads test**, r/LocalLLaMA and r/MachineLearning | ~$250 | Cheap enough to learn whether cold traffic converts to installs, targeted enough to not be pure waste. Judge it on installs, not impressions |
| 13 | **Sponsor one adjacent open-source project**, 30 days | ~$90 | Buys a logo in a README read by exactly the right people, and goodwill in a community you are asking to trust a binary |

### Reserve. $200

Something will need money on the day: a second newsletter slot if the first one
converts, an unplanned VM, or a paid re-edit of the video after the first
reaction.

### Do not spend it on

Product Hunt upvote services (a terms violation, and the comments notice),
"hunters for hire", a generic PR agency, or Google Ads on "cuda", that intent
is documentation, and $3,000 disappears in a week without a single install.

### The $0 items that still matter more than the money

1. **A first comment.** Still missing, and still the highest-value thing on the
   page: it is the only place a visitor hears from a person rather than a
   tagline. Product Hunt flags its absence. Draft is above, put it in your own
   words before it goes public.
2. ~~Three or more gallery images~~, done, four are attached: the switch, the
   per-project pin, the one-line install, and `doctor`.
3. ~~An install that survives two components~~, done in `v0.1.1`. Installing
   `11.8` used to abort on a read-only `LICENSE`; that is now a regression test.
4. **A 60-second screen recording.** The video in item 9; record it in one take
   on a clean terminal, no music, captions only.
5. **Being present in the comments** for six hours on launch day. No budget line
   substitutes for this, and it is what separates a featured launch from a
   forgotten one.

### Four days, concretely

| Day | Work |
|---|---|
| 1 (19 Dec) | Record raw demo footage; ship `v0.1.1`; hand the video to the editor |
| 2 (20 Dec) | Windows VM: install, `doctor`, `install --minimal`, `use`, `env` in PowerShell. Fix what breaks; start signing verification |
| 3 (21–22 Dec) | Domain and one-pager; thumbnail; book newsletter slots; upload the video; write the first comment in your own words |
| 4 (23 Dec) | Launch at 00:01 PT. Be in the comments for six hours. Cross-post to Hacker News on the 24th |

### The honest summary

$3,000 buys a verified Windows build, a signed binary, an independent review of
the code that unpacks archives into your home directory, and two or three real
distribution slots. None of that is what makes the launch succeed. What does is
that **CudaMgr is the only cross-platform binary in a category of bash scripts**,
that it needs no root and no 3 GB download, that it verifies every artifact
against NVIDIA's own SHA256, and that on launch day you are in the comments
answering real questions about CUDA, which almost nobody launching a dev tool
does well.

## After launch

This list was written before the work. Keeping it as it was, with what happened to each
item, is more useful than quietly deleting the ones that shipped:

| Item | State |
| --- | --- |
| TensorRT | **shipped 0.8.0** as the runtime from NVIDIA's pip index, 4.39 GB, and **removable since 0.11.0**. The SDK still needs an NVIDIA account: no `NvInfer.h`, no `trtexec` |
| `--json` on `doctor` and `list` | **shipped**, and both are covered by the envelope tests |
| Proxy support | **no code was needed**: `reqwest` reads `HTTPS_PROXY`, `ALL_PROXY` and `NO_PROXY`, and `docs/kb/network.md` records what was measured instead of claiming a feature |
| Self-update | **shipped 0.6.22**, signed since 0.7.0, and air-gapped updates since 0.10.0 |
| Mirrors | **shipped 0.9.0** for the CUDA, cuDNN and TensorRT origins, plus `CUDAMGR_BASE_URL` for releases |
| Drop `chrono` | **shipped 0.12.0.** RUSTSEC-2026-0543 (unmaintained, no patched version) is closed by removal rather than an ignore: `src/system/timestamp.rs` stamps and renders RFC 3339 itself, in about 300 lines with tests. The `deny.toml` exemption is gone, and a registry written by an earlier version still loads byte for byte |

What is left that matters, in the order it should be done:

1. **A second maintainer.** The bus factor is one, and it is the largest real risk in the
   project. `GOVERNANCE.md` says what earns the entry.
2. **The TensorRT Python bindings**, as an explicit opt-in. `pip install tensorrt` already
   exists for people who want it, so the value here is matching the toolkit, not replacing
   pip.
3. **The TensorRT SDK headers**, which need an NVIDIA account and cannot be fetched
   anonymously. The runtime ships; `NvInfer.h` and `trtexec` do not.
