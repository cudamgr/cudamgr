//! `doctor` answers "can the toolkit I selected build for my card" before any compiler
//! runs.
//!
//! The question used to be answerable only by compiling something and reading nvcc's
//! complaint, and on a host whose GCC is too new the complaint was about the compiler,
//! which sent people to fix the wrong thing. The answer here comes from two measured
//! facts: the card's compute capability from the driver, and the toolkit's own
//! `nvcc --list-gpu-arch`.
//!
//! The fixture is a Blackwell card on a host with CUDA 11.8.0 selected, which is the
//! shape that shipped the bug: a new card, an old toolkit, and no compiler involved.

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
    /// A registry with one selected toolkit whose `nvcc` lists `list`, and a `PATH`
    /// holding a fake `nvidia-smi` that reports `compute` for the card.
    fn new(tag: &str, version: &str, list: &[&str], compute: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("cudamgr-doctor-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let tree = root.join("home/versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::create_dir_all(tree.join("lib64")).expect("lib64");
        std::fs::write(tree.join("include/cuda_runtime.h"), "// header").expect("header");
        std::fs::write(tree.join("lib64/libcudart.so"), "// runtime").expect("runtime");

        let mut nvcc = String::from(
            "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release 11.8, V11.8.89' ;;\n  --list-gpu-arch)\n",
        );
        for arch in list {
            nvcc.push_str(&format!("    echo '{arch}'\n"));
        }
        nvcc.push_str("    ;;\n  *) exit 0 ;;\nesac\n");
        write_executable(&tree.join("bin/nvcc"), &nvcc);

        let registry = format!(
            r#"{{"versions":[{{"version":"{version}","install_path":"{}","is_active":true,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}}],"active_version":"{version}"}}"#,
            tree.display()
        );
        std::fs::write(root.join("home/registry.json"), registry).expect("registry");

        let bin = root.join("fakebin");
        std::fs::create_dir_all(&bin).expect("fakebin");
        write_executable(
            &bin.join("nvidia-smi"),
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n  --query-gpu=*) echo 'NVIDIA GeForce RTX 5090, 32768, 620.85.02, 00000000:01:00.0, {compute}' ;;\n  *) echo '| NVIDIA-SMI 620.85.02   KMD Version: 620.85.02   CUDA UMD Version: 13.5 |' ;;\nesac\n"
            ),
        );

        Self { root }
    }

    fn run(&self, args: &[&str]) -> (String, String, bool) {
        let out = cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", self.root.join("home"))
            .env("HOME", self.root.join("home"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            .env("PATH", self.root.join("fakebin"))
            .env_remove("CUDAMGR_JSON")
            .env_remove("CUDA_HOME")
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

/// A new card and an old toolkit is a warning that names the newest architecture the
/// toolkit knows, and rules out the compiler.
#[test]
fn doctor_says_which_card_the_selected_toolkit_cannot_build_for() {
    let sandbox = Sandbox::new(
        "blackwell",
        "11.8.0",
        &["compute_75", "compute_86", "compute_90"],
        "12.0",
    );

    let (stdout, stderr, _) = sandbox.run(&["doctor"]);

    let text = format!("{stdout}{stderr}");
    assert!(
        text.contains("cannot build for this sm_120 card"),
        "doctor has to name the card and refuse it: {text}"
    );
    assert!(
        text.contains("compute_90"),
        "and say the newest architecture this toolkit knows: {text}"
    );
    assert!(
        text.contains("host compiler is not involved"),
        "and keep people off the compiler: {text}"
    );
}

/// The same machine, an answer that passes, and the JSON carries the same facts.
#[test]
fn doctor_reports_the_comparison_in_json_too() {
    let sandbox = Sandbox::new(
        "supported",
        "13.5.1",
        &["compute_75", "compute_120", "compute_121"],
        "7.5",
    );

    let (stdout, stderr, _) = sandbox.run(&["doctor", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout is one document ({e}): {stdout}{stderr}"));
    let support = &value["data"]["toolkit_arch"];

    assert_eq!(support["toolkit"], "13.5.1", "{stdout}");
    assert_eq!(support["card"], "sm_75", "{stdout}");
    assert_eq!(support["newest"], "compute_121", "{stdout}");
    assert_eq!(support["card_supported"], true, "{stdout}");
    assert_eq!(support["count"], 3, "the list it consulted: {stdout}");
}
