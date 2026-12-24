# Machine-readable output (`--json`)

`cudamgr --json <command>` prints exactly one JSON document on stdout and
nothing else. Everything human, progress bars, spinners, `✅` lines, traces,
goes to stderr instead. That is the whole contract: **a pipe to `jq` or
`serde_json` never has to skip a line.**

```
cudamgr doctor --json | jq -e '.ok and .data.compatibility_status != "Incompatible"'
```

Added in 0.4.0. Source: `src/cli/json.rs`; tests: `src/cli/json.rs` (`mod tests`)
and `src/cli/tests.rs` (`mod json_contract`).

## The three ways to turn it on

| Form | Why it exists |
|---|---|
| `cudamgr doctor --json` | The obvious one. |
| `cudamgr --json doctor` | `--json` is a clap **global** argument, so it parses on either side of the subcommand. People write both. |
| `CUDAMGR_JSON=1 cudamgr doctor` | Set it once at the top of a CI job instead of editing twelve command lines. `CUDAMGR_JSON=0`, `false`, or empty is an explicit "off". |

The flag beats the variable. Resolution happens in `Cli::execute` **before**
dispatch (`src/cli/mod.rs`), stores into a process-wide `AtomicBool`
(`json::set_enabled`), and every later reader, including `main`'s error path,
sees the same answer. It is a global because there is exactly one process, one
parse, and one output stream; threading a `bool` through twelve handler
constructors would buy a testability we do not need.

## Envelope

Successful:

```json
{
  "schema_version": 1,
  "tool": "cudamgr",
  "tool_version": "0.4.0",
  "command": "current",
  "ok": true,
  "data": { "active": "12.6", "path": "/home/you/.cudamgr/versions/12.6",
            "selected_by": "set by `cudamgr use`",
            "nvcc_present": true, "on_path": true }
}
```

Failed, note it keeps every key, so a parser reads one shape and not two:

```json
{
  "schema_version": 1,
  "tool": "cudamgr",
  "tool_version": "0.4.0",
  "command": "use",
  "ok": false,
  "error": { "kind": "cli",
             "message": "CUDA version '99.9' is not installed. …" }
}
```

Rules the tests enforce:

- `data` and `error` are **absent**, never `null`, when they do not apply, so
  `jq -e '.error'` fails on success instead of yielding `null`.
- `error.kind` is a stable machine token (`system`, `install`, `version`,
  `config`, `network`, `io`, `cli`) mapped exhaustively from `CudaMgrError`
  (`json::error_kind`). No `_` arm, so a new variant cannot be forgotten.
- Output is pretty-printed and newline-terminated: humans read bug reports
  containing this, and a machine does not care about the extra bytes.
- The exit code is unchanged by `--json`. A failure is still **1**; `ok` is a
  convenience, not a replacement for the code.
- **Still exactly one document when a command succeeds and then fails.** `doctor`
  is the case that matters: it prints the `SystemReport` and *then* returns an
  error when the verdict is `Incompatible`, because it has nothing left to do but
  say so. Emitting an error envelope on top of that payload put two documents on
  stdout, and `jq .` rejects the stream outright, the one shape a `jq` consumer
  cannot handle. The payload wins: it already carries the findings that explain
  the failure (`compatibility_status`), the exit code carries the verdict, and
  the human-readable reason goes to stderr. `json::should_emit_error` is the
  rule, and there is a test that concatenating the two shapes is *not* valid
  JSON, so nobody re-introduces it by accident.

  ```console
  $ cudamgr doctor --json > report.json; echo $?
  1
  $ jq -e . report.json >/dev/null && echo "one valid document"
  one valid document
  $ jq -r .data.compatibility_status report.json
  Incompatible
  ```

## Per-command payloads

### `doctor`

`data.system_info.glibc` is new in 0.5.5 and is the one field that can veto
compilation on its own:

```
{"version":"2.44","major":2,"minor":44,"can_compile_cuda12":false}
```

It is absent on a musl host, on Windows and on macOS, and absent when a machine
has no `ldd` to ask, so treat "missing" as "not applicable" rather than "fine".
Note that this is about the *host*, not the binary: `install.sh` hands out the
static musl build by default, and that build reads the host's glibc by asking
`ldd`, so an Ubuntu machine reports its glibc whichever binary it runs. `can_compile_cuda12: false` means CUDA 12.x's
`math_functions.h` and this glibc's `bits/mathcalls.h` disagree about `noexcept`,
which no host compiler and no flag can fix, build in a container with an older
libc. Measured boundary and the table are in
[toolchain-compatibility.md](toolchain-compatibility.md).

`data` is the `SystemReport` that the text view is built from, the same
`Serialize` type, not a parallel DTO that can drift (`src/system/report.rs`).

`data.toolkits` (0.67.0) lists every toolkit on the machine with the disk it takes,
`[{ "version", "path", "bytes", "card_supported", "newest", "card" }]`, and
`data.reclaimable_archives_bytes` is the part of
`downloads/<version>/` that `gc --yes --include-archives` would free, and
`data.partial_downloads_bytes` (0.71.0) is the `.part` total that
`gc --yes --include-partials` would free. Two fields rather than one, because the bytes are
kept for different reasons: an archive is what a reinstall reads, a `.part` is where a resume
continues. Both come from the walks `gc` uses, so the two commands cannot print different
totals for one machine. Both are filled by
`doctor` itself, because the report generator does not read the registry: a tree cudamgr
installed lives in the state root and never appears in the detection scan. `bytes` is the
tree as it is on disk, not the `size_bytes` recorded at install time, so a script comparing
the two is looking at a real discrepancy rather than a stale number.

`kept_archive_version` and `kept_archive_bytes` (0.90.0) name the one archive `gc` keeps
because it belongs to the toolkit in use, and it is the same walk that produces
`reclaimable_archives_bytes`: the total excludes that set, so the pair is what makes the number
explainable. Both are absent-or-zero on a machine with nothing selected.

`card_supported`, `newest` and `card` (0.87.0) are that row's own answer to the question
`toolkit_arch` answers once for the machine: whether this tree's `nvcc` can build for the card
the same document reports. `newest` is the newest architecture the tree itself knows and `card`
is the architecture the verdict is about, so a row read on its own is not a claim about
hardware the reader cannot see. All three are `null` when the question cannot be put: no card
was read (`system_info.gpu` is absent) or the tree has no `nvcc`. `null` is not `false`; a
script that gates on this checks for `false`, because `null` is the absence of an answer. Both fields have a
serde default, so a cache written by an older build reads back as an empty list and `0`
rather than failing to parse.

`data.toolkit_arch` (0.33.0) answers "can the toolkit build for this card", and
since 0.44.0 it also answers for a toolkit cudamgr did not install:

```
{"toolkit":"11.8","card":"sm_120","newest":"compute_90","count":3,
 "card_supported":false,"selected":false,"managed":false}
```

`managed: false` means the toolkit was found on the machine (a distro package under
`/opt/cuda`, an NVIDIA runfile) rather than installed by cudamgr, so `cudamgr use`
cannot select it and the sentence says it is reported, not selected. `card` and
`card_supported` are absent when the driver could not name the card, which is the
honest answer on a build host and in a container. A toolkit whose `nvcc` is gone
produces no `toolkit_arch` at all rather than a version with no list.

`data.path_shadow` (0.18.0) is the `current` payload above, and it is absent
when no version is selected, because there is nothing to compare against. It is
filled in by the handler rather than by the report generator: the generator
knows about GPUs and drivers, and nothing about which version this user picked.

`data.lib_shadow` (0.21.0) is the runtime half, the same shape with one addition
of meaning:

```json
"lib_shadow": {
  "resolved": "/opt/cuda/lib64/libcudart.so.13",
  "resolved_version": "13",
  "active_dir": "/home/you/.cudamgr/versions/12.6.3/lib64",
  "active_version": "12.6.3",
  "active_on_load_path": true
}
```

`resolved_version` here is the soname's major, not a three-part release, because
that is all a soname carries. The field is absent on Windows: the dynamic loader
does not read `LD_LIBRARY_PATH` there, and the check declines to guess at its own
search order.

```
schema_version, tool, tool_version, command: "doctor", ok, data:
  system_info{ gpu, driver, compiler, distro, storage, security, wsl, visual_studio }
  cuda_detection{ installations[], conflicts[], system_cuda }
  compatibility_status   "Compatible" | "CompatibleWithWarnings"
                       | "Incompatible" | "PrerequisitesMissing" | "Unknown"
  recommendations[]  warnings[]  errors[]
```

`cache_bytes` (0.85.0) is the size of `<root>/cache`, from the same walk `gc` reports as
`caches[]`. It sits beside `reclaimable_archives_bytes` and `partial_downloads_bytes` so the
three reclaimable kinds are three numbers a script can add, and the text view's `Reclaimable:`
sentence is built from those same fields.

`system_info.storage` carries `available_space_gb` and `total_space_gb` (the probe's answer
divided by a gibibyte, kept because they were the original contract) beside
`available_space_bytes` and `total_space_bytes`, added in `0.75.0`. A script that needs the
figure the text view prints wants the bytes: `doctor` prints `900.0 MB available` for a volume
with 900 MB free, and `available_space_gb` is `0` for that same volume. Both byte fields are
`serde(default)`, so a report cached by an older build has the counts and no bytes.

Note `compatibility_status` serialises as its Rust variant name, which is what
`jq` matches on. If it ever needs renaming, rename the enum, not the JSON.

`recommendations` **may be empty**, and on a healthy host it now is: until
`0.6.4` it was never empty because it carried a confirmation for each thing that
was fine ("GPU … detected", "NVIDIA driver … detected", "Sufficient disk space
available"), which the summary already printed. Those live in `system_info` and
`compatibility_status` instead. Do not treat an empty array as a failed probe;
`warnings` and `errors` are where problems appear.

### `list`

Always carries `active`, `installed[]`, `detected[]`. `available[]` and
`available_source` appear only with `--available`, because building them can hit
NVIDIA's release index (`available_source` is `"nvidia-index"` when that
succeeded, `"nvidia-index-cache"` when the fetch failed and the copy in
`<root>/cache/version-index.json` answered instead, and `"builtin-registry"` when
there was no cache either, so a CI job can tell a stale list from a fresh one).

```
data:
  active: "12.6" | null
  installed[]  { version, path, active, nvcc_present, size_bytes, runnable }  # cudamgr-managed
  detected[]   { version, path, active, managed_by_cudamgr }         # found on this machine
  available[]  { version, min_driver, runnable }   # only with --available
  available_source: "nvidia-index" | "nvidia-index-cache" | "builtin-registry"
  driver: "580.65.06" | absent                     # only with --available
  driver_max_cuda: "13.0" | absent                 # only with --available
```

`runnable` (0.20.0 for `available[]`, 0.57.0 for `installed[]`) is three-valued and the
distinction matters. `false` means the driver detected on this machine is documented to run
only up to an older CUDA line, so the toolkit installs and every program using it fails at
run time. `true` is the same table saying the opposite. `null` means nobody could judge: no
driver in this process (every container and build machine) or a driver newer than the
embedded table. Reading `null` as `true` is how a CI job ends up asserting something it
never checked. `driver` and `driver_max_cuda` are the two facts the marker is derived from.

On `installed[]` the prose says the same thing on the row, as
`[this driver runs CUDA up to 12.4]`, because the screen a person reads right after an
install is the cheapest place to say that the tree under them will not run here.

`installed[]` and `detected[]` are separate on purpose: `detected[]` includes
`/opt/cuda`, conda toolkits, and anything else on the box, and a tool must not
confuse "cudamgr installed this" with "this exists".

**`active` means selected, not on PATH.** For `installed[]` it is true for the
version `cudamgr use` chose, which is active only once `eval "$(cudamgr env)"`
has run in that shell; for `detected[]` it is true when the toolkit's `bin/nvcc`
is what `PATH` resolves right now. Two different questions share the word
because the field predates the distinction and renaming it would break parsers,
so `current` carries both separately. `on_path` is the PATH answer. Prose output
marks the selected one `(selected)` and the on-PATH system toolkit
`(active in PATH)` for the same reason.

### `uninstall`

```json
data: { version, path, removed: true, was_active, freed_bytes }
```

**`--json` is non-interactive, so it requires `--yes`.** Without it the command does
not prompt (there is nobody to answer) and emits an `ok: false` document with
`error.kind = "cli"`, exiting non-zero. That is deliberate: until `0.6.8` this command
prompted anyway, printed prose, and exited **0** when the prompt was declined, a
script running `uninstall --json` without a TTY saw a success and kept the toolkit.
`removed` is always `true` in a success document, because a document is only emitted
after the tree is gone; `freed_bytes` is the registry's recorded size.

### `cudnn install` (dry run only)

Same rule as `install`: the envelope exists only with `--dry-run`. It was prose-only
until `0.6.3`, so `--json` was accepted and ignored, the second command to make
that mistake, which is why both now build the document before printing anything.

```
data:
  dry_run: true
  cudnn_version: "9.5.1.17"
  variant: "cuda11" | "cuda12"        # NVIDIA publishes both; they do not mix
  release_date: "2024-10-25"          # empty string when the manifest omits it
  cuda_version: "11.8.0"
  location: "/home/you/.cudamgr/versions/11.8.0"
  archive: "cudnn-linux-x86_64-9.5.1.17_cuda11-archive.tar.xz"
  download_bytes: 736935276
  download_human: "702.8 MB"
  fits: true | false | null           # the volume against the tripled download
  needed_bytes: 2210805828            # download x 3, the same figure the refusal reads
  available_bytes: null | 25165824000 # what the volume had when the plan was made
  replaces: null | "9.4.0.58 (cuda11)"   # what this install would overwrite
```

`fits`, `needed_bytes` and `available_bytes` arrived in `0.81.0` and mean what they mean on
`install`: `null` is "not known", never "no".

`replaces` is the field a CI job should look at before running the real install: a
second cuDNN install replaces the first inside the same toolkit, so it is worth
knowing whether you are adding one or swapping one.

### `install` (dry run only)

`install` emits an envelope only with `--dry-run`; without it the command streams
progress and writes to the registry instead, so there is no document to emit.
This path existed as prose-only until `0.5.11`. `--json` was accepted and then
ignored, which broke the promise that the flag works after any subcommand and
handed a CI job a human table to parse.

```
data:
  dry_run: true
  version: "12.6.3"                    # full version, resolved from the major.minor asked for
  location: "/home/you/.cudamgr/versions/12.6.3"
  profile: "minimal (compiler, runtime, headers)"
  components: 6
  download_bytes: 86502196             # exact, for budgeting
  download_human: "82.5 MB"            # what the prose prints; MiB despite the label
```

`download_bytes` is the number to gate on. `download_human` is for showing to
people, and it divides by 1024 twice while saying "MB". NVIDIA's manifest calls
the same 86.5 MB, which is the same quantity in decimal units. Use the byte count
when the two disagree.

The guard runs before any network fetch: `install --dry-run --json` on a version
with no redist manifest emits one failure document with `kind: "install"`, exit 1,
and the human sentence on stderr.

### `bugreport`

`{ report, redactions_applied, uploaded }` when printed, `{ path, bytes,
redactions_applied, uploaded }` with `--output`. `uploaded` is always `false`: the
command produces text and stops. `redactions_applied` says whether the home
directory, the username or a credential in a URL was actually found, so a script can
tell a clean machine from an unredacted report. The `report` string is markdown with
the three JSON contracts embedded as fenced blocks.

### `current`

`{ active, path, selected_by, nvcc_present, missing, on_path, path_shadow }`, each nullable.
`active: null` with `ok: true` is the correct answer when nothing is selected,
that is a legitimate state, not a failure, so a CI gate should read
`data.active` rather than infer from the exit code.

`missing` (0.27.0) is `true` when the registry names the selected version and the
directory is not there: the tree was deleted, or the home it lived in is gone. `active`
still names what is selected, because that is what the registry says, and a document
that reported `active: null` would hide a stale selection rather than describe it.
`missing: false` with `nvcc_present: false` is the other case and not a problem: a
profile installed without the compiler is a real tree. Anything that activates a
toolkit (`env`, the hook) refuses a `missing: true` tree instead of exporting it.

`on_path` and `path_shadow` answer different questions and both are kept.
`on_path` is membership: the selected bin directory appears in `PATH` somewhere.
`path_shadow` is order, which is what a shell obeys:

```json
"path_shadow": {
  "resolved": "/usr/local/cuda/bin/nvcc",
  "resolved_version": "13.0",
  "active_dir": "/home/you/.cudamgr/versions/12.6.3/bin",
  "active_version": "12.6.3",
  "active_on_path": true
}
```

`resolved` is the first `nvcc` that `PATH` reaches, so on a box with a system
CUDA ahead of the selected one it is not the selected toolkit and `nvcc` is not
the version `active` names. `resolved_version` is `null` when that binary cannot
be executed. See [nvcc-shadow.md](nvcc-shadow.md). Until 0.18.0 this case was
reported as `on_path: true` with nothing else, which reads as fine and was not.

`selected_by` is `VersionSource::describe()` (`src/config/session.rs:83`), the same
sentence the text view prints. "set by `cudamgr use`", "pinned by
/path/.cuda-version", or "specified on the command line", so the two views cannot
disagree about *why* a version won.

`cudamgr current --dir <path>` (0.50.0) answers the same document for a directory
the caller names, instead of for the process's own working directory. The walk up
from `<path>` for `.cuda-version` is the same code the `cd` hook runs, so the two
cannot name different versions for the same tree, and a script that reports on
another checkout does not have to change into it and back (which would move the
caller's shell, and its pins, as a side effect). `path` in the document is still
the *selected* toolkit, not the directory asked about. A `--dir` that is not a
directory is refused before the registry is read:

```console
$ cudamgr current --dir /definitely/not/here
error: --dir /definitely/not/here is not a directory.
```

### `cudnn list`

`{ installed: [{ cuda_version, path, active, cudnn_version, variant, release_date, files }],
with_cudnn }`.

The source is the record beside each toolkit, never a guess from file names, which is the
same rule the table follows. A toolkit **without** cuDNN appears with `cudnn_version: null`
rather than being left out, so a gate can ask "does 12.6.3 have cuDNN" and get `false`
instead of an absent row that looks like a broken filter. `with_cudnn` is the count, which is
the one number a build script usually wants.

### `tensorrt install` (dry run only)

`{ dry_run, tensorrt_version, platform_tag, cuda_version, location, wheel, download_bytes,
fits, needed_bytes, available_bytes, replaces }`, the same rule as `install` and `cudnn
install`: the envelope exists only with `--dry-run`.

The index publishes a digest but no size, so `download_bytes` came from a `HEAD` request and
was `null` offline. Since `0.83.0` the number the server reported is remembered beside the
cached index (`<root>/cache/tensorrt_cu<major>_libs.sizes.json`) and read back when there is no
server, which is also what lets the other three fields be answered at all. `fits` is `null`,
never `false`, when no size is known.

### `tensorrt list`

`{ installed: [{ cuda_version, path, active, tensorrt_version, platform_tag, files,
removable }], with_tensorrt }`.

`files` is `null` when there is no record and a number when there is. A record written before
0.11.0 has a count but no names, so `removable` is the field that answers "will
`tensorrt remove` work here": reporting that state as `files: 0` would claim an install with
nothing in it, which is a different and wrong statement.

### `logs`

`{ path, exists, bytes, lines: [..] }`.

`exists: false` with `ok: true` is correct for a fresh install that has not logged anything
yet, so a caller should read `exists` rather than infer from the exit code. `lines` is always
present, so a filter never has to tell absent from empty. `--path` does not add a field:
`path` is always there, and the flag only decides which text view prints.

`--follow` (0.91.0) has no document and refuses to share the flag with `--json`, with the reason
in the error rather than a half-printed envelope: a stream of lines after one JSON object is not
readable by anything. Callers that want both run `logs --json` for the snapshot and follow the
file themselves, or drop `--json`.

### `install`

Dry run and a real install emit the same shape, differing only in `dry_run` and
`installed`:

`{ dry_run, installed, version, location, profile, components, download_bytes,
download_human, fits, needed_bytes, available_bytes, removed_addon, driver }`.

`fits`, `needed_bytes` and `available_bytes` were added in `0.79.0` and are the space answer
the text view prints on its `Space` line: `needed_bytes` is the download tripled for
extraction, `available_bytes` is what the volume had when the plan was made, and `fits` is
`false` only when both are known and the volume is short. All three are `null` when the plan
has no size or the probe failed, so a caller must not read `null` as `false`. The real install
reads the same three numbers, which is why a preview that says it fits cannot be followed by a
refusal.

`driver` is `{ installed, max_cuda, required, adequate }`, from `nvidia-smi` and the
embedded `driver_cuda_map`. `adequate` is `false` only when both sides are known and the
driver is too old, `null` when either is unknown, and the install proceeds either way: the
field exists so a CI job can gate, not so this tool can refuse. See
[toolchain-compatibility.md](toolchain-compatibility.md).

`removed_addon` is the field that makes a forced reinstall honest in JSON: reinstalling a
tree that has cuDNN merged into it deletes that cuDNN, and the document says `"cuDNN
9.17.1.4"` instead of leaving the caller to notice. It is `null` when nothing was lost.

A dry run carries the field too, and it is the same value the install would report. That is
the point of a preview: `--dry-run` used to return before the warning and before the field,
so the mode a user runs to decide was the mode that hid the deletion.

A record written before 0.13.0 has no file list, and `removed_addon` still names that cuDNN.
The field means "a merge is recorded here and `--force` deletes it", which does not depend
on knowing how many files it wrote.

Before 0.13.4 the success path printed the install plan with a bare `println!` and emitted
no document at all, so `cudamgr install 12.6 --json | jq` got prose and then nothing. That
is the failure the one rule at the end of this page exists to prevent, and it is why the
plan lines now go through `OutputFormatter`.

### `download`

`{ output_dir, versions, downloaded, failed: [..], errors, dry_run, results: [..] }`.

The prose header (`Output directory: ...`, `Versions: ...`) and the per artifact progress
lines go to stderr in JSON mode. Until 0.13.4 they went to stdout ahead of the document,
so a valid run broke the pipe.

### `gc`

`{ dry_run, removed, orphans: [..], partials: [..], partials_kept, skipped_in_use,
reclaimed_bytes, reclaimed_human, failed }`, where each item is `{ version, path, bytes }`. For `partials`,
`version` is the file's path inside `<root>/downloads` (`11.8.0/cuda_cublas-...tar.xz.part`),
because a partial download has no version of its own and two versions can hold a file with
the same name. Before 0.22.0 it was the bare file name, and only files directly in
`downloads/` were ever collected.

`removed` is true only when the run deleted something, which requires `--yes` and no
`--dry-run`; `reclaimed_bytes` stays `0` until then, so a report and a deletion are
distinguishable without reading prose.

`registered` (0.70.0) lists the trees the registry owns, which this command never removes:
each item is `{ version, path, bytes, remedy }`, and `remedy` is the command that does remove
one, so a script does not have to reconstruct guidance from a number. The list is collected
before anything is deleted, so it describes the machine as it was found.

`archives` (0.64.0) lists the finished archives of an install this machine completed, one
`{ version, path, bytes }` item per `downloads/<version>` directory; `archives_kept` lists the
directories that stay as `{ version, bytes, reason }`, with the tree's own reason, so a script
can show why the bytes are still there; `archives_reclaimed_bytes` counts what the archive
deletion freed. All three are empty or zero unless a `downloads/<version>` directory holds a
finished file, which is why a machine that only ever ran `install` straight from the network
sees `archives: []`. `reclaimed_bytes` includes the archive bytes.

`caches` (0.84.0) lists every file under `<root>/cache` as `{ version, path, bytes }`, where
`version` is the path relative to that directory (`manifests/redistrib_12.6.3.json`,
`tensorrt_cu12_libs.sizes.json`), because a cache file has no version of its own.
`cache_groups` (0.86.0) is the same list counted by kind: `{ kind, files, bytes }`, sorted by
kind, where `kind` is the directory under the cache (`manifests`) or the class the tool names
(`TensorRT indexes`, `TensorRT wheel sizes`). It is the rendering a reader wants on a machine
with a hundred manifests; `caches` stays per file because a script may want the names.

`caches_kept` says whether they stayed, which they do unless `--include-caches` was passed:
these are the maps a reinstall and an offline preview read instead of the network.
`caches_reclaimed_bytes` counts what their deletion freed, and `reclaimed_bytes` includes it.

`partials_kept` (0.62.0) says whether the `.part` files were left in place. They are, unless
`--include-partials` was passed, because the downloader resumes from them: a `.part` is most of
a three gigabyte transfer rather than debris, and `--yes` reclaiming it silently was this
command deleting the work that the next `download` would have finished. `reclaimed_bytes`
counts only what was actually deleted, so a kept partial is not in it. `skipped_in_use` names the trees another cudamgr had
locked. `failed` holds the deletions that were refused or errored, which is how a script
tells "nothing to do" from "something went wrong".

### `adopt`

`{ version, path, size_bytes, size_human, checks }`. `checks` holds the required checks
that passed, as `"name: detail"` strings, so the document shows the evidence the tool
accepted rather than asserting the tree is fine. A refusal is an error document like any
other, with the failing checks in the message.

### `verify`

`{ version, path, managed, ok, compiled, runnable, compile_arch?, compile_failure?, remedy?, checks: [{ name, ok, detail, required }] }`.

The three optional fields are about the compile check, and all three are **absent** when
`--compile` was not passed, because then nothing was proved about a card:

- `compile_arch` is the architecture the test kernel was built for (`sm_75`, or whatever
  `--arch` said). It is the field a build host asserts on when it pins a toolkit for a GPU
  the runner does not have. With no GPU and no `--arch` it is absent, and the `compile`
  detail says the kernel went to nvcc's default architecture.
- `compile_failure` is the kind of failure, one of `host_compiler`, `architecture`,
  `no_host_compiler`, `linker`, `linker_input` or `other` (never `driver`, which this
  command cannot produce), so a job can tell "this toolkit predates the
  card" from "this GCC is too new" from "there was no compiler to run" without matching
  prose. The remedies are different sentences, and `no_host_compiler` is the one that names
  a Developer Command Prompt on Windows. `linker` (0.52.0) means the tree compiled and the
  link step could not resolve the CUDA runtime, which a reinstall of that tree repairs.
- `remedy` is that sentence, present only when the verdict is bad. It is in the document
  because JSON mode is read by people in CI logs, and the prose branch that prints it is
  the branch that does not run there.

### `explain`

`{ kind, matched, cause, fix, window? }`. `kind` is one of `architecture`,
`host_compiler`, `no_host_compiler`, `linker`, `linker_input`, `driver`, `other`, the same
names `verify` uses, so a script can treat a pasted error and a real verification the same
way. `linker` and `linker_input` are two answers because they are two failures: the first
means the runtime was never on the link line, the second that `-lcudart` was asked for and
the search path did not have it, and the fix for the second is a `-L`. `driver`
(0.55.0) is the one `verify` never produces: it is the runtime refusing to start on a driver
older than the CUDA line the program was built with, which is a run-time failure and not a
compile one. `matched` is false for `other`:
the command then quotes the text and points at `bugreport`, rather than inventing a cause.

`window` is the MSVC build range nvcc stated in the message it was given, `"19.20 and
19.44"`, and it is **absent** rather than null when nvcc did not state one. Absent, because
a script asking for the window has to be able to tell "nvcc did not say" from an answer it
can print. It only appears for `host_compiler`:

```console
$ cudamgr explain "error: unsupported Microsoft Visual Studio version! Only the versions \
between 2017 and 2022 (build versions 19.20 and 19.44) are supported!" --json \
  | jq '.data | {kind, window}'
{"kind": "host_compiler", "window": "19.20 and 19.44"}
```

A message this version does not know is **not** a failure: the exit code stays 0 so the
command can be called on every line of a build log. Only an empty message is refused,
because a confident answer about nothing is worse than no answer.

`--scan` (0.59.0) reads a whole log instead of one message, and answers
`{ scan: true, lines, recognised, failures: [{ line, kind, text, cause, fix }] }`. `lines` is
how many non-empty lines were read and `recognised` is how many of them matched, so a job can
tell "nothing to say about this log" from "nothing was read". Every failure carries its own
`cause` and `fix` rather than one answer for the file, which is what a log with two independent
failures needs. The exit code is 0 whatever the count: this reads a log, it does not judge a
build.

```console
$ cudamgr explain --file build.log --scan --json | jq '.data | {lines, recognised}'
{"lines": 10, "recognised": 2}
```

### `env`

`{ version, cuda_home, path_prepend, ld_library_path, active }`, and only when `--json` is
**typed**. The command prints a shell fragment that the hook evaluates on every `cd`, so
`CUDAMGR_JSON=1` in a profile is not enough to change it: the fragment wins, and a note on
stderr says why. That is the one place where the variable and the flag are not the same
answer, and it is deliberate, because a profile that opted into JSON for its other commands
would otherwise break `PATH` on the next directory change.

`path_prepend` is the `bin` directory to put in front of `PATH`, `ld_library_path` is the
runtime directory and is **null on Windows**, which has no such variable, and `active` is
true when the version is the one `cudamgr use` selected rather than one a `.cuda-version`
file pinned.

```console
$ cudamgr env --json | jq -r '.data | "\(.version) \(.cuda_home)"'
12.6.3 /home/you/.cudamgr/versions/12.6.3
```

### `verify --all`

`{ ok, count, failed, toolkits: [<the document above>], skipped: [{ version, path, reason }] }`.
The summary comes first because it is what a script gates on: `ok` is true only when every
toolkit passed, `failed` names the versions that did not, in the order they were checked,
and `toolkits` holds the same per-version shape `verify <version> --json` emits, newest
first.

`skipped` is what the command did **not** check: toolkits on the machine that cudamgr did
not install, so there is no registry entry to verify. It is present because a list that
looks complete while half the machine is missing from it is worse than no list, and each
entry carries the reason in words plus the command that does answer for that toolkit
(`cudamgr doctor`). An empty array means everything found was checked.

`--include-system` (0.51.0) moves those trees into `toolkits` instead: the same checks
against the same tree, so an `apt`, `.deb` or NVIDIA-runfile install is health checked by
the command a person runs after a driver update, which is the only install most Linux NVIDIA
users have. Every entry then carries `managed`: `true` when `cudamgr install` wrote the tree,
`false` when it did not. `skipped` is empty in that run, because nothing found was left
unchecked, and `count` counts what was actually checked. A script that acts on what it can
repair reads `managed` rather than inferring ownership from a path under `/opt`.

```console
$ cudamgr verify --all --include-system --json | jq '.data.toolkits[] | {version, managed, ok}'
{"version": "13.5.1", "managed": false, "ok": true}
{"version": "12.6.3", "managed": true, "ok": true}
```

```console
$ cudamgr verify --all --arch sm_75 --json | jq '.data | {ok, failed}'
{"ok": false, "failed": ["11.8.0"]}
```

An empty registry is an error, not an empty list: "nothing to check" and "everything is
fine" are different answers, and a script that cannot tell them apart reports health it
never measured. The exception is `--include-system` on a machine that has a toolkit the
registry does not own: there is something to check, so it is checked.

`managed` is in both documents, and says whether `cudamgr install` wrote the tree. It is
always true for `verify <version>`, which only answers for a registry entry.

Two booleans because there are two questions. `ok` is the tree: it is what decides the exit
code, and a failed required check fails the command. `runnable` is the host: it is false
when the `driver` check fails, which happens when this machine's driver cannot run that CUDA
line. Installing on a build host for another machine is a supported workflow, so a driver
that cannot run the toolkit does not fail `verify`; it must not stay silent either, since
the command exists to answer "does this actually work".

```console
$ cudamgr verify 13.5 --json | jq '.data | {ok, runnable}'
{"ok": true, "runnable": false}
```

The `driver` check is `required: false`, so `checks` shows it as a `note` in prose. A
container with no `nvidia-smi` reports it as passing with "no driver detected", because an
unknown driver is not a verdict.

### `use`

`{ version, path, nvcc_present, shell_changed, path_shadow, runnable, driver_warning?, card_supported, card_warning? }`.

`shell_changed` is always `false`, and it is in the document on purpose: a child process
cannot export into its parent shell, and a script that reads this cannot be left believing
`use` changed its environment. `nvcc_present: false` describes a tree that is registered but
damaged, which `install --force` repairs.

`path_shadow` (0.19.0) is the same object `current` carries, with one difference that matters
here: it is computed after the registry write, so it describes what a shell would reach with
the new selection in place.

`runnable` (0.61.0) is the driver's verdict on the version just selected, three-valued like
`list`'s: `false` means this machine's driver cannot run that CUDA line, `true` means it can,
and `null` means no driver could be read. `driver_warning` is the sentence a person needs in
that case, present only when there is one, because the JSON branch is the branch that runs in
CI and the prose is the branch that does not. `use` prints the warning at the moment of selection, because the
person who just chose the version is the one who can fix it in one line. The prose line goes
through `outln!`, so in `--json` mode it lands on stderr and the document stays parsable.

`card_supported` and `card_warning` (0.88.0) are the same pair for the card instead of the
driver: whether the version just selected can build for the card in this machine, read from
that tree's own `nvcc --list-gpu-arch`. `card_supported` is three-valued for the same reason
`runnable` is: `null` means no card was read, which is every build host and container, and it
is not a `false`. The prose prints the sentence at the moment of selection and the selection
still happens: cross-compiling for another machine is a real reason to pick an older toolkit,
so this is a warning and not a refusal.

## Commands not yet covered

Nothing is left that accepts `--json` and prints prose. `env` and `init` print shell code
rather than a document, which is deliberate and the same decision `completions` made: the
output *is* the payload, it is meant to be `eval`-ed, and wrapping it in a JSON string would
help nobody. They are not debt.

`cudnn list`, `tensorrt list` and `logs` were on this list until 0.13.3; `install`,
`download` and `use` until 0.13.4, which is when a probe of every `--json` invocation
against a released binary found that three of them broke the pipe. They already route their
human lines through `outln!` in `src/cli/output.rs`, so the conversion is
mechanical: gather the facts, derive a `Serialize` struct, call
`json::emit("<command>", payload)`. Keep the payload **in the same order as the
schema table above gets extended here**, and add the command to `ARGV` in
`src/cli/tests.rs` if it starts emitting documents.

## The one rule for new output

Never call `println!` directly in command code. Use `OutputFormatter`, which
funnels through the `outln!` / `outprint!` macros and therefore respects the
mode. A raw `println!` is a bug that only shows up in JSON mode, the pipe
breaks, and the bug report says "your JSON is invalid" with no obvious cause.
`src/cli/output.rs` is the only file allowed to contain a bare `println!`, and
only inside the macro definitions.

## History

- **0.4.0**: introduced for `doctor`, `list`, `current`, plus the error
  envelope. Built for CI gating: gate a build on the GPU/driver pair before
  spending 700 MB on a download, and stop parsing `doctor` text with `grep`.
