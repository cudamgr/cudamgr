# Security: what a bug becomes here, and how we answer a report

CudaMgr downloads gigabytes from the network, extracts archives with paths chosen by
whoever built them, deletes directories, and prints shell code that users `eval`. Each
of those is a place where an ordinary bug is a compromise, so this page records what
the boundary actually is, what we have already got wrong, and how a report is answered
without either dismissing it or paying for an opinion.

Every claim below is anchored to a commit, a test, or a command whose output is
quoted.

## The threat model, in plain terms

The attacker we defend against is not a local user with write access to your home
directory. That attacker can write `registry.json` directly and no filter can stop
them, because the filter is in the same file they can edit. What we control is what
we *do* with bytes we did not author:

| Untrusted bytes | Where they come from | What we must not do |
|---|---|---|
| Archive member paths | an NVIDIA redist archive, or a mirror of one | write outside the install tree: `..`, absolute paths, symlinks |
| `version` and `install_path` in `registry.json` | a corrupted file, an old release, or an attacker | delete outside the tree, appear in an `eval`-ed script unescaped |
| Environment (`HOME`, `XDG_DATA_HOME`, `PATH`, proxy variables) | the caller, a CI runner, a wrapper script | let a control character change the meaning of printed shell code |
| HTTP responses | a proxy, a hijacked DNS answer | skip the digest, or follow a redirect that leaves HTTPS |
| `nvcc`, `gcc`, `vspwhere`, `lspci` output | the host | be parsed in a way that turns a version string into a path |

The registry filter exists because a corrupted file and a hostile file are
indistinguishable, and the corrupted case is the common one. `docs/kb/invariants.md`
carries the same rules in the shorter form.

## We do not hand a command line to a shell

This is the one rule that turns a whole class of report into a yes or no. Arguments go
to `Command::new(...)` as separate `arg`s, so no shell parses them, so nothing needs
escaping.

Measured on 2026-12-21 on the `0.6.18` tree:

```
$ grep -rn "Command::new(" --include=*.rs src/ | wc -l
19
```

19 call sites, and only three name a shell, each checked by hand and by the guard:

| Site | Why it is a shell | Shipped? |
|---|---|---|
| `src/system/distro.rs:265` | `cmd /C ver`: `ver` is a CMD built-in with no standalone binary. The argument is the literal `ver`, so nothing is interpolated | yes |
| `src/config/session.rs:966` | A unit test sourcing a rendered activation script under `sh`, to prove it survives `set -e` and `pipefail` | no, `mod tests` |
| `src/cli/tests.rs:475` | `bash -n <file>`: a unit test syntax-checking a generated completion script. Not `-c`, and the path is a separate argument | no, test module |

The only `.arg("-c")` under `src/` is `session.rs:967`, on the second row. In other
words, no shipped code passes a string to a shell: the one shell it starts takes a
constant.

`tests/no_shell_test.rs` enforces this. It walks every file under `src/`, tracks
whether a line is inside a `#[cfg(test)]` item rather than assuming test code is a
trailing block, and fails if production code names a shell or asks for a `-c` string.
The exemption list carries a reason per line, so one safe call cannot exempt a file.

The guard is tested by breaking it, not by trusting it. Injecting a shell call above
the test module of `src/system/gpu.rs` produces:

```
production code must not run a command through a shell: pass arguments to
Command::new instead, so no shell parses them:
system/gpu.rs:761: let _ = std::process::Command::new("bash").arg("-c").arg(format!("lspci {mode}"));
```

Two lines of history worth keeping: the first version of the guard cut the file at the
first `#[cfg(test)]` instead of tracking it, so a shell call appended below a test
module passed, and the mutation check that injected exactly that found it. The second
version compared Windows paths against a `/`-separated allowlist, which turned
`windows-latest` red for a day on the legitimate `cmd /C ver` exemption
(`windows_separators_normalise_to_the_allowlist_form` now holds that).

## What we have already got wrong

Both were found here, both were reproduced against the published binary before the
fix, and both are the same lesson: the containment check and the escaping check were
written against the honest case and tested only with it.

### 0.6.15, a registry entry could delete a directory outside the tree

`Path::starts_with` compares components, so `<root>/versions/../../VICTIM` passed a
containment test while resolving somewhere else entirely. Fixed in `1d1a4ca`
(`fix(security): do not delete through a parent component`) in two places: the registry
filter drops an entry whose version is not digits and dots or whose path contains a
parent component, and `uninstall` re-checks before deleting, so a bad entry that gets
past the filter still cannot delete.

### 0.6.16, a newline in a path ran commands from `env`

The printed activation script begins with a comment carrying the toolkit path, and a
comment ends at the newline. A path of `/tmp/evil\nid > /tmp/PWNED\n#` therefore put
`id > /tmp/PWNED` on a line of its own in the script that the README tells users to
`eval`.

Reproduced against the published `0.6.14`: sourcing `cudamgr env` output wrote the
output of `id` to a file. Reachable through `HOME` and through `install_path` in
`registry.json`.

Fixed in `847ba28` (`fix(security): a newline in a path ran commands from \`env\``) in
three places: control characters in the comment are replaced, the registry rejects any
control character in an install path, and the executable path in the shell hook is
quoted instead of being pasted bare into `$( )`, which also fixed a directory with a
space and a directory containing `$(`.

`tests/env-safety/run.sh` holds it: five hostile paths (newline, `$( )`, backticks,
semicolon, quote break) rendered into a script, sourced by a real `sh`, with a marker
file that proves whether anything ran. It fails on `0.6.14` and passes on `0.6.16`, and
CI runs it.

## Deliberately not done

- **An HMAC over `registry.json`.** It stops nobody: the attacker who can write the
  file can write to the binary's key too. The filters are the boundary, and the
  filters are tested with hostile input.
- **Pinning a certificate, or refusing a proxy.** Users behind a TLS-inspecting proxy
  are the normal case in a corporate lab. `docs/kb/network.md` records the measured
  behaviour instead, and the fallback names the proxy in the error so a user can tell
  what happened.
- **Escaping by quoting.** Quoting is how 0.6.16 happened. The rule is separate
  arguments, or a value that never reaches a shell.

## How a report is answered

Inbox: GitHub private vulnerability reporting, or `security@cudamgr.dev`. The response
clock is in `SECURITY.md`: acknowledge in 72 hours, fix in 30 days for anything a
normal command can trigger.

A report is actionable when it names a version, a platform, the command, and what the
attacker controls. Without the last part it is usually a code pattern rather than a
bug, and the difference matters: a pattern in test code that never ships is a false
positive, and saying so with a test is better than saying so with an opinion.

The protocol, in order:

1. Reproduce against the **published** binary, not the working tree. A tree that has
   been rebuilt locally has already lost the evidence.
2. If it reproduces, fix, add the hostile input to `tests/env-safety/run.sh` or
   `tests/adversarial.rs`, and ship a patch release with a `### Security` entry.
3. If it does not, answer with the reproduction attempt and the guard that now covers
   it, and add the case to the guard so the answer stays true.
4. Either way, add what was learned to this page. A report that changes nothing still
   costs someone their afternoon, and the next reader should inherit the receipt.

### Worked example: a paid audit offer that was a false positive

An email in December 2026 flagged `src/config/session.rs` at line 950 as
`format!()` handed to `sh -c`, and offered a 24 hour audit for $2,000. What was there:
that line is inside `mod tests`, the string interpolates a path this process just
created under `std::env::temp_dir()`, and it is not compiled into the shipped binary.

Measured on 2026-12-22, rather than asserted, `grep -rn 'Command::new("' --include=*.rs
src/` filtered to shells finds four:

```
src/cli/tests.rs:486:      Command::new("bash")    inside a test module
src/config/session.rs:862: Command::new("pwsh")    inside a test module
src/config/session.rs:1067 Command::new("bash")    inside a test module
src/system/distro.rs:265:  Command::new("cmd")     production, allowlisted
```

The first three are there because the only way to test that a generated shell script
parses is to hand it to a real shell. The fourth is `cmd /C ver`, where `ver` is a cmd
built-in with no standalone binary and the arguments are a fixed literal. It is the one
entry in `ALLOWED_LINES` in `tests/no_shell_test.rs`, with that reason attached.

The reply did not argue. It named the line, the module it sits in, and
`tests/no_shell_test.rs`, which is the standing answer to that class of report and was
added because of this email. That is the useful outcome of a false positive: a guard
that runs on every `cargo test`, instead of a paragraph a reviewer has to trust.

The lesson is not that the report was wrong. It is that until that day, nothing stopped
the same pattern from landing one file over, in code that *does* ship.

## Who signed this

The checksum was never an authenticity check and the docs used to imply otherwise. It
proves a file arrived whole; it does not prove who wrote it, because `SHA256SUMS` sits
beside the binary and anyone who can serve one can serve both. For a tool that downloads
and runs a compiler, that gap is the one worth closing first.

Every release from 0.7.0 carries `SHA256SUMS.sig`, a detached ed25519 signature over the
exact bytes of `SHA256SUMS`. The public key is compiled into the binary
(`src/update/signature.rs`), embedded in `install.sh` and `install.ps1`, and published at
`release-keys/cudamgr-release.pem`. `tests/release_objective_test.rs` cannot catch a key
typo, so two tests do: the Rust test decodes the PEM and compares it with the constant, and
`tests/install-sh/run.sh` compares the PEM with the text embedded in the installer.

What it does not cover:

- **A binary that is already replaced.** The trust root ships inside the programme, so
  whoever can replace the binary you run does not need to forge anything. The signature
  protects the _next_ download, which is the one that has not happened yet.
- **Nothing on Windows, as of 0.7.1.** `install.ps1` used to check the signature only when
  it found `openssl` on `PATH`, which meant a clean Windows machine, the one that needs a
  one line install most, got a warning instead of a check. It now carries an ed25519
  verifier written in PowerShell over `System.Numerics.BigInteger` and .NET's SHA-512.
  `tests/pwsh/ed25519-test.ps1` checks it against RFC 8032 vectors, a changed message, a
  changed signature, a foreign key, a scalar past the group order, an off curve key, and the
  published PEM, and `tests/pwsh/run.sh` fails when the copy inside `install.ps1` drifts from
  the copy those tests exercise.
- **A mirror that signs with its own key.** That is a supported deployment, not a hole:
  `CUDAMGR_TRUSTED_KEY` (binary) and `CUDAMGR_RELEASE_PUBKEY` (installers) say who you
  trust. Setting them is a decision about the publisher, so they are documented rather than
  advertised.
- **The NVIDIA toolchain itself.** Everything below this line is verified against the
  digests NVIDIA publishes in its redist manifests, which is a different chain of trust and
  the strongest one available: their manifest, their bytes, and no cudamgr key in the
  middle.
