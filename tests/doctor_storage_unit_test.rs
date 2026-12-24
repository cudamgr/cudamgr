//! The free-space figure `doctor` prints is the unit the probe measured.
//!
//! `StorageInfo` kept the probe's answer already divided by a gibibyte, and every printer
//! formatted that integer: a volume with 900 MB free printed `Storage: 0 GB available`, and
//! the error that blocks an install said `Available: 0 GB`. Zero is the one number a reader
//! cannot act on, and this machine state, a nearly full disk, is exactly when the line is read.
//!
//! These tests build a report in memory instead of finding a full disk to run on. A test that
//! needs 900 MB of free space to be 900 MB of free space is not a test that runs in CI.

use cudamgr::system::{
    CompatibilityStatus, CudaDetectionResult, StorageInfo, SystemInfo, SystemReport,
};

/// A report whose only interesting field is the volume, which is what the line prints.
fn report_with(storage: StorageInfo) -> SystemReport {
    let mut system_info: SystemInfo = serde_json::from_value(serde_json::json!({
        "gpu": null,
        "driver": null,
        "compiler": null,
        "glibc": null,
        "distro": {
            "os_type": { "Linux": { "Generic": "Test" } },
            "name": "Arch Linux",
            "version": "Arch Linux",
            "kernel_version": null,
            "package_manager": "Pacman"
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
                "cuda_in_path": false,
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
    // The document above is written by hand, so the bytes fields come from the value under
    // test rather than from the JSON: the point is what this struct prints.
    system_info.storage = storage;

    SystemReport {
        system_info,
        cuda_detection: CudaDetectionResult {
            installations: Vec::new(),
            system_cuda: None,
            conflicts: Vec::new(),
        },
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
    }
}

/// 900 MB free reads as 900 MB, not as zero gigabytes.
#[test]
fn a_nearly_full_disk_keeps_its_unit() {
    let storage = StorageInfo::from_probe("/mnt/scratch", Ok((900 << 20, 500 << 30)));
    let printed = report_with(storage.clone()).to_string();

    assert!(
        printed.contains("Storage: 900.0 MB available"),
        "the measured figure, in the unit measured:\n{printed}"
    );
    assert!(
        !printed.contains("Storage: 0 GB available"),
        "a disk with room on it is not zero gigabytes:\n{printed}"
    );
    assert_eq!(
        storage.available_line(),
        "900.0 MB available for /mnt/scratch",
        "the clause the summary prints is the same one, and it names the volume"
    );
}

/// A cache written before the byte fields existed still renders its gigabytes.
///
/// The fallback is the reason the new fields are `serde(default)`: an old report on disk has
/// a gigabyte count and nothing else, and a printer that trusted the missing bytes would say
/// `0 B available` about a machine with 100 GB free.
#[test]
fn a_report_from_an_older_cache_still_renders() {
    let legacy = serde_json::json!({
        "available_space_gb": 100,
        "total_space_gb": 500,
        "install_path": "/opt/cuda",
        "has_sufficient_space": true
    });
    let storage: StorageInfo = serde_json::from_value(legacy).expect("legacy storage");

    assert_eq!(storage.available_space_bytes, 0);
    assert_eq!(
        storage.available_line(),
        "100 GB available for /opt/cuda",
        "the volume is named from the cache too"
    );
    assert!(
        report_with(storage)
            .to_string()
            .contains("Storage: 100 GB available"),
        "an older cache keeps the rendering it wrote"
    );
}

/// The document carries the bytes, so a script does not parse `900.0 MB`.
#[test]
fn the_json_document_carries_the_measured_bytes() {
    let storage = StorageInfo::from_probe("/mnt/scratch", Ok((900 << 20, 500 << 30)));
    let document = serde_json::to_value(&storage).expect("storage json");

    assert_eq!(
        document["available_space_bytes"].as_u64(),
        Some(900 << 20),
        "the exact figure, not the rounded one: {document}"
    );
    assert_eq!(
        document["total_space_bytes"].as_u64(),
        Some(500 << 30),
        "and the volume size beside it: {document}"
    );
}
