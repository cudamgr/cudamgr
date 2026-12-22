//! `adopt` claims a tree the registry lost, and only after proving what it is.
//!
//! The invariant it protects is "there is no adoption of unregistered directories": a tree
//! appearing under `versions/` is never registered silently, because a directory name is
//! not evidence of what is inside it. That rule has a cost, though. A 500-byte
//! `registry.json` corrupted by a full disk turned every installed toolkit into an orphan,
//! and the only remedy was `install --force`, which downloads gigabytes again.
//!
//! So adoption exists and is explicit, per version, and gated on the same checks `verify`
//! runs.
//!
//! Unix only: the fixture needs an executable `bin/nvcc` stand-in, and a shell script is the
//! only portable way to make one here.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("cudamgr-adopt-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("versions")).expect("versions");
        std::fs::write(
            root.join("registry.json"),
            r#"{"versions":[],"active_version":null}"#,
        )
        .expect("registry");
        Self { root }
    }

    /// A tree that passes the same checks `verify` runs: an `nvcc` that answers, a header,
    /// and a runtime library.
    fn toolkit(&self, version: &str) -> PathBuf {
        let tree = self.root.join("versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::create_dir_all(tree.join("lib64")).expect("lib64");
        let nvcc = tree.join("bin/nvcc");
        std::fs::write(
            &nvcc,
            format!(
                "#!/bin/sh\necho 'nvcc: NVIDIA (R) Cuda compiler driver'\necho 'Cuda compilation tools, release {}, V{}'\n",
                version.rsplit_once('.').map(|(line, _)| line).unwrap_or(version),
                version
            ),
        )
        .expect("nvcc");
        std::fs::set_permissions(&nvcc, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        std::fs::write(tree.join("include/cuda_runtime.h"), b"").expect("header");
        std::fs::write(tree.join("lib64/libcudart.so"), b"").expect("runtime");
        tree
    }

    fn run(&self, args: &[&str]) -> Output {
        cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", &self.root)
            .env_remove("CUDAMGR_JSON")
            .output()
            .expect("run cudamgr")
    }

    fn registered(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.root.join("registry.json")).expect("registry");
        let document: serde_json::Value = serde_json::from_str(&text).expect("registry json");
        document["versions"]
            .as_array()
            .map(|versions| {
                versions
                    .iter()
                    .filter_map(|version| version["version"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn document(output: &Output) -> serde_json::Value {
    let text = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("not one document ({e}): {text}"))
}

#[test]
fn a_working_tree_is_registered_without_touching_it() {
    let sandbox = Sandbox::new("good");
    let tree = sandbox.toolkit("12.6.3");
    let before = std::fs::metadata(tree.join("bin/nvcc"))
        .expect("nvcc")
        .len();

    let output = sandbox.run(&["adopt", "12.6", "--json"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data = &document(&output)["data"];
    assert_eq!(data["version"], "12.6.3");
    assert!(data["checks"].as_array().is_some_and(|c| !c.is_empty()));
    assert_eq!(sandbox.registered(), vec!["12.6.3".to_string()]);

    // Adopting is a registry write, not an install: the tree is exactly as it was.
    assert_eq!(
        std::fs::metadata(tree.join("bin/nvcc"))
            .expect("nvcc")
            .len(),
        before
    );
}

#[test]
fn a_broken_tree_is_refused_and_the_registry_does_not_change() {
    let sandbox = Sandbox::new("broken");
    let tree = sandbox.root.join("versions/13.5.1");
    std::fs::create_dir_all(tree.join("bin")).expect("bin");
    let nvcc = tree.join("bin/nvcc");
    std::fs::write(&nvcc, "#!/bin/sh\nexit 1\n").expect("nvcc");
    std::fs::set_permissions(&nvcc, std::fs::Permissions::from_mode(0o755)).expect("chmod");

    let output = sandbox.run(&["adopt", "13.5.1", "--json"]);
    assert!(
        !output.status.success(),
        "a broken tree must not be adopted"
    );
    let message = document(&output)["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(
        message.contains("nvcc"),
        "names the failing check: {message}"
    );
    assert!(
        message.contains("cudamgr install 13.5.1 --force"),
        "{message}"
    );
    assert!(sandbox.registered().is_empty(), "nothing was registered");
}

#[test]
fn what_is_already_registered_is_not_adopted_twice() {
    let sandbox = Sandbox::new("twice");
    sandbox.toolkit("12.6.3");
    assert!(sandbox.run(&["adopt", "12.6.3"]).status.success());

    let output = sandbox.run(&["adopt", "12.6.3", "--json"]);
    assert!(!output.status.success());
    let message = document(&output)["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(message.contains("already registered"), "{message}");
    assert_eq!(sandbox.registered().len(), 1, "no duplicate row");
}

#[test]
fn an_ambiguity_names_the_candidates_instead_of_picking_one() {
    let sandbox = Sandbox::new("ambiguous");
    sandbox.toolkit("12.6.3");
    sandbox.toolkit("12.6.4");

    let output = sandbox.run(&["adopt", "12.6", "--json"]);
    assert!(!output.status.success());
    let message = document(&output)["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(
        message.contains("12.6.3") && message.contains("12.6.4"),
        "{message}"
    );
    assert!(
        sandbox.registered().is_empty(),
        "an ambiguous name adopts nothing"
    );
}
