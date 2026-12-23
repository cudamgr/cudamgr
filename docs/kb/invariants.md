# Invariants

Properties that must hold on every change. Each one exists because breaking it
shipped a bug to users or would have. Nothing here is stylistic.

## Never install unverified bytes

`src/install/downloader.rs` hashes the bytes as they stream to disk, compares the
final digest against the SHA256 published in NVIDIA's redist manifest, and deletes
the file when it does not match (`check_digest`). Nothing is extracted before that
comparison passes. If `SHA256SUMS` cannot be fetched, `install.sh` refuses to
install rather than falling back to an unverified binary.

Verification used to re-open the finished archive and hash it a second time, which
read up to 3.3 GB twice for no benefit, the streamed digest was computed and then
thrown away. The digest is now returned from the streaming function and compared
directly. A resumed transfer hashes the prefix already on disk into that same
hasher first, so the digest still covers the whole file exactly once.

**Why it is written down:** a version manager's only real promise is that the
toolkit it puts in your `LD_LIBRARY_PATH` is the one NVIDIA built. A single
"skip verification when the network is flaky" fallback would make that a lie.

## No command is ever run through a shell

Every process CudaMgr starts is a fixed program name or an absolute path resolved by
`system::executable`, with arguments passed as an argv array: no `sh -c`, no
`bash -c`, no `cmd /C <string>`. A shell would re-parse the command line, so any path
or version that reached it would be a quoting bug away from execution.

**Why:** a security-review email flagged
`Command::new("bash").arg("-c").arg(format!(…))` in `src/config/session.rs` as an
injection risk. It is real code but it lives in `mod tests`, and the marker string
that test prints does not appear in the shipped binary
(`strings cudamgr | grep -c reached-the-end` → `0`), so nothing shipped was affected.
The finding was wrong; "we checked once" is what ages badly.

**How it is checked:** `tests/no_shell_test.rs` scans the production half of every
source file for `Command::new("<shell>")` and `.arg("-c")`, tracking `#[cfg(test)]`
blocks by brace depth. One line is exempt with its reason. `cmd /C ver` in
`distro.rs`, where `ver` is a shell built-in and the argument is a literal. Both
placements were mutation-tested: a spawn appended *below* a test module was caught
after the first version of the guard missed it, which is why the scan tracks blocks
instead of cutting the file at the first marker.

## A download is written to `.part` and renamed only when it is complete

`downloader.rs` streams into `<destination>.part` and renames it over the
destination after the digest matches. A file at the final path is therefore
always a whole artifact, and a reader never has to ask whether one is finished.

A non-empty `.part` is resumed with `Range: bytes=<len>-`, and the response must
name exactly that offset: a 200, or a `Content-Range` starting anywhere we did
not ask for, means the bytes on disk are discarded rather than appended to. A
digest mismatch deletes the `.part` **and** the destination, bytes that failed
verification must never be left for a later run to resume from. Transient
failures keep the `.part` and retry; a 404, a checksum mismatch or a size
violation does not retry at all.

**Why it is written down:** appending a body whose origin is unproven is silent
corruption, the file extracts, the digest is never re-checked, and the toolkit
in the user's path is not the one NVIDIA built. And a partial file at the final
path is worse than no file: the next attempt resumes into it.

## Archive entries never choose where they land

Every path from an archive goes through `safe_relative_path`
(`src/install/mod.rs`), which rejects absolute paths, `..`, drive prefixes and
`Component::Prefix`. Symlink entries are skipped entirely, because a symlink
extracted now can redirect a write made later.

**Why:** zip-slip is the classic archive bug, and a version manager runs with the
user's own privileges in their home directory.

## An install either completes or leaves nothing

`InstallGuard` removes the target directory unless the install reached
`ensure_lib64_symlink`. A half-written toolkit under `~/.cudamgr/versions` is
worse than no toolkit: the next attempt merges into it, and `list` has to guess.

**Why:** a failed `install 11.8` used to leave ~400 MB and a tree that a retry
would silently merge into.

## What a merge writes, it records, and it prunes

CuDNN and TensorRT merge into a toolkit directory the toolkit already owns, so nothing may
be deleted by pattern. Every merge therefore writes a record beside the tree listing exactly
the paths it created, and every deletion, whether a removal or a replacement, works from
that list and refuses a name that is not a plain path inside the tree.

Three bugs in one day came from breaking this in three different ways, and each is now a
test:

| Broken | Symptom |
|---|---|
| `cudnn remove` did not exist | A 1.1 GB add-on could be installed and never uninstalled |
| Neither merge pruned the version it replaced | 439 MB of stale `libcudnn*` that no record named any more |
| TensorRT had the same gap | Old `libnvinfer*` sonames on disk permanently, unreachable by `remove` |

The rules that follow, and the reasons:

- **Prune after the commit, never before.** Until the merge commits, the journal can still
  restore the previous version; deleting its files first leaves a tree with neither version.
- **A record that names nothing means refuse, not guess.** A record written before the field
  existed says so in the error, with the version boundary and the directories to clean by
  hand.
- **A failure to prune is a warning, not a failed install.** The tree holds a complete
  add-on; the only cost is disk, and failing a working install over disk is the wrong trade.
- **Names are validated per component.** A record is a file on disk and therefore input, so
  `..`, a root and a separator are refused rather than resolved.

Any future add-on that merges into a toolkit inherits this list. If it does not, the first
two rows above are what happens.

## Replacing a file means unlinking it first

`clear_existing` removes an existing non-directory before writing. NVIDIA ships
`LICENSE` as mode `0444`, and an owner cannot reopen a read-only file for
writing, not even themselves. `std::fs::copy` and `File::create` both fail with
`EACCES`, which aborted `install 11.8` at component 2 of 6.

**Why:** this is not a permissions bug in the user's home, it is a property of
POSIX file modes, and the second component's archive always collides.

## The driver is never installed

`ALWAYS_SKIPPED` (`src/install/redist.rs`) removes `nvidia_driver`,
`nvidia_fs`, documentation, demos, `Nsight`, `cuda_gdb`, `cuda_nvvp` and
`cuda_nvprof` from every profile, `--full` included. Shipping a driver into a user
prefix would shadow the system driver and break the machine in a way that looks
like CudaMgr's fault.

Do not confuse that with the stub driver library, which **is** installed: it is
`libcuda.so` under `lib/stubs/`, the link target build systems need, not the kernel
driver. Measured rather than assumed, that stub ships inside `cuda_cudart`:

```
$ tar -tJf cuda_cudart-linux-x86_64-13.5.76-archive.tar.xz | grep stubs
cuda_cudart-linux-x86_64-13.5.76-archive/lib/stubs/
cuda_cudart-linux-x86_64-13.5.76-archive/lib/stubs/libcuda.so
```

An earlier version of this file said the minimal profile installs a component named
`cuda_driver`, and that component does not exist: `cuda_driver` is not a key in the
11.8.0, 12.6.3 or 13.5.1 manifest, so listing it selected nothing. It was removed from
`MINIMAL_COMPONENTS` in 0.12.2 for that reason, which is why this paragraph now names a
file instead of a component.

**Why:** `nvidia_driver` is 375 MB of a 3.3 GB full install and installing it is
the one mistake a version manager cannot recover from cleanly.

## Path separators follow the target shell, not the host

`render_env` picks `/` for POSIX shells and `\` for native Windows, and the
PowerShell arm builds `bin` with `join` rather than through `posix()`.

**Why:** a Windows user running Git Bash received `C:\...` inside a bash
function, where backslash is an escape, so the PATH entry was mangled and the
toolkit never activated. The host was right and the shell was wrong.

## A PowerShell payload is one complete statement per line

`Invoke-Expression` receives pipeline input one object at a time, and a native
command emits one object per line. A five-line parenthesised assignment handed
`iex` five invalid fragments, so `cudamgr env --shell powershell | iex` could
never work. The payload must therefore consist of complete statements only.

**Why:** this is invisible on Linux and breaks the documented Windows flow.

## PATH is rewritten without changing its registry type

`write_user_path` preserves `REG_EXPAND_SZ`. Demoting it to `REG_SZ` silently
freezes every `%USERPROFILE%`-style entry in the user's PATH, which is damage
outside this tool's own state.

**Why:** `winreg`'s `ToRegValue for String` always stamps `REG_SZ`, so the naive
`set_value` call corrupts the value.

**How it is checked:** `tests/windows-wine/run.sh` seeds `HKCU\Environment\Path` as
`REG_EXPAND_SZ`, runs `use` with the published `.exe`, and requires the type and its
`%VAR%` entries to survive; then repeats with a plain `REG_SZ` PATH carrying a literal
`100%done`, which must stay unexpanded. Both directions matter, promoting a plain
value is the same class of unowned change. Wine implements the registry API, so these
are the real calls; a live Windows hive would be stronger still.

## A download timeout is per read, never a deadline for the whole transfer

`build_client` uses `.connect_timeout()` plus `.read_timeout()`, never
`.timeout()`. reqwest's `.timeout()` is a deadline for the entire request, so it
capped every artifact at 60 seconds regardless of connection speed: `nvcc` at
47 MB survived, a 700 MB cuDNN archive died at roughly 60% with the useless
message `error decoding response body`, and a 3.3 GB `--full` install could never
finish on any connection.

**Why it is written down:** the code comment said "read timeout for an idle
connection" while the call was doing something else, so reading the code confirmed
a belief instead of testing it. The only thing that found this was running a real
700 MB install on a 2 MB/s link.

## The registry is written atomically

`Registry::save` writes a sibling temporary file and renames it over the target
(`src/fsutil.rs`). A truncated registry loses every installed version at once,
and it is a single small JSON file that is cheap to replace safely.

**A registry that cannot be read is announced, not swallowed.** The file is moved
aside to `registry.json.corrupt` and every command carries on from an empty list,
which is the right behaviour and was the wrong silence: the notice went only to
`tracing::warn!`, so `cudamgr list` said "no versions found" about a machine whose
registry had just been quarantined and never mentioned the file that moved. A reader
with eight toolkits on disk has every reason to reinstall all of them. The warning
goes to stderr from `VersionRegistry::load`, which also keeps `--json` to exactly one
document on stdout, and it ends with the command that gets the trees back
(`cudamgr adopt`). Anything the tool does to a user's file on disk has to be visible
without an environment variable. Pinned by
`a_registry_that_cannot_be_read_is_named_not_silently_dropped`.

**Atomic is not the same as serialised.** `save` guarantees no half written file,
not that a write is based on current data. `install` used to load the registry once,
download for a minute, then write its copy back, so a second install that had
committed in between was erased. Reproduced on 20 December with two parallel
`cudamgr install` runs: both exited 0, both toolkits were fully extracted, the
registry kept one of them and `list` reported the other as an orphan.

Every mutation now goes through `VersionRegistry::update`, which reloads immediately
before writing, so the window is the microseconds between the reload and the rename
rather than the length of the download.

**The registry itself is not locked, and does not need to be.** Two processes that
reload inside the same microsecond could still collide, but the only writers left are
long commands (install, repair, uninstall), and installs of one destination now hold
an exclusive lock for their whole run (below). A registry write is two syscalls long,
so the remaining pair that could interleave is "uninstall A" and "uninstall B", which
touch different entries and are rare enough that a lock would cost more than it saves.
When it does happen the data is not silently wrong: the orphan is reported by `list`.

## One installer per toolkit directory

An install takes an exclusive advisory lock keyed on the destination tree,
`<versions>/.locks/<version>.lock`, and holds it from before the existing prefix is
cleared until the tree is complete. Different versions take different locks and stay
parallel, which matters because installing two toolkits at once is a normal thing to
want.

The reason is not the registry. Two installs of the same version share a single
`<artifact>.part` file in the cache and a single destination directory. Reproduced on
21 December 2026 against the released `0.6.10` binary: both processes downloaded
`cuda_cudart`, one renamed the part file into place, and the other died with

```
error: Download failed: Rename .../cuda_cudart-linux-x86_64-12.6.77-archive.tar.xz.part
into place: No such file or directory (os error 2)
```

That is the visible failure. The quiet one is worse: two processes extracting into
the same prefix can interleave writes and leave a tree that exists, is listed, and
does not match the version it claims. The lock makes the second run wait, print why
it is waiting, and then find the work already done.

`std::fs::File::lock` is used directly, not a crate: it was stabilised in Rust 1.89,
which is this project's MSRV, and it maps to `flock` on Unix and `LockFileEx` on
Windows. Both are released by the kernel when the process dies, so a killed install
cannot leave a lock behind that blocks the next one. The one real cost is that a
read only filesystem for `~/.cudamgr` now fails at the lock rather than at the first
write, with a message that says which path could not be created.

There are four callers, not one, and the fourth is the only one that removes rather
than creates: `uninstall` deletes the tree, so `uninstall <version>` and
`install <version> --force` interleaving would delete a half-written toolkit. Uninstall
takes the same lock, and then re-reads the registry before touching anything, because
the wait may have been another uninstall that already removed the version. That case
is a success with `removed: false`, not an error about a version that is gone, and it
was verified with two parallel uninstalls: one removed the tree, the other waited and
printed "already uninstalled" with exit 0 and one valid JSON document.

Two consequences worth knowing:

- The lock is held while downloading, so a second install of the same version waits
  for the first one's download. That is deliberate: the alternative is two processes
  writing one cache file.
- `list` must ignore dot directories under `versions/`, because `.locks` lives
  there. It said "1 directory is not in the registry" on the first run that had one,
  which is a false alarm of exactly the kind that teaches users to skip the warning.

## Defaults are chosen for the machine that will run them

`install.sh` serves the static musl build on Linux, not the gnu one. The gnu build
needs glibc 2.39 and `liblzma`, so it cannot start on Ubuntu 22.04, Debian 12 or
RHEL 9, most of the machines people actually run. `CUDAMGR_LIBC=gnu` opts in.

**Why:** the binary that builds is not the binary that runs. Checking
`readelf -d` on the artifact, not on the build machine, is what catches it.

## A release is published, not drafted

`install.sh` resolves `/releases/latest`. A draft release leaves every installer
on the previous build while the changelog says otherwise.

**Why:** `v0.1.1` fixed a bug that made `install 11.8` fail, and sat unpublished
behind that fix because the workflow created a draft.

## A stale pin is loud, and names the file

When a `.cuda-version` names a version this machine does not have, `env`,
`current` and the shell hook fail rather than silently falling back to another
toolkit. The error names the file, lists what is installed, and gives both ways
out (`cudamgr install <v>`, or delete the file to fall back to `cudamgr use`).

**Why:** the pin is committed to repositories, so this is hit by a teammate who
never installed that version, or by the same developer on a second machine, not
by someone who typed the version. Falling back silently would compile against a
toolkit the project did not ask for, which is the failure mode the whole tool
exists to prevent; but an error that does not name the file is a non-sequitur,
because nothing they typed mentioned that version.

It is also retriggered by the shell hook on every `cd`, so the message has to be
worth reading every time. Regression test:
`pinned_missing_tests` in `src/cli/commands.rs`.

## A prefix that exists is one this run produced

`execute_plan` deletes any existing tree at the install path before extracting
(`install/mod.rs`), and the `InstallGuard` deletes it again if anything fails. So
the directory either holds exactly the artifacts this install wrote, or it does
not exist.

**Why:** extraction only overwrites the files an archive contains. Without the
clear, `install 12.6 --full` followed by `install 12.6 --minimal --force` leaves
the full components on disk while the profile says `minimal`, a toolkit that does
not match what was asked for, which is the one thing a version manager must never
produce. Verified by planting a file in `versions/12.6.3/bin/` and installing over
it: the file is gone afterwards.

## There is no adoption of unregistered directories

`VersionRegistry::load` reads the registry file and nothing else. It does **not**
scan `<install dir>/versions/` and adopt what it finds, so a directory left behind
by an interrupted run is invisible to `list` until the next successful install
writes its entry. (An earlier note in this repo claimed otherwise; it was wrong.
The registry entry that appeared to prove adoption was written by an install
process that was still running.)

**Silent is the word that matters, and 0.16.0 made the explicit version a command.**
A corrupt `registry.json` is quarantined to `registry.json.corrupt` and the tool carries
on, which is right, but it also turns every installed toolkit into an orphan: a 500-byte
file failing cost a re-download of every gigabyte on the disk. `cudamgr adopt <version>`
claims one tree, by name, after running the same checks `verify` runs, and refuses the
tree if it cannot prove what it is. Nothing is adopted because it happens to be lying
around; something is adopted because a person asked for it, once, with a version in hand.

**What that means in practice:** an interrupted install leaves an unregistered
tree, and the next `install` of that version clears and rebuilds it, because of the
invariant above. A *registered* tree that loses `bin/nvcc` is repaired rather than
skipped. `install` prints a warning and proceeds instead of answering "already
installed" about something that cannot compile (`has_nvcc` in
`cli/commands.rs`, shared with the `[no nvcc]` marker in `list` so the two cannot
disagree).

## A closed pipe is not a crash

When the reader of stdout goes away, the command stops quietly. Nothing about our own
output failure is worth a stack trace, a `SIGABRT`, or a nonzero exit that a
`set -o pipefail` job would blame on the install.

Rust ignores `SIGPIPE`, so `println!` turns `EPIPE` into a panic, and release builds
aborted on it: `cudamgr doctor | head -1` exited **134** on `v0.13.4` and printed
`thread 'main' panicked at ... failed printing to stdout: Broken pipe (os error 32)`.
`head` closing the pipe is not unusual, it is the normal way to read the top of
something.

`src/cli/pipe.rs` installs a panic hook that stays quiet for these panics and points
the standard streams at the null device so cleanup code that prints cannot panic a
second time; `main` runs the command inside `catch_unwind` and turns the unwound
panic into exit **141**, the `128 + SIGPIPE` a shell already understands.

The unwinding is the point. Restoring the default `SIGPIPE` handler is shorter and
would kill the process before `InstallGuard`'s `Drop` runs, so a closed pipe during
`install` would leave the partial toolkit that the previous invariant exists to
prevent. Cleaning up is worth an exit code.

**How it is checked:** `tests/broken_pipe_test.rs` spawns `doctor` and
`list --json` with the read end of stdout closed before either can write, and asserts
141 with no `panicked at` on stderr. `src/cli/pipe.rs` unit-tests the Windows cause
strings and the case that must *not* be swallowed: `failed printing to stdout: No
space left on device` is a real failure and still exits 101 with its message.

**And the profile is part of the program.** `[profile.release] panic = "abort"` makes
`catch_unwind` a no-op, so the whole mechanism above only works when the artifact
unwinds. `0.13.6` shipped with abort still set: the debug binary that `cargo test` builds
exited 141 and every test passed, while the published binary aborted with 134 and an
empty stderr, because the hook had already silenced the message. Three guards now hold
the two profiles together: `tests/release_profile_test.rs` refuses abort in the release
table, the release workflow runs `doctor | head -1` against the binary it is about to
upload and requires 141, and the Cargo.toml comment explains why the setting is absent
rather than leaving the next person to reinstate it. `cargo test` green says nothing
about a `-C panic=abort` artifact, and that was the whole bug.

## One state root, or a clear error

Every file CudaMgr keeps, the toolkit trees, `registry.json`, the compatibility
cache and the logs, is under `cudamgr_root()`: `$CUDAMGR_HOME` when set, else
`$HOME/.cudamgr`. When that resolves to nothing the command fails and names the
missing value. It never looks somewhere else.

`state_path()` used to fall back to `dirs::data_local_dir()` so that a
half-configured machine still had somewhere to write. On Linux with
`XDG_DATA_HOME` exported that fallback is exactly the *legacy* registry location
(`~/.local/share/cudamgr`), which holds absolute paths under the real home. The
result was one input, two answers: `install` refused with "Cannot determine your
home directory" while `list` and `use` read a file from another home and reported
its trees as installed. Observed on 22 December 2026 with `HOME` pointing at a
directory that did not exist yet, which is what a container between `docker run`
and its first `mkdir` looks like, and what a mount that has not happened looks
like:

```console
$ HOME=/nonexistent XDG_DATA_HOME=~/.local/share cudamgr use 12.6 --json
{"ok": true, "data": {"path": "/home/real/.cudamgr/versions/12.6.3", ...}}
```

The fix is the invariant: `state_path` returns a `Result`, a missing root is the
same error everywhere, and the only caller allowed to shrug is the compatibility
cache, where "no root" means "no cache" and therefore "fetch it".

**How it is checked:** `tests/state_layout_test.rs` seeds a registry in the old
data directory, points `HOME` at a path that does not exist, and asserts that
`list` exits 1 and mentions the missing value instead of listing the seeded
version. The test fails on `v0.13.4` and passes after.

**Why it is written down:** the fallback looked defensive. It was a second state
root wearing the first one's name, and the commands that used it disagreed with
the commands that did not.

## A registry entry is not a path to trust

The registry is a small JSON file that says where each toolkit lives, and `uninstall`
deletes the path it names. That makes every field in it an instruction to delete
something, which is a different kind of input than "data we wrote ourselves".

On 21 December 2026 the published `0.6.14` binary was handed a registry entry with
`install_path` set to `<root>/versions/../../VICTIM`. It printed
"Uninstalled CUDA 12.6.3", exited 0, and the directory outside the install tree was
gone. The containment check was `install_path.starts_with(install_dir)`, and
`Path::starts_with` compares **components**, so `versions/../../VICTIM` satisfies a
prefix of `versions` while the kernel resolves it somewhere else entirely.

Two rules now hold, and both are tested:

- On load, an entry is dropped unless its version is digits and dots and its install
  path contains no parent component. Dropping is logged, never silent.
- `uninstall` independently refuses to act on a path with a parent component, because
  a guard that exists in one place is a guard that gets bypassed by the next writer.

The general lesson is the one `tests/adversarial.rs` exists to keep teaching: a
document being valid JSON says nothing about whether its contents are safe to act on,
and the parser is not the boundary. The boundary is the syscall that uses the value.

## A machine is described by one function

Two text views of one machine have to read the same fields through the same code. `doctor`
has printed a summary since it had one, and `doctor --verbose` grew beside it, and by 0.73.0
the second one was still the 0.1.x detection scan: it listed only trees found under
`/usr/local` and its friends, so the toolkits cudamgr installed were missing from it, and its
one size column was `(N GB)` from integer division, so a 664 MB toolkit read `0 GB`. The
summary had been taught to measure the tree in 0.66.0. Same command, same machine, two answers.

The fix is not "update the other printer". It is `SystemReport::toolkit_rows()` and
`SystemReport::reclaimable_note()`: the sentence and the rows are built once, and both views
print what they return. A printer that recomputes a number is a bug waiting for the second
printer, and the second printer always arrives.

**How it is checked:** `tests/doctor_verbose_parity_test.rs` compares the toolkit rows of the
two views as text, compares the reclaimable sentence between them, and fails if a
sub-gigabyte tree is printed as `(0 GB)`. Comparing text rather than numbers is deliberate:
the complaint a user had was that two views printed different words.

**Why it is written down:** the drift lasted eight releases and no test noticed, because each
view was tested against its own output. Parity between views is the property, and only a test
that reads both holds it.

## A figure names the volume it measured

`doctor`'s free-space line probed `/usr/local/cuda` while cudamgr installs into
`~/.cudamgr/versions`. On a machine whose `/home` is a second disk those are two filesystems,
so a user could be told they had 4 GB free by a volume their toolkits never touch, and the
pre-install check in the report could fail a machine that had room. Measured on 24 December
2026: a user-installed toolkit on a separate `/home`, with `/` at 94 percent. The tool's own
install path is the only volume the tool is entitled to an opinion about, so
`StorageInfo::reported_path()` asks the state root.

A number without a volume is a number about nothing, which is why the line now reads
`Storage: 27.6 GB available for ~/.cudamgr`. The short form comes from `fsutil::tildify`, which
shortens only a path under home and only at a component boundary, so a sibling user's directory
is never rewritten as if it were ours.

**How it is checked:** `tests/doctor_storage_volume_test.rs` points `CUDAMGR_HOME` at a
directory of its own and asserts three things: the probe records that root in `install_path`
with a real byte count, the line names `~/.cudamgr`, and the summary and `--verbose` print one
sentence.

**Why it is written down:** a probe aimed at the distro's directory is invisible on a
single-disk machine, which is every machine the code was written on. The bug only exists for
the user with a second disk, and that user is the one an install actually fills up.

## A space check compares the bytes it measured

The install pre-checks compared whole gigabytes on both sides: the probe's byte count was
truncated and the requirement was rounded up. A volume with 2.5 GiB free was refused a 2.1 GiB
install, and the refusal said so out loud: "need about 2.1 GB, have 2.5 GB available". The
user's only reading of that sentence is that the tool cannot do arithmetic.

`StorageInfo::has_room_for(bytes)` is the single rule, and `check_space_requirement` delegates
to it instead of keeping a second one. Two properties matter as much as the arithmetic: a
report cached before the byte fields existed falls back to its gigabyte count, and a volume
whose probe failed has room for anything, because a failure to look is not evidence of a full
disk (the same rule as `unknown` storage in the report).

**How it is checked:** `tests/install_space_test.rs`, four tests over the boundary, including
the sub-gigabyte case and the failed probe. The first test asserts the rounded figures that
caused the refusal, so the fixture cannot quietly stop reproducing the bug.

**Why it is written down:** rounding error at a boundary is the kind of bug that only a test
written from the failing case finds, and the failing case needs a volume with a specific free
size, which no CI machine has. It has to be constructed, and once constructed it has to be
kept.

## A health check does not fail a machine for what it is not doing

`doctor` answered a volume with less than six gigabytes free with an **error**, and an error
makes the status `Incompatible` and the command exit non-zero. So a machine that ran CUDA
perfectly well was reported as broken because its disk was small, by a command that installs
nothing. Reported at 0.78.0, fixed in the same release.

The requirement is real, but it belongs to the command that spends the space. `doctor` warns,
naming the figure it measured, the volume it is about, and what a full install wants; the
install pre-checks (0.77.0) still refuse when the downloads really do not fit. The rule to keep:
an error is reserved for "this cannot work", and "this will not fit an install you have not
asked for" is not that.

**How it is checked:** `tests/doctor_space_status_test.rs` builds a machine with 2 GB free and
asserts `CompatibleWithWarnings` with no errors, and that the warning carries the measured
figure and the volume. `SystemReportGenerator::analyze_compatibility` is public for exactly
this: a verdict worth printing is a verdict worth testing from outside its module.
