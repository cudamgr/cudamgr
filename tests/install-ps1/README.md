# install.ps1, executed without Windows

`install.ps1` is the only file in this repository that `cargo test` cannot reach,
and it is the only way a Windows user gets the binary. Until this test existed it had
never been run at all — the platform notes said so plainly, and a red dogfood job was
the nearest thing to a check.

It does not need Windows. PowerShell 7 runs on Linux (and ships on GitHub's
Ubuntu runners), so the script can be executed against the real release files
with only two things mocked: the network and the registry, neither of which
exists here.

```console
$ ./tests/install-ps1/run.sh
fixtures: cudamgr/cudamgr v0.5.7
corrupt asset          PASS
no SHA256SUMS          PASS
no entry for asset     PASS
control (real fixtures) PASS
    registry-calls: SetItemProperty:ExpandString:/tmp/cudamgr-install

install.ps1 behaves: installs what it can verify, refuses what it cannot.
```

## What is real and what is not

| Part | Real? |
|---|---|
| `install.ps1` under test | Yes — the working tree's copy, not a fixture |
| Release asset and `SHA256SUMS` | Yes — downloaded from the latest release |
| `Get-FileHash`, version resolution, `Move-Item`, PATH bookkeeping | Yes, executed |
| `Invoke-RestMethod` / `Invoke-WebRequest` | Mocked: serves the downloaded files |
| `HKCU:\Environment` | Mocked: reports `ExpandString`, records the write |

The harness defines functions with the cmdlets' names, which PowerShell resolves
before the cmdlets themselves, so the installer's code runs unmodified. Nothing
in `harness.ps1` reimplements the installer's logic — a harness that reimplements
what it tests proves only that the reimplementation agrees with itself.

## The three refusals

The checksum path is the reason this installer exists at all, so the failures are
tested, not just the success:

1. **Corrupt asset** — one byte flipped, hash no longer matches.
2. **No `SHA256SUMS`** — cannot fetch the file to verify against.
3. **No entry for the asset** — the sums file does not mention this binary.

Each must exit non-zero, print the reason, and leave the install directory empty.
The last part is the one that matters: a refusal that still dropped a binary
would be worse than no check.

A control case runs the untouched fixtures afterwards. Without it, three refusals
could equally be explained by a harness that never worked.

## Why the fixtures come from the latest release

Because that is what users get. This test also fails if a release is published
with a `SHA256SUMS` that does not match its own assets — which would break every
Windows install at once, and would be invisible from Linux otherwise. `run.sh`
checksums the published pair before testing anything else.

It means a repository with no published release cannot run this test. That is
acceptable: the installer downloads from releases, so there would be nothing to
test against.

`GITHUB_TOKEN` is used for the release lookup when set, because shared runner
addresses exhaust GitHub's unauthenticated rate limit and a flaky gate is worse
than none.
