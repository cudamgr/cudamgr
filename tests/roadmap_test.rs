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

/// A planned row's proof has to be work that has not been done.
///
/// Two rows sat in Planned on 23 December describing work that had already shipped: a
/// resumable download (0.3.0) and the driver ceiling in the bug report (0.37.0). The plan is a
/// public promise, and a promise about the past is the one kind of staleness a reader cannot
/// forgive, so there is a check now.
///
/// This is only half of one, and the limit is worth stating: it catches a row whose cited
/// proof already exists, which is what a row written from memory about finished work looks
/// like when it cites the test that finished it. It cannot catch a row whose capability
/// shipped without the named proof, so the rule in `ROADMAP.md` (grep the changelog before
/// writing a row) stays the first line and this is the second.
#[test]
fn a_planned_row_cites_a_proof_that_does_not_exist_yet() {
    let text = roadmap();
    let planned = section(&text, "## Planned");
    let mut checked = 0;

    for line in planned.lines() {
        if !line.starts_with('|') || line.starts_with("|---") || line.starts_with("| Version") {
            continue;
        }
        let cells: Vec<&str> = line.split('|').map(|cell| cell.trim()).collect();
        let evidence = cells.get(3).copied().unwrap_or_default();
        let cited: Vec<&str> = evidence
            .split('`')
            .skip(1)
            .step_by(2)
            .filter(|token| token.contains("_test") || token.contains("tests/"))
            .collect();
        assert!(
            !cited.is_empty(),
            "a planned row has to name the test that will prove it, in backticks: {line}"
        );
        assert!(
            cited.iter().any(|token| !exists_in_the_tree(token)),
            "every proof this row cites already exists, which is a plan for work that is \
             done:\n  {line}\n  cited: {cited:?}"
        );
        checked += 1;
    }

    assert!(checked > 0, "the Planned table has no rows to check");
}

/// Whether a cited proof already appears in `tests/` or `src/`, by file name or by name.
fn exists_in_the_tree(token: &str) -> bool {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let needle = token.rsplit('/').next().unwrap_or(token);
    for dir in ["tests", "src"] {
        let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.file_name().is_some_and(|name| name == needle) {
                return true;
            }
            // A test *name* lives inside a file, so the file's text is the index.
            if path.is_file() {
                if let Ok(contents) = std::fs::read_to_string(&path) {
                    if contents.contains(needle) {
                        return true;
                    }
                }
            }
        }
    }
    false
}
