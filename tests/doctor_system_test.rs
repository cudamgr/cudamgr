//! `cudamgr doctor` answers the driver question for every toolkit on the machine.
//!
//! The registered toolkit gets its own line, with the card question answered. The block that
//! lists trees cudamgr did not install named a version and a path and nothing about whether
//! this driver could run them, which is the answer an `apt` or NVIDIA-runfile user needs, since
//! their toolkit is the one in that block. Their alternative was
//! `verify --all --include-system`, one command away from the question they asked.
//!
//! The driver is a stub `nvidia-smi` on this test's own `PATH`, and the tree is found through
//! `CUDA_HOME`, so neither depends on the runner's hardware.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(tag: &str, driver: &str, compute: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("cudamgr-doc-sys-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).expect("home");
        std::fs::create_dir_all(root.join("home/versions")).expect("versions");

        let bin = root.join("fakebin");
        std::fs::create_dir_all(&bin).expect("fakebin");
        write_executable(
            &bin.join("nvidia-smi"),
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n  --query-gpu=*) echo 'NVIDIA GeForce RTX 4090, 24564, {driver}, 00000000:01:00.0, {compute}' ;;\n  *) echo '| NVIDIA-SMI {driver}   Driver Version: {driver}   CUDA Version: 12.4 |' ;;\nesac\n"
            ),
        );

        // An empty registry: the tree below is found by detection, not by cudamgr.
        std::fs::write(
            root.join("home/registry.json"),
            r#"{"versions":[],"active_version":null}"#,
        )
        .expect("registry");

        Self { root }
    }

    /// A toolkit tree that detection finds through `CUDA_HOME`, with a stub compiler.
    fn distro_toolkit(&self, version: &str) -> PathBuf {
        let (major, minor) = version.split_once('.').unwrap_or((version, "0"));
        let tree = self.root.join("system").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::create_dir_all(tree.join("lib64")).expect("lib64");
        std::fs::write(tree.join("include/cuda.h"), "// header").expect("header");
        std::fs::write(tree.join("include/cuda_runtime.h"), "// header").expect("header");
        std::fs::write(tree.join("lib64/libcudart.so"), "// runtime").expect("runtime");
        write_executable(
            &tree.join("bin/nvcc"),
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release {major}.{minor}, V{major}.{minor}.0' ;;\n  --list-gpu-arch) echo 'compute_75' ;;\nesac\n"
            ),
        );
        tree
    }

    fn run(&self, args: &[&str], cuda_home: Option<&Path>) -> (String, String, bool) {
        let mut command = cudamgr();
        command
            .args(args)
            .env("CUDAMGR_HOME", self.root.join("home"))
            .env("HOME", self.root.join("home"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            .env("PATH", self.root.join("fakebin"))
            .env_remove("CUDAMGR_JSON")
            .env_remove("CUDA_HOME")
            .env_remove("CUDA_PATH");
        if let Some(path) = cuda_home {
            command.env("CUDA_HOME", path);
        }
        let out = command.output().expect("cudamgr runs");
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

/// The driver is `550.54.14`, whose ceiling is CUDA 12.4, and the only toolkit on the machine
/// is a 12.6 tree the registry does not own. That is the apt user's machine exactly.
#[test]
fn a_detected_toolkit_the_driver_cannot_run_says_so() {
    let sandbox = Sandbox::new("ceiling", "550.54.14", "8.9");
    let tree = sandbox.distro_toolkit("12.6");

    let (stdout, stderr, _) = sandbox.run(&["doctor"], Some(&tree));

    let row = stdout
        .lines()
        .find(|line| line.contains("at ") && line.contains("12.6"))
        .unwrap_or_else(|| panic!("no row for the detected toolkit: {stdout}{stderr}"));
    assert!(
        row.contains("this driver runs CUDA up to 12.4"),
        "the row has to name the ceiling: {row}"
    );
}

/// A tree the driver can run carries no warning, and a machine with no driver makes no claim.
#[test]
fn the_note_is_earned_twice() {
    let sandbox = Sandbox::new("fine", "580.65.06", "8.9");
    let tree = sandbox.distro_toolkit("12.6");

    let (stdout, stderr, _) = sandbox.run(&["doctor"], Some(&tree));
    let row = stdout
        .lines()
        .find(|line| line.contains("at ") && line.contains("12.6"))
        .unwrap_or_else(|| panic!("no row for the detected toolkit: {stdout}{stderr}"));
    assert!(
        !row.contains("this driver runs CUDA up to"),
        "a toolkit the driver can run carries no warning: {row}"
    );

    // Same machine, no readable driver: a container without the driver mounted.
    let blind = Sandbox::new("blind", "550.54.14", "8.9");
    let tree = blind.distro_toolkit("12.6");
    write_executable(
        &blind.root.join("fakebin/nvidia-smi"),
        "#!/bin/sh\nexit 9\n",
    );
    let (stdout, stderr, _) = blind.run(&["doctor"], Some(&tree));
    let row = stdout
        .lines()
        .find(|line| line.contains("at ") && line.contains("12.6"))
        .unwrap_or_else(|| panic!("no row for the detected toolkit: {stdout}{stderr}"));
    assert!(
        !row.contains("this driver runs CUDA up to"),
        "a driver nothing read is not a verdict: {row}"
    );
}

/// The document keeps its shape: this release adds a sentence to the prose, not a field.
#[test]
fn the_report_is_still_one_document() {
    let sandbox = Sandbox::new("json", "550.54.14", "8.9");
    let tree = sandbox.distro_toolkit("12.6");

    let (stdout, stderr, ok) = sandbox.run(&["doctor", "--json"], Some(&tree));
    assert!(ok, "{stdout}{stderr}");
    let value: serde_json::Value =
        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("one document ({e}): {stdout}"));
    let installations = value["data"]["cuda_detection"]["installations"]
        .as_array()
        .or_else(|| value["data"]["system_info"]["cuda_detection"]["installations"].as_array())
        .unwrap_or_else(|| panic!("no installations in the document: {stdout}"));
    assert!(
        installations
            .iter()
            .any(|entry| entry["version"].as_str() == Some("12.6")),
        "the detected toolkit is in the document: {stdout}"
    );
}
