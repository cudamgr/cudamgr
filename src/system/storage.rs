use crate::error::{CudaMgrResult, SystemError};
use crate::install::downloader::format_bytes;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Bytes in a gibibyte, used for the human-facing fields.
const GIB: u64 = 1024 * 1024 * 1024;

/// Free space a toolkit needs, in GiB.
const REQUIRED_GIB: u64 = 6;

/// Storage and disk space information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageInfo {
    pub available_space_gb: u64,
    pub total_space_gb: u64,
    /// The same two figures in the unit the probe returned.
    ///
    /// The gigabyte fields above are the probe's answer divided by a gibibyte, and every
    /// printer formatted that integer: a volume with 900 MB free read `Storage: 0 GB
    /// available`, and the error that blocks an install said `Available: 0 GB`. Zero is the
    /// one answer a reader cannot act on, and a nearly full disk is exactly when the line is
    /// read. Defaults are here for a report cached by an older build, which has the gigabyte
    /// count and nothing else; zero means "not recorded", and the gigabyte count is the
    /// fallback.
    #[serde(default)]
    pub available_space_bytes: u64,
    #[serde(default)]
    pub total_space_bytes: u64,
    pub install_path: String,
    pub has_sufficient_space: bool,
    /// Why the probe failed, when it did.
    ///
    /// `Some` means the numbers above are placeholders and must be rendered as
    /// "unknown": the volume could not be measured. The difference between "this
    /// disk is full" and "we could not look" matters, so it is carried rather
    /// than flattened into a zero.
    #[serde(default)]
    pub unknown_reason: Option<String>,
}

impl StorageInfo {
    /// Create a new StorageInfo instance
    pub fn new(
        available_space_gb: u64,
        total_space_gb: u64,
        install_path: String,
        required_space_gb: u64,
    ) -> Self {
        Self {
            available_space_gb,
            total_space_gb,
            // A caller that speaks in gigabytes gets the exact figure those gigabytes name.
            available_space_bytes: available_space_gb.saturating_mul(GIB),
            total_space_bytes: total_space_gb.saturating_mul(GIB),
            install_path,
            has_sufficient_space: available_space_gb >= required_space_gb,
            unknown_reason: None,
        }
    }

    /// A volume that could not be measured, with the reason preserved.
    ///
    /// `has_sufficient_space` is true on purpose: a probe that failed is not
    /// evidence of a full disk, and refusing to proceed on no evidence would turn
    /// a missing `Get-Volume` into a blocked install.
    pub fn unknown(install_path: &str, reason: String) -> Self {
        Self {
            available_space_gb: 0,
            total_space_gb: 0,
            available_space_bytes: 0,
            total_space_bytes: 0,
            install_path: install_path.to_string(),
            has_sufficient_space: true,
            unknown_reason: Some(reason),
        }
    }

    /// Whether the volume was actually measured.
    pub fn is_known(&self) -> bool {
        self.unknown_reason.is_none()
    }

    /// Build from a byte-count probe, downgrading a failure to an explicit unknown.
    pub fn from_probe(install_path: &str, probe: CudaMgrResult<(u64, u64)>) -> Self {
        match probe {
            Ok(bytes) => Self::from_bytes(install_path, bytes),
            Err(error) => Self::unknown(install_path, error.to_string()),
        }
    }

    fn from_bytes(install_path: &str, (available, total): (u64, u64)) -> Self {
        Self {
            available_space_gb: available / GIB,
            total_space_gb: total / GIB,
            available_space_bytes: available,
            total_space_bytes: total,
            install_path: install_path.to_string(),
            has_sufficient_space: available / GIB >= REQUIRED_GIB,
            unknown_reason: None,
        }
    }

    /// Probe `install_path`, never failing.
    ///
    /// A failed or unreadable volume becomes an explicit unknown so `cudamgr
    /// doctor` can still print the GPU, driver, compiler and CUDA sections.
    pub fn detect_or_unknown(install_path: &Path) -> Self {
        Self::from_probe(
            &install_path.to_string_lossy(),
            Self::get_disk_space(install_path),
        )
    }

    /// Detect storage information for a given path
    pub fn detect(install_path: &Path) -> CudaMgrResult<Self> {
        let path_str = install_path.to_string_lossy().to_string();

        // Get disk space information
        let (available_bytes, total_bytes) = Self::get_disk_space(install_path)?;

        Ok(Self::from_bytes(&path_str, (available_bytes, total_bytes)))
    }

    /// Get default CUDA installation path for the current platform
    pub fn get_default_cuda_path() -> PathBuf {
        #[cfg(target_os = "linux")]
        {
            PathBuf::from("/usr/local/cuda")
        }
        #[cfg(target_os = "windows")]
        {
            PathBuf::from("C:\\Program Files\\NVIDIA GPU Computing Toolkit\\CUDA")
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            PathBuf::from("/usr/local/cuda")
        }
    }

    /// Get disk space information for a path
    fn get_disk_space(path: &Path) -> CudaMgrResult<(u64, u64)> {
        #[cfg(unix)]
        {
            Self::get_disk_space_unix(path)
        }
        #[cfg(windows)]
        {
            Self::get_disk_space_windows(path)
        }
    }

    /// Get disk space on Unix systems using statvfs
    #[cfg(unix)]
    fn get_disk_space_unix(path: &Path) -> CudaMgrResult<(u64, u64)> {
        use std::ffi::CString;
        use std::mem;
        use std::os::unix::ffi::OsStrExt;

        // Create the path, using parent if the path doesn't exist
        let check_path = if path.exists() {
            path.to_path_buf()
        } else {
            path.parent().unwrap_or(Path::new("/")).to_path_buf()
        };

        let path_cstring = CString::new(check_path.as_os_str().as_bytes())
            .map_err(|e| SystemError::StorageCheck(format!("Invalid path: {}", e)))?;

        let mut statvfs: libc::statvfs = unsafe { mem::zeroed() };

        let result = unsafe { libc::statvfs(path_cstring.as_ptr(), &mut statvfs) };

        if result != 0 {
            return Err(SystemError::StorageCheck(
                "Failed to get filesystem statistics".to_string(),
            )
            .into());
        }

        let block_size = statvfs.f_frsize;
        let available_blocks = statvfs.f_bavail;
        let total_blocks = statvfs.f_blocks;

        let available_bytes = available_blocks * block_size;
        let total_bytes = total_blocks * block_size;

        Ok((available_bytes, total_bytes))
    }

    /// The drive a `Get-Volume -DriveLetter` query can name, if any.
    ///
    /// The cmdlet only understands a drive letter. A UNC path
    /// (`\\server\share\...`), a volume mounted into a folder, or a relative path
    /// has none, asking PowerShell anyway returned an empty string that failed
    /// later as "EOF while parsing a value", which told the user nothing.
    #[cfg(any(windows, test))]
    fn drive_letter_for(path: &Path) -> Option<char> {
        let text = path.to_string_lossy();
        let mut chars = text.chars();
        let letter = chars.next()?;
        if !letter.is_ascii_alphabetic() || chars.next()? != ':' {
            return None;
        }
        Some(letter.to_ascii_uppercase())
    }

    /// Get disk space on Windows systems
    #[cfg(windows)]
    fn get_disk_space_windows(path: &Path) -> CudaMgrResult<(u64, u64)> {
        use crate::system::executable;

        let drive_letter = Self::drive_letter_for(path).ok_or_else(|| {
            SystemError::StorageCheck(format!(
                "{} has no drive letter, so Get-Volume cannot measure it (a UNC share \
                 or a folder mount has to be checked on the host holding the volume)",
                path.display()
            ))
        })?;

        // Powershell command: Get-Volume -DriveLetter C | Select-Object -Property SizeRemaining, Size
        let ps_command = format!(
            "Get-Volume -DriveLetter {} | Select-Object -Property SizeRemaining, Size | ConvertTo-Json",
            drive_letter
        );

        let output = executable::require("powershell")
            .map_err(SystemError::StorageCheck)?
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps_command])
            .output()
            .map_err(|e| SystemError::StorageCheck(format!("Failed to run powershell: {}", e)))?;

        if !output.status.success() {
            return Err(SystemError::StorageCheck("powershell command failed".to_string()).into());
        }

        let stdout = String::from_utf8_lossy(&output.stdout);

        // Output should be JSON: { "SizeRemaining": 12345, "Size": 67890 }
        #[derive(Deserialize)]
        struct VolumeInfo {
            #[serde(rename = "SizeRemaining")]
            size_remaining: u64,
            #[serde(rename = "Size")]
            size: u64,
        }

        let info: VolumeInfo = serde_json::from_str(&stdout).map_err(|e| {
            // `Get-Volume` reports failures as a non-terminating error and still
            // exits 0, so an empty stdout is the usual shape of "no such volume".
            SystemError::StorageCheck(format!(
                "Get-Volume -DriveLetter {} returned nothing usable: {}",
                drive_letter, e
            ))
        })?;

        Ok((info.size_remaining, info.size))
    }

    /// Check if there's enough space for installation
    ///
    /// An unmeasured volume answers `true`: nothing is known to be wrong, and the
    /// caller must not refuse an install because a probe was unavailable.
    pub fn check_space_requirement(&self, required_gb: u64) -> bool {
        self.has_room_for(required_gb.saturating_mul(GIB))
    }

    /// Whether `bytes` more would fit on this volume.
    ///
    /// The pre-install checks compared whole gigabytes on both sides: the probe's byte count
    /// was truncated (`2.5 GiB` read as `2`) and the requirement was rounded up (`2.1 GiB`
    /// read as `3`), so an install that fits was refused with a sentence that contradicted
    /// itself. Both figures are bytes here. A report cached before the byte fields existed
    /// falls back to its gigabyte count, and an unmeasured volume always has room: a failed
    /// probe is not evidence of a full disk.
    pub fn has_room_for(&self, bytes: u64) -> bool {
        if self.unknown_reason.is_some() {
            return true;
        }
        if self.available_space_bytes > 0 {
            return self.available_space_bytes >= bytes;
        }
        self.available_space_gb.saturating_mul(GIB) >= bytes
    }

    /// The path whose volume `doctor` reports: the state root, not the distro's CUDA directory.
    ///
    /// The probe used the platform default (`/usr/local/cuda` on Linux) while cudamgr installs
    /// into `~/.cudamgr/versions`. On a machine where `/` and `/home` are separate filesystems
    /// those are two disks, so the figure a reader got could describe a volume their toolkits
    /// never touch. The state root is the directory an install writes into, and it is the one
    /// the reader can act on. A root that cannot be resolved falls back to the default path,
    /// because a figure about the old one is better than no figure.
    pub fn reported_path() -> PathBuf {
        crate::config::cudamgr_root().unwrap_or_else(|_| Self::get_default_cuda_path())
    }

    /// The free space as a bare figure, for a sentence that supplies its own word.
    ///
    /// In the unit the probe measured, because the gigabyte count is the figure that turned
    /// 900 MB into `0 GB`. The fallback is for a report cached before the byte fields
    /// existed.
    pub fn available_figure(&self) -> String {
        if self.available_space_bytes > 0 {
            format_bytes(self.available_space_bytes)
        } else {
            format!("{} GB", self.available_space_gb)
        }
    }

    /// The clause `doctor` prints for this volume, in the unit it measured.
    ///
    /// One function for both text views: the summary printed the gigabyte count, the verbose
    /// report printed `unknown` with the reason, and an unmeasured volume therefore read
    /// `0 GB available` in one view and `unknown (...)` in the other.
    pub fn available_line(&self) -> String {
        match &self.unknown_reason {
            // The reason already names the volume the probe could not read, so the path is not
            // repeated: on Windows it is a `Get-Volume -DriveLetter C` message.
            Some(reason) => format!("unknown ({})", reason),
            None => format!(
                "{} available for {}",
                self.available_figure(),
                crate::fsutil::tildify(Path::new(&self.install_path))
            ),
        }
    }

    /// Get human-readable space information
    pub fn format_space_info(&self) -> String {
        match &self.unknown_reason {
            Some(reason) => format!("unknown ({})", reason),
            None => format!(
                "{} available / {} total",
                self.available_figure(),
                if self.total_space_bytes > 0 {
                    format_bytes(self.total_space_bytes)
                } else {
                    format!("{} GB", self.total_space_gb)
                }
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_probe_is_reported_as_unknown_with_the_reason() {
        let reason = "Get-Volume: no MSFT_Volume objects found with property 'DriveLetter'";
        let storage = StorageInfo::from_probe(
            r"C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA",
            Err(SystemError::StorageCheck(reason.to_string()).into()),
        );

        assert!(!storage.is_known());
        assert_eq!(storage.available_space_gb, 0);
        let formatted = storage.format_space_info();
        assert!(formatted.contains("unknown"), "{formatted}");
        assert!(formatted.contains(reason), "{formatted}");
    }

    #[test]
    fn unknown_space_never_blocks_an_install() {
        let storage = StorageInfo::unknown("/mnt/share", "probe failed".to_string());

        assert!(storage.has_sufficient_space);
        assert!(storage.check_space_requirement(REQUIRED_GIB));
        assert!(storage.check_space_requirement(u64::MAX));
    }

    #[test]
    fn a_measured_volume_still_reports_and_blocks() {
        let roomy = StorageInfo::from_probe("/x", Ok((100 * GIB, 500 * GIB)));
        assert!(roomy.is_known());
        assert_eq!(roomy.available_space_gb, 100);
        assert_eq!(roomy.total_space_gb, 500);
        assert!(roomy.has_sufficient_space);
        assert!(roomy.check_space_requirement(REQUIRED_GIB));
        assert!(!roomy.check_space_requirement(200));
        assert!(roomy.format_space_info().contains("100.0 GB available"));

        let cramped = StorageInfo::from_probe("/x", Ok((GIB, 500 * GIB)));
        assert!(!cramped.has_sufficient_space);
        assert!(!cramped.check_space_requirement(REQUIRED_GIB));
    }

    #[test]
    fn detecting_an_unreadable_path_does_not_panic() {
        // Whatever the platform answers, the contract is a value, never a panic
        // and never a silently missing reason.
        let storage = StorageInfo::detect_or_unknown(Path::new("/cudamgr-no-such-volume/x"));

        assert!(!storage.format_space_info().is_empty());
        if !storage.is_known() {
            assert!(!storage.unknown_reason.unwrap_or_default().is_empty());
        }
    }

    #[test]
    fn drive_letters_come_only_from_a_drive_prefix() {
        assert_eq!(
            StorageInfo::drive_letter_for(Path::new(r"C:\Users\me\.cudamgr")),
            Some('C')
        );
        assert_eq!(
            StorageInfo::drive_letter_for(Path::new("d:/data")),
            Some('D')
        );
        assert_eq!(
            StorageInfo::drive_letter_for(Path::new(r"\\server\share\cudamgr")),
            None
        );
        assert_eq!(
            StorageInfo::drive_letter_for(Path::new("/usr/local/cuda")),
            None
        );
        assert_eq!(
            StorageInfo::drive_letter_for(Path::new("relative\\path")),
            None
        );
        assert_eq!(StorageInfo::drive_letter_for(Path::new("")), None);
    }
}
