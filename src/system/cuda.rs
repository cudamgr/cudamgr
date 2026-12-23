use crate::error::{CudaMgrResult, SystemError};
use crate::system::timestamp::Timestamp;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CudaInstallation {
    pub version: String,
    pub install_path: PathBuf,
    pub toolkit_path: PathBuf,
    pub runtime_version: Option<String>,
    pub driver_version: Option<String>,
    pub install_date: Timestamp,
    pub size_bytes: u64,
    pub is_active: bool,
    pub components: Vec<CudaComponent>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CudaComponent {
    pub name: String,
    pub version: String,
    pub path: PathBuf,
    pub required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum CudaVersion {
    Specific(String),
    Latest,
    LatestLts,
}

/// Information about detected CUDA installations on the system
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CudaDetectionResult {
    pub installations: Vec<CudaInstallation>,
    pub conflicts: Vec<CudaConflict>,
    pub system_cuda: Option<SystemCudaInfo>,
}

/// Information about system-wide CUDA installation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemCudaInfo {
    pub nvcc_version: Option<String>,
    pub nvcc_path: Option<PathBuf>,
    pub runtime_version: Option<String>,
    pub driver_version: Option<String>,
}

/// Represents a conflict between CUDA installations
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CudaConflict {
    pub conflict_type: ConflictType,
    pub description: String,
    pub affected_installations: Vec<String>,
    pub resolution_suggestion: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ConflictType {
    MultipleVersionsInPath,
    EnvironmentVariableMismatch,
    SystemPackageConflict,
    SymlinkConflict,
}

impl CudaInstallation {
    pub fn new(version: String, install_path: PathBuf) -> Self {
        let toolkit_path = install_path.join("bin");

        Self {
            version,
            install_path,
            toolkit_path,
            runtime_version: None,
            driver_version: None,
            install_date: Timestamp::now(),
            size_bytes: 0,
            is_active: false,
            components: Vec::new(),
        }
    }

    /// Detect CUDA installation from a given path
    pub fn detect_from_path(path: &Path) -> CudaMgrResult<Option<Self>> {
        if !path.exists() {
            return Ok(None);
        }

        let bin_path = path.join("bin");
        let nvcc_path = bin_path.join(if cfg!(windows) { "nvcc.exe" } else { "nvcc" });

        if !nvcc_path.exists() {
            return Ok(None);
        }

        // Get version from nvcc
        let version = Self::get_nvcc_version(&nvcc_path)?;
        let mut installation = Self::new(version, path.to_path_buf());

        // Detect components
        installation.components = Self::detect_components(path)?;

        // Calculate size
        installation.size_bytes = Self::calculate_directory_size(path)?;

        // Try to get install date from directory metadata
        if let Ok(metadata) = fs::metadata(path) {
            if let Ok(created) = metadata.created() {
                installation.install_date = Timestamp::from_system_time(created);
            }
        }

        Ok(Some(installation))
    }

    /// Get NVCC version from the executable
    fn get_nvcc_version(nvcc_path: &Path) -> CudaMgrResult<String> {
        let output = Command::new(nvcc_path)
            .arg("--version")
            .output()
            .map_err(|e| SystemError::CommandExecution(format!("Failed to run nvcc: {}", e)))?;

        if !output.status.success() {
            return Err(SystemError::CommandExecution("nvcc --version failed".to_string()).into());
        }

        // "Cuda compilation tools, release 11.8, V11.8.89". The parser lives in
        // `path_shadow` because that module also has to read the release of an
        // `nvcc` it did not install, and two copies of this would drift.
        let output_str = String::from_utf8_lossy(&output.stdout);
        super::path_shadow::parse_release(&output_str).ok_or_else(|| {
            SystemError::ParseError("Could not parse NVCC version".to_string()).into()
        })
    }

    /// Detect CUDA components in the installation
    fn detect_components(install_path: &Path) -> CudaMgrResult<Vec<CudaComponent>> {
        let mut components = Vec::new();

        // Platform-aware component paths
        // On Windows: binaries in bin/, libraries in lib/x64/
        // On Linux: binaries in bin/, libraries in lib64/
        let essential_components: Vec<(&str, String, bool)> = if cfg!(windows) {
            vec![
                ("NVCC Compiler", "bin/nvcc.exe".to_string(), true),
                ("CUDA Runtime", "bin/cudart64_12.dll".to_string(), true),
                ("CUDA Driver API", "lib/x64/cuda.lib".to_string(), false),
                ("cuBLAS", "lib/x64/cublas.lib".to_string(), false),
                ("cuFFT", "lib/x64/cufft.lib".to_string(), false),
                ("cuRAND", "lib/x64/curand.lib".to_string(), false),
                ("cuSPARSE", "lib/x64/cusparse.lib".to_string(), false),
                ("NPP", "lib/x64/nppial.lib".to_string(), false),
            ]
        } else {
            vec![
                ("NVCC Compiler", "bin/nvcc".to_string(), true),
                ("CUDA Runtime", "lib64/libcudart.so".to_string(), true),
                ("CUDA Driver API", "lib64/libcuda.so".to_string(), false),
                ("cuBLAS", "lib64/libcublas.so".to_string(), false),
                ("cuFFT", "lib64/libcufft.so".to_string(), false),
                ("cuRAND", "lib64/libcurand.so".to_string(), false),
                ("cuSPARSE", "lib64/libcusparse.so".to_string(), false),
                ("NPP", "lib64/libnpp.so".to_string(), false),
            ]
        };

        for (name, relative_path, required) in &essential_components {
            let component_path = install_path.join(relative_path);

            // For runtime DLLs on Windows, also check for versioned variants
            // e.g., cudart64_12.dll might be cudart64_11.dll for older versions
            let final_path = if !component_path.exists()
                && cfg!(windows)
                && relative_path.contains("cudart64_12")
            {
                // Try common version suffixes
                let parent = component_path.parent().unwrap_or(install_path);
                let alt_names = ["cudart64_11.dll", "cudart64.dll", "cudart.dll"];
                alt_names
                    .iter()
                    .map(|n| parent.join(n))
                    .find(|p| p.exists())
                    .unwrap_or(component_path)
            } else {
                component_path
            };

            components.push(CudaComponent {
                name: name.to_string(),
                version: "unknown".to_string(),
                path: final_path,
                required: *required,
            });
        }

        Ok(components)
    }

    /// Calculate total size of installation directory
    fn calculate_directory_size(path: &Path) -> CudaMgrResult<u64> {
        // One walk, shared with `gc`, `list` and `doctor`, and it never follows a symlink.
        //
        // The walk that used to live here followed them, and a real toolkit layout is made
        // of them: on Arch, `/opt/cuda` has `include -> targets/x86_64-linux/include`,
        // `lib -> lib64` and `lib64 -> targets/x86_64-linux/lib`, so every byte under
        // `targets/` was counted three times. Measured on 2026-12-24: 17.5 GB reported
        // against `du -sb`'s 6.39 GB for the same tree. A tree whose `lib64` points at `.`
        // is worse than wrong: the walk recurses until the kernel's 40-link limit, so a
        // 2 MB fixture was reported as 78.2 MB, and the answer depended on the kernel's
        // patience rather than on the tree.
        Ok(crate::fsutil::tree_bytes(path))
    }

    /// Detect all CUDA installations on the system
    pub fn detect_all_installations() -> CudaMgrResult<CudaDetectionResult> {
        let mut installations = Vec::new();
        let mut conflicts = Vec::new();

        // Common CUDA installation paths, deduplicated so that a path listed
        // both statically (e.g. /opt/cuda) and via CUDA_PATH only shows once.
        let common_paths = Self::dedupe_paths(Self::get_common_cuda_paths());

        for path in common_paths {
            if let Some(installation) = Self::detect_from_path(&path)? {
                installations.push(installation);
            }
        }

        // Detect system CUDA (from PATH)
        let system_cuda = Self::detect_system_cuda()?;

        // Detect conflicts
        conflicts.extend(Self::detect_conflicts(&installations, &system_cuda)?);

        Ok(CudaDetectionResult {
            installations,
            conflicts,
            system_cuda,
        })
    }

    /// Drop duplicate and nested candidate paths, preserving discovery order.
    ///
    /// Two spellings of the same directory (`/opt/cuda` from the built-in list
    /// and again from `CUDA_PATH`, or `/usr/local/cuda` symlinked to
    /// `/usr/local/cuda-12.6`) must not be reported as two installations.
    fn dedupe_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
        let mut seen: Vec<PathBuf> = Vec::new();
        let mut out: Vec<PathBuf> = Vec::new();

        for path in paths {
            // Canonicalize when possible; fall back to the raw path for
            // entries that do not exist yet or are inaccessible.
            let key = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            out.push(path);
        }

        out
    }

    /// Get common CUDA installation paths for the current platform.
    fn get_common_cuda_paths() -> Vec<PathBuf> {
        // `vars_os` rather than `vars`: `vars` panics on a value that is not
        // valid Unicode, and a `PATH`/`ProgramFiles` with one odd entry would
        // abort discovery instead of skipping it.
        let environment: Vec<(String, String)> = std::env::vars_os()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().into_owned(),
                    value.to_string_lossy().into_owned(),
                )
            })
            .collect();
        Self::common_cuda_paths(&environment)
    }

    /// Candidates for the current platform, with the environment injected.
    ///
    /// The environment is a parameter so the Windows candidates can be checked
    /// on the Linux host that has no `ProgramFiles` and no NVIDIA variables; the
    /// production entry point above passes the real one.
    fn common_cuda_paths(environment: &[(String, String)]) -> Vec<PathBuf> {
        let mut paths = Vec::new();

        #[cfg(target_os = "linux")]
        {
            // Standard Linux paths
            paths.extend([
                PathBuf::from("/usr/local/cuda"),
                PathBuf::from("/opt/cuda"),
                PathBuf::from("/usr/cuda"),
            ]);

            // Version-specific paths
            for version in [
                "12.3", "12.2", "12.1", "12.0", "11.8", "11.7", "11.6", "11.5", "11.4", "11.3",
                "11.2", "11.1", "11.0",
            ] {
                paths.push(PathBuf::from(format!("/usr/local/cuda-{}", version)));
                paths.push(PathBuf::from(format!("/opt/cuda-{}", version)));
            }
        }

        #[cfg(target_os = "windows")]
        {
            paths.extend(windows_cuda_paths(environment));
            // The registry is the authoritative list: it survives a variable
            // someone deleted, and it names the directory even when the
            // toolkit was installed outside `%ProgramFiles%`.
            paths.extend(registered_cuda_paths());
        }

        if let Some(cuda_home) = env_value(environment, "CUDA_HOME") {
            paths.push(PathBuf::from(cuda_home));
        }
        if let Some(cuda_path) = env_value(environment, "CUDA_PATH") {
            paths.push(PathBuf::from(cuda_path));
        }

        paths
    }

    /// Detect system-wide CUDA installation (from PATH)
    fn detect_system_cuda() -> CudaMgrResult<Option<SystemCudaInfo>> {
        // Try to find nvcc in PATH
        // Resolved to an absolute path first: on Windows a bare name lets
        // CreateProcessW search the working directory for `nvcc.exe`
        // (see `system::executable`).
        let nvcc_output = super::executable::require("nvcc")
            .ok()
            .and_then(|mut command| command.arg("--version").output().ok());

        let (nvcc_version, nvcc_path) = if let Some(output) = nvcc_output {
            if output.status.success() {
                let version_str = String::from_utf8_lossy(&output.stdout);
                let version = Self::parse_nvcc_version_output(&version_str)?;

                // Try to find nvcc path
                let path = Self::lookup_tool_path("nvcc");

                (Some(version), path)
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        if nvcc_version.is_none() && nvcc_path.is_none() {
            return Ok(None);
        }

        Ok(Some(SystemCudaInfo {
            nvcc_version,
            nvcc_path,
            runtime_version: None, // Could be enhanced to detect runtime version
            driver_version: None,  // Could be enhanced to detect driver version
        }))
    }

    /// Ask the shell's own lookup tool where `name` lives.
    ///
    /// `where`/`which` are themselves resolved to an absolute path first: a bare
    /// name would let `CreateProcessW` search the working directory (see
    /// [`super::executable`]).
    fn lookup_tool_path(name: &str) -> Option<PathBuf> {
        let lookup = if cfg!(windows) { "where" } else { "which" };
        let mut command = super::executable::require(lookup).ok()?;
        let output = command.arg(name).output().ok()?;
        if !output.status.success() {
            return None;
        }
        first_tool_path(&String::from_utf8_lossy(&output.stdout))
    }

    /// Parse NVCC version from command output
    fn parse_nvcc_version_output(output: &str) -> CudaMgrResult<String> {
        for line in output.lines() {
            if line.contains("release") {
                if let Some(version_part) = line.split("release ").nth(1) {
                    if let Some(version) = version_part.split(',').next() {
                        return Ok(version.trim().to_string());
                    }
                }
            }
        }
        Err(SystemError::ParseError("Could not parse NVCC version from output".to_string()).into())
    }

    /// Detect conflicts between CUDA installations
    fn detect_conflicts(
        installations: &[CudaInstallation],
        system_cuda: &Option<SystemCudaInfo>,
    ) -> CudaMgrResult<Vec<CudaConflict>> {
        let mut conflicts = Vec::new();

        // Check for multiple versions in PATH
        if installations.len() > 1 && system_cuda.is_some() {
            let versions: Vec<String> = installations.iter().map(|i| i.version.clone()).collect();
            let paths: Vec<String> = installations
                .iter()
                .map(|i| i.install_path.display().to_string())
                .collect();

            let description = format!(
                "Multiple CUDA versions detected on system. Found at:\n    - {}",
                paths.join("\n    - ")
            );

            conflicts.push(CudaConflict {
                conflict_type: ConflictType::MultipleVersionsInPath,
                description,
                affected_installations: versions,
                resolution_suggestion:
                    "Use cudamgr to manage CUDA versions and ensure only one is active".to_string(),
            });
        }

        // Check for environment variable mismatches
        if let Ok(cuda_home) = std::env::var("CUDA_HOME") {
            let cuda_home_path = PathBuf::from(cuda_home);
            let matching_installation = installations
                .iter()
                .find(|inst| inst.install_path == cuda_home_path);

            if matching_installation.is_none() && !installations.is_empty() {
                conflicts.push(CudaConflict {
                    conflict_type: ConflictType::EnvironmentVariableMismatch,
                    description:
                        "CUDA_HOME points to different installation than detected versions"
                            .to_string(),
                    affected_installations: vec!["CUDA_HOME".to_string()],
                    resolution_suggestion: "Update CUDA_HOME to point to desired CUDA installation"
                        .to_string(),
                });
            }
        }

        Ok(conflicts)
    }

    pub fn is_valid(&self) -> bool {
        self.install_path.exists()
            && self.toolkit_path.exists()
            && !self
                .components
                .iter()
                .filter(|c| c.required)
                .any(|c| !c.path.exists())
    }

    pub fn get_nvcc_path(&self) -> PathBuf {
        self.toolkit_path
            .join(if cfg!(windows) { "nvcc.exe" } else { "nvcc" })
    }

    pub fn get_lib_path(&self) -> PathBuf {
        if cfg!(windows) {
            self.install_path.join("lib").join("x64")
        } else {
            self.install_path.join("lib64")
        }
    }
}

impl std::fmt::Display for CudaVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CudaVersion::Specific(v) => write!(f, "{}", v),
            CudaVersion::Latest => write!(f, "latest"),
            CudaVersion::LatestLts => write!(f, "latest-lts"),
        }
    }
}

/// A non-empty environment value, matched without regard to case.
///
/// Windows spells these `ProgramFiles` and `CUDA_PATH_V12_6`, but the process
/// block may hold any casing, and an uninstalled toolkit leaves its variable
/// present with an empty value, which is not a candidate directory.
fn env_value(environment: &[(String, String)], name: &str) -> Option<String> {
    environment
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim())
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// Toolkit directories named by `CUDA_PATH_V12_6`-style variables, in a stable
/// order.
///
/// NVIDIA's Windows installer records one variable per installed toolkit and
/// points `CUDA_PATH` at whichever was installed last, so discovery that read
/// only `CUDA_PATH` reported a single toolkit on a machine with 11.8 and 12.6
/// installed side by side. The value is the directory the installer chose, which
/// catches a toolkit placed outside `%ProgramFiles%`.
#[cfg(any(windows, test))]
fn versioned_cuda_paths(environment: &[(String, String)]) -> Vec<PathBuf> {
    let mut named: Vec<(&String, &String)> = environment
        .iter()
        .map(|(key, value)| (key, value))
        .filter(|(key, _)| key.to_ascii_uppercase().starts_with("CUDA_PATH_V"))
        .filter(|(_, value)| !value.trim().is_empty())
        .collect();
    // The process environment has no meaningful order; sorting keeps `list`
    // from reordering the same machine between runs.
    named.sort_by_key(|(key, _)| key.to_ascii_uppercase());

    let mut paths: Vec<PathBuf> = Vec::new();
    for (_, value) in named {
        let path = PathBuf::from(value.trim());
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// Windows candidates that need nothing but the environment.
///
/// The hard-coded `v12.3 … v11.0` list stops where CudaMgr's own knowledge
/// stopped, so a toolkit the installer put in a custom directory was invisible;
/// the versioned variables cover exactly that case.
#[cfg(any(windows, test))]
fn windows_cuda_paths(environment: &[(String, String)]) -> Vec<PathBuf> {
    let mut paths = Vec::new();

    if let Some(program_files) = env_value(environment, "ProgramFiles") {
        let toolkit_root = PathBuf::from(program_files)
            .join("NVIDIA GPU Computing Toolkit")
            .join("CUDA");
        paths.push(toolkit_root.clone());
        for version in [
            "v12.3", "v12.2", "v12.1", "v12.0", "v11.8", "v11.7", "v11.6", "v11.5", "v11.4",
            "v11.3", "v11.2", "v11.1", "v11.0",
        ] {
            paths.push(toolkit_root.join(version));
        }
    }

    paths.extend(versioned_cuda_paths(environment));
    paths
}

/// Toolkit roots recorded under `HKLM\SOFTWARE\NVIDIA Corporation\...\CUDA`.
///
/// This is the only source that survives a deleted `CUDA_PATH_V*` variable, and
/// NVIDIA documents `InstallDir` as authoritative. A 64-bit process reads the
/// 64-bit view of `SOFTWARE`, which is where the installer writes.
#[cfg(target_os = "windows")]
fn registered_cuda_paths() -> Vec<PathBuf> {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    let mut paths = Vec::new();
    let Ok(root) = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\NVIDIA Corporation\GPU Computing Toolkit\CUDA")
    else {
        return paths;
    };
    for name in root.enum_keys().flatten() {
        let Ok(toolkit) = root.open_subkey(&name) else {
            continue;
        };
        let Ok(install_dir) = toolkit.get_value::<String, _>("InstallDir") else {
            continue;
        };
        if !install_dir.trim().is_empty() {
            paths.push(PathBuf::from(install_dir));
        }
    }
    paths
}

/// The first usable path in `where`/`which` output.
///
/// Both tools print **one match per line**. The previous code trimmed the whole
/// blob and stored it as a single `PathBuf`, which can never name a file:
/// `"C:\\a\\nvcc.exe\r\nC:\\b\\nvcc.exe"` is one unopenable path, so every
/// `exists()` check on the recorded location answered "no". Prefer the first line
/// that really exists, and fall back to the first well-formed line so the report
/// still names a location after the file has been removed.
fn first_tool_path(stdout: &str) -> Option<PathBuf> {
    let mut first: Option<PathBuf> = None;
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.contains('\0') {
            continue;
        }
        let candidate = PathBuf::from(trimmed);
        if candidate.is_file() {
            return Some(candidate);
        }
        if first.is_none() {
            first = Some(candidate);
        }
    }
    first
}

#[cfg(test)]
mod dedupe_tests {
    use super::*;

    /// `where`/`which` print one match per line. Treating the blob as one path
    /// produced a `PathBuf` that could never exist, so the recorded nvcc location
    /// was wrong as soon as two toolchains were on PATH.
    #[test]
    fn lookup_output_is_parsed_one_line_at_a_time() {
        let fixture = "C:\\Program Files\\NVIDIA GPU Computing Toolkit\\CUDA\\v12.6\\bin\\nvcc.exe\r\nC:\\Users\\me\\.cudamgr\\versions\\12.6.3\\bin\\nvcc.exe\r\n";

        let parsed = first_tool_path(fixture).expect("a path");

        assert_eq!(
            parsed,
            PathBuf::from(r"C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.6\bin\nvcc.exe")
        );
        assert!(!parsed.to_string_lossy().contains('\n'), "{parsed:?}");
        assert!(!parsed.to_string_lossy().contains('\r'), "{parsed:?}");
    }

    #[test]
    fn an_existing_path_wins_over_an_earlier_stale_one() {
        let dir = std::env::temp_dir().join(format!("cudamgr_where_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let real = dir.join("nvcc.exe");
        std::fs::write(&real, b"").expect("write fake nvcc");

        let fixture = format!("/stale/nvcc.exe\n{}\n", real.display());

        assert_eq!(first_tool_path(&fixture), Some(real));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_lookup_output_has_no_path() {
        assert_eq!(first_tool_path(""), None);
        assert_eq!(first_tool_path("\r\n\r\n"), None);
    }

    #[test]
    fn dedupe_paths_removes_exact_repeats() {
        let paths = vec![
            PathBuf::from("/opt/cuda"),
            PathBuf::from("/opt/cuda"),
            PathBuf::from("/usr/cuda"),
        ];

        let deduped = CudaInstallation::dedupe_paths(paths);

        assert_eq!(
            deduped,
            vec![PathBuf::from("/opt/cuda"), PathBuf::from("/usr/cuda")]
        );
    }

    #[test]
    fn dedupe_paths_collapses_symlinked_spellings() {
        let base = std::env::temp_dir().join(format!("cudamgr_dedupe_{}", std::process::id()));
        let real = base.join("cuda-12.6");
        let link = base.join("cuda");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&real).expect("create temp dir");

        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, &link).expect("create symlink");
        #[cfg(not(unix))]
        std::fs::create_dir_all(&link).expect("create dir");

        let deduped = CudaInstallation::dedupe_paths(vec![real.clone(), link.clone()]);

        // On unix the symlink resolves to `real`, so only the first entry stays.
        let expected_len = if cfg!(unix) { 1 } else { 2 };
        assert_eq!(deduped.len(), expected_len, "got: {deduped:?}");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn dedupe_paths_preserves_discovery_order() {
        let paths = vec![
            PathBuf::from("/b"),
            PathBuf::from("/a"),
            PathBuf::from("/b"),
        ];

        let deduped = CudaInstallation::dedupe_paths(paths);

        assert_eq!(deduped, vec![PathBuf::from("/b"), PathBuf::from("/a")]);
    }
}

#[cfg(test)]
mod windows_candidate_tests {
    use super::*;

    fn environment() -> Vec<(String, String)> {
        [
            ("ProgramFiles", r"C:\Program Files"),
            (
                "CUDA_PATH",
                r"C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.6",
            ),
            (
                "CUDA_PATH_V12_6",
                r"C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.6",
            ),
            ("CUDA_PATH_V11_8", r"D:\cuda\v11.8"),
            // An uninstalled toolkit leaves the variable behind, empty.
            ("CUDA_PATH_V9_9", "   "),
            ("PATH", r"C:\Windows\system32"),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
    }

    /// NVIDIA writes one `CUDA_PATH_V<x>_<y>` per installed toolkit, and
    /// `CUDA_PATH` names only the last one installed. Reading just `CUDA_PATH`
    /// reported one toolkit on a machine that had two.
    #[test]
    fn versioned_variables_are_discovered() {
        let paths = versioned_cuda_paths(&environment());

        assert_eq!(
            paths,
            vec![
                PathBuf::from(r"D:\cuda\v11.8"),
                PathBuf::from(r"C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.6"),
            ],
            "the versioned variables, sorted and without the empty one"
        );
    }

    /// A toolkit the installer placed outside `%ProgramFiles%` is only visible
    /// through its variable; the hard-coded `v12.3 … v11.0` list cannot name it.
    #[test]
    fn windows_candidates_cover_the_conventional_tree_and_the_variables() {
        // Compare as one spelling with `/`: the components are the platform's,
        // so `join` on a Linux host mixes separators into the same directories.
        let found: Vec<String> = windows_cuda_paths(&environment())
            .iter()
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .collect();

        assert!(
            found.contains(&"C:/Program Files/NVIDIA GPU Computing Toolkit/CUDA".to_string()),
            "{found:?}"
        );
        assert!(
            found.contains(&"C:/Program Files/NVIDIA GPU Computing Toolkit/CUDA/v12.3".to_string()),
            "the built-in list stays as a last resort"
        );
        assert!(
            found.contains(&"C:/Program Files/NVIDIA GPU Computing Toolkit/CUDA/v12.6".to_string()),
            "a version newer than the built-in list must be found: {found:?}"
        );
        assert!(
            found.contains(&"D:/cuda/v11.8".to_string()),
            "a custom install directory must be found: {found:?}"
        );
        assert!(
            !found.iter().any(|path| path.trim().is_empty()),
            "an empty variable is not a candidate: {found:?}"
        );
    }

    /// `ProgramFiles` is spelled with any casing in a real process block, and a
    /// variable whose value is blank must not become a relative `PathBuf`.
    #[test]
    fn env_lookup_ignores_case_and_blank_values() {
        let environment = vec![
            ("PROGRAMFILES".to_string(), r"D:\apps".to_string()),
            ("CUDA_HOME".to_string(), "  ".to_string()),
        ];

        assert_eq!(
            env_value(&environment, "ProgramFiles").as_deref(),
            Some(r"D:\apps")
        );
        assert_eq!(env_value(&environment, "CUDA_HOME"), None);
        assert_eq!(env_value(&environment, "CUDA_PATH"), None);
    }
}
