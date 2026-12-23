# CudaMgr

**Install and switch between CUDA toolkit versions, no sudo, no 4.4 GB system installer, nothing installed outside your home directory.**

[![CI](https://github.com/cudamgr/cudamgr/actions/workflows/ci.yml/badge.svg)](https://github.com/cudamgr/cudamgr/actions/workflows/ci.yml)
[![upstream](https://github.com/cudamgr/cudamgr/actions/workflows/upstream.yml/badge.svg)](https://github.com/cudamgr/cudamgr/actions/workflows/upstream.yml)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Discord](https://img.shields.io/badge/Discord-Join%20Community-7289DA?style=flat&logo=discord&logoColor=white)](https://discord.gg/Kr7NdB5Qvu)

Your machine has one `nvcc`. Your projects want different ones. CudaMgr downloads NVIDIA's official
CUDA redistributables, unpacks them under `~/.cudamgr/versions`, and lets you switch between them
per shell or per project, in one second, without root, with SHA256 verification on every download.

<p align="center">
  <img src="assets/demo/switch.gif" alt="Two repositories pinned to different CUDA versions; nvcc reports 11.8 and then 12.6 as you cd between them" width="880">
</p>

The transcripts below are trimmed: the per-artifact download lines and the checks that passed
are elided, the wording is the binary's own.

```console
$ cudamgr doctor
=== CUDA System Compatibility Summary ===

Status: ✅ Compatible

System Information:
  OS: Ubuntu 24.04
  GPU: NVIDIA GeForce RTX 4090 (Compute 8.9)
  Driver: ✅ NVIDIA 590.48 — supports CUDA up to 13.1
  Compiler: ✅ GCC 13.2
  Storage: 412.0 GB available for ~/.cudamgr

$ cudamgr install 12.6 --minimal
  Version    12.6.3
  Profile    minimal (compiler, runtime, headers)
  Download   82.5 MB across 6 components
  ✅ CUDA 12.6.3 installed at ~/.cudamgr/versions/12.6.3

$ cudamgr pin 12.6      # writes .cuda-version for this project
$ cd ../legacy-cpp      # .cuda-version there says 11.8
$ nvcc --version
  Cuda compilation tools, release 11.8, V11.8.89
```

## Start here

The kernel's README is organised by who is reading it, not by module, and that is the
right shape for a front door. Pick your row.

| You are | Read |
| --- | --- |
| New, and want a working `nvcc` in the next five minutes | [Install](#install), then run `cudamgr doctor` |
| Juggling versions per project | [How switching works](#how-switching-works), `cudamgr pin`, `cudamgr init` |
| Automating this in CI or a script | [docs/kb/json-schema.md](docs/kb/json-schema.md) (`--json`, exit codes, one document) |
| Behind a corporate proxy, or getting "offline" | [docs/kb/network.md](docs/kb/network.md) |
| Reporting a bug | [docs/kb/triage.md](docs/kb/triage.md) has the four commands whose output answers most reports |
| Contributing a change | [CONTRIBUTING.md](CONTRIBUTING.md), then `./scripts/get-maintainer.sh <file>` |
| Maintaining an area | [MAINTAINERS](MAINTAINERS) and [docs/kb/process.md](docs/kb/process.md) |
| Packaging, auditing or shipping the binary | [docs/kb/releasing.md](docs/kb/releasing.md) and [SECURITY.md](SECURITY.md) |
| Wondering what ships next, and what the last ten releases proved | [ROADMAP.md](ROADMAP.md) |

The rest of this file is the tour. Every claim in it was produced by a command whose
output is in the repository, and `docs/kb/` is where the reasoning lives.

## Why

Every existing option is a bash script that only *switches* (and never installs), a Windows batch
file, or a 4 GB Docker image. None of them is a cross-platform binary, and none of them tells you
what your driver actually supports *before* you download the wrong toolkit.

| | NVIDIA installer | `apt` cuda-toolkit | conda | Docker | bash scripts | **CudaMgr** |
|---|---|---|---|---|---|---|
| Installs a toolkit | ✅ | ✅ | ✅ | ✅ | ❌ | ✅ |
| Switches versions | ❌ | partial | per-env | ✅ | ✅ | ✅ |
| No root required | ❌ | ❌ | ✅ | ✅ | ✅ | ✅ |
| Windows support | ✅ | ❌ | ✅ | ❌ | ❌ | ✅ |
| Driver preflight check | ❌ | ❌ | ❌ | ❌ | ❌ | ✅ |
| Per-project pinning | ❌ | ❌ | ✅ | ✅ | ❌ | ✅ |
| Verifies downloads | ✅ | ✅ | ✅ | ✅ | n/a | ✅ |
| Single static binary | n/a | n/a | ❌ | ❌ | n/a | ✅ |

## Install

```bash
# Linux, x86_64 and aarch64 (installs the static musl build, no runtime dependencies)
curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh

# CUDAMGR_LIBC=gnu sh install.sh   # native build instead, needs glibc 2.39+

# Windows (PowerShell; -UseBasicParsing keeps Server Core and never-run-IE hosts working)
irm https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.ps1 -UseBasicParsing | iex

# Or with Cargo
cargo install --path .        # from a checkout
```

Both scripts download a prebuilt binary from GitHub Releases, verify its published SHA256, and drop
it in `~/.local/bin` (or `%LOCALAPPDATA%\cudamgr\bin`). No Rust toolchain needed.

New to CUDA toolkits, or to this machine? [docs/first-run.md](docs/first-run.md) walks the whole
first ten minutes: what `doctor` is telling you, which version your driver allows, the install,
the activation, and the failure messages that actually appear. Every command in it is checked
against the binary's own help by `tests/docs_commands_test.rs`, so the page cannot drift.

Every release from 0.7.0 is signed, and the signature is checked before a digest is read: a
checksum that travels with the binary it describes only proves the download arrived whole, not
who made it. The key is pinned in `release-keys/cudamgr-release.pem`, and you can check a release
yourself with `openssl pkeyutl -verify` before running anything. A mirror or an air-gapped install
can point the Linux script elsewhere with `CUDAMGR_BASE_URL=<url>`; it has to carry `SHA256SUMS.sig`
beside the assets, because a mirror cannot opt out of verification.

Then install the shell hook once, so `.cuda-version` is applied automatically when you `cd`:

```bash
eval "$(cudamgr init)"        # add the printed lines to your shell profile
```

### Updating

```bash
cudamgr update --check   # asks GitHub what the newest release is, downloads nothing
cudamgr update           # shows both versions, asks, then replaces this binary
```

The download is verified against the release's signed `SHA256SUMS` before anything is replaced, and
the new file is written beside the old one and renamed over it, so an interrupted update
cannot leave you without a working `cudamgr`. If the binary is in a directory you cannot
write, it says so and points at `install.sh`.

## Commands

| Command | What it does |
|---|---|
| `cudamgr doctor` | Check GPU, driver, compiler and disk; tells you the newest CUDA your driver supports, and which `nvcc` your shell actually runs |
| `cudamgr install <version>` | Download, verify and unpack a toolkit |
| `cudamgr use <version>` | Make a version the default |
| `cudamgr pin [<version>]` | Pin a version for this directory tree (`.cuda-version`) |
| `cudamgr env [<version>]` | Print shell code that activates a version. `eval "$(cudamgr env)"` |
| `cudamgr env --shell github` | `KEY=value` lines for `$GITHUB_ENV` instead of shell code |
| `cudamgr current` | Which version is active, where it came from, and which `nvcc` wins in `PATH` |
| `cudamgr init [shell]` | Print the shell hook for bash, zsh, fish or PowerShell (`--shell bash` works too) |
| `cudamgr bugreport` | One redacted document to paste in an issue: version, an "At a glance" block, `doctor`/`list`/`current` JSON, log tail. Nothing is uploaded |
| `cudamgr explain "<nvcc error>"` | What a compiler error means and what to do about it, from the same classification `verify` uses. Reads a file or stdin too, and `--scan` reads a whole build log: every line it recognises, with the line number, and one explanation per kind |
| `cudamgr list` | Installed versions (including system-detected ones) |
| `cudamgr list --available` | Versions available to install, with the driver ceiling and a note on any version this driver cannot run |
| `cudamgr verify <version>` | Prove an installed tree works: `nvcc`, header, runtime, whether this toolkit can build for this card, whether this driver can run it, and `--compile` to build a kernel. `--all` does the same for every installed toolkit |
| `cudamgr update` | Replace this binary with the newest release (`--check` to only ask) |
| `cudamgr logs` | Print the end of the log file this tool keeps (`--path` to find it) |
| `cudamgr cudnn install <version>` | Install cuDNN into a toolkit, verified, no root |
| `cudamgr cudnn remove` | Delete exactly the files the install wrote, leaving the toolkit intact |
| `cudamgr cudnn list` | Which cuDNN each toolkit has |
| `cudamgr tensorrt install [<version>]` | Install TensorRT runtime libraries into a toolkit, verified, no root |
| `cudamgr tensorrt remove` | Delete the TensorRT libraries a toolkit has, and nothing else |
| `cudamgr tensorrt list` | Which TensorRT each toolkit has |
| `cudamgr --json <command>` | One JSON document on stdout, for CI and editors |
| `cudamgr completions <shell>` | Print a completion script for bash, zsh, fish, PowerShell or elvish |
| `cudamgr download <version>...` | Fetch redistributables ahead of time; a later `install` uses them instead of downloading again |
| `cudamgr uninstall <version>` | Remove a version |
| `cudamgr adopt <version>` | Register a tree the registry lost, after verifying it, without downloading anything |
| `cudamgr gc [--yes]` | Reclaim disk from trees no registry entry claims. Reports unless `--yes`, and keeps partial downloads (a resume continues from them) and install archives (a reinstall reads them): `--include-partials` and `--include-archives` delete those too |

### Environment

| Variable | Effect |
|---|---|
| `CUDAMGR_HOME` | Move the state root (toolkits, registry, log). Needed on Windows, where no environment variable moves the profile folder |
| `CUDAMGR_JSON=1` | Same as `--json`: one document on stdout |
| `RUST_LOG` | Log detail, `debug` to record the install pipeline in `cudamgr logs` |
| `HTTPS_PROXY`, `NO_PROXY` | Honoured the way `curl` honours them |
| `CUDAMGR_MIRROR` | Copy of `developer.download.nvidia.com` for CUDA and cuDNN, for machines with no route to NVIDIA |
| `CUDAMGR_PYPI_MIRROR` | Copy of `pypi.nvidia.com` for TensorRT |
| `CUDAMGR_BASE_URL` | `install.sh` and `cudamgr update` download from a mirror instead of GitHub |
| `CUDAMGR_VERSION` | Name the release `install.sh` or `cudamgr update` fetches, skipping the lookup |

### Install profiles

`install` defaults to the **toolkit** profile: compiler, runtime and the core maths libraries.
Use `--minimal` when you only need `nvcc` and headers, or `--full` for everything NVIDIA publishes.

Measured with `install 12.6 --dry-run --json` on 21 December 2026, which resolves to
12.6.3. NVIDIA's own installer for that version is 4.4 GB on Linux and 3.2 GB on Windows
by `HEAD` request, so the minimal profile is about 2% of it.

| Profile | Download | Components | Contents |
|---|---|---|---|
| `--minimal` | 82.5 MB | 6 | `nvcc`, `cudart`, CCCL headers, `nvrtc`, `nvtx` |
| *(default)* | 1.7 GB | 17 | Minimal + cuBLAS, cuFFT, cuSOLVER, cuSPARSE, cuRAND, NPP |
| `--full` | 1.8 GB | 24 | Everything except driver libraries, Nsight, docs and demos |

GPU driver libraries are **never** installed, they belong to your system driver, and putting a
second copy on `LD_LIBRARY_PATH` is how you break a working desktop.

### cuDNN

PyTorch, TensorFlow and JAX all need cuDNN, and NVIDIA ships it outside the CUDA
manifest with its own SHA256-published archives. CudaMgr installs it into the
toolkit you point it at, so the activation you already use finds it:

```console
$ cudamgr cudnn install 9.5 --cuda 12.6
  cuDNN      9.5.1.17 (cuda12)
  Download   710.2 MB
  ✅ cuDNN 9.5.1.17 (cuda12) installed into CUDA 12.6.3

$ cudamgr cudnn list
  cuDNN      Variant  Released     CUDA
  9.5.1.17   cuda12   2024-10-25   12.6.3
```

The variant follows the toolkit's major version, so a 12.x toolkit gets the
`cuda12` build. Headers land in `include/`, libraries in `lib/`, and a failed
merge is rolled back rather than leaving a half-copied tree.

### TensorRT

TensorRT publishes no redistributable manifest, so CudaMgr installs it from the pip
index at `pypi.nvidia.com`, which is the only source that needs neither root nor an
NVIDIA account. The index publishes a SHA256 per file, so the download is verified
like every other artifact:

```console
$ cudamgr tensorrt install --cuda 12.6 --dry-run
  TensorRT   11.5.0.63
  Platform   manylinux_2_28_x86_64
  CUDA       12.6.3
  Download   4.1 GB
```

The wheel carries the runtime libraries only. `NvInfer.h`, `trtexec` and the C++
headers ship in the tarball that requires an NVIDIA account, and in the NGC
container, so they are not installed, and the command says that rather than
leaving it to a compiler error. The version, the platform tag and the download size
are resolved before anything is fetched, and the record is written last, so a
half-copied tree never reports an install.

### Machine-readable output

`--json` (or `CUDAMGR_JSON=1`) prints one JSON document on stdout and nothing
else, progress lines and traces move to stderr, so a pipe never needs filtering:

```console
$ cudamgr doctor --json | jq -e '.ok and .data.compatibility_status != "Incompatible"'
true

$ cudamgr list --json | jq -r '.installed[].version'
12.6.3
11.8.0
```

`doctor`, `list` and `current` support it today. A failure keeps the same
envelope with `"ok": false` and an `"error": {"kind": ..., "message": ...}`, and
the exit code stays `1`. `list --json` separates `installed[]` (what cudamgr
manages) from `detected[]` (anything else on the box), so a tool can tell the
difference. The full contract is in
[docs/kb/json-schema.md](docs/kb/json-schema.md).

### CI: `env --shell github`

`cudamgr env --shell github` prints `KEY=value` lines with no shell quoting,
ready to append to `$GITHUB_ENV`:

```bash
cudamgr use 12.6
cudamgr env --shell github >> "$GITHUB_ENV"
cudamgr current --json | jq -r '.data.path + "/bin"' >> "$GITHUB_PATH"
```

`PATH` is deliberately not in that output: GitHub ignores a `PATH` set through
`$GITHUB_ENV` and has a separate `$GITHUB_PATH` file for directories. Emitting
one would look like it worked. The [Setup CudaMgr
action](https://github.com/cudamgr/setup-cudamgr) does all three lines for you.

### Shell completions

`cudamgr completions <shell>` prints a script on stdout. There is no installer
side effect and no shell-specific magic, redirect it wherever your shell expects:

```bash
# bash, per-user
cudamgr completions bash > ~/.local/share/bash-completion/completions/cudamgr
# zsh (anywhere on $fpath)
cudamgr completions zsh > "${fpath[1]}/_cudamgr"
# fish
cudamgr completions fish > ~/.config/fish/completions/cudamgr.fish
# PowerShell, appended to your profile
cudamgr completions powershell >> $PROFILE
```

Completes subcommands, flags and the fixed-value arguments (`--shell`,
`completions <shell>`). Version arguments are free-form, so they are not
completed, a list would be stale the day NVIDIA ships a release.

## How switching works

A CLI cannot change its parent shell's environment, so CudaMgr prints shell code and lets your shell
apply it. `cudamgr env` is the primitive; the hook from `cudamgr init` calls it on every `cd`:

```bash
$ cudamgr env
export CUDA_HOME='~/.cudamgr/versions/12.6.3'
export CUDA_PATH="$CUDA_HOME"
export PATH='~/.cudamgr/versions/12.6.3/bin':...
export LD_LIBRARY_PATH='~/.cudamgr/versions/12.6.3/lib64':...
```

Resolution order: explicit `cudamgr env <version>` → nearest `.cuda-version` walking up from the
current directory → the version set by `cudamgr use`.

## Safety

- **Every download is verified** against the SHA256 NVIDIA publishes in its redist manifest. A
  mismatch aborts the install and deletes the partial file.
- **Archives are extracted defensively**: absolute paths, `..` components and symlinks are rejected,
  and there is a hard ceiling on extracted bytes.
- **Nothing is installed system-wide.** Everything lives under `~/.cudamgr`; `uninstall` removes a
  version and never touches anything outside that directory.
- HTTPS only, with connect and read timeouts; redirects may not downgrade to plain HTTP.
- State files are written atomically, so an interrupted run cannot corrupt your registry.

**Tested against NVIDIA, not against fixtures.** A weekly job installs a real toolkit from
NVIDIA's servers, runs `cudamgr verify`, and compiles a kernel with the `nvcc` it just
downloaded, on Linux and on Windows (`.github/workflows/upstream.yml`). A moved redist URL
or a changed manifest fails that job before it reaches you. Measured 21 December 2026:
11 s and 550 MB on `ubuntu-22.04`, 21 s and 799 MB on `windows-latest`.

Found a problem? See [SECURITY.md](SECURITY.md).

## Supported platforms

| Platform | Status | Notes |
|---|---|---|
| Windows x86_64 | ✅ | Installs under `%USERPROFILE%\.cudamgr`; PATH updated in your user environment |
| Linux x86_64 | ✅ | Installs under `~/.cudamgr`; bash, zsh and fish hooks |
| Linux aarch64 | ✅ | Static build; resolves `linux-aarch64` (Jetson) or `linux-sbsa` (Grace/Hopper) per component |
| macOS | ❌ | CUDA dropped macOS support after 10.2; NVIDIA publishes no modern toolkit |

Requires Rust 1.89+ to build from source, or no toolchain at all when installing a release binary.

### When `nvcc` refuses to compile

Installing a toolkit and being able to compile with it are two different
problems. Two of the three gates are decided by your **host**, and `cudamgr
doctor` reports both before you download anything:

```console
$ cudamgr doctor --json | jq '.data.system_info | {
    driver: .driver.max_cuda_version,
    compiler: .compiler.is_compatible,
    glibc: .glibc.can_compile_cuda12 }'
{
  "driver": "13.5",
  "compiler": false,
  "glibc": false
}
```

| Field | Meaning |
|---|---|
| `driver` | The newest CUDA this **driver** can run, not the toolkit you installed |
| `compiler` | `false`: this GCC is too new for CUDA 12.x |
| `glibc` | `false`: this libc cannot parse CUDA 12.x headers at all |

- **`compiler: false`**: CUDA 12.x accepts GCC 13 or older.
  `sudo apt-get install -y g++-13` and build with `nvcc -ccbin g++-13`. Do not
  use `-allow-unsupported-compiler`; it fails later inside libstdc++.
- **`glibc: false`**: glibc 2.41 and newer conflict with CUDA 12.x's math
  headers for *every* compiler, and no flag fixes it. Compile inside an image
  whose libc CUDA understands, with your toolkit mounted in:
  `docker run --rm -v "$CUDA_HOME:/cuda:ro" -v "$PWD:/src" -w /src ubuntu:24.04 bash -c 'apt-get update -qq && apt-get install -y -qq g++-13 && PATH=/cuda/bin:$PATH nvcc -ccbin g++-13 hello.cu -o hello'`

Both are measured, not guessed: [docs/kb/toolchain-compatibility.md](docs/kb/toolchain-compatibility.md)
has the images, the compiler versions and the exact errors.

## Where things live

| Path | Contents |
|---|---|
| `~/.cudamgr/versions/<version>` | Installed toolkits |
| `~/.cudamgr/cache` | Download cache (archives are deleted after extraction) |
| `~/.cudamgr/config.json` | Configuration |
| `~/.local/share/cudamgr/registry.json` (Linux) | Installed-version registry |
| `%LOCALAPPDATA%\cudamgr\registry.json` (Windows) | Installed-version registry |

`.cuda-version` is a plain text file with one version per file, e.g. `12.6`. Commit it next to
`requirements.txt` or `CMakeLists.txt`.

## Development

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

See [DEVELOPER.md](DEVELOPER.md) for architecture and [CONTRIBUTING.md](CONTRIBUTING.md) before
opening a PR. [ROADMAP.md](ROADMAP.md) says what shipped and what is planned, and a test
holds it to the crate version. [LAUNCH.md](LAUNCH.md) tracks release and launch readiness.

How decisions are made is in [GOVERNANCE.md](GOVERNANCE.md): one maintainer today, a
kernel-style [MAINTAINERS](MAINTAINERS) map, and tests as the contract. The maintainer's
offer to donate the project to a neutral foundation is in
[docs/foundation-proposal.md](docs/foundation-proposal.md), which is a draft and has not
been sent to anyone.

## Legal

CudaMgr ships **no NVIDIA binaries**. It downloads artifacts from NVIDIA's own CDN at install time;
those artifacts remain subject to the [CUDA Toolkit EULA](https://docs.nvidia.com/cuda/eula/), which
is included with every extracted toolkit. CudaMgr itself is Apache-2.0.
