//! The roadmap is a promise about what the next releases are, so it has to be held to
//! the crate version by something other than memory.
//!
//! Two failures are worth a test, and both happened to `LAUNCH.md` before
//! `tests/launch_status_test.rs` was written: a shipped release missing from the table a
//! reader is told is complete, and a "planned" row naming a version that already shipped.
//! The second is worse, because it makes the project look like it is doing work it has
//! not started.

use std::path::Path;

fn roadmap() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("ROADMAP.md");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// Everything between a heading and the next heading of the same or higher rank.
fn section<'a>(text: &'a str, heading: &str) -> &'a str {
    let start = text
        .find(heading)
        .unwrap_or_else(|| panic!("ROADMAP.md has no {heading:?} section"));
    let rest = &text[start + heading.len()..];
    let end = rest.find("\n## ").unwrap_or(rest.len());
    &rest[..end]
}

fn version_of(text: &str) -> Option<(u32, u32, u32)> {
    let (major, rest) = text.split_once('.')?;
    let (minor, patch) = rest.split_once('.')?;
    let patch = patch.trim_end_matches(|c: char| !c.is_ascii_digit());
    Some((
        major.trim().parse().ok()?,
        minor.parse().ok()?,
        patch.parse().ok()?,
    ))
}

/// The version in the first column of a markdown table row, when there is one.
fn row_version(line: &str) -> Option<(u32, u32, u32)> {
    let cell = line.strip_prefix('|')?.split('|').next()?.trim();
    version_of(cell)
}

#[test]
fn the_shipped_table_names_the_current_release() {
    let version = env!("CARGO_PKG_VERSION");
    let text = roadmap();
    let shipped = section(&text, "## Shipped");
    let found = shipped
        .lines()
        .filter_map(row_version)
        .any(|parsed| format!("{}.{}.{}", parsed.0, parsed.1, parsed.2) == version);
    assert!(
        found,
        "ROADMAP.md does not list {version} in its shipped table, so it describes a \
         project one release behind the crate"
    );
}

/// A planned row for a version at or below the crate is a stale plan: the release either
/// shipped (move the row up) or was dropped (delete it). Both are edits, not states.
#[test]
fn the_planned_table_names_only_versions_ahead_of_the_crate() {
    let current = version_of(env!("CARGO_PKG_VERSION")).expect("the crate version parses");
    let text = roadmap();
    let planned = section(&text, "## Planned");
    for line in planned.lines() {
        let Some(version) = row_version(line) else {
            continue;
        };
        assert!(
            version > current,
            "ROADMAP.md plans {}.{}.{} while the crate is {}.{}.{}: a planned release \
             that already shipped is the staleness this test exists for",
            version.0,
            version.1,
            version.2,
            current.0,
            current.1,
            current.2
        );
    }
}

/// Every row has to say how it would be checked. A plan without a way to check it is the
/// "plausible number" this project keeps replacing with a measured one.
#[test]
fn every_row_says_what_would_prove_it() {
    let text = roadmap();
    for heading in ["## Shipped", "## Planned"] {
        let body = section(&text, heading);
        let mut rows = 0;
        for line in body.lines() {
            if !line.starts_with('|') || line.starts_with("|---") || line.starts_with("| Version") {
                continue;
            }
            rows += 1;
            let cells: Vec<&str> = line.split('|').map(|cell| cell.trim()).collect();
            let evidence = cells.get(3).copied().unwrap_or_default();
            assert!(
                evidence.len() > 10,
                "a row in {heading} has no evidence column: {line}"
            );
        }
        assert!(rows > 0, "{heading} has no rows");
    }
}
