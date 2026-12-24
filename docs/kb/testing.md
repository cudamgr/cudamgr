# Testing

What the suite covers, what it deliberately does not, and how to run a real install without
touching your own profile.

**The count moves.** This file first recorded 121 test functions; twenty minutes later the same
command counted 140, because `src/` was being edited while these notes were written. Count it
rather than trusting a number:

```sh
grep -rc '#\[test\]\|#\[tokio::test\]' src tests --include=*.rs | awk -F: '{s+=$2} END {print s}'
```

## Three layers

| Layer | Where | What it can reach |
|---|---|---|
| Unit tests, in-crate | `#[cfg(test)]` modules under `src/`: `cli/tests.rs`, `config/session.rs`, `config/tests.rs`, `config/path.rs`, `install/mod.rs`, `install/redist.rs`, `install/downloader.rs`, `system/tests.rs`, `system/platform_tests.rs`, `system/executable.rs`, `system/gpu.rs`, `system/cuda.rs`, `version/registry.rs`, `fsutil.rs` | anything `pub` or local to the crate |
| CLI binary tests | `tests/cli_integration_test.rs`, 8 tests | the real executable, via `env!("CARGO_BIN_EXE_cudamgr")` (`:9-11`) |
| Library integration | `tests/integration_test.rs`, 2 tests | the crate as a dependency (`:1-3`) |
| Shell suites, outside `cargo test` | `tests/install-sh/run.sh`, `tests/install-ps1/run.sh`, `tests/update/run.sh` (CI job `installers, off their platforms`) | both installers, and the self-updater: `install.sh` against a local server, `install.ps1` under `pwsh` against the real release files, `update` against a fake release tree where three of the five cases must refuse and write nothing |

At the time of writing: 124 `#[test]` and 6 `#[tokio::test]` in `src/`, 10 in `tests/`. The CLI
tests spawn the built binary rather than `cargo run`, which the module docstring justifies,
`cargo run` deadlocks on the package-cache lock (`tests/cli_integration_test.rs:1-5`).

## What the categories are

- **Argument surface**: `--help` documents every subcommand (`cli_integration_test.rs:28-50`),
  every `--help` builds (`:91-116`, a guard against clap id conflicts that only panic in debug
  builds), unknown subcommands exit 2 (`:118-127`), an invalid version is rejected before any
  network call (`:129-142`), `--version` prints the crate version (`:52-62`), and
  `install --help` must not advertise a flag it ignores (`:74-86`). Per-args validation and the
  existence of each handler: `src/cli/tests.rs:5-71`.
- **Path safety**: `safe_relative_path` accepts normal entries and rejects escapes in both
  separator spellings (`install/mod.rs:609-668`); zip traversal is refused while normal entries
  still extract (`:671-723`).
- **The 0444 replacement**: a read-only `LICENSE` replaced through both the zip path and the
  merge (`install/mod.rs:726-774`), see [invariants.md](invariants.md).
- **Guard rollback**: an armed guard removes the prefix, a disarmed one keeps it
  (`install/mod.rs:777-801`).
- **Manifest and profiles**: platform extraction, checksum normalisation, filename rejection,
  size labels, profile membership, non-substring matching, `total_size` giving up on an unknown
  size, version-index parsing and dedup (`install/redist.rs:401-562`).
- **Checksums**: verify and reject paths, plus `format_bytes` (`install/downloader.rs`).
- **Shell rendering**: the table at the end of [shell-activation.md](shell-activation.md).
- **Detection parsing**: `os-release` and `lsb_release` fixtures (`system/platform_tests.rs`,
  `system/tests.rs`), driver→CUDA mapping, GPU parsing including mock `nvidia-smi` output
  (`system/gpu.rs`), toolkit discovery and dedup (`system/cuda.rs`).
- **State**: registry add/remove/find, corrupt-file quarantine, and atomic write leaving no
  temp files (`version/registry.rs`, `fsutil.rs:84-140`).

## The isolation trick

One environment variable relocates everything, and that is the point: `CUDAMGR_HOME`
decides one root, and every file the tool owns lives under it. On Unix, `HOME` does
the same thing without it; on Windows `dirs::home_dir` reads the profile known folder,
which no environment variable moves, so `CUDAMGR_HOME` is the only way a Windows CI
job can sandbox the state. The integration suite uses it for that reason.

| State | Path | Code |
|---|---|---|
| Toolkit tree | `$HOME/.cudamgr/versions` | `config/types.rs:60` |
| `registry.json` | `$HOME/.cudamgr/registry.json` | `version/registry.rs:24-34` |
| `compatibility.json` cache | `$HOME/.cudamgr/compatibility.json` | `system/compatibility.rs:135-145` |
| config, download cache | `$HOME/.cudamgr/config.json`, `$HOME/.cudamgr/cache` | `config/types.rs:61`, `:103-106` |

This used to be three roots that disagreed: the registry followed
`dirs::data_local_dir()` (so `$XDG_DATA_HOME` on Linux and `%LOCALAPPDATA%` on Windows),
the trees followed `$HOME`, and the compatibility cache was hardcoded to
`$HOME/.local/share/cudamgr` on every non-Windows host. A CI job that isolated `HOME`
installed a real toolkit into the sandbox and registered it outside it, so `list` came
back empty and the next `install` downloaded it again.

0.6.19 put everything under `cudamgr_root()`. `$XDG_DATA_HOME` is now deliberately
ignored, which is a departure from the XDG base directory spec and was chosen on
purpose: the toolkit trees are multi-gigabyte and have always lived in `~/.cudamgr`, so
following the spec for the small files only would keep the split that caused the bug.
The old registry is copied to the new location once, on the first command that loads it
(`registry.rs::migrate_from_legacy`), and the old file is left alone so a rollback still
finds it. Only entries whose tree is under the root being migrated into are carried,
because the old file is found through the *data* directory, which a sandbox `HOME` does
not move: with `$XDG_DATA_HOME` exported by a desktop session, a scratch home inherited
the real registry and `install` then refused because a real tree was "already installed"
there. Entries for trees elsewhere describe a different root, so they are dropped.

`tests/state_layout_test.rs` is the guard: it seeds a registry at the old location and
checks the upgrade keeps it, and it runs `uninstall` and checks the write lands in the
state root and never in the data directory. Both tests fail on the old layout, which is
how they were checked.

`list` still says so itself: if `<install root>/versions` holds directories the registry
does not list, it prints them with the registry path it read (0.6.5).

## Reproducing a real install without touching your profile

```sh
export HOME=/tmp/cm-repro/home
unset XDG_DATA_HOME                         # no longer read, but keep the sandbox clean
mkdir -p "$HOME"

cargo build --release
install -Dm755 target/release/cudamgr "$HOME/.local/bin/cudamgr"
export PATH="$HOME/.local/bin:$PATH"

cudamgr --version
cudamgr doctor
cudamgr install 11.8 --minimal --dry-run    # prints the plan, downloads nothing
cudamgr install 11.8 --minimal -y
cudamgr use 11.8
eval "$(cudamgr env)"
nvcc --version
```

`--dry-run` is the cheapest check of the manifest, profile and size arithmetic: it stops after
printing the plan (`commands.rs:657-660`). Everything the run creates is under the two temporary
directories, so deleting them is a complete cleanup.

## Hostile input, and the bug it found on day one

`tests/pwsh/run.sh` parses and executes the PowerShell we print, in a real `pwsh`. It
exists because three bugs shipped in that surface at once, none of which any substring
assertion could see: a hook that did not parse, `PATH` split on the wrong separator, and
the wrong case for `PATH`. The `shells` job runs it on every push.

`tests/shells/run.sh` is the same idea for bash, zsh and fish, and it now covers the whole
claim a project switch makes: applying `env` twice leaves one entry, `cd` into a pinned
tree applies `.cuda-version`, `cd` back out restores the global selection, and one `cd`
stays inside a 25 ms budget (measured 3 ms here, printed on every run). A shell that is
not installed is skipped by name, so a developer box says "bash passed, zsh and fish were
not here" instead of a silent single-shell pass. The budget exists because the launch film
puts "0.01 SEC" on screen: if a future change makes activation load the registry twice or
reach for the network, that number becomes a lie nobody is watching.

`tests/adversarial.rs` is the layer between examples and a fuzzer. It feeds truncations
and pseudo-random bytes to the parsers that read things this program does not control:
NVIDIA's index, `registry.json`, and version strings in it. The generator is 12 lines of
xorshift and a fixed seed, so a failure is reproducible without installing a shrinker.
`proptest` would find more, and it is a dependency plus a nightly toolchain in CI; the
trade is written down here so the next person can revisit it.

It found a real bug on the first run. The registry loader accepted
`install_path: "<root>/versions/../../VICTIM"`, and `uninstall` deleted that directory:
the containment check was `starts_with`, which compares components, so the traversal
passed while resolving outside the tree. Reproduced against the published `0.6.14`, and
`0.6.15` drops the entry instead. Two lessons, both now enforced:

- A document being valid JSON says nothing about whether its contents are safe to act
  on. Corruption and hostility are different tests; the loader had one and not the other.
- The boundary is the syscall that uses a value, not the parser that produced it. Hence
  the same rule in two places.

## Faking an executable on Windows

Most of the toolkit tests fake `nvcc` with a shell script, which is honest on Unix and
impossible on Windows: the compiler there is `nvcc.exe`, and a `.bat` renamed to `.exe` is
not a program. That gap is why a whole class of the card-versus-toolkit behaviour was
proved on one platform only.

`tests/doctor_stub_test.rs` closes it by compiling two twenty-line Rust programs with
`rustc` - one that answers `--version` and `--list-gpu-arch`, one that answers
`--query-gpu` - and running the real binary against them with `PATH` pointing at that one
directory. The same test body therefore means the same thing on `ubuntu-latest` and on
`windows-latest`: the tool has to find the compiler by the name the platform uses, read its
list, and compare it with the card the driver reports. It costs 0.3 s locally and needs
nothing but the toolchain that is already running the tests.

The general rule: when a fixture has to be an executable, compile one instead of writing a
script, and the test becomes portable by construction.

The first version of that file still went red on Windows, and the reason is worth keeping:
it built its sandbox `registry.json` with `format!`, dropping `tree.display()` into a JSON
string. On Unix that is `/tmp/x/home/versions/11.8.0` and it parses. On Windows it is
`C:\Users\RUNNER~1\...`, where `\U` is an escape sequence, so the document is not JSON, the
loader correctly quarantined the file as corrupt, and the test then asserted against the
answer for an empty registry. Nothing was wrong with the product: the fixture had quietly
become a different fixture on the platform that needed it. Build fixture JSON with
`serde_json::json!` and let the serializer escape, or escape by hand as
`tests/state_layout_test.rs` does. A hand-written JSON string in a test is a Unix-shaped
assumption.

The other half of the lesson is about the product, and it is the reason the failure was
silent rather than obvious: a quarantined registry used to say so only through
`tracing::warn!`, so the run that moved a user's registry printed nothing about it. It
prints on stderr now, which is also what makes a test like this able to tell "the fixture
was rejected" from "the answer is empty".

## Three ways a passing check still lied

All three were found while shipping 0.30.0, and all three passed their tests first.

**A substring guard is defeated by a line break.** `tests/launch_status_test.rs` exists to
stop `LAUNCH.md` telling the world that aarch64 is refused while the release ships aarch64
binaries. It compared `text.to_lowercase().contains("aarch64 is refused")` against the raw
file. The paragraph said exactly that, wrapped:

```
What is still true: **no macOS build** (CUDA left macOS) and **aarch64 is
refused**, because NVIDIA's redistributables are x86_64.
```

The newline between `is` and `refused` meant the check never fired, and the sentence
survived fifteen releases. Markdown is wrapped by hand, so any guard that reads prose has
to collapse whitespace before comparing: `normalized()` in that file joins every run of
whitespace, and a second test feeds it the wrapped fixture and asserts the raw comparison
misses it, so the helper cannot quietly regress to the version that failed.

**A value resolved for one branch leaked into the output of another.** `verify` reads the
GPU's compute capability whether or not `--compile` was passed, and the report copied that
arch unconditionally, so `verify --json` without `--compile` advertised
`compile_arch: "sm_75"` for a run that compiled nothing. The JSON test that caught it
asserted the field was **absent**, not that it was plausible, which is the only kind of
assertion that finds an over-claim. If nothing was proved about a card, the document must
say nothing about a card.

**The sentence that explains a failure lived in the branch CI does not run.** The remedy
for a failed check was printed by the prose path; `--json` emitted its document and
returned an error naming only the version, so a CI log showed a red job with no advice in
it. Every sentence a human needs belongs in the document, not only on the terminal: JSON
mode is read by people too, and the remedy is now a field that survives into the log.

## A fourth, found three times in one evening

**The fix sentence is the platform's, so an assertion written on Linux fails on Windows.**
Three tests in a row asserted the Linux half of a two-platform answer: `-lcudart` where
Windows says `cudart.lib`, `nvcc -o app app.cu` where Windows says `nvcc -o app.exe app.cu`,
and `-L` / `lib64` where Windows says "library directories". Each passed locally and failed
on `windows-latest`, which is the correct place for that failure to happen and a waste of a
run every time.

The rule: a test that reads a sentence built by `if cfg!(windows)` has to read the branch it
is running in, with `cfg!(windows)` in the test as well. `tests/explain_test.rs` does that
with a `(command, token)` pair selected at the top of the test, which is the shape to copy.

## Two traps when probing the released binary

Both cost real time on 22 December 2026, and both look like a product bug until you
see them.

**`HOME` has to exist.** `cudamgr_root()` refuses a home directory that is not a
directory, because with `HOME` unset it must not guess `.` for a multi-gigabyte
install. A sandbox written as `HOME=/var/tmp/probe/h` without a `mkdir -p` therefore
produces a perfectly correct error document, and two probes that evening "found" a
missing `data` key which was really that refusal. Create the directory first, or set
`CUDAMGR_HOME`, and a probe that reads `data` will mean what it says.

**On Windows, a `HOME` sandbox does not move the state root.** `dirs::home_dir()` reads the
profile known folder there, which no environment variable redirects, so a test that seeds
`HOME` builds its fixture in one place and the binary looks in another. `CUDAMGR_HOME` is
the documented seam and works on all three platforms; `tests/gc_test.rs` sets it and says
why. This cost a `windows-latest` round trip on 22 December 2026: three `gc` tests asserted
on a document that was an error, because the sandbox home was not the one being read.

**The debug profile and the release profile are not the same program.** `cargo test`
builds debug, and the shipped artifact is `--release` with fat LTO. `0.13.6` passed
every test and shipped a broken-pipe fix that aborted with `SIGABRT`, because
`[profile.release]` had `panic = "abort"` and `catch_unwind` had nothing to catch
(`invariants.md`, "A closed pipe is not a crash"). Anything that depends on unwinding,
on a stack trace, or on `RUST_BACKTRACE` must be checked against a `cargo build
--release` binary or, better, against the file the release workflow uploads.

The general rule those two share: a probe asserts what it thinks it is asserting only
when the fixture is exactly what a user has. A missing `mkdir`, or the wrong profile,
turns a real answer into a confident wrong one.

## A fixture must not be a file this process just wrote

The arch and compile tests need a fake `nvcc`. Each one used to write a shell script and then
execute it, and in a test process with a dozen threads that is a race: another test's `fork`
can happen between the write and the exec, the child inherits this process's write handle on
the file, and the exec fails with `Text file busy (os error 26)`. Measured on 2026-12-24: one
full `cargo test --lib` run in twenty was red, on whichever arch test lost the race, and zero
in forty runs of a single test alone.

The first hypothesis was that the child never started or exited 127, and a retry went into
`supported_archs`. It did not help, because both attempts land inside the same window. The
retry was removed, and the failing assertion was changed to print the checks it did get, which
is what surfaced the `exec` error.

The fix is the fixture: one fake compiled once per process with `rustc`, with its behaviour in
a `mode` file beside it, and every test pointing at it with a symlink. Nothing this process
writes is ever the thing it executes. Twenty five consecutive runs are green, and
`the_fake_nvcc_is_never_a_file_this_process_writes` holds the shape.

## `doctor`'s exit code is about the machine, not about whether it ran

`doctor` exits non-zero on a host whose compatibility status is `Incompatible`, and a hosted
runner with no GPU is exactly that. A test that asserted `output.status.success()` on it would
pass on the developer's machine and fail on every CI job, which is what happened to
`tests/doctor_reclaimable_total_test.rs` on 2026-12-24: three jobs red, the local suite green.

The rule: a test that is about what `doctor` prints asserts on the text or the document, never
on the exit code. `tests/cli_integration_test.rs` accepts either outcome on purpose, and that
is the pattern to copy.

## Three things the suite deliberately cannot cover

1. **A GPU, a driver, or a working `nvcc`.** Hosted CI runners have none, so `doctor` is tested
   for producing a report and an exit code, not for being right about your card
   (`tests/cli_integration_test.rs:144-161` accepts either outcome), and `LAUNCH.md` prices a
   GPU runner as the fix for CI.

   **What changed:** that gap is now closable on any machine with a card in it.
   `scripts/gpu-smoke.sh [version]` compiles a kernel with an installed toolkit and runs it,
   failing unless the result matches a CPU-computed sum. Because a CUDA 12.x install cannot
   compile on a glibc 2.41+ host at all (see `src/system/glibc.rs`), the script borrows a
   container's libc and GPU while testing the toolkit CudaMgr actually installed. Both 12.6.3
   and 11.8.0 were verified this way on a GTX 1650; it picks a host compiler the toolkit line
   accepts, because `apt-get install g++` in `ubuntu:24.04` gives gcc 13 and CUDA 11.8 refuses
   anything past gcc 11.
2. **Real Windows and registry semantics.** The in-crate PowerShell tests are Rust models of
   `-like` and of the filter (`session.rs:563-604`); `write_user_path` has no unit test at all,
   `path.rs:227-247` tests only `has_expansion_reference`. CI runs `cargo test` on
   `windows-latest` (`ci.yml`), so `cfg(windows)` code compiles and any test that reaches it
   runs, but none reaches the registry write.

   **What changed:** `install.ps1` is now *executed*, off Windows, by
   `tests/install-ps1/run.sh`. PowerShell 7 ships on Ubuntu runners. The network and
   `HKCU:\Environment` are mocked; the installer's own version resolution, `SHA256SUMS`
   lookup, `Get-FileHash`, move and PATH branch selection all run for real, and the three
   refusal paths are asserted to leave no binary behind. The registry type is now exercised too: that script seeds
   `HKCU\Environment\Path` as `REG_EXPAND_SZ`, runs `use` (the published `.exe`), and requires
   the type and its `%VAR%` entries to survive, plus the mirror case, a plain `REG_SZ` PATH that
   must stay `REG_SZ` with a literal `100%done` intact. Wine is not Windows and does not claim to
   be, but these are the real `winreg` calls rather than a model of them. See [platforms.md](platforms.md).

   **And the shipped binary is executed, not just compiled.** `cargo test` on `windows-latest`
   builds a test harness; it never runs the artifact a user downloads. `tests/windows-wine/run.sh`
   downloads the released `.exe`, checks its `SHA256SUMS` entry, and runs it under Wine in
   `scottyhardy/docker-wine`. Eight assertions cover the `cfg(windows)` branch of the real binary:
   `--version`, a `--json` envelope that must be exactly one document, the PowerShell hook from
   `init`, `doctor` detecting a Windows host, the two registry round-trips that keep a
   `REG_EXPAND_SZ` PATH from being flattened to `REG_SZ` and the reverse, and (0.21.0) the two
   fields whose Windows answer is a decision: `current --json` carries `path_shadow` and must not
   carry `lib_shadow`, and `list --available --json` serializes `runnable` as `null` with no
   `nvidia-smi` rather than `true`. That is what caught 0.5.5 → 0.5.7 importing
   `VCRUNTIME140.dll`: the binary compiled fine on `windows-latest` and refused to start on a
   machine without the VC++ redistributable. It is `workflow_dispatch` plus a weekly cron
   (`windows-wine.yml`) rather than per-push, because the Wine image is a 400 MB pull and the
   release asset it tests is already immutable.

   Two traps worth remembering, both of which made the job fail in ways that looked like our
   bug and were not. `mktemp -d` is `0700`, and the image runs as uid 1010, so the bind mount
   must be `chmod 755` first, the symptom was four *empty* assertion lines, not an error. And
   Docker's default seccomp profile blocks the socket wineserver wants, which surfaces as
   `wine: socket : Function not implemented`; the job passes `--security-opt seccomp=unconfined`.
   Print stderr and the container's uid before concluding anything about a Wine failure.

   The third trap is ours, not Docker's: the harness wrote `registry.json` to
   `%LOCALAPPDATA%\cudamgr`, where it lived before 0.6.19 moved it to
   `%USERPROFILE%\.cudamgr`. The one-time migration carries only entries whose tree is under
   the new root, and the test's tree is `C:\cudamgr-test`, so the entry was dropped and `use`
   answered "not installed". The job had been red since the move and nobody saw it, because a
   weekly schedule is the only thing that runs it. When a test seeds state for the binary, seed
   it where the binary looks, and let the failure print that directory.
3. **The network, in `cargo test`.** No unit or integration test issues an HTTP request:
   `CompatibilityRegistry::new` loads from cache or built-in defaults and never fetches
   (`system/compatibility.rs:52-69`). The one suite that does use the network is
   `tests/install-ps1/run.sh`, deliberately: it downloads the current release's asset and
   `SHA256SUMS` so the installer is tested against what users actually get, and that also
   makes a release with mismatched checksums fail CI. Manifest
   drift, API rate limits, a moved CDN path and the contents of a real archive are therefore
   untested by `cargo test`. `DEVELOPER.md:140-152` lists the rest of the known gaps: proxy
   support, TensorRT, and the Windows `PATH` registry path. Resumable downloads are unit-tested
   on a network-free transfer core and were verified by killing a real 710 MB transfer at 205 MB
   and resuming it; the Windows `PATH` registry path still needs a Windows runner. cuDNN installation
   is covered by unit tests and was verified by hand against the real 700 MB archives; it is out
   of CI because of their size.

The ordinary loop is `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test` (`README.md:160-166`), run in CI on three runners (`ci.yml:18-60`) plus
`cargo deny check` for licences and advisories (`ci.yml:45-51`).

## A test that sets an environment variable needs a lock, not a comment

Two tests in `tests/cudnn_offline_test.rs` each point `CUDAMGR_HOME` at a sandbox of their own.
Rust runs the tests in one binary on parallel threads, and the config is read from the
environment when it is first needed, so the first test's cache lookup was answered by the second
test's sandbox. The failure read like the cache had not been written at all: exactly the message
a missing fallback produces, which is why it is worth knowing the difference.

They now hold a `Mutex` for the duration of the environment change and the work that depends on
it. A comment saying they "take turns" was what the first version had, and a comment is not a
lock. The rule: a test that mutates the environment, or the process-wide state root, takes the
lock, and the lock is held until the assertions are finished, not just until the `set_var`.

## A fabricated home directory is not the home directory on Windows

Every sandbox in `tests/` sets `HOME` (and `USERPROFILE`) to a temporary directory, which is how
`cudamgr_root()` is steered. `dirs::home_dir()` is what `fsutil::tildify` asks, and on Windows it
answers from `SHGetKnownFolderPath`, not from the environment: the sandbox root is
`C:\Users\runneradmin\AppData\Local\Temp\...`, the real profile is `C:\Users\runneradmin`, and the
path is therefore not shortened at all. A test that asserted `available for ~/.cudamgr` passed on
Linux and failed on Windows for a reason that had nothing to do with the line under test.

The rule: a test that fabricates a home asserts on the part of the sentence it is testing (the
figure, and that a volume is named), never on the short form, which depends on a profile the
test cannot set. Four test files were fixed by the release that found this.

## A path formatted for display carries the host's separator

`gc` groups cached files by the directory their name starts with. The name is the relative path
rendered by `Path::display`, so on Linux it is `manifests/redistrib_12.6.3.json` and on Windows
it is `manifests\redistrib_12.6.3.json`. The first version split on `/` alone, which put every
manifest on Windows into a group called `other`, and the Windows job said so on the release that
introduced the grouping.

The rule: a function that classifies a rendered path splits on both separators, and a test over
that rule feeds it a Windows-shaped string on whatever host the test runs. `cache_kind` has such
a test in `src/cli/tests.rs` precisely because the interesting input cannot come from the machine
the test runs on.

## A fixture built on first use is a fixture built twice

`tests/doctor_stub_test.rs` compiles two stubs with `rustc` into one directory, and `PATH` for
every child process is that directory. Two mistakes, both of which made the same commit pass and
fail on alternating runs:

- `stub()` was check-then-compile with no lock: two tests on two threads both saw the target
  missing, both ran `rustc` against the same output path, and one test's `cudamgr` could execute a
  program the other test was still writing. On Windows that spawn is refused, `nvidia-smi` looks
  absent, and the card half of the answer falls back to WMI.
- Only one of the two tests ever asked for the compiler stub. The directory is shared, so the
  other test's answer silently depended on the first test having run far enough, and on a fast
  machine it had not: `nvcc` was absent from `PATH` and `doctor` reported this host's `/opt/cuda`
  instead of the fixture.

The rules: a lazy build in a fixture holds a lock across the check and the compile, and a sandbox
that points a child process at a shared directory builds everything that directory needs before
the first test uses it. Both live in `Sandbox::new` now, so the fixture is the same for every test
in the file regardless of order or timing.
