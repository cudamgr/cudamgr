//! A manifest that exists but has no build for this machine is not a missing version.
//!
//! The error used to read `No redist manifest found for CUDA 12.6 (tried 12.6.9, 12.6.8,
//! ...)`, which is a sentence about ten version numbers that all exist. What a Grace, Jetson
//! or Windows-on-ARM user needs is the two facts that explain the refusal: the platform key
//! this build looks for, and the keys NVIDIA actually published for that version.
//!
//! These are parser and sentence tests over a manifest shaped like NVIDIA's, so they need no
//! network and no toolkit. The pointer at the end of the sentence (`cudamgr doctor` prints the
//! platform this binary targets) is checked in `tests/cli_integration_test.rs` where the whole
//! binary runs.

use cudamgr::install::redist::{platform_gap_message, platform_keys_in};

/// A manifest with one component built for x86_64 and one for x86_64 and Windows, which is the
/// shape `redistrib_12.6.3.json` has.
fn manifest() -> serde_json::Value {
    serde_json::json!({
        "release_date": "2024-11-20",
        "release_label": "12.6 Update 3",
        "cuda_cudart": {
            "name": "CUDA Runtime 12.6",
            "version": "12.6.77",
            "linux-x86_64": {
                "relative_path": "cuda_cudart/linux-x86_64/cuda_cudart-linux-x86_64-12.6.77-archive.tar.xz",
                "sha256": "abc",
                "size": 100
            },
            "windows-x86_64": {
                "relative_path": "cuda_cudart/windows-x86_64/cuda_cudart-windows-x86_64-12.6.77-archive.zip",
                "sha256": "def",
                "size": 200
            }
        },
        "cuda_nvcc": {
            "name": "CUDA NVCC 12.6",
            "version": "12.6.85",
            "linux-x86_64": {
                "relative_path": "cuda_nvcc/linux-x86_64/cuda_nvcc-linux-x86_64-12.6.85-archive.tar.xz"
            }
        }
    })
}

#[test]
fn the_keys_a_manifest_publishes_are_read_across_components() {
    let keys = platform_keys_in(&manifest());

    assert_eq!(
        keys,
        ["linux-x86_64", "windows-x86_64"],
        "the union across components, sorted, and no `release_date` or component metadata"
    );
}

#[test]
fn a_manifest_with_no_platform_at_all_is_not_confused_with_a_flat_one() {
    let flat = serde_json::json!({ "release_date": "2024-11-20", "release_label": "x" });
    assert!(platform_keys_in(&flat).is_empty());

    let not_an_object = serde_json::json!(["linux-x86_64"]);
    assert!(platform_keys_in(&not_an_object).is_empty());
}

/// The sentence names the platform this build looks for, and the platforms the manifest has.
#[test]
fn the_sentence_names_both_sides() {
    let message = platform_gap_message(
        "12.6.3",
        &["linux-sbsa", "linux-aarch64"],
        &platform_keys_in(&manifest()),
    );

    assert!(
        message.contains("publishes no build for"),
        "it is a refusal about this machine: {message}"
    );
    assert!(
        message.contains("linux-sbsa") && message.contains("linux-aarch64"),
        "the keys this build looked for: {message}"
    );
    assert!(
        message.contains("linux-x86_64") && message.contains("windows-x86_64"),
        "and the keys the manifest carries: {message}"
    );
    assert!(
        message.contains("cudamgr doctor"),
        "the way to see what this binary targets: {message}"
    );
    assert!(
        !message.contains("No redist manifest found"),
        "the manifest was found: {message}"
    );
}

/// A manifest with no platform keys at all says so instead of printing an empty list.
#[test]
fn an_empty_platform_list_says_so_in_words() {
    let message = platform_gap_message("12.6.3", &["linux-x86_64"], &[]);

    assert!(
        message.contains("lists no platform at all"),
        "an empty list is a sentence, not a blank: {message}"
    );
    assert!(
        !message.contains("It lists: ."),
        "and not a dangling label: {message}"
    );
}

/// A build that does not know its own platform says that, rather than "looked for ".
#[test]
fn a_build_with_no_platform_candidate_says_that() {
    let message = platform_gap_message("12.6.3", &[], &["linux-x86_64".to_string()]);

    assert!(
        message.contains("does not know which platform it is for"),
        "an unsupported host is a different sentence: {message}"
    );
}

/// The sentence this replaced, kept as a fixture: it must not come back for a found manifest.
#[test]
fn the_old_wording_is_gone() {
    let message = platform_gap_message("12.6.3", &["linux-sbsa"], &["windows-x86_64".to_string()]);

    assert!(!message.contains("tried"), "{message}");
    assert!(!message.contains("Last error"), "{message}");
}
