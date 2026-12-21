# Launch readiness, checked 21 December 2026

Two days before the Product Hunt listing goes live (23 Dec, 00:01 PT,
[`launch/schedule.md`](../../launch/schedule.md)). This file exists because launch copy
ages faster than code: every number in it was true when it was written, and the release
has moved eight times since.

Each row is a claim a stranger can check, what was run to check it, and the answer on
this date. Nothing here is copied from a previous audit.

## The gate: one version everywhere

| Claim | Check | Result |
|---|---|---|
| The listing ships what `install.sh` resolves | `curl -sI .../releases/latest` | `v0.6.21` |
| That is the version the GitHub API calls latest | `curl -s .../releases/latest \| jq -r .tag_name` | `v0.6.21` |
| That is the newest `CHANGELOG.md` entry | first `## [` heading | `## [0.6.21] - 2026-12-21` |
| That is the crate version | `Cargo.toml` | `0.6.21` |
| The maker comment names it | `launch/first-comment.md` | it names none on purpose now, only the CUDA version its commands use, so a release cannot make it stale |

## Claims in the copy

Run with the **published** `0.6.21` binary, not a local build.

| Claim | Command | Result |
|---|---|---|
| `install 12.6` resolves to 12.6.3 | `install 12.6 --minimal --dry-run --json` | `"version": "12.6.3"` |
| The minimal profile is 82.5 MB in 6 components | same output | `86502196` bytes, `"82.5 MB"`, `6` |
| `pin 12.6` writes a version file | `pin 12.6` then `cat .cuda-version` | `12.6.3` |
| `env --shell github` is bare `KEY=value` | `env --shell github` | 3 lines, `CUDA_HOME`, `CUDA_PATH`, `LD_LIBRARY_PATH` |
| `cudnn install 9.5 --cuda 12.6` is real syntax | `cudnn install --help` | `--cuda <VERSION>` documented, default is the active version |
| The setup action exists with those outputs | `gh api repos/cudamgr/setup-cudamgr` | `v1`, outputs `version`, `cuda-version`, `cuda-home` |
| CI runs on real runners, Windows included | last `ci.yml` run | 7 jobs, all green, `windows-latest` among them |

## The numbers that were wrong

NVIDIA's own installers for the version the copy names, measured with a `HEAD` request
on 21 Dec 2026:

| Installer | Bytes | Copy said | Now says |
|---|---|---|---|
| `cuda_12.6.3_560.35.05_linux.run` | 4,446,722,669 | 5 GB, then 3.3 GB | 4.4 GB |
| `cuda_12.6.3_561.17_windows.exe` | 3,227,678,920 | 3 GB | 3.2 GB |

The copy also said "a 5 GB `apt` package". APT installs a set of packages, not one file,
so that sentence named something that does not exist. It says `run` installer now.

Every launch document was corrected in the same pass: `first-comment.md`,
`first-comment-short.md`, `devto-article.md`, `hacker-news.md`, `reddit.md`,
`x-thread.md`.

## What the copy gained

`verify` shipped in 0.6.18 and the launch material predates it, which left the strongest
current claim out of the page: the install can be **proved** rather than trusted.
`verify --compile` runs the `nvcc` it just installed and compiles a kernel, with no GPU,
so the same command works in a CI job. It is now a paragraph in the long comment.

The Windows story also changed underneath the copy: this week the `upstream` workflow
installed CUDA 12.6.3 on `windows-latest`, and three PowerShell bugs were found and
fixed. The copy said "Windows included" before that was verifiable end to end; now it is.

## Still the maker's job

These are not checkable from this repository and were not touched:

- Uploading the video and setting `videoUrl` on listing `1371497`.
- The clean-VM run of `curl -fsSL .../install.sh | sh`, on a machine that is not this one.
  It passed here on `0.6.21` in an empty `HOME` with `env -i`, which is the closest a
  container can come to a fresh box: resolved `v0.6.21`, verified the checksum, installed
  to `.local/bin/cudamgr`, and the binary reports `cudamgr 0.6.21`. Its closing advice,
  `cudamgr install 12.6`, is the command the copy uses, which is why the copy says `12.6`
  and not `12.6.3`.
- Re-reading the listing description, its gallery order, and its tagline.
- Pasting the first comment from a staged file rather than retyping it.

## How to re-run this before pasting

```sh
./scripts/check-launch.sh
```

It reads the tag the API calls latest, the tag `install.sh` resolves, the newest
`CHANGELOG.md` entry and the crate version, and fails if any disagree or if the release
has fewer than four `cudamgr-*` assets. Measured on this date: all four say `v0.6.21`,
exit 0. Adding a fake `0.6.22` heading to the changelog makes it print `CHANGELOG
v0.6.22 <-- the newest entry is not the latest release` and exit 1.

The same reads by hand, if the script itself is in doubt:

```sh
curl -s https://api.github.com/repos/cudamgr/cudamgr/releases/latest | jq -r .tag_name
grep -m1 '^## \[0' CHANGELOG.md
curl -sI https://github.com/cudamgr/cudamgr/releases/latest | grep -i '^location'
```

All of them must agree. If the first is older than the second, cut the release rather than
editing the copy down, which is the failure this file exists to prevent: `v0.1.1` was
tagged but left as a draft, `install.sh` resolved `v0.1.0`, and the launch comment
promised a version whose `LICENSE` bug aborted the install.
