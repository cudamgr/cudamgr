# The Windows binary, off Windows

`cargo test` runs on `windows-latest`, so Windows *logic* is covered. What no
test ran was the **artifact**: the `.exe` attached to a release, with its static
C runtime and its import table. Nobody had ever executed it. Wine can:

```console
$ ./tests/windows-wine/run.sh
binary: cudamgr/cudamgr v0.5.7 (published executable)
prints its version on Windows          PASS
list --json is one valid envelope      PASS
init renders a PowerShell hook         PASS
doctor sees a Windows host             PASS

the shipped Windows binary runs, and its Windows branch is the one that runs.
```

## What it actually proves

- The binary starts. Before `0.5.7` it would not have, on any machine without the
  Visual C++ redistributable, see [platforms.md](../../docs/kb/platforms.md).
- `init` renders **PowerShell**, not bash. That branch is chosen by
  `cfg(windows)` in `src/config/session.rs`, and it is the one piece of Windows
  behaviour that produced a wrong answer in a bug report before.
- `--json` still emits one valid envelope on a Windows build.
- `doctor` recognises a Windows host (`"name": "Windows"`).

## What it does not prove

Wine is not Windows. It says nothing about a real registry hive, a real
`REG_EXPAND_SZ` round-trip, PowerShell parsing what we emit, or a GPU. The gap it
closes is "never executed at all", not "verified on Windows".

## Why it is not in `CI`

The Wine image is about 1.5 GB. That does not belong on every pull request, so
this runs weekly and on `workflow_dispatch` (`.github/workflows/windows-wine.yml`).

## Two traps, recorded because each wasted a run

`mktemp -d` creates a `0700` directory. The Wine image runs as an unprivileged
user, so it cannot traverse that directory even though Docker mounted it as root,
and the symptom is not "permission denied", it is Wine printing nothing at all,
so four assertions fail with empty output. The script `chmod 755`s its workspace.

The registry the test writes must be the one the binary reads. Until 0.6.19 that
was `%LOCALAPPDATA%\cudamgr\registry.json`; it is now
`%USERPROFILE%\.cudamgr\registry.json`, next to the trees, and the one-time
migration deliberately drops entries whose tree is not under the new root. The
test's tree is `C:\cudamgr-test`, so it was dropped and `use` answered "CUDA
version '12.6.3' is not installed". This went unnoticed for weeks because the job
runs weekly: write the file where the binary looks, not where it used to.
