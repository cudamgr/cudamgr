# Bug reports: one document, with the private parts removed

A bug report is only as useful as the machine facts in it, and those facts are
exactly what people do not want to publish: a home directory with their name in it,
a proxy URL with a password, a username in every path. `cudamgr bugreport` prints
one document to paste, and the redaction runs before anything reaches stdout. It
uploads nothing and stores nothing outside the file you ask for.

## What it collects

| Section | Where it comes from |
|---|---|
| platform, version | this binary, `uname -r`, `$SHELL` |
| `cudamgr doctor --json` | the same document `doctor --json` prints, contract in [json-schema.md](json-schema.md) |
| `cudamgr list --json` | installed, detected, selection |
| `cudamgr current --json` | the selection, `missing`, `path_shadow` |
| log tail | the last 80 lines of the log file ([triage.md](triage.md)) |

The three JSON sections are produced by running this same binary's subcommands with
`CUDAMGR_JSON=1` and capturing stdout, not by a second rendering path. That is
deliberate: a parallel formatter would drift from the documented contract, and the
drift would be invisible until someone tried to act on a report.

## At a glance, before the documents

The three JSON sections hold every fact, and triage still started by scrolling: the two
questions a maintainer asks first are a sentence each, not a field 200 lines down. So the
report opens with a block lifted out of the `doctor` document it already embeds:

```
#### At a glance

- system: Arch Linux, driver 620.85.02 (runs CUDA up to 13.5)
- gpu: NVIDIA GeForce RTX 5090 (Nvidia, compute 12.0)
- toolkit: 11.8.0 cannot build for this sm_120 card; the newest it knows is compute_90, and 13.5.1 is installed and can
- nvcc: a shell resolves /opt/cuda/bin/nvcc (13.5), not the selected 13.5.1
- verdict: Incompatible
```

Three properties are on purpose, because a summary that guesses is worse than no summary:

- **It is derived from the document below it**, not from a second probe. If the two ever
  disagreed, the embedded document would be the one that is right, and the test that reads
  a report cannot pass with a line the document does not support.
- **A value the machine did not report costs a line, never a word.** No card is detected,
  no GPU line. Nothing on `PATH`, the line says so instead of printing `unknown (unknown)`.
- **The `nvcc` line is about resolution, not installation.** "I installed it and nothing
  changed" is a `PATH` question, so the line names the binary a shell would actually run
  and which version the selection is, and says when they are the same binary.

The block is redacted with the rest of the report: the home directory becomes `~` and the
username becomes `<user>` before anything is printed.

## What it removes

| Input | Output |
|---|---|
| `/home/alice/.cudamgr/versions/12.6.3` | `~/.cudamgr/versions/12.6.3` |
| `C:\Users\alice\.cudamgr` | `~\.cudamgr` |
| `/mnt/data/users/alice/project` | `/mnt/data/users/<user>/project` |
| `http://alice:s3cret@corp-proxy:3128` | `http://***@corp-proxy:3128` |
| `Authorization: Bearer ghp_...` | `Authorization: Bearer <redacted>` |

Order matters: the home directory is replaced first, because it usually contains the
username, and doing it the other way round leaves `~/` glued to a `<user>`
placeholder in every path. The trailing separator is kept, so the result reads
`~/.cudamgr` and not `~.cudamgr`; the first version of this got that wrong and the
unit tests now say so.

**Checksums and digests are left untouched.** A SHA256 in a bug report is evidence:
it is how a mismatch gets investigated. A redactor that eats hex strings would make
every checksum bug unreportable, which is a worse outcome than the one it prevents.

The proxy *host* stays, because "our proxy is not reached" is a real bug and the
host is not the secret. Everything before the last `@` goes.

## Using it

```console
$ cudamgr bugreport
$ cudamgr bugreport --output /tmp/cudamgr-report.md
$ cudamgr bugreport --json | jq -r '.data.report'
```

`--json` carries `report`, `redactions_applied` and `uploaded: false`, so a script
can tell whether the redactor actually found anything to remove.

## Traps

- **`cli::json::emit` writes JSON whether or not `--json` was passed.** The prose
  branch of a command must not call it. `bugreport --output` did exactly that in its
  first version and printed a stray `}` next to the success line; the integration
  test `writing_to_a_file_prints_a_sentence_in_prose_mode` asserts the prose output
  contains no brace at all.
- **A redactor that only exists in the command is not a redactor.** The unit tests in
  `src/cli/bugreport.rs` cover the string shapes, and `tests/bugreport_test.rs`
  spawns the real binary with `HOME`, `USER` and `HTTPS_PROXY` set to known values
  and greps the output for them. A correct function that nothing calls is the failure
  mode both layers exist to catch.
- **A username is only replaced in a path position.** A blanket replace corrupts
  prose that happens to contain the name (`alicea`), and a bare name in a sentence
  is not the identity leak a path is.
