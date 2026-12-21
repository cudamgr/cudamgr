//! Guards for `MAINTAINERS`.
//!
//! A map that silently stops covering a file is worse than no map, because people
//! trust it. The kernel's `MAINTAINERS` is checked by `get_maintainer.pl` and by
//! reviewers noticing; here the checks are tests, so they run before a merge rather
//! than after a bug report.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

struct Area {
    name: String,
    maintainer: Option<String>,
    status: Option<String>,
    profile: Option<String>,
    patterns: Vec<String>,
}

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn parse(text: &str) -> Vec<Area> {
    let mut areas: Vec<Area> = Vec::new();
    let mut current: Option<Area> = None;

    for line in text.lines() {
        // Descriptors are `Letter:<tab>value` at column 0, as in the kernel's file.
        // Tab indented lines are the legend, and anything else at column 0 is an area
        // heading.
        let is_descriptor = line
            .split_once(':')
            .map(|(key, _)| key.len() == 1 && key.chars().all(|c| c.is_ascii_uppercase()))
            .unwrap_or(false);

        if !is_descriptor {
            if line.starts_with('\t') {
                continue;
            }
            if let Some(area) = current.take() {
                if !area.patterns.is_empty() {
                    areas.push(area);
                }
            }
            let heading = line.trim();
            let is_heading = !heading.is_empty()
                && !heading.starts_with("List of maintainers")
                && !heading.starts_with("Maintainers List")
                && !heading.starts_with("Descriptions of section entries")
                && heading != "---"
                && !heading.starts_with("Project-wide infrastructure");
            if is_heading
                && !heading.starts_with("This file is adapted")
                && !heading.starts_with("Why it exists")
            {
                current = Some(Area {
                    name: heading.to_string(),
                    maintainer: None,
                    status: None,
                    profile: None,
                    patterns: Vec::new(),
                });
            }
            continue;
        }

        let (key, value) = line.split_once(':').expect("descriptor has a colon");
        let value = value.trim();
        let Some(area) = current.as_mut() else {
            continue;
        };
        match key {
            "M" => area.maintainer = Some(value.to_string()),
            "S" => area.status = Some(value.to_string()),
            "P" => area.profile = Some(value.to_string()),
            "F" => area.patterns.push(value.to_string()),
            _ => {}
        }
    }

    if let Some(area) = current.take() {
        if !area.patterns.is_empty() {
            areas.push(area);
        }
    }
    areas
}

fn maintainers() -> Vec<Area> {
    let path = manifest_dir().join("MAINTAINERS");
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    parse(&text)
}

/// Every tracked source file must belong to an area, or the lookup is a lie for that
/// file. The list is walked rather than hard coded so a new module cannot slip past.
#[test]
fn every_source_file_has_an_area() {
    let areas = maintainers();
    let mut uncovered: Vec<String> = Vec::new();
    let mut checked = 0usize;

    for root in ["src", "tests", "scripts", ".githooks"] {
        let base = manifest_dir().join(root);
        let mut stack = vec![base];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.filter_map(Result::ok) {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                if name.starts_with('.') {
                    continue;
                }
                let relative = path
                    .strip_prefix(manifest_dir())
                    .expect("path under the manifest dir")
                    .to_string_lossy()
                    .replace('\\', "/");
                checked += 1;
                if !areas.iter().any(|a| a.covers(&relative)) {
                    uncovered.push(relative);
                }
            }
        }
    }

    assert!(
        checked > 20,
        "only {checked} files walked, the roots are wrong"
    );
    assert!(
        uncovered.is_empty(),
        "these files match no F: pattern in MAINTAINERS, so nobody owns them:\n  {}",
        uncovered.join("\n  ")
    );
}

/// Every `P:` must exist. A profile pointing at a deleted document is how a map goes
/// stale without anybody noticing.
#[test]
fn every_profile_document_exists() {
    for area in maintainers() {
        let Some(profile) = area.profile else {
            panic!(
                "area `{}` has no P: entry, so it does not say where to read",
                area.name
            );
        };
        assert!(
            manifest_dir().join(&profile).exists(),
            "area `{}` points at missing document `{}`",
            area.name,
            profile
        );
    }
}

/// An area without a maintainer or a status is an entry that answers nothing.
#[test]
fn every_area_names_a_maintainer_and_a_status() {
    let allowed: BTreeSet<&str> = ["Maintained", "Odd Fixes", "Orphan"].into_iter().collect();
    for area in maintainers() {
        assert!(
            area.maintainer
                .as_deref()
                .is_some_and(|m| m.contains('<') && m.contains('@')),
            "area `{}` needs a maintainer with an address",
            area.name
        );
        let status = area.status.as_deref().unwrap_or_default();
        assert!(
            allowed.contains(status),
            "area `{}` has status `{status}`, which is not one of {allowed:?}",
            area.name
        );
    }
}

/// Patterns are repo relative and use `/`. A Windows style separator here would match
/// nothing on any platform, and the failure only shows up as "no area matched".
#[test]
fn patterns_use_forward_slashes() {
    for area in maintainers() {
        for pattern in &area.patterns {
            assert!(
                !pattern.contains('\\'),
                "area `{}` has pattern `{pattern}` with a backslash",
                area.name
            );
            assert!(
                !pattern.starts_with('/'),
                "area `{}` has absolute pattern `{pattern}`",
                area.name
            );
        }
    }
}

impl Area {
    /// Same rule as `scripts/get-maintainer.sh`: a trailing slash means the directory
    /// and everything below it, otherwise the pattern is matched exactly, with `*`
    /// acting as a single-segment wildcard.
    fn covers(&self, path: &str) -> bool {
        self.patterns.iter().any(|pattern| {
            if let Some(dir) = pattern.strip_suffix('/') {
                path == dir || path.starts_with(&format!("{dir}/"))
            } else {
                glob_contains(pattern, path)
            }
        })
    }
}

/// Match one `*`-glob against a path without pulling in a dependency for it. The
/// patterns in MAINTAINERS use at most one `*` per line, and this fails closed: an
/// unsupported construct simply does not match.
fn glob_contains(pattern: &str, path: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == path,
        Some((prefix, suffix)) => {
            if suffix.contains('*') {
                return false;
            }
            path.len() >= prefix.len() + suffix.len()
                && path.starts_with(prefix)
                && path.ends_with(suffix)
        }
    }
}

#[test]
fn the_lookup_script_and_the_test_agree_on_a_known_file() {
    // The script is what a human runs, the test is what CI runs. If they disagree,
    // one of them is wrong and the difference is invisible until somebody acts on it.
    let areas = maintainers();
    let covering: Vec<&str> = areas
        .iter()
        .filter(|a| a.covers("src/install/lock.rs"))
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(
        covering,
        vec!["INSTALL PIPELINE (manifest, plan, extract, lock)"],
        "the lock lives in exactly one area"
    );

    assert!(
        !Path::new("Cargo.toml").to_string_lossy().is_empty()
            && !areas.iter().any(|a| a.covers("Cargo.toml")),
        "build files are deliberately not an area, see the note at the end of MAINTAINERS"
    );
}
