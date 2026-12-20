# Go/no-go — the T−24h gate, run early

**Date:** 2026-12-20 ~22:55 IST (17:25 UTC)
**Launch:** Wed 2026-12-23, 00:01 PT = **13:31 IST**
**Release under test:** `v0.6.3`, tree clean at `86a8d96` — re-verified on
`v0.6.4` at `0de0ffa` (see "Re-verified on 0.6.4" below); the table is the
original run and is left as a record

**Verdict: GO on the product. The listing is one paste away from competitive, and
that paste is the user's to make.**

Everything a visitor can touch works, on every platform we claim, from the
published artifacts. Two listing fields are still empty and both are web-only —
they cannot be set by API and they are the difference between a launch that
converts and one that looks abandoned.

## Product — every check green

| Check | Result | Evidence |
|---|---|---|
| Latest release matches the newest CHANGELOG entry | `v0.6.3` = `## [0.6.3]` | `gh release view` |
| `install.sh` on x86_64 resolves and installs | `Installed cudamgr v0.6.3` | live one-liner, empty `HOME` |
| `install.sh` on **aarch64** resolves and installs | `Installed cudamgr v0.6.3 (aarch64-unknown-linux-musl)`, checksum verified | `uname` shim + real release |
| The installed ARM binary is ARM and runs | `ELF 64-bit LSB, ARM aarch64, statically linked` → `cudamgr 0.6.3` | same run |
| ARM resolves NVIDIA's ARM redist, not x86 | `download_bytes=80784272` = `linux-aarch64` sum | [run 50655978344](https://github.com/cudamgr/cudamgr/actions/runs/50655978344) |
| The published `.exe` runs on Windows and takes its Windows branch | 4/4 assertions PASS | [run 50656005900](https://github.com/cudamgr/cudamgr/actions/runs/50656005900) |
| The setup action works against the current release | success | `setup-action` |
| Test suite | **242 passing** | `cargo test` |
| A real GPU compiles and runs a kernel with our toolkit | `verdict: CORRECT` for 12.6.3 and 11.8.0 | `scripts/gpu-smoke.sh` on a GTX 1650 |
| Clippy | clean, Linux **and** `x86_64-pc-windows-gnu` | `-D warnings` |
| CI + CodeQL on `main` | success | latest runs |
| Site is correct and live | `What 0.6`, `ARM is verified under emulation`; no `x86_64 only` | `curl https://cudamgr.github.io/` |
| README platform table | `Linux aarch64 ✅` | `README.md` |

The two things that were wrong on the site a day ago — the limits section claiming
`x86_64 only` and the install gallery card advertising `v0.1.0` — are fixed and
verified live.

## Re-verified on 0.6.4

Run after `0.6.4` shipped, from the published artifacts:

- The README one-liner (`raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh`)
  installs `cudamgr 0.6.4` into an empty `HOME`. Note it lands in `~/.local/bin`,
  not `~/.cudamgr/bin` — an easy thing to test wrong.
- `doctor` in that clean `HOME` prints `Next Steps: 1. Set CUDA_HOME environment
  variable`. That is the 0.6.4 fix seen from the outside: on 0.6.3 the same three
  visible slots held "GPU … detected", "NVIDIA driver … detected" and "Sufficient
  disk space available", so this real advice was rendered as "... and 1 more".
- **The whole first-run chain, from published artifacts only:** the README
  one-liner installed `0.6.4`, `cudamgr install 12.6 --minimal -y` fetched and
  checksum-verified six archives (82.5 MB, `cuda_nvcc` among them), and
  `scripts/gpu-smoke.sh` against that fresh prefix printed
  `verdict: CORRECT` on the GTX 1650. Nothing in the chain used this repo's
  working tree.
- Activation behaves: `cudamgr current` reports `nvcc present` / `PATH not
  active — run: eval "$(cudamgr env)"`, that eval puts the nvcc on PATH, and
  evaluating it twice leaves one `cudamgr` entry in PATH rather than two.
- Re-running `install` refuses with the path and the way out (`Use --force`).

- **ARM re-checked against the release that ships:** `install.sh` picks the
  aarch64 asset from the newest release (`Installed cudamgr v0.6.6` at the 20 Dec
  run; `v0.6.4` before it — re-run this against whatever is newest on the day), the
  file is
  `ELF 64-bit LSB … ARM aarch64, statically linked`, `cudamgr 0.6.4` runs under
  `qemu-aarch64`, the installed `nvcc` is an ARM executable, and
  `download_bytes=80784272` is the `linux-aarch64` sum the job asserts
  ([run 50659402506](https://github.com/cudamgr/cudamgr/actions/runs/50659402506)).
  Still emulation, not a Jetson — that line in "not verified" stands.
- `scripts/gpu-smoke.sh` on the host's GTX 1650: 12.6.3 (g++-13) and 11.8.0
  (g++-11, which is why the script picks the compiler) both return
  `sum 1649265868800 = expected 1649265868800`, `verdict: CORRECT`.

## Listing — `1371497`, scheduled, no blockers

| Field | State | Action |
|---|---|---|
| Date | 2026-12-23 | — |
| Tagline | `nvm for CUDA — switch toolkit versions in one command` (53 chars) | — |
| Description | 479 chars | — |
| Gallery | 6 × 1270×760, all ready | — |
| Thumbnail | set | — |
| Categories | **`Command Line Tools` only** | add `Engineering & Development` (confirmed to exist via `get_categories`) |
| `videoUrl` | **empty**, still editable | upload `assets/video/cudamgr-launch.mp4` to YouTube, then set it |
| `commentBody` | **empty** — cannot be set by API | paste [`launch/first-comment-short.md`](../../launch/first-comment-short.md) (784 chars) the moment it goes live |
| Assessment | `no_known_blockers`, 0 findings | — |

The first comment is the highest-value item on that list: it appears on 70% of
Product-of-the-Day winners and launches with a strong one average 166% more
upvotes (`launch/producthunt-playbook.md` has the numbers and sources).

## What is not verified, stated plainly

- ~~**A real GPU compile.**~~ **Verified, 20 December.** A GTX 1650 (compute 7.5)
  compiled and ran a kernel with CudaMgr's own installed 12.6.3 and 11.8.0, and
  the result was checked against the CPU-computed sum
  (`1649265868800`, `verdict: CORRECT` for both). Reproduce with
  `scripts/gpu-smoke.sh [version]`. The toolkit is the one under test; only the
  container lends its libc and its GPU, because this host's GCC 16 and glibc 2.44
  are refused by CUDA 12.x — the reason `doctor` names.
- **ARM on real ARM hardware.** Everything above ran under emulation. A Jetson or
  Grace box would turn that into a real result.
- ~~**Windows registry round-trip.**~~ **Exercised against Wine's registry, not a
  live Windows hive.** `tests/windows-wine/run.sh` now seeds
  `HKCU\Environment\Path` as `REG_EXPAND_SZ`, runs `use` with the *published*
  `.exe`, and requires both the type and its `%VAR%` entries to survive; then the
  mirror case — a plain `REG_SZ` PATH stays `REG_SZ` and a literal `100%done`
  survives. 6/6 PASS on `v0.6.6`. Wine implements the same registry API, so the
  `winreg` calls run instead of being modelled — but this is not Windows, so a VM
  with a live hive is still the only complete answer, and it stays priced in
  `LAUNCH.md`.
- ~~**The cuDNN install itself on ARM.**~~ **Verified under emulation, 20 December.**
  The released aarch64 binary, in an isolated `HOME`, resolved
  `cudnn-linux-aarch64-9.5.1.17_cuda12-archive.tar.xz` (780,854,928 bytes — the
  `linux-aarch64` archive, not `sbsa`), installed it in 10m03s under
  `qemu-aarch64`, and `cudnn list` then reported `9.5.1.17 cuda12 2024-10-25`.
  `lib/libcudnn.so.9.5.1` is `ELF 64-bit LSB shared object, ARM aarch64`, with the
  `.so` → `.so.9` → `.so.9.5.1` chain intact. Still emulation: a Jetson would make
  it real, and that caveat is unchanged.

## One operational note

The first `windows-binary` dispatch sat `queued` with zero jobs for ~40 minutes
and had to be re-dispatched; the second run passed in ~90 seconds. That is GitHub
scheduling, not a flake in the test. If a launch-day check looks stuck with no
jobs, cancel and re-run before assuming the product is broken.
