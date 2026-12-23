//! `list` answers the disk question from the tree, not from the registry.
//!
//! `list` printed no size at all unless `--verbose` was passed, and the verbose column read
//! the `size_bytes` recorded at install time. That number is stale the moment a file is added
//! or removed by hand, and `doctor` had just been taught to measure the tree, so the same
//! machine could get two different answers from two commands.
//!
//! The fixture registers a `size_bytes` it knows to be wrong, which is what makes the
//! assertion meaningful: a row that prints it has failed.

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
            std::env::temp_dir().join(format!("cudamgr-list-size-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/versions")).expect("home");
        Self { home }
    }

    fn root(&self) -> PathBuf {
        self.home.join(".cudamgr")
    }

    fn tree(&self, version: &str, payload: usize) -> PathBuf {
        let tree = self.root().join("versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::write(tree.join("bin/nvcc"), b"").expect("nvcc");
        std::fs::write(tree.join("payload.bin"), vec![0u8; payload]).expect("payload");
        tree
    }

    /// Both trees registered with a `size_bytes` of 1, which is not either tree's size.
    fn register(&self, entries: &[(&str, &Path)]) {
        let versions: Vec<serde_json::Value> = entries
            .iter()
            .map(|(version, tree)| {
                serde_json::json!({
                    "version": version,
                    "install_path": tree.display().to_string(),
                    "is_active": version == &"12.6.3",
                    "install_date": "2026-12-23T00:00:00Z",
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

    fn run(&self, args: &[&str]) -> Output {
        cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", self.root())
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env_remove("CUDAMGR_JSON")
            .env_remove("CUDA_HOME")
            .output()
            .expect("run cudamgr")
    }

    fn run_json(&self) -> serde_json::Value {
        let output = cudamgr()
            .args(["list", "--json"])
            .env("CUDAMGR_HOME", self.root())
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

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The plain listing names each size, and the selected row says both facts in one bracket.
#[test]
fn the_plain_listing_names_each_size() {
    let sandbox = Sandbox::new("plain");
    let small = sandbox.tree("11.8.0", 1024 * 1024);
    let large = sandbox.tree("12.6.3", 2 * 1024 * 1024);
    sandbox.register(&[("11.8.0", &small), ("12.6.3", &large)]);

    let output = sandbox.run(&["list"]);
    let printed = text(&output);
    assert!(output.status.success(), "{printed}");
    assert!(
        printed.contains("11.8.0") && printed.contains("1.0 MB"),
        "a row has to carry the size of the tree: {printed}"
    );
    assert!(
        printed.contains("2.0 MB, selected"),
        "and the selected one says so in the same bracket rather than a second pair: {printed}"
    );
}

/// `--verbose` prints the same measurement rather than the recorded number.
#[test]
fn the_verbose_table_measures_the_tree() {
    let sandbox = Sandbox::new("verbose");
    let tree = sandbox.tree("12.6.3", 2 * 1024 * 1024);
    sandbox.register(&[("12.6.3", &tree)]);

    let printed = text(&sandbox.run(&["list", "--verbose"]));
    assert!(
        printed.contains("2.0 MB"),
        "the Size column is the tree: {printed}"
    );
    assert!(
        !printed.contains(" 0 GB"),
        "a minimal install is not zero gigabytes: {printed}"
    );
}

/// The document carries the same number, so a script and a reader agree.
#[test]
fn the_json_document_carries_the_same_number() {
    let sandbox = Sandbox::new("json");
    let tree = sandbox.tree("12.6.3", 2 * 1024 * 1024);
    sandbox.register(&[("12.6.3", &tree)]);

    let document = sandbox.run_json();
    let bytes = document["data"]["installed"][0]["size_bytes"]
        .as_u64()
        .unwrap_or_else(|| panic!("size_bytes: {document}"));
    assert!(
        (2 * 1024 * 1024..2 * 1024 * 1024 + 1024).contains(&bytes),
        "the size is the tree, payload plus what the fixture wrote: {document}"
    );
}
