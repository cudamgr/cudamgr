//! An install that fits is not refused for rounding.
//!
//! The three pre-install checks compared the free space and the requirement as whole
//! gigabytes: the probe's byte count was truncated (`2.5 GiB` read as `2`) and the
//! requirement was rounded up (`2.1 GiB` read as `3`). A volume with room for the install was
//! therefore refused with "Not enough free space ... need about 2.1 GB, have 2.5 GB available",
//! a sentence that contradicts itself.
//!
//! `StorageInfo::has_room_for` takes bytes. These tests hold the boundary, the case that fits
//! with less than a gigabyte to spare, and the case that must never block: a probe that failed.

use cudamgr::system::StorageInfo;

const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;

/// The case that was refused: 2.5 GiB free, 2.1 GiB needed.
#[test]
fn a_volume_with_room_is_not_refused_by_truncation() {
    let storage = StorageInfo::from_probe("/home/someone", Ok((5 * GIB / 2, 500 * GIB)));
    let needed = 21 * GIB / 10;

    assert_eq!(storage.available_space_gb, 2, "the truncated field is why");
    assert!(
        needed.div_ceil(GIB) == 3,
        "the requirement used to round up to three"
    );
    assert!(
        storage.has_room_for(needed),
        "2.5 GiB of free space holds a 2.1 GiB install: {} available",
        storage.available_line()
    );
}

/// The case that must still be refused, including the byte just past the boundary.
#[test]
fn a_volume_that_is_short_is_refused() {
    let storage = StorageInfo::from_probe("/home/someone", Ok((2 * GIB, 500 * GIB)));
    let needed = 21 * GIB / 10;

    assert!(
        !storage.has_room_for(needed),
        "2 GiB does not hold 2.1 GiB: {} available",
        storage.available_line()
    );
    assert!(
        storage.has_room_for(2 * GIB),
        "but exactly what is there does, because the comparison is not strict"
    );
}

/// A sub-gigabyte install reads the same way, in the unit that fits it.
#[test]
fn a_small_install_uses_the_bytes_it_needs() {
    let storage = StorageInfo::from_probe("/home/someone", Ok((900 * MIB, 500 * GIB)));

    assert!(
        storage.has_room_for(664 * MIB),
        "900 MB holds a 664 MB install: {} available",
        storage.available_line()
    );
    assert!(
        !storage.has_room_for(1024 * MIB),
        "and does not hold one gigabyte"
    );
}

/// A probe that failed is not evidence of a full disk.
#[test]
fn an_unmeasured_volume_never_blocks() {
    let storage = StorageInfo::unknown("/mnt/share", "probe failed".to_string());

    assert!(storage.has_room_for(u64::MAX));
    assert!(storage.check_space_requirement(u64::MAX));
}
