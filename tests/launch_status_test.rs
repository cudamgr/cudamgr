//! `LAUNCH.md` names the release the launch post will describe.
//!
//! It said `v0.4.0` for twenty-two releases, and it also said Linux aarch64 was
//! refused, which stopped being true the day the ARM build shipped. Nobody noticed
//! because nothing read the file: it is the one document meant to be pasted into a
//! launch day comment, so being wrong there is worse than being wrong anywhere else.
//! Twice the project caught a stale version in a document that a person had to
//! remember to update (`docs/audits/launch-readiness-2026-12-21.md`), which is why
//! `scripts/check-launch.sh` exists. That gate runs at launch time and needs the
//! network; this test runs on every push and needs nothing.
//!
//! The check is narrow on purpose. It reads the status heading and the release link
//! directly under it, and it requires both to name `CARGO_PKG_VERSION`. Judging the
//! prose would fail the first time someone improves a sentence.

use std::path::Path;

fn launch_md() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("LAUNCH.md");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

#[test]
fn the_status_heading_names_the_current_version() {
    let text = launch_md();
    let version = env!("CARGO_PKG_VERSION");

    let heading = text
        .lines()
        .find(|line| line.starts_with("## Release status:"))
        .unwrap_or_else(|| panic!("LAUNCH.md has no '## Release status:' heading"));

    assert!(
        heading.contains(&format!("v{version}")),
        "the heading names another build: {heading:?}, crate is {version}"
    );
}

#[test]
fn the_release_link_under_it_points_at_the_same_version() {
    let text = launch_md();
    let version = env!("CARGO_PKG_VERSION");
    let expected = format!("https://github.com/cudamgr/cudamgr/releases/tag/v{version}");

    assert!(
        text.contains(&expected),
        "LAUNCH.md never links {expected}, so it describes a release that is not this one"
    );
}

/// The claim that used to be false, kept as a test rather than a paragraph.
///
/// An aarch64 build has shipped since 0.15.0, and `install.sh` maps `aarch64` and
/// `arm64` to it. A launch document that says ARM is refused sends the whole Jetson
/// and Grace audience away at the door.
#[test]
fn the_launch_document_does_not_disown_the_arm_build() {
    let text = normalized(&launch_md());
    for wrong in [
        "aarch64 is refused",
        "arm is not supported",
        "no aarch64 build",
        // The paragraph that survived into 0.30.0 said this, because the source
        // wrapped it across a line break and the first version of this check
        // compared raw text. Any sentence with the same claim has to fail.
        "aarch64 is refused, because",
    ] {
        assert!(
            !text.contains(wrong),
            "LAUNCH.md still says {wrong:?} while the release ships aarch64 binaries"
        );
    }
}

/// Lowercased, with every run of whitespace collapsed to one space.
///
/// Markdown is wrapped by hand, so a claim can be split mid-sentence: the paragraph
/// that said aarch64 is refused sat in this file as two lines and the raw-text
/// comparison walked straight past it for fifteen releases. Comparing the paragraph
/// as a reader sees it is the only version of this check that can work.
fn normalized(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[test]
fn a_claim_split_across_a_line_break_is_still_found() {
    // The shape of the paragraph that was missed. If this stops failing, the check
    // above has quietly gone back to comparing raw text.
    let wrapped = "What is still true: **no macOS build** and **aarch64 is\nrefused**, because NVIDIA's redistributables are x86_64.\n";
    assert!(
        !wrapped.to_lowercase().contains("aarch64 is refused"),
        "the fixture has to reproduce the bug: raw text hides the claim"
    );
    assert!(
        normalized(wrapped).contains("aarch64 is refused"),
        "normalising has to expose the claim"
    );
}

/// The installer has to keep choosing the ARM build for an ARM host.
#[test]
fn install_sh_maps_the_arm_names_to_the_published_asset() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("install.sh");
    let installer =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    assert!(
        installer.contains("aarch64 | arm64)"),
        "install.sh no longer recognises an ARM host, while the release publishes \
         aarch64 binaries"
    );
}
