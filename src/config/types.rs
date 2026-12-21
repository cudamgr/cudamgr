use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CudaMgrConfig {
    pub install_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub log_level: LogLevel,
    pub auto_cleanup: bool,
    pub verify_downloads: bool,
    pub parallel_downloads: bool,
    pub max_concurrent_downloads: usize,
    pub default_cuda_version: Option<String>,
    pub proxy_settings: Option<ProxyConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProxyConfig {
    pub http_proxy: Option<String>,
    pub https_proxy: Option<String>,
    pub no_proxy: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

/// Environment variable that relocates the state root, for CI and for containers.
///
/// `HOME` cannot do this on every platform: `dirs::home_dir` reads the profile known
/// folder on Windows, so no environment variable moves it there, and a Windows CI job
/// therefore could not sandbox the registry or the log. One variable that this crate
/// reads itself works on all three platforms, which is what a test fixture and a
/// container both need.
pub const HOME_ENV: &str = "CUDAMGR_HOME";

/// Root directory for CudaMgr state: `$CUDAMGR_HOME`, else `$HOME/.cudamgr`.
///
/// Never falls back to the current directory: with `HOME` unset (cron, some
/// containers) that would install a multi-gigabyte toolkit into whatever
/// directory the user happened to be in. `CUDAMGR_HOME` is taken as given, because
/// an explicit answer is the caller's to get right and the directory is created when
/// the first file is written.
pub fn cudamgr_root() -> crate::error::CudaMgrResult<PathBuf> {
    root_from(std::env::var_os(HOME_ENV), dirs::home_dir())
}

/// The decision `cudamgr_root` makes, with the environment passed in so a test can
/// describe a machine it is not running on.
pub(crate) fn root_from(
    explicit: Option<std::ffi::OsString>,
    home: Option<PathBuf>,
) -> crate::error::CudaMgrResult<PathBuf> {
    if let Some(path) = explicit.filter(|path| !path.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    match home {
        Some(home) if home.is_dir() => Ok(home.join(".cudamgr")),
        _ => Err(crate::error::ConfigError::Environment(format!(
            "Cannot determine your home directory. Set {} (or HOME) and retry.",
            HOME_ENV
        ))
        .into()),
    }
}

/// Path to one of CudaMgr's own files, under the single state root.
///
/// Everything the tool keeps lives under `cudamgr_root()`: the toolkit trees in
/// `versions/`, the registry, the compatibility cache and the logs. It used not to be
/// true. The registry followed `dirs::data_local_dir()`, which is `$XDG_DATA_HOME` on
/// Linux, `%LOCALAPPDATA%` on Windows and `~/Library/Application Support` on macOS,
/// while the trees followed `$HOME`. The cache was a third location, hardcoded to
/// `$HOME/.local/share/cudamgr` on every non-Windows host, which is a Linux path
/// written on macOS.
///
/// The symptom was not a crash. `HOME=/tmp/x XDG_DATA_HOME=/tmp/y cudamgr install`
/// wrote the tree under `/tmp/x` and the record of it under `/tmp/y`, so a CI job that
/// isolated one variable saw an empty `list`, and a user backing up `~/.cudamgr` did not
/// back up the file that says what is in it.
///
/// Used to fall back to the data directory when the home directory was unknown, which
/// was worse than an error. The fallback landed on the *legacy* registry path, so on a
/// host with `HOME` unset or pointing at a directory that does not exist yet (an image
/// before the mount, a CI runner between steps, a systemd unit) `list` and `use` read
/// another account's registry and reported trees under a home the caller never named,
/// while `install` refused on the same machine. Half the command set silently answered
/// with foreign state; the other half was honest. One answer, or a clear error.
pub fn state_path(name: &str) -> crate::error::CudaMgrResult<PathBuf> {
    Ok(cudamgr_root()?.join(name))
}

impl Default for CudaMgrConfig {
    fn default() -> Self {
        // `default()` cannot fail, so fall back to the data directory when the
        // home directory is unknown; `load()` surfaces the real error.
        let cudamgr_dir = cudamgr_root().unwrap_or_else(|_| {
            dirs::data_local_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join("cudamgr")
        });

        Self {
            install_dir: cudamgr_dir.join("versions"),
            cache_dir: cudamgr_dir.join("cache"),
            log_level: LogLevel::Info,
            auto_cleanup: true,
            verify_downloads: true,
            parallel_downloads: true,
            max_concurrent_downloads: 3,
            default_cuda_version: None,
            proxy_settings: None,
        }
    }
}

impl CudaMgrConfig {
    pub fn load() -> crate::error::CudaMgrResult<Self> {
        let config_path = Self::config_path();

        if config_path.exists() {
            let content = std::fs::read_to_string(&config_path)?;
            let config: Self = serde_json::from_str(&content).map_err(|e| {
                crate::error::ConfigError::Environment(format!("Failed to parse config: {}", e))
            })?;
            Ok(config)
        } else {
            Ok(Self::default())
        }
    }

    pub fn save(&self) -> crate::error::CudaMgrResult<()> {
        let config_path = Self::config_path();

        if let Some(parent) = config_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let content = serde_json::to_string_pretty(self).map_err(|e| {
            crate::error::ConfigError::Environment(format!("Failed to serialize config: {}", e))
        })?;

        crate::fsutil::write_atomic(&config_path, &content)?;
        Ok(())
    }

    fn config_path() -> PathBuf {
        let home_dir = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        home_dir.join(".cudamgr").join("config.json")
    }

    pub fn ensure_directories(&self) -> crate::error::CudaMgrResult<()> {
        std::fs::create_dir_all(&self.install_dir)?;
        std::fs::create_dir_all(&self.cache_dir)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn an_explicit_state_root_wins_over_home() {
        let root = root_from(
            Some(OsString::from("/tmp/cudamgr-home-test")),
            Some(PathBuf::from("/home/someone")),
        )
        .expect("an explicit root cannot fail");
        assert_eq!(root, PathBuf::from("/tmp/cudamgr-home-test"));

        // An empty value is "not set", not "the current directory": that difference
        // is a multi-gigabyte toolkit in the wrong place.
        let home = std::env::temp_dir();
        let root = root_from(Some(OsString::new()), Some(home.clone())).expect("home is used");
        assert_eq!(root, home.join(".cudamgr"));
    }

    #[test]
    fn a_home_that_is_not_a_directory_is_refused() {
        let missing = std::env::temp_dir().join("cudamgr-no-such-home-xyz");
        let _ = std::fs::remove_dir_all(&missing);
        let error = root_from(None, Some(missing))
            .expect_err("must not guess")
            .to_string();
        assert!(
            error.contains(HOME_ENV),
            "the error has to name the variable that fixes it, got: {error}"
        );
        assert!(
            root_from(None, None).is_err(),
            "no home and no override is an error, never the current directory"
        );
    }
}
