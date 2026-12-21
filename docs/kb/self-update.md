# Updating CudaMgr itself

`cudamgr update` replaces the binary you are running with the newest release. Without it a
fix reaches only the people who remember the `curl | sh` line: the PowerShell hook that did
not parse stayed alive for two minor releases, and every one of those users had no path
short of re-reading the README.

## The three commands

| Command | Does | Exits |
|---|---|---|
| `cudamgr update --check` | asks the release list, prints current and latest | 0 if the answer arrived, regardless of whether an update exists |
| `cudamgr update` | asks, prints the versions, prompts before replacing | 0 when cancelled, non-zero only on a failure |
| `cudamgr update --yes` | replaces without asking | 0 when it replaced or was already current |

`--json` plus either `--check` or `--yes` gives one document with `current`, `latest`,
`update_available`, `updated`, `asset` and `path`. `--json` **without** `--yes` refuses, the
same way `uninstall --json` does: machine mode has nobody to answer the prompt, and
prompting into a closed stdin used to report success for something that did not happen.

## How it decides

- **Which version.** `/releases/latest` read from its `Location` header, with the API as a
  fallback whose rate limit (60 an hour, anonymous) is why it is not first. The same order
  `install.sh` uses, for the same reason.
- **Which asset.** `cudamgr-x86_64-unknown-linux-musl`, `…-aarch64-…`, or
  `cudamgr-x86_64-pc-windows-msvc.exe`. A platform the release workflow does not build gets
  a sentence saying so, not a download for the wrong CPU.
- **Which is newer.** Numeric comparison per component, so `0.6.10` beats `0.6.9`. A
  pre-release is older than its release, so an `-rc` build is offered the final one.
- **Whether the bytes are right.** `SHA256SUMS` must carry a line whose second field is
  exactly this asset, and the digest must match. A prefix match would accept the tarball's
  digest for the bare binary; `install.sh` guards the same trap with `awk '$2 == want'`.

Two values travel together and must not be confused: the **tag** (`v0.6.22`) is what asset
URLs need, the **version** (`0.6.22`) is what people read and what compares. The first
end-to-end update here asked GitHub for `releases/download/0.6.21/SHA256SUMS` and got a 404,
because the normalisation for display had eaten the `v` on the way to the URL. `Check` and
`Outcome` now carry both fields, and the reason is written next to them.

## How it replaces the file

Written beside the current binary, then renamed over it. Never in place: a failed download
or a full disk would leave a truncated `cudamgr`, and the tool that would repair it is the
file that is gone. On Windows, where a running executable cannot be replaced, the old one
is moved aside first and the leftover is deleted on the next run; a failure to delete it is
not worth failing an update over.

If the directory is not writable, the error says so before the download and points at
`install.sh`. A copy in `/usr/local/bin` owned by root is the ordinary case for that.

## What is verified

- Unit tests: version ordering (`0.6.9` < `0.6.10`, `-rc` below final), asset names, exact
  checksum matching including a near-miss name, a malformed digest line, and a replacement
  that leaves an executable and no temp files.
- A real update, on a copy of the binary in a temporary directory: a build reporting
  `0.6.20` replaced itself with the published `0.6.21`, and the file then reported
  `0.6.21` with nothing left beside it.
- `tests/cli_integration_test.rs` holds the refusal: `update --json` without `--yes` exits
  non-zero with `kind: "cli"` and names both `--yes` and `--check`. No network needed, so
  it runs offline.

## Where the code is

| File | Responsibility |
|---|---|
| `src/update/mod.rs` | Tag resolution, version comparison, asset choice, checksum matching, atomic replacement |
| `src/cli/commands.rs` (`UpdateHandler`) | The prompt, the JSON document, and the refusal in machine mode |

The `upstream` workflow does not exercise `update`, on purpose: it runs against `main`, and
a job that replaced its own binary would make the next step's `cargo test` meaningless. The
copy-in-a-temp-directory run above is the manual equivalent, and it is what a change to this
module needs.
