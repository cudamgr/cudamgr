+++
title = "How a system-wide CUDA install breaks, and how to stop breaking it"
published = false
tags = ["cuda", "gpu", "rust", "tooling"]
canonical_url = ""
+++

If you have had a CUDA install that worked, then stopped working after you
installed a second one, this is for you. The failure is structural.

## The problem is that CUDA has no per-project scope

Every other toolchain solved this. Node has `.nvmrc`, Python has
`.python-version`, Rust has `rust-toolchain.toml`: you pin a version in the repo
and the tool reads it.

CUDA has none of this. The toolkit installs into a fixed system location
(`/usr/local/cuda-12.6`, or `C:\Program Files\NVIDIA GPU Computing
Toolkit\CUDA\v12.6`) and the only thing selecting one over another is the order
of entries in `PATH` and `LD_LIBRARY_PATH`. Both are global mutable state that
every project on the machine shares.

So the CUDA version your build uses is a property of the machine, not the repo.
Change one project's environment and you have silently changed every other
project's.

## Three ways this bites you

Two toolkits installed, one `nvcc` on `PATH`, and nothing tells you which one won
until the build fails — usually a missing symbol 40 seconds in, not a version
mismatch.

`LD_LIBRARY_PATH` decides at link and run time; `PATH` decides which `nvcc` runs.
They can disagree, so a build can compile against 12.6 headers and link against
11.8 libraries.

And the one that wastes the most time: `nvidia-smi` prints `CUDA Version: 12.4`,
which people read as "I have CUDA 12.4". It means the *driver* supports up to
12.4, and you may have no toolkit at all. It is one-directional — a newer driver
runs older toolkits, never the reverse — so the number you want before a
multi-gigabyte download only appears there.

## What the fix needs

Three properties. **Not system-wide**, so no root and nothing shadowed.
**Per-project resolvable**, from a file in the repo. And **cross-platform**:
every switcher I could find was a bash script, a batch file or a Docker image.

NVIDIA publishes the raw material already — each toolkit is independent tarballs
plus a JSON manifest carrying a `sha256` per artifact — so you do not need the
3.3 GB `.run` installer to get an `nvcc`.

## A reproducible walkthrough

This is `cudamgr`, a Rust binary I wrote to do the above. Apache-2.0; every
command below is real output.

**Ask what your driver supports.**

```console
$ cudamgr doctor
  GPU: RTX 4090 (Compute 8.9)
  Driver: ✅ NVIDIA 590.48 — supports CUDA up to 13.1
  Compiler: ✅ GCC 13.2
  Storage: 412 GB available
```

That second line is the point: the answer arrives *before* the download. (The table is
dated 2026-02-21 and stops at 13.1; past that, `doctor` says "13.1 or newer".)

**Install only what compiles.**

```console
$ cudamgr install 12.6 --minimal
  Version    12.6.3
  Profile    minimal (compiler, runtime, headers)
  Download   82.5 MB across 6 components
  ✅ CUDA 12.6.3 installed at ~/.cudamgr/versions/12.6.3
```

82.5 MB rather than 3.3 GB, because minimal is the compiler, runtime and headers
and nothing else. The default profile adds cuBLAS, cuFFT, cuSOLVER and cuSPARSE;
`--full` is everything except driver libraries, Nsight, docs and demos.

Driver libraries are excluded from every profile deliberately. They belong to
your kernel module, and a second copy on `LD_LIBRARY_PATH` is how you get a black
desktop. Every artifact is verified against the manifest SHA256 as it streams.

Downloads stream into a `.part` file and are renamed into place only once the
digest matches, so a file at the final path is always complete. An interrupted
transfer resumes with a `Range` request, and the digest is computed over the
existing prefix plus the new bytes — still the whole artifact, exactly once.
Killing a 710 MB cuDNN download at 214,634,042 bytes and restarting kept exactly
those bytes, finished, and the assembled archive still matched NVIDIA's SHA256.

**Pin it per project.**

```console
$ cd ml-project
$ cudamgr pin 12.6
Pinned CUDA 12.6 for /home/me/ml-project (.cuda-version)

$ cudamgr current
  Version   12.6.3
  Path      /home/me/.cudamgr/versions/12.6.3
  Selected  pinned by /home/me/ml-project/.cuda-version
  nvcc      present
  PATH      active in this shell

$ nvcc --version
Cuda compilation tools, release 12.6, V12.6.85
```

```console
$ cd ../legacy-cpp
$ cat .cuda-version
11.8

$ eval "$(cudamgr env)"
$ nvcc --version
Cuda compilation tools, release 11.8, V11.8.89
```

Same shell, same machine, two toolkits, no `export`, no `sudo`, no restart.

**Then skip the `eval` entirely.**

```console
$ eval "$(cudamgr init)"     # add the printed lines to ~/.bashrc once
```

`cd` into a tree containing `.cuda-version` and the right toolkit is applied
automatically, walking up to the nearest file. `init` emits hooks for bash, zsh,
fish and PowerShell.

## cuDNN, which is where people actually get stuck

PyTorch and TensorFlow link against cuDNN, and building either from source — or
compiling any C/C++ inference code — needs it as a system library. Getting it
that way has meant conda, an `nvidia/cuda` image, or a login-gated `.deb`. cuDNN
is not in the CUDA redist manifest; it has its own SHA256-manifested redist, with
separate cuda11 and cuda12 builds.

```console
$ cudamgr cudnn install 9.5 --cuda 11.8
$ cudamgr cudnn list
```

That first command measured 702.8 MB and resolved to cuDNN 9.5.1.17 (cuda11,
released 2024-10-25). It extracts into the toolkit's own `include/` and `lib/`, so
`eval "$(cudamgr env 11.8)"` finds it — there is no second activation mechanism.
A C program built against the installed headers and linked against the installed
`libcudnn` printed `cudnn runtime version: 90501`, and a merge that fails is
rolled back, leaving the toolkit as it was.

## Why it prints shell code

A process cannot modify its parent's environment, so `cudamgr env` emits shell
code and you `eval` it. `nvm` is a shell function for the same reason. It sets
`CUDA_HOME`, `CUDA_PATH`, `PATH` and `LD_LIBRARY_PATH`, stripping previously
activated versions from `PATH` first so switching repeatedly cannot stack.

`CUDA_HOME` matters more than `PATH`: CMake's `FindCUDAToolkit`, PyTorch's
`cpp_extension` and most CUDA-aware build systems read it.

## The part CI needs

Every CUDA tool I have used is a shell script that prints prose. That makes it
unusable from anything except a human, so the usual answer is to `grep` the
output and hope the wording never changes — which breaks silently the first time
a label is reworded.

`--json` prints one JSON document on stdout and nothing else. Progress lines,
spinners and traces go to stderr instead, so a pipe never needs filtering:

```console
$ cudamgr doctor --json | jq -e '.ok and .data.compatibility_status != "Incompatible"'
true
```

The useful case is not dashboards, it is refusing to spend 700 MB: check the GPU
and driver pair before starting an install that cannot run. `list --json`
separates `installed[]` (what cudamgr manages) from `detected[]` (anything else
on the box, `/opt/cuda` included), so a tool can tell those apart. `current
--json` reports `null`s rather than failing when nothing is selected — that is a
state, not an error, and a build gate should read `data.active` instead of
inferring from an exit code.

Failures keep the same envelope with `"ok": false` and an `"error": {"kind":
..., "message": ...}`, and the exit code stays `1`. The contract is versioned by
`schema_version` so a consumer can refuse output it does not understand.

Reading the output is half of it; the other half is the step before, installing
the toolkit on a machine where you have no root. `env --shell github` prints
bare `KEY=value` lines, which is the format `$GITHUB_ENV` wants — shell quoting
would be wrong there, and `PATH` is deliberately omitted because GitHub ignores
it from that file:

```yaml
- run: cudamgr env --shell github >> "$GITHUB_ENV"
```

There is a composite action for the whole thing,
`cudamgr/setup-cudamgr@v1`, which installs a toolkit and hands back `version`,
`cuda-version` and `cuda-home` as outputs. It has five jobs on real runners,
Windows included. Its own test job is also the reason I found the next section.

## The part nobody documents: what your distro breaks

This is the section I would have wanted two days ago, and it came out of making
the action's CI job compile a program instead of merely installing.

Installing a toolkit and being able to compile with it are different problems.
Three gates sit between you and a working `nvcc`, and only the first is widely
known:

**1. The driver.** `nvidia-smi`'s "CUDA Version" is the newest toolkit your
driver can run. Installing a newer one succeeds and fails later, at run time.

**2. The compiler.** CUDA 12.x refuses a host GCC newer than 13:

```
crt/host_config.h:143:2: error: #error -- unsupported GNU version!
gcc versions later than 13 are not supported!
```

Ubuntu 24.04 ships GCC 13, so it passes by accident. 24.10 and later ship 14 or
15 and fail. The fix is to install a GCC it accepts and point `nvcc` at it:

```bash
sudo apt-get install -y g++-13
nvcc -ccbin g++-13 hello.cu -o hello
```

That command is Debian and Ubuntu's. It is not portable, which is the part that
bites: Arch's official repos carry no GCC 13 at all — its `gcc` is 16 — so on Arch
you either take one from the AUR or build inside a container that has it. `cudamgr
doctor` prints whichever of those sentences fits the machine it is running on,
because the wrong one sends you looking for a package that does not exist.

The first answer search engines give you is `-allow-unsupported-compiler`. It has
not worked since GCC 14: it silences that `#error` and then fails inside
libstdc++ on a type CUDA's parser does not know.

```
.../c++/14/bits/c++config.h(827): error: user-defined literal operator not found
    typedef __decltype(0.0bf16) __bfloat16_t;
```

**3. glibc.** This one is new, and it is not a compiler problem at all. At glibc
**2.41 and newer**, CUDA 12.x's `math_functions.h` and glibc's
`bits/mathcalls.h` both declare `rsqrt`, `cospif` and `sinpif`, and disagree
about `noexcept`:

```
bits/mathcalls.h(206): error: exception specification is incompatible with that
of previous function "rsqrt" (declared at math_functions.h:591)
```

Every host compiler hits it, including the GCC 13 that fixes gate 2. I measured
the boundary by compiling and linking the same file against CUDA 12.6.3:

| glibc | Image | GCC 13 | GCC 14 / 15 | `nvcc -ptx` |
|---|---|---|---|---|
| 2.39 | `ubuntu:24.04` | **compiles, links, runs** | `__bf16` | ok |
| 2.41 | `ubuntu:25.04` | 4 × `noexcept` | fails | fails |
| 2.42 | `ubuntu:25.10` | 6 × `noexcept` | fails | fails |

No flag fixes it. `-std=c++17`, `--expt-relaxed-constexpr`,
`-D__CUDA_NO_MATH_FUNCTIONS__` and `-Xcompiler -fno-exceptions` were each tried,
and so was `nvcc -ptx` — which fails because the host preprocessor still runs for
device-only output.

What works is compiling in an image whose libc CUDA understands, with the toolkit
you installed mounted in. Your files are fine; only the headers fight:

```bash
docker run --rm \
  -v "$CUDA_HOME:/cuda:ro" \
  -v "$PWD:/src" -w /src \
  ubuntu:24.04 bash -c '
    apt-get update -qq && apt-get install -y -qq g++-13
    PATH=/cuda/bin:$PATH nvcc -ccbin g++-13 hello.cu -o hello'
```

I verified that end to end on a machine whose own `nvcc` cannot compile at all
(glibc 2.44): the command produced a 1.0 MB binary, and running it on the host
printed one device on a GTX 1650. Compiling in a container does not cost you the
GPU.

The point of a version manager is that it should tell you which gate you are
behind *before* the download, so `doctor` reports all three — the driver ceiling,
`compiler.is_compatible`, and `glibc.can_compile_cuda12`.

## What it does not do

No TensorRT yet — its SDK downloads are login-gated. cuDNN is verified on Linux
x86_64 for both the cuda11 and cuda12 builds, not on Windows. Linux aarch64
shipped in 0.6: one static binary that resolves NVIDIA's `linux-aarch64` (Jetson)
or `linux-sbsa` (Grace/Hopper) build per component, verified end to end under
emulation rather than on hardware we own. No macOS: NVIDIA stopped shipping a
modern toolkit after 10.2, and the binary says so.

## Trying it

```bash
curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh
```

The installer verifies the binary against the published `SHA256SUMS` and refuses
to install without a checksum entry. Windows uses `install.ps1`.

Source: **https://github.com/cudamgr/cudamgr**

If you are on Linux with Python and Docker, `apt install cuda-toolkit-12-6`,
conda or an `nvidia/cuda` image are all fine — keep using them. This exists for
Windows, machines without root, and anyone who downloaded 4 GB and then found
out their driver caps an older CUDA.
