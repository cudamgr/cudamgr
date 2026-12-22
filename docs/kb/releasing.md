# Releasing

Tag → CI → assets → installers. The two rules at the bottom are here because breaking
them cost a launch ([invariants.md](invariants.md) carries the same two as invariants).
The tag is `v` + the crate version in `Cargo.toml:3`; this file names no number, because
one written here rots the next time a release is cut.

## Version and tag

**Two files move, not one.** Bumping `Cargo.toml` without refreshing `Cargo.lock` fails the
release at `verify`, which runs `cargo clippy --locked` and `cargo test --locked`:

```
error: cannot update the lock file …/Cargo.lock because --locked was passed to prevent this
```

`cargo build` (or `cargo test`) rewrites the lock silently, so a plain local test run hides the
problem, only the `--locked` flag reveals it. After every bump:

```sh
cargo build --locked   # must succeed before you tag
```

`Cargo.toml:3` is the crate version, and the only number a release has to agree with. clap
prints it because `Cli` derives `#[command(version)]` (`cli/mod.rs:28`), and a test asserts
`--version` contains `CARGO_PKG_VERSION` (`tests/cli_integration_test.rs:52-62`). The tag must match:
`release.yml:33-41` strips the leading `v` from `GITHUB_REF_NAME`, reads the crate version
out of `cargo metadata`, and fails the run if they differ. Tag without bumping, or bump
without tagging, and nothing is built.

## Job order

The workflow triggers on `v*` tags and on manual dispatch (`release.yml:3-7`), and needs
`contents: write` because the default token is read-only for post-2023 repos
(`release.yml:12-15`).

| Job | Needs | Does | Lines |
|---|---|---|---|
| `verify` |, | tag-vs-crate check, `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --locked` | `release.yml:19-50` |
| `build` | `verify` | three legs, each built and packaged | `:52-112` |
| `publish` | `build` | collects artifacts, writes `SHA256SUMS`, publishes the release | `:114-147` |

`needs:` at `:54` and `:116` is the gate: no artifact exists before fmt, clippy and tests
pass on that commit. `fail-fast: false` (`:57`) means one broken target does not hide the
other two, and `fail_on_unmatched_files: true` (`:147`) fails the publish step rather than
shipping a release with no binaries.

## Assets

| Target | Asset name | Archive |
|---|---|---|
| `x86_64-unknown-linux-gnu` | `cudamgr-x86_64-unknown-linux-gnu` | `.tar.gz` |
| `x86_64-unknown-linux-musl` | `cudamgr-x86_64-unknown-linux-musl` | `.tar.gz` |
| `aarch64-unknown-linux-musl` | `cudamgr-aarch64-unknown-linux-musl` | `.tar.gz` |
| `x86_64-pc-windows-msvc` | `cudamgr-x86_64-pc-windows-msvc.exe` | `.zip` |

Names come from the matrix and the archive format is chosen by whether the name ends in
`.exe`. `SHA256SUMS` is generated in the publish job with `sha256sum cudamgr-*`, so it covers
the eight binaries and archives and not itself.

`SHA256SUMS.sig` is generated next, over the exact bytes of that file, and is the tenth
asset. From 0.7.0 on, both installers and `cudamgr update` refuse a release that has no
signature or one that does not verify, so a release whose signing step failed is not
shippable. The job checks the signature against `release-keys/cudamgr-release.pem` before
publishing, because a secret that is a different key would produce a release nobody can
install, and the first person to notice would be a user.

**What is inside an archive:** two members, `cudamgr` (`cudamgr.exe` on Windows) and
`LICENSE`. Not the asset name. `tar xzf cudamgr-x86_64-unknown-linux-musl.tar.gz` used to
leave a file called `cudamgr-x86_64-unknown-linux-musl`, which the user had to rename before
it was usable, and which is not the name `cargo-binstall` or a Homebrew formula looks for.
`LICENSE` is there because Apache-2.0 §4(a) requires a redistributor to pass the licence
along, and a bare binary archive does not carry it.

Measured for v0.1.1 on 2026-12-19 (`docs/audits/release-v0.1.1.md` §2a), sizes shifted when
the CRT and archive changes landed, so treat these as an order of magnitude, not a baseline:
7 assets, `SHA256SUMS` 614 bytes over 6 lines; gnu binary 4,405,864 B, tarball 2,115,123 B; musl binary 4,612,104 B
(`static-pie`, stripped), tarball 2,235,197 B; Windows `.exe` 4,041,216 B, `.zip` 1,960,471 B.
GitHub's own per-asset digest matched the corresponding `SHA256SUMS` line byte for byte (§2c).

## How the installers find a version

`install.sh` resolves `/releases/latest` **by redirect**, not by API
(`install.sh:72-79`): it reads the `Location:` header and extracts the tag. If that yields
nothing, no `curl`, or a proxy that eats the header, it falls back to
`api.github.com/repos/cudamgr/cudamgr/releases/latest` (`:80-83`). The order matters:
the anonymous API allows 60 requests/hour/IP, which a launch-day NAT exhausts
(audit H2, fixed by this ordering).

`install.ps1` has no redirect fallback: it calls `Invoke-RestMethod` on the API
(`install.ps1:50-56`). Same 60/hour limit, no workaround. If a Windows user reports
"could not determine the latest release", this is the first thing to check.

Overrides, both scripts:

| Variable | Effect | Where |
|---|---|---|
| `CUDAMGR_VERSION` | pin a tag, e.g. `v0.1.1`; skips resolution | `install.sh:70`, `install.ps1:50` |
| `CUDAMGR_LIBC` | `musl` (default) or `gnu` on Linux; anything else fails | `install.sh:38-42` |
| `CUDAMGR_INSTALL_DIR` | destination directory | `install.sh:17`, `install.ps1:33-37` |
| `CUDAMGR_BASE_URL` | replace the download root, for a mirror or an air-gapped install. The checksum is still enforced through it. | `install.sh:96` |

Both scripts refuse to install without a checksum: `install.sh:100-115` fails when
`SHA256SUMS` cannot be fetched, has no line for the asset, or the digest differs; no
`sha256sum`/`shasum` is also a failure (`:107-109`). `install.ps1:68-84` does the same with
`Get-FileHash`.

## The documented one-liner serves install.sh from `main`

`curl .../main/install.sh | sh` is what the README tells people to run, so
**install.sh is live the moment it lands on `main`**, unlike the binary, it needs
no release and no tag. A breaking bug in it affects every new install immediately,
and reverting it takes another push to `main`.

That is the usual trade-off for shell installers and it is what users expect, but
two consequences are worth holding onto:

- Treat a change to `install.sh` as a release-level change, not a docs change. It
  gets the same scrutiny and the same run before it merges: `tests/install-sh/run.sh`
  executes its happy path and all three refusals against a local server.
- A release can be undone by tagging; an installer cannot. If one is ever broken
  on `main`, the fastest fix is a revert, not a discussion, and `CUDAMGR_VERSION`
  is the escape hatch for anyone pinned mid-flight.

## Published, not drafted

`release.yml:145` sets `draft: false`, and the comment above it says why. The v0.1.1 run
passed every job and produced correct assets, then sat as a draft: anonymous downloads
returned 404, `/releases/latest` still pointed at the broken v0.1.0, and the one-line
installer installed a binary that failed `install 11.8 --minimal` at component 2 of 6 with
`Copy: Permission denied` (`docs/audits/release-v0.1.1.md`, B1 and §4). A draft is
invisible to the only mechanism the README documents.

## The signing key

Three copies of one public key exist, and a test fails when they disagree:

| Copy | Path | Checked by |
|---|---|---|
| The binary | `PINNED_KEY_HEX` in `src/update/signature.rs` | `the_pinned_key_is_the_published_one`, which base64 decodes the PEM |
| The shell installer | `RELEASE_PUBKEY` in `install.sh` | `tests/install-sh/run.sh`, "install.sh pins the key" |
| The PowerShell installer | `$ReleasePublicKey` in `install.ps1` | the verifier is embedded between `# >>> ed25519` and `# <<< ed25519`; `tests/pwsh/run.sh` fails when that block differs from `tests/pwsh/ed25519.ps1`, which is the copy the RFC 8032 vectors run against |
| The repository | `release-keys/cudamgr-release.pem` | both of the above |

The private half is a GitHub Actions secret named `CUDAMGR_RELEASE_KEY`, and it exists in
exactly two places: that secret and the machine that generated it. It is not in the
repository, not in a release asset and not in a backup with a friendly name. Losing it means
rotating, which means shipping one release that trusts both keys, because a binary can only
verify releases signed by a key it already knows. `tests/update/run.sh` exercises that seam
with `CUDAMGR_TRUSTED_KEY`, which is also what a fleet that signs its own mirror would use.

`openssl` is the signer, not a bespoke tool: `pkeyutl -sign -rawin` over the sums file, which
is 64 bytes of ed25519. Verification is the same command with `-verify`, so a user can check
a release by hand without installing anything first.

## Post-release verification

The four commands that used to stand here were pasted and read by hand after
every release. They are now one command, `scripts/verify-release.sh [tag]`, which
runs the same checks in the same order and exits non-zero on the first failure.
It was written from those commands after 0.21.0, so 0.21.0 is the first release it
was run against rather than the first release audited only by it:

```console
$ ./scripts/verify-release.sh v0.21.0
release state                  published
asset set                      10 files, as expected
signature                      SHA256SUMS verifies against the release key
checksum                       cudamgr-x86_64-unknown-linux-gnu
checksum                       cudamgr-x86_64-unknown-linux-gnu.tar.gz
checksum                       cudamgr-x86_64-unknown-linux-musl
checksum                       cudamgr-x86_64-unknown-linux-musl.tar.gz
checksum                       cudamgr-aarch64-unknown-linux-musl
checksum                       cudamgr-aarch64-unknown-linux-musl.tar.gz
checksum                       cudamgr-x86_64-pc-windows-msvc.exe
checksum                       cudamgr-x86_64-pc-windows-msvc.zip
version                        cudamgr 0.21.0
doctor --json                  one envelope
list --json                    ok
install.sh                     resolves to v0.21.0

v0.21.0 passes every check: signed, checksummed, and the binary runs.
```

Checksums prove the bytes are the ones signed. They say nothing about whether
the thing starts, which is the failure a signature cannot see: 0.5.6 was signed
and would not launch on a machine without the VC++ redistributable. So the script
also runs the asset for this host and requires `--version` to name the tag, one
`doctor --json` envelope (two would mean a human line escaped onto stdout), and
`ok: true` from `list --json`. `install.sh` is checked only when the tag is the
newest release, because an older tag is correctly not what the installer serves.

### It has been seen to fail

A gate nobody has watched fail is a gate nobody knows works. Two paths are
deterministic and both are exercised in CI (`ci.yml`, job `installers`):

```console
# a signature this project did not make (CUDAMGR_SUMS_DIR is the fixture hook)
$ CUDAMGR_SUMS_DIR=/tmp/fake ./scripts/verify-release.sh v0.0.1
signature                      <invalid>  <-- the sums are not the ones this project signed
1 check(s) failed for v0.0.1.

# a tag that is not a tag
$ ./scripts/verify-release.sh not-a-tag
error: tag must look like v1.2.3, got: not-a-tag
```

CI also runs `bash -n` over `scripts/*.sh`, so a syntax error in any of them
fails a push rather than the one scheduled run that needed the script. The real
check runs weekly and on demand: `.github/workflows/verify-release.yml`, against
whatever `/releases/latest` points at.

One trap, from the first dispatch of that workflow. It failed with `could not
read the latest release tag` and no other line, which is what GitHub returns when
an unauthenticated request from a shared runner address hits a rate limit. The
script now reads the tag from the `/releases/latest` redirect, which needs no API
and is the same answer `install.sh` resolves, and takes the token when there is
one for the asset list and the draft state. It is not part of `CI` for the same reason
`windows-binary` is not: it verifies a release, releases are immutable, and a red
run there means a published release is wrong, which is worth a notification
rather than a blocked pull request.

### The part that is still manual

An install, because that is a 1 GB download and belongs in the first-run audit
rather than a nightly gate.

```sh
# Install from scratch, isolated from your real profile.
export HOME=/var/tmp/cm-verify/home XDG_DATA_HOME=/var/tmp/cm-verify/xdg-data
curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh
# Expect: "Downloading cudamgr v<tag> (x86_64-unknown-linux-musl)..."
#         "Verifying checksum..."
#         "Installed cudamgr v<tag> to /var/tmp/cm-verify/home/.local/bin/cudamgr"

cudamgr --version            # Expect: cudamgr <the version you just cut>
readelf -d ~/.local/bin/cudamgr | grep NEEDED   # Expect: nothing (musl build only)
cudamgr install 11.8 --minimal --dry-run        # Expect: "Download   71.3 MB across 6 components"  [measured]
cudamgr install 11.8 --minimal -y               # Expect: six "[n/6] Verifying and extracting" lines,
                                                # then "CUDA 11.8.0 installed successfully", exit 0  [measured]
```

Two caveats on the expected text. The installer on `main` defaults to the **musl** asset
(`install.sh:38-42`), so the parenthesised target says `unknown-linux-musl`; the recorded
v0.1.1 run printed `unknown-linux-gnu` because it predates that change
(`docs/audits/release-v0.1.1.md` §3a). And `readelf … | grep NEEDED` proving static
linkage only holds for the musl artifact, the gnu one is dynamically linked by design
(`CUDAMGR_LIBC=gnu`).

If the script fails at `release state` or `checksum`, stop: nothing downstream is
worth checking. If the install serves the *previous* version, the release was
published after `/releases/latest` was cached or it was drafted, re-run the script
before believing anything else.

## The two rules that bit us

1. **Publish, do not draft.** `install.sh` resolves `/releases/latest`; a draft leaves
   every installer on the previous build while the changelog says otherwise
   (`release.yml:141-145`).
2. **Serve the binary that runs.** Linux defaults to musl because the gnu build needs
   glibc 2.39 and `liblzma` (`install.sh:33-37`, audit B2). Check `readelf -d` on the
   artifact, not on the build machine.

See [platforms.md](platforms.md) for what is still unverified on Windows, and
[testing.md](testing.md) for reproducing an install without touching your profile.

## Release candidates

A release that breaks is discovered by users, unless the artifact is built before the
latest pointer moves. So there are two steps for anything that is not a one line fix:

```bash
# 1. Candidate: tag with -rc.N, and Cargo.toml must match exactly.
cargo set-version 0.6.17-rc.1     # or edit Cargo.toml
git commit -am "chore: 0.6.17-rc.1" && git tag v0.6.17-rc.1 && git push origin main v0.6.17-rc.1

# 2. Hold the artifact: nine assets on a prerelease, and /releases/latest is unchanged.
gh release view v0.6.17-rc.1 --json isPrerelease,assets

# 3. Final: same tree, version without the suffix.
```

`release.yml` sets `prerelease` from the tag name, and `install.sh` resolves
`/releases/latest`, which GitHub computes from stable releases only. That is the whole
mechanism: no branch, no second workflow, and a candidate can never be served to a user
who runs the installer.

The candidate is worth actually using before promoting it, because the things that break
are not the things CI checks: run `cudamgr install` with the release binary, `cudamgr
doctor`, and `eval "$(cudamgr env)"` in a fresh shell. That is what
`docs/audits/first-run.md` records, and it takes five minutes.

## The gate before anything is announced

When a release is going to be announced, four numbers have to agree: the tag the API calls
latest, the tag `install.sh` resolves by redirect, the newest `CHANGELOG.md` entry and the
crate version. `scripts/check-launch.sh` compares all four and fails on a mismatch, and on
a release with fewer than four assets.

It is not in CI because it would be red between releases, where `CHANGELOG.md` has an
`Unreleased` section and the API still points at the previous tag. It is for the end of a
release and the morning of an announcement. The failure it exists for has happened once:
`v0.1.1` was tagged, left as a draft, `install.sh` served `v0.1.0`, and the launch copy
promised a version whose `LICENSE` bug aborted the install.
