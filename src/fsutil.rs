//! Small filesystem helpers shared across the crate.

use std::io::Write;
use std::path::{Path, PathBuf};

/// The path with the user's home replaced by `~`, for a line that has to stay short.
///
/// Only a path under home is shortened, and only at a component boundary: `Path::strip_prefix`
/// compares components, so `/home/someone-else` does not become `~-else`. A path with no home,
/// or one outside it, prints as it is.
pub fn tildify(path: &Path) -> String {
    let Some(home) = dirs::home_dir() else {
        return path.display().to_string();
    };
    if path == home {
        return "~".to_string();
    }
    match path.strip_prefix(&home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// Write `contents` to `path` atomically.
///
/// A version manager keeps its state in small JSON files. Truncating one in
/// place means a kill, a full disk, or a power loss can leave a half-written
/// file that fails to parse, and because every command loads that state, the
/// whole tool stops working until the user finds and deletes it by hand.
///
/// Writing to a sibling temporary file and renaming is atomic on POSIX and on
/// Windows (`MoveFileEx` with replace), so readers see either the old or the new
/// contents, never a partial write.
pub fn write_atomic(path: &Path, contents: &str) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;

    let tmp = temp_sibling(path);
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(contents.as_bytes())?;
        // Flush to the device before the rename so the rename cannot be
        // reordered ahead of the data.
        file.sync_all()?;
    }

    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// A unique temporary path next to `path`, so the rename stays on one filesystem.
fn temp_sibling(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "state".to_string());
    let unique = format!(
        ".{}.{}.tmp",
        name,
        std::process::id() as u64
            ^ std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0)
    );
    path.with_file_name(unique)
}

/// Move an unreadable state file aside so the tool can start again instead of
/// failing every command with a parse error.
pub fn quarantine(path: &Path) -> Option<PathBuf> {
    if !path.exists() {
        return None;
    }
    let quarantined = path.with_extension(format!(
        "{}.corrupt",
        path.extension()
            .map(|e| e.to_string_lossy().to_string())
            .unwrap_or_default()
    ));
    std::fs::rename(path, &quarantined).ok()?;
    Some(quarantined)
}

/// Bytes a tree occupies, without following symlinks out of it.
///
/// A link is counted as nothing: the target is either inside the tree, where the walk
/// already counted it, or outside, where it is not ours to reclaim. Both `gc` and `doctor`
/// ask this question about a toolkit directory, and they must answer it the same way, so
/// there is one copy of the walk.
pub fn tree_bytes(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0;
    for entry in entries.filter_map(|entry| entry.ok()) {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            total += tree_bytes(&entry.path());
        } else if let Ok(metadata) = entry.metadata() {
            total += metadata.len();
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cudamgr_fs_{}_{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn write_atomic_creates_parents_and_content() {
        let dir = temp_dir("nested");
        let path = dir.join("a/b/state.json");

        write_atomic(&path, "{\"ok\":true}").expect("write");

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"ok\":true}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_atomic_replaces_existing_content() {
        let dir = temp_dir("replace");
        let path = dir.join("state.json");
        std::fs::write(&path, "old contents that are longer").unwrap();

        write_atomic(&path, "new").expect("write");

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_atomic_leaves_no_temporary_files() {
        let dir = temp_dir("leftovers");
        let path = dir.join("state.json");

        write_atomic(&path, "data").expect("write");

        let entries: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries, vec!["state.json".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quarantine_moves_a_file_aside() {
        let dir = temp_dir("quarantine");
        let path = dir.join("registry.json");
        std::fs::write(&path, "{ not json").unwrap();

        let moved = quarantine(&path).expect("quarantined");

        assert!(!path.exists());
        assert!(moved.exists());
        assert!(moved.to_string_lossy().contains("corrupt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quarantine_is_a_no_op_when_missing() {
        let dir = temp_dir("quarantine_missing");
        assert!(quarantine(&dir.join("nope.json")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
