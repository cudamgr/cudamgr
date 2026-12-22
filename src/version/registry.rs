use crate::error::{CudaMgrError, CudaMgrResult, VersionError};
use crate::version::VersionInfo;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// File format for persistence (we do not persist registry_path)
#[derive(Debug, Clone, Serialize, Deserialize)]
struct VersionRegistryFile {
    versions: Vec<VersionInfo>,
    active_version: Option<String>,
}

/// Version registry for tracking installed CUDA versions
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionRegistry {
    pub versions: Vec<VersionInfo>,
    pub active_version: Option<String>,
    #[serde(skip)]
    pub registry_path: PathBuf,
}

impl VersionRegistry {
    /// Path to the default registry file, under the same root as the toolkit trees.
    ///
    /// It used to be `dirs::data_local_dir()/cudamgr/registry.json`, which moved with
    /// `$XDG_DATA_HOME` while the trees stayed under `$HOME`. `docs/kb/testing.md`
    /// documented the split as an isolation trick, which it was: the trick was needed
    /// because the layout was wrong.
    pub fn default_path() -> crate::error::CudaMgrResult<PathBuf> {
        crate::config::state_path("registry.json")
    }

    /// Where releases before 0.6.19 kept the registry.
    ///
    /// Kept so an upgrade does not lose the list. On Linux this is
    /// `$XDG_DATA_HOME/cudamgr/registry.json` when set, else
    /// `$HOME/.local/share/cudamgr/registry.json`; on Windows `%LOCALAPPDATA%`;
    /// on macOS `~/Library/Application Support`.
    pub fn legacy_path() -> PathBuf {
        let base = dirs::data_local_dir()
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")));
        base.join("cudamgr").join("registry.json")
    }

    /// Move an existing registry to the current location, once.
    ///
    /// Copy rather than rename, and leave the old file alone: if this release is
    /// rolled back the old binary still finds its registry, and a user who wants to
    /// know what changed can compare the two. Nothing reads the old path again once
    /// the new file exists.
    fn migrate_from_legacy() {
        // No state root means there is nothing to migrate into, and the caller is about
        // to report that same missing root, so this stays quiet.
        let Ok(current) = Self::default_path() else {
            return;
        };
        if current.exists() {
            return;
        }
        let legacy = Self::legacy_path();
        if !legacy.is_file() || legacy == current {
            return;
        }
        let Some(parent) = current.parent() else {
            return;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        // Carry only the entries that describe trees under the root being migrated
        // into. The legacy file is found through the *data* directory, which a sandbox
        // `HOME` does not move: with `XDG_DATA_HOME` exported by the desktop session, a
        // scratch home inherited the real registry, and `install` then refused because
        // a "real" tree was already registered. Copying the whole file made a sandbox
        // look like the machine.
        let carried = std::fs::read_to_string(&legacy)
            .ok()
            .and_then(|text| Self::registry_within(&text, &current));
        match carried {
            Some(text) => match std::fs::write(&current, text) {
                Ok(()) => tracing::info!(
                    "Moved the version registry from {} to {}",
                    legacy.display(),
                    current.display()
                ),
                Err(e) => tracing::warn!(
                    "Could not move the version registry from {} to {}: {}",
                    legacy.display(),
                    current.display(),
                    e
                ),
            },
            // Unreadable or not JSON: copy it intact and let the normal loader
            // quarantine it, so a corrupt file still ends up where `list` looks.
            None => {
                if let Err(e) = std::fs::copy(&legacy, &current) {
                    tracing::warn!(
                        "Could not move the version registry from {} to {}: {}",
                        legacy.display(),
                        current.display(),
                        e
                    );
                }
            }
        }
    }

    /// The legacy registry as JSON, keeping only entries whose tree is under `current`.
    ///
    /// Returns `None` when the text is not a registry, which is the caller's signal to
    /// copy the bytes as they are instead of rewriting them.
    fn registry_within(text: &str, current: &Path) -> Option<String> {
        let root = current.parent()?;
        let mut file: VersionRegistryFile = serde_json::from_str(text).ok()?;
        file.versions.retain(|entry| {
            let path = Path::new(&entry.install_path);
            path.starts_with(root)
                && !path
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
        });
        if let Some(active) = &file.active_version {
            if !file.versions.iter().any(|v| &v.version == active) {
                file.active_version = None;
            }
        }
        serde_json::to_string_pretty(&file).ok()
    }

    /// Create a new version registry
    pub fn new(registry_path: PathBuf) -> Self {
        Self {
            versions: Vec::new(),
            active_version: None,
            registry_path,
        }
    }

    /// Load registry from disk. Creates an empty registry if the file does not exist.
    pub async fn load(&mut self) -> CudaMgrResult<()> {
        let path = &self.registry_path;
        tracing::debug!("Loading version registry from {:?}", path);

        let content = match std::fs::read_to_string(path) {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                tracing::info!("No registry file at {:?}, starting empty", path);
                return Ok(());
            }
            Err(e) => {
                return Err(CudaMgrError::Version(VersionError::Registry(format!(
                    "Failed to read registry: {}",
                    e
                ))));
            }
        };

        let file: VersionRegistryFile = match serde_json::from_str(&content) {
            Ok(file) => file,
            Err(e) => {
                // A corrupt registry must not brick every command. Move it aside, start
                // clean, and tell the user what happened.
                //
                // The telling is the part that was missing until 22 December 2026. The
                // notice went to `tracing::warn!`, which is off unless the user sets
                // `RUST_LOG`, so `cudamgr list` said "no versions installed" about a
                // machine with eight toolkits under `versions/` and never mentioned that
                // a file had been moved. The warning goes to stderr for everyone now,
                // which also keeps `--json` to one document on stdout.
                let moved = crate::fsutil::quarantine(path);
                let what_happened = match &moved {
                    Some(target) => format!("it has been moved to {}", target.display()),
                    None => "it could not be moved aside".to_string(),
                };
                tracing::warn!("registry.json was unreadable ({}); {what_happened}", e);
                eprintln!(
                    "⚠️  Could not read {}: {what_happened}, so this run starts from an empty \
                     list. `cudamgr adopt <version>` claims a toolkit that is still on disk. \
                     ({e})",
                    path.display()
                );
                return Ok(());
            }
        };

        // A valid JSON document is not a trustworthy one. This file is small, plain and
        // writable by anything running as the user, and `uninstall` deletes the
        // `install_path` it finds in here. Two rules therefore apply on the way in,
        // because enforcing them at every reader instead is how one reader gets missed:
        //
        //   - a version is digits and dots, nothing else. No separator, no `..`.
        //   - an install path must not contain a parent component at all. The
        //     containment check in `uninstall` compares components, and
        //     `versions/../../home` passes a component-wise `starts_with` while
        //     resolving outside the tree.
        let before = file.versions.len();
        let versions: Vec<VersionInfo> = file
            .versions
            .into_iter()
            .filter(|entry| {
                let version_ok = !entry.version.is_empty()
                    && entry
                        .version
                        .chars()
                        .all(|c| c.is_ascii_digit() || c == '.')
                    && entry.version.contains('.');
                let path_ok = !entry.install_path.as_os_str().is_empty()
                    && !entry
                        .install_path
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir))
                    // A control character is never legitimate in a path, and a line
                    // break in one escapes the shell comment `cudamgr env` prints and
                    // turns the rest into commands when the user evals it. Proven on
                    // 21 December 2026 with a path carrying `id > /tmp/PWNED`.
                    && !entry
                        .install_path
                        .to_string_lossy()
                        .chars()
                        .any(|c| c.is_control());
                if !version_ok || !path_ok {
                    tracing::warn!(
                        "Ignoring registry entry with version {:?} and path {:?}: a version must be digits and dots, and a path may not contain '..'",
                        entry.version,
                        entry.install_path
                    );
                }
                version_ok && path_ok
            })
            .collect();

        if versions.len() != before {
            tracing::warn!(
                "Dropped {} of {} registry entries as unusable",
                before - versions.len(),
                before
            );
        }

        self.versions = versions;
        self.active_version = file.active_version;
        Ok(())
    }

    /// Save registry to disk. Creates parent directories if needed.
    pub async fn save(&self) -> CudaMgrResult<()> {
        let path = &self.registry_path;
        tracing::debug!("Saving version registry to {:?}", path);

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                CudaMgrError::Version(VersionError::Registry(format!(
                    "Failed to create registry dir: {}",
                    e
                )))
            })?;
        }

        let file = VersionRegistryFile {
            versions: self.versions.clone(),
            active_version: self.active_version.clone(),
        };
        let content = serde_json::to_string_pretty(&file).map_err(|e| {
            CudaMgrError::Version(VersionError::Registry(format!(
                "Failed to serialize registry: {}",
                e
            )))
        })?;
        crate::fsutil::write_atomic(path, &content).map_err(|e| {
            CudaMgrError::Version(VersionError::Registry(format!(
                "Failed to write registry: {}",
                e
            )))
        })?;
        Ok(())
    }

    /// Read, modify, write, against the freshest copy on disk.
    ///
    /// A long command loads the registry once at the start, and a toolkit install
    /// then downloads for a minute or more before writing its copy back. If another
    /// process committed an entry in between, that write erases it. Reproduced with
    /// two parallel `cudamgr install` runs: both exited 0, both toolkits were fully
    /// extracted, and the registry kept one of them (the other became an orphan that
    /// `list` now reports). `save` writes atomically, so the file was never corrupt,
    /// the entry was simply lost.
    ///
    /// This narrows the window from the length of the download to the microseconds
    /// between the reload and the rename. It is not a lock: two processes that
    /// reload within that window can still collide, which `docs/kb/invariants.md`
    /// states rather than pretends away.
    pub async fn update<F>(&mut self, mutate: F) -> CudaMgrResult<()>
    where
        F: FnOnce(&mut VersionRegistry) -> CudaMgrResult<()>,
    {
        let mut fresh = VersionRegistry::new(self.registry_path.clone());
        fresh.load().await?;
        mutate(&mut fresh)?;
        fresh.save().await?;
        *self = fresh;
        Ok(())
    }

    /// Load registry from default path, or create an empty one if the file does not exist.
    pub async fn load_or_create() -> CudaMgrResult<Self> {
        Self::migrate_from_legacy();
        let path = Self::default_path()?;
        let mut reg = Self::new(path);
        reg.load().await?;
        Ok(reg)
    }

    /// Add a version to the registry, replacing any entry for the same version.
    ///
    /// The registry holds at most one entry per version, and that is an invariant
    /// rather than a convention: `install` re-registers a version after
    /// reinstalling it, and a plain push left two entries for one toolkit, which
    /// `list` then printed twice. Reproduced on 21 December 2026 by two installs of
    /// `12.6.3` started together: the lock serialised them, and the second one added
    /// a second entry for the tree the first had just registered.
    ///
    /// Replacing here rather than requiring every caller to remove first means the
    /// invariant cannot be broken by forgetting the remove, and it halves the writes
    /// to the file.
    pub fn add_version(&mut self, version_info: VersionInfo) {
        self.versions.retain(|v| v.version != version_info.version);
        self.versions.push(version_info);
    }

    /// Remove a version from the registry
    pub fn remove_version(&mut self, version: &str) -> CudaMgrResult<()> {
        let initial_len = self.versions.len();
        self.versions.retain(|v| v.version != version);

        if self.versions.len() == initial_len {
            return Err(VersionError::NotFound(format!(
                "Version {} not found in registry",
                version
            ))
            .into());
        }

        // If we removed the active version, clear it
        if self.active_version.as_ref() == Some(&version.to_string()) {
            self.active_version = None;
        }

        Ok(())
    }

    /// Set the active version
    pub fn set_active_version(&mut self, version: &str) -> CudaMgrResult<()> {
        // Verify the version exists
        if !self.versions.iter().any(|v| v.version == version) {
            return Err(VersionError::NotFound(format!(
                "Version {} not found in registry",
                version
            ))
            .into());
        }

        // Update active flags
        for v in &mut self.versions {
            v.is_active = v.version == version;
        }

        self.active_version = Some(version.to_string());
        Ok(())
    }

    /// Get version information (exact match)
    pub fn get_version(&self, version: &str) -> Option<&VersionInfo> {
        self.versions.iter().find(|v| v.version == version)
    }

    /// Find a version by exact match or unambiguous prefix (e.g. "12.0" matches
    /// "12.0.1").
    ///
    /// When several installs share a prefix the highest one wins, so the result
    /// does not depend on the order versions happened to be installed in.
    pub fn find_version(&self, version: &str) -> Option<&VersionInfo> {
        if let Some(exact) = self.versions.iter().find(|v| v.version == version) {
            return Some(exact);
        }
        let prefix = format!("{}.", version);
        self.versions
            .iter()
            .filter(|v| v.version.starts_with(&prefix))
            .max_by_key(|v| version_key(&v.version))
    }
}

/// Sortable key for a dotted version, so `12.10` sorts above `12.9`.
pub(crate) fn version_key(version: &str) -> Vec<u32> {
    version
        .split('.')
        .map(|part| part.parse::<u32>().unwrap_or(0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(version: &str) -> VersionInfo {
        VersionInfo {
            version: version.to_string(),
            install_path: PathBuf::from("/tmp/x"),
            is_active: false,
            install_date: crate::system::timestamp::Timestamp::now(),
            size_bytes: 0,
        }
    }

    /// Two processes that each loaded the registry before either wrote must not
    /// erase each other. Reproduced in the real binary with two parallel installs:
    /// both exited 0, both toolkits were extracted, one entry survived.
    #[tokio::test]
    async fn a_stale_handle_does_not_erase_another_entry() {
        let dir =
            std::env::temp_dir().join(format!("cudamgr-registry-merge-{}", std::process::id()));
        // A run that panicked before its cleanup would leave a registry behind, and
        // the loads below would then start from stale entries instead of empty.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("registry.json");

        // Both processes load an empty registry, the way `install` does before it
        // spends a minute downloading.
        let mut first = VersionRegistry::new(path.clone());
        first.load().await.expect("load first");
        let mut second = VersionRegistry::new(path.clone());
        second.load().await.expect("load second");

        first
            .update(|r| {
                r.add_version(info("11.8.0"));
                Ok(())
            })
            .await
            .expect("first writes");
        second
            .update(|r| {
                r.add_version(info("12.6.3"));
                Ok(())
            })
            .await
            .expect("second writes");

        let mut after = VersionRegistry::new(path);
        after.load().await.expect("reload");
        let mut versions: Vec<&str> = after.versions.iter().map(|v| v.version.as_str()).collect();
        versions.sort_unstable();
        assert_eq!(
            versions,
            vec!["11.8.0", "12.6.3"],
            "a write must not drop an entry another process committed"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_version_prefers_the_highest_patch() {
        let mut reg = VersionRegistry::new(PathBuf::from("/tmp/registry.json"));
        reg.add_version(info("12.6.3"));
        reg.add_version(info("12.6.4"));
        reg.add_version(info("11.8.0"));

        assert_eq!(
            reg.find_version("12.6").map(|v| v.version.as_str()),
            Some("12.6.4")
        );
        assert_eq!(
            reg.find_version("12.6.3").map(|v| v.version.as_str()),
            Some("12.6.3")
        );
        assert!(reg.find_version("12.7").is_none());
    }

    #[test]
    fn version_key_sorts_numerically() {
        assert!(version_key("12.10.0") > version_key("12.9.9"));
    }

    #[tokio::test]
    async fn test_registry_save_and_load() {
        let dir = std::env::temp_dir().join("cudamgr_registry_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("registry.json");

        let mut reg = VersionRegistry::new(path.clone());
        reg.add_version(VersionInfo {
            version: "12.0.3".to_string(),
            install_path: PathBuf::from("/opt/cuda/12.0.3"),
            is_active: true,
            install_date: crate::system::timestamp::Timestamp::now(),
            size_bytes: 1_000_000,
        });
        reg.active_version = Some("12.0.3".to_string());
        reg.save().await.unwrap();

        let mut loaded = VersionRegistry::new(path);
        loaded.load().await.unwrap();
        assert_eq!(loaded.versions.len(), 1);
        assert_eq!(loaded.versions[0].version, "12.0.3");
        assert_eq!(loaded.active_version.as_deref(), Some("12.0.3"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_registry_load_missing_file() {
        let path = std::env::temp_dir().join("cudamgr_nonexistent_registry.json");
        let _ = std::fs::remove_file(&path);
        let mut reg = VersionRegistry::new(path);
        reg.load().await.unwrap();
        assert!(reg.versions.is_empty());
        assert!(reg.active_version.is_none());
    }
    /// Registering the same version twice must leave one entry, not two.
    ///
    /// Reproduced before the fix with two installs of `12.6.3` started together:
    /// `list` printed the same path twice, because each run added its own entry.
    #[test]
    fn registering_the_same_version_twice_replaces_the_entry() {
        let mut reg = VersionRegistry::new(PathBuf::from("/tmp/registry.json"));
        reg.add_version(info("12.6.3"));
        reg.add_version(info("12.6.3"));
        assert_eq!(reg.versions.len(), 1, "one entry per version");
        assert_eq!(reg.versions[0].version, "12.6.3");

        // A different version is still added, so this is a replace and not a
        // clear.
        reg.add_version(info("11.8.0"));
        assert_eq!(reg.versions.len(), 2);
    }
    /// A valid JSON document is not a trustworthy one.
    ///
    /// The shipped `0.6.14` binary deleted a directory outside the install tree when
    /// the registry named `/home/x/.cudamgr/versions/../../VICTIM` as an install path:
    /// it exited 0 and printed "Uninstalled CUDA 12.6.3" while the directory was gone.
    /// `starts_with` compares components, so the traversal passed the containment
    /// check. Reproduced against the published binary, and again after the fix to
    /// confirm the directory survives.
    #[tokio::test]
    async fn an_entry_that_escapes_the_tree_is_dropped_on_load() {
        let dir = std::env::temp_dir().join(format!("cudamgr-hostile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("registry.json");
        std::fs::write(
            &path,
            r#"{
              "versions": [
                {"version": "12.6.3", "install_path": "/x/.cudamgr/versions/../../VICTIM",
                 "is_active": false, "install_date": "2026-12-21T00:00:00Z", "size_bytes": 1},
                {"version": "../../etc", "install_path": "/x/.cudamgr/versions/12.6.3",
                 "is_active": false, "install_date": "2026-12-21T00:00:00Z", "size_bytes": 1},
                {"version": "12.6.3", "install_path": "/x/.cudamgr/versions/12.6.3",
                 "is_active": false, "install_date": "2026-12-21T00:00:00Z", "size_bytes": 1}
              ],
              "active_version": null
            }"#,
        )
        .expect("write registry");

        let mut registry = VersionRegistry::new(path);
        registry.load().await.expect("load");

        assert_eq!(registry.versions.len(), 1, "only the honest entry survives");
        assert_eq!(registry.versions[0].version, "12.6.3");
        assert_eq!(
            registry.versions[0].install_path,
            PathBuf::from("/x/.cudamgr/versions/12.6.3")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The registry and the trees must share a root, or isolating one environment
    /// variable moves half of the tool's state and a `list` sees an empty world.
    #[test]
    fn the_registry_lives_under_the_same_root_as_the_toolkit_trees() {
        let root = crate::config::cudamgr_root().expect("home");
        assert_eq!(
            VersionRegistry::default_path().expect("registry path"),
            root.join("registry.json")
        );
        assert!(
            VersionRegistry::default_path()
                .expect("registry path")
                .starts_with(&root),
            "the registry must be inside {}",
            root.display()
        );
    }
}
