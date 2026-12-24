//! The archives a finished install leaves beside the tree.
//!
//! `download <version>` writes every artifact into `downloads/<version>/`, and `install`
//! reads them from there instead of the network. Once the install is done those bytes are
//! redundant: the tree holds the unpacked toolkit and `nvcc` runs out of it. On a real
//! 12.6.3 toolkit they are about 3 GB, which is the largest thing `gc` can find and, until
//! now, could not see at all: `gc` walked `downloads/` for `.part` files and reported
//! "nothing to reclaim" about the finished archives sitting next to them.
//!
//! The question this module answers is not "is there a directory" but "may this go".
//! Only a tree that says it was installed, with a marker written by a completed run, makes
//! its archives redundant. No marker means the archives might be the only copy of that
//! download, and a download somebody waited an hour for is not debris.

use crate::install::marker::ToolkitMarker;
use std::path::{Path, PathBuf};

/// One version's finished archives under `downloads/`.
#[derive(Debug, Clone)]
pub struct ArchiveSet {
    /// The directory name, which is the full CUDA version.
    pub version: String,
    pub path: PathBuf,
    /// Bytes in the finished files, which is what reclaiming would free.
    pub bytes: u64,
    /// The finished files, in walk order.
    pub files: Vec<PathBuf>,
    /// Why these stay, when they are not reclaimable.
    pub kept: Option<String>,
}

impl ArchiveSet {
    /// Whether the archives of this set may be removed.
    pub fn is_reclaimable(&self) -> bool {
        self.kept.is_none()
    }
}

/// Every `downloads/<version>` directory holding at least one finished archive.
///
/// `trees` is the registry as `(version, install_path)` pairs. The decision is made from
/// the tree's own marker rather than from the registry, because a registry entry says a
/// version was installed and a marker says the install finished.
pub fn install_archives(
    downloads: &Path,
    trees: &[(String, PathBuf)],
    selected: Option<&str>,
) -> Vec<ArchiveSet> {
    let Ok(entries) = std::fs::read_dir(downloads) else {
        return Vec::new();
    };
    let mut sets = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_dir() {
            continue;
        }
        let path = entry.path();
        let version = entry.file_name().to_string_lossy().to_string();
        let mut files = Vec::new();
        let mut bytes = 0u64;
        let Ok(inner) = std::fs::read_dir(&path) else {
            continue;
        };
        for item in inner.filter_map(Result::ok) {
            let Ok(item_kind) = item.file_type() else {
                continue;
            };
            if !item_kind.is_file() {
                continue;
            }
            // A `.part` is a resume point, not an archive: it is handled by the partial
            // download path, which keeps it unless it is asked for by name.
            if item
                .path()
                .extension()
                .is_some_and(|extension| extension == "part")
            {
                continue;
            }
            let size = item.metadata().map(|metadata| metadata.len()).unwrap_or(0);
            bytes += size;
            files.push(item.path());
        }
        if files.is_empty() {
            continue;
        }
        files.sort();
        let kept = why_kept(&version, trees, selected);
        sets.push(ArchiveSet {
            version,
            path,
            bytes,
            files,
            kept,
        });
    }
    sets.sort_by(|left, right| left.version.cmp(&right.version));
    sets
}

/// Why a set stays, or `None` when it may go.
fn why_kept(version: &str, trees: &[(String, PathBuf)], selected: Option<&str>) -> Option<String> {
    // The toolkit in use comes first: when it breaks, `install <version> --force` rebuilds it
    // from this archive without a network, and that is the one recovery path a machine with
    // no connection has left. It is stated here rather than in `gc` so that `doctor`, which
    // sums the reclaimable bytes from this same walk, cannot print a different total for the
    // same machine.
    if selected == Some(version) {
        return Some(
            "this is the selected toolkit: reinstalling it with --force reads this archive \
             instead of the network"
                .to_string(),
        );
    }
    let Some((_, tree)) = trees.iter().find(|(name, _)| name == version) else {
        return Some(format!(
            "no {version} tree in the registry, so this is the only copy of that download"
        ));
    };
    if !tree.is_dir() {
        return Some(format!(
            "the {version} tree is gone, so a reinstall would read these instead of the network"
        ));
    }
    match ToolkitMarker::read(tree) {
        Some(_) => None,
        None => Some(format!(
            "the {version} tree records no completed install, so these are not redundant"
        )),
    }
}

/// Remove one set's finished archives, keeping any `.part` beside them.
///
/// Every file is checked to sit inside `downloads` before it is unlinked, comparing
/// resolved paths, so a symlinked entry cannot make this delete something outside the
/// tree. The directory is pruned when nothing is left in it, which keeps the next `gc`
/// from walking an empty version directory.
pub fn remove_archives(set: &ArchiveSet, downloads: &Path) -> Result<u64, String> {
    let root = std::fs::canonicalize(downloads)
        .map_err(|error| format!("{}: {}", downloads.display(), error))?;
    let mut freed = 0u64;
    for file in &set.files {
        let inside = file
            .parent()
            .map(std::fs::canonicalize)
            .is_some_and(|parent| {
                parent
                    .map(|parent| parent.starts_with(&root))
                    .unwrap_or(false)
            });
        if !inside {
            return Err(format!(
                "{} is not inside {}, refusing",
                file.display(),
                downloads.display()
            ));
        }
        let size = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
        std::fs::remove_file(file).map_err(|error| format!("{}: {}", file.display(), error))?;
        freed += size;
    }
    if std::fs::read_dir(&set.path)
        .map(|mut entries| entries.next().is_none())
        .unwrap_or(false)
    {
        let _ = std::fs::remove_dir(&set.path);
    }
    Ok(freed)
}
