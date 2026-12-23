//! The landing page names the build that ships.
//!
//! The page said 0.46 while the crate said 0.50, and both drift in the same direction:
//! the labels are edited by hand at release time, and a release that forgets them makes
//! the site describe a build from two weeks ago. That is the sort of thing a reader
//! notices before the author does, and it was found here by reading the page rather than
//! by a check.
//!
//! So the rule becomes a test: the two version labels in `site/index.html` are the crate's
//! major and minor version. A release that bumps `Cargo.toml` and forgets the page fails
//! here, which is the same failure `tests/launch_status_test.rs` gives `LAUNCH.md`.

use std::path::Path;

/// `site/index.html`, the source the Pages repository is built from.
fn page() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("site/index.html");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The crate's `major.minor`, which is the grain the page uses.
fn crate_series() -> String {
    let version = env!("CARGO_PKG_VERSION");
    let mut parts = version.split('.');
    let major = parts.next().unwrap_or_default();
    let minor = parts.next().unwrap_or_default();
    format!("{major}.{minor}")
}

/// Every version the page claims to be about, from the two shapes it uses.
fn labelled_versions(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    // `<p class="meta"><span>0.53</span>` in the hero.
    let hero = "<p class=\"meta\"><span>";
    for (index, _) in text.match_indices(hero) {
        let rest = &text[index + hero.len()..];
        let end = rest.find('<').unwrap_or(rest.len());
        let value = rest[..end].trim();
        if !value.is_empty() && value.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            found.push(value.to_string());
        }
    }
    // `<span class="line">What 0.53</span>` in the limits heading.
    let what = "What ";
    for (index, _) in text.match_indices(what) {
        let rest = &text[index + what.len()..];
        let end = rest.find('<').unwrap_or(rest.len());
        let value = rest[..end].trim();
        if value.split('.').count() == 2
            && value.chars().all(|c| c.is_ascii_digit() || c == '.')
            && !value.is_empty()
        {
            found.push(value.to_string());
        }
    }
    found
}

#[test]
fn the_landing_page_names_the_series_that_ships() {
    let text = page();
    let series = crate_series();
    let labels = labelled_versions(&text);

    // The floor, so a rewritten page that drops both labels fails loudly instead of
    // passing by having nothing to check.
    assert!(
        labels.len() >= 2,
        "site/index.html has to name the build in the hero and in the limits heading, and \
         the labels this test knows were not found: {labels:?}"
    );
    for label in &labels {
        assert_eq!(
            label,
            &series,
            "site/index.html says {label} while the crate is {}: a release that bumps \
             Cargo.toml has to carry the page with it",
            env!("CARGO_PKG_VERSION")
        );
    }
}

/// The parser is the part that can lie, so it is fed a page that says something else.
#[test]
fn a_page_from_another_release_is_caught() {
    let stale = r#"
      <p class="meta"><span>0.46</span><span>Windows + Linux</span></p>
      <h2 id="limits-title"><span class="line">What 0.46</span> <span class="line">does not do yet</span></h2>
    "#;

    let labels = labelled_versions(stale);

    assert_eq!(labels, ["0.46", "0.46"], "{labels:?}");
    assert!(
        labels.iter().any(|label| label != &crate_series()),
        "the check has to be able to see a stale page, and this one is stale"
    );
}
