//! `explain` answers a missing CUDA header with the include path, not with "unknown".
//!
//! This is the first failure on a machine where `CUDA_HOME` is unset: gcc prints
//! `cuda_runtime.h: No such file or directory` and MSVC prints `cannot open include file`.
//! Both used to fall through to "this does not match a failure this version knows", which
//! reads like a damaged toolkit and sends people to reinstall one that only needs `-I`.
//!
//! The distinction that matters is with the link-stage answers: a missing header is a
//! compile-time search path, a missing library is a link-time one, and a header that
//! exists but contains an error is neither.

use std::process::Command;

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

fn explain(message: &str) -> serde_json::Value {
    let out = cudamgr()
        .args(["explain", message, "--json"])
        .env_remove("CUDAMGR_JSON")
        .output()
        .expect("cudamgr runs");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}{stderr}");
    serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("{error}: {stdout}{stderr}"))
}

/// The line gcc prints when the include path has no toolkit in it.
#[test]
fn a_missing_header_gets_the_include_path() {
    let document = explain(
        "kernel.cu:1:10: fatal error: cuda_runtime.h: No such file or directory\n \
         compilation terminated.",
    );

    assert_eq!(document["data"]["kind"], "missing_header", "{document}");
    assert_eq!(document["data"]["matched"], true, "{document}");
    let fix = document["data"]["fix"].as_str().unwrap_or_default();
    if cfg!(windows) {
        assert!(
            fix.contains("Additional Include Directories"),
            "the project setting is the fix on Windows: {fix}"
        );
    } else {
        assert!(
            fix.contains("-I") && fix.contains("include"),
            "the include directory is named: {fix}"
        );
        assert!(
            fix.contains("nvcc"),
            "and the compiler that adds it for you: {fix}"
        );
    }
}

/// The same failure in MSVC's words, which is a different sentence and a different fix.
#[test]
fn the_msvc_missing_header_reads_the_same() {
    let document = explain("kernel.cu(1): fatal error C1083: Cannot open include file: 'cuda_runtime.h': No such file or directory");

    assert_eq!(document["data"]["kind"], "missing_header", "{document}");
}

/// A cuBLAS header is the same problem, so it must not be a different answer.
#[test]
fn a_missing_cublas_header_is_the_same_kind() {
    let document = explain(
        "app.cpp:2:10: fatal error: cublas_v2.h: No such file or directory\n \
         compilation terminated.",
    );

    assert_eq!(document["data"]["kind"], "missing_header", "{document}");
}

/// A header that exists and fails on its own line is not a missing header.
#[test]
fn an_error_inside_a_header_is_not_a_missing_header() {
    let document =
        explain("/opt/cuda/include/cuda_runtime.h:120:5: error: expected ';' before '}' token");

    assert_ne!(
        document["data"]["kind"], "missing_header",
        "the file was found, so the include path is not the answer: {document}"
    );
}

/// The library answers stay library answers: this is the distinction the release is about.
#[test]
fn a_missing_library_is_still_the_linker_answer() {
    let document = explain("/usr/bin/ld: cannot find -lcudart: No such file or directory");

    assert_eq!(document["data"]["kind"], "linker_input", "{document}");
}

/// A whole build log names the header failure by line, alongside the rest.
#[test]
fn a_log_names_the_header_failure_by_line() {
    let out = cudamgr()
        .args([
            "explain",
            "--scan",
            "kernel.cu:1:10: fatal error: cuda_runtime.h: No such file or directory\n\
             make: *** [Makefile:4: kernel.o] Error 1",
            "--json",
        ])
        .env_remove("CUDAMGR_JSON")
        .output()
        .expect("cudamgr runs");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let document: serde_json::Value =
        serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("{error}: {stdout}"));
    let failures = document["data"]["failures"]
        .as_array()
        .unwrap_or_else(|| panic!("failures: {document}"));
    assert_eq!(failures.len(), 1, "{document}");
    assert_eq!(failures[0]["kind"], "missing_header", "{document}");
    assert_eq!(failures[0]["line"], 1, "{document}");
    assert_eq!(
        document["data"]["recognised"], 1,
        "the log is counted, not quoted: {document}"
    );
}
