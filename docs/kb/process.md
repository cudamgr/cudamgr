# How this project is run, borrowed from the kernel

The kernel is the largest software project anyone runs in public, so its process is
worth copying where the problem is the same. It is also a project with a mailing list
and 5,000 line patch series, so copying all of it would be cargo cult. This page says
what was taken, what was left, and why. Everything taken is cited to the document it
came from, so a disagreement can be checked rather than argued.

Source documents, read on 21 December 2026 from `torvalds/linux` at master:

- `Documentation/process/submitting-patches.rst`
- `Documentation/process/5.Posting.rst`
- `Documentation/process/6.Followthrough.rst`
- `Documentation/admin-guide/reporting-issues.rst`
- `MAINTAINERS`

## Taken: one file that answers "who owns this path"

The kernel's `MAINTAINERS` is about 31,000 lines and roughly 10,000 `F:` patterns.
Its job is narrow and it does it well: `scripts/get_maintainer.pl` takes a patch and
prints the people who should review it. Status vocabulary matters as much as the
names (`Supported`, `Maintained`, `Odd Fixes`, `Orphan`, `Obsolete`), because "there
is a maintainer" and "somebody will look at this soon" are different promises.

Here that is [`MAINTAINERS`](../../MAINTAINERS) plus
[`scripts/get-maintainer.sh`](../../scripts/get-maintainer.sh):

```bash
./scripts/get-maintainer.sh src/install/lock.rs
```

The letters are the same on purpose, so the kernel habit transfers. Two things differ:

- No `L:` entry, because there is no mailing list. Issues and pull requests are the
  channel.
- The map is checked by tests. `tests/maintainers_test.rs` walks `src/`, `tests/` and
  `scripts/`, and fails if a file belongs to no area, if a `P:` document does not
  exist, if an area has no maintainer or a status outside the vocabulary, or if a
  pattern uses a Windows separator. The kernel relies on reviewers noticing; a test
  is cheaper and runs before the merge.

The status honesty is the part worth keeping. Every area here says `Maintained` or
`Odd Fixes` rather than `Supported`, because "paid to look after it" is a real
commitment and claiming it would be the kind of small lie that makes the whole file
untrustworthy.

## Taken: the commit message has to argue for itself

`submitting-patches.rst` asks for four things in a fixed order, and each one has a
counterpart in how this repository writes commits:

| Kernel rule | Here |
| --- | --- |
| Describe the problem first, even for a one line fix | Every commit starts with what was wrong, not with the diff |
| Describe user visible impact | Name the command and the message the user saw |
| Quantify with numbers, and name the trade off | Measured sizes, timings, exit codes; the cost is stated too |
| Imperative mood, as if ordering the code | `fix(install): ...` rather than "fixed" or "fixes" |
| One logical change per patch | One commit per change, so `git revert` and `git bisect` stay useful |
| `Fixes:` with 12 characters of the sha and its subject | Same tag, same format, when a commit broke something |

That last one is worth spelling out because it is the difference between a fix and a
fix that can be backported. When a change repairs something an earlier commit broke:

```
Fixes: bc01517 ("fix(install): two installs of one version no longer share a .part file")
```

The kernel exempts these tags from its 75 column wrapping so scripts can parse them.
This repository does the same.

## Taken: a series has to be bisectable, and a report has to be one report

- *Each patch should yield a kernel which builds and runs properly* (`5.Posting.rst`).
  Here the equivalent is stricter in one way and looser in another: every commit
  passes `cargo fmt`, `clippy -D warnings` and `cargo test`, which CI enforces, so a
  bisect never lands on a commit that does not build. It is looser because a release
  is a tag, not a tree, so a broken `main` costs a patch release rather than a
  distribution rebuild.
- *Only combine issues in one report if they are very strongly related*
  (`reporting-issues.rst`). Two bugs in one issue get fixed one at a time and closed
  twice, which loses the second fix. Issues here are one problem each.

## Not taken, and why

- **Email patch flow, `git send-email`, `b4`, patchwork.** These exist because the
  kernel has no forge. This project has one, with review threads, CI on every push and
  a merge button. Rebuilding that on email would add work without removing any.
- **`Signed-off-by` chain.** It is a certificate that the contributor has the right to
  submit the code under the project licence, and it exists because the kernel takes
  patches from thousands of people through mail with no account. GitHub's terms and
  the pull request record cover that here, and a trailer nobody can verify is worse
  than no trailer.
- **Coding style rules of the kernel.** `rustfmt` decides formatting, and the parts
  rustfmt cannot decide are in `CONTRIBUTING.md`.
- **Stable tree backports.** The kernel supports old kernels for years because
  distributions depend on them. A CLI is a single binary a user replaces, so a fix
  ships forward, and `install.sh` pins nothing.
- **Revert culture as a first resort.** The kernel reverts fast because a broken
  kernel costs millions of machines. Here the equivalent rule is that a release that
  breaks a documented command gets a patch release within the hour, which is cheaper
  than a revert plus a rebuild of the release artefacts.

## What a change looks like end to end

1. Open an issue with the output of `cudamgr doctor --json` and `cudamgr --version`.
   One problem per issue.
2. `./scripts/get-maintainer.sh <files you expect to touch>` names the area and the
   document to read first.
3. One commit per logical change, message in the order above, `Fixes:` when
   applicable.
4. Update the knowledge base page for the area. A fix that teaches something the next
   person needs is not finished until it is written down, and
   [README.md](README.md) explains why that rule exists here.
5. The release notes say what a user will notice, which is the same question the
   commit message answered.

## The one rule that is ours

Twice on 21 December a bug arrived through a different file than the one before it,
and once more through a command nobody thought of as a writer. So: when a fix closes
one instance of a class of bug, the same turn names the other instances and either
closes them or says why not. That is not in the kernel documents. It is what this
repository needed.
