use crate::error::{ConfigError, CudaMgrResult};
use std::path::{Path, PathBuf};

/// Whether `value` contains a `%NAME%` reference that Windows would expand.
///
/// A lone `%` (a directory called `100%`), a `%%` pair, and an unterminated
/// `%NAME` are all literal text, so they must not promote the registry value to
/// `REG_EXPAND_SZ`; only a real reference pair may.
#[cfg(any(windows, test))]
fn has_expansion_reference(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'%' {
            index += 1;
            continue;
        }
        match bytes[index + 1..].iter().position(|b| *b == b'%') {
            Some(offset) if offset > 0 => return true,
            Some(offset) => index += offset + 2,
            None => return false,
        }
    }
    false
}

/// The registry type of the current user `PATH`: `true` when it is expandable.
#[cfg(windows)]
fn user_path_is_expandable(env: &winreg::RegKey) -> bool {
    env.get_raw_value("Path")
        .map(|value| value.vtype == winreg::enums::REG_EXPAND_SZ)
        .unwrap_or(false)
}

/// Persist the user `PATH`, keeping it expandable if it was expandable.
///
/// Writing a `REG_EXPAND_SZ` PATH back as `REG_SZ` turns every `%VAR%` entry into
/// a literal directory name, which silently removes those tools from the user's
/// `PATH` — so the original type is honoured, and a plain value that genuinely
/// carries a reference is promoted rather than flattened.
#[cfg(windows)]
fn write_user_path(env: &winreg::RegKey, value: &str, was_expandable: bool) -> std::io::Result<()> {
    use winreg::enums::REG_EXPAND_SZ;
    use winreg::RegValue;

    if was_expandable || has_expansion_reference(value) {
        // `set_value` always writes `REG_SZ` (winreg's `ToRegValue` picks the
        // type from the Rust type), so the UTF-16 bytes are built by hand to
        // keep the expandable type.
        let mut bytes = Vec::with_capacity((value.len() + 1) * 2);
        for unit in value.encode_utf16().chain(std::iter::once(0)) {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        env.set_raw_value(
            "Path",
            &RegValue {
                bytes,
                vtype: REG_EXPAND_SZ,
            },
        )
    } else {
        env.set_value("Path", &value)
    }
}

/// PATH manipulation utilities
pub struct PathManager;

impl PathManager {
    /// Create a new PATH manager
    pub fn new() -> Self {
        Self
    }

    /// Add CUDA bin path to user PATH (and remove other cudamgr paths so only one is active).
    /// On Windows: updates HKCU\Environment\Path. On Unix: no-op (caller can print shell instructions).
    pub async fn add_cuda_to_path(&self, cuda_bin_path: &Path) -> CudaMgrResult<()> {
        let path_str = cuda_bin_path
            .to_str()
            .ok_or_else(|| ConfigError::Path("Invalid path encoding".to_string()))?
            .to_string();

        #[cfg(windows)]
        {
            self.add_cuda_to_path_windows(&path_str)?;
        }

        #[cfg(not(windows))]
        {
            let _ = path_str;
            tracing::info!("PATH update on Unix not implemented; user should add to shell config");
        }

        Ok(())
    }

    #[cfg(windows)]
    fn add_cuda_to_path_windows(&self, cuda_bin_path: &str) -> CudaMgrResult<()> {
        use winreg::RegKey;

        let hkcu = RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
        let env = hkcu
            .open_subkey_with_flags(
                "Environment",
                winreg::enums::KEY_READ | winreg::enums::KEY_WRITE,
            )
            .map_err(|e| ConfigError::Path(format!("Open Environment key: {}", e)))?;

        // Read the type before touching the value: rewriting an expandable PATH
        // as a plain string is a silent, destructive change to state we do not
        // own (see `write_user_path`).
        let was_expandable = user_path_is_expandable(&env);
        let path_value: String = env.get_value("Path").unwrap_or_default();

        // Remove any existing cudamgr paths so we don't accumulate
        let cudamgr_marker = ".cudamgr";
        let entries: Vec<&str> = path_value
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .filter(|s| !s.contains(cudamgr_marker))
            .collect();

        // Prepend new path so it takes precedence
        let mut new_path = cuda_bin_path.to_string();
        if !entries.is_empty() {
            new_path.push(';');
            new_path.push_str(&entries.join(";"));
        }

        write_user_path(&env, &new_path, was_expandable)
            .map_err(|e| ConfigError::Path(format!("Write Path: {}", e)))?;

        // New terminals will see the updated PATH; current terminal unchanged
        Ok(())
    }

    /// Remove CUDA paths from system PATH
    pub async fn remove_cuda_from_path(&self, cuda_bin_path: &Path) -> CudaMgrResult<()> {
        #[cfg(windows)]
        {
            self.remove_cuda_from_path_windows(cuda_bin_path).await?;
        }
        #[cfg(not(windows))]
        {
            let _ = cuda_bin_path;
        }
        Ok(())
    }

    #[cfg(windows)]
    async fn remove_cuda_from_path_windows(&self, cuda_bin_path: &Path) -> CudaMgrResult<()> {
        use winreg::RegKey;

        let path_str = cuda_bin_path.to_string_lossy();
        let hkcu = RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
        let env = hkcu
            .open_subkey_with_flags(
                "Environment",
                winreg::enums::KEY_READ | winreg::enums::KEY_WRITE,
            )
            .map_err(|e| ConfigError::Path(format!("Open Environment key: {}", e)))?;

        let was_expandable = user_path_is_expandable(&env);
        let path_value: String = env.get_value("Path").unwrap_or_default();
        let entries: Vec<String> = path_value
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .filter(|s| !s.contains(path_str.as_ref()))
            .map(String::from)
            .collect();
        let new_path = entries.join(";");
        write_user_path(&env, &new_path, was_expandable)
            .map_err(|e| ConfigError::Path(format!("Write Path: {}", e)))?;
        Ok(())
    }

    /// Get current user PATH entries (Windows: from registry; Unix: from env)
    pub fn get_current_path(&self) -> CudaMgrResult<Vec<PathBuf>> {
        #[cfg(windows)]
        {
            let path_value: String = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
                .open_subkey("Environment")
                .and_then(|e| e.get_value("Path"))
                .unwrap_or_default();
            let entries: Vec<PathBuf> = path_value
                .split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .collect();
            Ok(entries)
        }
        #[cfg(not(windows))]
        {
            let path = std::env::var_os("PATH").unwrap_or_default();
            let entries: Vec<PathBuf> = std::env::split_paths(&path).collect();
            Ok(entries)
        }
    }

    /// Check if CUDA path is in user PATH
    pub fn is_cuda_in_path(&self, cuda_bin_path: &PathBuf) -> CudaMgrResult<bool> {
        let paths = self.get_current_path()?;
        let canonical = cuda_bin_path
            .canonicalize()
            .unwrap_or_else(|_| cuda_bin_path.clone());
        for p in &paths {
            if p.canonicalize().ok().as_ref() == Some(&canonical) {
                return Ok(true);
            }
            if p == cuda_bin_path {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl Default for PathManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::has_expansion_reference;

    /// A real `%NAME%` reference must keep an expandable PATH expandable; a
    /// literal percent sign must not promote a plain value into one.
    #[test]
    fn expansion_references_are_detected() {
        assert!(has_expansion_reference(r"%USERPROFILE%\bin"));
        assert!(has_expansion_reference(r"C:\tools;%JAVA_HOME%\bin"));
        assert!(has_expansion_reference(r"%LOCALAPPDATA%\cudamgr\bin"));
        assert!(has_expansion_reference(r"C:\a;%A%%B%"));

        // Literal percent signs: a lone one, a doubled pair, or unterminated.
        assert!(!has_expansion_reference(r"C:\tools\100%"));
        assert!(!has_expansion_reference(r"C:\tools\a%%b"));
        assert!(!has_expansion_reference("%UNTERMINATED"));
        assert!(!has_expansion_reference(r"C:\Windows\system32;C:\Windows"));
        assert!(!has_expansion_reference(""));
    }
}
