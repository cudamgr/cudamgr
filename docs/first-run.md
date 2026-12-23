# Your first toolkit

This page is for the machine that has an NVIDIA driver and no CUDA toolkit, which is most
machines that end up here. Everything below runs without root, installs under
`~/.cudamgr`, and can be undone with one command.

If you already have a system-wide CUDA in `/usr/local/cuda`, this leaves it alone. Nothing
here edits it, and `cudamgr env` only changes the current shell.

## 1. Ask what the machine can actually do

```sh
cudamgr doctor
```

A healthy first run looks like this, which is the output from the machine this repository is
developed on:

```
Status: ⚠️  Compatible (with warnings)

System Information:
  OS: Arch Linux
  GPU: NVIDIA GeForce GTX 1650 (Compute 7.5)
  Driver: ✅ NVIDIA 620.85.02 — supports CUDA up to 13.5
  Compiler: ⚠️ GCC 16.2.1
  Storage: 33.0 GB available for ~/.cudamgr
  Admin: ℹ️  user, can sudo — CudaMgr installs to your home, no root needed
```

Three lines matter more than the rest.

- **Driver** names the newest CUDA that driver can run. That is a hard ceiling: a 12.x
  toolkit will not load on a driver that only supports 11.8.
- **Compiler** and **glibc** do not stop an install. They stop a *compile*, which is a
  different afternoon. Step 6 is where they bite.
- **Storage** is checked against the download, not against what is free after it.

On a machine with no toolkit at all, the report ends with the command that starts you:

```
Next Steps:
  1. Start here: `cudamgr install 13.5 --minimal`, then `cudamgr verify 13.5 --compile`.
     13.5 is the newest your driver can run.
```

That version is read from the driver, not from a hard-coded list, and the suggestion is
absent when a toolkit is already installed or when no driver was found, because neither is a
first run.

`cudamgr doctor --json` prints the same finding as one document, for a script that wants to
gate on it.

## 2. Pick a version at or below the driver ceiling

```sh
cudamgr list --available
```

```
  13.5
  13.4
  ...
  12.6
```

Every line is installable from NVIDIA's own redistributables. Two rules of thumb:

- Match the toolkit to the project, not to the newest number. A `requires-python` style pin
  is usually right: PyTorch built for 12.6 wants 12.6.
- Do not go above the driver ceiling `doctor` printed. If you need to, update the driver
  first; a toolkit that cannot load is a confusing error much later.

You can check what a version will download before committing to it:

```sh
cudamgr install 12.6 --dry-run
```

## 3. Install it

```sh
cudamgr install 12.6 --minimal
```

`--minimal` is the compiler, runtime and headers, which is what compiling and running CUDA
needs. Drop it for every component NVIDIA ships, including the profiling and maths libraries.
Each artifact is checked against the SHA256 in NVIDIA's redist manifest before anything is
extracted, and then extracted under `~/.cudamgr/versions/12.6.3`.

The download is about 700 MB. It is not resumable across a reboot, but an interrupted
download resumes on the next run rather than starting over.

## 4. Put it in the current shell

```sh
eval "$(cudamgr env)"
```

That prints `export` lines and evaluates them, so `nvcc` is now the one you installed. To see
what it did without changing anything:

```sh
cudamgr env --shell bash
```

Two related commands, often confused:

- `cudamgr use 12.6` records 12.6 as the version new shells should pick.
- `cudamgr env` prints the code for the shell you are in right now.

## 5. Prove that it works

```sh
cudamgr verify 12.6 --compile
```

This is the step that separates "the files are on disk" from "the toolchain works". It runs
the `nvcc` it just installed, checks the header and the runtime library, and with `--compile`
it builds a trivial kernel and runs it. It needs no GPU, so it is safe on a build server.

If the host compiler is outside the band the toolkit accepts, this is where you find out,
and the message names the version and the fix rather than an `#error` three includes deep.

## 6. Make it per project

```sh
cudamgr pin 11.8
eval "$(cudamgr init)"
```

`pin` writes a `.cuda-version` file in the current directory, which you commit. `init` prints
a shell hook that reads that file on `cd` and activates the right toolkit, the way `.nvmrc`
does for Node. Add the hook to your profile once.

## 7. Inside a container

A container has no driver of its own. The host's is mounted in, which is why `--gpus all` is
the flag that decides whether CUDA works at all:

```sh
docker run --rm --gpus all -v "$(command -v cudamgr)":/cudamgr:ro ubuntu:24.04 /cudamgr doctor
```

The binary is static, so it runs in any image with nothing installed. Measured on
2026-12-21 in `ubuntu:24.04` with a 620.85.02 host driver, `doctor` reports the driver,
CUDA 13.5 as the ceiling, and the same "Start here" step it gives on a fresh machine.

Two shapes are usually right:

```sh
# Share one toolkit directory with the host, so the 700 MB is downloaded once.
docker run --rm --gpus all -v "$HOME/.cudamgr":/root/.cudamgr ubuntu:24.04 \
  sh -c 'cudamgr env 12.6 --shell bash'

# Or use NVIDIA's images, which already contain a toolkit.
docker run --rm --gpus all nvidia/cuda:12.6.3-devel-ubuntu22.04 nvcc --version
```

The image's libc still has to parse the toolkit's headers, so the glibc row in the table
below applies inside the container too. [kb/containers.md](kb/containers.md) has the
measurements, including the `nvidia-smi` header change that made an older build report no
driver in a container at all.

## 8. When it goes wrong

| What you see | What it means | What to run |
|---|---|---|
| `glibc 2.44 cannot parse CUDA 12.x headers` | The host libc is newer than the toolkit's headers. No compiler flag fixes it | Build inside `ubuntu:24.04`, or use a CUDA release that supports this glibc |
| `GCC 16.2.1 is newer than CUDA 12.x supports (max GCC 13)` | The host compiler is outside the band `nvcc` accepts | Install `g++-13`, then pass `nvcc -ccbin g++-13`, or build in a container |
| `unsupported Microsoft Visual Studio version` | The MSVC is newer than the toolkit accepts | Select an older toolset: `vcvars64.bat -vcvars_ver=14.44` before running the command |
| A version is not in `list --available` | It predates the built-in registry | `cudamgr doctor --update-registry` refreshes it |
| `list --available` marks a version `needs a newer driver` | The toolkit would install, and its programs would fail at run time with "CUDA driver version is insufficient" | Pick a version at or below the ceiling printed at the top of the list, or upgrade the driver |
| `list --available` says it fell back offline | The registry could not be fetched, usually a proxy | The line names the proxy it tried; see [network.md](kb/network.md) |
| Install aborts with a write error | The destination is not writable | Nothing to fix: `cudamgr` installs under `~/.cudamgr`, so a read-only `$HOME` is the cause |
| `nvcc` still points at the old toolkit | The shell was not activated, or a system CUDA is earlier in `PATH` | `eval "$(cudamgr env)"` in this shell; `cudamgr current` names the `nvcc` that wins, and `cudamgr doctor` says which line to move |
| Every installed version vanished from `list` | `registry.json` was unreadable and got quarantined to `registry.json.corrupt`. The trees themselves are untouched | `cudamgr adopt 12.6` for each one: it verifies the tree and registers it without downloading a byte |
| `list` warns that directories are "not in the registry" | Trees nothing claims, usually after a killed install | `cudamgr adopt <version>` to keep one, or `cudamgr gc --yes` to reclaim the space |
| `verify` prints `ok: true, runnable: false` | The tree is fine; this machine's driver is older than that CUDA line needs | `cudamgr list --available`, then install a version at or below the driver ceiling |
| `undefined reference to 'cudaMalloc'` at the link step | The compile step found the headers; the link step was never given the runtime, which is what building a `.cu` file with `gcc` does | `cudamgr explain "<the message>"`; link with `nvcc -o app app.cu`, or add `-L"$CUDA_HOME/lib64" -lcudart` to a gcc link |
| `CUDA driver version is insufficient for CUDA runtime version` | The binary was built for a newer CUDA line than this driver can run. Nothing is broken and nothing needs reinstalling | `cudamgr explain "<the message>"` prints this driver's ceiling; `cudamgr list --available` marks the versions that fit |
| A program compiles and then fails with a symbol or driver error naming no version | It loaded a `libcudart` from a system CUDA earlier in `LD_LIBRARY_PATH` | `cudamgr doctor` names the library that loads; put `eval "$(cudamgr env)"` after the system CUDA lines |

## 9. Keep it current, and undo it

```sh
cudamgr update --check
cudamgr update
cudamgr uninstall 12.6 --yes
```

`update` replaces the running binary after verifying the release signature, so a fix reaches
you without re-reading the install line. `uninstall` removes the tree and its registry entry
and refuses to delete anything outside `~/.cudamgr`.

## Where everything lives

| Path | What |
|---|---|
| `~/.cudamgr/versions/<version>` | The extracted toolkit |
| `~/.cudamgr/registry.json` | What is installed, and where |
| `~/.cudamgr/toolkit.json` per tree | What installed it, and when |
| `.cuda-version` | A project pin, written by `cudamgr pin` |

Next: [installation reference](kb/install-pipeline.md), [troubleshooting by error message](kb/toolchain-compatibility.md), and [what the network does](kb/network.md).
