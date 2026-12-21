# Dependencies: what is allowed in the tree, and what to do when one goes bad

CudaMgr ships a binary that people install once and forget. A dependency is therefore a
promise we keep for years on someone else's behalf, and the interesting question is not
"does it compile" but "when this crate is abandoned, what happens to the binary in the
field". This page records the policy, the two advisories that have hit the tree, how each
was closed, and the order in which a new one gets triaged.

Every claim below is anchored to a command whose output is quoted, or to a file:line.

## The policy, as configured

`deny.toml` is the whole policy, and `cargo deny check` is the gate, run on every pull
request and before every release.

| Setting | Value | Why |
|---|---|---|
| `advisories.yanked` | `deny` | A yanked crate can be removed or replaced by its author. Silent existence in the tree is worse than a red build |
| `advisories.unmaintained` | `workspace` | Abandoned crates are the most common real risk here, not CVEs: nobody is left to fix a bug we cannot see |
| `bans.multiple-versions` | `warn` | Two copies of a crate are usually resolvable and always worth a look |
| `bans.wildcards` | `deny` | A `*` requirement makes a build unreproducible by construction |
| `sources.unknown-registry` | `deny` | crates.io only. A dependency that is not there cannot enter by accident |
| `sources.unknown-git` | `deny` | No git dependencies, so no dependency whose contents can change under a fixed version |
| `licenses.allow` | an explicit list | The binary is Apache-2.0 and stays redistributable. `CDLA-Permissive-2.0` is there for the Mozilla root list that `webpki-roots` carries as data |

The gate is only worth what its exemptions are worth, so every entry in
`advisories.ignore` has to name a reason and a direction of failure. As of 0.12.0 that
list holds one entry, down from two.

## Closed by removal: `chrono`, RUSTSEC-2026-0543

The advisory says chrono is unmaintained, all versions, no patched release to move to.
The exemption that used to sit in `deny.toml` argued it was only used to stamp install
timestamps and never parsed untrusted input, which was true and beside the point: an
unmaintained date library in a binary people keep installed is a future bug with nobody
to call.

0.12.0 removes the crate. `src/system/timestamp.rs` does the four things this project
actually needed: read the clock, keep the instant, render it in one fixed spelling, and
compare two of them. It is about 300 lines including tests, and the calendar arithmetic
is Howard Hinnant's `days_from_civil` pair, round tripped over four centuries in
`day_conversions_are_inverses_across_four_centuries`.

Two details are the reason it is a type and not a `String`:

- **Ordering.** `"2026-12-21T00:00:00Z"` sorts *after* `"2026-12-21T00:00:00.5Z"`,
  because `Z` is above `.`. Two installs a moment apart would list backwards. The type
  keeps numbers and renders text, so ordering follows the clock. The test
  `ordering_follows_the_clock_not_the_text` asserts both halves, including that the text
  really does sort wrongly.
- **The wire format is frozen.** Registry and record files hold RFC 3339 strings, written
  by chrono's serde support. The new type parses exactly those and renders nine digits of
  fraction always, so a file written by 0.11.1 and rewritten by 0.12.0 keeps the same
  bytes. Verified on a real registry, not by reading the code:

```
$ ./target/debug/cudamgr use 12.6.3 && ./target/debug/cudamgr use 11.8.0
$ head -8 ~/.cudamgr/registry.json
{
  "versions": [
    {
      "version": "11.8.0",
      "install_path": "/home/mohak/.cudamgr/versions/11.8.0",
      "is_active": true,
      "install_date": "2026-12-19T17:12:43.499014140Z",
```

The stamp above was written by the chrono build and is unchanged by the rewrite. A
timestamp that is not in the documented format is refused with the offending value quoted
in the message, rather than defaulted to the epoch, because a defaulted date is a wrong
date and a refused file is a bug report.

`grep -c 'name = "chrono"' Cargo.lock` returns 0, and `cargo deny check` passes with the
exemption deleted, which is the proof that the crate really left the tree rather than
merely stopped being called.

## Kept, with the failure direction written down: `curve25519-dalek`

RUSTSEC-2026-0620 concerns the AVX-512 backend, which is only compiled under
`--cfg curve25519_dalek_backend="unstable_avx512"`. This workspace sets no such cfg and
CI builds on stable, which the advisory names as the workaround. There is no fixed 4.x:
`ed25519-dalek` 2.2 pins `^4`.

The exemption stays, and the note in `deny.toml` names the direction of the worst case: a
valid signature under an attacker chosen key may appear *invalid*. That fails closed. The
binary would refuse a release, not accept a forged one.

## When a new advisory lands

In this order, because the first two decide whether the third is even a decision:

1. **Is the crate reachable?** `cargo tree -i <crate>`. If it is a build dependency of a
   build dependency and no line of it is in the binary, the triage is short and the note
   says so.
2. **Is the vulnerable path compiled?** Features, cfgs, and target. This is the step that
   turned the dalek advisory into a note instead of a rewrite.
3. **Can it be removed?** Removal beats an exemption, always, even when it is more work.
   chrono cost one release and it was the right trade. An exemption is a promise that
   nobody will ever need that crate to be maintained.
4. **If it stays, name the direction of failure.** "Fails closed" is acceptable. "Fails
   open" is not, and no comment makes it acceptable: remove the crate or drop the feature.
5. **Write it here.** An exemption whose reasoning lives only in a `deny.toml` comment is
   one `git log` away from looking arbitrary.

## What is deliberately not done

- **No `cargo audit` alongside `cargo deny`.** Same advisory database, less policy. One
  gate that covers advisories, licences, bans and sources is easier to keep honest than
  two that disagree.
- **No vendored dependency tree.** `Cargo.lock` is committed, which plus `--locked` in
  every build command gives a reproducible resolve without a second copy of the world in
  the repository.
- **No automatic `cargo update` bot.** A dependency bump is a change to what runs on
  someone's machine, and it gets a commit message, a changelog line and a CI run like
  anything else.
