# Which tool the shell actually runs

Two things decide whether a selection is in effect, and both are ordered lists a
shell reads front to back: `PATH` for `nvcc`, and `LD_LIBRARY_PATH` for
`libcudart`. A selection can win the first and lose the second, or the reverse.

## The compiler: `nvcc` on `PATH`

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

## The six answers

`ShadowState` (`src/system/path_shadow.rs:53`) has one variant per thing worth
telling apart, because two of them want different sentences:

| State | Meaning | What is printed |
|---|---|---|
| `Unselected` | No version selected | Nothing beyond the resolved line |
| `Missing` | A version is selected and its directory is not on disk | The tree, why no `PATH` change helps, and both repairs |
| `NoNvcc` | Selected, but no `nvcc` anywhere in `PATH` | Names the selected bin dir and says minimal installs ship no compiler |
| `InSync` | The selected directory is the first winner | Nothing. A confirmation under every command trains people to skip the block |
| `Shadowed` | Another directory wins, the selected one is later in `PATH` | Both sides, plus where to move `eval "$(cudamgr env)"` |
| `NotOnPath` | Another directory wins because the selected one is not in `PATH` | Both sides, plus the line to add to the shell profile |

`Shadowed` and `NotOnPath` are separate because the fix differs: the first is a
placement problem in a profile that already has both lines, the second is a
missing line.

`Missing` (0.28.0) is decided *before* any `PATH` comparison, because none of the
other sentences can work: `eval "$(cudamgr env)"` refuses when the tree is gone
(0.27.0), so recommending it was advice that could not run. It was measured on this
host: `doctor` said "The selected 12.6.3 is not on your PATH... Add
`eval "$(cudamgr env)"` to your shell profile" while that exact command exited 1.
Two things kept it hidden. `rm -rf` on a tree leaves the `PATH` entry behind, so
membership still answered "yes" for a directory that was not there; and the state
machine only asked which `nvcc` wins, never whether there was one to win.

A stale entry is the normal shape of this bug, not an exotic one: the shell profile
still exports the deleted directory, so `current` used to print "active in this
shell" for it. The state now answers `Missing`, the note names the toolkit directory
(not its `bin`), and `doctor` promotes its status to "compatible with warnings" when
the only thing wrong is the selection, because "can I build here" has the answer
"not with the version you selected".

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

## The runtime half: `libcudart` on `LD_LIBRARY_PATH`

The same failure one level down, with a worse error message. `cudamgr env`
prepends the selected `lib64` to `LD_LIBRARY_PATH`, but a shell that already has
a system CUDA earlier in that variable keeps it, and the dynamic loader takes the
first directory holding the soname the binary asks for. A program linked against
12.6 then loads a 13.x runtime and fails with a symbol or driver complaint that
names neither toolkit. At least a wrong `nvcc` prints its own release number.

`lib_shadow` (`src/system/lib_shadow.rs`) asks the ordered question, and the five
states, the silence when in sync, and the wording follow `path_shadow` so the two
answers read the same way. Version comes from the soname: `libcudart.so.12` is
line 12, and a bare `libcudart.so` is a development symlink with no version.

Scope, because the boundary is not obvious: this inspects `LD_LIBRARY_PATH`, the
variable this tool owns and rewrites. The system linker cache (`/etc/ld.so.cache`)
is a system install's business and is skipped; the installation detector already
reports system toolkits, and `doctor --verbose` prints what it found. On Windows
the check is absent rather than guessed: DLL search order is application
directory, system directories, then `PATH`, and a second approximation of it
would be worse than saying nothing.

Measured in a sandbox with an adopted 12.6.3 tree and a stand-in system library
directory holding `libcudart.so.13`:

```text
$ LD_LIBRARY_PATH=/var/tmp/lib21sys/lib64:$CUDAMGR_HOME/versions/12.6.3/lib64 cudamgr doctor
Which libcudart loads:
  libcudart on LD_LIBRARY_PATH: /var/tmp/lib21sys/lib64/libcudart.so.13 (13)

⚠️  Your shell loads /var/tmp/lib21sys/lib64/libcudart.so.13 (13) instead of the 12.6.3
runtime, so a program built against 12.6.3 runs against a different CUDA. Move
`eval "$(cudamgr env)"` after your system CUDA lines in the shell profile, or take them
off LD_LIBRARY_PATH.
```

Three cases are pinned in `tests/shadow_test.rs`: shadowed (both directories
present, the system one first), in sync (silent), and absent from the variable
(the note says which runtime loads instead).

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
