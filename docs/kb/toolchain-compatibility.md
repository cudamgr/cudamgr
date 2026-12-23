# Toolchain compatibility: the three gates between you and `nvcc`

Installing a toolkit and *compiling* with it are different problems, and
`cudamgr` answers both. This page is the maintainer's record of the second one,
because two of the three gates are undocumented in NVIDIA's own material and
each one costs an afternoon if you find it yourself.

Nothing here is speculation. Every row in the tables below was produced by
compiling and linking the same program on the image named in the row.

## The three gates

| Gate | What decides it | Can you fix it? |
|---|---|---|
| 1. Driver | `nvidia-smi`'s "CUDA Version" is the newest toolkit your **driver** can run. Installing a newer toolkit succeeds and fails at run time. | Update the driver, or install an older toolkit |
| 2. Compiler | CUDA 12.x refuses a host GCC newer than 13 (`crt/host_config.h`) | Yes, install a GCC it accepts, pass `-ccbin` |
| 3. libc headers | At glibc **2.41+**, CUDA 12.x cannot parse the system's math headers | No, not on that machine. Work around it with a container |

Gate 1 is the one people know about, and the only one `cudamgr` can fix for you
by choosing a different toolkit. Gates 2 and 3 are why a `cudamgr install` can
succeed and `nvcc` still refuse to work, and they need different answers:
a compiler is something you **install**, a libc is something you **work around**.

## Gate 1 is checked before the download, as of 0.14.0

`install` compares the requested version against `driver_cuda_map` in
`data/compatibility.json` and prints a warning when this machine's driver cannot
run what it is about to install:

```console
$ cudamgr install 13.5 --dry-run
⚠️  CUDA 13.5.1 will install, but driver 580.65.06 can only run CUDA up to 13.0.
    CUDA 13.5.1 needs driver 620.xx or newer. Builds will work; running them will
    fail with "CUDA driver version is insufficient for CUDA runtime version" until
    the driver is upgraded. This is a warning, not a refusal: a toolkit is often
    installed to build for another machine. To match this one instead:
    cudamgr list --available
```

It never blocks, because installing a toolkit for another machine (or for an
image you are about to build) is normal and the driver of the host doing the
installing has nothing to do with it. `--json` carries the same answer as data,
so a CI job decides for itself:

```json
"driver": {"installed": "580.65.06", "max_cuda": "13.0", "required": "620", "adequate": false}
```

`adequate` is `null` when either side is unknown, and unknown is not a verdict:
most containers have no `nvidia-smi`, and a tool that guessed there would warn
on every one of them. The mapping is per CUDA **line**, so a driver listed for
`13.5` is adequate for `13.5.1`; comparing full versions would have complained
about every patch release.

Before this, `install` said nothing. `nvcc` compiled, the first program died at
run time, and nothing connected that message to the command that caused it.

`cudamgr verify` reports the same gate as a `note`, and separates the two questions a user
actually has: `ok` describes the tree, `runnable` describes the machine. A perfect tree on a
580 driver is `ok: true, runnable: false`, and the prose summary says "installed correctly,
but this machine cannot run it" rather than "works" over a note that contradicts it.

## Gate 2: the GCC version check

```
/usr/local/cuda/include/crt/host_config.h:143:2: error:
    #error -- unsupported GNU version! gcc versions later than 13 are not supported!
```

The check is a hard `#error` on the *major* compiler version. Ubuntu 24.04 ships
GCC 13 as `gcc`, so it passes by default; 24.10 and later ship 14 or 15, and
fail.

```bash
sudo apt-get install -y g++-13
nvcc -ccbin g++-13 hello.cu -o hello
```

`-ccbin` is an `nvcc` flag, not a `cudamgr` one, this is the same command you
would run at a terminal.

### `-allow-unsupported-compiler` does not work

It is the first thing search results suggest, and it has not worked since GCC
14. It silences gate 2 and then fails inside libstdc++:

```
/usr/include/x86_64-linux-gnu/c++/14/bits/c++config.h(827): error:
    user-defined literal operator not found
    typedef __decltype(0.0bf16) __bfloat16_t;
```

CUDA 12.6 cannot parse the `__bf16` type that newer libstdc++ declares. The flag
trades a clear error for a confusing one. Measured on GCC 14 and GCC 15; both
fail identically.

### The ceiling moves with the CUDA line, so ask about the line

The `#error` above is text inside one toolkit's headers. `gcc versions later than
13` is what CUDA **12.x** says; a 13.x toolkit says something else, and a host
whose driver cannot run 13.x at all has no reason to care what 13.x accepts. The
number that matters is the newest toolkit this machine can actually install, which
is `driver.max_cuda_version` (gate 1).

| Newest toolkit the driver runs | Newest GCC the toolchain was measured with |
|---|---|
| 11.x | 11 |
| 12.x | 13 |
| 13.x | 16 |

The 13.x row is measured, not read off a release note: CUDA **13.5.1** with **GCC
16.2.1** on x86_64 compiled a kernel and the program ran (see below). Above 16 the
answer is "not measured here", which is different from "incompatible", and the
warning says so and names the command that settles it:

```
cudamgr verify <version> --compile
```

Until 0.24.0 the check was one hardcoded band, so this host was told its compiler
was too new for CUDA 12.x, and advised to go find a `gcc13`, on a machine where
13.5.1 built fine. A warning that is wrong about the machine teaches people to
ignore the next one, so the verdict now comes from the driver's line and only a
measured-supported pair clears `is_compatible`. Two tests hold it: the verdict per
line in `src/system/tests.rs`, and `doctor`'s own answer for a 13.5 ceiling versus
a 12.2 ceiling in `src/system/report.rs`.

### The measurement behind the 13.x row

```console
$ cudamgr install 13.5 --minimal --yes     # 154.3 MB, 8/8 components, exit 0
$ cudamgr use 13.5.1
$ eval "$(cudamgr env)"
$ nvcc -arch=sm_75 add.cu -o add && ./add
device: NVIDIA GeForce GTX 1650 (sm_75), driver runtime 13050
c[1024] = 3072.0 (expected 3072.0)
```

Host: Arch, driver 620.85.02 (ceiling 13.5), GCC 16.2.1, glibc 2.44. Gate 3 is
still the reason a **12.x** toolkit cannot be built on that host; it has nothing
to do with the compiler version, which is the distinction the old warning erased.

## Gate 3: glibc's math headers

At glibc **2.41 and newer**, CUDA 12.x's `math_functions.h` and glibc's
`bits/mathcalls.h` both declare `rsqrt`, `cospif`, `sinpif` and friends, and
disagree about `noexcept`:

```
/usr/include/x86_64-linux-gnu/bits/mathcalls.h(206): error:
    exception specification is incompatible with that of previous function
    "rsqrt" (declared at math_functions.h:591)
```

This is **not** a compiler problem. It happens with every host compiler,
including the GCC 13 that fixes gate 2:

| glibc | Image | GCC 13 | GCC 14 / 15 | `nvcc -ptx` |
|---|---|---|---|---|
| 2.39 | `ubuntu:24.04` | **compiles, links, runs** | `__bf16` (gate 2/3 mix) | ok |
| 2.41 | `ubuntu:25.04` | 4 × `noexcept` | fails | fails |
| 2.42 | `ubuntu:25.10` | 6 × `noexcept` | fails | fails |

Measured 2026-12-20 against CUDA 12.6.3, compiling and linking:

```cuda
#include <cstdio>
#include <cuda_runtime.h>
__global__ void add(int* a, int* b, int* c) { c[0] = a[0] + b[0]; }
int main() {
    int n = 0;
    cudaError_t e = cudaGetDeviceCount(&n);
    std::printf("cudaGetDeviceCount -> %s (%d devices)\n", cudaGetErrorString(e), n);
    (void)&add;
    return 0;
}
```

### No flag fixes it, and `-ptx` does not dodge it

Each of these was tried and none of them helped:
`-std=c++17`, `--expt-relaxed-constexpr`, `-D__CUDA_NO_MATH_FUNCTIONS__`,
`-Xcompiler -fno-exceptions`. `nvcc -ptx` fails too, because the host
preprocessor runs even for device-only output, so a "we only need PTX" build is
not an escape hatch.

CUDA 12.6 is what was measured. Whether a later toolkit fixed this was not
measured here, so do not claim it either way in a reply.

### The workaround: compile in an image whose libc CUDA understands

The toolkit files are fine; only the host headers fight. Mount the installed
toolkit into an older base image:

```bash
docker run --rm \
  -v "$CUDA_HOME:/cuda:ro" \
  -v "$PWD:/src" -w /src \
  ubuntu:24.04 bash -c '
    apt-get update -qq && apt-get install -y -qq g++-13
    PATH=/cuda/bin:$PATH nvcc -ccbin g++-13 hello.cu -o hello'
```

This is exactly what `cudamgr`'s own CI does (`.github/workflows/setup-action.yml`),
so it is a tested path rather than advice.

Verified end to end on 2026-12-20, on a host whose own `nvcc` cannot compile
(glibc 2.44): the command above produced a 1.0 MB `hello`, and running that
binary on the host printed `cudaGetDeviceCount -> no error (1 devices)` against a
GTX 1650 on driver 620.85.02. Compiling in the container does not stop the
result from using the real GPU, which is the thing worth knowing.

## What `cudamgr doctor` reports

Gate 1 and gate 2 in the text view; all three in `--json`:

```
cudamgr doctor --json | jq '.data.system_info | {
    cuda_driver_max: .driver.max_cuda_version,
    compiler: .compiler.is_compatible,
    glibc: .glibc.can_compile_cuda12 }'
```

| Field | Means |
|---|---|
| `driver.max_cuda_version` | Gate 1: newest toolkit this driver runs |
| `compiler.is_compatible` | Gate 2: `false` → see the warning's line; it is judged against `driver.max_cuda_version`, not against one fixed band |
| `glibc.can_compile_cuda12` | Gate 3: `false` → build in a container |

`compiler` is absent when no compiler is installed at all; `glibc` is absent on
musl hosts, Windows and macOS, where this conflict does not exist. Absent means
"not applicable", never "fine".

### The fourth question: can the selected toolkit build for this card

Gate 1 says which toolkit can run here. It does not say whether that toolkit knows the
card, and those came apart the day `sm_120` shipped: a 620 driver runs CUDA 13.5 and
CUDA 11.8 equally well, and 11.8 cannot emit code for a 5090. Since 0.33.0 `doctor`
answers it from two measured facts, the card's compute capability and the toolkit's own
`nvcc --list-gpu-arch`:

```
  GPU: NVIDIA GeForce RTX 5090 (Compute 12.0)
  Driver: ✅ NVIDIA 620.85.02 — supports CUDA up to 13.5
  Toolkit: 11.8.0 ⚠️  cannot build for this sm_120 card; the newest architecture it knows is
                    compute_90. 13.5.1 is installed and can: run `cudamgr use 13.5.1`.
```

The advice follows what is on disk. With a suitable toolkit installed the line ends in one
command, because that is the whole fix. With nothing suitable installed it says what the
reader has to do instead: a newer CUDA is the fix, and the host compiler is not involved.
The choice is reported as `toolkit_arch.suggestion` in `--json`, so a script can take the
same step the sentence recommends.

Nothing selected is answered too, as of 0.41.0, because that is the state `doctor` is run
in right after an install. The newest installed toolkit that can build for the card becomes
the subject, `selected` is `false`, and the sentence carries the command that would use it:
`13.5.1 ✅ can build for this sm_120 card (newest it knows: compute_121); nothing is
selected, so cudamgr use 13.5.1 makes it the one a shell finds`. When nothing installed can
do the job, the newest toolkit is still named with its reason, because a blank line tells
the reader nothing.

and on a machine where the pair does work, the same line reads
`Toolkit: 13.5.1 ✅ can build for this sm_75 card (newest it knows: compute_121)`. The
JSON carries `toolkit_arch: { toolkit, card, newest, count, card_supported, selected,
suggestion }`, so a CI
job can assert the pair instead of reading prose.

No line is printed when there is no card to compare against, which covers a build host
and a container whose card cannot be named. The sentence would have to hedge in both,
and neither is worth a line about hardware they do not have; `verify --arch` is the
command that answers a question about somebody else's card.

## Proving gate 2 after the install

`doctor` predicts gate 2 from the host. `cudamgr verify <version> --compile` proves
it, by compiling a kernel with the installed `nvcc` and the host compiler. It needs
no GPU, so the same command that a user runs on a workstation runs in CI.

This is the output on a host with GCC 16 and CUDA 12.6.3 installed. Every file
check passes and the compile is what fails, which is the whole point of the command:

```
  ok       tree     /home/mohak/.cudamgr/versions/12.6.3
  note     marker   not recorded (installed before 0.6.17)
  ok       nvcc     Cuda compilation tools, release 12.6, V12.6.85
  ok       header   /home/mohak/.cudamgr/versions/12.6.3/include/cuda_runtime.h
  ok       runtime  /home/mohak/.cudamgr/versions/12.6.3/lib64/libcudart.so
  FAIL     compile  g++ (GCC) 16.2.1 20260810 is too new for this toolkit
                    (nvcc: unsupported GNU version! gcc versions later than 13 are
                    not supported). Use an older host compiler or a newer CUDA;
                    -allow-unsupported-compiler overrides nvcc's check at your own risk.
```

The band is per toolkit, which is why `verify` reads nvcc's own message instead of
carrying a table: the same host with 11.8.0 installed says "gcc versions later than
11 are not supported", and with 12.6.3 it says "later than 13". Both were measured
on this host, in that order. A hardcoded limit would eventually lie for one of them.

Two design points are worth keeping:

- The remedy is chosen from the check that failed. Only `compile` failing means
  "reinstall will not help, change the compiler or the CUDA version"; any other
  failure means "the tree is damaged, reinstall with `--force`". Advice that does
  not address the actual failure is worse than silence.
- `marker` is reported and is not required, because every tree installed before
  0.6.17 legitimately has no marker.

### The kernel is compiled for the card in the machine, as of 0.30.0

`--compile` ran `nvcc` with no `-arch`, so it compiled for nvcc's **default**
architecture. On a workstation that is close enough by luck; on a build host that
proves a toolkit for a card it does not have, it proved nothing about that card. The
check now reads the GPU's compute capability (`sm_75` here) and passes it on, and the
`compile` line says which architecture it used:

```
  ok       compile  kernel.cu compiled for sm_75 to 4240 bytes
```

A host with no GPU keeps the old behaviour and says so, because the only honest
sentence there is the one that admits it did not test a card:

```
  ok       compile  kernel.cu compiled to 4240 bytes for nvcc's default architecture (no GPU detected)
```

There is a third machine, and it used to get that same sentence: a container with a card
passed through and nothing able to read its compute capability, because `nvidia-smi` is
not in the image and `lspci` is not either. "No GPU detected" is false there, and it
sends the reader to look for hardware that is in the box. As of 0.32.0 it says which one
it means, and both halves are measured by the test that fakes `lspci` without
`nvidia-smi`:

```
  ok       compile  kernel.cu compiled to 6 bytes for nvcc's default architecture (a GPU is
                    present, but its compute capability could not be read; pass --arch to
                    name it)
```

The three states are a `CompileTarget` (`Arch`, `CardUnknown`, `NoCard`) rather than the
`Option<String>` they were: an option could only say "an arch" or "not an arch", and the
whole bug was that the second case is two different machines.

`--arch` sets the architecture by hand, which is what a build host needs to prove a
toolkit for the card that will run the binary:

```
cudamgr verify 12.6 --compile --arch sm_120
```

It has to name an architecture (`sm_75`, `compute_75`, `sm_90a`); `75` and `sm75` are
refused with the shape to copy instead of being handed to nvcc.

Since 0.31.0 it also works on its own, without `--compile`: whether a toolkit can build
for a card at all is a separate question from whether this host's GCC can compile
anything, and it has its own answer (next section).

### The architecture list comes from nvcc, not from a table, as of 0.31.0

"CUDA 12.8 is the first that knows `sm_120`" is a fact about a release this binary may
never hear about, and a table in the source goes stale exactly when a new card ships. So
`verify` asks the installed `nvcc --list-gpu-arch`, which needs no host compiler and no
GPU, and compares the card against that list:

```
  ok       arch     sm_75 is one of the 13 architectures this nvcc lists (newest compute_121)
```

Measured on CUDA 13.5.1, whose list is thirteen entries from `compute_75` to
`compute_121`. CUDA 11.8.0 lists sixteen, from `compute_35` to `compute_90`, and that is
what a Blackwell buyer sees:

```
  FAIL     arch     this nvcc lists 16 architectures and sm_120 is not one of them; the newest it knows is compute_90

error: CUDA 11.8.0 did not pass verification. 11.8.0 cannot build for sm_120. Its nvcc
publishes a fixed list of architectures and that one is not in it, so a newer CUDA is
the fix; reinstalling 11.8.0 will not add it, and the host compiler is not involved.
```

Three properties are on purpose:

- **The check is required.** A toolkit that cannot build for the card in the machine is
  not a working install for that machine, so the command fails rather than warning. On a
  build host with no GPU there is nothing to compare, and the check is simply absent.
- **Silence produces no claim.** If nvcc does not answer the flag, no `arch` line is
  printed at all. A fabricated pass is worse than a missing line.
- **Digits are a major and a minor, not a number.** `sm_120` is 12.0 and `sm_121` is
  12.1, and `sm_90` sorts below `sm_100`. Sorting the strings would call `sm_90` newer
  than `sm_100` and everything after that would be wrong. nvcc itself prints them out
  of order (`compute_107` comes after `compute_121` in the 13.5.1 list), so sorting is
  not optional.

### An architecture nvcc does not know is not a host-compiler problem

Before 0.30.0 every compile failure produced the GCC advice, so asking an old toolkit
for a new card sent people to reinstall a compiler that was never involved:

```
nvcc fatal : Value 'sm_120' is not defined for option 'gpu-architecture'
```

That message is quoted from CUDA 11.8.0 asked for `sm_120`. The failure is now
classified from what nvcc said, and the three sentences are different:

| nvcc said | Remedy |
|---|---|
| `unsupported gpu architecture` / `not defined for option 'gpu-architecture'` | this toolkit predates the card; a newer CUDA is the fix, the host compiler is not involved |
| `unsupported GNU version`, `Microsoft Visual Studio version` | change the host compiler or the CUDA version (gate 2) |
| `Cannot find compiler 'cl.exe' in PATH`, `Failed to find compilation tools` | nvcc never reached a compiler; on Windows open a Developer Command Prompt, on Linux install gcc |
| anything else | the tree is damaged; reinstall with `--force` |

The third row is the one Windows users meet first, because `cl.exe` is only on `PATH` inside
a Developer Command Prompt. It was answered with "the compile failed for a reason this
command does not classify" until 0.38.0, which sends someone to reinstall a toolkit whose
files are all present.

## Why `doctor` is the right place for this

Both compile gates are decided by the **host**, and both are cheap to detect,
while the consequence is a 700 MB download and a failed build an hour later. So
they are reported before the download, alongside the driver check that
`cudamgr` was built around. A version manager that installs a toolkit you cannot
compile with has not done its job.

## What nvcc refusal now says

nvcc states the window it accepts inside its own error, for example "Only the versions
between 2017 and 2022 (build versions 19.20 and 19.44) are supported". `verify --compile`
parses that sentence and repeats it, because "install an older compiler" is wrong advice for
a machine that already has one installed side by side: the fix is to select it.

`cudamgr explain` parses the same sentence with the same function, `msvc_window`, and prints
the window as its own field, so a pasted error gets the answer the compile check would have
given. Until 0.43.0 it got the Linux sentence instead, and the classifier did not recognise
the message at all: the most common Windows compile failure was answered with "this does not
match a failure this version knows".

```
Microsoft (R) C/C++ Optimizing Compiler Version 19.52.37032 for x64 is newer than this
toolkit accepts. nvcc supports an older MSVC than the one installed; select it with
`vcvars64.bat -vcvars_ver=<version>` before retrying. -allow-unsupported-compiler overrides
nvcc's check at your own risk.
```

That is the text measured on `windows-latest` on 2026-12-21, where the default toolset is
14.52 and selecting `-vcvars_ver=14.44.35207` compiles a kernel. Four tests hold the shape:
with a window, without one, the GCC wording, and a failure with no known cause keeping
nvcc's own words rather than inventing a cause.

## The first failure most people meet: a header the compiler cannot find

`g++ -c app.cpp` on a machine whose `CUDA_HOME` is unset prints this, measured on the
development host with CUDA 13.5.1 on 2026-12-23:

```
app.cpp:1:10: fatal error: cuda_runtime.h: No such file or directory
    1 | #include <cuda_runtime.h>
      |          ^~~~~~~~~~~~~~~~
compilation terminated.
```

It is not a damaged installation and not a missing runtime: the toolkit is on disk and the
include path does not point at it. Two commands prove that on the same file:
`g++ -I/opt/cuda/include -c app.cpp` writes `app.o`, and `nvcc -c app.cpp` writes the same
`app.o` with no `-I` at all, because nvcc passes its own include directory.

MSVC says the same thing in different words, `fatal error C1083: Cannot open include file:
'cuda_runtime.h'`, and the fix is the project's include directories rather than a flag.

Since 0.65.0 `explain` answers this as `missing_header` and names the directory to add. It
was added because the earlier classifier fell through to "this does not match a failure this
version knows" for the single most common first build error, while answering the two
link-stage cousins correctly. A header that exists and fails on its own line is deliberately
not this kind: the file was found, so the include path is not the answer.

## Where the code is

| File | Responsibility |
|---|---|
| `src/system/compiler.rs` | Detects gcc/clang/MSVC, parses versions, and turns (compiler version, CUDA line) into a verdict: supported, too old, too new for that line, or above what was measured |
| `src/system/glibc.rs` | Reads the host libc, applies the 2.41 threshold, and explains it |
| `src/system/report.rs` | `judge_against_the_cuda_line` sets `compiler.is_compatible` from the driver's ceiling, then turns all three gates into the warnings and the `--json` fields above |
| `src/install/verify.rs` | The post-install proof: runs `nvcc`, checks the header and runtime, and compiles a kernel with `--compile`. On Windows it reads the `cl` banner and, when nvcc refuses that compiler, names the build window nvcc itself states and the `vcvars64.bat -vcvars_ver` command that selects one inside it. `msvc_window`, `host_family` and `classify_compile_failure` are shared with `explain`, so a pasted error and a real compile cannot be told different stories |

`src/system/glibc.rs` carries the same measurement table in its module docs and
asserts it in tests, so changing the threshold means changing a test that quotes
the evidence. That is deliberate: this knowledge was expensive, and the next
person should inherit the receipts rather than the conclusion.
