//! A health check is not an install: a small volume is a warning, not a failure.
//!
//! `doctor` answered "Insufficient disk space" as an **error** whenever the volume had less
//! than a flat six gigabytes free. An error makes the status `Incompatible` and the command
//! exit non-zero, so a machine that runs CUDA perfectly well was reported as broken because
//! its disk was small, and `doctor` refused to say it was fine while installing nothing.
//!
//! The requirement is real, but it belongs to the command that spends the space. Here it is a
//! warning that names the figure measured, the volume it is about, and what a full install
//! wants, so a reader can decide.

use cudamgr::system::{
    CompatibilityStatus, CudaDetectionResult, StorageInfo, SystemInfo, SystemReportGenerator,
};

const GIB: u64 = 1024 * 1024 * 1024;

/// A healthy machine whose only remarkable fact is the size of its volume.
fn machine_with(storage: StorageInfo) -> SystemInfo {
    let mut system_info: SystemInfo = serde_json::from_value(serde_json::json!({
        "gpu": {
            "name": "NVIDIA GeForce GTX 1650",
            "vendor": "Nvidia",
            "memory_mb": 4096,
            "compute_capability": [7, 5],
            "driver_version": "620.85.02",
            "pci_id": null
        },
        "driver": {
            "version": "620.85.02",
            "is_installed": true,
            "supports_cuda": true,
            "max_cuda_version": "13.5"
        },
        "compiler": {
            "name": "GCC",
            "version": "16.2.1",
            "is_compatible": true,
            "path": "/usr/bin/gcc",
            "is_in_path": true
        },
        "glibc": null,
        "distro": {
            "os_type": { "Linux": { "Generic": "Test" } },
            "name": "Test OS",
            "version": "1.0",
            "kernel_version": null,
            "package_manager": "Unknown"
        },
        "storage": {
            "available_space_gb": storage.available_space_gb,
            "total_space_gb": storage.total_space_gb,
            "install_path": storage.install_path.clone(),
            "has_sufficient_space": storage.has_sufficient_space,
            "unknown_reason": storage.unknown_reason.clone()
        },
        "security": {
            "secure_boot_enabled": false,
            "has_admin_privileges": false,
            "can_install_drivers": false,
            "uefi_mode": false,
            "secure_boot_details": null,
            "path_configuration": {
                "cuda_in_path": true,
                "conflicting_cuda_paths": [],
                "path_entries": [],
                "cuda_home_set": false,
                "cuda_home_path": null
            }
        },
        "wsl": null,
        "visual_studio": null
    }))
    .expect("system info");
    system_info.storage = storage;
    system_info
}

fn detection() -> CudaDetectionResult {
    CudaDetectionResult {
        installations: Vec::new(),
        system_cuda: None,
        conflicts: Vec::new(),
    }
}

/// Run the analysis on the given machine, returning the verdict and both lists.
fn analyze(storage: StorageInfo) -> (CompatibilityStatus, Vec<String>, Vec<String>, Vec<String>) {
    let mut recommendations = Vec::new();
    let mut warnings = Vec::new();
    let mut errors = Vec::new();
    let status = SystemReportGenerator::analyze_compatibility(
        &machine_with(storage),
        &detection(),
        &mut recommendations,
        &mut warnings,
        &mut errors,
    );
    (status, recommendations, warnings, errors)
}

/// Two gigabytes free is a machine to warn about, not a machine to fail.
#[test]
fn a_small_volume_is_a_warning_not_an_error() {
    let storage = StorageInfo::from_probe("/home/someone", Ok((2 * GIB, 500 * GIB)));
    let (status, _recommendations, warnings, errors) = analyze(storage);

    assert!(
        errors.is_empty(),
        "nothing is wrong with a machine that can run CUDA: {errors:?}"
    );
    assert!(
        matches!(status, CompatibilityStatus::CompatibleWithWarnings),
        "and `doctor` exits zero for warnings, non-zero for errors: {status:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("2.0 GB available")),
        "the warning names the figure it measured: {warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("/home/someone")),
        "and the volume it is about: {warnings:?}"
    );
}

/// A machine with room is not warned about at all.
#[test]
fn a_roomy_volume_says_nothing() {
    let storage = StorageInfo::from_probe("/home/someone", Ok((50 * GIB, 500 * GIB)));
    let (status, _recommendations, warnings, errors) = analyze(storage);

    assert!(errors.is_empty(), "{errors:?}");
    assert!(
        !warnings
            .iter()
            .any(|warning| warning.contains("available for")),
        "no space warning on a machine that has room: {warnings:?}"
    );
    assert!(
        matches!(
            status,
            CompatibilityStatus::Compatible | CompatibilityStatus::CompatibleWithWarnings
        ),
        "{status:?}"
    );
}
