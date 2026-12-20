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
asserts that no line is a comment or blank — not merely that the good lines are
good.

## Trap: `doctor` exits non-zero on a runner with no GPU

`cudamgr doctor --json` still prints a complete JSON document when it decides the
system is `Incompatible`, and it exits 1 to say so. Under `set -euo pipefail` that
kills the step, which is the wrong outcome for a step whose job is to *report*.
Gate on the exit code where you mean to gate (`jq -e '.ok'`), and tolerate it
where you mean to report.

Exactly *one* document, though — that is the whole contract. `0.5.3` fixed a case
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
`bad-profile` (a negative test — a missing toolkit must fail the job, not warn).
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

## Fact: the runner's GCC is usually newer than CUDA accepts

`ubuntu-latest` ships a GCC beyond what a given CUDA release supports, and
`host_config.h` refuses it at compile time:

```
#error -- unsupported GNU version! gcc versions later than 13 are not supported!
```

This is not a cudamgr bug and there is nothing to install around it in a no-root
tool. What matters is that `doctor` answers the question *before* the download:
`doctor --json` reports `system_info.compiler.is_compatible: false` on such a host,
on this machine for GCC 16.2.1 as well. The action's step summary prints the
compiler and the verdict, so a user sees the reason instead of a wall at the end.

The compile check in `setup-action.yml` installs `g++-13` in its own step and
passes `-ccbin g++-13` to `nvcc`. That is the one recipe that reaches a linked
binary, and it is what a user on a new distro does. The `sudo` is in the
workflow's step, not in the action: the action still installs a toolkit without
root, and a job that needs to compile brings its own host compiler.

`-allow-unsupported-compiler` is **not** an alternative. It silences the version
check and then fails inside libstdc++, on GCC 14 and GCC 15 alike:

```
/usr/include/x86_64-linux-gnu/c++/14/bits/c++config.h(827): error:
    user-defined literal operator not found
    typedef __decltype(0.0bf16) __bfloat16_t;
```

CUDA 12.6 cannot parse the `__bf16` type newer libstdc++ uses. Measured by
compiling and linking the same program with GCC 13 (works, and the binary runs),
GCC 14 on `ubuntu:24.04` (fails), and GCC 15 on `ubuntu:25.10` (fails).
