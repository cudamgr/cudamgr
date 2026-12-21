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
/// `PATH`, so the original type is honoured, and a plain value that genuinely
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
                // winreg 0.56 borrows the bytes instead of owning them, so the
                // buffer this function built is handed over rather than cloned.
                bytes: std::borrow::Cow::Owned(bytes),
                vtype: REG_EXPAND_SZ,
            },
        )
    } else {
        env.set_value("Path", &value)
    }
}

/// The process `PATH` as entries.
///
/// `var_os` rather than `var`: `var` returns `NotUnicode` as soon as one entry is
/// not valid UTF-8, and `unwrap_or_default()` then reported an **empty** `PATH`
///, a machine with a single odd directory in `PATH` looked like one with none.
fn process_path_entries() -> Vec<PathBuf> {
    std::env::var_os("PATH")
        .map(|value| std::env::split_paths(&value).collect())
        .unwrap_or_default()
}

/// A `PATH` entry reduced to the parts Windows ignores when comparing.
///
/// Windows is case-insensitive, treats `/` and `\` alike, and does not care
/// about a trailing separator, none of which `Path` equality does. The verbatim
/// `\\?\` prefix is stripped too, because `canonicalize` returns it on Windows
/// and the raw path it came from does not carry it.
fn normalised_path(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\");
    let mut text = if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{}", rest)
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text
    };
    while text.len() > 1 && text.ends_with('\\') {
        text.pop();
    }
    text.to_lowercase()
}

/// Whether two `PATH` entries name the same directory.
///
/// On Unix the comparison stays byte-exact. `/opt/cuda` and `/opt/CUDA` are two
/// directories, and the canonicalised tie-break in `is_cuda_in_path` handles
/// symlinked toolkits.
fn same_path_entry(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        normalised_path(a) == normalised_path(b)
    } else {
        a == b
    }
}

/// Registry entries followed by the ones only the running shell has.
///
/// Registry order is deliberate: a user who edited `PATH` by hand expects their
/// own ordering to survive, and the shell's copy is the one that is already
/// stale.
#[cfg(any(windows, test))]
fn merge_path_entries(registry: Vec<PathBuf>, process: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut merged = registry;
    for entry in process {
        if !merged
            .iter()
            .any(|existing| normalised_path(existing) == normalised_path(&entry))
        {
            merged.push(entry);
        }
    }
    merged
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

    /// Get current user `PATH` entries.
    ///
    /// On Windows this answers "will a new terminal **or** this shell see it":
    /// the registry is what a new terminal inherits, and the process environment
    /// is what the shell that ran `use` still holds. Reading only the registry
    /// made `use` print "added to your user PATH" and `current`, from the same
    /// shell, in the same second, answer "not on PATH", because the write lands
    /// in `HKCU\Environment` and the running process's copy never changes.
    pub fn get_current_path(&self) -> CudaMgrResult<Vec<PathBuf>> {
        #[cfg(windows)]
        {
            let path_value: String = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
                .open_subkey("Environment")
                .and_then(|e| e.get_value("Path"))
                .unwrap_or_default();
            let registry: Vec<PathBuf> = path_value
                .split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .collect();
            Ok(merge_path_entries(registry, process_path_entries()))
        }
        #[cfg(not(windows))]
        {
            Ok(process_path_entries())
        }
    }

    /// Check if CUDA path is in user PATH.
    pub fn is_cuda_in_path(&self, cuda_bin_path: &Path) -> CudaMgrResult<bool> {
        let paths = self.get_current_path()?;

        // Compare spellings first: the renderer emits `C:/…/bin`, the registry
        // stores `C:\…\bin`, and `Path` equality sees two unrelated strings.
        if paths
            .iter()
            .any(|entry| same_path_entry(entry, cuda_bin_path))
        {
            return Ok(true);
        }

        // Spelling is not the whole story: a toolkit reached through a symlink or
        // a junction (`/usr/local/cuda` → `/usr/local/cuda-12.6`) only compares
        // equal after both sides are resolved, and `canonicalize` is also what
        // collapses `..` in an entry someone wrote by hand.
        let Ok(canonical) = cuda_bin_path.canonicalize() else {
            return Ok(false);
        };
        Ok(paths
            .iter()
            .filter_map(|entry| entry.canonicalize().ok())
            .any(|entry| entry == canonical))
    }
}

impl Default for PathManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{has_expansion_reference, merge_path_entries, normalised_path};
    use std::path::{Path, PathBuf};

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

    /// The renderer emits `C:/…/bin`, the registry stores `C:\…\bin`, and
    /// `canonicalize` returns `\\?\C:\…` on Windows. Comparing those as
    /// `Path`s never matched, so `use` reported the entry it had just written as
    /// missing from `PATH`.
    #[test]
    fn windows_path_spellings_reduce_to_one_form() {
        assert_eq!(
            normalised_path(Path::new("C:/Users/me/.cudamgr/versions/12.6.3/bin")),
            normalised_path(Path::new(r"C:\Users\me\.cudamgr\versions\12.6.3\bin"))
        );
        // Case and a trailing separator are not part of the directory's name.
        assert_eq!(
            normalised_path(Path::new(r"\\?\C:\Tools\bin\")),
            normalised_path(Path::new(r"c:\tools\bin"))
        );
        // `canonicalize` turns a UNC path into `\\?\UNC\server\…`; the raw
        // registry value is `\\server\…`.
        assert_eq!(
            normalised_path(Path::new(r"\\?\UNC\server\share\bin")),
            normalised_path(Path::new(r"\\server\share\bin"))
        );
        // A prefix must not collapse two different directories into one.
        assert_ne!(
            normalised_path(Path::new(r"C:\Tools\bin")),
            normalised_path(Path::new(r"C:\Tools\bin64"))
        );
        assert_ne!(
            normalised_path(Path::new(r"C:\Tools\bin\x64")),
            normalised_path(Path::new(r"C:\Tools\bin"))
        );
    }

    /// `use` writes `HKCU\Environment`; the shell that ran it keeps its own copy
    /// for the rest of the session. Reading only the registry made the second
    /// command in the same window contradict the first.
    #[test]
    fn the_registry_and_the_running_shell_are_read_as_one_list() {
        let registry = vec![
            PathBuf::from(r"C:\Users\me\.cudamgr\versions\12.6.3\bin"),
            PathBuf::from(r"C:\Windows\system32"),
        ];
        let process = vec![
            // The same directory, spelled the way the renderer emits it.
            PathBuf::from("c:/users/me/.cudamgr/versions/12.6.3/bin"),
            PathBuf::from(r"C:\Program Files\Git\cmd"),
        ];

        assert_eq!(
            merge_path_entries(registry, process),
            vec![
                PathBuf::from(r"C:\Users\me\.cudamgr\versions\12.6.3\bin"),
                PathBuf::from(r"C:\Windows\system32"),
                PathBuf::from(r"C:\Program Files\Git\cmd"),
            ],
            "the registry list keeps its order; only genuinely new entries are appended"
        );
    }
}
