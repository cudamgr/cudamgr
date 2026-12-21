//! Guards for the knowledge base index.
//!
//! `docs/kb/README.md` is the only door into the KB, and it says every page is listed
//! there. Twice it was not: `network.md` landed without a row, and `security.md` was
//! written before anyone noticed it was unreachable. A page nobody links to is a page
//! nobody reads, which makes the writing pointless.
//!
//! The check is deliberately dumb: every `.md` under `docs/kb/` except the index has to
//! appear as a link target in the index. It does not check that the description is
//! good, because a test that tries to judge prose gets deleted the first time it is
//! wrong.

use std::path::{Path, PathBuf};

fn kb_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("docs")
        .join("kb")
}

fn pages(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "md"))
        .filter(|path| path.file_name().is_some_and(|name| name != "README.md"))
        .collect();
    out.sort();
    out
}

#[test]
fn every_kb_page_is_linked_from_the_index() {
    let dir = kb_dir();
    let index = std::fs::read_to_string(dir.join("README.md")).expect("read the KB index");
    let pages = pages(&dir);
    assert!(
        pages.len() > 10,
        "expected the KB to have pages, found {}",
        pages.len()
    );

    let unlinked: Vec<String> = pages
        .iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_string_lossy().to_string();
            // The index links `name.md` relatively, which is how GitHub resolves it and
            // how a reader clicks it.
            if index.contains(&format!("({name})")) {
                None
            } else {
                Some(name)
            }
        })
        .collect();

    assert!(
        unlinked.is_empty(),
        "these pages exist but the index never links them, so nothing leads to them: {}",
        unlinked.join(", ")
    );
}

#[test]
fn the_index_does_not_link_a_page_that_is_gone() {
    // The other direction: a renamed or deleted page leaves a dead link, and a dead
    // link in the index is what a reader hits first.
    let dir = kb_dir();
    let index = std::fs::read_to_string(dir.join("README.md")).expect("read the KB index");
    let mut missing: Vec<String> = Vec::new();
    for (offset, _) in index.match_indices("](") {
        let rest = &index[offset + 2..];
        let Some(end) = rest.find(')') else { continue };
        let target = rest[..end].trim();
        if target.starts_with("http") || target.contains("..") || !target.ends_with(".md") {
            continue;
        }
        if !dir.join(target).is_file() {
            missing.push(target.to_string());
        }
    }
    assert!(
        missing.is_empty(),
        "the KB index links pages that do not exist: {}",
        missing.join(", ")
    );
}
