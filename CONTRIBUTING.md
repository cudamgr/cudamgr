# Contributing to CudaMgr

Thanks for helping. Bug reports, platform testing and documentation fixes are
as welcome as code.

## Before you start

For anything larger than a typo, open an issue first so we can agree on the
approach. That saves you from writing a patch we cannot merge.

By participating you agree to the [Code of Conduct](CODE_OF_CONDUCT.md). For
security issues please follow [SECURITY.md](SECURITY.md) instead of opening a
public issue.

## Workflow

```bash
git clone https://github.com/<you>/cudamgr
cd cudamgr
git checkout -b fix-installer-quoting   # include the issue number if there is one
```

## Checks (required)

CI runs exactly these, so run them before pushing:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo deny check
```

If Clippy flags something you believe is wrong, `#[allow(...)]` with a comment
explaining why is acceptable. Blanket allows at module or crate level are not.

## What a good change looks like

- **Tests for behaviour, not for construction.** `assert!(true)` and tests that
  only prove a struct can be created are rejected. If a test would still pass
  when the implementation is deleted, it is not a test.
- **Errors are actionable.** Say what failed and what the user can do about it.
  No `unwrap()` on anything reachable from user input, the filesystem, or the
  network.
- **Never claim success you did not verify.** If a command cannot change the
  user's environment (a child process cannot alter its parent shell), print the
  instructions instead of printing "done".
- **Anything that writes to disk is atomic or resumable.** Users will Ctrl-C a
  4 GB download.
- **New dependencies need a reason.** Prefer `std`; note the size and licence
  impact in the PR.

## Platform notes

- Windows-specific code is behind `#[cfg(windows)]` and must compile on both
  targets; run `cargo check --target x86_64-pc-windows-msvc` if you can.
- Anything touching archive extraction or PATH handling needs a test with a
  hostile input, not just the happy path.

## Who owns the file you are changing

`MAINTAINERS` maps every source path to an area, an owner and the document to read
before touching it:

```bash
./scripts/get-maintainer.sh src/install/lock.rs
```

That prints the area, the maintainer, the status and the `docs/kb/` page for it. A
file that matches no area fails a test, so the map cannot silently rot.

## Commit messages

Conventional Commits style is appreciated (`feat:`, `fix:`, `docs:`, `test:`,
`refactor:`), but the important part is the body, which follows the order the Linux
kernel asks for in `Documentation/process/submitting-patches.rst` because that order
survives review:

1. **The problem.** What was wrong, and how it was observed. A one line fix still
   needs this: if there is no problem worth describing, there is no fix.
2. **The impact on a user.** Name the command and the message they saw. "Two installs
   of one version, one exits 1 with `Rename ... No such file or directory`" is a bug
   report the commit answers; "the downloader was improved" is not.
3. **The evidence.** Numbers, exit codes, the test that fails without the change. If
   you claim a thing is faster or smaller, show the measurement, and say what it
   costs.
4. **What you did, in plain English,** then the detail a reviewer needs to check it.

Imperative mood in the subject: `fix(install): ...`, not "fixed" or "fixes". One
logical change per commit, so `git bisect` and `git revert` stay usable. Every commit
must leave `cargo fmt`, `clippy -D warnings` and `cargo test` passing.

The mechanical half of this is checked, so you find out before review rather than after.
Enable the hook once per clone:

```bash
git config core.hooksPath .githooks
```

`scripts/check-commit-msg.sh` then runs on every message, and CI runs it on the commits
in your branch. Errors are about breakage: a subject that ends with a period, a missing
blank second line, a malformed `Fixes:` tag, trailing whitespace, an empty message.
Warnings are about polish: a subject past 60 characters, prose wrapped past 75 columns,
or no body at all. Width is a warning rather than an error because the kernel's own
checkpatch treats it that way, and because a rule that rejected their commits would be
the wrong rule.

When a change repairs something an earlier commit broke, add the kernel's `Fixes:`
tag. It is what makes a fix backportable without reading the diff:

```
Fixes: bc01517 ("fix(install): two installs of one version no longer share a .part file")
```

At least 12 characters of the sha, the subject in quotes, and the tag on one line
without wrapping so scripts can parse it.

If the change teaches something the next person needs, update the `docs/kb/` page for
the area (step 3 of the workflow above names it). A fix is not finished until it is
written down where the next reader will look.

### Credit people

A `Co-Authored-By:` or `Signed-off-by:` trailer has to name a person, or a bot with an
account that a reader can look up. An assistant is neither: it cannot answer a question
about the change a year later, and a name in the contributor list that nobody is
accountable for is worse than no name at all. The checker rejects a credit trailer that
names one, and `git commit` tells you before the message leaves the editor.

If a tool helped, say so in the body, where it is context for a reviewer. The author
list is for whoever can be asked "why did you do it this way".
