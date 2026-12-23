//! `cudamgr use` answers the driver question at the moment of selection.
//!
//! `install` warns before the download and `list` marks the row, but the person who has just
//! switched to a version this driver cannot run is the one who can change their mind in one
//! line. Without the warning the failure arrives later, at run time, from a program that built
//! fine, and names no version.
//!
//! The driver is a stub `nvidia-smi` on this test's own `PATH`, so the verdict is measured
//! against a known driver rather than the runner's card.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

struct Sandbox {
    root: PathBuf,
    entries: Vec<String>,
}

impl Sandbox {
    /// A machine whose driver is `driver`.
    fn new(tag: &str, driver: &str) -> Self {
        let root = std::env::temp_dir().join(format!("cudamgr-use-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).expect("home");

        let bin = root.join("fakebin");
        std::fs::create_dir_all(&bin).expect("fakebin");
        write_executable(
            &bin.join("nvidia-smi"),
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n  --query-gpu=*) echo 'NVIDIA GeForce RTX 4090, 24564, {driver}, 00000000:01:00.0, 8.9' ;;\n  *) echo '| NVIDIA-SMI {driver}   Driver Version: {driver}   CUDA Version: 12.4 |' ;;\nesac\n"
            ),
        );

        let sandbox = Self {
            root,
            entries: Vec::new(),
        };
        sandbox.write_registry();
        sandbox
    }

    fn toolkit(&mut self, version: &str, compiler: &str) {
        let tree = self.root.join("home/versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::create_dir_all(tree.join("lib64")).expect("lib64");
        std::fs::write(tree.join("include/cuda.h"), "// header").expect("header");
        std::fs::write(tree.join("lib64/libcudart.so"), "// runtime").expect("runtime");
        write_executable(
            &tree.join("bin/nvcc"),
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release {compiler}' ;;\n  --list-gpu-arch) echo 'compute_75' ;;\nesac\n"
            ),
        );
        self.entries.push(format!(
            r#"{{"version":"{version}","install_path":"{}","is_active":false,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}}"#,
            tree.display()
        ));
        self.write_registry();
    }

    fn write_registry(&self) {
        let body = format!(
            r#"{{"versions":[{}],"active_version":null}}"#,
            self.entries.join(",")
        );
        std::fs::write(self.root.join("home/registry.json"), body).expect("registry");
    }

    fn run(&self, args: &[&str], path: &Path) -> (String, String, bool) {
        let out = cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", self.root.join("home"))
            .env("HOME", self.root.join("home"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            // The stub driver and nothing else: the host's own `nvidia-smi` would make this
            // test measure the runner.
            .env("PATH", path)
            .env_remove("CUDAMGR_JSON")
            .env_remove("CUDA_HOME")
            .env_remove("CUDA_PATH")
            .output()
            .expect("cudamgr runs");
        (
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
            out.status.success(),
        )
    }

    fn fakebin(&self) -> PathBuf {
        self.root.join("fakebin")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn write_executable(path: &Path, body: &str) {
    std::fs::write(path, body).expect("write");
    let mut perms = std::fs::metadata(path).expect("stat").permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms).expect("chmod");
}

/// Driver 550.54.14 runs CUDA up to 12.4, so selecting 12.6.3 is a warning with the numbers in
/// it, and the sentence says the version is *now selected* rather than "will install".
#[test]
fn selecting_a_version_the_driver_cannot_run_says_so() {
    let mut sandbox = Sandbox::new("warn", "550.54.14");
    sandbox.toolkit("12.6.3", "12.6, V12.6.85");

    let (stdout, stderr, ok) = sandbox.run(&["use", "12.6.3"], &sandbox.fakebin());

    assert!(ok, "selecting it still succeeds: {stdout}{stderr}");
    let combined = format!("{stdout}{stderr}");
    let warning = combined
        .lines()
        .find(|line| line.contains("can only run CUDA up to"))
        .unwrap_or_else(|| panic!("no driver warning: {combined}"));
    assert!(
        warning.contains("is now selected"),
        "the sentence is about the selection that just happened: {warning}"
    );
    assert!(
        warning.contains("550.54.14") && warning.contains("12.4"),
        "it names this machine's driver and ceiling: {warning}"
    );
    assert!(
        !warning.contains("will install"),
        "nothing was installed: {warning}"
    );
}

/// The document carries the same verdict, and a selection the driver can run carries none.
#[test]
fn the_document_carries_runnable_and_the_sentence() {
    let mut sandbox = Sandbox::new("json", "550.54.14");
    sandbox.toolkit("12.6.3", "12.6, V12.6.85");
    sandbox.toolkit("11.8.0", "11.8, V11.8.89");

    let (stdout, stderr, ok) = sandbox.run(&["use", "12.6.3", "--json"], &sandbox.fakebin());
    assert!(ok, "{stdout}{stderr}");
    let value: serde_json::Value =
        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("one document ({e}): {stdout}"));
    let data = &value["data"];
    assert_eq!(data["runnable"], false, "{stdout}");
    assert!(
        data["driver_warning"]
            .as_str()
            .is_some_and(|warning| warning.contains("12.4")),
        "the sentence belongs in the document too: {stdout}"
    );

    let (stdout, stderr, ok) = sandbox.run(&["use", "11.8.0", "--json"], &sandbox.fakebin());
    assert!(ok, "{stdout}{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("one document");
    assert_eq!(value["data"]["runnable"], true, "{stdout}");
    assert!(
        value["data"].get("driver_warning").is_none(),
        "nothing to warn about, so the field is absent rather than empty: {stdout}"
    );
}

/// No readable driver is `null`, not `false`, and the prose says nothing at all.
#[test]
fn an_unreadable_driver_makes_no_claim() {
    let mut sandbox = Sandbox::new("blind", "550.54.14");
    sandbox.toolkit("12.6.3", "12.6, V12.6.85");
    write_executable(&sandbox.fakebin().join("nvidia-smi"), "#!/bin/sh\nexit 9\n");

    let (stdout, stderr, ok) = sandbox.run(&["use", "12.6.3", "--json"], &sandbox.fakebin());
    assert!(ok, "{stdout}{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("one document");
    assert_eq!(
        value["data"]["runnable"],
        serde_json::Value::Null,
        "an unread driver is null: {stdout}"
    );
    assert!(
        value["data"].get("driver_warning").is_none(),
        "and nothing is claimed: {stdout}"
    );

    let (stdout, stderr, _) = sandbox.run(&["use", "12.6.3"], &sandbox.fakebin());
    let combined = format!("{stdout}{stderr}");
    assert!(
        !combined.contains("can only run CUDA up to"),
        "no ceiling in prose either: {combined}"
    );
}
