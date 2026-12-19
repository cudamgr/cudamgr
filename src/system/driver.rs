use crate::error::{CudaMgrResult, SystemError};
use serde::{Deserialize, Serialize};
#[cfg(target_os = "linux")]
use std::process::Command;

/// NVIDIA driver information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriverInfo {
    pub version: String,
    pub is_installed: bool,
    pub supports_cuda: bool,
    pub max_cuda_version: Option<String>,
}

impl DriverInfo {
    /// Create a new DriverInfo instance
    pub fn new(
        version: String,
        is_installed: bool,
        supports_cuda: bool,
        max_cuda_version: Option<String>,
    ) -> Self {
        Self {
            version,
            is_installed,
            supports_cuda,
            max_cuda_version,
        }
    }

    /// Detect NVIDIA driver information
    pub fn detect() -> CudaMgrResult<Option<Self>> {
        // Try nvidia-smi first (most reliable)
        if let Ok(info) = Self::detect_via_nvidia_smi() {
            return Ok(Some(info));
        }

        // Try modinfo on Linux
        #[cfg(target_os = "linux")]
        if let Ok(info) = Self::detect_via_modinfo() {
            return Ok(Some(info));
        }

        // Try registry on Windows
        #[cfg(target_os = "windows")]
        if let Ok(info) = Self::detect_via_registry() {
            return Ok(Some(info));
        }

        // No driver found
        Ok(None)
    }

    /// Detect driver via nvidia-smi command
    fn detect_via_nvidia_smi() -> CudaMgrResult<Self> {
        // Run nvidia-smi without arguments to get the full status table which includes "CUDA Version: XX.X"
        //
        // Resolved to an absolute path first: on Windows a bare name lets
        // CreateProcessW search the working directory for `nvidia-smi.exe`
        // (see `system::executable`).
        let output = super::executable::require("nvidia-smi")
            .map_err(|e| SystemError::DriverDetection(format!("Failed to run nvidia-smi: {}", e)))?
            .output()
            .map_err(|e| {
                SystemError::DriverDetection(format!("Failed to run nvidia-smi: {}", e))
            })?;

        if !output.status.success() {
            return Err(
                SystemError::DriverDetection("nvidia-smi command failed".to_string()).into(),
            );
        }

        let output_str = String::from_utf8_lossy(&output.stdout);

        // Parse Driver Version
        // Look for: "Driver Version: 576.52"
        let driver_version = output_str
            .lines()
            .find(|line| line.contains("Driver Version:"))
            .and_then(|line| {
                let parts: Vec<&str> = line.split("Driver Version:").collect();
                parts
                    .get(1)
                    .map(|v| v.split_whitespace().next().unwrap_or("").trim().to_string())
            })
            .ok_or_else(|| {
                SystemError::DriverDetection("Could not parse driver version".to_string())
            })?;

        // Parse CUDA Version
        // Look for: "CUDA Version: 12.9"
        let max_cuda_version = output_str
            .lines()
            .find(|line| line.contains("CUDA Version:"))
            .and_then(|line| {
                let parts: Vec<&str> = line.split("CUDA Version:").collect();
                parts
                    .get(1)
                    .map(|v| v.split_whitespace().next().unwrap_or("").trim().to_string())
            })
            .or_else(|| {
                // Fallback to table mapping if parsing fails
                Self::get_max_cuda_version(&driver_version)
            });

        Ok(Self::new(
            driver_version,
            true,
            true, // Assuming modern drivers support CUDA
            max_cuda_version,
        ))
    }

    /// Detect driver via modinfo on Linux
    #[cfg(target_os = "linux")]
    fn detect_via_modinfo() -> CudaMgrResult<Self> {
        let output = Command::new("modinfo")
            .arg("nvidia")
            .output()
            .map_err(|e| SystemError::DriverDetection(format!("Failed to run modinfo: {}", e)))?;

        if !output.status.success() {
            return Err(
                SystemError::DriverDetection("modinfo nvidia command failed".to_string()).into(),
            );
        }

        let output_str = String::from_utf8(output.stdout)
            .map_err(|e| SystemError::DriverDetection(format!("Invalid modinfo output: {}", e)))?;

        // Parse version from modinfo output
        let version = output_str
            .lines()
            .find(|line| line.starts_with("version:"))
            .and_then(|line| line.split_whitespace().nth(1))
            .ok_or_else(|| {
                SystemError::DriverDetection(
                    "Could not parse driver version from modinfo".to_string(),
                )
            })?
            .to_string();

        let max_cuda_version = Self::get_max_cuda_version(&version);

        Ok(Self::new(version, true, true, max_cuda_version))
    }

    /// Detect driver via Windows registry
    #[cfg(target_os = "windows")]
    fn detect_via_registry() -> CudaMgrResult<Self> {
        use winreg::enums::*;
        use winreg::RegKey;

        // Try to find NVIDIA driver version in registry
        // Common location: HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}
        // We need to search through subkeys (0000, 0001, etc.) to find the one with "DriverVersion"

        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let video_class_path =
            "SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}";

        let video_class = hklm.open_subkey(video_class_path).map_err(|e| {
            SystemError::DriverDetection(format!("Failed to open video class registry key: {}", e))
        })?;

        for key_name in video_class.enum_keys().map(|x| x.unwrap_or_default()) {
            if let Ok(subkey) = video_class.open_subkey(&key_name) {
                // Check if this is an NVIDIA adapter
                let provider: String = subkey.get_value("ProviderName").unwrap_or_default();
                if provider.to_lowercase().contains("nvidia") {
                    if let Ok(version_raw) = subkey.get_value::<String, _>("DriverVersion") {
                        if let Some(version) = user_facing_driver_version(&version_raw) {
                            let max_cuda_version = Self::get_max_cuda_version(&version);

                            return Ok(Self::new(version, true, true, max_cuda_version));
                        }
                    }
                }
            }
        }

        // Fallback: Try NVTweak location. Its `DriverVersion` is the same kernel
        // form as the class key above, so it needs the same conversion; reporting
        // `31.0.15.3623` made `compare_versions` read "31" against "12.6" and
        // declare every toolkit unsupported. A value that cannot be converted is
        // not reported at all: "no driver detected" is honest, a kernel version
        // dressed up as a marketing one is not.
        if let Ok(nv_key) = hklm.open_subkey("SOFTWARE\\NVIDIA Corporation\\Global\\NVTweak") {
            if let Ok(version_raw) = nv_key.get_value::<String, _>("DriverVersion") {
                if let Some(version) = user_facing_driver_version(&version_raw) {
                    let max_cuda_version = Self::get_max_cuda_version(&version);
                    return Ok(Self::new(version, true, true, max_cuda_version));
                }
            }
        }

        Err(SystemError::DriverDetection("NVIDIA driver not found in registry".to_string()).into())
    }

    /// Get maximum supported CUDA version for a driver version
    pub fn get_max_cuda_version(driver_version: &str) -> Option<String> {
        use crate::system::compatibility::REGISTRY;
        REGISTRY.get_max_cuda_version(driver_version)
    }

    /// Check if driver supports the given CUDA version
    pub fn supports_cuda_version(&self, cuda_version: &str) -> bool {
        if !self.supports_cuda {
            return false;
        }

        if let Some(max_version) = &self.max_cuda_version {
            Self::compare_versions(cuda_version, max_version) <= 0
        } else {
            false
        }
    }

    /// Compare two version strings (returns -1, 0, or 1)
    pub fn compare_versions(version1: &str, version2: &str) -> i32 {
        let v1_parts: Vec<u32> = version1.split('.').filter_map(|s| s.parse().ok()).collect();
        let v2_parts: Vec<u32> = version2.split('.').filter_map(|s| s.parse().ok()).collect();

        let max_len = v1_parts.len().max(v2_parts.len());

        for i in 0..max_len {
            let v1_part = v1_parts.get(i).unwrap_or(&0);
            let v2_part = v2_parts.get(i).unwrap_or(&0);

            match v1_part.cmp(v2_part) {
                std::cmp::Ordering::Less => return -1,
                std::cmp::Ordering::Greater => return 1,
                std::cmp::Ordering::Equal => continue,
            }
        }

        0
    }
}

/// NVIDIA's user-facing driver version, from the kernel version Windows stores.
///
/// The registry reports `31.0.15.3623` (and `NVTweak` reports the same shape);
/// the CUDA compatibility table is keyed on `536.23`. The marketing version is
/// the last five digits, so the conversion has to happen before any lookup — the
/// `NVTweak` fallback skipped it, `compare_versions` then compared `31` against
/// `12.6`, and every toolkit on that machine was declared unsupported.
///
/// The conversion is idempotent for an already-converted `536.23`, which is what
/// makes it safe to apply on both paths.
///
/// Returns `None` for anything that is not one of the two shapes the registry
/// produces.
#[cfg(any(windows, test))]
fn user_facing_driver_version(raw: &str) -> Option<String> {
    // The kernel form has four parts (`31.0.15.3623`); the marketing form it maps
    // to has two (`536.23`). A three-part version is a different numbering scheme
    // (`580.65.06` is the Linux one) and taking its last five digits would invent
    // `65.06`, so it is refused rather than converted.
    let parts = raw.split('.').count();
    if parts != 2 && parts != 4 {
        return None;
    }

    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    if digits.len() < 5 {
        return None;
    }

    let last_five = &digits[digits.len() - 5..];
    let major = last_five[..3].trim_start_matches('0');
    let minor = &last_five[3..];
    if major.is_empty() {
        return None;
    }
    Some(format!("{}.{}", major, minor))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A read-only audit finding (W-21) with a real consequence: the `NVTweak`
    /// fallback handed `31.0.15.3623` to a table keyed on `536.23`.
    #[test]
    fn kernel_driver_versions_map_to_the_marketing_version() {
        assert_eq!(
            user_facing_driver_version("31.0.15.3623").as_deref(),
            Some("536.23")
        );
        assert_eq!(
            user_facing_driver_version("27.21.14.5671").as_deref(),
            Some("456.71")
        );
        assert_eq!(
            user_facing_driver_version("9.18.13.4174").as_deref(),
            Some("341.74")
        );
        // Idempotent: the class-key path stores an already-converted value.
        assert_eq!(
            user_facing_driver_version("536.23").as_deref(),
            Some("536.23")
        );
    }

    /// A value of the wrong shape must produce nothing rather than a guess, so
    /// the caller can fall back to "no driver detected".
    #[test]
    fn a_version_of_an_unexpected_shape_is_not_invented() {
        assert_eq!(user_facing_driver_version(""), None);
        assert_eq!(user_facing_driver_version("536"), None);
        assert_eq!(user_facing_driver_version("31.0"), None);
        assert_eq!(user_facing_driver_version("no version"), None);
        // The three-part Linux scheme would turn "580.65.06" into "65.06".
        assert_eq!(user_facing_driver_version("580.65.06"), None);
        assert_eq!(user_facing_driver_version("31.0.15.3623.0"), None);
    }

    /// The conversion only helps if the compatibility lookup accepts its output;
    /// a kernel version must never reach the table.
    #[test]
    fn the_converted_version_is_what_the_cuda_table_is_keyed_on() {
        let converted = user_facing_driver_version("31.0.15.3623").expect("a conversion");
        let from_table = DriverInfo::get_max_cuda_version(&converted);

        assert!(
            from_table.is_some(),
            "536.23 is not in the table, so this test proves nothing"
        );
        assert_eq!(
            from_table,
            DriverInfo::get_max_cuda_version("536.23"),
            "the table must see the marketing version, not the kernel one"
        );
    }
}
