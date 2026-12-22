use crate::error::{CudaMgrResult, SystemError};
use serde::{Deserialize, Serialize};
use std::process::Command;

/// Compiler information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompilerInfo {
    pub name: String,
    pub version: String,
    pub is_compatible: bool,
    pub path: Option<String>,
    pub is_in_path: bool,
}

/// The answer to "can this GCC build for that CUDA line", with the reason kept.
///
/// Four answers rather than a bool, because two of them are not verdicts: a
/// compiler newer than anything measured is "not tested", and saying
/// "incompatible" there is how a project ends up telling people to downgrade a
/// compiler that works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GccVerdict {
    /// Inside the band this project documents or has measured for that line.
    Supported,
    /// Older than the line accepts at all.
    TooOld { minimum: u32 },
    /// Newer than the documented ceiling for a line this project has a table for.
    TooNew { line: String, documented_max: u32 },
    /// Newer than anything measured for this line, and no table to consult.
    Untested { line: String, measured_through: u32 },
    /// The installed version string could not be read.
    Unknown,
}

impl CompilerInfo {
    /// Create a new CompilerInfo instance
    pub fn new(
        name: String,
        version: String,
        is_compatible: bool,
        path: Option<String>,
        is_in_path: bool,
    ) -> Self {
        Self {
            name,
            version,
            is_compatible,
            path,
            is_in_path,
        }
    }

    /// Detect available compilers
    pub fn detect() -> CudaMgrResult<Vec<Self>> {
        let mut compilers = Vec::new();

        // Detect GCC on Linux/macOS
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Ok(gcc_info) = Self::detect_gcc() {
            compilers.push(gcc_info);
        }

        // Detect Clang on Linux/macOS
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Ok(clang_info) = Self::detect_clang() {
            compilers.push(clang_info);
        }

        // Detect MSVC on Windows
        #[cfg(target_os = "windows")]
        if let Ok(msvc_info) = Self::detect_msvc() {
            compilers.push(msvc_info);
        }

        Ok(compilers)
    }

    /// Detect GCC compiler
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn detect_gcc() -> CudaMgrResult<Self> {
        let output = Command::new("gcc")
            .arg("--version")
            .output()
            .map_err(|e| SystemError::CompilerDetection(format!("Failed to run gcc: {}", e)))?;

        if !output.status.success() {
            return Err(SystemError::CompilerDetection("gcc command failed".to_string()).into());
        }

        let output_str = String::from_utf8(output.stdout)
            .map_err(|e| SystemError::CompilerDetection(format!("Invalid gcc output: {}", e)))?;

        let version = Self::parse_gcc_version(&output_str)?;
        let is_compatible = Self::is_gcc_compatible(&version);

        // Get gcc path
        let path = Self::get_command_path("gcc");

        Ok(Self::new(
            "GCC".to_string(),
            version,
            is_compatible,
            path,
            true,
        ))
    }

    /// Detect Clang compiler
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn detect_clang() -> CudaMgrResult<Self> {
        let output = Command::new("clang")
            .arg("--version")
            .output()
            .map_err(|e| SystemError::CompilerDetection(format!("Failed to run clang: {}", e)))?;

        if !output.status.success() {
            return Err(SystemError::CompilerDetection("clang command failed".to_string()).into());
        }

        let output_str = String::from_utf8(output.stdout)
            .map_err(|e| SystemError::CompilerDetection(format!("Invalid clang output: {}", e)))?;

        let version = Self::parse_clang_version(&output_str)?;
        let is_compatible = Self::is_clang_compatible(&version);

        // Get clang path
        let path = Self::get_command_path("clang");

        Ok(Self::new(
            "Clang".to_string(),
            version,
            is_compatible,
            path,
            true,
        ))
    }

    /// Detect MSVC compiler on Windows
    #[cfg(target_os = "windows")]
    fn detect_msvc() -> CudaMgrResult<Self> {
        // 1. Try to detect Visual Studio Build Tools via `cl` command first (PATH check)
        if let Some(info) = Self::detect_msvc_from_path() {
            return Ok(info);
        }

        // 2. If not in PATH, try to find it via Visual Studio installation
        if let Ok(Some(vs_info)) = super::visual_studio::VisualStudioInfo::detect() {
            if vs_info.has_cpp_tools {
                // Construct path to cl.exe
                // Path format: <InstallPath>\VC\Tools\MSVC\<Version>\bin\Hostx64\x64\cl.exe
                let vc_path = vs_info.install_path.join("VC").join("Tools").join("MSVC");

                if vc_path.exists() {
                    // Find the latest version directory
                    if let Ok(entries) = std::fs::read_dir(&vc_path) {
                        let mut versions: Vec<_> = entries
                            .filter_map(|e| e.ok())
                            .filter(|e| e.path().is_dir())
                            .map(|e| e.file_name().to_string_lossy().to_string())
                            .collect();

                        // Sort to get latest version (compare full semantic version)
                        versions.sort_by(|a, b| {
                            let parts_a: Vec<u32> =
                                a.split('.').filter_map(|s| s.parse().ok()).collect();
                            let parts_b: Vec<u32> =
                                b.split('.').filter_map(|s| s.parse().ok()).collect();
                            let max_len = parts_a.len().max(parts_b.len());
                            for i in 0..max_len {
                                let va = parts_a.get(i).unwrap_or(&0);
                                let vb = parts_b.get(i).unwrap_or(&0);
                                match vb.cmp(va) {
                                    std::cmp::Ordering::Equal => continue,
                                    other => return other, // Descending
                                }
                            }
                            std::cmp::Ordering::Equal
                        });

                        if let Some(latest_ver) = versions.first() {
                            let cl_path = vc_path
                                .join(latest_ver)
                                .join("bin")
                                .join("Hostx64")
                                .join("x64")
                                .join("cl.exe");

                            if cl_path.exists() {
                                // Run this specific cl.exe to get details
                                let output = Command::new(&cl_path).output().map_err(|e| {
                                    SystemError::CompilerDetection(format!(
                                        "Failed to run absolute cl.exe: {}",
                                        e
                                    ))
                                })?;

                                let output_str = String::from_utf8_lossy(&output.stderr);
                                if output_str.contains("Microsoft") {
                                    let version = Self::parse_msvc_version(&output_str)?;
                                    let is_compatible = Self::is_msvc_compatible(&version);

                                    return Ok(Self::new(
                                        "MSVC".to_string(),
                                        version,
                                        is_compatible,
                                        Some(cl_path.to_string_lossy().to_string()),
                                        false,
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }

        Err(SystemError::CompilerDetection("MSVC not found".to_string()).into())
    }

    /// `cl` from PATH, resolved so the working directory is never searched for it.
    #[cfg(target_os = "windows")]
    fn detect_msvc_from_path() -> Option<Self> {
        let output = super::executable::require("cl").ok()?.output().ok()?;
        let banner = String::from_utf8_lossy(&output.stderr);
        if !banner.contains("Microsoft") {
            return None;
        }

        let version = Self::parse_msvc_version(&banner).ok()?;
        let is_compatible = Self::is_msvc_compatible(&version);
        Some(Self::new(
            "MSVC".to_string(),
            version,
            is_compatible,
            Self::get_command_path("cl"),
            true,
        ))
    }

    /// Parse GCC version from output
    pub fn parse_gcc_version(output: &str) -> CudaMgrResult<String> {
        let first_line = output
            .lines()
            .next()
            .ok_or_else(|| SystemError::CompilerDetection("Empty gcc output".to_string()))?;

        // Look for version pattern like "gcc (Ubuntu 9.4.0-1ubuntu1~20.04.1) 9.4.0"
        // We want the clean version number at the end, not the one in parentheses
        let words: Vec<&str> = first_line.split_whitespace().collect();

        // Find the last word that starts with a digit and looks like a version
        let version = words
            .iter()
            .rev()
            .find(|word| {
                word.chars().next().is_some_and(|c| c.is_ascii_digit()) && word.contains('.')
            })
            .ok_or_else(|| {
                SystemError::CompilerDetection("Could not parse gcc version".to_string())
            })?
            .to_string();

        Ok(version)
    }

    /// Parse Clang version from output
    pub fn parse_clang_version(output: &str) -> CudaMgrResult<String> {
        let first_line = output
            .lines()
            .next()
            .ok_or_else(|| SystemError::CompilerDetection("Empty clang output".to_string()))?;

        // Look for version pattern like "clang version 12.0.0"
        if let Some(version_start) = first_line.find("version ") {
            let version_part = &first_line[version_start + 8..];
            let version = version_part
                .split_whitespace()
                .next()
                .ok_or_else(|| {
                    SystemError::CompilerDetection("Could not parse clang version".to_string())
                })?
                .to_string();
            Ok(version)
        } else {
            Err(SystemError::CompilerDetection("Could not find clang version".to_string()).into())
        }
    }

    /// Parse MSVC version from output
    #[cfg(target_os = "windows")]
    fn parse_msvc_version(output: &str) -> CudaMgrResult<String> {
        // Look for version pattern in MSVC output
        for line in output.lines() {
            if line.contains("Version") {
                if let Some(version_start) = line.find("Version ") {
                    let version_part = &line[version_start + 8..];
                    let version = version_part
                        .split_whitespace()
                        .next()
                        .unwrap_or("unknown")
                        .to_string();
                    return Ok(version);
                }
            }
        }
        Ok("unknown".to_string())
    }

    /// Which CUDA line a GCC release is judged against, and what that means.
    ///
    /// The judgement used to be one hardcoded band, `5..=13`, reported as
    /// "newer than CUDA 12.x supports" on every machine. Measured on a host whose
    /// driver supports 13.5, with CUDA 13.5.1 installed: GCC 16.2.1 compiled a
    /// kernel and the program ran, so that warning was false there and its advice
    /// sent the reader looking for a GCC 13 they did not need.
    ///
    /// The numbers that follow are what this project has measured or documented,
    /// not a copy of a table nobody checked:
    ///
    /// - CUDA 11.x documents GCC up to 11.
    /// - CUDA 12.x documents GCC up to 13 (the container workflow compiles with
    ///   `g++-13` on `ubuntu:24.04`).
    /// - CUDA 13.x: 13.5.1 with GCC 16.2.1 compiled and ran a kernel on x86_64,
    ///   so the ceiling here is what was measured, 16, and above that the answer
    ///   is "not tested" rather than "incompatible". A warning that guesses is
    ///   worse than one that says where the evidence stops.
    pub fn gcc_verdict(gcc_version: &str, cuda_line: &str) -> GccVerdict {
        let major = gcc_version
            .split('.')
            .next()
            .and_then(|major| major.parse::<u32>().ok());
        let Some(major) = major else {
            return GccVerdict::Unknown;
        };
        let line_major = cuda_line
            .split('.')
            .next()
            .and_then(|major| major.parse::<u32>().ok());

        let (ceiling, measured) = match line_major {
            Some(11) | Some(10) | Some(9) => (11, false),
            Some(12) => (13, false),
            Some(13) | Some(14) | Some(15) => (16, true),
            // No line to judge against: keep the old conservative answer rather
            // than inventing one, but do not claim it is NVIDIA's table.
            _ => (13, false),
        };

        if major < 5 {
            return GccVerdict::TooOld { minimum: 5 };
        }
        if major <= ceiling {
            return GccVerdict::Supported;
        }
        if measured {
            GccVerdict::Untested {
                line: cuda_line.to_string(),
                measured_through: ceiling,
            }
        } else {
            GccVerdict::TooNew {
                line: cuda_line.to_string(),
                documented_max: ceiling,
            }
        }
    }

    /// Check if a GCC major version is supported by a CUDA toolkit.
    ///
    /// Newer CUDA releases raise the ceiling: 12.6+ accepts GCC 13, and 13.x
    /// accepts GCC 14. Reporting "Compiler not detected" for a compiler that is
    /// installed and only one release newer is worse than a warning.
    pub fn is_gcc_compatible(version: &str) -> bool {
        let Ok(major) = version.split('.').next().unwrap_or("0").parse::<u32>() else {
            return false;
        };
        // CUDA 12.x accepts GCC up to 13; CUDA 13.x raises this to 14. Using
        // the conservative common denominator avoids telling someone their
        // compiler is fine and then failing inside nvcc.
        (5..=13).contains(&major)
    }

    /// Whether an installed compiler is merely newer than the tested ceiling.
    ///
    /// Used to downgrade "incompatible" to "untested" instead of a hard failure.
    pub fn is_gcc_newer_than_tested(version: &str) -> bool {
        version
            .split('.')
            .next()
            .and_then(|major| major.parse::<u32>().ok())
            .is_some_and(|major| major > 13)
    }

    /// Check if Clang version is compatible with CUDA
    pub fn is_clang_compatible(version: &str) -> bool {
        if let Ok(major) = version.split('.').next().unwrap_or("0").parse::<u32>() {
            // CUDA typically supports Clang 6.0 to 15.x
            (6..=16).contains(&major)
        } else {
            false
        }
    }

    /// The `(major, minor)` of an MSVC `_MSC_VER` string such as `19.38.33135`.
    fn msvc_band(version: &str) -> Option<(u32, u32)> {
        let mut parts = version
            .split('.')
            .map(|part| part.trim().parse::<u32>().ok());
        Some((parts.next()??, parts.next()??))
    }

    /// Whether an MSVC release is one a CUDA toolkit will actually accept.
    ///
    /// `19.20` is Visual Studio 2017 15.x, the oldest compiler any installable
    /// CUDA still supports (CUDA 11 dropped VS2015, `19.00`); `19.44` is VS2022
    /// 17.14, the newest release CudaMgr is prepared to vouch for. The previous
    /// check was `major >= 19`, which called VS2015 and every future VS2022
    /// equally "compatible" and let `nvcc` reject them later.
    ///
    /// The per-toolkit ceiling (12.4 and 12.6 accept different compiler builds)
    /// is deliberately not encoded here: this function has no toolkit argument,
    /// and guessing the table is how the old check went wrong. Anything above the
    /// band is reported by [`Self::is_msvc_newer_than_tested`] instead.
    pub fn is_msvc_compatible(version: &str) -> bool {
        matches!(
            Self::msvc_band(version),
            Some((19, minor)) if (MSVC_MIN_MINOR..=MSVC_TESTED_MAX_MINOR).contains(&minor)
        )
    }

    /// Whether an installed MSVC is merely newer than the band above.
    ///
    /// Mirrors [`Self::is_gcc_newer_than_tested`]: "install a supported compiler"
    /// is the wrong advice for a machine that already has one, so the report says
    /// "newer than tested" and names the version to install.
    pub fn is_msvc_newer_than_tested(version: &str) -> bool {
        match Self::msvc_band(version) {
            Some((major, _)) if major > 19 => true,
            Some((19, minor)) => minor > MSVC_TESTED_MAX_MINOR,
            _ => false,
        }
    }

    /// Get the full path of a command, resolved without the working directory.
    fn get_command_path(command: &str) -> Option<String> {
        super::executable::resolve(command).map(|path| path.to_string_lossy().to_string())
    }
}

/// The `_MSC_VER` band this build is willing to assert, as the minor component of
/// `19.<minor>`. See [`CompilerInfo::is_msvc_compatible`].
const MSVC_MIN_MINOR: u32 = 20;
const MSVC_TESTED_MAX_MINOR: u32 = 44;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn msvc_is_supported_only_inside_the_checked_band() {
        // VS2017 15.x through VS2022 17.14.
        for version in ["19.20.27508", "19.29.30153", "19.38.33135", "19.44.35207"] {
            assert!(CompilerInfo::is_msvc_compatible(version), "{version}");
            assert!(
                !CompilerInfo::is_msvc_newer_than_tested(version),
                "{version}"
            );
        }

        // VS2015 and anything older: no installable CUDA accepts them.
        for version in ["19.00.24215", "18.00.31101", "unknown", "19", ""] {
            assert!(!CompilerInfo::is_msvc_compatible(version), "{version}");
            assert!(
                !CompilerInfo::is_msvc_newer_than_tested(version),
                "{version}"
            );
        }

        // Above the band: "newer than tested", never "compatible", never "too old".
        for version in ["19.45.1", "19.50.0", "20.00.1"] {
            assert!(!CompilerInfo::is_msvc_compatible(version), "{version}");
            assert!(
                CompilerInfo::is_msvc_newer_than_tested(version),
                "{version}"
            );
        }
    }
}
