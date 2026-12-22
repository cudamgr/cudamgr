# Platforms

What differs between the platforms CudaMgr builds for, and, more importantly, which
claims are actually backed by a run. The short version: **Linux x86_64 has been run;
Windows has not.** Everything about Windows here comes from reading the code and from
`docs/audits/windows.md`, which was itself written on a Linux host
(`docs/audits/windows.md:6-13`).

## Target selection is compiled in

The redist platform key is chosen at compile time: `windows-x86_64` on Windows,
`linux-x86_64` everywhere else (`src/install/redist.rs:15-19`). `host_is_supported` is
`cfg!(target_arch = "x86_64")` (`redist.rs:25-27`), asserted by
`host_support_is_reported` (`redist.rs:559`). Both the install path
(`install/mod.rs:59-67`) and `download` (`commands.rs:1346-1352`) call it before any
network work, and refuse with the host's actual `arch-os`.

## aarch64: two NVIDIA keys, one build

ARM ships since `0.5.12`. The binary is one `aarch64-unknown-linux-musl` artifact; what
differs per machine is the redistributable it resolves.

NVIDIA publishes **two** ARM platform keys and they are not interchangeable. For 12.6.3,
`cuda_nvcc` is 45.54 MB under `linux-aarch64` (Tegra/Jetson) and 43.94 MB under
`linux-sbsa` (Grace, GH200). `platform_candidates()` (`install/redist.rs`) returns
`["linux-aarch64", "linux-sbsa"]` in that order and takes the first key each component
carries, which is the same order and the same fallback `install/cudnn.rs` has used since
cuDNN support landed. An unknown host gets an empty list, not a guess: fetching x86_64
artifacts for an architecture nobody checked is how you ship a toolkit that cannot run.

**Measured, not assumed** (2026-12-20, `0.5.11` build of this code under
`qemu-aarch64-static` on an x86_64 Arch host):

- The dry run reports `download_bytes: 80784272`. That is exactly the sum of the six
  `--minimal` components under `linux-aarch64` in `redistrib_12.6.3.json`; x86_64 is
  86502196 and `linux-sbsa` is 77956172, so the number identifies the platform.
- A real `install 12.6 --minimal -y` fetched six `*-linux-aarch64-*` archives, verified
  each checksum, and left `bin/nvcc` as `ELF 64-bit LSB executable, ARM aarch64`.
- That installed `nvcc`, bind-mounted into an `ubuntu:24.04` `--platform linux/arm64`
  container, printed `Cuda compilation tools, release 12.6, V12.6.85`. It cannot run
  directly on the x86 host. `/lib/ld-linux-aarch64.so.1` does not exist here, which is
  the host's limit, not the toolkit's.
- `cudnn install 9.5 --cuda 12.6.3 --dry-run` on the ARM binary resolves
  `cudnn-linux-aarch64-9.5.1.17_cuda12-archive.tar.xz` (744.7 MB), so the cuDNN
  candidates list reaches ARM too. Only the *plan* is verified for ARM, the 744 MB
  install itself has not been run, so the x86_64-only caveat on the completed cuDNN
  path still stands.

The release job builds it in `messense/rust-musl-cross:aarch64-musl` rather than with the
runner's `gcc-aarch64-linux-gnu`, because the latter links against the builder's glibc
(2.39 on `ubuntu-latest`) and would not start on an older ARM distro, the same reason the
x86_64 build is musl.

Before `0.5.12`, `install.sh` refused aarch64 and said NVIDIA ships x86_64 only. That was
false; the audit had recorded it as an open item (M2). Both the refusal and the message are
gone.

## musl or gnu, and the glibc floor

Linux ships two artifacts with different runtime requirements, and `install.sh` chooses
between them:

| `CUDAMGR_LIBC` | Asset | Runtime |
|---|---|---|
| unset (default) | `cudamgr-x86_64-unknown-linux-musl` | static-pie, no runtime deps |
| `gnu` | `cudamgr-x86_64-unknown-linux-gnu` | glibc 2.39+, plus `liblzma.so.5` |

Selection is `install.sh:38-42`, defaulting to musl. The gnu requirements were measured,
not assumed: the audit read the highest versioned symbol (`GLIBC_2.39`) and `ldd` output
off the published v0.1.1 gnu asset on an Arch x86_64 host, 2026-12-19
(`docs/audits/release-v0.1.1.md`, finding B2). Consequence: Ubuntu 22.04 (2.35), Debian 12
(2.36) and RHEL 9 cannot start the gnu build, which is why musl is the default
(`docs/kb/invariants.md:89-96`). CI keeps the claim honest by testing on `ubuntu-22.04`
as well as `ubuntu-latest` (`.github/workflows/ci.yml:25-28`); the release builds both
artifacts (`.github/workflows/release.yml:60-68`).

## macOS is out of scope

`install.sh:44-47` fails on `Darwin` with "NVIDIA does not publish a modern CUDA toolkit
for it", there is no macOS target in the release matrix
(`.github/workflows/release.yml:59-71`), and the README platform table says ❌
(`README.md:143`). Nothing in `src/` special-cases macOS. Do not describe it as
"unsupported for now", there is no path to support it.

## What Windows does differently

| Area | Windows | Unix | Where |
|---|---|---|---|
| Artifacts | `.zip` per component | `.tar.xz` | `redist.rs:15-19`, `install/mod.rs:295-298` |
| `nvcc` name | `nvcc.exe` | `nvcc` | `install/mod.rs:272-278`, `commands.rs:1002` |
| `lib64` | none; the symlink is compiled out | `lib64 -> lib` | `install/mod.rs:513-522` |
| Shell | always PowerShell | `$SHELL` | `session.rs:42-57` |
| `PATH` | written to `HKCU\Environment`, type preserved | printed for `eval` | `path.rs:98-136` |
| `use` | also updates the user `PATH` | only prints advice | `commands.rs:806-823` |
| State | `%USERPROFILE%\.cudamgr`, registry inside it | `~/.cudamgr`, registry inside it | `types.rs:38-67`, `registry.rs:24-34` |
| Installer | `install.ps1`, `%LOCALAPPDATA%\cudamgr\bin` | `install.sh`, `~/.local/bin` | `install.ps1:33-37`, `install.sh:17` |

The `PATH` write is the delicate one: `write_user_path` (`path.rs:42-64`) rebuilds the
value as `REG_EXPAND_SZ` by hand when the original was expandable or carries a `%VAR%`
reference, because `winreg`'s `set_value` always stamps `REG_SZ` (see "PATH is rewritten
without changing its registry type" in [invariants.md](invariants.md), the old
line-number citation here pointed at the driver rule). `is_cuda_in_path` and `doctor`'s security probe both go
through `PathManager::get_current_path`, which on Windows returns the **union** of
`HKCU\Environment` and the running process's copy (`path.rs`, `path_configuration_from` in
`security.rs`). Reading only the registry was the bug: `use` writes the registry, the
write cannot reach the already-running shell, so `use` said "added to your PATH" and
`current`, from that same shell, said "not on PATH" a second later. Reading only the
process environment is the mirror image of the same bug on a fresh terminal. The union
is the only answer that is true for both questions.

## The release exe must not need the VC++ redistributable

Rust's `x86_64-pc-windows-msvc` target links the C runtime **dynamically** by
default, so a plain `cargo build --release` produces an exe whose import table
names `VCRUNTIME140.dll`. That file is not part of a fresh Windows install, it
arrives with the Visual C++ Redistributable, which is common but not guaranteed.
On a machine without it the process dies before `main` with

```
The code execution cannot proceed because VCRUNTIME140.dll was not found.
```

which is the worst possible first impression, and this was true of every release
up to `0.5.6`: nobody had executed the `.exe`, so nobody saw it. It is visible
without Windows, from the artifact:

```
$ objdump -p cudamgr-x86_64-pc-windows-msvc.exe | grep 'DLL Name'
    DLL Name: VCRUNTIME140.dll        <-- remove this
    DLL Name: api-ms-win-crt-heap-l1-1-0.dll
    ...
```

The fix is one flag, `-C target-feature=+crt-static`, which links the runtime in
and drops the whole `api-ms-win-crt-*` set with it. `release.yml` sets it in the
matrix entry for the Windows target only, and the packaging step asserts the name
is gone before the asset is uploaded, a byte-level `grep -a`, because the import
table is plain strings and the runners do not all put `dumpbin` on `PATH`.

Confirmed on the `0.5.7` artifact, the import table is now Windows system DLLs
only:

```
advapi32, api-ms-win-core-synch-l1-2-0, bcrypt, bcryptprimitives,
crypt32, kernel32, ntdll, ole32, shell32, ws2_32
```

`VCRUNTIME140` and the `api-ms-win-crt-*` set are both gone. The exe still has
not been *executed* under Windows, so this is not proof that it works, it is
proof that it can no longer fail for the most likely reason on a clean machine,
which is the difference between a bug report on launch day and none.

Two consequences worth knowing:

- Anything the `cc` crate builds for that target sees `CARGO_CFG_TARGET_FEATURE`
  and picks `/MT` too, which is what keeps static linking consistent. Setting
  `RUSTFLAGS` in the step's `env` (not globally) keeps Linux builds unaffected.
- `+crt-static` on MSVC is safe for an ordinary binary; it becomes awkward only
  for a `cdylib` or for code that must share a heap with a host process. Neither
  applies here.

## Compiling Windows code without a Windows machine

`#[cfg(windows)]` blocks are invisible to a Linux `cargo check`, which is how a
clippy error in `make_deletable` reached `main` and failed the `windows-latest`
job. Do not push Windows-only code on the strength of reading it. There is a local
gate:

```bash
# once
sudo pacman -S mingw-w64-gcc          # ~305 MB, provides x86_64-w64-mingw32-gcc
rustup target add x86_64-pc-windows-gnu

# every time you touch #[cfg(windows)]
cargo check  --target x86_64-pc-windows-gnu
cargo clippy --target x86_64-pc-windows-gnu --all-targets -- -D warnings
```

This compiles every `#[cfg(windows)]` path, the registry reads, the
`FILE_ATTRIBUTE_READONLY` handling, the `winreg` calls, the `wmic`/CIM parsers. It
does **not** run them: a passing cross-check means the code built, never that it
behaved. Proved useful immediately, it reproduces the exact
`permissions_set_readonly_false` error that failed CI, in about 30 seconds.

Two limits worth knowing:

- CI builds `x86_64-pc-windows-msvc`, this builds `…-gnu`. Anything behind
  `#[cfg(target_env = "msvc")]` is still only checked by CI. Nothing in this crate
  is gated that way today.
- It is a *compiler*, not a machine. The registry contents, Defender's lock on a
  freshly written file, and whether 20–160 ms is long enough to beat it are all
  still unmeasured. Those need the VM in `LAUNCH.md`.

## Verified, unverified, and how to tell

**Backed by a real run on Linux:** the release audit installed v0.1.1 into an
isolated `HOME` and ran `doctor`, `install 11.8 --minimal` to 6/6, `use`,
`current`, `list`, `env` and `init`, checking `nvcc --version` after `eval`
(`docs/audits/release-v0.1.1.md` §3a-3g). `CI` runs the suite on `ubuntu-latest`
**and** `ubuntu-22.04`, the latter to catch accidental use of a newer glibc
symbol before a user on 22.04 hits it.

**Backed by a real run on Windows:** since 0.6.20 the `upstream` workflow installs
CUDA 12.6.3 from NVIDIA's servers on `windows-latest`, then verifies it: `nvcc.exe` runs,
the header and `cudart64_12.dll` are where `verify` looks, `env --shell powershell`
activates it in a real pwsh, and the `$PROFILE` hook parses and fires on `Set-Location`.
Measured 2026-12-21: 21 s to install, 799 MB on disk. Compiling a kernel there is refused
by nvcc because the image's MSVC (19.52) is newer than CUDA 12.6 supports, so "Windows
compile" is still unverified rather than broken.

`CI` also runs `cargo test` on `windows-latest`,
which executes **263 tests** there (263 lib plus the integration suites as of `0.6.21`) and passes.
This section used to say "compiled but not executed", and that was wrong, the
`cfg(windows)` code paths are executed, on real Windows, on every push. The
distinction that remains is between *a test process* and *a user's machine*:
nothing in CI has a GPU, a CUDA toolkit, or an interactive PowerShell profile, so
the installer, the registry writes and the PowerShell rendering are exercised by
tests rather than by a person installing the product.

**Backed by a real run, off Windows:** `install.ps1`, executed under PowerShell 7
on an Ubuntu runner by `tests/install-ps1/run.sh` against the current release's
asset and `SHA256SUMS`. It installs, it verifies the hash, it reaches the
`ExpandString` branch, and it refuses a corrupt asset, a missing `SHA256SUMS` and
a sums file with no entry for the asset, leaving no binary behind in each case.

**Executed, but under Wine:** the published `.exe`, by
`tests/windows-wine/run.sh` (`windows-binary`, weekly and on demand). It starts,
prints its version, emits one valid `--json` envelope, recognises a Windows host,
and, the assertion that matters. `init` renders a **PowerShell** hook, so the
`cfg(windows)` branch in `src/config/session.rs` is the one that runs. Before
`0.5.7` this binary would not have started at all on a machine without the VC++
redistributable.

Two checks were added in 0.21.0 for decisions that only print differently on
Windows. `current --json` must carry `path_shadow` (a Windows `PATH` is ordered
like any other, and the walk looks for `nvcc.exe`) and must **not** carry
`lib_shadow` (the DLL loader does not read `LD_LIBRARY_PATH`, and the check
declines to guess). And `list --available --json` must serialize `runnable` as
`null` when there is no `nvidia-smi` to ask, because on a real Windows box with a
GPU that same field becomes `true` or `false`, and a careless `null` read as
`true` is how a CI job asserts something it never checked.

Wine is not Windows and this does not pretend otherwise: it closes "never
executed", not "verified on Windows".

**Backed by a real run in a real PowerShell:** the scripts we print for Windows are now
parsed and executed by `pwsh` 7.7.1, locally and in CI (`tests/pwsh/run.sh`, the `shells`
job). That found three bugs that had shipped and passed every substring assertion: the
`$PROFILE` hook did not parse at all (`'cudamgr' env` without the call operator), the
activation split `PATH` on `;` regardless of platform, and it assigned `$env:Path`, which
is a different variable from `PATH` off Windows. The guard executes the activation and
checks that `PATH` grew by one, kept its existing entries, and is idempotent.

**Not backed by any run:** those same writes against a *live* `HKCU\Environment`
that something else also mutates, a real GPU, and
`install.ps1` on a real Windows machine where the registry provider is real rather
than mocked. `LAUNCH.md:44-56` says this directly, and `docs/audits/windows.md:6-13`
records that the audit host had no Windows machine, no PowerShell and no GPU. A
Windows VM with a GPU is the remaining gap, and it is the only way to close it.

**What the tests actually do.** The PowerShell tests (`session.rs:614-729`) are Rust
models: a small `-like` matcher (`:563-585`) and a reimplementation of the filter
(`:590-604`) applied to the string the emitter produced. They prove the *text* is
right-shaped and idempotent; they do not prove PowerShell accepts it.
`write_user_path` and `user_path_is_expandable` (`path.rs:29-64`) have **no test at all**
, the module's only test covers `has_expansion_reference` (`path.rs:227-247`). Windows CI
runs `cargo test` on `windows-latest` (`.github/workflows/ci.yml:29`, `:59-60`), so those
`cfg(windows)` branches compile and any test that reaches them runs; nothing calls them
from a test.

## The Windows audit, by ID

`docs/audits/windows.md` rates 25 findings, W-01…W-25, against v0.1.1. Its line numbers
describe that revision, not this tree, re-anchor by ID. Status as read here:

- **Fix visible in the tree, with a test:** W-01 (single-statement PowerShell payload,
  `session.rs:290-306`, test `:614`), W-03 (`powershell_wildcard_escape`,
  `session.rs:171-180`, test `:652`), W-07 (`2>$null`, `session.rs:350`, test `:722`).
- **Fix visible, but nothing tests it:** W-02 (`write_user_path`, `path.rs:42-64`;
  `install.ps1:98-114`).
- **Fix visible in the installer:** W-04 (TLS 1.2 floor, `install.ps1:23-29`), W-05
  (`-UseBasicParsing` in the documented one-liner, `install.ps1:3`, `README.md:62`).
- **Still plainly true in unchanged files:** W-06 (no `cmd` dialect and
  `detect()` returns `Pwsh` on Windows, `session.rs:42-45`), W-10 (`clear_existing` only
  unlinks, `install/mod.rs:581-595`), W-11 (no console code page or VT call anywhere in
  `src/`), W-14 (`lib64` compiled out, `install/mod.rs:521-522`), W-16 (POSIX `eval`
  advice printed on every platform, `commands.rs:722`, `:828`, `:1023`, `:1073`),
  W-17/W-18/W-19 (`fsutil.rs` unchanged), W-23 (`install.ps1:86-117`, `Move-Item -Force`,
  session `PATH` untouched).
- **Cannot be settled from this checkout.** `src/system/` was being rewritten while this
  file was written (files changed at 23:29-23:30 on 2026-12-19, a new
  `src/system/executable.rs` registered at `system/mod.rs:6`), and the audit's targets
  W-08, W-09, W-12, W-13, W-21, W-22, W-24, W-25 live in those files. Read the current
  file before repeating any of them.

Nothing above changes the headline: **no Windows claim in this KB is verified by a
Windows run.** The cheapest way to change that is the ordered test list in
`docs/audits/windows.md` Appendix C, and [triage.md](triage.md) explains what to ask a
Windows user for in the meantime.
