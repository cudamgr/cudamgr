# Shell activation

`cudamgr` cannot change its parent shell's environment, so `env` prints code and the shell
applies it (`src/config/session.rs:1-8`). This file covers that printing, the hook that calls
it, and the rules that keep the output safe to `eval` more than once. Install side:
[install-pipeline.md](install-pipeline.md); Windows caveats: [platforms.md](platforms.md).

## `Shell`, and how it is chosen

`Shell` is `Bash | Zsh | Fish | Pwsh` (`session.rs:18-23`). `parse` (`:27-39`) accepts
`bash`/`sh`, `zsh`, `fish`, `powershell`/`pwsh`/`ps`, case-insensitively, and rejects anything
else listing the names it knows. `detect` (`:42-57`) returns `Pwsh` unconditionally on Windows
and otherwise reads the basename of `$SHELL`, mapping `zsh`/`fish` and defaulting to bash.
There is no `cmd` dialect at all (`docs/audits/windows.md` W-06). `EnvHandler`
(`commands.rs:960-964`) and `InitHandler` (`:1110-1114`) both prefer `--shell <name>` and fall
back to `detect()`, so `cudamgr env` under Git Bash on Windows prints PowerShell.

## Precedence

`resolve_active_version_in` (`commands.rs:3221-3278`) is the one decision point: explicit version
(`:3227-3233`, `VersionSource::Explicit`) → `.cuda-version` walking up from the working directory
(`:3239-3259`, `Pinned`) → `registry.active_version`, written by `use` (`:3261`, `Global`).
`resolve_active_version` is the same function with the directory left as `None`, which is the
working directory; `current --dir` passes a named one instead, so the answer for another tree
comes from this walk and not from a second implementation of it.
`pick_version` (`:915-946`) takes an exact version or an unambiguous `X.Y` prefix; a prefix
matching two installs is an error naming both (`:935-944`), because silently taking the first
would switch the user to an arbitrary patch. `use` records the choice through
`set_active_version` (`registry.rs:148-163`), which flips `is_active` and saves
(`commands.rs:783-784`).

`.cuda-version` is `VERSION_FILE` (`session.rs:14`); `find_version_file` (`:93-103`) walks to the
root, and `read_pinned_version` (`:109-129`) takes the first line that is neither blank nor
`#`-prefixed, so the file can document itself. A file with no version is an error, not a
default (`:123-127`, `empty_version_file_is_an_error_not_a_silent_default` at `:413`).

A leading UTF-8 byte-order mark is stripped before that, because the two ways a Windows
user most often creates this file both write one: Notepad, and PowerShell 5.1's
`Out-File -Encoding utf8`. Until 0.16.1 the file then named `\u{feff}13.5.1`, which matched
nothing, and the answer was the self-contradicting *"CUDA 13.5.1, which is not installed.
Installed: 12.6.3, 13.5.1"*. CRLF, lone CR and no trailing newline were already accepted,
and are now tested rather than assumed. `pin`
resolves through `pick_version` first (`commands.rs:1064-1066`): a pin naming an uninstalled
version would break every `cd` into that tree. When resolution fails, `env` prints nothing and
exits 1 (`commands.rs:967-972`), the hook's `eval` of an empty string leaves the previous
environment intact instead of half-destroying it.

Resolution succeeding is not the same as the tree existing. Until 0.27.0 a registry
entry whose directory had been deleted was activated: `env` exported `CUDA_HOME` at a
path that was gone, exit 0, and the hook did it on every `cd`. The next `nvcc` failed
with an error that named no cause, or picked up `/opt/cuda` and compiled against headers
nobody chose. `env`, `use` and `pin` now refuse a version whose directory is missing and
name both repairs (`cudamgr install <v> --force`, `cudamgr uninstall <v>`), and `current`
says `MISSING`. The test is the directory, not `nvcc`: a profile installed without the
compiler is a legitimate tree and still activates.

## `render_env(cuda_home, versions_root, shell)`

`session.rs:214`. Two decisions happen before the per-shell match:

- **Separators follow the target shell.** `posix` (`:220`) rewrites `\` to `/` and is applied to
  `home`, `root`, `bin` and the first existing library dir whenever the shell is not PowerShell
  (`:222-238`). A backslash is literal inside a single-quoted shell string, so `C:\…\bin` in
  bash never resolves.
- **Library dirs are discovered.** `library_dirs` (`:193-207`) returns whichever of `lib64`,
  `lib`, `lib32` exist, falling back to `lib` for a path not yet on disk. Redist archives ship
  only `lib/`, but `ensure_lib64_symlink` creates `lib64` and NVIDIA's docs assume it, so
  `lib64` usually wins ([install-pipeline.md](install-pipeline.md)).

**bash/zsh** (`:241-261`) export `CUDA_HOME`, alias `CUDA_PATH`, and prepend through a filter:

```sh
_cudamgr_path() { printf '%s' "${1-}" | tr ':' '\n' | grep -vF "$2" | paste -sd ':' -; }
_cudamgr_rest="$( { _cudamgr_path "${PATH-}" '<versions_root>'; } )"
if [ -n "$_cudamgr_rest" ]; then export PATH='<home>/bin':$_cudamgr_rest; else export PATH='<home>/bin'; fi
```

The filter drops any entry containing `versions_root` as a substring (`grep -vF`, `:247`), and
that is the sharp edge: an unrelated entry containing the string `~/.cudamgr/versions` would go
too. The helper is unset before the snippet ends (`:252-253`).

**fish** (the `Shell::Fish` arm): `set -gx CUDA_HOME '<home>'`, then
`set -gx PATH '<home>/bin' (string match -v -- '*<root>/*' $PATH)` and the same for
`LD_LIBRARY_PATH`, with the root glob-escaped and wrapped in wildcards.

**The wildcards are load-bearing.** `string match` takes a *glob*, and a glob with no
wildcards matches only the whole string, so the pattern `<root>/` removed nothing and
the filter silently did nothing. bash used `grep -vF` (a substring match) and stayed
idempotent, which hid the bug: in fish, every `cd` ran the hook and appended another
`PATH` and `LD_LIBRARY_PATH` entry. Sourcing the rendered `env` twice in real fish
(4.8.1) showed `first=1 second=2` before the fix and `first=1 second=1` after. Fixed in
0.6.7; the unit test now asserts the literal `'*<root>/*'` rather than the mere
presence of `string match -v`, which is how it passed while broken.

**PowerShell** (`:277-361`) keeps native separators, it builds `cuda_home.join("bin")`
directly, and emits three complete statements:

```powershell
$env:CUDA_HOME = '<home>'
$env:CUDA_PATH = $env:CUDA_HOME
$env:PATH = (@('<home>\bin') + ($env:PATH -split '<sep>' | Where-Object { $_ -and ($_ -notlike '<root>\*') -and ($_ -notlike '<root>/*') })) -join '<sep>'
```

Three details there are not cosmetic, and all three were shipped wrong at once:

- `$env:PATH`, not `$env:Path`. Environment variable names are case sensitive everywhere
  except Windows, so the lowercase spelling set a variable nothing reads on Linux and
  macOS: PowerShell there reported success and changed nothing.
- `<sep>` is `;` on Windows and `:` elsewhere, decided by `cfg!(windows)` in the renderer.
  Hardcoding `;` merged every existing entry into one on Linux and macOS, breaking the
  user's whole session rather than one command.
- The two patterns strip both the native spelling this build writes and the forward-slash
  spelling earlier builds wrote. `LD_LIBRARY_PATH` is deliberately absent
  (`powershell_env_uses_env_drive_syntax`).

`tests/pwsh/run.sh` is the guard. It parses both rendered scripts with a real `pwsh`,
executes the activation, and checks that `PATH` grew by exactly one entry, kept `/usr/bin`,
and did not gain a second copy when applied twice. It runs in the `shells` CI job on every
push, because `pwsh` is preinstalled on the ubuntu image.

## Quoting

| Function | Used for | Rule |
|---|---|---|
| `quote_posix` `:144-146` | bash, zsh, fish | wrap in `'…'`, replace `'` with `'\''` |
| `quote_powershell` `:149-151` | PowerShell | wrap in `'…'`, double any `'` |
| `glob_escape` `:154-163` | fish `string match` | backslash-escape `* ? \ [ ]` |
| `powershell_wildcard_escape` `:171-180` | PowerShell `-notlike` | prefix `*`, `?`, `[`, `]` and the backtick with a backtick; `\` is literal |
| `trim_trailing_separators` `:183-185` | pattern root | drop trailing `\` or `/` before `\*` |

The two escape functions must stay separate: reusing the fish one for PowerShell doubled every
backslash, so `'C:\Users\me\…'` never matched `C:\Users\me\…` and stale entries were never
removed (`:165-170`, `powershell_stale_pattern_matches_windows_paths` at `:652`).

## The hook

`render_hook(shell, exe)` (`:311-362`). **bash** defines `_cudamgr_hook`, returns early when
`$PWD` is unchanged (`:315-318`), runs `eval "$(cudamgr env --shell bash 2>/dev/null)"` (`:319`)
and prepends itself to `PROMPT_COMMAND` (`:324`); **zsh** installs the same function with
`add-zsh-hook chpwd` (`:321-322`); **fish** uses `--on-variable PWD` and pipes into `source`
(`:336-344`); **PowerShell** wraps `Set-Location` and calls the hook after delegating
(`:345-361`).

`2>/dev/null` is load-bearing in every POSIX hook: diagnostics go to stderr, the hook evaluates
stdout, so a failure must not become shell code. On PowerShell the spelling is `2>$null`.
`2>/dev/null` is a *file path* there and the hook errors on every `cd` (audit W-07,
`powershell_hook_has_no_posix_redirection`).

**The hook command needs `&`.** The PowerShell hook emits `& 'cudamgr' env --shell
powershell 2>$null | Invoke-Expression`. Without the call operator, `'cudamgr' env` is a
quoted string followed by a bare word, which is a parse error, so a `$PROFILE` that sourced
the hook printed an error on every new session and the hook never ran. It shipped that way
for two minor releases; `powershell_hook_has_no_posix_redirection` asserted on substrings
and passed the whole time. The reason it could not be seen here is that nobody on this
project opens PowerShell, which is exactly why the parse now runs in CI on every push.

## What one `cd` costs

The hook runs on `PROMPT_COMMAND`, on `chpwd`, and on `--on-variable PWD`, so its cost is
paid at every directory change, in every shell, forever. Measured on the development host
(Arch x86_64, release build, warm page cache, 30 to 40 runs each):

| What was measured | Median |
|---|---|
| `cudamgr env --shell bash` on its own | 1.2 ms |
| the whole hook in a running shell, including the `eval` | 5.9 ms |
| a fresh `bash` that sources the hook and runs it once | 10.5 ms |

The difference between the first two rows is the activation snippet's `tr`, `grep` and
`paste`, about 4 ms of process spawning per activation. It is not a bug, and it is not
free either: it is why the number on the launch film ("cd into any repo, nvcc switches in
0.01 seconds") is true with headroom rather than by luck. `tests/shells/run.sh` measures
the hook on every push and fails above 25 ms, a budget five times the measured value,
because the regression worth catching is not a millisecond: it is a hook that starts
loading the registry twice, reads the network, or spawns one process per `PATH` entry.

Two directions have to work, not one. Entering a pinned tree applies the pin, and
**leaving** it restores the global `cudamgr use` selection. A hook that only applies would
leave the last project's toolkit active in an unrelated directory, which compiles against
the wrong headers and stays invisible until something links. Both directions are checked
in bash, zsh and fish with `env -i`, so the check cannot borrow the developer's own PATH.

`cudamgr init` takes the shell as a positional (`init bash`) and now also as `--shell bash`,
the spelling `env` always used. Before 0.26.0 the message `init --shell github` printed
told the reader to pass `--shell`, which `init` then rejected as an unexpected argument:
advice from the command that owned the flag, in the one spelling it did not accept. Two
different shells in one command is an error naming both rather than a silent winner.

## Why it must be safe to evaluate twice

`PROMPT_COMMAND` runs before every prompt, `chpwd` on every change, and users paste
`eval "$(cudamgr env)"` by hand, the same output is applied repeatedly, sometimes for a
different version. Every arm therefore strips before prepending: `grep -vF` (`:247-251`),
`string match -v` (`:267-268`), two `-notlike` patterns (`:298`).
`powershell_double_activation_keeps_one_entry` (`:690-718`) models the PowerShell expression,
a `-like` matcher at `:563-585`, the filter at `:590-604`, and asserts twice equals once, one
entry, or just the one entry from an empty PATH, and that switching replaces rather than
stacks. The release audit measured the same on Linux for bash: two `eval`s left one entry in
`PATH` and one in `LD_LIBRARY_PATH` (`docs/audits/release-v0.1.1.md` §3c-3g, Arch x86_64,
2026-12-19). Without it, one entry is added per `cd` and `PATH` eventually exceeds the Windows
limit, the user-visible form of audit W-03.

## Tests that pin each behaviour

All in `src/config/session.rs`: `:377` shell names parse and unknown is rejected; `:385` a pin
in a parent directory is found; `:398` comments and blanks are skipped; `:413` an empty file is
an error; `:422` `pin` round-trips and trims; `:431` `pin` rejects empty; `:438` bash exports,
prepends, and emits no `lib64` when absent; `:457` a `'` in a path is escaped; `:471` no
backslashes in any POSIX arm; `:497` PowerShell keeps native separators; `:507` no
`LD_LIBRARY_PATH` there; `:520` fish uses `set -gx` and `string match`; `:533` each hook calls
`env` with the right install mechanism; `:614` the PowerShell payload is one statement per line;
`:652` the stale pattern matches real Windows paths but not siblings; `:690` double activation
is idempotent; `:722` no POSIX redirection in the PowerShell hook.

Every PowerShell test is a Rust model of the semantics; nothing in the suite runs PowerShell.
See [testing.md](testing.md).

## Completions (and why they are not `eval`)

`cudamgr completions <shell>` prints a script; it does not install one and it does
not print shell code meant for `eval`. That is a deliberate split from `env` and
`init`, which exist to change the current shell: a completion script has to land
where the shell *reads* it at startup, and every shell disagrees about where that
is. Printing the text and letting the user redirect keeps the README honest about
each path instead of guessing.

Two implementation notes that are easy to get wrong:

- **`clap_complete::generate` cannot fail.** It writes through a closure that
  discards the `io::Result`, so handing it a real pipe turns EPIPE into a panic,
  and the shell panics it produced (`cudamgr completions bash | head`) looked like
  a crash in our code. `CompletionsHandler::execute` renders into a `Vec<u8>` first
  and treats `BrokenPipe` from the real write as success.
- **`completions` ignores `--json`.** It is the only command that does. A script
  is the output; wrapping it in an envelope would help nobody, and
  `--json` is documented as applying to commands that have a structured form
  (`docs/kb/json-schema.md`).

Version arguments (`install 12.6`, `use 11.8`) are intentionally *not* completed.
The candidate list would either be hardcoded and stale, or require a network call
from inside Tab completion, which blocks the user's shell.

Adding a subcommand means `Command::name()` and the `ARGV` table in
`src/cli/tests.rs` both need a line. The second one fails the build if you forget,
because it counts the subcommands clap knows about.

## The `github` dialect is not a shell

`--shell github` exists because a CI runner's env file and a shell are two
different grammars that look alike, and reusing the shell one installs corrupted
values:

| | shell dialect | `$GITHUB_ENV` |
|---|---|---|
| syntax | `export CUDA_HOME='/opt/cuda'` | `CUDA_HOME=/opt/cuda` |
| quoting | required, single quotes | **fatal**, the runner takes the quotes literally |
| expansion | `"$CUDA_HOME"` expands | nothing expands; `$` stays a `$` |
| `PATH` | exported | **ignored**; use `$GITHUB_PATH` |

So the dialect emits raw paths and nothing else, and the caller does:

```bash
cudamgr env --shell github >> "$GITHUB_ENV"
cudamgr current --json | jq -r '.data.path + "/bin"' >> "$GITHUB_PATH"
```

Two shape decisions worth knowing:

- **`PATH` is absent, not emitted-and-ignored.** A line that silently does
  nothing is worse than no line, because it looks handled. The second command
  above gets the directory from `--json` rather than parsing the first command's
  output a second time.
- **`LD_LIBRARY_PATH` is omitted on Windows**, where the loader uses `PATH` and
  the variable means nothing.

`cudamgr init github` fails on purpose: `init` prints a `cd` hook, and an env file
has no shell to hook.

Tests: `github_dialect_emits_bare_key_value_lines`,
`github_dialect_leaves_path_to_the_runner`,
`github_dialect_values_survive_a_runner_parse_round_trip`,
`github_dialect_omits_ld_library_path_on_windows_only`,
`every_dialect_round_trips_through_its_name`. The round-trip test uses a path
containing an apostrophe, because that is the character that separates a working
quoter from a lucky one.

## The rendered script must survive the caller's `set -e`

`eval "$(cudamgr env)"` is the documented way to activate, and it is evaluated
*inside* the caller's shell. If that shell has `set -e` and `pipefail`, every CI
job, and most scripts written by careful people, then any command in the emitted
script that returns non-zero kills the caller.

The emitted script had two such commands:

```sh
_cudamgr_path() { printf '%s' "${1-}" | tr ':' '\n' | grep -vF "$2" | paste -sd ':' -; }
_cudamgr_libs="$({ _cudamgr_path "${LD_LIBRARY_PATH-}" "$root"; })"
```

`grep -vF` exits **1** when it filters every line out. That happens whenever
`LD_LIBRARY_PATH` consists entirely of cudamgr's own entries, which is exactly the
state the *previous* activation leaves behind. So the first `eval` worked and the
second one aborted the caller's script, with no message, right after
`✅ Active CUDA version is now …`. It looked like a crash in the switching code and
was actually a shell-quoting bug two layers away.

Two guards, both needed:

1. `|| true` on the pipeline inside `_cudamgr_path`, so a filter that removes
   everything is not an error.
2. A trailing `:` so the script's own exit status is 0 regardless of what the last
   command did.

Rule: **every command the renderer emits must be able to fail harmlessly.** The
emitted script runs in someone else's shell under someone else's options; it does
not get to assume a forgiving environment. `the_rendered_script_succeeds_under_set_e_and_pipefail`
sources the output under `set -euo pipefail` with `LD_LIBRARY_PATH` set to a single
cudamgr entry, and it fails with status 1 if either guard is removed.

## What the printed script may contain

`eval "$(cudamgr env)"` runs what this program prints, with the user's privileges, so
every path in the output is code until it is quoted. Three rules, all of them the
result of getting it wrong first:

- **Paths in assignments are single-quoted** (`quote_posix`, `quote_powershell`). Inside
  single quotes a newline is literal and nothing is expanded, which is why the quoting
  survives even a path with a line break in it.
- **A path in a comment may not contain a control character.** A comment ends at the
  newline, and a shell comment has no escape mechanism, so a `\n` in `HOME` put the rest
  of the path on a line of its own. On 21 December 2026 a HOME of
  `/tmp/evil\nid > /tmp/PWNED\n#` made the published `0.6.14` run `id` and write the
  output to a file. Control characters are replaced with `?` now, and the registry
  rejects an install path containing one, so the value cannot arrive that way either.
- **The executable path in the hook is quoted per shell.** The hook embeds
  `current_exe()` inside `$( )`, so a directory with a space broke activation and a
  directory named `x$(...)` nested a substitution. It is `'...'` for bash, zsh and fish,
  and `'...'` with doubled quotes for PowerShell.

`tests/env-safety/run.sh` is the proof rather than the argument: five hostile paths go
through the real binary, the output is sourced by a real `sh`, and a marker file records
whether anything ran. It fails against `0.6.14` and passes now. `cargo test` cannot see
this class of bug, because the bug lives in a shell, not in Rust.

The general rule worth remembering: **quoting is per context, not per value.** The same
path needs different treatment in an assignment, in a comment, in a glob pattern and in a
`$( )`, and the context that bites is always the one nobody thought about.

## What this cannot fix

Rendering `PATH` is not the same as winning it. A shell takes the first `nvcc`
it meets, so a system CUDA ahead of the selected directory keeps the compiler
even when `use` and `env` did everything right. That case has its own page:
[nvcc-shadow.md](nvcc-shadow.md).

## Messages that must not lie about who edited what

Only Windows gives this tool any right to touch a `PATH`: `use` writes
`HKCU\Environment\Path` through `PathManager`, and `uninstall` removes the entry
again. Off Windows nothing is written, because a child process cannot change its
parent shell.

That asymmetry is easy to forget in a string. `uninstall`, removing the active
version, said `CUDA was removed from your PATH` on both platforms until 0.21.1,
and on Linux it was simply false: the shell that had activated the toolkit kept a
directory that no longer existed, and the message told its user the cleanup had
already happened. Measured on an adopted 12.6.3 tree with the selection active:

```console
$ cudamgr uninstall 12.6.3 --yes          # before
✅ Uninstalled CUDA 12.6.3.
ℹ️  CUDA was removed from your PATH. Open a new terminal or run 'cudamgr use <version>' ...

$ cudamgr uninstall 12.6.3 --yes          # after
✅ Uninstalled CUDA 12.6.3.
ℹ️  This shell's PATH still points at the deleted directory. Open a new terminal, or run
   'cudamgr use <version>' and then 'eval "$(cudamgr env)"'.
```

`active_removal_note()` (`src/cli/commands.rs`) is the one sentence, split by
`cfg`, and a unit test in `src/cli/tests.rs` asserts that the Unix wording does
not claim an edit and does name the fix. The rule this belongs to: a message may
describe state, and may name a command that changes it, but it must not claim an
action this process did not take.
