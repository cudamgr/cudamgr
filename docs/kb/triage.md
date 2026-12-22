# Triage

How to read a bug report for this tool. The goal is to classify before reproducing: almost
every report lands in one of three buckets, the driver cannot run the toolkit, the install
did not extract, or the shell never activated it, and each bucket is visible in one command's
output. [platforms.md](platforms.md) covers the Windows-only confusions;
[shell-activation.md](shell-activation.md) covers precedence.

## Ask for this, in one message

```sh
cudamgr --version
cudamgr doctor            # add --verbose only if the summary raised a question
cudamgr current
cudamgr list
```

plus, pasted verbatim: (1) the **exact `install` line** and its complete output, including the
plan block (`Version`, `Location`, `Profile`, `Download`) and the first `error:` line; (2) the
**manifest version** from that block. `12.6.3`, not `12.6`, because the manifest is per-patch
(`redist.rs:127`); (3) the OS and, on Windows, the shell (`cmd.exe`, PowerShell 5.1/7, Git
Bash); (4) what they expected to work. `nvcc`, a link step, a program, or `torch.cuda`.

`cudamgr logs --lines 200` prints the end of `~/.cudamgr/logs/cudamgr.log`, which every
run appends to (`logging.rs`). `--path` prints the file name, for the case where the
attachment is easier than the paste. The file holds `warn` and above unless the user
ran the failing command with `RUST_LOG=debug`, so ask for that when the failure is
not explaining itself. It never reaches stdout, and it is capped at 2 MiB with one
rotation, so asking for it is safe on any machine.

## Reading `doctor`

`doctor` prints a summary unless `--verbose` asks for the whole report
(`commands.rs:418-424`) and exits 1 only when the status is `Incompatible` (`:436-443`);
`CompatibleWithWarnings`, `PrerequisitesMissing` and `Unknown` all exit 0 (`:432-453`). So
"doctor passes" is a weak statement, read the lines.

The driver line has three shapes (`commands.rs:490-526`):

- `Driver: ✅ NVIDIA 590.48, supports CUDA up to 13.1`, a hard ceiling from the table;
- `Driver: ✅ NVIDIA 620.85.02, supports CUDA 13.1 or newer, compatibility data from
  2026-02-21`, the driver is newer than the table, so the answer is a floor, not a ceiling
  (`:501-512`). The date is the table's (`data/compatibility.json`), not the user's;
- `Driver: ❌ Not detected`, nothing to reason about until that is fixed.

If the table looks stale, `doctor --update-registry` refreshes it and fails soft with a warning
(`commands.rs:393-410`).

## Reading `current` and `list`

`current` prints five lines (`commands.rs:1005-1027`) and there is no exit-code signal in them:

```
  Version   11.8.0
  Path      /home/u/.cudamgr/versions/11.8.0
  Selected  pinned by /home/u/proj/.cuda-version
  nvcc      present
  PATH      not active, run: eval "$(cudamgr env)"
```

`Selected` names the precedence source (`session.rs:83-89`): "specified on the command line",
"pinned by <file>", or "set by `cudamgr use`". `nvcc MISSING (reinstall with --force)`
(`commands.rs:1014`) means the install is broken, not the shell. On Windows the `PATH` line reads
the **registry** (`path.rs:181-194`): what a new terminal sees, not what the reporting shell has.

`list` shows registry entries, appending `[no nvcc - reinstall with --force]` when the binary is
absent (`commands.rs:1244-1255`), and then any toolkit it detected on the system that is not in
the registry (`:1263-1291`). A version the user "installed" appearing in the second group means
the registry write never happened.

## Classify, then reproduce

```
Does `cudamgr install` exit 0?
├─ no ──> read the first `error:` line
│         ├─ "No redist manifest found for CUDA …" / "HTTP 4xx-5xx"  → resolution (A)
│         ├─ "Checksum mismatch for …"                               → download   (B)
│         ├─ "Not enough free space at …"                            → disk ~3×   (C)
│         └─ "Refusing to extract …" / "Unpack tar entry" /
│            "Copy:" / "Replace …"                                   → extraction (D)
└─ yes ─> `cudamgr current` says `nvcc  present`?
          ├─ no ──> prefix is incomplete                                        (D)
          └─ yes ─> `cudamgr env` prints anything?
                    ├─ no ──> nothing resolvable: uninstalled pin, ambiguous
                    │         prefix                                          (E)
                    └─ yes ─> after `eval`, is `command -v nvcc` under
                              `~/.cudamgr/versions`, naming the right version?
                              ├─ no ──> activation or precedence               (E)
                              └─ yes ─> driver ceiling, profile, or the
                                        program itself                        (F)
```

A compiler error is a different shape of report, and the fastest way to classify one is
the tool itself:

```console
$ cudamgr explain "nvcc fatal   : Cannot find compiler 'cl.exe' in PATH"
  cause: nvcc found no host compiler to run, so nothing was compiled and the toolkit is not
         implicated.
  fix:   Install gcc or g++, or put the compiler you want on PATH.
```

It reads the same classification `verify` uses, so a pasted error and a real run cannot be
told different stories. `--file` and stdin are there for the shape a report usually
arrives in, and a message it does not recognise is quoted rather than diagnosed, which is
the honest answer and the one that tells you to ask for `cudamgr bugreport`.

| Class | Signature | Where it comes from |
|---|---|---|
| A resolution/network | fails before any `[1/6] Downloading` line; error names the candidates it tried | `redist.rs:388-394` |
| B download integrity | fails after a download, names expected and actual digest | `downloader.rs:228-246` |
| C disk | fails before downloading, quotes the shortfall | `commands.rs:663-683` |
| D extraction | fails mid-run with a file-operation phrase; the prefix is deleted by the guard; `list` never shows it | `install/mod.rs:566-571`, `:390-396`, `:499` |
| E activation | install succeeded, `nvcc` missing from `PATH` or the wrong version is active | `commands.rs:1001-1027`, `:966-972` |
| F not a bug (usually) | toolkit installs and `nvcc` runs, but code fails at run time | see below |

## The questions that separate A–F

1. **Did it fail before or after the first `Downloading` line?** Before → A or C. After → B, D.
2. **Was the version they asked for the version in the plan?** `12.6` resolving to `12.6.3` is
   correct (`redist.rs:106-120`); `12.6` resolving to `12.6.0` while `12.6.3` exists means the
   newer manifests failed to fetch and the error was buried, ask for the full output.
3. **Does the digest in the error match a re-run?** B is usually a proxy or a truncated transfer;
   a digest that mismatches reproducibly is not a flaky network.
4. **Is the version in `cudamgr list`?** If not, the install did not reach the registry write
   (`commands.rs:700-713`), treat it as D even if the user says it "finished".
5. **What does `nvcc --version` print, verbatim?** It names the release, which is the fastest way
   to catch a pin shadowing `use`.
6. **Which profile?** `--minimal` deliberately omits cuBLAS and friends (`redist.rs:200-223`), so
   "cuBLAS not found" after `--minimal` is a profile answer, not a broken install.
7. **On Windows, which shell ran the `eval` line?** `Shell::detect` returns PowerShell on
   Windows (`session.rs:42-45`), so a Git Bash user pastes PowerShell into bash. Audit W-06.
8. **Did they ever run `cudamgr doctor` on the machine that fails?** A driver ceiling is cheap to
   confirm and expensive to misdiagnose.

## Class F: the driver ceiling, and why `install` says nothing about it

`install` never checks the driver. `InstallationPlan.required_driver` is always `None`
(`install/mod.rs:87`) and `InstallHandler` has no driver branch, so a toolkit newer than the
driver installs cleanly and fails later at run time, usually as "CUDA driver version is
insufficient for the CUDA runtime version" or a forward-compatibility error from the app, not
from `cudamgr`.

Read it off `doctor`: if the `Driver:` line says "supports CUDA up to 12.4" and the installed
version is 12.6, that is the whole report, the fix is a newer driver or an older toolkit. Two
related non-bugs: a compute capability below what the toolkit supports (`commands.rs:480-482`),
and a compiler newer than the toolkit accepts, which `doctor` reports as a warning that names the
fix (`sudo apt-get install -y g++-13`, then `nvcc -ccbin g++-13`; `docs/audits/release-v0.1.1.md`
§3c has a GCC 16 example). Do not suggest `-allow-unsupported-compiler`: it fails inside
libstdc++ on `__bf16` instead, measured on GCC 14 and 15
([toolchain-compatibility.md](toolchain-compatibility.md)).

## Before you reproduce

Use [testing.md](testing.md)'s isolated `HOME` and `XDG_DATA_HOME`, and start with
`cudamgr install <version> --minimal --dry-run`: it exercises resolution, the profile and the
size arithmetic without downloading (`commands.rs:657-660`). For activation reports, use the
user's own shell, the emitted code differs per shell ([shell-activation.md](shell-activation.md)).

For a Windows report, cite the finding by ID from `docs/audits/windows.md` before believing
either side: nothing Windows-specific here has been verified by a run ([platforms.md](platforms.md)).
