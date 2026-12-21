//! What an installed tree says about itself.
//!
//! Until now a version directory was just files: the registry knew the version and the
//! path, and nothing on disk recorded which profile produced it. That matters in two
//! situations. A user asks "was this the minimal or the full install", and `list` could
//! not answer. And a tree that has been half deleted, restored from a backup, or copied
//! by hand looks exactly like a good one.
//!
//! So a completed install writes `.cudamgr-toolkit.json` into the tree, last, after the
//! files are in place. Its absence is not an error: every tree installed before 0.6.17
//! lacks one, and refusing to work with those would be a worse bug than the one this
//! solves. It is a record, not a lock, and nothing is trusted from it that could be
//! checked another way.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Name of the file written into an installed toolkit.
pub const MARKER_FILE: &str = ".cudamgr-toolkit.json";

/// What a completed install records about itself.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolkitMarker {
    /// Bumped if the shape changes, so an old marker can be read without guessing.
    pub schema: u32,
    pub version: String,
    /// `minimal`, `toolkit` or `full`, the same words the CLI uses.
    pub profile: String,
    /// How many redistributable artifacts were extracted.
    pub artifacts: usize,
    /// RFC 3339, UTC.
    pub installed_at: String,
}

impl ToolkitMarker {
    pub fn new(version: &str, profile: &str, artifacts: usize, installed_at: String) -> Self {
        Self {
            schema: 1,
            version: version.to_string(),
            profile: profile.to_string(),
            artifacts,
            installed_at,
        }
    }

    /// Read the marker for a tree, if there is one.
    ///
    /// Returns `None` for a missing file, unreadable bytes, invalid JSON, or a schema
    /// this build does not know. All four mean the same thing to a caller: this tree
    /// cannot describe itself, which is not a failure and must not fail a command.
    pub fn read(install_path: &Path) -> Option<Self> {
        let path = install_path.join(MARKER_FILE);
        let text = std::fs::read_to_string(path).ok()?;
        let marker: Self = serde_json::from_str(&text).ok()?;
        (marker.schema == 1).then_some(marker)
    }

    /// Write the marker into a tree, atomically, so a crash cannot leave half a record.
    pub fn write(&self, install_path: &Path) -> std::io::Result<()> {
        let path = install_path.join(MARKER_FILE);
        let body = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        crate::fsutil::write_atomic(&path, &body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("cudamgr-marker-{}-{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    #[test]
    fn a_marker_round_trips() {
        let dir = scratch("round-trip");
        let marker = ToolkitMarker::new("12.6.3", "minimal", 6, "2026-12-21T00:00:00Z".into());
        marker.write(&dir).expect("write");

        let read = ToolkitMarker::read(&dir).expect("read back");
        assert_eq!(read, marker);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_absent_marker_is_not_an_error() {
        // Every tree installed before 0.6.17 has no marker, and a command must still
        // work on those. This is the compatibility promise.
        let dir = scratch("absent");
        assert_eq!(ToolkitMarker::read(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_marker_is_ignored_rather_than_fatal() {
        let dir = scratch("damaged");
        for body in ["", "{", "null", "[]", r#"{"schema":99}"#] {
            std::fs::write(dir.join(MARKER_FILE), body).expect("write");
            assert_eq!(
                ToolkitMarker::read(&dir),
                None,
                "body {body:?} should read as unknown, not panic"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_marker_is_valid_json_with_the_documented_keys() {
        // The file is documented in docs/kb/install-pipeline.md, so its keys are part
        // of the contract a person can inspect with `cat`.
        let marker = ToolkitMarker::new("12.6.3", "minimal", 6, "2026-12-21T00:00:00Z".into());
        let text = serde_json::to_string(&marker).expect("serialize");
        for key in ["schema", "version", "profile", "artifacts", "installed_at"] {
            assert!(
                text.contains(&format!("\"{key}\"")),
                "missing {key}: {text}"
            );
        }
    }
}
