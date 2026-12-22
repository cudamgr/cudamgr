//! `list --available` answers the driver question before the download.
//!
//! The list is what a user reads to choose a version. Without the driver in it,
//! the first sign that the choice was wrong is a program that compiled and then
//! died at run time with "CUDA driver version is insufficient", after 1 to 3 GB
//! and an extraction. The marker is a few characters in the right place.
//!
//! Unix only: the fixture stands in for `nvidia-smi` with a shell script.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

struct Sandbox {
    root: PathBuf,
    /// A stand-in `nvidia-smi` reporting an older driver than the newest CUDA.
    fake_bin: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("cudamgr-available-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("versions")).expect("versions");
        std::fs::write(
            root.join("registry.json"),
            r#"{"versions":[],"active_version":null}"#,
        )
        .expect("registry");

        let fake_bin = root.join("fakebin");
        std::fs::create_dir_all(&fake_bin).expect("fakebin");
        let smi = fake_bin.join("nvidia-smi");
        // The 620 series renamed these fields, so the fixture uses the labelled
        // shape on purpose: it is the one every older driver prints.
        std::fs::write(
            &smi,
            "#!/bin/sh\ncat <<'OUT'\n\
             | NVIDIA-SMI 580.65.06   Driver Version: 580.65.06   CUDA Version: 13.0 |\n\
             OUT\n",
        )
        .expect("nvidia-smi");
        std::fs::set_permissions(&smi, std::fs::Permissions::from_mode(0o755)).expect("chmod");

        Self { root, fake_bin }
    }

    fn run(&self, args: &[&str]) -> Output {
        let mut entries = vec![self.fake_bin.clone()];
        if let Some(inherited) = std::env::var_os("PATH") {
            entries.extend(std::env::split_paths(&inherited));
        }
        cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", &self.root)
            .env("PATH", std::env::join_paths(entries).expect("join PATH"))
            .env_remove("CUDAMGR_JSON")
            .output()
            .expect("run cudamgr")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn the_list_names_the_driver_ceiling_and_marks_what_it_cannot_run() {
    let sandbox = Sandbox::new("text");
    let output = sandbox.run(&["list", "--available"]);
    let text = String::from_utf8_lossy(&output.stdout);

    assert!(
        text.contains("Driver: NVIDIA 580.65.06 runs CUDA up to 13.0"),
        "the ceiling belongs at the top of the list: {text}"
    );
    // 13.5 is beyond a driver that tops out at 13.0; 13.0 itself is the last
    // line that runs, so it must not be marked.
    assert!(
        text.lines()
            .any(|line| line.contains("13.5") && line.contains("needs a newer driver")),
        "13.5 must be marked: {text}"
    );
    assert!(
        !text
            .lines()
            .any(|line| line.trim() == "13.0" && line.contains("needs a newer driver")),
        "13.0 is at the ceiling and must stay unmarked: {text}"
    );
}

#[test]
fn the_document_carries_the_same_verdict_per_version() {
    let sandbox = Sandbox::new("json");
    let output = sandbox.run(&["list", "--available", "--json"]);
    let text = String::from_utf8_lossy(&output.stdout);
    let document: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("not one document ({e}): {text}"));
    let data = &document["data"];

    assert_eq!(data["driver"], "580.65.06");
    assert_eq!(data["driver_max_cuda"], "13.0");

    let available = data["available"].as_array().expect("available array");
    let entry = |version: &str| {
        available
            .iter()
            .find(|entry| entry["version"] == version)
            .unwrap_or_else(|| panic!("{version} missing from the list"))
    };
    assert_eq!(entry("13.5")["runnable"], false);
    assert_eq!(entry("13.0")["runnable"], true);
    assert_eq!(entry("12.6")["runnable"], true);
}

#[test]
fn the_verbose_table_says_why_a_version_is_dropped() {
    let sandbox = Sandbox::new("verbose");
    let output = sandbox.run(&["list", "--available", "--verbose"]);
    let text = String::from_utf8_lossy(&output.stdout);

    assert!(text.contains("This driver"), "{text}");
    assert!(
        text.lines()
            .any(|line| line.contains("13.5") && line.trim_end().ends_with("needs a newer driver")),
        "{text}"
    );
    assert!(
        text.lines()
            .any(|line| line.trim_start().starts_with("13.0") && line.trim_end().ends_with("ok")),
        "{text}"
    );
}
