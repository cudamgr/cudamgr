# The first ten minutes, as a stranger has them

**Date:** 2026-12-20
**Subject:** the released `install.sh` → `doctor` → `install` → `use` → `env` path
**Verdict: the journey works end to end on a clean machine. Two lines in it were
misleading and are fixed in `0.5.9`.**

This audit exists because the only kind of failure that matters before a launch is
the one a stranger hits in their first ten minutes, and `cargo test` cannot see it.
Everything below was run against the **published release**, not a local build,
with `HOME` pointed at an empty directory so nothing pre-existing could rescue it.

## What was run

```sh
HOME=/var/tmp/visitor2
curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh
```

```
Downloading cudamgr v0.5.8 (x86_64-unknown-linux-musl)...
Verifying checksum...
Installed cudamgr v0.5.8 to /var/tmp/visitor2/.local/bin/cudamgr
```

The musl build is the default `install.sh` artifact, so this also exercises the
`0.5.6` fix: glibc detection has to fall back to `ldd --version` on a musl binary.
It does — `doctor` reports `glibc 2.44` here, not "unknown".

```sh
cudamgr doctor
```

```
  OS: Arch Linux
  GPU: NVIDIA GeForce GTX 1650 (Compute 7.5)
  Driver: ✅ NVIDIA 620.85.02 — supports CUDA up to 13.5
  Compiler: ⚠️ GCC 16.2.1
  Admin: ℹ️  user, can sudo — CudaMgr installs to your home, no root needed
```

Then a real toolkit, on the released binary:

```sh
cudamgr install 12.6 --minimal -y     # 82.5 MB, 6 components, checksummed
cudamgr use 12.6.3
eval "$(cudamgr env 12.6.3)"
nvcc --version                        # Cuda compilation tools, release 12.6, V12.6.85
```

`list` then reports `12.6.3` under `~/.cudamgr/versions/` as `(selected)` and the
host's `/opt/cuda` 13.5 as `(active in PATH)` — separate rows, because they answer
separate questions. `list --json` emits exactly one envelope (`tool`, `version`,
`schema_version`, `command`, `ok`, `data`).

## The two lines that were wrong

Both were user-visible on the machine this ran on, and both were the kind of wrong
that reads as "this tool is confused about my system" rather than "this tool found a
problem".

**`Admin: ❌`.** The field is `euid == 0`. The user was in `wheel` with working
sudo, and CudaMgr installs entirely under `$HOME` — so the ❌ announced a
permission requirement that does not exist. It now reads
`ℹ️  user, can sudo — CudaMgr installs to your home, no root needed`, derived from
`/etc/group` membership of `wheel`/`sudo`/`admin` without spawning `sudo`. The JSON
field `has_admin_privileges` keeps its exact meaning, so no schema change.

**`sudo apt-get install -y g++-13` on Arch.** The too-new-GCC warning ended in that
command for every platform. There is no `apt-get` on this box, and — checked against
the Arch package API rather than assumed — no `gcc13` in the official repos either
(`gcc` is 16.2.1). The sentence now follows the package manager already detected:
the measured `apt` command on Debian/Ubuntu, "take it from the AUR or a container"
on Arch, distro-neutral elsewhere.

A third, smaller one: `list` marked a merely-*selected* version `(active)` while
marking the system toolkit `(active in PATH)` in the same output. It now says
`(selected)`, matching the vocabulary `current` already used. The JSON `active`
field is unchanged and now documented precisely in `docs/kb/json-schema.md`.

## The other subcommands, swept the same way

The launch schedule tells the user to demo `install`, `pin`, `env`, `current`,
`uninstall` end to end, so each was run against the published binary in the same
clean `HOME`: `pin` wrote the file, `env --shell github` exported `CUDA_HOME`,
`CUDA_PATH` and `LD_LIBRARY_PATH`, `init` emitted a hook, `cudnn list` correctly
reported "no cuDNN" with the exact command to add it, `uninstall 99.9` refused a
version that is not installed, and `uninstall 12.6.3` removed the tree *and*
cleared `active_version` in the registry, leaving `current` reporting "No active
version" with exit 0.

One bug came out of it, and it was not in any of those: `pin` a version, uninstall
it, then `cd` back into the directory. The pin still names the missing version, and
`env`/`current` failed with `Version not found: CUDA 12.6.3 is not installed` —
naming nothing the person did. Fixed in `0.5.10`; the error now names the
`.cuda-version` file, lists what is installed, and gives both ways out. Behaviour is
deliberately still a failure rather than a silent fallback (see
[invariants.md](../kb/invariants.md)), because the shell hook reruns it on every
`cd`.

## What this audit does not cover

- **A GPU compile.** This box has GCC 16, which CUDA 12.x cannot parse (the glibc
  wall is separate and also present at 2.44). The compile path is verified in
  `docs/kb/toolchain-compatibility.md` inside `ubuntu:24.04`, and by the setup
  action on a runner; not here.
- **Windows.** `tests/windows-wine/run.sh` executes the published `.exe` and is
  green, which closes "never executed", not "verified on Windows".
- **Living next to an existing `/opt/cuda`.** The host had CUDA 13.5 there;
  `install 12.6` correctly treated it as a separate version and put 12.6.3 in
  `$HOME`, and `list` shows both rows. What was not exercised is the mixed `PATH`
  state that results from activating one while the other is also reachable — only
  that `list` reports it honestly.

## How to repeat it

Any `HOME` directory works; the point is that it is empty.

```sh
rm -rf /var/tmp/visitor && mkdir -p /var/tmp/visitor
export HOME=/var/tmp/visitor
unset XDG_DATA_HOME XDG_CONFIG_HOME          # or the registry lookup leaks
curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh
export PATH="$HOME/.local/bin:$PATH"
cudamgr doctor && cudamgr install 12.6 --minimal -y && cudamgr use 12.6.3
eval "$(cudamgr env)" && nvcc --version
```

Unsetting `XDG_*` matters: with them set, `cudamgr` correctly reads a registry under
`XDG_DATA_HOME` and you end up testing the host's installs instead of a clean one.
That mistake produced one misleading reading while writing this document.
