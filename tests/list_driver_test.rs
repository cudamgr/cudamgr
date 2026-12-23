//! `cudamgr list` answers the driver question for every installed toolkit.
//!
//! A toolkit this machine's driver cannot run still installs, still compiles, and fails later
//! as `CUDA driver version is insufficient for CUDA runtime version` from a program that built
//! fine. `list` is the screen a person looks at right after installing, and it named the
//! version and the path without ever saying that the two together would not run.
//!
//! The driver comes from a stub `nvidia-smi` on this test's own `PATH`, so the answer is
//! measured against a known driver rather than whatever card the runner happens to have.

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
    /// A machine whose driver is `driver` and whose card is compute `compute`.
    fn new(tag: &str, driver: &str, compute: &str) -> Self {
        let root = std::env::temp_dir().join(format!("cudamgr-list-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).expect("home");

        let bin = root.join("fakebin");
        std::fs::create_dir_all(&bin).expect("fakebin");
        write_executable(
            &bin.join("nvidia-smi"),
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n  --query-gpu=*) echo 'NVIDIA GeForce RTX 4090, 24564, {driver}, 00000000:01:00.0, {compute}' ;;\n  *) echo '| NVIDIA-SMI {driver}        Driver Version: {driver}        CUDA Version: 12.4 |' ;;\nesac\n"
            ),
        );

        let sandbox = Self {
            root,
            entries: Vec::new(),
        };
        sandbox.write_registry();
        sandbox
    }

    fn toolkit(&mut self, version: &str, nvcc_line: &str) {
        let tree = self.root.join("home/versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::create_dir_all(tree.join("lib64")).expect("lib64");
        std::fs::write(tree.join("include/cuda.h"), "// header").expect("header");
        std::fs::write(tree.join("include/cuda_runtime.h"), "// header").expect("header");
        std::fs::write(tree.join("lib64/libcudart.so"), "// runtime").expect("runtime");
        write_executable(
            &tree.join("bin/nvcc"),
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release {nvcc_line}' ;;\n  --list-gpu-arch) echo 'compute_75' ;;\nesac\n"
            ),
        );

        self.entries.push(format!(
            r#"{{"version":"{version}","install_path":"{}","is_active":false,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}}"#,
            tree.display()
        ));
        self.write_registry();
    }

    fn tree(&self, version: &str) -> PathBuf {
        self.root.join("home/versions").join(version)
    }

    fn write_registry(&self) {
        let body = format!(
            r#"{{"versions":[{}],"active_version":null}}"#,
            self.entries.join(",")
        );
        std::fs::write(self.root.join("home/registry.json"), body).expect("registry");
    }

    fn run(&self, args: &[&str]) -> (String, String, bool) {
        let out = cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", self.root.join("home"))
            .env("HOME", self.root.join("home"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            // The stub driver, and nothing else: the host's own `nvidia-smi` would make this
            // test measure the runner.
            .env("PATH", self.root.join("fakebin"))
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

/// A toolkit newer than the driver says so on its own row, and one below the ceiling does not.
///
/// The driver is `550.54.14`, whose ceiling is CUDA 12.4: 12.6.3 cannot run here and 11.8.0
/// can. Both are healthy trees, so the note is the only thing that differs.
#[test]
fn a_toolkit_the_driver_cannot_run_says_so() {
    let mut sandbox = Sandbox::new("ceiling", "550.54.14", "8.9");
    sandbox.toolkit("12.6.3", "12.6, V12.6.85");
    sandbox.toolkit("11.8.0", "11.8, V11.8.89");

    let (stdout, stderr, ok) = sandbox.run(&["list"]);
    assert!(ok, "{stdout}{stderr}");

    let too_new = stdout
        .lines()
        .find(|line| line.contains("12.6.3") && !line.contains("(active in PATH)"))
        .unwrap_or_else(|| panic!("no row for 12.6.3: {stdout}{stderr}"));
    assert!(
        too_new.contains("this driver runs CUDA up to 12.4"),
        "the row has to name the ceiling: {too_new}"
    );

    let fine = stdout
        .lines()
        .find(|line| line.contains("11.8.0") && !line.contains("(active in PATH)"))
        .unwrap_or_else(|| panic!("no row for 11.8.0: {stdout}{stderr}"));
    assert!(
        !fine.contains("this driver runs CUDA up to"),
        "a toolkit the driver can run carries no warning: {fine}"
    );
}

/// The document carries the same verdict, because a gate cannot read a sentence.
#[test]
fn the_document_carries_runnable_for_each_one() {
    let mut sandbox = Sandbox::new("json", "550.54.14", "8.9");
    sandbox.toolkit("12.6.3", "12.6, V12.6.85");
    sandbox.toolkit("11.8.0", "11.8, V11.8.89");

    let (stdout, stderr, ok) = sandbox.run(&["list", "--json"]);
    assert!(ok, "{stdout}{stderr}");

    let value: serde_json::Value =
        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("one document ({e}): {stdout}"));
    let data = &value["data"];
    assert_eq!(data["driver_max_cuda"], "12.4", "{stdout}");

    let installed = data["installed"].as_array().expect("an array");
    let runnable = |version: &str| -> serde_json::Value {
        installed
            .iter()
            .find(|entry| entry["version"] == version)
            .unwrap_or_else(|| panic!("no entry for {version}: {stdout}"))["runnable"]
            .clone()
    };
    assert_eq!(runnable("12.6.3"), serde_json::json!(false), "{stdout}");
    assert_eq!(runnable("11.8.0"), serde_json::json!(true), "{stdout}");

    // The paths are still the paths: this field is an addition, not a replacement.
    let eleven = installed
        .iter()
        .find(|entry| entry["version"] == "11.8.0")
        .expect("11.8.0 is listed");
    assert_eq!(
        eleven["path"],
        sandbox.tree("11.8.0").display().to_string(),
        "the row still names the tree: {stdout}"
    );
}

/// No driver to ask is not a verdict: `nvidia-smi` prints nothing useful here, and a toolkit
/// must not be marked unrunnable on the strength of a question nobody could answer.
#[test]
fn no_driver_means_no_claim() {
    let mut sandbox = Sandbox::new("nodriver", "550.54.14", "8.9");
    // Replace the stub with one that fails, which is a container without the driver mounted.
    write_executable(
        &sandbox.root.join("fakebin/nvidia-smi"),
        "#!/bin/sh\nexit 9\n",
    );
    sandbox.toolkit("12.6.3", "12.6, V12.6.85");

    let (stdout, stderr, ok) = sandbox.run(&["list", "--json"]);
    assert!(ok, "{stdout}{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("one document");
    assert_eq!(
        value["data"]["installed"][0]["runnable"],
        serde_json::Value::Null,
        "an unread driver is null, not false: {stdout}"
    );

    let (prose, _, ok) = sandbox.run(&["list"]);
    assert!(ok, "{prose}");
    assert!(
        !prose.contains("this driver runs CUDA up to"),
        "nothing was read, so nothing is claimed: {prose}"
    );
}
