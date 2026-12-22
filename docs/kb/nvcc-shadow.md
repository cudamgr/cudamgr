# Which `nvcc` a shell runs

`cudamgr use 12.6` changes what `cudamgr env` prints. It cannot change a shell that
already has another CUDA earlier in `PATH`. A shell resolves the first `nvcc` it
meets, so with `/usr/local/cuda/bin` ahead of the selected directory, `nvcc
--version` keeps printing 13.0 while every cudamgr command says 12.6 is selected.

That is the single most confusing state this tool can be in, because nothing is
broken. The install is fine, the selection is fine, the shell is doing exactly
what `PATH` says, and the compiler is the wrong one. A build that mixes a newer
`nvcc` with older headers fails with errors that name neither, and the first
thing anyone tries is reinstalling the toolkit that was already correct.

## Why a membership test cannot see it

The old answer was "PATH: active in this shell", decided by asking whether the
selected bin directory appears in `PATH` at all
(`src/config/path.rs`, `PathManager::is_cuda_in_path`). In the broken case the
answer is yes. The directory is there. It is simply not first.

Only an ordering comparison can tell the difference, so the question is now
asked the way a shell asks it: walk `PATH` left to right and take the first
`nvcc` that exists and is executable (`resolve_first`,
`src/system/path_shadow.rs:176`). No sorting, no dedupe, no preference: the
order is the whole answer.

## The five answers

`ShadowState` (`src/system/path_shadow.rs:53`) has one variant per thing worth
telling apart, because two of them want different sentences:

| State | Meaning | What is printed |
|---|---|---|
| `Unselected` | No version selected | Nothing beyond the resolved line |
| `NoNvcc` | Selected, but no `nvcc` anywhere in `PATH` | Names the selected bin dir and says minimal installs ship no compiler |
| `InSync` | The selected directory is the first winner | Nothing. A confirmation under every command trains people to skip the block |
| `Shadowed` | Another directory wins, the selected one is later in `PATH` | Both sides, plus where to move `eval "$(cudamgr env)"` |
| `NotOnPath` | Another directory wins because the selected one is not in `PATH` | Both sides, plus the line to add to the shell profile |

`Shadowed` and `NotOnPath` are separate because the fix differs: the first is a
placement problem in a profile that already has both lines, the second is a
missing line.

## Where it surfaces

- `cudamgr use` prints the warning immediately after it switches (0.19.0), and
  `use --json` carries the same `path_shadow` object. The moment of selection is
  the cheapest moment to fix it, and a diagnostic command someone may never run
  is not where this should first appear.
- `cudamgr current` prints `Runs <path> (<release>)` in the column under `Path`,
  and the warning when there is one. The `PATH` line no longer says "active in
  this shell" when another `nvcc` comes first.
- `cudamgr doctor` prints the same line under `Which nvcc runs`, and the warning
  under it. `doctor --json` carries it as `path_shadow`.
- `current --json` carries `path_shadow` next to `on_path`. Both are kept, and
  they answer different questions: `on_path` is membership, `path_shadow` is
  order. Dropping `on_path` would have broken parsers to save one field.

`report.path_shadow` (`src/system/report.rs:21`) is filled in by the handler
(`src/cli/commands.rs:1217`), not by the report generator: the generator knows
about GPUs and drivers, and nothing about which version this user picked. A
registry that fails to resolve leaves it `None` instead of failing the command,
because `doctor` is what people run when things are already broken.

## Measured

Sandbox `/var/tmp/sh18`: an adopted 12.6.3 tree whose `bin/nvcc` prints release
12.6, and a stand-in system toolkit at `/var/tmp/sh18sys/bin` printing 13.0.

Selected first, nothing to say:

```text
$ PATH=$CUDAMGR_HOME/versions/12.6.3/bin:/var/tmp/sh18sys/bin:$PATH cudamgr current
  Runs      /var/tmp/sh18/versions/12.6.3/bin/nvcc (12.6)
  PATH      active in this shell
```

System first, both present, which is the bug:

```text
$ PATH=/var/tmp/sh18sys/bin:$CUDAMGR_HOME/versions/12.6.3/bin:$PATH cudamgr current
  Runs      /var/tmp/sh18sys/bin/nvcc (13.0)
  PATH      another nvcc comes first, see below

⚠️  Your shell runs /var/tmp/sh18sys/bin/nvcc (13.0) instead of the selected 12.6.3, so
nvcc, its headers and its libraries come from two toolkits. Move `eval "$(cudamgr env)"`
after your system CUDA lines in the shell profile, or take the system one off PATH.
```

The JSON in the same state, where `on_path` is still true and `path_shadow`
explains why it does not settle the question:

```json
"path_shadow": {
  "resolved": "/var/tmp/sh18sys/bin/nvcc",
  "resolved_version": "13.0",
  "active_dir": "/var/tmp/sh18/versions/12.6.3/bin",
  "active_version": "12.6.3",
  "active_on_path": true
}
```

`tests/shadow_test.rs` pins the three orders end to end, and asserts that the
warning appears and that "active in this shell" does not.

## Traps

- **Do not report a non-executable file as the winner.** A file named `nvcc`
  without an execute bit is not what a shell runs, and naming it sends someone
  chasing a permission problem they do not have. `is_executable` checks the mode
  on Unix.
- **The process `PATH` is the right one, on purpose.** On Windows the registry
  copy can differ from the process copy. The question here is not "what would a
  new terminal get", it is "what did the process that is running right now get".
- **One parser for `nvcc --version`.** `parse_release`
  (`src/system/path_shadow.rs:211`) is used by the toolkit detector too. There
  were going to be two copies of it the moment a second caller wanted one.
- **Empty `PATH` entries are skipped, not read as the current directory.** An
  empty entry means "here" in some shells, and treating it that way would make
  the answer depend on the working directory.
