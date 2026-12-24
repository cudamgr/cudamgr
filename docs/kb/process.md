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
5. The changelog entry opens with the objective of the release, and the same text
   becomes the release page. Details below the sentence, never instead of it.

## The one rule that is ours

Twice on 21 December a bug arrived through a different file than the one before it,
and once more through a command nobody thought of as a writer. So: when a fix closes
one instance of a class of bug, the same turn names the other instances and either
closes them or says why not. That is not in the kernel documents. It is what this
repository needed.

A second one, small enough to be checked by a machine: one house style for what the binary
prints. No em dash and no en dash, because the same sentence is read in a terminal, pasted
into a bug report, written to a CI log and rendered on the site, and only three of those
four display it the same way. `tests/output_style_test.rs` runs the text commands against a
sandbox and fails on either character, which is what a rule nobody checks looks like once it
is a test.

## How the kernel actually keeps 30 million lines moving

Numbers below were counted on 21 December 2026 from `torvalds/linux` at master, or
quoted from the document named. The mechanism is six things, and none of them is
"Linus reads everything".

### 1. One person merges, thousands decide

Exactly one person can merge into mainline. In the 2.6.38 cycle, of about 9,500
patches, 112 (roughly 1.3%) were chosen by Linus directly (`2.Process.rst`). The rest
arrived through a chain of trust: a driver maintainer merges into a subsystem tree,
a subsystem maintainer merges that into their tree, and Linus pulls the top of the
chain. The document says the chain rarely exceeds two or three links.

The map for that is `MAINTAINERS`, which is not prose: 31,068 lines, 3,408 sections,
10,226 `F:` patterns, 4,509 maintainer lines and 2,077 distinct addresses. It is
generated from nothing and checked by nothing except use, which is why it drifts, and
why the kernel still keeps it: a slightly stale map beats no map.

### 2. A rhythm everyone can plan around

- Merge window: about two weeks, merging at a rate approaching 1,000 changes per day
  (`2.Process.rst`). Feature code lands here or waits a cycle.
- Stabilisation: six to ten weeks of `-rc` releases where only fixes are welcome.
- Then a release, then stable backports for years on LTS lines.

The rhythm is the reason a missed patch is not a crisis: the answer is "next window",
which is a date, not a maybe.

### 3. A rehearsal tree, so the merge window is a formality

`linux-next` is assembled by a maintainer whose job is to run everyone's trees
together before Linus sees them. The document is blunt about the goal: it is "a
snapshot of what the mainline is expected to look like after the next merge window
closes", and everything merged in a window should have been in it beforehand. A
separate `-mm` tree carries the 5 to 10 percent of patches that have no subsystem home.

### 4. Machines for what people are bad at

Bots do the parts humans are worst at: build every configuration (`0-day`, kernel
test robot), fuzz the input surface (`syzbot`), check style mechanically
(`checkpatch`), and track regressions. `handling-regressions.rst` describes a bot
called regzbot that watches the regression list and parses commands like
`#regzbot introduced: v5.13..v5.14-rc1` out of mail, so a regression has an owner,
an age and a culprit rather than a memory.

### 5. Rules for the social parts, written down

`submitting-patches.rst`, `5.Posting.rst`, `6.Followthrough.rst`,
`management-style.rst`, the code of conduct and its interpretation. These exist
because the failure mode of a large project is not technical, it is a contributor who
does not know what is expected and a reviewer who does not know what to do with a
resentful reply. `6.Followthrough.rst` literally explains how to take criticism, which
no amount of CI can substitute for.

### 6. A regression is the one unforgivable bug

The first rule in `handling-regressions.rst` is "we don't cause regressions", and it
is enforced culturally and by tracking, not by hope. `stable-kernel-rules.rst` says a
candidate fix "or an equivalent fix must already exist in Linux mainline", which is how
backports stay honest: you cannot smuggle a change into a stable kernel that upstream
refused. `Fixes:` tags are what let the tooling notice a patch is a fix at all and pick
it for the right versions.

### What this repo has, and what it does not

| Kernel mechanism | Here |
| --- | --- |
| `MAINTAINERS` plus a lookup script | Yes: `MAINTAINERS`, `scripts/get-maintainer.sh`, and tests that fail when a file is unowned |
| Commit contract in a fixed order | Yes: `CONTRIBUTING.md` |
| Rhythm with a merge window | Partly: releases are tagged as work lands, with no windows |
| Rehearsal tree before the release | No. `main` is the rehearsal, and CI on every push is the only integration |
| Bots for builds and fuzzing | Partly: CI builds Linux, Windows and MUSL, plus CodeQL. No fuzz target, no `cargo-codspeed` style benchmark tracking |
| Regression tracking with a culprit | No. The `Fixes:` convention exists, but nothing parses it or ages a report |
| Rule that a fix must exist upstream before it is backported | Yes, because nothing is backported: a fix ships forward in the next tag |
| Stable lines with multi year support | No. Each release replaces the previous one |

The two gaps worth closing, in order: a fuzz target on the parsers this project reads
from the network and the disk (manifest JSON, `.cuda-version`, registry, shell hook
output), because that is where hostile input arrives; and a release candidate stage,
a `v0.6.15-rc.1` tag built and tested before the real tag, because a broken release is
currently discovered by users.

## How their documentation is designed

The README in `torvalds/linux` is 168 lines. It does four things and stops:

1. Says what the project is, in two sentences.
2. Quick start: four links (report a bug, get the kernel, build it, join the community).
3. **"Who Are You?"** A list of nine roles, from new developer to distribution
   maintainer to AI coding assistant, each pointing at the documents for that role.
4. Where to talk: lists, IRC, bugzilla, MAINTAINERS.

Everything else is in `Documentation/`, which is a Sphinx tree built from the source by
`make htmldocs` and published at `docs.kernel.org`. Two design choices there are worth
copying:

- `Documentation/index.rst` groups by **audience first** (working with the community,
  internal API manuals, development tools, user oriented docs, firmware, architecture),
  not by directory or by subsystem list. Someone who has never seen the tree can find
  their way in one click.
- It keeps an honest "Other documentation" section for things that do not fit or were
  never converted. Naming the untidy part is what stops the tidy parts from being
  quietly wrong.

The README also has a block aimed at LLM coding assistants, pointing them at
`Documentation/process/coding-assistants.rst` for licensing and attribution rules. A
project that expects to receive AI written patches says so at the front door instead of
arguing about it in reviews.

## How one person handles it: he does not, and the tools make that safe

Three mechanisms do the work that a central reviewer cannot:

- **Signed tags.** `Documentation/maintainer/pull-requests.rst` is explicit: "Linus will
  only accept pull requests based on a signed tag". The tag message has to say what is
  in the pull and **what testing was done**, and that text lands in the merge commit.
  So a merge decision is a decision about provenance and a claim of testing, not a
  review of 400 patches.
- **Bounded windows.** Features after `-rc1` are refused as a matter of policy, so the
  question "should this go in" is usually answered by the calendar rather than by
  judgement.
- **Decisions pushed down.** `management-style.rst` argues the manager's job is to
  **avoid** big decisions: make them small, make them reversible, and let the people
  who know the details decide. What is left for one person is the tie-break.

Where this repository lands: the third mechanism is the one to copy most carefully,
because there is exactly one person here. The reply to that is not to work more hours,
it is to make the repository answer questions without him, which is what `MAINTAINERS`,
`docs/kb/`, the issue templates and the tests are for.

## How their commit messages are written, measured

100 commits were sampled from `torvalds/linux` master on 21 December 2026 through the
GitHub API, and the message text was parsed rather than eyeballed.

| Measurement | Result |
| --- | --- |
| Merge commits | 48 of 100. Merges are half the history, not an exception |
| Median message length | 26 lines, 5 paragraphs |
| `Signed-off-by` | 99 of 100 |
| `Link:` | 50. Every bug fix links the report or the archive thread |
| `Fixes:` | 36, and **36 of 36** matched `Fixes: <sha> ("subject")` exactly |
| `Cc:` | 20 (mostly `Cc: stable@vger.kernel.org`) |
| `Reviewed-by`, `Reported-by`, `Acked-by` | 20, 10, 9. Social proof is recorded in the message |
| Blank line 2 | 99 of 100 |
| Subject ending in a period | 0 of 100 |
| Non-merge subjects over 72 characters | 7 of 52, so 72 is an aim and not a wall |
| Prose lines over 75 columns | 71 of 1908, mostly pasted output and tables |

The shape of a fix, from a real one in the sample:

1. What breaks, concretely, with the symptom: "Any early_ioremap() use after
   early_mm_init() then hangs the boot."
2. Why it went unnoticed, naming the commit that exposed it by sha and subject.
3. "Fix this by ..." in plain English, then the detail a reviewer needs.

That order is the whole trick. The reader learns whether they are affected before they
read the diff, and the commit that caused the problem is named so the fix can be
backported without guesswork.

### What this repository adopted

- `scripts/check-commit-msg.sh` checks the mechanical rules, with the same split the
  kernel uses: errors for breakage, warnings for polish. It was calibrated by running it
  over the 52 non-merge messages of that sample, and **all 52 pass**. The first attempt
  failed 10 of them, because it treated an over-long pasted compiler error and an ASCII
  table as prose. That is how a checker teaches people to ignore it, so the rules moved.
- `tests/commit-msg/run.sh` holds 10 cases, one per rule, each asserted to fail when it
  should. A checker nobody tests is a checker that quietly stops checking.
- `.githooks/commit-msg` runs it at commit time, so the fix is one keystroke away while
  the message is still being written. Enable it with `git config core.hooksPath .githooks`.
- A CI job runs the same script over the commits in the branch and prints warnings
  without failing on them.
- Run against this repository's own last 12 commits it reports **0 errors** and a pile of
  width warnings, because those messages wrap at about 85 columns. The rule is 75 from
  now on.
- Credit trailers must name a person or a bot with an account, and the checker refuses
  one that names an assistant. Kernel practice is why: every trailer is a claim that
  someone reviewed or tested the work, and the chain of trust is built out of those
  claims. Whole history audited on 21 December 2026, 166 commits, no such trailer.

## A release has to say what it is for

The repository had 41 changelog entries and no answer to the only question a stranger
asks on the releases tab: what can this build do that mine cannot. Entries began with
`### Fixed` and a list of things that were wrong, which reads as an apology rather than a
delivery, and the release page itself was GitHub's generated list of commit subjects. To
someone deciding whether to install a tool, `fix(lock): cuDNN and download take the
toolkit lock too` is a sentence about our internals, not about their afternoon.

Two rules, both mechanical because a rule that lives in a habit is a rule for the first
week only.

**Every entry opens with one sentence.** `**Objective:**` then what a user can now do that
they could not before. `tests/release_objective_test.rs` holds it: the line must exist for
every entry including `Unreleased`, come before any `### ` section, be at least 25
characters, start with a capital, end with a full stop, and contain none of `TBD`,
`TODO`, `misc`, `various`, `stuff`. Writing it takes a minute and it has already argued
one change out of a release, which is the point: if the sentence is hard to write, the
change is not ready.

Backfilling those 41 sentences was worth doing by hand rather than generating them,
because it asked the same question of every release: 0.6.7 shipped "fish stops duplicating
`PATH`", not "shell hook fixes". Where an entry was a test only, the sentence says so,
which is honest and tells a maintainer that the release was repair work.

**A patch names the defect it fixes.** Small numbered releases are for repairs and for
one thing landing on the install path. When the only commits between two tags are chores
or docs, they wait for the next release that has a sentence worth writing. Version
numbers are a promise about how much changed, and spending one on housekeeping is how a
project teaches people to stop reading the releases tab.

The second rule is enforced in `.github/workflows/release.yml`: the publish job runs
`scripts/release-notes.sh <tag>`, which prints the changelog entry for the tag, and
refuses to publish when it is empty or has no objective line. A candidate tag borrows the
`Unreleased` entry, because that is the text it is testing. `generate_release_notes: true`
is gone, deliberately: commit subjects are written for the person reviewing a diff, and
the release page is read by someone who will never open one.

## Following a log is a different command

`logs` answers "what already happened", which is the wrong question while an install is running.
`logs --follow` prints the tail and then every line appended after it. Four decisions are worth
keeping:

- **No signal handler.** `Ctrl-C` terminates the process the way it terminates `tail -f`; a
  follower that is being killed has nothing to flush. The loop's only real work is the file.
- **A replaced file is identified, not guessed from its size.** The writer renames the log at
  2 MiB and starts a new one, so whatever it wrote after the last poll is at the end of
  `cudamgr.log.1`. The loop reads that file from its offset, prints the partial tail as the end of
  that file, and then follows the new one from zero. Identity is device and inode on Unix, volume
  and file index on Windows: a follower that started on a nearly empty log holds a small offset,
  and a new file can pass that offset before the next poll, so size alone would skip its opening
  lines. The size check stays for a truncation, where the file is the same one.
- **An empty file is the normal fresh state.** The writer creates the log before it has anything
  to say, so the command says it is waiting for the first line rather than printing a heading with
  nothing under it.
- **A stream refuses `--json`.** Half an envelope plus a stream of lines is unreadable by any
  parser, so the combination is an error with the reason, not a half-print.

## Windows gives a recreated file the old one's creation time

The first version of the rotation check on Windows used `Metadata::creation_time()` as a file
identity, on the reasoning that a new file is created later than the one it replaced. The Windows
job failed with the new file read from the old offset, and the cause is file system tunnelling:
when a file is recreated at a path it recently occupied, NTFS hands the new file the creation time
(and short name) of the old one, so the two look identical for about fifteen seconds, which is
exactly the window a rotation happens in.

The rule: identity is device and inode on Unix, and `GetFileInformationByHandle`'s volume serial
number and file index on Windows. Both are exact. `creation_time` is a timestamp, not an identity.
