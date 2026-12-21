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

/// Root directory for CudaMgr state: `$HOME/.cudamgr`.
///
/// Never falls back to the current directory: with `HOME` unset (cron, some
/// containers) that would install a multi-gigabyte toolkit into whatever
/// directory the user happened to be in.
pub fn cudamgr_root() -> crate::error::CudaMgrResult<PathBuf> {
    match dirs::home_dir() {
        Some(home) if home.is_dir() => Ok(home.join(".cudamgr")),
        _ => Err(crate::error::ConfigError::Environment(
            "Cannot determine your home directory. Set HOME (or USERPROFILE on Windows) and retry."
                .to_string(),
        )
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
/// Falls back to the data directory only when the home directory is unknown, which is
/// the same fallback `Default` uses, and `cudamgr_root()` already refuses to guess `.`
/// for a multi-gigabyte install.
pub fn state_path(name: &str) -> PathBuf {
    match cudamgr_root() {
        Ok(root) => root.join(name),
        Err(_) => dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cudamgr")
            .join(name),
    }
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
