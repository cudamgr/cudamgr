use super::compatibility::REGISTRY;
use super::cuda::{CudaDetectionResult, CudaInstallation};
use super::SystemInfo;
use crate::error::CudaMgrResult;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Comprehensive system report for CUDA compatibility
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemReport {
    pub system_info: SystemInfo,
    pub cuda_detection: CudaDetectionResult,
    pub compatibility_status: CompatibilityStatus,
    pub recommendations: Vec<String>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
    /// Which `nvcc` a shell resolves next to the selected one. `None` when the
    /// report was generated without knowing the selection, which is what the
    /// library entry point does; `doctor` fills it in, and that is the only
    /// command that needs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_shadow: Option<super::path_shadow::PathShadow>,
    /// Which `libcudart` a process loads, next to the selected one. Same shape
    /// of answer as `path_shadow`, one level down: the compiler is not the only
    /// thing a stale system CUDA keeps. `None` on Windows, where this check has
    /// no meaning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lib_shadow: Option<super::lib_shadow::LibShadow>,
    /// Can the selected toolkit build for the card in this machine? `None` when there
    /// is no selection, or when the toolkit's `nvcc` will not answer.
    ///
    /// This is the question a Blackwell buyer asks first, and it used to be answerable
    /// only by compiling something and reading nvcc's complaint. The list comes from
    /// `nvcc --list-gpu-arch`, so it needs neither a host compiler nor a GPU.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolkit_arch: Option<super::toolkit_arch::CardSupport>,
    /// Every toolkit on this machine and the disk it takes, filled in by `doctor`.
    ///
    /// Empty in the library entry point, which does not read the registry, and empty for a
    /// report read back from an older cache, which is why the field has a default.
    #[serde(default)]
    pub toolkits: Vec<ToolkitDiskUse>,
    /// Bytes in install archives that `gc --include-archives` could reclaim.
    #[serde(default)]
    pub reclaimable_archives_bytes: u64,
    /// Bytes in `.part` files, which `gc --include-partials` could reclaim.
    ///
    /// Separate from the archives above because they are kept for different reasons: an
    /// archive is what a reinstall reads, a `.part` is where a resume continues. The text
    /// view names both, and `gc` reports the same two lists from the same walks.
    #[serde(default)]
    pub partial_downloads_bytes: u64,
    /// The version whose archive is kept because it is the toolkit in use, and its size.
    ///
    /// `gc --include-archives` leaves that one archive alone, so it is missing from
    /// `reclaimable_archives_bytes`. Without the pair the sentence would read as a smaller
    /// total with no explanation, and a reader would think `gc` had missed a file.
    #[serde(default)]
    pub kept_archive_version: Option<String>,
    #[serde(default)]
    pub kept_archive_bytes: u64,
    /// Bytes in `<root>/cache`: the manifests, indexes and remembered sizes.
    ///
    /// `gc` has named them since 0.84.0 and this line did not, so two commands that answer the
    /// same question printed different totals for one machine. One walk feeds both.
    #[serde(default)]
    pub cache_bytes: u64,
}

/// One toolkit on this machine, and what it costs in disk.
///
/// `bytes` is the tree as it is on disk, not the number recorded at install time: a
/// registry entry goes stale the moment a file is added or removed by hand, and a disk
/// question with a stale answer is worse than no answer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolkitDiskUse {
    pub version: String,
    pub path: std::path::PathBuf,
    pub bytes: u64,
    /// Whether this toolkit can build for the card in the same report.
    ///
    /// `None` when the question cannot be put to it: no card was read, or the tree has no
    /// `nvcc` left to ask. `verify --all` promises the card answer for every toolkit on the
    /// machine, and until 0.87.0 `doctor` listed the trees and answered it for one of them.
    #[serde(default)]
    pub card_supported: Option<bool>,
    /// The newest architecture this toolkit knows, as its own `nvcc` reported it.
    #[serde(default)]
    pub newest: Option<String>,
    /// The card the verdict is about, e.g. `sm_120`, so a row read on its own is not a
    /// claim about a machine the reader cannot see.
    #[serde(default)]
    pub card: Option<String>,
}

/// One line of a toolkit list, borrowing from the report it was built from.
///
/// A five-element tuple was the first version of this, and clippy was right that it reads as a
/// puzzle at the call site: the two fields that matter most here are the card verdict and the
/// card it is about, and neither is guessable from position four and five.
struct ToolkitRow<'a> {
    version: &'a str,
    path: &'a std::path::Path,
    bytes: u64,
    card_supported: Option<bool>,
    card: Option<&'a str>,
}

/// Overall compatibility status
///
/// `PartialEq` because the status is compared in tests and in
/// `status_accounting_for_selection`, and a three-variant enum is cheaper to
/// compare than to match on in five places.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompatibilityStatus {
    Compatible,
    CompatibleWithWarnings,
    Incompatible,
    PrerequisitesMissing,
    Unknown,
}

/// System report generator
pub struct SystemReportGenerator;

/// Judge the compiler against the CUDA line this machine can actually run.
///
/// `doctor` used to judge every GCC against one hardcoded band, so a host whose
/// driver caps at 13.5 was told "GCC 16.2.1 is newer than CUDA 12.x supports (max
/// GCC 13)" and sent to install a GCC 13, while 13.5.1 with that same compiler
/// built a kernel and ran it. The ceiling comes from the driver, not from a
/// constant, and only `Supported` clears `is_compatible`; `Untested` is a
/// warning, never a pass.
fn judge_against_the_cuda_line(system_info: &mut SystemInfo) {
    let Some(compiler) = system_info.compiler.as_mut() else {
        return;
    };
    if !compiler.name.contains("GCC") {
        return;
    }
    let Some(line) = system_info
        .driver
        .as_ref()
        .and_then(|driver| REGISTRY.get_max_cuda_version(&driver.version))
    else {
        return;
    };
    compiler.is_compatible = matches!(
        super::compiler::CompilerInfo::gcc_verdict(&compiler.version, &line),
        super::compiler::GccVerdict::Supported
    );
}

impl SystemReportGenerator {
    /// Detect system information synchronously
    fn detect_system_info_sync() -> CudaMgrResult<SystemInfo> {
        // Detect GPU information
        let gpu = super::gpu::GpuInfo::detect().unwrap_or(None);

        // Detect driver information
        let driver = super::driver::DriverInfo::detect().ok().flatten();

        // Detect compiler information
        // Prefer a compatible compiler, but never hide an installed one that is
        // merely newer than the tested ceiling: "Not detected" for a machine
        // with gcc installed is actively misleading.
        let compiler = super::compiler::CompilerInfo::detect()
            .ok()
            .and_then(|compilers| {
                compilers
                    .iter()
                    .find(|c| c.is_compatible)
                    .or_else(|| compilers.first())
                    .cloned()
            });

        // Detect distribution information
        let distro = super::distro::DistroInfo::detect()?;

        // Detect storage information. A failed or unreadable volume must not
        // abort the report: the probe downgrades to an explicit unknown, so the
        // GPU, driver, compiler and CUDA sections still print.
        let storage_path = super::storage::StorageInfo::reported_path();
        let storage = super::storage::StorageInfo::detect_or_unknown(&storage_path);

        // Detect security information
        let security = super::security::SecurityInfo::detect()?;

        // Detect WSL information
        let wsl = super::wsl::WslInfo::detect().ok();

        // Detect Visual Studio (Windows only)
        let visual_studio = super::visual_studio::VisualStudioInfo::detect().unwrap_or(None);

        Ok(SystemInfo {
            gpu,
            driver,
            compiler,
            glibc: super::glibc::GlibcInfo::detect(),
            distro,
            storage,
            security,
            wsl,
            visual_studio,
        })
    }

    /// Generate a comprehensive system report
    pub async fn generate_report() -> CudaMgrResult<SystemReport> {
        // Detect system information synchronously to avoid runtime conflicts
        let mut system_info = Self::detect_system_info_sync()?;

        judge_against_the_cuda_line(&mut system_info);
        let cuda_detection = CudaInstallation::detect_all_installations()?;

        let mut recommendations = Vec::new();
        let mut warnings = Vec::new();
        let mut errors = Vec::new();

        // Analyze system compatibility
        let compatibility_status = Self::analyze_compatibility(
            &system_info,
            &cuda_detection,
            &mut recommendations,
            &mut warnings,
            &mut errors,
        );

        Ok(SystemReport {
            // Filled by `doctor`, which is the command that knows the selection.
            toolkit_arch: None,
            // Filled by `doctor` too: this generator does not read the registry or walk a
            // tree, and an empty list is the honest answer for the library entry point.
            toolkits: Vec::new(),
            reclaimable_archives_bytes: 0,
            partial_downloads_bytes: 0,
            cache_bytes: 0,
            kept_archive_version: None,
            kept_archive_bytes: 0,
            system_info,
            cuda_detection,
            compatibility_status,
            recommendations,
            warnings,
            errors,
            path_shadow: None,
            lib_shadow: None,
        })
    }

    /// Analyze system compatibility and generate recommendations.
    ///
    /// Public because it is the verdict `doctor` prints, and a verdict is worth testing from
    /// outside the module that computes it: the tests over the disk checks build a machine of
    /// their own rather than hoping CI has a small volume.
    pub fn analyze_compatibility(
        system_info: &SystemInfo,
        cuda_detection: &CudaDetectionResult,
        recommendations: &mut Vec<String>,
        warnings: &mut Vec<String>,
        errors: &mut Vec<String>,
    ) -> CompatibilityStatus {
        let mut has_errors = false;

        let mut has_warnings = false;

        // Check WSL status
        if let Some(wsl) = &system_info.wsl {
            if wsl.is_wsl {
                recommendations.push(format!("WSL Environment detected ({:?})", wsl.version));
                recommendations.push(
                    "Ensure NVIDIA Drivers are installed on the Windows HOST, not inside WSL"
                        .to_string(),
                );
            }
        }

        // Check Visual Studio on Windows
        if cfg!(target_os = "windows") {
            match &system_info.visual_studio {
                Some(vs) => {
                    if vs.is_installed {
                        recommendations.push(format!(
                            "Visual Studio detected: {} ({})",
                            vs.name, vs.version
                        ));
                    } else {
                        // Should not happen if Option is Some, but good for safety
                    }
                }
                None => {
                    // Only strictly an error if we are indeed on Windows and need to compile extensions
                    // But for standard users, it's a strong recommendation/warning
                    warnings.push("Visual Studio C++ Build Tools not found (Required for compiling CUDA kernels)".to_string());
                    recommendations.push(
                        "Install Visual Studio with 'Desktop development with C++' workload"
                            .to_string(),
                    );
                }
            }
        }

        // Check GPU compatibility.
        //
        // A supported GPU used to be pushed here as "GPU X detected". That is a
        // confirmation, not advice: the summary already prints
        // "GPU: X (Compute 8.9)", so the entry repeated a line from ten lines
        // earlier and, worse, occupied one of the three slots `doctor` shows
        // before it truncates to "... and N more". On a healthy machine all
        // three slots were confirmations, so genuine advice was the text that
        // got cut. Confirmations now live only in the summary block; this list
        // is for things the reader can act on.
        match &system_info.gpu {
            Some(gpu) => {
                if !gpu.supports_cuda() {
                    errors.push("No CUDA-compatible GPU detected".to_string());
                    has_errors = true;
                }
            }
            None => {
                errors.push("No GPU detected".to_string());
                has_errors = true;
            }
        }

        // Check driver compatibility
        match &system_info.driver {
            Some(driver) => {
                if driver.version.is_empty() {
                    warnings.push("NVIDIA driver version could not be determined".to_string());
                    has_warnings = true;
                }
                // A detected driver is printed as "Driver: NVIDIA <version>, supports
                // CUDA up to <x>", so it is not repeated here. See the GPU note above.
            }
            None => {
                errors.push("No NVIDIA driver detected".to_string());
                recommendations.push("Install NVIDIA drivers before installing CUDA".to_string());
                has_errors = true;
            }
        }

        // A machine with a driver and no toolkit is the state this tool exists to change,
        // and the report used to end without ever naming the command that does it. The
        // newest version the driver supports is the right suggestion: anything newer cannot
        // load, and anything older is a guessing game. It goes first because `doctor` shows
        // three steps and this is the only one a first run needs.
        if cuda_detection.installations.is_empty() {
            if let Some(ceiling) = system_info
                .driver
                .as_ref()
                .and_then(|driver| driver.max_cuda_version.as_deref())
            {
                recommendations.insert(
                    0,
                    format!(
                        "Start here: `cudamgr install {ceiling} --minimal`, then \
                         `cudamgr verify {ceiling} --compile`. {ceiling} is the newest your \
                         driver can run."
                    ),
                );
            }
        }

        // Check glibc, which can veto compilation entirely - and does so before
        // any compiler gets a say.
        if let Some(glibc) = &system_info.glibc {
            if !glibc.can_compile_cuda12 {
                warnings.push(format!(
                    "glibc {} cannot parse CUDA 12.x headers: math_functions.h and bits/mathcalls.h disagree about noexcept, for every host compiler and with no working flag. Build inside a container whose libc CUDA understands (ubuntu:24.04 has glibc 2.39), or use a CUDA release that supports this glibc.",
                    glibc.version
                ));
                has_warnings = true;
            }
        }

        // Check compiler availability
        match &system_info.compiler {
            Some(compiler) => {
                if compiler.is_compatible {
                    // "Compatible compiler GCC 12.3.0 detected" is the same
                    // confirmation as the "Compiler: ✅ GCC 12.3.0" line above,
                    // so it is only reported when it is not in PATH - which is
                    // the part a reader may have to act on.
                    //
                    // Check if compiler is in PATH
                    if !compiler.is_in_path {
                        if let Some(path) = &compiler.path {
                            recommendations.push(format!(
                                "Compiler found at '{}' but not in PATH. detecting compiler presence in local installation... OK",
                                path
                            ));
                            recommendations.push(format!(
                                "Action Required: Add directory containing '{}' to your PATH environment variable.",
                                compiler.name
                            ));
                        }
                    }
                } else if compiler.name.contains("GCC") {
                    // Actionable: the usual cause is a newer distro shipping a
                    // GCC release nvcc refuses. Tell people the fix, not just
                    // that something is wrong.
                    //
                    // `-allow-unsupported-compiler` is deliberately absent. It
                    // silences the version check and then fails inside libstdc++
                    // on the `__bf16` type CUDA's parser does not know, which was
                    // measured on GCC 14 and GCC 15; recommending it would send
                    // people to a worse error message.
                    //
                    // The install command is per-distro. `apt-get install g++-13`
                    // was the only one measured; Arch has no `gcc13` in its
                    // official repos (checked against the package API, only
                    // `gcc` 16.x), so telling an Arch user to pacman it would be
                    // an invented command that fails.
                    // The line the judgement is about. With no driver there is no
                    // line to judge and nothing to install, so the compiler is not
                    // a finding; skipping rather than returning early keeps the
                    // rest of the analysis intact.
                    if let Some(line) = system_info
                        .driver
                        .as_ref()
                        .and_then(|driver| REGISTRY.get_max_cuda_version(&driver.version))
                    {
                        match crate::system::compiler::CompilerInfo::gcc_verdict(
                            &compiler.version,
                            &line,
                        ) {
                            crate::system::compiler::GccVerdict::TooNew {
                                documented_max, ..
                            } => {
                                warnings.push(format!(
                                    "GCC {} is newer than CUDA {} supports (max GCC {}). {}",
                                    compiler.version,
                                    line,
                                    documented_max,
                                    gcc13_install_hint(&system_info.distro.package_manager)
                                ));
                                has_warnings = true;
                            }
                            crate::system::compiler::GccVerdict::Untested {
                                measured_through,
                                ..
                            } => {
                                // Not a verdict. Say where the evidence stops and name
                                // the check that answers it here.
                                warnings.push(format!(
                                    "GCC {} is newer than this project has measured with CUDA {} \
                                 (measured through GCC {} on x86_64). `cudamgr verify <version> \
                                 --compile` settles it for this machine.",
                                    compiler.version, line, measured_through
                                ));
                                has_warnings = true;
                            }
                            crate::system::compiler::GccVerdict::TooOld { minimum } => {
                                warnings.push(format!(
                                "GCC {} is older than CUDA {} accepts (minimum GCC {}). Install a \
                                 newer host compiler.",
                                compiler.version, line, minimum
                            ));
                                has_warnings = true;
                            }
                            _ => {}
                        }
                    }
                } else if compiler.name.contains("MSVC")
                    && crate::system::compiler::CompilerInfo::is_msvc_newer_than_tested(
                        &compiler.version,
                    )
                {
                    // Same shape as the GCC case: the compiler is installed and
                    // merely above the band we can vouch for, so say that instead
                    // of "not detected" or a bare "may not work".
                    warnings.push(format!(
                        "MSVC {} is newer than any toolchain CudaMgr has verified against; nvcc may refuse it (pass -allow-unsupported-compiler at your own risk)",
                        compiler.version
                    ));
                    has_warnings = true;
                } else {
                    warnings.push(format!(
                        "Compiler {} {} may not be compatible with CUDA; install a supported version before building",
                        compiler.name, compiler.version
                    ));
                    has_warnings = true;
                }
            }
            None => {
                errors.push("No compatible compiler detected".to_string());
                recommendations.push(
                    "Install a compatible compiler (GCC on Linux, MSVC on Windows)".to_string(),
                );
                has_errors = true;
            }
        }

        // Check storage space. An unmeasured volume is a warning that names the
        // reason, not an error and not "0 GB free".
        if let Some(reason) = &system_info.storage.unknown_reason {
            warnings.push(format!("Free space could not be checked: {}", reason));
            has_warnings = true;
        } else if !system_info.storage.has_sufficient_space {
            // A health check is not an install. This was an error, which made the status
            // `Incompatible` and `doctor` exit non-zero, so a machine that runs CUDA perfectly
            // well was reported as broken because its disk is small. The figure a full install
            // wants is still worth saying, and it is said with the space measured, in the unit
            // measured, against the volume it is about.
            warnings.push(format!(
                "Only {}; a full toolkit install wants about {} free, and \
                 `cudamgr install --minimal` needs far less.",
                system_info.storage.available_line(),
                crate::install::downloader::format_bytes(6 * 1024 * 1024 * 1024)
            ));
            has_warnings = true;
        }
        // Sufficient space is printed as "Storage: <figure> available"; it is not a
        // step, and repeating it here evicted actionable advice from the list.

        // Check security settings
        let security_issues = system_info.security.get_security_issues();
        for issue in security_issues {
            if issue.contains("required") || issue.contains("Cannot") {
                errors.push(issue);
                has_errors = true;
            } else {
                warnings.push(issue);
                has_warnings = true;
            }
        }

        // No admin recommendation: a CudaMgr install is user-scoped by design.

        if system_info.security.secure_boot_enabled {
            recommendations
                .push("Consider disabling Secure Boot if driver installation fails".to_string());
        }

        // Check PATH configuration
        let path_recommendations = system_info
            .security
            .path_configuration
            .get_recommendations();
        recommendations.extend(path_recommendations);

        if system_info.security.has_path_conflicts() {
            warnings
                .push("Conflicting CUDA paths detected in PATH environment variable".to_string());
            has_warnings = true;
        }

        // Check existing CUDA installations. Their count and paths are printed
        // under "Existing CUDA Installations:", so the count is not repeated as a
        // next step - "1. 1 existing CUDA installation(s) detected" was both a
        // non-step and a duplicate. Only a broken installation, which needs
        // attention, is reported below.
        if !cuda_detection.installations.is_empty() {
            for installation in &cuda_detection.installations {
                if !installation.is_valid() {
                    warnings.push(format!(
                        "CUDA {} installation at {} appears to be incomplete",
                        installation.version,
                        installation.install_path.display()
                    ));
                    has_warnings = true;
                }
            }
        }

        // Check for conflicts
        if !cuda_detection.conflicts.is_empty() {
            for conflict in &cuda_detection.conflicts {
                warnings.push(format!("Conflict detected: {}", conflict.description));
                recommendations.push(conflict.resolution_suggestion.clone());
                has_warnings = true;
            }
        }

        // Check for hardware compatibility first
        let hardware_compatible = system_info.gpu.is_some() && system_info.driver.is_some();

        // Determine overall compatibility status
        if has_errors {
            if hardware_compatible {
                // Determine if errors are just missing prerequisites
                let only_setup_errors = errors.iter().all(
                    |e| {
                        e.contains("required")
                            || e.contains("compiler")
                            || e.contains("Cannot install")
                    }, // Admin error
                );

                if only_setup_errors {
                    CompatibilityStatus::PrerequisitesMissing
                } else {
                    CompatibilityStatus::Incompatible
                }
            } else {
                CompatibilityStatus::Incompatible
            }
        } else if has_warnings {
            CompatibilityStatus::CompatibleWithWarnings
        } else {
            CompatibilityStatus::Compatible
        }
    }
}

impl SystemReport {
    /// Every toolkit on this machine, one line each, with the disk it takes.
    ///
    /// One function for both text views, because they had already drifted apart. The summary
    /// printed the measured trees in `format_bytes`; `doctor --verbose` printed the detection
    /// scan as `(N GB)` from integer division, so a toolkit cudamgr installed was missing from
    /// it and a sub-gigabyte tree read `0 GB`. Same machine, two descriptions.
    ///
    /// `toolkits` is empty for a report built by the library entry point and for one read back
    /// from an older cache, so the detection scan is the fallback, in the same format rather
    /// than a second one.
    pub fn toolkit_rows(&self) -> Vec<String> {
        let driver = self
            .system_info
            .driver
            .as_ref()
            .map(|info| info.version.clone());
        // The card verdict travels with each row, so a machine with three toolkits gets three
        // answers here and not one. Nothing is asked of a row that has no verdict: the
        // detection fallback is a scan, and asking its `nvcc` twice would print a different
        // answer than the JSON document beside it.
        let rows: Vec<ToolkitRow> = if self.toolkits.is_empty() {
            self.cuda_detection
                .installations
                .iter()
                .map(|installation| ToolkitRow {
                    version: installation.version.as_str(),
                    path: installation.install_path.as_path(),
                    bytes: installation.size_bytes,
                    card_supported: None,
                    card: None,
                })
                .collect()
        } else {
            self.toolkits
                .iter()
                .map(|toolkit| ToolkitRow {
                    version: toolkit.version.as_str(),
                    path: toolkit.path.as_path(),
                    bytes: toolkit.bytes,
                    card_supported: toolkit.card_supported,
                    card: toolkit.card.as_deref(),
                })
                .collect()
        };
        rows.into_iter()
            .map(
                |ToolkitRow {
                     version,
                     path,
                     bytes,
                     card_supported,
                     card,
                 }| {
                    // The driver note is the summary's: the row says what the toolkit is, and the
                    // bracket says whether this driver can run it.
                    let support = REGISTRY.driver_support(version, driver.as_deref());
                    let note = if support.is_known_problem() {
                        format!(
                            " [this driver runs CUDA up to {}]",
                            support.max_cuda.as_deref().unwrap_or("an older line")
                        )
                    } else {
                        String::new()
                    };
                    // The card verdict sits before the driver note: whether a toolkit can build
                    // for this card at all is the question `verify --all` promises to answer, and
                    // a driver that runs it is no use if the toolkit is too old for the silicon.
                    let card_note = match (card, card_supported) {
                        (Some(card), Some(true)) => format!(" [builds for {card}]"),
                        (Some(card), Some(false)) => {
                            format!(" [cannot build for this {card} card]")
                        }
                        _ => String::new(),
                    };
                    format!(
                        "{} at {} ({}){}{}",
                        version,
                        path.display(),
                        crate::install::downloader::format_bytes(bytes),
                        card_note,
                        note
                    )
                },
            )
            .collect()
    }

    /// The reclaimable sentence, or `None` when there is nothing to reclaim.
    ///
    /// Built here rather than in each printer, so the two cannot print different totals for
    /// one machine. The flags named are the ones that would take each kind of byte, which is
    /// why the line ends in a command a reader can paste.
    pub fn reclaimable_note(&self) -> Option<String> {
        let archives = self.reclaimable_archives_bytes;
        let partials = self.partial_downloads_bytes;
        let caches = self.cache_bytes;
        // The archive of the toolkit in use is not reclaimable, and that is the whole point:
        // `install --force` of that tree reads it instead of the network. It is named in its
        // own sentence rather than silently missing from the total.
        let kept = self
            .kept_archive_version
            .as_deref()
            .map(|version| (version.to_string(), self.kept_archive_bytes));
        if archives == 0 && partials == 0 && caches == 0 && kept.is_none() {
            return None;
        }
        let bytes = |value: u64| crate::install::downloader::format_bytes(value);
        let mut parts = Vec::new();
        let mut flags = Vec::new();
        if archives > 0 {
            parts.push(format!(
                "{} in install archives no reinstall needs",
                bytes(archives)
            ));
            flags.push("--include-archives");
        }
        if partials > 0 {
            parts.push(format!("{} in partial downloads", bytes(partials)));
            flags.push("--include-partials");
        }
        if caches > 0 {
            parts.push(format!("{} in cached manifests and indexes", bytes(caches)));
            flags.push("--include-caches");
        }
        let reclaimable = if parts.is_empty() {
            String::new()
        } else {
            format!(
                "{} (cudamgr gc --yes {})",
                parts.join(" and "),
                flags.join(" ")
            )
        };
        let kept_sentence = kept.map(|(version, bytes)| {
            format!(
                "The {} archive of {version} is kept: reinstalling that toolkit reads it \
                 instead of the network.",
                crate::install::downloader::format_bytes(bytes)
            )
        });
        match (reclaimable.is_empty(), kept_sentence) {
            (true, Some(kept)) => Some(kept),
            (false, Some(kept)) => Some(format!("{reclaimable} {kept}")),
            (false, None) => Some(reclaimable),
            (true, None) => None,
        }
    }
}

impl fmt::Display for SystemReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "=== CUDA System Compatibility Report ===")?;
        writeln!(f)?;

        // Overall status
        writeln!(f, "Overall Status: {}", self.compatibility_status)?;
        writeln!(f)?;

        // System Information
        writeln!(f, "=== System Information ===")?;
        if self
            .system_info
            .distro
            .version
            .starts_with(&self.system_info.distro.name)
        {
            writeln!(f, "OS: {}", self.system_info.distro.version)?;
        } else {
            writeln!(
                f,
                "OS: {} {}",
                self.system_info.distro.name, self.system_info.distro.version
            )?;
        }

        if let Some(gpu) = &self.system_info.gpu {
            let memory_str = gpu
                .memory_mb
                .map(|m| format!("{} MB", m))
                .unwrap_or_else(|| "Unknown".to_string());
            let compute_str = gpu
                .compute_capability
                .map(|(major, minor)| format!("Compute {}.{}", major, minor))
                .unwrap_or_else(|| "Unknown".to_string());
            writeln!(f, "GPU: {} ({}, {})", gpu.name, memory_str, compute_str)?;
        } else {
            writeln!(f, "GPU: Not detected")?;
        }

        if let Some(driver) = &self.system_info.driver {
            let cuda_version = driver.max_cuda_version.as_deref().unwrap_or("Unknown");
            writeln!(
                f,
                "Driver: NVIDIA {} (Max CUDA {})",
                driver.version, cuda_version
            )?;
        } else {
            writeln!(f, "Driver: Not detected")?;
        }

        if let Some(compiler) = &self.system_info.compiler {
            writeln!(
                f,
                "Compiler: {} {} (Compatible: {})",
                compiler.name, compiler.version, compiler.is_compatible
            )?;
        } else {
            writeln!(f, "Compiler: Not detected")?;
        }

        // Which `nvcc` wins comes right after the compiler, because it is the
        // same question one level down: a compiler is present, but is it the
        // one this selection installed? The note is printed only when there is
        // something to fix; the resolved line always is, since "which one am I
        // running" is a fair question even with the expected answer.
        if let Some(shadow) = &self.path_shadow {
            writeln!(f, "{}", shadow.runs_line())?;
            if let Some(note) = shadow.note() {
                writeln!(f, "WARNING: {note}")?;
            } else if shadow.active_version.is_some() {
                let version = shadow.active_version.as_deref().unwrap_or_default();
                writeln!(f, "The selected {version} is the one your shell runs.")?;
            }
        }

        // The runtime half of the same question. A wrong `nvcc` prints its own
        // version and can be compared by hand; a wrong `libcudart` shows up as a
        // symbol error or a driver complaint from a program that compiled fine.
        if let Some(shadow) = &self.lib_shadow {
            writeln!(f, "{}", shadow.loads_line())?;
            if let Some(note) = shadow.note() {
                writeln!(f, "WARNING: {note}")?;
            }
        }

        // The measured unit, from the same clause the summary prints: this line used to divide
        // by a gibibyte first, so 900 MB of free space read `0 GB available`.
        writeln!(f, "Storage: {}", self.system_info.storage.available_line())?;
        writeln!(
            f,
            "Admin Privileges: {}",
            self.system_info.security.privilege_summary()
        )?;
        writeln!(
            f,
            "Secure Boot: {}",
            if self.system_info.security.secure_boot_enabled {
                "Enabled"
            } else {
                "Disabled"
            }
        )?;

        if let Some(wsl) = &self.system_info.wsl {
            if wsl.is_wsl {
                writeln!(
                    f,
                    "Environment: WSL ({:?}) - {}",
                    wsl.version, wsl.distribution
                )?;
            }
        }

        if let Some(vs) = &self.system_info.visual_studio {
            writeln!(f, "Visual Studio: {} (v{})", vs.name, vs.version)?;
        }
        writeln!(f)?;

        // CUDA Installations. The same rows the summary prints, from the same function, so a
        // reader comparing the two views is comparing one description of the machine.
        let toolkit_rows = self.toolkit_rows();
        if !toolkit_rows.is_empty() {
            writeln!(f, "=== CUDA toolkits on this machine ===")?;
            for row in &toolkit_rows {
                writeln!(f, "  {row}")?;
            }
            writeln!(f)?;
        }

        // The other half of the disk question, in the summary's words.
        if let Some(note) = self.reclaimable_note() {
            writeln!(f, "=== Reclaimable ===")?;
            writeln!(f, "  {note}")?;
            writeln!(f)?;
        }

        // System CUDA
        if let Some(system_cuda) = &self.cuda_detection.system_cuda {
            writeln!(f, "=== System CUDA (in PATH) ===")?;
            if let Some(version) = &system_cuda.nvcc_version {
                writeln!(f, "  NVCC Version: {}", version)?;
            }
            if let Some(path) = &system_cuda.nvcc_path {
                writeln!(f, "  NVCC Path: {}", path.display())?;
            }
            writeln!(f)?;
        }

        // Conflicts
        if !self.cuda_detection.conflicts.is_empty() {
            writeln!(f, "=== Conflicts Detected ===")?;
            for conflict in &self.cuda_detection.conflicts {
                writeln!(f, "  {}: {}", conflict.conflict_type, conflict.description)?;
                writeln!(f, "    Resolution: {}", conflict.resolution_suggestion)?;
            }
            writeln!(f)?;
        }

        // Errors
        if !self.errors.is_empty() {
            writeln!(f, "=== Errors ===")?;
            for error in &self.errors {
                writeln!(f, "  ❌ {}", error)?;
            }
            writeln!(f)?;
        }

        // Warnings
        if !self.warnings.is_empty() {
            writeln!(f, "=== Warnings ===")?;
            for warning in &self.warnings {
                writeln!(f, "  ⚠️  {}", warning)?;
            }
            writeln!(f)?;
        }

        // Recommendations
        if !self.recommendations.is_empty() {
            writeln!(f, "=== Recommendations ===")?;
            for recommendation in &self.recommendations {
                writeln!(f, "  💡 {}", recommendation)?;
            }
        }

        Ok(())
    }
}

impl fmt::Display for CompatibilityStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CompatibilityStatus::Compatible => write!(f, "✅ Compatible"),
            CompatibilityStatus::CompatibleWithWarnings => {
                write!(f, "⚠️  Compatible (with warnings)")
            }
            CompatibilityStatus::Incompatible => write!(f, "❌ Incompatible"),
            CompatibilityStatus::PrerequisitesMissing => {
                write!(f, "⚠️  Compatible (Prerequisites Missing)")
            }
            CompatibilityStatus::Unknown => write!(f, "❓ Unknown"),
        }
    }
}

impl fmt::Display for super::cuda::ConflictType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            super::cuda::ConflictType::MultipleVersionsInPath => {
                write!(f, "Multiple Versions in PATH")
            }
            super::cuda::ConflictType::EnvironmentVariableMismatch => {
                write!(f, "Environment Variable Mismatch")
            }
            super::cuda::ConflictType::SystemPackageConflict => {
                write!(f, "System Package Conflict")
            }
            super::cuda::ConflictType::SymlinkConflict => write!(f, "Symlink Conflict"),
        }
    }
}

#[cfg(test)]
mod gcc13_hint_tests {
    use super::gcc13_install_hint;
    use crate::system::distro::PackageManager;

    #[test]
    fn apt_gets_the_measured_command() {
        let hint = gcc13_install_hint(&PackageManager::Apt);
        assert!(hint.contains("apt-get install -y g++-13"), "{hint}");
    }

    #[test]
    fn arch_is_not_told_to_pacman_a_package_that_does_not_exist() {
        // Checked against the Arch package API: no `gcc13` in the official repos.
        let hint = gcc13_install_hint(&PackageManager::Pacman);
        assert!(hint.contains("AUR"), "{hint}");
        assert!(!hint.contains("pacman -S"), "{hint}");
    }

    #[test]
    fn unknown_distros_get_a_generic_but_actionable_sentence() {
        for pm in [
            PackageManager::Dnf,
            PackageManager::Zypper,
            PackageManager::Unknown,
        ] {
            let hint = gcc13_install_hint(&pm);
            assert!(hint.contains("-ccbin g++-13"), "{hint}");
            assert!(!hint.contains("apt-get"), "{hint}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::distro::{DistroInfo, LinuxDistro, OsType, PackageManager};
    use crate::system::driver::DriverInfo;
    use crate::system::gpu::{GpuInfo, GpuVendor};
    use crate::system::security::{PathConfigInfo, SecurityInfo};
    use crate::system::storage::StorageInfo;
    use crate::system::timestamp::Timestamp;

    fn system_info(storage: StorageInfo) -> SystemInfo {
        SystemInfo {
            glibc: Some(crate::system::glibc::GlibcInfo::from_version_str("2.39").expect("parses")),
            gpu: Some(GpuInfo {
                name: "NVIDIA GeForce RTX 4090".to_string(),
                vendor: GpuVendor::Nvidia,
                memory_mb: Some(24_576),
                compute_capability: Some((8, 9)),
                driver_version: Some("576.52".to_string()),
                pci_id: None,
            }),
            driver: Some(DriverInfo::new(
                "576.52".to_string(),
                true,
                true,
                Some("12.9".to_string()),
            )),
            compiler: Some(crate::system::compiler::CompilerInfo::new(
                "GCC".to_string(),
                "12.3.0".to_string(),
                true,
                Some("/usr/bin/gcc".to_string()),
                true,
            )),
            distro: DistroInfo {
                os_type: OsType::Linux(LinuxDistro::Generic("Test".to_string())),
                name: "Test OS".to_string(),
                version: "1.0".to_string(),
                kernel_version: None,
                package_manager: PackageManager::Unknown,
            },
            storage,
            security: SecurityInfo {
                secure_boot_enabled: false,
                has_admin_privileges: false,
                can_install_drivers: false,
                uefi_mode: false,
                secure_boot_details: None,
                path_configuration: PathConfigInfo {
                    cuda_in_path: false,
                    conflicting_cuda_paths: Vec::new(),
                    path_entries: Vec::new(),
                    cuda_home_set: false,
                    cuda_home_path: None,
                },
            },
            wsl: None,
            visual_studio: None,
        }
    }

    fn detection() -> CudaDetectionResult {
        CudaDetectionResult {
            installations: Vec::new(),
            conflicts: Vec::new(),
            system_cuda: None,
        }
    }

    /// The list `doctor` renders as "Next Steps" must hold steps. A healthy
    /// machine used to fill all three visible slots with confirmations ("GPU …
    /// detected", "NVIDIA driver … detected", "Sufficient disk space …"), each
    /// repeating a line already in the summary, and the genuine advice was what
    /// got truncated to "... and N more".
    #[test]
    fn a_healthy_system_offers_no_confirmation_as_a_next_step() {
        let mut recommendations = Vec::new();
        let (mut warnings, mut errors) = (Vec::new(), Vec::new());
        let status = SystemReportGenerator::analyze_compatibility(
            &system_info(StorageInfo::new(54, 100, "~/.cudamgr".to_string(), 15)),
            &detection(),
            &mut recommendations,
            &mut warnings,
            &mut errors,
        );

        assert!(
            errors.is_empty(),
            "the fixture is meant to be healthy: {errors:?}"
        );
        assert!(
            matches!(status, CompatibilityStatus::Compatible),
            "the fixture is meant to be healthy, got {status:?}"
        );
        // The first run of this test only had the GPU/driver/disk/compiler cases,
        // because the fixture had no installation; "1 existing CUDA
        // installation(s) detected" then turned up in a real `doctor` run.
        let mut with_cuda = detection();
        with_cuda.installations = vec![CudaInstallation {
            version: "12.6".to_string(),
            install_path: std::path::PathBuf::from("/opt/cuda"),
            toolkit_path: std::path::PathBuf::from("/opt/cuda"),
            runtime_version: Some("12.6".to_string()),
            driver_version: Some("576.52".to_string()),
            install_date: Timestamp::now(),
            size_bytes: 0,
            is_active: true,
            components: Vec::new(),
        }];
        SystemReportGenerator::analyze_compatibility(
            &system_info(StorageInfo::new(54, 100, "~/.cudamgr".to_string(), 15)),
            &with_cuda,
            &mut recommendations,
            &mut warnings,
            &mut errors,
        );

        for entry in &recommendations {
            let lower = entry.to_lowercase();
            assert!(
                !lower.contains("detected") && !lower.contains("available:"),
                "a confirmation is not a next step: {entry:?}"
            );
        }
    }

    #[test]
    fn a_machine_with_no_toolkit_is_told_what_to_type() {
        let (mut recommendations, mut warnings, mut errors) = (Vec::new(), Vec::new(), Vec::new());
        SystemReportGenerator::analyze_compatibility(
            &system_info(StorageInfo::new(54, 100, "~/.cudamgr".to_string(), 15)),
            &detection(),
            &mut recommendations,
            &mut warnings,
            &mut errors,
        );

        let first = recommendations
            .first()
            .unwrap_or_else(|| panic!("no recommendations: {recommendations:?}"));

        // The driver fixture says 12.9, and the command has to name that version twice:
        // once to install it, once to prove it.
        assert!(first.contains("cudamgr install 12.9"), "{first}");
        assert!(first.contains("cudamgr verify 12.9 --compile"), "{first}");
        assert!(first.starts_with("Start here:"), "it leads: {first}");
    }

    /// What `doctor` says about the compiler has to be about the CUDA line this
    /// machine can run, and it has to be the same answer the summary line gives.
    ///
    /// Measured on the development host (driver 620.85.02, ceiling 13.5, GCC
    /// 16.2.1): `cudamgr install 13.5 --minimal`, then `nvcc -arch=sm_75 add.cu`
    /// compiled and the program printed the right answer. `doctor` reported
    /// "GCC 16.2.1 is newer than CUDA 12.x supports (max GCC 13)" anyway. The
    /// second half of this test is why the warning still exists: a driver that
    /// really does cap at 12.2 cannot compile with a GCC 16, and there the
    /// advice to line up a GCC 13 is correct.
    #[test]
    fn a_gcc_finding_names_the_line_the_driver_caps_at() {
        fn doctor_for(driver: &str, cuda: &str, gcc: &str) -> (Vec<String>, Vec<String>) {
            let mut info = system_info(StorageInfo::new(54, 100, "~/.cudamgr".to_string(), 15));
            info.driver = Some(DriverInfo::new(
                driver.to_string(),
                true,
                true,
                Some(cuda.to_string()),
            ));
            info.compiler = Some(crate::system::compiler::CompilerInfo::new(
                "GCC".to_string(),
                gcc.to_string(),
                false,
                Some("/usr/bin/gcc".to_string()),
                true,
            ));
            judge_against_the_cuda_line(&mut info);
            let (mut recommendations, mut warnings, mut errors) =
                (Vec::new(), Vec::new(), Vec::new());
            SystemReportGenerator::analyze_compatibility(
                &info,
                &detection(),
                &mut recommendations,
                &mut warnings,
                &mut errors,
            );
            (warnings, recommendations)
        }

        let (warnings, recommendations) = doctor_for("620.85.02", "13.5", "16.2.1");
        assert!(
            !warnings.iter().any(|w| w.contains("GCC")),
            "13.5 with this compiler is measured working: {warnings:?}"
        );
        assert!(
            !recommendations.iter().any(|r| r.contains("g++-13")),
            "nothing to install on this host: {recommendations:?}"
        );

        let (warnings, _) = doctor_for("535.104.05", "12.2", "16.2.1");
        let warning = warnings
            .iter()
            .find(|w| w.contains("GCC"))
            .unwrap_or_else(|| panic!("a 12.2 ceiling does make GCC 16 too new: {warnings:?}"));
        assert!(
            warning.contains("CUDA 12.2 supports (max GCC 13)"),
            "the line is the driver's, not a constant: {warning}"
        );
    }

    #[test]
    fn a_machine_that_already_has_a_toolkit_is_not_told_to_start() {
        let mut with_cuda = detection();
        with_cuda.installations = vec![CudaInstallation {
            version: "12.6".to_string(),
            install_path: std::path::PathBuf::from("/opt/cuda"),
            toolkit_path: std::path::PathBuf::from("/opt/cuda"),
            runtime_version: Some("12.6".to_string()),
            driver_version: Some("576.52".to_string()),
            install_date: Timestamp::now(),
            size_bytes: 0,
            is_active: true,
            components: Vec::new(),
        }];

        let (mut recommendations, mut warnings, mut errors) = (Vec::new(), Vec::new(), Vec::new());
        SystemReportGenerator::analyze_compatibility(
            &system_info(StorageInfo::new(54, 100, "~/.cudamgr".to_string(), 15)),
            &with_cuda,
            &mut recommendations,
            &mut warnings,
            &mut errors,
        );

        assert!(
            !recommendations
                .iter()
                .any(|entry| entry.contains("Start here")),
            "a machine with a toolkit is not a first run: {recommendations:?}"
        );
    }

    #[test]
    fn without_a_driver_there_is_no_version_to_suggest() {
        let mut bare = system_info(StorageInfo::new(54, 100, "~/.cudamgr".to_string(), 15));
        bare.driver = None;

        let (mut recommendations, mut warnings, mut errors) = (Vec::new(), Vec::new(), Vec::new());
        SystemReportGenerator::analyze_compatibility(
            &bare,
            &detection(),
            &mut recommendations,
            &mut warnings,
            &mut errors,
        );

        assert!(
            !recommendations
                .iter()
                .any(|entry| entry.contains("Start here")),
            "nothing can be suggested before a driver exists: {recommendations:?}"
        );
        assert!(
            recommendations
                .iter()
                .any(|entry| entry.contains("Install NVIDIA drivers")),
            "the driver itself is the next step: {recommendations:?}"
        );
    }

    /// A probe that could not read the volume is a warning that names the reason,
    /// never "0 GB free" and never an error. `doctor` has to keep going.
    #[test]
    fn unknown_storage_is_a_warning_not_an_error() {
        let reason = "Get-Volume -DriveLetter C returned nothing usable";
        let system_info = system_info(StorageInfo::unknown(
            r"\\server\share\CUDA",
            reason.to_string(),
        ));

        let (mut recommendations, mut warnings, mut errors) = (Vec::new(), Vec::new(), Vec::new());
        let status = SystemReportGenerator::analyze_compatibility(
            &system_info,
            &detection(),
            &mut recommendations,
            &mut warnings,
            &mut errors,
        );

        assert!(
            warnings.iter().any(|warning| warning.contains(reason)),
            "the reason must reach the user: {warnings:?}"
        );
        assert!(
            !errors
                .iter()
                .any(|error| error.contains("Insufficient disk space")),
            "an unmeasured volume is not a full disk: {errors:?}"
        );
        assert!(
            !recommendations
                .iter()
                .any(|recommendation| recommendation.contains("Sufficient disk space")),
            "must not claim space it never measured: {recommendations:?}"
        );
        // Everything else is a healthy machine, so the unmeasured volume alone
        // decides the status: a warning, not a failure.
        assert!(
            matches!(status, CompatibilityStatus::CompatibleWithWarnings),
            "unmeasured storage must not escalate: {status:?}"
        );

        let report = SystemReport {
            system_info,
            cuda_detection: detection(),
            compatibility_status: status,
            recommendations,
            warnings,
            errors,
            path_shadow: None,
            lib_shadow: None,
            toolkit_arch: None,
            toolkits: Vec::new(),
            reclaimable_archives_bytes: 0,
            partial_downloads_bytes: 0,
            cache_bytes: 0,
            kept_archive_version: None,
            kept_archive_bytes: 0,
        };
        let rendered = report.to_string();

        // Storage reads as unknown, with the reason, and the rest still prints.
        assert!(rendered.contains("Storage: unknown"), "{rendered}");
        assert!(rendered.contains(reason), "{rendered}");
        assert!(
            rendered.contains("GPU: NVIDIA GeForce RTX 4090"),
            "{rendered}"
        );
        assert!(rendered.contains("Driver: NVIDIA 576.52"), "{rendered}");
        assert!(rendered.contains("Admin Privileges:"), "{rendered}");
    }

    /// The measured path keeps its old rendering, so this change is only visible
    /// where it should be.
    #[test]
    fn measured_storage_still_renders_gigabytes() {
        let system_info = system_info(StorageInfo::from_probe("/x", Ok((100 << 30, 500 << 30))));

        let report = SystemReport {
            system_info,
            cuda_detection: detection(),
            compatibility_status: CompatibilityStatus::Compatible,
            recommendations: Vec::new(),
            warnings: Vec::new(),
            errors: Vec::new(),
            path_shadow: None,
            lib_shadow: None,
            toolkit_arch: None,
            toolkits: Vec::new(),
            reclaimable_archives_bytes: 0,
            partial_downloads_bytes: 0,
            cache_bytes: 0,
            kept_archive_version: None,
            kept_archive_bytes: 0,
        };
        let rendered = report.to_string();

        assert!(
            rendered.contains("Storage: 100.0 GB available"),
            "{rendered}"
        );
        assert!(!rendered.contains("Storage: unknown"), "{rendered}");
    }
}

/// How to obtain a GCC 13 on this distro, as a sentence that finishes
/// "GCC X is newer than CUDA 12.x supports (max GCC 13).".
///
/// Only the `apt` path is measured end to end (`ubuntu:24.04` ships `g++-13`,
/// which is what the container workflow compiles with). Arch is called out
/// because its official repos genuinely do not carry a `gcc13`; everything else
/// stays generic rather than guessing a package name that may not exist.
pub(crate) fn gcc13_install_hint(
    package_manager: &crate::system::distro::PackageManager,
) -> &'static str {
    use crate::system::distro::PackageManager;
    match package_manager {
        PackageManager::Apt => {
            "Install one and point nvcc at it: `sudo apt-get install -y g++-13` then `nvcc -ccbin g++-13 ...`."
        }
        PackageManager::Pacman => {
            "Arch's official repos have no `gcc13` package, so take one from the AUR or build inside a container that has `g++-13`, then `nvcc -ccbin g++-13 ...`."
        }
        _ => {
            "Install a GCC 13 for your distribution (or build inside a container that has `g++-13`), then point nvcc at it: `nvcc -ccbin g++-13 ...`."
        }
    }
}
