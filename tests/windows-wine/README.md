# The Windows binary, off Windows

`cargo test` runs on `windows-latest`, so Windows *logic* is covered. What no
test ran was the **artifact**: the `.exe` attached to a release, with its static
C runtime and its import table. Nobody had ever executed it. Wine can:

```console
$ ./tests/windows-wine/run.sh
binary: cudamgr/cudamgr v0.21.0 (published executable)
context: uid=1010 home=/home/wineuser
prints its version on Windows          PASS
list --json is one valid envelope      PASS
init renders a PowerShell hook         PASS
doctor sees a Windows host             PASS
no driver serializes runnable as null  PASS
use keeps PATH REG_EXPAND_SZ           PASS
use keeps PATH REG_SZ plain            PASS
current has path_shadow, no lib_shadow PASS

the shipped Windows binary runs, and its Windows branch is the one that runs.
```

Eight checks as of 0.21.0, run against the published release asset rather than a
local build, because the asset is the thing a user downloads.

## What it actually proves

- The binary starts. Before `0.5.7` it would not have, on any machine without the
  Visual C++ redistributable, see [platforms.md](../../docs/kb/platforms.md).
- `init` renders **PowerShell**, not bash. That branch is chosen by
  `cfg(windows)` in `src/config/session.rs`, and it is the one piece of Windows
  behaviour that produced a wrong answer in a bug report before.
- `--json` still emits one valid envelope on a Windows build.
- `doctor` recognises a Windows host (`"name": "Windows"`).
- `current --json` carries `path_shadow` and no `lib_shadow`, which are two
  decisions rather than accidents: a Windows `PATH` is ordered, so the walk for
  `nvcc.exe` runs here too, and the DLL loader does not read `LD_LIBRARY_PATH`,
  so the runtime check declines to guess instead of approximating a search order
  it cannot verify.
- `list --available --json` serializes `runnable` as `null` with no `nvidia-smi`
  to ask. On a real Windows box with a GPU the same field is `true` or `false`,
  and a `null` read as `true` is how a CI gate asserts something it never
  checked.
- `use` writes the user `PATH` without changing its registry type, in both
  directions (`REG_EXPAND_SZ` stays expandable, plain `REG_SZ` stays plain).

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
