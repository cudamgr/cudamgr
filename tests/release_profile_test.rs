//! The shipped profile is part of the program.
//!
//! `[profile.release] panic = "abort"` silently disables `catch_unwind`, and `main` uses
//! it to turn a closed pipe into exit 141 after `InstallGuard` has cleaned up. Under
//! abort there is nothing to catch: the panic goes straight to `SIGABRT` and the process
//! dies with 134.
//!
//! That is not hypothetical. 0.13.6 shipped exactly that: `src/cli/pipe.rs` silenced the
//! message and `tests/broken_pipe_test.rs` asserted 141, both against the debug binary,
//! while the release binary aborted. Every test was green; the artifact was broken. The
//! guard is `cargo test` reading the manifest, plus the smoke step in
//! `.github/workflows/release.yml` that runs `doctor | head -1` on the built binary and
//! insists on 141.

/// The settings in `[profile.release]`, up to the next table header, with comments
/// removed.
///
/// The comment in that table names the setting this test forbids, because a reader has
/// to know why it is not there. Matching raw text would find the explanation and fail on
/// the documentation, which is the wrong direction for a guard to be wrong in.
fn release_profile() -> String {
    let manifest = std::fs::read_to_string("Cargo.toml").expect("Cargo.toml is in the repo root");
    let after_header = manifest
        .split("[profile.release]")
        .nth(1)
        .expect("Cargo.toml has a [profile.release] table");
    let end = after_header.find("\n[").unwrap_or(after_header.len());
    after_header[..end]
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_release_profile_unwinds_so_a_closed_pipe_can_exit_141() {
    let profile = release_profile();
    assert!(
        !profile.contains("panic = \"abort\""),
        "panic = \"abort\" in [profile.release] makes catch_unwind a no-op, so the \
         broken-pipe exit code becomes SIGABRT in the artifact while the debug-profile \
         tests stay green. That is what 0.13.6 shipped. Profile:\n{profile}"
    );
}
