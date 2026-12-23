//! A toolkit is measured once, and a symlink cannot be counted as content.
//!
//! Real CUDA layouts are made of symlinks. Arch's `/opt/cuda` has
//! `include -> targets/x86_64-linux/include`, `lib -> lib64` and
//! `lib64 -> targets/x86_64-linux/lib`, and a tree whose `lib64` points at `.` is a shape
//! the toolkit's own docs describe. A walk that follows them counts every byte two or three
//! times, and the self-link case recurses until the kernel's link limit, so the answer
//! depends on the kernel's patience rather than on the tree.
//!
//! Measured on 2026-12-24 before the fix: `/opt/cuda` reported 17.5 GB against `du -sb`'s
//! 6.39 GB, and a 2 MB fixture with `lib64 -> .` reported 78.2 MB.
//!
//! These tests use `CUDA_PATH` to put the fixture in front of the detection scan, which is
//! how a real machine with a toolkit outside the usual places is found.

// The shapes under test are made with symlinks, which Windows only grants with a privilege
// this suite does not have. Gates the whole file rather than each test, so the helpers are
// not dead code on the platform that cannot run them: `-D warnings` treats that as a failure,
// and it was right to.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

struct Sandbox {
    home: PathBuf,
    toolkit: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let home =
            std::env::temp_dir().join(format!("cudamgr-size-walk-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let toolkit = home.join("cuda");
        std::fs::create_dir_all(toolkit.join("bin")).expect("bin");
        std::fs::create_dir_all(home.join(".cudamgr")).expect("state");
        // A compiler stub that answers `--version` the way detection reads it. On Windows a
        // shell script is not a program, so the symlink cases below are Unix only and the
        // portable case does not need detection to accept the tree.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let nvcc = toolkit.join("bin").join(exe("nvcc"));
            std::fs::write(
                &nvcc,
                "#!/bin/sh\necho 'Cuda compilation tools, release 12.6, V12.6.85'\n",
            )
            .expect("nvcc stub");
            let mut permissions = std::fs::metadata(&nvcc).expect("metadata").permissions();
            permissions.set_mode(0o755);
            std::fs::set_permissions(&nvcc, permissions).expect("chmod");
        }
        Self { home, toolkit }
    }

    fn file(&self, relative: &str, bytes: usize) -> PathBuf {
        let path = self.toolkit.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("parent");
        }
        std::fs::write(&path, vec![0u8; bytes]).expect("file");
        path
    }

    fn run_json(&self, args: &[&str]) -> serde_json::Value {
        let output: Output = cudamgr()
            .args(args)
            .env("CUDA_PATH", &self.toolkit)
            .env("CUDAMGR_HOME", self.home.join(".cudamgr"))
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("CUDAMGR_JSON", "1")
            .env_remove("CUDA_HOME")
            .output()
            .expect("run cudamgr");
        let stdout = String::from_utf8_lossy(&output.stdout);
        serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("{error}: {stdout}"))
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

#[cfg(unix)]
fn symlink(target: &str, link: &Path) {
    std::os::unix::fs::symlink(target, link).expect("symlink");
}

/// The row the fixture's toolkit gets, found by path rather than by position.
fn row_for<'a>(document: &'a serde_json::Value, toolkit: &Path) -> &'a serde_json::Value {
    document["data"]["toolkits"]
        .as_array()
        .and_then(|toolkits| {
            toolkits.iter().find(|toolkit_row| {
                toolkit_row["path"].as_str() == Some(&toolkit.display().to_string())
            })
        })
        .unwrap_or_else(|| panic!("no row for {}: {document}", toolkit.display()))
}

/// `lib64 -> .` is counted once, and the command returns rather than recursing to the
/// kernel's link limit.
#[cfg(unix)]
#[test]
fn a_self_link_is_not_recursed_into() {
    let sandbox = Sandbox::new("self-link");
    sandbox.file("lib/libcudart.so", 2 * 1024 * 1024);
    symlink(".", &sandbox.toolkit.join("lib64"));

    let document = sandbox.run_json(&["doctor", "--json"]);
    let bytes = row_for(&document, &sandbox.toolkit)["bytes"]
        .as_u64()
        .unwrap_or_else(|| panic!("bytes: {document}"));

    // The 2 MiB file plus the nvcc stub's own bytes, counted once.
    assert!(
        (2 * 1024 * 1024..2 * 1024 * 1024 + 4096).contains(&bytes),
        "a self-link is not content: {document}"
    );
}

/// The runfile layout: three links into one directory, whose bytes are counted once.
#[cfg(unix)]
#[test]
fn links_into_one_directory_are_counted_once() {
    let sandbox = Sandbox::new("runfile");
    sandbox.file("targets/x86_64-linux/lib/libcudart.so", 1024 * 1024);
    sandbox.file("targets/x86_64-linux/include/cuda_runtime.h", 1024 * 1024);
    symlink("targets/x86_64-linux/lib", &sandbox.toolkit.join("lib64"));
    symlink("lib64", &sandbox.toolkit.join("lib"));
    symlink(
        "targets/x86_64-linux/include",
        &sandbox.toolkit.join("include"),
    );

    let document = sandbox.run_json(&["doctor", "--json"]);
    let bytes = row_for(&document, &sandbox.toolkit)["bytes"]
        .as_u64()
        .unwrap_or_else(|| panic!("bytes: {document}"));

    assert!(
        (2 * 1024 * 1024..2 * 1024 * 1024 + 4096).contains(&bytes),
        "two 1 MiB files through three links are 2 MiB, not six: {document}"
    );
}

/// A tree with no links at all is the baseline: the walk counts files, nothing else.
#[cfg(unix)]
#[test]
fn a_plain_tree_is_counted_exactly() {
    let sandbox = Sandbox::new("plain");
    sandbox.file("lib/libcudart.so", 3 * 1024 * 1024);

    let document = sandbox.run_json(&["doctor", "--json"]);
    let bytes = row_for(&document, &sandbox.toolkit)["bytes"]
        .as_u64()
        .unwrap_or_else(|| panic!("bytes: {document}"));

    assert!(
        (3 * 1024 * 1024..3 * 1024 * 1024 + 4096).contains(&bytes),
        "the tree is its files: {document}"
    );
}
