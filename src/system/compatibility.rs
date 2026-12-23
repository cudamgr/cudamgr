use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Represents a mapping between GPU architectures and their compute capabilities
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuArchitecture {
    pub name: String,
    pub architecture: String,
    pub compute_capability: (u32, u32),
    pub min_driver_version: Option<String>,
}

/// The shipped compatibility table, embedded at build time.
///
/// One source of truth: regenerating `data/compatibility.json` and rebuilding is
/// the whole update procedure, and a test fails if the file stops parsing.
const BUILTIN_JSON: &str = include_str!("../../data/compatibility.json");

/// JSON-serializable compatibility registry
///
/// This is the schema for `compatibility.json`. It can be loaded from:
/// 1. Local cache (`~/.cudamgr/compatibility.json`)
/// 2. Remote URL (GitHub-hosted)
/// 3. Built-in defaults (compiled into the binary)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompatibilityRegistry {
    /// Schema version for forward compatibility
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,

    /// When this data was last updated (ISO date)
    #[serde(default)]
    pub last_updated: Option<String>,

    /// Source URL for this data
    #[serde(default)]
    pub source: Option<String>,

    /// GPU model -> architecture/compute capability mapping
    pub gpu_architectures: HashMap<String, GpuArchitecture>,

    /// Driver major version -> max CUDA version (ordered newest first)
    pub driver_cuda_map: Vec<(String, String)>,
}

fn default_schema_version() -> u32 {
    1
}

impl Default for CompatibilityRegistry {
    fn default() -> Self {
        Self::default_builtin()
    }
}

impl CompatibilityRegistry {
    /// Create a new registry using the cascade: cache → built-in defaults.
    ///
    /// Remote fetching is NOT done here to avoid blocking at startup.
    /// Use `update_from_remote()` separately (e.g., in `doctor` or background task).
    pub fn new() -> Self {
        // 1. Try loading from local cache
        if let Some(cached) = Self::load_from_cache() {
            tracing::debug!("Loaded compatibility registry from cache");
            return cached;
        }

        // 2. Fall back to built-in defaults
        tracing::debug!("Using built-in compatibility registry defaults");
        Self::default_builtin()
    }

    // ── Loading methods ──────────────────────────────────────────────

    /// Load from a JSON file on disk
    pub fn load_from_file(path: &Path) -> Result<Self, RegistryError> {
        let content =
            std::fs::read_to_string(path).map_err(|e| RegistryError::Io(e.to_string()))?;

        Self::load_from_str(&content)
    }

    /// Load from a JSON string (useful for testing and remote responses)
    pub fn load_from_str(json: &str) -> Result<Self, RegistryError> {
        let registry: Self =
            serde_json::from_str(json).map_err(|e| RegistryError::Parse(e.to_string()))?;

        // Validate schema version
        if registry.schema_version != 1 {
            return Err(RegistryError::UnsupportedSchema(registry.schema_version));
        }

        // Basic sanity check, must have at least some data
        if registry.gpu_architectures.is_empty() || registry.driver_cuda_map.is_empty() {
            return Err(RegistryError::Validation(
                "Registry has empty GPU or driver data".to_string(),
            ));
        }

        Ok(registry)
    }

    /// Load from remote URL (non-blocking, returns Result)
    pub async fn load_from_url(url: &str) -> Result<Self, RegistryError> {
        let response = reqwest::get(url)
            .await
            .map_err(|e| RegistryError::Network(e.to_string()))?;

        if !response.status().is_success() {
            return Err(RegistryError::Network(format!(
                "HTTP {} from {}",
                response.status(),
                url
            )));
        }

        let body = response
            .text()
            .await
            .map_err(|e| RegistryError::Network(e.to_string()))?;

        Self::load_from_str(&body)
    }

    // ── Cache management ─────────────────────────────────────────────

    /// Default remote registry URL (GitHub raw)
    pub fn default_remote_url() -> &'static str {
        "https://raw.githubusercontent.com/cudamgr/cudamgr/main/data/compatibility.json"
    }

    /// Where the compatibility registry is cached, under the state root.
    ///
    /// This used to branch per platform and end at `$HOME/.local/share/cudamgr` on
    /// every non-Windows host, with `%LOCALAPPDATA%` on Windows. Two answers for one
    /// file, neither of them the directory the rest of the tool uses, and on macOS the
    /// Linux path was simply wrong.
    pub fn cache_path() -> crate::error::CudaMgrResult<PathBuf> {
        crate::config::state_path("compatibility.json")
    }

    /// Try to load from the platform cache
    fn load_from_cache() -> Option<Self> {
        // An unknown state root means there is no cache to read, which is the same
        // answer as a missing file: fetch it. Not an error, and not a reason to look
        // in a directory the caller did not name.
        let path = Self::cache_path().ok()?;
        if !path.exists() {
            return None;
        }

        // Check staleness: skip cache if older than 30 days
        if let Ok(metadata) = std::fs::metadata(&path) {
            if let Ok(modified) = metadata.modified() {
                let age = std::time::SystemTime::now()
                    .duration_since(modified)
                    .unwrap_or_default();
                if age > std::time::Duration::from_secs(30 * 24 * 60 * 60) {
                    tracing::info!("Cached compatibility registry is stale (>30 days), skipping");
                    return None;
                }
            }
        }

        match Self::load_from_file(&path) {
            Ok(registry) => Some(registry),
            Err(e) => {
                tracing::warn!("Failed to load cached registry: {}", e);
                None
            }
        }
    }

    /// Save registry to the local cache
    pub fn save_to_cache(&self) -> Result<(), RegistryError> {
        let path = Self::cache_path()
            .map_err(|e| RegistryError::Io(format!("No state root to cache in: {e}")))?;

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| RegistryError::Io(e.to_string()))?;
        }

        let content =
            serde_json::to_string_pretty(self).map_err(|e| RegistryError::Parse(e.to_string()))?;

        std::fs::write(&path, content).map_err(|e| RegistryError::Io(e.to_string()))?;

        tracing::info!("Saved compatibility registry to {}", path.display());
        Ok(())
    }

    /// Fetch the latest registry from remote and update local cache.
    /// Returns Ok(true) if updated, Ok(false) if already up-to-date, Err on failure.
    pub async fn update_from_remote(&mut self) -> Result<bool, RegistryError> {
        let url = Self::default_remote_url();
        tracing::info!("Fetching compatibility registry from {}", url);

        let remote = Self::load_from_url(url).await?;

        // Check if the remote data is newer
        let dominated = match (&self.last_updated, &remote.last_updated) {
            (Some(local), Some(remote_date)) => remote_date > local,
            (None, Some(_)) => true,
            _ => true, // If we can't compare, update anyway
        };

        if dominated {
            // Replace self with remote data
            self.schema_version = remote.schema_version;
            self.last_updated = remote.last_updated;
            self.source = remote.source;
            self.gpu_architectures = remote.gpu_architectures;
            self.driver_cuda_map = remote.driver_cuda_map;

            // Save to cache for next startup
            self.save_to_cache()?;

            Ok(true)
        } else {
            tracing::debug!("Remote registry is not newer than local, skipping update");
            Ok(false)
        }
    }

    // ── Lookup methods (unchanged) ───────────────────────────────────

    /// Lookup compute capability for a GPU model
    pub fn get_compute_capability(&self, model: &str) -> Option<(u32, u32)> {
        let model_lower = model.to_lowercase();

        // Exact match
        if let Some(info) = self.gpu_architectures.get(&model_lower) {
            return Some(info.compute_capability);
        }

        // Partial match (e.g., "NVIDIA GeForce RTX 3080" contains "rtx 3080")
        for (key, info) in &self.gpu_architectures {
            if model_lower.contains(key) {
                return Some(info.compute_capability);
            }
        }

        None
    }

    /// Estimate max CUDA version from driver version
    /// Highest driver major version this registry has data for.
    ///
    /// Callers use it to avoid asserting a hard ceiling from stale data: a
    /// driver newer than anything recorded can run at least the newest CUDA we
    /// know about, possibly more.
    pub fn max_recorded_driver_major(&self) -> Option<u32> {
        self.driver_cuda_map
            .iter()
            .filter_map(|(driver, _)| driver.parse::<u32>().ok())
            .max()
    }

    /// Date the registry data was generated, for "data may be stale" wording.
    pub fn data_date(&self) -> Option<&str> {
        self.last_updated.as_deref()
    }

    pub fn get_max_cuda_version(&self, driver_version: &str) -> Option<String> {
        // Parse the driver major version for range-based matching
        let driver_major: u32 = driver_version
            .split('.')
            .next()
            .unwrap_or("0")
            .parse()
            .unwrap_or(0);

        // Match against the map (ordered newest first, first match wins)
        for (prefix, cuda_ver) in &self.driver_cuda_map {
            let prefix_major: u32 = prefix.trim_end_matches('.').parse().unwrap_or(0);

            if driver_major >= prefix_major {
                return Some(cuda_ver.clone());
            }
        }

        // Fallback for very new drivers beyond our latest known entry
        if let Some((latest_prefix, latest_cuda)) = self.driver_cuda_map.first() {
            let latest_major: u32 = latest_prefix.trim_end_matches('.').parse().unwrap_or(0);
            if driver_major > latest_major {
                return Some(latest_cuda.clone());
            }
        }

        None
    }

    /// What this machine's driver can do with a CUDA release, and what that release
    /// needs.
    ///
    /// `install` reports this before the download. The mapping was already here and
    /// `doctor` already used it, but a user who ran `cudamgr install 13.5` on a 580
    /// driver got no warning at all: `nvcc` compiled happily and the first CUDA program
    /// died at runtime with "CUDA driver version is insufficient for CUDA runtime
    /// version", one step away from the command that caused it.
    ///
    /// `adequate` is `None` when either side is unknown. An unknown driver is not a
    /// verdict, and a tool that guesses there would be wrong on every container without
    /// `nvidia-smi`, which is most of them.
    pub fn driver_support(&self, cuda: &str, driver_version: Option<&str>) -> DriverSupport {
        let max_cuda = driver_version.and_then(|driver| self.get_max_cuda_version(driver));
        let required = self
            .available_cuda_versions_with_min_driver()
            .into_iter()
            .find(|(version, _)| cuda_line(version) == cuda_line(cuda))
            .map(|(_, driver)| driver);
        let adequate = match (&max_cuda, cuda_line(cuda)) {
            (Some(maximum), (want_major, want_minor)) => {
                let (have_major, have_minor) = cuda_line(maximum);
                Some((have_major, have_minor) >= (want_major, want_minor))
            }
            _ => None,
        };
        DriverSupport {
            installed: driver_version.map(str::to_string),
            max_cuda,
            required,
            adequate,
        }
    }

    /// List unique CUDA versions available from the registry (newest first).
    /// Used by `cudamgr list --available`.
    pub fn available_cuda_versions(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for (_driver, cuda) in &self.driver_cuda_map {
            if seen.insert(cuda.as_str()) {
                out.push(cuda.clone());
            }
        }
        out
    }

    /// List available CUDA versions with the minimum driver version required (newest first).
    /// Used by `cudamgr list --available --verbose`.
    pub fn available_cuda_versions_with_min_driver(&self) -> Vec<(String, String)> {
        let mut min_driver: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        for (driver, cuda) in &self.driver_cuda_map {
            min_driver.insert(cuda.clone(), driver.clone());
        }
        self.available_cuda_versions()
            .into_iter()
            .filter_map(|cuda| min_driver.get(&cuda).map(|d| (cuda, d.clone())))
            .collect()
    }

    // ── Built-in defaults ────────────────────────────────────────────

    fn default_builtin() -> Self {
        // `data/compatibility.json` is embedded at build time, so the table the
        // binary ships cannot disagree with the table in the repository.
        //
        // This used to be a hand-copied duplicate of that file, which is exactly
        // how `doctor` kept printing "compatibility data from 2026-02-21" after
        // the JSON was refreshed: nothing ever read the JSON.
        static PARSED: Lazy<Option<CompatibilityRegistry>> =
            Lazy::new(|| serde_json::from_str(BUILTIN_JSON).ok());

        let parsed = PARSED.clone();
        match parsed {
            Some(registry) => registry,
            None => {
                // A malformed embedded file would be a build defect; the test
                // below is what stops it reaching a release. If it somehow does,
                // report nothing rather than a wrong answer.
                tracing::error!(
                    "data/compatibility.json failed to parse; falling back to an empty table"
                );
                Self {
                    schema_version: 1,
                    last_updated: None,
                    source: Some("built-in (unavailable)".to_string()),
                    gpu_architectures: HashMap::new(),
                    driver_cuda_map: Vec::new(),
                }
            }
        }
    }
}

// ── Error type ───────────────────────────────────────────────────

/// Errors specific to registry loading/updating
#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("IO error: {0}")]
    Io(String),

    #[error("JSON parse error: {0}")]
    Parse(String),

    #[error("Network error: {0}")]
    Network(String),

    #[error("Unsupported schema version: {0}")]
    UnsupportedSchema(u32),

    #[error("Validation error: {0}")]
    Validation(String),
}

// ── Global instance ──────────────────────────────────────────────

/// Global registry instance, initialized once at first access.
/// Uses cache → built-in fallback cascade (no network at startup).
pub static REGISTRY: Lazy<CompatibilityRegistry> = Lazy::new(CompatibilityRegistry::new);

/// The CUDA line a version belongs to: `13.5.1` and `13.5` are both `(13, 5)`.
///
/// Patch releases within a line need the same driver, and NVIDIA's table is per line, so
/// comparing full versions would report a warning for `13.5.1` on a driver the table
/// lists as supporting `13.5`.
fn cuda_line(version: &str) -> (u32, u32) {
    let mut parts = version.split('.');
    let major = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    (major, minor)
}

/// What a driver can run, what the requested toolkit needs, and whether that is a problem.
///
/// Serialised into the `install` document so a CI job can refuse to build an image whose
/// driver cannot run the toolkit it just installed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DriverSupport {
    /// Driver as reported by `nvidia-smi`, or `None` when there is no driver to ask.
    pub installed: Option<String>,
    /// Newest CUDA line that driver can run, per the embedded table.
    pub max_cuda: Option<String>,
    /// Oldest driver the requested CUDA line is documented to need.
    pub required: Option<String>,
    /// `Some(false)` is the only verdict that earns a warning.
    pub adequate: Option<bool>,
}

impl DriverSupport {
    /// True only when the table and the driver agree that this cannot work.
    pub fn is_known_problem(&self) -> bool {
        self.adequate == Some(false)
    }
}

/// The `driver` check `verify` reports: its verdict and one actionable line.
///
/// Optional on purpose, so it never decides `verify`'s exit code. An install built on one
/// machine and used on another is a supported workflow, and a required driver check would
/// call a perfectly good tree broken because the host running the check is old. What it
/// must not do is stay quiet: `verify` says "actually works", and a toolkit whose every
/// program will fail at run time has not been verified by any reading of that sentence.
pub fn driver_check(support: &DriverSupport, cuda: &str) -> (bool, String) {
    match (&support.adequate, &support.installed, &support.max_cuda) {
        (Some(true), Some(installed), Some(maximum)) => (
            true,
            format!("driver {installed} runs CUDA up to {maximum}"),
        ),
        (Some(_), Some(installed), Some(maximum)) => (
            false,
            format!(
                "driver {installed} runs CUDA up to {maximum} only, so CUDA {cuda} builds but \
                 its programs fail at run time{}",
                match support.required.as_deref() {
                    Some(required) => format!("; CUDA {cuda} needs driver {required}.xx"),
                    None => String::new(),
                }
            ),
        ),
        // No driver to ask about, which is every container and every build machine.
        _ => (
            true,
            "no driver detected, so this says nothing about running CUDA here".to_string(),
        ),
    }
}

/// The short marker `list --available` appends to a version this driver cannot run.
///
/// The list is read before a download, and that is the only moment the answer is
/// free: after 3 GB and an extraction, the same fact arrives as a run time error
/// from a program that compiled fine. Silence when the toolkit is fine, so a
/// healthy machine sees a list of versions and nothing else.
pub fn availability_note(support: &DriverSupport) -> Option<&'static str> {
    match support.adequate {
        Some(false) => Some("needs a newer driver"),
        _ => None,
    }
}

/// The verbose column: three answers, not two, because a missing driver is not a
/// verdict about the version.
pub fn availability_cell(support: &DriverSupport) -> &'static str {
    match support.adequate {
        Some(true) => "ok",
        Some(false) => "needs a newer driver",
        None => "unknown",
    }
}

/// Which command is speaking, because the same fact reads differently at each moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverMoment {
    /// Before the download: the toolkit is not on disk yet.
    Install,
    /// After the registry write: the toolkit is now the selected one.
    Selection,
}

/// The sentence `install` or `use` prints when the driver cannot run the toolkit.
///
/// One builder, because the two commands answer the same question and a second copy of these
/// sentences is how `explain` and `verify` drifted apart once already. Only the opening and
/// the last clause change: at install time the choice is still ahead, at selection time it has
/// just been made.
pub fn driver_support_warning(
    support: &DriverSupport,
    cuda: &str,
    moment: DriverMoment,
) -> Option<String> {
    if !support.is_known_problem() {
        return None;
    }
    let installed = support.installed.as_deref().unwrap_or("an unknown driver");
    let maximum = support.max_cuda.as_deref().unwrap_or("an older CUDA");
    let required = match support.required.as_deref() {
        Some(required) => format!(" needs driver {required}.xx or newer"),
        None => String::new(),
    };
    let (opening, closing) = match moment {
        DriverMoment::Install => (
            format!("CUDA {cuda} will install, but driver {installed} can only run CUDA up to"),
            "a toolkit is often installed to build for another machine",
        ),
        DriverMoment::Selection => (
            format!("CUDA {cuda} is now selected, but driver {installed} can only run CUDA up to"),
            "a toolkit is often selected to build for another machine",
        ),
    };
    Some(format!(
        "{opening} {maximum}. CUDA {cuda}{required}. Builds will work; running them will fail \
         with \"CUDA driver version is insufficient for CUDA runtime version\" until the \
         driver is upgraded. This is a warning, not a refusal: {closing}. To match this one \
         instead: cudamgr list --available"
    ))
}

#[cfg(test)]
mod builtin_tests {
    use super::*;

    #[test]
    fn the_embedded_table_parses_and_is_not_empty() {
        // The table is `include_str!`d from data/compatibility.json, so a
        // malformed or truncated file would surface at runtime. This test keeps a
        // bad edit out of a release.
        let parsed: CompatibilityRegistry =
            serde_json::from_str(BUILTIN_JSON).expect("data/compatibility.json must parse");
        assert!(!parsed.driver_cuda_map.is_empty());
        assert!(!parsed.gpu_architectures.is_empty());
    }

    #[test]
    fn the_binary_reports_the_same_table_as_the_file() {
        let from_file: CompatibilityRegistry = serde_json::from_str(BUILTIN_JSON).unwrap();
        let builtin = CompatibilityRegistry::default_builtin();
        assert_eq!(builtin.last_updated, from_file.last_updated);
        assert_eq!(builtin.driver_cuda_map, from_file.driver_cuda_map);
    }

    #[test]
    fn current_driver_branches_map_to_the_right_cuda_ceiling() {
        let builtin = CompatibilityRegistry::default_builtin();
        for (driver, cuda) in [
            ("620", "13.5"),
            ("615", "13.4"),
            ("610", "13.3"),
            ("590", "13.1"),
            ("580", "13.0"),
            ("575", "12.9"),
        ] {
            let found = builtin
                .driver_cuda_map
                .iter()
                .find(|(d, _)| d == driver)
                .map(|(_, c)| c.as_str());
            assert_eq!(found, Some(cuda), "driver branch {driver}");
        }
    }

    #[test]
    fn a_driver_newer_than_the_table_still_gets_an_answer() {
        let builtin = CompatibilityRegistry::default_builtin();
        assert!(
            builtin.get_max_cuda_version("999.1").is_some(),
            "an unknown-but-newer driver must not produce no answer"
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_driver_that_supports_the_line_is_not_a_problem() {
        let support = REGISTRY.driver_support("13.5.1", Some("620.85.02"));
        assert_eq!(support.max_cuda.as_deref(), Some("13.5"));
        assert_eq!(support.required.as_deref(), Some("620"));
        assert_eq!(support.adequate, Some(true));
        assert!(driver_support_warning(&support, "13.5.1", DriverMoment::Install).is_none());
    }

    #[test]
    fn a_driver_below_the_line_is_a_problem_and_says_what_is_needed() {
        let support = REGISTRY.driver_support("13.5.1", Some("580.65.06"));
        assert_eq!(support.adequate, Some(false));
        let warning =
            driver_support_warning(&support, "13.5.1", DriverMoment::Install).expect("a warning");
        assert!(warning.contains("580.65.06"), "{warning}");
        assert!(warning.contains("13.0"), "names the ceiling: {warning}");
        assert!(
            warning.contains("620"),
            "names what to upgrade to: {warning}"
        );
        assert!(
            warning.contains("cudamgr list --available"),
            "names the next step: {warning}"
        );
        assert!(
            !warning.contains("--yes"),
            "the warning does not block, so it must not tell the user to override it: {warning}"
        );
    }

    #[test]
    fn a_patch_release_is_judged_by_its_line() {
        // The table is per line: a driver listed for 13.5 can run 13.5.1.
        let support = REGISTRY.driver_support("13.5.1", Some("620.85.02"));
        assert_eq!(support.adequate, Some(true));
    }

    #[test]
    fn an_unknown_driver_is_not_a_verdict() {
        let support = REGISTRY.driver_support("13.5.1", None);
        assert_eq!(support.adequate, None);
        assert!(driver_support_warning(&support, "13.5.1", DriverMoment::Install).is_none());
        assert_eq!(support.installed, None);
    }

    #[test]
    fn the_available_marker_is_silent_for_everything_but_a_known_problem() {
        // The list is a list. A marker on every line is noise, and a marker on
        // a line nobody could judge would be a claim we cannot support.
        let runnable = REGISTRY.driver_support("13.0.1", Some("620.85.02"));
        assert_eq!(availability_note(&runnable), None);
        assert_eq!(availability_cell(&runnable), "ok");

        let too_new = REGISTRY.driver_support("13.5.1", Some("580.65.06"));
        assert_eq!(availability_note(&too_new), Some("needs a newer driver"));
        assert_eq!(availability_cell(&too_new), "needs a newer driver");

        let unknown = REGISTRY.driver_support("13.5.1", None);
        assert_eq!(availability_note(&unknown), None);
        assert_eq!(availability_cell(&unknown), "unknown");
    }

    #[test]
    fn the_verify_check_is_optional_and_says_which_side_of_the_line_the_host_is_on() {
        let good = REGISTRY.driver_support("13.5.1", Some("620.85.02"));
        let (ok, detail) = driver_check(&good, "13.5.1");
        assert!(ok);
        assert!(detail.contains("620.85.02"), "{detail}");

        let stale = REGISTRY.driver_support("13.5.1", Some("580.65.06"));
        let (ok, detail) = driver_check(&stale, "13.5.1");
        assert!(!ok, "a driver that cannot run it is not a pass");
        assert!(
            detail.contains("580.65.06") && detail.contains("620"),
            "{detail}"
        );

        // A container has no driver, and that is not a failure of the tree.
        let unknown = REGISTRY.driver_support("13.5.1", None);
        let (ok, detail) = driver_check(&unknown, "13.5.1");
        assert!(ok, "no driver is not a verdict");
        assert!(detail.contains("no driver detected"), "{detail}");
    }

    #[test]
    fn the_oldest_recorded_driver_still_gets_an_answer() {
        // The oldest entry in the table has to behave, not just the newest.
        let oldest = REGISTRY
            .driver_cuda_map
            .last()
            .cloned()
            .expect("a table with entries");
        let support = REGISTRY.driver_support("13.5.1", Some(&format!("{}.1", oldest.0)));
        assert_eq!(support.max_cuda.as_deref(), Some(oldest.1.as_str()));
        assert_eq!(support.adequate, Some(false));
    }

    use super::*;

    #[test]
    fn the_compatibility_cache_lives_under_the_state_root() {
        let root = crate::config::cudamgr_root().expect("home");
        assert_eq!(
            CompatibilityRegistry::cache_path().expect("cache path"),
            root.join("compatibility.json")
        );
    }

    #[test]
    fn the_cache_path_is_not_a_linux_path_on_every_platform() {
        // `~/.local/share` was hardcoded for every non-Windows host, which wrote a
        // Linux tree on macOS and ignored `$XDG_DATA_HOME` on Linux.
        let path = CompatibilityRegistry::cache_path().expect("cache path");
        let text = path.to_string_lossy();
        assert!(
            !text.contains(".local/share"),
            "the cache must not use a hardcoded Linux path: {text}"
        );
    }
}
