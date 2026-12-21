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
- `tests/update/run.sh` is the one that matters most, because it checks the absence of a
  write rather than a message: three ways to be unverifiable, each of which must leave the
  binary untouched and no temp file behind, plus one verified replacement that must run.
- `tests/cli_integration_test.rs` holds the refusal: `update --json` without `--yes` exits
  non-zero with `kind: "cli"` and names both `--yes` and `--check`. No network needed, so
  it runs offline.

## Mirrors, pinned tags, and what the checksum does not prove

`CUDAMGR_BASE_URL` points `update` at a release tree that is not GitHub, with the same
meaning as in `install.sh`: the directory must hold `SHA256SUMS` and the assets named in it.
`CUDAMGR_VERSION` pins the tag, so a machine that must not move on its own can still fetch a
known release, and a pin older than the running build is refused rather than installed over
it. Both exist so a fleet can mirror once and install from the mirror, which is the shape of
most corporate networks.

A mirror is a trust decision, and the honest description is narrower than "verified". The
mirror supplies the bytes **and** the digests, so the checksum proves the file arrived whole
and is the one the mirror meant to serve. It cannot prove the mirror is honest, because a
hostile mirror writes its own `SHA256SUMS`. The authenticity boundary is the default path:
GitHub over TLS, where the digest we check came down with the release.

Cleartext `http://` is refused for every host but loopback (`127.0.0.1`, `localhost`,
`[::1]`), which is where a test server or a sidecar container lives. Those have no
certificate to present, and pointing at one is already a statement about who you trust.

### Air-gapped updates

A fleet with no route to GitHub can still update itself, as long as the mirror holds the
release directory: name the release, point at the directory, and no request leaves the
network.

```sh
# The base is the directory holding that release's assets: SHA256SUMS, SHA256SUMS.sig and
# the binaries named in it.
CUDAMGR_BASE_URL=https://mirror.internal/cudamgr/0.10.0 \
  cudamgr update --yes --version v0.10.0

# A check that never leaves the machine at all.
cudamgr update --check --version v0.10.0
```

`--version` takes the tag as published (`v0.10.0`) or without the `v`. It also skips the
`/releases/latest` lookup, which is the only part of this command that has to reach GitHub.
The tag becomes a URL path, so it is validated against the alphabet releases use: a value
with a slash, a `..` or a query is refused before any request is made.

The signature is what makes this safe to offer. `SHA256SUMS.sig` is verified against the
public key compiled into the running binary, so a mirror can withhold an update but cannot
forge one. On the mirror path the checksum's job narrows to "arrived whole", and the
signature keeps its own.

`tests/update/run.sh` holds all of this still. It starts a local server over a fake release
tree and drives the real binary, so each refusal is a claim with a command behind it:

| Case | What must happen |
|---|---|
| A digest that does not match | exit non-zero, target byte for byte identical, no temp file left |
| `SHA256SUMS` with no line for this asset | the same |
| No `SHA256SUMS` at all | the same |
| A correct digest | the binary is replaced, mode 755, and the new file runs |
| `CUDAMGR_VERSION` older than the build | exit 0, "is the newest release", nothing written |
| `--version v9.9.9` with no `CUDAMGR_VERSION` set | the same replacement path, driven by the flag |
| `--version v9.9.9/../../etc/passwd` | exit non-zero, "not a release tag", no request |

## The signature comes first

Since 0.7.0 the updater fetches `SHA256SUMS`, then `SHA256SUMS.sig`, verifies the second
over the first, and only then reads a digest out of it. The order matters: a digest read
from an unverified file is a number the attacker chose.

The key is `PINNED_KEY_HEX` in `src/update/signature.rs`, and `CUDAMGR_TRUSTED_KEY`
replaces it with 64 hex characters. The tests drive that seam: `tests/update/run.sh`
generates a throwaway key with openssl, signs its fake releases, and expects the binary to
refuse sums with no signature, a signature over other bytes, and a signature from a key it
does not trust. All three leave the target byte for byte identical and no temp file behind.

The practical consequence for a mirror: it must carry the `.sig` files beside the assets.
A mirror that predates 0.7.0 will fail with a message naming `SHA256SUMS.sig`, which is the
message its operator needs.

## Where the code is

| File | Responsibility |
|---|---|
| `src/update/mod.rs` | Tag resolution, version comparison, asset choice, signature check, checksum matching, atomic replacement |
| `src/update/signature.rs` | The pinned key, hex decoding, ed25519 verification |
| `src/cli/commands.rs` (`UpdateHandler`) | The prompt, the JSON document, and the refusal in machine mode |

The `upstream` workflow does not exercise `update`, on purpose: it runs against `main`, and
a job that replaced its own binary would make the next step's `cargo test` meaningless. The
copy-in-a-temp-directory run above is the manual equivalent, and it is what a change to this
module needs.
