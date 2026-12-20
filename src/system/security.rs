use crate::config::path::PathManager;
use crate::error::CudaMgrResult;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
use crate::error::SystemError;
use serde::{Deserialize, Serialize};
#[cfg(target_os = "linux")]
use std::fs;
use std::path::Path;

/// Security and permission information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityInfo {
    pub secure_boot_enabled: bool,
    pub has_admin_privileges: bool,
    pub can_install_drivers: bool,
    pub uefi_mode: bool,
    pub secure_boot_details: Option<SecureBootInfo>,
    pub path_configuration: PathConfigInfo,
}

/// Detailed Secure Boot information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecureBootInfo {
    pub enabled: bool,
    pub setup_mode: bool,
    pub vendor_keys: bool,
    pub platform_key_present: bool,
}

/// PATH configuration validation information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PathConfigInfo {
    pub cuda_in_path: bool,
    pub conflicting_cuda_paths: Vec<std::path::PathBuf>,
    pub path_entries: Vec<std::path::PathBuf>,
    pub cuda_home_set: bool,
    pub cuda_home_path: Option<std::path::PathBuf>,
}

impl SecurityInfo {
    /// Create a new SecurityInfo instance
    pub fn new(
        secure_boot_enabled: bool,
        has_admin_privileges: bool,
        can_install_drivers: bool,
        uefi_mode: bool,
        secure_boot_details: Option<SecureBootInfo>,
        path_configuration: PathConfigInfo,
    ) -> Self {
        Self {
            secure_boot_enabled,
            has_admin_privileges,
            can_install_drivers,
            uefi_mode,
            secure_boot_details,
            path_configuration,
        }
    }

    /// Detect security information
    pub fn detect() -> CudaMgrResult<Self> {
        let uefi_mode = Self::detect_uefi_mode();
        let secure_boot_details = if uefi_mode {
            Self::detect_secure_boot_details().ok()
        } else {
            None
        };
        let secure_boot_enabled = secure_boot_details
            .as_ref()
            .map(|sb| sb.enabled)
            .unwrap_or(false);

        let has_admin_privileges = Self::detect_admin_privileges();
        let can_install_drivers = has_admin_privileges && Self::can_install_drivers_check();
        let path_configuration = Self::detect_path_configuration()?;

        Ok(Self::new(
            secure_boot_enabled,
            has_admin_privileges,
            can_install_drivers,
            uefi_mode,
            secure_boot_details,
            path_configuration,
        ))
    }

    /// Detect detailed Secure Boot information for UEFI systems
    fn detect_secure_boot_details() -> CudaMgrResult<SecureBootInfo> {
        #[cfg(target_os = "linux")]
        {
            let secure_boot_enabled =
                Self::read_efi_var("SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c")
                    .map(|data| data.get(4).copied().unwrap_or(0) == 1)
                    .unwrap_or(false);

            let setup_mode = Self::read_efi_var("SetupMode-8be4df61-93ca-11d2-aa0d-00e098032b8c")
                .map(|data| data.get(4).copied().unwrap_or(0) == 1)
                .unwrap_or(false);

            let vendor_keys = Self::read_efi_var("VendorKeys-8be4df61-93ca-11d2-aa0d-00e098032b8c")
                .map(|data| data.get(4).copied().unwrap_or(0) == 1)
                .unwrap_or(false);

            let platform_key_present =
                Path::new("/sys/firmware/efi/efivars/PK-8be4df61-93ca-11d2-aa0d-00e098032b8c")
                    .exists();

            Ok(SecureBootInfo {
                enabled: secure_boot_enabled,
                setup_mode,
                vendor_keys,
                platform_key_present,
            })
        }
        #[cfg(target_os = "windows")]
        {
            use winreg::enums::*;
            use winreg::RegKey;

            // Check Secure Boot state from Registry
            // Key: HKLM\SYSTEM\CurrentControlSet\Control\SecureBoot\State
            // Value: UEFISecureBootEnabled (DWORD)
            // 0 = Disabled, 1 = Enabled

            let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
            let sb_key = hklm.open_subkey("SYSTEM\\CurrentControlSet\\Control\\SecureBoot\\State");

            let enabled = if let Ok(key) = sb_key {
                key.get_value::<u32, _>("UEFISecureBootEnabled")
                    .unwrap_or(0)
                    == 1
            } else {
                false
            };

            // SetupMode and other details are harder to get without extensive API usage
            // defaulting to safe assumptions
            Ok(SecureBootInfo {
                enabled,
                setup_mode: false,
                vendor_keys: true, // Standard assumption for Windows
                platform_key_present: true,
            })
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            Err(SystemError::UnsupportedPlatform(
                "Secure Boot detection not supported on this platform".to_string(),
            )
            .into())
        }
    }

    /// Read EFI variable data
    #[cfg(target_os = "linux")]
    fn read_efi_var(var_name: &str) -> Option<Vec<u8>> {
        let path = format!("/sys/firmware/efi/efivars/{}", var_name);
        fs::read(path).ok()
    }

    /// A one-line answer to the question people actually ask when they read
    /// `Admin` in `doctor`: "does this machine stop me from doing the install?"
    ///
    /// It does not — a CudaMgr install is user-scoped by design — so the three
    /// states are reported separately instead of collapsing to a single ❌.
    pub fn privilege_summary(&self) -> &'static str {
        if self.has_admin_privileges {
            "root"
        } else if can_sudo() {
            "user, can sudo"
        } else {
            "user, no sudo"
        }
    }

    /// Detect if running with admin privileges
    fn detect_admin_privileges() -> bool {
        #[cfg(unix)]
        {
            unsafe { libc::geteuid() == 0 }
        }
        #[cfg(target_os = "windows")]
        {
            // Check for elevated privileges using is_elevated crate
            is_elevated::is_elevated()
        }
        #[cfg(not(any(unix, target_os = "windows")))]
        {
            false
        }
    }

    /// Check if the system allows driver installation
    fn can_install_drivers_check() -> bool {
        #[cfg(target_os = "linux")]
        {
            // Check if we can access kernel module directories
            Path::new("/lib/modules").exists() && Path::new("/sys/module").exists()
        }
        #[cfg(target_os = "windows")]
        {
            // On Windows, admin privileges are typically sufficient
            true
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            false
        }
    }

    /// Detect if system is running in UEFI mode
    fn detect_uefi_mode() -> bool {
        #[cfg(target_os = "linux")]
        {
            Path::new("/sys/firmware/efi").exists()
        }
        #[cfg(target_os = "windows")]
        {
            // Check FIRMWARE_TYPE environment variable (often present)
            // Or try to access UEFI-only registry keys
            if let Ok(fw_type) = std::env::var("FIRMWARE_TYPE") {
                return fw_type.to_uppercase() == "UEFI";
            }

            // Fallback: Check if SecureBoot registry key exists (only on UEFI)
            use winreg::enums::*;
            use winreg::RegKey;

            let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
            hklm.open_subkey("SYSTEM\\CurrentControlSet\\Control\\SecureBoot\\State")
                .is_ok()
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            false
        }
    }

    /// Detect PATH configuration and CUDA-related environment variables
    ///
    /// The entry list comes from [`PathManager::get_current_path`], not from
    /// `std::env::var("PATH")`, for two reasons that each produced a wrong
    /// `doctor` line:
    ///
    /// - On Windows the user PATH lives in `HKCU\Environment`. `cudamgr use`
    ///   writes there and cannot change the running process's copy, so reading
    ///   only the process environment made `doctor` say "not on PATH" seconds
    ///   after `use` had said it added it. `get_current_path` reads both.
    /// - `std::env::var` returns `Err` for a non-UTF-8 value, and
    ///   `unwrap_or_default` then reported an empty PATH instead of the real one.
    ///
    /// A failure here degrades to "no entries known", matching the old
    /// behaviour: a PATH probe must never abort the whole report.
    fn detect_path_configuration() -> CudaMgrResult<PathConfigInfo> {
        let path_entries = PathManager::new().get_current_path().unwrap_or_else(|e| {
            tracing::debug!("Could not read PATH for the security probe: {}", e);
            Vec::new()
        });
        Ok(Self::path_configuration_from(path_entries))
    }

    /// Classify an explicit entry list.
    ///
    /// Split out from [`SecurityInfo::detect_path_configuration`] so a test can
    /// hand it a list without mutating the process-wide environment, which
    /// would race every other test that spawns a command. The caller owns the
    /// decision of *where* the list comes from; this function owns what it
    /// means, and it cannot reach for a second, narrower source behind the
    /// caller's back.
    fn path_configuration_from(path_entries: Vec<std::path::PathBuf>) -> PathConfigInfo {
        let cuda_home_path = std::env::var("CUDA_HOME")
            .or_else(|_| std::env::var("CUDA_PATH"))
            .ok()
            .map(std::path::PathBuf::from);

        let cuda_home_set = cuda_home_path.is_some();

        // Look for CUDA-related paths in PATH
        let mut cuda_in_path = false;
        let mut conflicting_cuda_paths = Vec::new();

        for path_entry in &path_entries {
            if Self::is_cuda_path(path_entry) {
                cuda_in_path = true;

                // Check if this is a different CUDA installation
                if let Some(ref cuda_home) = cuda_home_path {
                    if !path_entry.starts_with(cuda_home) {
                        conflicting_cuda_paths.push(path_entry.clone());
                    }
                } else {
                    // No CUDA_HOME set, but CUDA found in PATH - potential conflict
                    conflicting_cuda_paths.push(path_entry.clone());
                }
            }
        }

        PathConfigInfo {
            cuda_in_path,
            conflicting_cuda_paths,
            path_entries,
            cuda_home_set,
            cuda_home_path,
        }
    }

    /// Check if a path entry appears to be CUDA-related
    fn is_cuda_path(path: &Path) -> bool {
        let path_str = path.to_string_lossy().to_lowercase();
        path_str.contains("cuda")
            || path_str.contains("nvcc")
            || (path.join("nvcc").exists() || path.join("nvcc.exe").exists())
    }

    /// Check if system allows driver installation
    pub fn allows_driver_installation(&self) -> bool {
        self.has_admin_privileges && self.can_install_drivers
    }

    /// Check if there are PATH configuration issues
    pub fn has_path_conflicts(&self) -> bool {
        !self.path_configuration.conflicting_cuda_paths.is_empty()
    }

    /// Get a summary of security issues
    pub fn get_security_issues(&self) -> Vec<String> {
        let mut issues = Vec::new();

        // CudaMgr installs into the user's home directory and never installs
        // GPU drivers, so missing root privileges are not a problem. Reporting
        // them here told every non-root user their system was unsuitable.

        if self.secure_boot_enabled {
            issues.push(
                "Secure Boot is enabled - may prevent unsigned driver installation".to_string(),
            );
        }

        if self.has_path_conflicts() {
            issues.push(format!(
                "Conflicting CUDA paths found in PATH: {}",
                self.path_configuration.conflicting_cuda_paths.len()
            ));
        }

        if !self.path_configuration.cuda_home_set && self.path_configuration.cuda_in_path {
            issues.push("CUDA found in PATH but CUDA_HOME not set".to_string());
        }

        issues
    }
}

impl SecureBootInfo {
    /// Check if Secure Boot configuration allows driver installation
    pub fn allows_driver_installation(&self) -> bool {
        !self.enabled || self.setup_mode
    }

    /// Get a description of the Secure Boot state
    pub fn get_status_description(&self) -> String {
        if !self.enabled {
            "Disabled".to_string()
        } else if self.setup_mode {
            "Enabled (Setup Mode)".to_string()
        } else {
            "Enabled (User Mode)".to_string()
        }
    }
}

impl PathConfigInfo {
    /// Check if PATH configuration is optimal for CUDA
    pub fn is_optimal(&self) -> bool {
        self.cuda_home_set && self.conflicting_cuda_paths.is_empty() && self.cuda_in_path
    }

    /// Get recommendations for PATH configuration
    pub fn get_recommendations(&self) -> Vec<String> {
        let mut recommendations = Vec::new();

        if !self.cuda_home_set {
            recommendations.push("Set CUDA_HOME environment variable".to_string());
        }

        if !self.conflicting_cuda_paths.is_empty() {
            recommendations.push("Remove conflicting CUDA paths from PATH".to_string());
        }

        if self.cuda_home_set && !self.cuda_in_path {
            recommendations.push("Add CUDA bin directory to PATH".to_string());
        }

        recommendations
    }
}

#[cfg(test)]
mod privilege_tests {
    use super::group_file_grants_root;

    const GROUP_FILE: &str = "\
root:x:0:
wheel:x:998:mohak,other
sudo:x:27:adminuser
audio:x:63:mohak
wheelso:x:999:mohak2
";

    #[test]
    fn finds_the_user_in_wheel() {
        assert!(group_file_grants_root(GROUP_FILE, "mohak"));
    }

    #[test]
    fn finds_the_user_in_sudo() {
        assert!(group_file_grants_root(GROUP_FILE, "adminuser"));
    }

    #[test]
    fn a_prefix_is_not_a_member() {
        // `mohak2` is in a group whose name merely starts with "wheel"; matching
        // on `contains` would wrongly grant root to both accounts.
        assert!(!group_file_grants_root(GROUP_FILE, "mohak2"));
    }

    #[test]
    fn ordinary_groups_do_not_count() {
        assert!(!group_file_grants_root(GROUP_FILE, "nobody"));
    }

    #[cfg(unix)]
    #[test]
    fn username_prefers_the_environment_then_passwd() {
        use super::pick_username;
        assert_eq!(
            pick_username(Some("mohak".into()), Some("other".into())),
            "mohak"
        );
        // `env -i`, cron and systemd units have no $USER; the uid lookup is what
        // keeps this from reporting "no sudo" on a wheel account.
        assert_eq!(pick_username(None, Some("frompasswd".into())), "frompasswd");
        assert_eq!(pick_username(None, None), "");
    }

    #[test]
    fn malformed_input_is_denied_not_panicked() {
        assert!(!group_file_grants_root("", "mohak"));
        assert!(!group_file_grants_root("wheel", "mohak"));
        assert!(!group_file_grants_root("wheel:x", "mohak"));
        assert!(!group_file_grants_root("wheel:x:998:", "mohak"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One source of truth for "what is on PATH".
    ///
    /// Two readers disagreed: `cudamgr use` decides whether to print "added to
    /// your PATH" through `PathManager::is_cuda_in_path`, while `doctor`
    /// described PATH from `detect_path_configuration`, which split
    /// `std::env::var("PATH")` by hand. On Windows the user PATH lives in
    /// `HKCU\Environment`, so the registry write `use` had just made was
    /// invisible to that reader — the two commands contradicted each other in
    /// the same second, from the same shell. Asserting the lists are equal is
    /// what keeps them welded together.
    ///
    /// Windows-only on purpose. Off Windows, `get_current_path` *is* the process
    /// environment, so both readers produce the same list and this assertion
    /// cannot fail — a green tick here would be a lie about what was tested. On
    /// `windows-latest` the registry union is what makes the lists differ, so
    /// that is the only place the test has teeth.
    #[cfg(windows)]
    #[test]
    fn the_security_probe_reads_the_same_path_list_that_activation_checks() {
        let from_probe = SecurityInfo::detect()
            .expect("security detection must not fail")
            .path_configuration
            .path_entries;
        let from_path_manager = PathManager::new()
            .get_current_path()
            .expect("PATH must be readable");

        assert_eq!(from_probe, from_path_manager);
    }

    /// The probe still classifies an injected entry list, without touching the
    /// process environment. This is the half of the fix that is observable
    /// everywhere: whatever list the probe is handed is the list it reasons
    /// about, so it cannot silently fall back to a narrower source.
    #[test]
    fn the_probe_classifies_every_entry_it_is_handed() {
        let cuda_bin = std::path::PathBuf::from("/opt/cuda/bin");
        let plain = std::path::PathBuf::from("/usr/bin");
        let info = SecurityInfo::path_configuration_from(vec![plain.clone(), cuda_bin.clone()]);

        assert_eq!(info.path_entries, vec![plain, cuda_bin]);
        assert!(
            info.cuda_in_path,
            "an entry containing `cuda` must be classified as CUDA"
        );
    }
}

/// Whether the invoking user belongs to a group that conventionally grants root,
/// which is the difference between "cudamgr cannot install" and "cudamgr will not
/// need root at all".
///
/// This reads `/etc/group` rather than running `sudo -n true`: probing sudo
/// spawns a process, may log an authentication failure, and answers a different
/// question (passwordless sudo) than the one being rendered.
#[cfg(unix)]
pub fn can_sudo() -> bool {
    if unsafe { libc::geteuid() } == 0 {
        return true;
    }
    let user = current_username();
    if user.is_empty() {
        return false;
    }
    std::fs::read_to_string("/etc/group")
        .map(|group_file| group_file_grants_root(&group_file, &user))
        .unwrap_or(false)
}

#[cfg(not(unix))]
pub fn can_sudo() -> bool {
    false
}

/// Parse an `/etc/group` file and report whether `user` is a member of a group
/// that commonly grants root.
///
/// Split out from [`can_sudo`] so the parsing is testable without touching the
/// host's real group file: `sudo` on Debian/Ubuntu, `wheel` on Arch and Fedora,
/// `admin` on older Debian derivatives.
pub fn group_file_grants_root(group_file: &str, user: &str) -> bool {
    const ADMIN_GROUPS: [&str; 3] = ["sudo", "wheel", "admin"];
    group_file.lines().any(|line| {
        let mut fields = line.split(':');
        let Some(name) = fields.next() else {
            return false;
        };
        if !ADMIN_GROUPS.contains(&name) {
            return false;
        }
        // fields: password, gid, comma-separated members
        fields
            .nth(2)
            .map(|members| members.split(',').any(|member| member.trim() == user))
            .unwrap_or(false)
    })
}

/// The name to look up in `/etc/group`.
///
/// `$USER` is not always set: `env -i`, cron, a systemd unit and some container
/// runtimes all start processes without it, and a build that trusted the
/// environment reported `user, no sudo` on a machine whose user was in `wheel`.
/// Falling back to the uid is the difference between "this account cannot sudo"
/// and "nobody told us the account's name".
#[cfg(unix)]
fn current_username() -> String {
    let from_env = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .ok()
        .filter(|value| !value.is_empty());
    #[cfg(unix)]
    let from_passwd = || unsafe {
        let entry = libc::getpwuid(libc::getuid());
        if entry.is_null() || (*entry).pw_name.is_null() {
            return None;
        }
        std::ffi::CStr::from_ptr((*entry).pw_name)
            .to_str()
            .ok()
            .map(str::to_string)
    };
    #[cfg(not(unix))]
    let from_passwd = || None;
    pick_username(from_env, from_passwd())
}

/// Precedence is the whole testable part: environment first, passwd second.
///
/// Unix-only: it exists to feed the `/etc/group` lookup, and Windows has no such
/// file. Leaving it compiled on Windows made it dead code there, which `-D
/// warnings` turns into a CI failure — the windows-latest job found that, not a
/// local run, because the local target is the one that uses it.
#[cfg(unix)]
pub(crate) fn pick_username(from_env: Option<String>, from_passwd: Option<String>) -> String {
    from_env.or(from_passwd).unwrap_or_default()
}
