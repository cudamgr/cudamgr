# CI integration

Two things exist for CI, and they were built in this order because the second
depends on the first being honest:

1. `--json`, so a job can read a result instead of scraping prose
   ([json-schema.md](json-schema.md)).
2. `env --shell github`, so a job can *receive* the environment without parsing
   shell quoting ([shell-activation.md](shell-activation.md)).

The consumer is [cudamgr/setup-cudamgr](https://github.com/cudamgr/setup-cudamgr),
a composite action. This file records the decisions and the traps.

## The three-line integration

```bash
cudamgr env --shell github >> "$GITHUB_ENV"
cudamgr current --json | jq -r '.data.path + "/bin"' >> "$GITHUB_PATH"
```

Anything more elaborate is a bug in the surface, not in the caller.

## Trap: `use --install` is not a safe default in CI

`cudamgr use <v> --install` will start a **default-profile** download (~1.1 GB)
when the version is missing, and a runner has no stdin to prompt against. Measured
on this machine: `use 11.8 --install < /dev/null` was still downloading after 180
seconds with no output, which in a job looks like a hang until the timeout.

So the action installs explicitly (`install <v> --minimal --yes`) and then calls
plain `use`, which fails fast and names the version. A misconfigured
`cuda-default` should produce one clear error, not a gigabyte of surprise.

**`use <v>` for a version that is not installed exits 1** and prints the remedy. If
you wrap it in `||`, you are hiding that.

## Trap: `set -e` and `[ test ] && cmd`

```bash
[ -n "$TOKEN" ] && args=(-H "Authorization: Bearer $TOKEN")
```

Under `set -e` a false test on the left of `&&` makes the *compound command* fail,
so the step exits when the variable is merely unset. Use `if`. This was in the
action's first draft and would have failed every job without a token.

## Trap: `$GITHUB_ENV` rejects comments, and says so too late

The `github` dialect originally began with `# cudamgr: append to $GITHUB_ENV`.
GitHub's parser does **not** skip comments: it failed the step with

```
##[error]Unable to parse your environment settings.
##[error]Invalid format '# cudamgr: append to $GITHUB_ENV'
```

A blank line is rejected the same way. Every line must be `KEY=value` or a
`KEY<<EOF` heredoc opener. There is no room for a helpful header, so the dialect
emits nothing but variables, and `github_dialect_emits_bare_key_value_lines`
asserts that no line is a comment or blank, not merely that the good lines are
good.

## Trap: `doctor` exits non-zero on a runner with no GPU

`cudamgr doctor --json` still prints a complete JSON document when it decides the
system is `Incompatible`, and it exits 1 to say so. Under `set -euo pipefail` that
kills the step, which is the wrong outcome for a step whose job is to *report*.
Gate on the exit code where you mean to gate (`jq -e '.ok'`), and tolerate it
where you mean to report.

Exactly *one* document, though, that is the whole contract. `0.5.3` fixed a case
where the payload was printed and the failure envelope was added on top, putting
two JSON values on stdout and making `jq .` reject the stream on precisely the
machines where the report matters most. If you are adding a command that reports
and then fails, it must emit once ([json-schema.md](json-schema.md)).

## Trap: a PATH in `$GITHUB_ENV` is silently discarded

GitHub documents `$GITHUB_PATH` for directories and ignores `PATH` in
`$GITHUB_ENV`. An action that emits `PATH=...` looks correct, passes review, and
does nothing. That is why the `github` dialect omits it rather than emitting it
and hoping.

## Verifying an action without GitHub

`action.yml` composite steps are shell scripts with `${{ inputs.x }}`
interpolation, so they can be extracted and run locally against a throwaway
`HOME` and file-backed `GITHUB_ENV` / `GITHUB_PATH` / `GITHUB_OUTPUT`. Three steps:

1. Parse `action.yml` and dump each `run:` block to a file (any YAML parser).
2. `bash -n` each one. This catches syntax errors before a 5-minute CI round trip.
3. Run it under `env -i` with only the variables a runner would provide, then
   prove the *next* step sees the result by loading the env file into a fresh
   `env -i` shell. That second half is the important one: it is what makes
   `$GITHUB_ENV` a real contract instead of an assumption.

This found the `use --install` problem and the `&&` problem in one sitting.

## What a runner has now proven, and what it still has not

`cudamgr/setup-cudamgr` runs five jobs on every push, and all five pass: `linux /
binary only`, `linux / one toolkit`, `linux / two toolkits`, `windows`, and
`bad-profile` (a negative test, a missing toolkit must fail the job, not warn).
That covers the real installer download, `actions/checkout`, `$GITHUB_ENV` and
`$GITHUB_PATH` with a real runner reading the files, the `windows-latest` Git
Bash, and switching default toolkits inside one job.

Dogfooding lives in `.github/workflows/setup-action.yml` in this repository,
which consumes the action at `@v1` exactly as a user would. It is a separate
workflow from `CI` on purpose: a red action must not look like a red test suite.

What is still unverified is a **GPU**. Nothing in this repository has executed a
kernel on real hardware in CI; hosted runners have none, so the dogfood compile
links a binary and runs it to assert the driverless path. `docs/audits/windows.md`
tracks the same gap for Windows.

## Fact: a current runner cannot compile CUDA 12.6 natively

Two host-side walls, and they need different answers. The full measurements,
images and exact errors are in
[toolchain-compatibility.md](toolchain-compatibility.md); what matters here is
only the consequence for a CI job:

- **Too-new GCC**: `host_config.h` refuses anything past GCC 13. Installing
  `g++-13` clears it.
- **glibc 2.41+**: CUDA 12.x cannot parse the system math headers for *any*
  compiler, and no flag fixes it. `g++-13` does not clear this one.

`ubuntu-latest` is now past 2.41, so a runner cannot compile natively at all.
That is why the compile step in `setup-action.yml` runs `nvcc` **inside**
`ubuntu:24.04`, with the toolkit the action installed mounted read-only from the
runner:

```bash
docker run --rm \
  -v "$CUDA_HOME:/cuda:ro" \
  -v /tmp/kernel.cu:/kernel.cu:ro \
  -v /tmp/in-container.sh:/inner.sh:ro \
  ubuntu:24.04 bash /inner.sh
```

Same files, a libc the headers understand; a missing header or library still
fails the job, which is what keeps the check honest. It is also what a user on a
rolling-release distro has to do, so the job tests the advice it gives.

Do not reach for `-allow-unsupported-compiler` or `nvcc -ptx` here. Both were
tried on the runner and both fail, for the reasons in
[toolchain-compatibility.md](toolchain-compatibility.md).

## A `run:` block that is a script needs `shell: bash`

`release.yml` builds four targets from one matrix, and the macOS/Linux default
shell is bash while windows-latest defaults to PowerShell. A single command works
either way; the moment the step grows into `set -eu` and `if ... fi`, PowerShell
fails to parse it and the Windows job dies with `ParserError` while the other
three pass (run 50625842265, `0.6.0`). Add `shell: bash` when the step stops being
one command. Git Bash is on the runners.

**Why it matters:** the failing platform was the one nobody was watching, and the
change that broke it was meant to be irrelevant to it. Read the job list, not just
the overall red mark: three green builds next to one red is a shell problem far
more often than a code problem.

## The one job that talks to NVIDIA

`ci.yml` runs against fixtures: a fake `nvcc`, a hand written registry, a local HTTP
server for the installers. Everything there can pass while a redist URL has moved or a
manifest has changed shape, and both of those break users before they break us.

`.github/workflows/upstream.yml` is the answer. It runs weekly and on dispatch, and it
does what a user does: `install 12.6.3 --minimal`, then `verify`, then
`verify --compile`, which builds a kernel with the `nvcc` it just downloaded and the
runner's own `gcc`. No GPU is involved, so it works on a hosted runner, and the
`compile` line says the kernel went to `nvcc`'s default architecture because there is
no card to read. On a runner that has to prove a toolkit for a specific card, add
`--arch sm_90` (see `toolchain-compatibility.md`).

Since 0.40.0 it also runs `verify --all --json` on both jobs and asserts the summary
against the version it just installed. That is the command a person runs after a driver
update, and it had only ever been run against fixtures: `--all` walks the registry, opens
each tree and reads each `nvcc --list-gpu-arch`, which is a different code path from the
single-version run the job already covered. On Windows the same step proves the command
works where the compiler is `nvcc.exe`. A job that also wants the runner's own distro CUDA
checked, rather than named as skipped, passes `--include-system`.

Measured twice on 2026-12-21, once here and once on the runner, because the
difference between the two is larger than either number suggests:

| Step | This machine (GCC 16.2.1) | `ubuntu-22.04` runner (GCC 11.4.0) |
|---|---|---|
| `install 12.6.3 --minimal --yes` | 27 s, 549 MB on disk | 11 s, 550 MB on disk |
| `verify 12.6.3` | tree, marker, nvcc, header, runtime all ok | same |
| `verify 12.6.3 --compile` | fails, and correctly: GCC 16.2.1 is outside the band | compiles in 1 s |
| `doctor --json` | `CompatibleWithWarnings`, exit 0 | `Incompatible`, exit 1, still one document |

The runner is faster because its link is, and the last row is the trap below:
a hosted runner has no GPU, so `doctor` always exits non-zero there.

That last row is why the job runs on `ubuntu-22.04` and not `ubuntu-latest`. The image's
GCC is inside the band, so a green compile means the toolkit works, not that the host
happened to be new enough. When the image is retired the job fails loudly, and the
failure is about the compiler, which is a real thing users hit.

Two details that took a run to get right:

- **One variable isolates it.** `HOME` alone moves the trees, the registry and the cache
  since 0.6.19. Before that the job also needed `XDG_DATA_HOME`, and forgetting it meant
  the step installed into the runner's real home and asserted against a registry
  elsewhere.
- **Never assert on prose.** Each step writes `--json` to a file and runs `jq -e`, and
  the failing step uploads those files as an artifact, so a red run is diagnosable
  without reproducing it.

### The Windows half

The same workflow has a `windows-install` job, and it exists because nothing had ever
installed a real toolkit on Windows. Measured on `windows-latest` on 2026-12-21:

| Step | Result |
|---|---|
| `install 12.6.3 --minimal` | 21 s, 799 MB on disk |
| `verify` | ok: `nvcc.exe`, `include\cuda_runtime.h`, `cudart64_12.dll` |
| `env --shell powershell` | activated in a real pwsh; `nvcc` on PATH reports `cuda_12.6.r12.6/compiler.35059454_0` |
| the `$PROFILE` hook | parses, defines `__cudamgr_hook`, and activates on `Set-Location` |
| `verify --compile`, default toolset | refused by nvcc: the image's MSVC is 19.52, newer than CUDA 12.6 accepts |
| `verify --compile`, `-vcvars_ver=14.44.35207` | **compiles**, measured 2026-12-21 (run 50836191598) |

The image ships several MSVC toolsets side by side, so the step no longer stops at the first
refusal. It lists `VC\Tools\MSVC`, newest first, and for each one writes a `cmd` file that
calls `vcvars64 -vcvars_ver=<toolset>`, runs `verify --compile --json`, and exits with its
status. The first toolset nvcc accepts is the one that compiles, and the step names it.

Two things were learned building that loop. Importing `vcvars64.bat` twice into one
PowerShell process leaves a `PATH` the second attempt cannot use, which surfaced as
`cl.exe is not recognized` for a toolset that had just printed its banner; one `cmd` per
attempt is both the fix and what a person does. And the first version of the step used
`"$label: ..."` in a string, which PowerShell reads as a scope-qualified variable and
refuses to parse. That is now impossible to repeat: `scripts/extract-pwsh-blocks.sh` pulls
every `shell: pwsh` block out of the workflows and `tests/pwsh/run.sh` parses each one,
writing a block with the exact bug and asserting the parser rejects it.

There is no sandbox on Windows on purpose: `dirs::home_dir()` reads a Win32 known folder
that no environment variable redirects, so the job installs into the runner's profile. That
is what a user gets, and a disposable runner is the only safe place to do it unattended.

The job is not on `push` on purpose: it downloads from someone else's servers, and
upstream does not change between two commits. Running it by hand:

```sh
gh workflow run upstream.yml
gh run watch
```

## Run the other platform's clippy before you push

Both Windows targets are installed locally (`rustup target list --installed`), so
`cargo clippy --target x86_64-pc-windows-gnu --all-targets -- -D warnings` runs
the same analysis the windows-latest job does, in seconds, instead of one CI
round-trip.

Three failures so far were all this shape, code that is correct on Linux and
dead, unused or unparseable on Windows:

1. `pick_username` gated behind `#[cfg(unix)]` at the call site but not the
   definition, so it was dead code on Windows (`-D dead-code` is implied by
   `-D warnings`).
2. A workflow `run:` block that grew into a bash script without `shell: bash`.
3. Earlier, `std::os::unix` imports used in a test module that compiled on both.

**Why it keeps happening:** the change is written on Linux, for a Linux problem,
and the platform annotation is treated as an afterthought. If a new item, import
or test only makes sense on Unix, the `#[cfg]` belongs on the *definition*, not
just on the code that calls it.

## Trap: `gh run list --branch main --limit 1` is not the CI result

Six releases carried a red Windows job for one day and the release notes said the gates were
green, because the check that was run was

```
gh run list --branch main --limit 1 --json conclusion
```

and that command returns the newest run of *any* workflow. This repository has three workflows
per commit (`CI`, `Code Quality`, `setup-action`), so the newest run is usually `setup-action`:
a job that only needs the composite action to resolve and passes while `CI` is failing. Five
releases in a row, `0.79.0` to `0.83.0`, were published on a green tick from the wrong workflow.

The check that is actually the gate:

```
gh run list --workflow CI --commit <sha> --json conclusion
```

**Why it is written down:** a status query that does not name the workflow is a query about
"something finished", not about "the tests passed". The failure mode is silent, because a
passing unrelated job produces exactly the output an operator wants to see.
