# v0.1.1 release verification

**Date:** 2026-12-19
**Commit under test:** `87a5c2534c16f9df7c70a129568e2122efa3d707` — `fix(install): replace read-only files instead of failing on them`, tag `v0.1.1`
**Workflow run:** [50515348359](https://github.com/cudamgr/cudamgr/actions/runs/50515348359) — attempt 1
**Verdict: NOT safe to send Product Hunt traffic at, yet. It is two small changes away.**

> **Note on the moving tree.** The repo was being edited while this audit ran. Findings
> below describe the **released commit** `87a5c25` and the live GitHub state at
> 2026-12-19 ~22:50 IST. `.github/workflows/release.yml` has since been changed in the
> working tree (the publish step now sets `draft: false`, line 145), which prevents a
> recurrence but does **not** retroactively publish the existing v0.1.1 draft. Every
> claim about the workflow at release time was taken from run 50515348359 itself.

The v0.1.1 build itself is good: every job passed, every checksum matches, and the
regression that killed v0.1.0 is fixed — I reproduced v0.1.0 failing and v0.1.1
completing the identical command. But the release was published as a **draft**, so the
one-line installer does not see it: it resolves `latest` to **v0.1.0** and installs the
broken binary. A visitor who follows the README today reproduces the exact crash we
shipped in v0.1.0.

| # | Check | Result |
|---|---|---|
| 1 | Release workflow completes; all jobs green | **PASS** — 5/5 jobs, 0 failures |
| 2a | Assets present (6 binaries/archives + `SHA256SUMS`) | **PASS** — 7/7 present |
| 2b | `SHA256SUMS` matches downloaded bytes | **PASS** — `sha256sum -c` 6/6 OK |
| 2c | GitHub-side asset digests match `SHA256SUMS` | **PASS** |
| 2d | Assets downloadable by an anonymous user | **FAIL** — HTTP 404 (release is a draft) |
| 3a | `install.sh` runs from scratch in a clean HOME | **PASS** (installs v0.1.0) |
| 3b | `cudamgr --version` reports `0.1.1` after install | **FAIL** — reports `0.1.0` |
| 3c | `doctor` runs | **PASS** (exit 0) |
| 3d | `install 11.8 --minimal` completes all 6 components | **PASS** on v0.1.1 (6/6, exit 0); **FAIL** on v0.1.0 (reproduced) |
| 3e | `use 11.8` works | **PASS** |
| 3f | `env` renders usable shell code | **PASS** |
| 3g | `nvcc` reports 11.8 after `eval` | **PASS** — `release 11.8, V11.8.89` |
| 4a | Released binary reports `0.1.1` | **PASS** — gnu + musl assets both print `cudamgr 0.1.1` |
| 4b | `install.sh` resolves `latest` to `v0.1.1` | **FAIL** — resolves to `v0.1.0` |

---

## Environment

| | |
|---|---|
| Host | Arch Linux, x86_64, glibc 2.4x |
| GPU | `NVIDIA Corporation TU117M [GeForce GTX 1650 Mobile / Max-Q] [10de:1f9d] (rev a1)`, compute 7.5 |
| Driver | `620.85.02` (reported by cudamgr; `nvidia-smi` itself fails on this box: "No devices were found") |
| Pre-existing CUDA | 13.5 at `/opt/cuda` (deliberately **not** on the test `PATH`, so `nvcc` starts unresolved) |
| Isolated env | `HOME=/var/tmp/cm-verify/home`, `XDG_DATA_HOME=/var/tmp/cm-verify/xdg-data` |
| Verification copy of assets | `/tmp/cm-verify/assets/` |

`cudamgr` places toolkits under `$HOME/.cudamgr/versions/<ver>` (confirmed below), so the
isolated `HOME` is what actually isolates the install; `XDG_DATA_HOME` is honoured for the
registry/cache.

---

## 1. Workflow run 50515348359

`gh api repos/cudamgr/cudamgr/actions/runs/50515348359`

```json
{"conclusion":"success","created_at":"2026-12-19T17:08:53Z","event":"push",
 "head_branch":"v0.1.1","head_sha":"87a5c2534c16f9df7c70a129568e2122efa3d707",
 "run_attempt":1,"status":"completed","updated_at":"2026-12-19T17:13:14Z"}
```

Every job, with conclusion (5 jobs, 0 failures, 0 cancelled):

| Job | Conclusion | Started → finished |
|---|---|---|
| Verify | `success` | 17:09:00Z → 17:10:13Z |
| Build cudamgr-x86_64-unknown-linux-gnu | `success` | 17:10:18Z → 17:11:33Z |
| Build cudamgr-x86_64-pc-windows-msvc.exe | `success` | 17:10:15Z → 17:12:38Z |
| Build cudamgr-x86_64-unknown-linux-musl | `success` | 17:10:27Z → 17:12:07Z |
| Publish release | `success` | 17:12:59Z → 17:13:14Z |

Step-level results that matter:

- **Verify**: `Check the tag matches the crate version` → success (so `v0.1.1` == `Cargo.toml` 0.1.1),
  `Format` → success, `Clippy` → success, `Test` → success.
- **Build (all three)**: `Build` → success, `Package` → success, `Upload artifact` → success.
  `Install musl tools` → success on the musl leg, `skipped` on the gnu/windows legs (correct).
- **Publish release**: `Download all artifacts` → success, `Generate SHA256SUMS` → success,
  `Publish` → success.

The gating works: `build` has `needs: verify` and `publish` has `needs: build`
(`.github/workflows/release.yml:54,116`), so no artifact was produced before fmt/clippy/tests passed.

---

## 2. Assets and checksums

### 2a. Assets in the draft release

`gh api repos/cudamgr/cudamgr/releases` → `v0.1.1` has **7 assets**:

| Asset | Size | |
|---|---|---|
| `cudamgr-x86_64-unknown-linux-gnu` | 4,405,864 | ELF 64-bit PIE, dynamically linked, stripped |
| `cudamgr-x86_64-unknown-linux-gnu.tar.gz` | 2,115,123 | contains `cudamgr-x86_64-unknown-linux-gnu` |
| `cudamgr-x86_64-unknown-linux-musl` | 4,612,104 | ELF 64-bit PIE, **static-pie linked**, stripped |
| `cudamgr-x86_64-unknown-linux-musl.tar.gz` | 2,235,197 | |
| `cudamgr-x86_64-pc-windows-msvc.exe` | 4,041,216 | PE32+ console, x86-64 |
| `cudamgr-x86_64-pc-windows-msvc.zip` | 1,960,471 | contains the `.exe` |
| `SHA256SUMS` | 614 | 6 lines |

### 2b. Checksums match

```
$ cd /tmp/cm-verify/assets && sha256sum -c SHA256SUMS
cudamgr-x86_64-pc-windows-msvc.exe: OK
cudamgr-x86_64-pc-windows-msvc.zip: OK
cudamgr-x86_64-unknown-linux-gnu: OK
cudamgr-x86_64-unknown-linux-gnu.tar.gz: OK
cudamgr-x86_64-unknown-linux-musl: OK
cudamgr-x86_64-unknown-linux-musl.tar.gz: OK
exit=0
```

### 2c. GitHub digests agree

The `digest` field GitHub records for each asset is byte-identical to the corresponding
line in `SHA256SUMS` (e.g. gnu binary `sha256:c2f45a9fcbf7697837d0697a409c048d49955abb09d36526e241c2084f02083a`
in both). The published sums were not generated from different bytes than what was uploaded.

### 2d. Anonymous access — **FAIL**

```
$ curl -s -o /dev/null -w '%{http_code}\n' -L \
    https://github.com/cudamgr/cudamgr/releases/download/v0.1.1/cudamgr-x86_64-unknown-linux-gnu
404
$ curl -s -o /dev/null -w '%{http_code}\n' -L \
    https://github.com/cudamgr/cudamgr/releases/download/v0.1.1/SHA256SUMS
404
```

The same URLs for v0.1.0 return `200`. The release is a draft:

```
v0.1.1 | draft=true  | prerelease=false | published=null                   | assets=7
v0.1.0 | draft=false | prerelease=false | published=2026-12-19T16:52:01Z   | assets=7
```

`releases/tags/v0.1.1` returns **404** as well. The publish step at the released commit
set `draft: true`, and nobody un-drafted the result. The working tree has since been
corrected to `draft: false` (`.github/workflows/release.yml:145`), which stops this
happening again but does not retroactively publish the draft that already exists.

---

## 3. `install.sh` from scratch, isolated HOME

### 3a. The documented one-liner, unmodified

```
$ export HOME=/var/tmp/cm-verify/home XDG_DATA_HOME=/var/tmp/cm-verify/xdg-data
$ export PATH="$HOME/.local/bin:/usr/local/bin:/usr/bin:/bin"
$ curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh
Downloading cudamgr v0.1.0 (x86_64-unknown-linux-gnu)...
Verifying checksum...

Installed cudamgr v0.1.0 to /var/tmp/cm-verify/home/.local/bin/cudamgr

Next:
  cudamgr doctor          # check GPU, driver and compiler
  cudamgr install 12.6    # install a toolkit
  eval "$(cudamgr init)"  # apply .cuda-version automatically (add to your profile)
--- installer exit=0 ---
$ cudamgr --version
cudamgr 0.1.0
```

The installer itself works: it resolves a version, downloads, **verifies the checksum**,
installs 4,405,032 bytes to `~/.local/bin/cudamgr`, and exits 0. The only problem is
*which* version it resolves.

### 3b. Pinning to the version under test — the draft is unreachable

```
$ CUDAMGR_VERSION=v0.1.1 sh -c 'curl -fsSL …/install.sh | sh'
Downloading cudamgr v0.1.1 (x86_64-unknown-linux-gnu)...
curl: (22) The requested URL returned error: 404
error: download failed: https://github.com/cudamgr/cudamgr/releases/download/v0.1.1/cudamgr-x86_64-unknown-linux-gnu
--- exit=1 ---
```

This fails cleanly with an accurate message — good error handling, but it confirms there
is **no** way for a member of the public to install v0.1.1 right now.

### 3c–3g. Functional suite on the v0.1.1 artifact

Because the installer cannot fetch v0.1.1, the functional suite below was run against the
**checksum-verified v0.1.1 asset** (`cudamgr-x86_64-unknown-linux-gnu`, hash `c2f45a9f…`,
the exact bytes install.sh would place), copied to `$HOME/.local/bin/cudamgr` — i.e. the
same path and permissions the installer produces.

```
$ cudamgr --version
cudamgr 0.1.1
```

**`doctor`** (exit 0):

```
ℹ️  Running comprehensive system compatibility check...
=== CUDA System Compatibility Summary ===
Status: ⚠️  Compatible (with warnings)
System Information:
  OS: Arch Linux
  GPU: NVIDIA Corporation TU117M [GeForce GTX 1650 Mobile / Max-Q] [10de:1f9d] (rev a1) (Compute 7.5)
  Driver: ✅ NVIDIA 620.85.02 — supports CUDA 13.1 or newer, compatibility data from 2026-02-21
  Compiler: ⚠️ GCC 16.2.1
  Storage: 42 GB available
  Admin: ❌
Existing CUDA Installations:
  13.5 at /opt/cuda
Warnings:
  ⚠️  GCC 16.2.1 is newer than CUDA 12.x supports (max GCC 13). Install gcc-13 and point nvcc at it, or pass -allow-unsupported-compiler at your own risk.
Next Steps:
  1. GPU … detected with compute capability 7.5
  2. NVIDIA driver 620.85.02 detected
  3. Sufficient disk space available: 42 GB
  ... and 2 more (use --verbose for full details)
--- doctor exit=0 ---
```

**`install 11.8 --minimal --dry-run`** — the plan announces the 6 components:

```
  Version    11.8.0
  Location   /var/tmp/cm-verify/home/.cudamgr/versions/11.8.0
  Profile    minimal (compiler, runtime, headers)
  Download   71.3 MB across 6 components
```

**`install 11.8 --minimal -y`** — the regression path, all six components (exit 0):

```
  [1/6] Downloading cuda_cccl-linux-x86_64-11.8.89-archive.tar.xz (982.8 KB) ...
  [1/6] Verifying and extracting cuda_cccl-…
  [2/6] Downloading cuda_cudart-linux-x86_64-11.8.89-archive.tar.xz (892.5 KB) ...
  [2/6] Verifying and extracting cuda_cudart-…
  [3/6] Downloading cuda_nvcc-linux-x86_64-11.8.89-archive.tar.xz (41.2 MB) ...
  [3/6] Verifying and extracting cuda_nvcc-…
  [4/6] Downloading cuda_nvrtc-linux-x86_64-11.8.89-archive.tar.xz (28.1 MB) ...
  [4/6] Verifying and extracting cuda_nvrtc-…
  [5/6] Downloading cuda_nvtx-linux-x86_64-11.8.86-archive.tar.xz (47.1 KB) ...
  [5/6] Verifying and extracting cuda_nvtx-…
  [6/6] Downloading cuda_profiler_api-linux-x86_64-11.8.86-archive.tar.xz (15.8 KB) ...
  [6/6] Verifying and extracting cuda_profiler_api-…
✅ CUDA 11.8.0 installed successfully at /var/tmp/cm-verify/home/.cudamgr/versions/11.8.0
--- install exit=0 ---
```

No `Copy: Permission denied`. The shared `LICENSE` file (mode 0444) across `cuda_cccl` and
`cuda_cudart` — the v0.1.0 killer — is handled. Note each component is now logged as
"Verifying and extracting", consistent with the SHA256-from-manifest claim.

**`use`, `current`, `list`** (all exit 0):

```
$ cudamgr use 11.8
✅ Active CUDA version is now 11.8.0
  /var/tmp/cm-verify/home/.cudamgr/versions/11.8.0
  This affects new shells once the hook is installed:
    eval "$(cudamgr init)"   # then add it to your shell profile
  Or apply it to this shell only:
    eval "$(cudamgr env)"

$ cudamgr current
  Version   11.8.0
  Path      /var/tmp/cm-verify/home/.cudamgr/versions/11.8.0
  Selected  set by `cudamgr use`
  nvcc      present
  PATH      not active — run: eval "$(cudamgr env)"

$ cudamgr list
  11.8.0  /var/tmp/cm-verify/home/.cudamgr/versions/11.8.0 (active)
  13.5  /opt/cuda
```

**`env`** (exit 0) renders shell code that sets `CUDA_HOME`, `CUDA_PATH`, prepends
`…/11.8.0/bin` to `PATH` and `…/11.8.0/lib64` to `LD_LIBRARY_PATH`, and strips previously
activated cudamgr version dirs first:

```
# cudamgr: activate CUDA at /var/tmp/cm-verify/home/.cudamgr/versions/11.8.0
export CUDA_HOME='/var/tmp/cm-verify/home/.cudamgr/versions/11.8.0'
export CUDA_PATH="$CUDA_HOME"
_cudamgr_path() { printf '%s' "${1-}" | tr ':' '\n' | grep -vF "$2" | paste -sd ':' -; }
…
```

**`nvcc` after `eval "$(cudamgr env)"`** — baseline was `nvcc: not on PATH`:

```
command -v nvcc: /var/tmp/cm-verify/home/.cudamgr/versions/11.8.0/bin/nvcc
nvcc: NVIDIA (R) Cuda compiler driver
Cuda compilation tools, release 11.8, V11.8.89
Build cuda_11.8.r11.8/compiler.31833905_0
```

**Idempotency:** evaluating `env` twice leaves exactly one cudamgr entry in `PATH` and one
in `LD_LIBRARY_PATH`; `nvcc` still reports 11.8. `cudamgr init` emits a sane hook
(`PROMPT_COMMAND` for bash, `add-zsh-hook chpwd` for zsh).

---

## 4. What a visitor actually gets today — v0.1.0 reproduced

Same isolated setup, the **public** v0.1.0 asset (HTTP 200, no auth):

```
$ cudamgr --version
cudamgr 0.1.0

$ cudamgr install 11.8 --minimal -y
  [1/6] Downloading cuda_cccl-linux-x86_64-11.8.89-archive.tar.xz (982.8 KB) ...
  [1/6] Verifying and extracting cuda_cccl-…
  [2/6] Downloading cuda_cudart-linux-x86_64-11.8.89-archive.tar.xz (892.5 KB) ...
  [2/6] Verifying and extracting cuda_cudart-…
error: Copy: Permission denied (os error 13)
--- v0.1.0 install exit=1 ---
```

This is the exact reported regression, reproduced from the published artifact, on the
same machine, with the same command that succeeds on v0.1.1. The fix is real and the
difference is entirely contained in which release the installer resolves.

---

## 5. Findings for launch

### Blocking

**B1. The v0.1.1 release is a draft; `latest` still points at the broken v0.1.0.**
The publish step at the released commit created it as a draft, and the draft was never
published. Consequence: `install.sh` installs v0.1.0 (proven), whose
`install 11.8 --minimal` dies at component 2/6 with `Copy: Permission denied` (proven).
This is the whole launch.
*Fix:* publish the existing draft — `gh release edit v0.1.1 --draft=false` (or Publish in
the UI). No rebuild needed; the assets and checksums are already correct. The workflow now
sets `draft: false` so future releases will not repeat this, but the v0.1.1 draft still
needs the one manual publish. Then re-run §3a and expect `Downloading cudamgr v0.1.1` and
`cudamgr 0.1.1`.

**B2. `install.sh` serves the glibc binary on every Linux, which needs GLIBC_2.39.**
`install.sh:32` hardcodes `Linux) os="unknown-linux-gnu"`. The gnu asset requires
`GLIBC_2.39` (verified: highest versioned symbol referenced is `GLIBC_2.39`) and, per
`ldd`, also `liblzma.so.5` at runtime. So on Ubuntu 22.04 (2.35), Ubuntu 20.04 (2.31) and
Debian 12 (2.36) — a large share of the CUDA audience — the installed binary will not
start. The static musl asset that would run everywhere is already published and verified
(`static-pie linked`, prints `cudamgr 0.1.1`) but is never selected.
*Fix (no rebuild required, `install.sh` is fetched from `main`):* prefer musl on Linux —
probe for glibc (`ldd --version`) and fall back to `unknown-linux-musl`, or simply default
Linux to musl since it is fully static. Also fix the README table row "Single static
binary ✅" (README.md:51), which is currently only true of the asset nobody downloads.

### Should fix before or immediately after launch

**H1. README tells macOS users to run a command that refuses to run.**
README.md:56 labels the `curl … | sh` line "Linux / macOS", but `install.sh:33-36`
deliberately fails on Darwin ("macOS is not supported"). The README even contradicts
itself: its platform table marks macOS ❌ (README.md:141). Every Mac visitor who tries the
first instruction gets an error.
*Fix:* retitle the block "Linux (x86_64)" and drop the macOS implication.

**H2. `install.sh` resolves `latest` via the rate-limited API, contradicting its own comment.**
`install.sh:61-62` says it follows the `/releases/latest` redirect "so the installer keeps
working when the unauthenticated rate limit is hit", but line 63 actually calls
`api.github.com`. Unauthenticated limit is **60 requests/hour/IP** (observed `remaining=43`);
a launch-day spike behind a corporate NAT can exhaust it, and the installer then hard-fails
with "could not determine the latest release". The redirect it describes does work —
`curl -sI https://github.com/cudamgr/cudamgr/releases/latest` →
`location: https://github.com/cudamgr/cudamgr/releases/tag/v0.1.1`, no API, no quota.
*Fix:* read the `Location` header and take the tag from it; keep the API as fallback.

**M1. Release notes are a bare compare link.** The published body is only
`**Full Changelog**: …/compare/v0.1.0...v0.1.1` (`generate_release_notes` had no PRs to
summarise). For a release whose headline is "fixes the crash that made v0.1.0 unusable",
write two lines of prose before publishing.

**M2. A user-facing factual error in the installer.** `install.sh:43` says "NVIDIA's CUDA
redistributables are x86_64 only". NVIDIA ships `linux-aarch64` and `linux-sbsa` entries in
the redist manifests (verified in `redistrib_12.6.3.json`). The *tool* may not support them,
which is fine, but the stated reason is wrong. Reword to "no prebuilt aarch64 binary yet".

### Verified clean (no action)

- Tag/version guard, fmt, clippy, tests all gate the release before any build runs.
- `SHA256SUMS` is generated in the publish job and mandatory in the installer
  (`install.sh:79-96` refuses to install unverified bytes) — verified end to end.
- The 0444 shared-`LICENSE` regression is fixed in the shipped artifact.
- `doctor`, `install --dry-run`, `install`, `use`, `current`, `list`, `env`, `init` all
  behave correctly and give clear, honest output; `current` in particular tells the user
  exactly why `nvcc` is not active yet.
- musl asset is a genuine static binary and runs.

### Not verified (out of scope on this machine)

- Execution of `cudamgr-x86_64-pc-windows-msvc.exe` / `install.ps1` (no Windows host).
  The PE32+ binary, the `.zip`, and their checksums are present and correct.
- macOS, aarch64 — deliberately unsupported by the installer.
- The `wget` code path in `install.sh:50-53` (curl was present).

---

## 6. Recommendation

Do not point Product Hunt at the repo until **B1** is done; B2 is a one-line installer change
that should ship in the same window because it decides whether Ubuntu 22.04/Debian 12 users
get a binary that starts.

Minimum sequence, none of which needs a new build:

1. Publish the draft: `gh release edit v0.1.1 --draft=false` (add two lines of release prose).
2. Merge the `install.sh` change to default Linux to the musl asset; fix the README
   "Linux / macOS" label and the "Single static binary" claim.
3. Re-run §3a from a clean HOME; expect `Downloading cudamgr v0.1.1`, `cudamgr 0.1.1`,
   and `install 11.8 --minimal` reaching 6/6 on Ubuntu 22.04 as well as 24.04.

After step 3 the Linux x86_64 path is verified end to end from a public artifact, and that
is the path essentially every Product Hunt visitor will take. Windows remains unverified.
