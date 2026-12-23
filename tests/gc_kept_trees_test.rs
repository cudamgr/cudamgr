//! `gc` names the toolkits it will not touch, so a machine short of space gets a list.
//!
//! The command reported what it could reclaim and stopped there. On a machine whose space
//! is in toolkits rather than debris that reads as "nothing here", which is true of `gc`'s
//! remit and not true of the disk. The registered trees are named with their size and the
//! one command that does remove one.
//!
//! Nothing here is a deletion test: the point is that a registered tree survives `--yes`
//! and is still described afterwards.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

struct Sandbox {
    home: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let home =
            std::env::temp_dir().join(format!("cudamgr-gc-kept-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/versions")).expect("home");
        Self { home }
    }

    fn root(&self) -> PathBuf {
        self.home.join(".cudamgr")
    }

    /// A registered tree with `payload` bytes, and a marker when the install completed.
    fn tree(&self, version: &str, payload: usize, completed: bool) -> PathBuf {
        let tree = self.root().join("versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::write(tree.join("bin/nvcc"), b"").expect("nvcc");
        std::fs::write(tree.join("payload.bin"), vec![0u8; payload]).expect("payload");
        if completed {
            std::fs::write(
                tree.join(".cudamgr-toolkit.json"),
                serde_json::to_string(&serde_json::json!({
                    "schema": 1,
                    "version": version,
                    "profile": "toolkit",
                    "artifacts": 6,
                    "installed_at": "2026-12-24T00:00:00Z",
                }))
                .expect("marker json"),
            )
            .expect("marker");
        }
        tree
    }

    fn register(&self, entries: &[(&str, &Path)]) {
        let versions: Vec<serde_json::Value> = entries
            .iter()
            .map(|(version, tree)| {
                serde_json::json!({
                    "version": version,
                    "install_path": tree.display().to_string(),
                    "is_active": version == &"12.6.3",
                    "install_date": "2026-12-24T00:00:00Z",
                    "size_bytes": 1,
                })
            })
            .collect();
        std::fs::write(
            self.root().join("registry.json"),
            serde_json::to_string(&serde_json::json!({
                "versions": versions,
                "active_version": "12.6.3",
            }))
            .expect("registry json"),
        )
        .expect("registry");
    }

    /// A directory under `versions/` that no registry entry claims.
    fn orphan(&self, version: &str, payload: usize) -> PathBuf {
        let dir = self.root().join("versions").join(version);
        std::fs::create_dir_all(dir.join("bin")).expect("orphan bin");
        std::fs::write(dir.join("bin/nvcc"), b"").expect("orphan nvcc");
        std::fs::write(dir.join("payload.bin"), vec![0u8; payload]).expect("orphan payload");
        dir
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

#[test]
fn the_registered_trees_are_named_with_their_size_and_remedy() {
    let sandbox = Sandbox::new("named");
    let marked = sandbox.tree("12.6.3", 2 * 1024 * 1024, true);
    let unmarked = sandbox.tree("11.8.0", 1024 * 1024, false);
    sandbox.register(&[("12.6.3", &marked), ("11.8.0", &unmarked)]);

    let (output, text) = sandbox.run(&["gc"], false);
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("Registered toolkits (not touched)"),
        "the section has to exist under a name that says it is not a deletion list: {text}"
    );
    assert!(
        text.contains("12.6.3") && text.contains("2.0 MB"),
        "the marked tree is named with its size: {text}"
    );
    assert!(
        text.contains("11.8.0") && text.contains("1.0 MB"),
        "and so is the one that never finished: {text}"
    );
    assert!(
        text.contains("cudamgr uninstall 12.6.3") && text.contains("cudamgr uninstall 11.8.0"),
        "each row names the command that does remove it: {text}"
    );
    assert!(marked.exists() && unmarked.exists(), "nothing was removed");
}

#[test]
fn a_registered_tree_survives_yes_and_is_still_described() {
    let sandbox = Sandbox::new("survive");
    let tree = sandbox.tree("12.6.3", 1024 * 1024, true);
    let orphan = sandbox.orphan("10.2", 4096);
    sandbox.register(&[("12.6.3", &tree)]);

    let (output, text) = sandbox.run(&["gc", "--yes"], false);
    assert!(output.status.success(), "{text}");
    assert!(!orphan.exists(), "the unregistered tree goes: {text}");
    assert!(tree.exists(), "the registered one stays: {text}");
    assert!(
        text.contains("Registered toolkits (not touched)") && text.contains("12.6.3"),
        "and the report still says where the remaining space is: {text}"
    );
}

#[test]
fn the_document_carries_the_registered_trees() {
    let sandbox = Sandbox::new("json");
    let tree = sandbox.tree("12.6.3", 2 * 1024 * 1024, true);
    sandbox.register(&[("12.6.3", &tree)]);
    sandbox.orphan("10.2", 4096);

    let (output, text) = sandbox.run(&["gc", "--json"], true);
    assert!(output.status.success(), "{text}");
    let document: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}: {text}"));
    let registered = document["data"]["registered"]
        .as_array()
        .unwrap_or_else(|| panic!("registered: {document}"));
    assert_eq!(registered.len(), 1, "{document}");
    assert_eq!(registered[0]["version"], "12.6.3", "{document}");
    let bytes = registered[0]["bytes"].as_u64().unwrap_or(0);
    assert!(
        (2 * 1024 * 1024..2 * 1024 * 1024 + 4096).contains(&bytes),
        "the size is the tree on disk: {document}"
    );
    assert!(
        registered[0]["remedy"]
            .as_str()
            .unwrap_or_default()
            .contains("cudamgr uninstall 12.6.3"),
        "a script gets the command, not only a number: {document}"
    );
}
