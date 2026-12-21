# Governance

How this project decides things today, and what changes if it is ever donated to a
neutral foundation. It is short on purpose: a governance document that describes a
committee this project does not have is a fiction that makes the real process harder to
find.

## The short version

One maintainer, a machine readable ownership map, and tests as the contract. Anyone can
change anything if the checks pass and the reasoning is in the commit message.

## Who decides

| Question | Who answers | Where it is recorded |
| --- | --- | --- |
| What a change must not break | the test suite, enforced by CI | `tests/`, `docs/kb/invariants.md` |
| Who owns a file | `MAINTAINERS` | `F:` and `P:` entries, kept true by `tests/maintainers_test.rs` |
| What a release contains | the maintainer, in the changelog before the tag | `CHANGELOG.md`, one `**Objective:**` line per release |
| Whether a release is authentic | the signing key, checked by the binary and both installers | `release-keys/cudamgr-release.pem` |
| How a commit message is written | `scripts/check-commit-msg.sh`, run by a CI job | the kernel's rules, condensed |
| Whether a documented claim is still true | the page and the code, together | `docs/kb/`, guarded by `tests/kb_index_test.rs` and `tests/docs_commands_test.rs` |

There is no voting process, because there is one maintainer. Saying so is more useful
than describing a quorum that never meets.

## Adding a maintainer

A second maintainer is added when a person has landed changes across more than one area
of `MAINTAINERS`, reviewed at least one release's worth of changes, and can run the
release process including the signing key. The entry goes into `MAINTAINERS` with the
areas they own, and the commit that adds it says why. Committing to the project does not
require ownership; the map is about who answers when a subsystem breaks.

## How a disagreement is settled

1. **The tests decide what is a regression.** A change that fails a test is not merged
   because someone prefers it; the test and the page that explains it are changed
   together, in one commit, with the reason.
2. **A documented invariant is a promise.** `docs/kb/invariants.md` lists the properties
   this tool will not trade away, such as "a file at the final path is always complete"
   and "no production code runs a command through a shell". Changing one is a release
   with an objective, not a refactor.
3. **Evidence beats preference.** A claim about behaviour needs a command, a test or a
   measurement. `docs/kb/performance.md` marks the numbers that were not measured rather
   than filling them in, and the same rule applies to a bug report and to a review.

## Security

`SECURITY.md` is the policy, including what the signature does and does not prove. The
release signing key is held by the maintainer; a denial of service on that key is a
release outage, not a compromise of a user, because every published artifact is also
pinned by digest in the release notes and verified by the binary.

## If the project is donated

The maintainer is willing to donate the project to a neutral foundation so that no single
vendor or person owns the packaging layer for an entire hardware ecosystem. The terms
offered are in `docs/foundation-proposal.md`. The summary:

- **Licence stays Apache-2.0.** No relicensing as part of a donation.
- **The maintainer keeps a seat**, and the foundation may add maintainers under the rule
  above.
- **Trademark and release-signing responsibility move with the project**, including a
  documented key rotation, so that a neutral home is not a new single point of failure.
- **CI and hosting are what is asked for**, not funding for a rewrite.

Nothing in this section has happened yet. When it does, this file and `MAINTAINERS` change
in the same commit as the announcement, not after it.
