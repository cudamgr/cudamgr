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

## Commit messages

Conventional Commits style is appreciated (`feat:`, `fix:`, `docs:`, `test:`,
`refactor:`), but the important part is that the subject says what changed.
