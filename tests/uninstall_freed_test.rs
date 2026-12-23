//! `uninstall` says how much disk it freed, and measures it before the tree goes.
//!
//! The document carried `freed_bytes` from the registry's `size_bytes`, the number recorded
//! at install time, and the text view said nothing at all. Both are answered now from one
//! walk taken before the deletion, because a command that reports what it freed has exactly
//! one chance to measure.

use std::path::PathBuf;
use std::process::{Command, Output};

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

struct Sandbox {
    home: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let home = std::env::temp_dir().join(format!(
            "cudamgr-uninstall-freed-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/versions")).expect("home");
        Self { home }
    }

    fn root(&self) -> PathBuf {
        self.home.join(".cudamgr")
    }

    /// A tree of `payload` bytes, registered with a `size_bytes` that is deliberately wrong.
    fn tree(&self, version: &str, payload: usize) -> PathBuf {
        let tree = self.root().join("versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::write(tree.join("bin/nvcc"), b"").expect("nvcc");
        std::fs::write(tree.join("payload.bin"), vec![0u8; payload]).expect("payload");
        std::fs::write(
            self.root().join("registry.json"),
            serde_json::to_string(&serde_json::json!({
                "versions": [{
                    "version": version,
                    "install_path": tree.display().to_string(),
                    "is_active": false,
                    "install_date": "2026-12-24T00:00:00Z",
                    "size_bytes": 1,
                }],
                "active_version": serde_json::Value::Null,
            }))
            .expect("registry json"),
        )
        .expect("registry");
        tree
    }

    fn run(&self, args: &[&str], json: bool) -> (Output, String) {
        let mut command = cudamgr();
        command
            .args(args)
            .env("CUDAMGR_HOME", self.root())
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env_remove("CUDA_HOME");
        if json {
            command.env("CUDAMGR_JSON", "1");
        } else {
            command.env_remove("CUDAMGR_JSON");
        }
        let output = command.output().expect("run cudamgr");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        (output, text)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn json_of(output: &Output) -> serde_json::Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("{error}: {stdout}"))
}

#[test]
fn the_document_reports_the_bytes_that_were_there() {
    let sandbox = Sandbox::new("json");
    let tree = sandbox.tree("12.6.3", 2 * 1024 * 1024);

    let (output, text) = sandbox.run(&["uninstall", "12.6.3", "--yes", "--json"], true);
    assert!(output.status.success(), "{text}");
    let document = json_of(&output);
    let freed = document["data"]["freed_bytes"].as_u64().unwrap_or(0);
    assert!(
        (2 * 1024 * 1024..2 * 1024 * 1024 + 4096).contains(&freed),
        "the registry said 1 byte; the tree is what was freed: {document}"
    );
    assert!(!tree.exists(), "and the tree is gone: {text}");
}

#[test]
fn the_text_view_names_the_space() {
    let sandbox = Sandbox::new("text");
    let _tree = sandbox.tree("12.6.3", 2 * 1024 * 1024);

    let (output, text) = sandbox.run(&["uninstall", "12.6.3", "--yes"], false);
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("freeing 2.0 MB"),
        "the sentence says what was freed: {text}"
    );
}

/// A registry entry whose tree is already gone says so instead of claiming zero bytes.
#[test]
fn a_ghost_entry_is_not_reported_as_zero_bytes_freed() {
    let sandbox = Sandbox::new("ghost");
    let tree = sandbox.tree("12.6.3", 0);
    std::fs::remove_dir_all(&tree).expect("remove the tree behind the registry's back");

    let (output, text) = sandbox.run(&["uninstall", "12.6.3", "--yes"], false);
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("nothing on disk to free"),
        "an empty tree is not a zero-byte claim: {text}"
    );
}
