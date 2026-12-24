//! `gc` sees the archives a finished install leaves behind, and takes them only when asked.
//!
//! `download` writes every artifact into `downloads/<version>/` and `install` reads them
//! from there. Once a tree records a completed install those bytes are redundant, which
//! made them the largest reclaimable thing on a developer's disk that `gc` could not name.
//!
//! The tests are about what stays as much as what goes: a plain `gc` reports and removes
//! nothing, `--yes` alone still leaves the archives, a version directory with no completed
//! install behind it keeps its bytes, and a `.part` beside them survives the flag that
//! takes the archives.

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
            std::env::temp_dir().join(format!("cudamgr-gc-archives-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/versions")).expect("home");
        std::fs::create_dir_all(home.join(".cudamgr/downloads")).expect("downloads");
        Self { home }
    }

    fn root(&self) -> PathBuf {
        self.home.join(".cudamgr")
    }

    /// A registered tree, with a marker when `completed` says the install finished.
    fn tree(&self, version: &str, completed: bool) -> PathBuf {
        let tree = self.root().join("versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("tree");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::write(tree.join("bin/nvcc"), b"").expect("nvcc");
        if completed {
            let marker = serde_json::json!({
                "schema": 1,
                "version": version,
                "profile": "toolkit",
                "artifacts": 6,
                "installed_at": "2026-12-01T00:00:00Z",
            });
            std::fs::write(
                tree.join(".cudamgr-toolkit.json"),
                serde_json::to_string(&marker).expect("marker json"),
            )
            .expect("marker");
        }
        tree
    }

    /// Register every tree given, the first one active.
    ///
    /// The fixture is built with `serde_json`, not `format!`: a Windows path in a JSON
    /// string needs its backslashes escaped, and a fixture that cannot be parsed fails the
    /// test that was meant to check something else.
    /// Register the trees with nothing selected.
    ///
    /// The selected toolkit keeps its own archive, because `install --force` of the tree in
    /// use reads it instead of the network, so a fixture that selected one would be measuring
    /// that rule rather than the archive handling these tests are about. That rule has its own
    /// file, `tests/gc_selected_archive_test.rs`. Nothing selected is also a real machine: one
    /// where `use` has never run.
    fn register(&self, entries: &[(&str, &Path)]) {
        let versions: Vec<serde_json::Value> = entries
            .iter()
            .map(|(version, tree)| {
                serde_json::json!({
                    "version": version,
                    "install_path": tree.display().to_string(),
                    "is_active": false,
                    "install_date": "2026-12-01T00:00:00Z",
                    "size_bytes": 1,
                })
            })
            .collect();
        let body = serde_json::json!({
            "versions": versions,
            "active_version": serde_json::Value::Null,
        });
        std::fs::write(
            self.root().join("registry.json"),
            serde_json::to_string(&body).expect("registry json"),
        )
        .expect("registry");
    }

    fn archive(&self, version: &str, name: &str, bytes: usize) -> PathBuf {
        let path = self.root().join("downloads").join(version).join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("archive dir");
        std::fs::write(&path, vec![0u8; bytes]).expect("archive");
        path
    }

    fn run(&self, args: &[&str]) -> Output {
        cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", self.root())
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env_remove("CUDAMGR_JSON")
            .output()
            .expect("run cudamgr")
    }

    fn run_json(&self, args: &[&str]) -> serde_json::Value {
        let output = cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", self.root())
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("CUDAMGR_JSON", "1")
            .output()
            .expect("run cudamgr");
        let text = String::from_utf8_lossy(&output.stdout);
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}: {text}"))
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn combined(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn a_plain_gc_names_the_archives_and_removes_nothing() {
    let sandbox = Sandbox::new("report");
    let tree = sandbox.tree("11.8.0", true);
    sandbox.register(&[("11.8.0", &tree)]);
    let archive = sandbox.archive("11.8.0", "cuda_nvcc-linux-x86_64-11.8.0.tar.xz", 4096);

    let output = sandbox.run(&["gc"]);
    let text = combined(&output);
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("install archives"),
        "the archives have to be named as archives: {text}"
    );
    assert!(
        text.contains("11.8.0"),
        "and under the version they belong to: {text}"
    );
    assert!(
        text.contains("--include-archives"),
        "the report has to name the flag that takes them: {text}"
    );
    assert!(archive.exists(), "a plain gc removes nothing");
    assert!(tree.exists(), "and never the tree");
}

#[test]
fn yes_alone_still_leaves_the_archives() {
    let sandbox = Sandbox::new("yes");
    let tree = sandbox.tree("11.8.0", true);
    sandbox.register(&[("11.8.0", &tree)]);
    let archive = sandbox.archive("11.8.0", "cudart.tar.xz", 2048);

    let output = sandbox.run(&["gc", "--yes"]);
    let text = combined(&output);
    assert!(output.status.success(), "{text}");
    assert!(
        archive.exists(),
        "--yes is about the trees; the archives need their own flag"
    );
    assert!(
        text.contains("--include-archives"),
        "and the run has to say which flag took the rest of the bytes: {text}"
    );
}

#[test]
fn include_archives_removes_them_and_names_the_space() {
    let sandbox = Sandbox::new("include");
    let tree = sandbox.tree("11.8.0", true);
    sandbox.register(&[("11.8.0", &tree)]);
    let archive = sandbox.archive("11.8.0", "cudart.tar.xz", 3 * 1024 * 1024);

    let output = sandbox.run(&["gc", "--yes", "--include-archives"]);
    let text = combined(&output);
    assert!(output.status.success(), "{text}");
    assert!(
        !archive.exists(),
        "the archive is what was asked for: {text}"
    );
    assert!(
        !sandbox.root().join("downloads/11.8.0").exists(),
        "an empty version directory is pruned, not left for the next gc: {text}"
    );
    assert!(tree.exists(), "the install itself is untouched: {text}");
    assert!(
        text.contains("3.0 MB") || text.contains("3 MB"),
        "the space it freed is named: {text}"
    );
}

#[test]
fn a_tree_with_no_marker_keeps_its_archives() {
    let sandbox = Sandbox::new("markerless");
    // A tree that exists and is registered but never finished an install: the archives may
    // be the only copy of that download, so the flag is not enough to take them.
    let tree = sandbox.tree("11.8.0", false);
    sandbox.register(&[("11.8.0", &tree)]);
    let archive = sandbox.archive("11.8.0", "cudart.tar.xz", 1024);

    let output = sandbox.run(&["gc", "--yes", "--include-archives"]);
    let text = combined(&output);
    assert!(output.status.success(), "{text}");
    assert!(
        archive.exists(),
        "no completed install means the archives are the only copy: {text}"
    );
    assert!(
        text.contains("completed install"),
        "and the run says why it kept them: {text}"
    );
}

#[test]
fn an_archive_with_no_registered_tree_is_kept() {
    let sandbox = Sandbox::new("unregistered");
    let tree = sandbox.tree("11.8.0", true);
    sandbox.register(&[("11.8.0", &tree)]);
    let archive = sandbox.archive("12.6.3", "cudart.tar.xz", 1024);

    let output = sandbox.run(&["gc", "--yes", "--include-archives"]);
    let text = combined(&output);
    assert!(output.status.success(), "{text}");
    assert!(
        archive.exists(),
        "a version with no tree is the only copy of that download: {text}"
    );
    assert!(
        text.contains("no 12.6.3 tree in the registry"),
        "and the reason names the version: {text}"
    );
}

#[test]
fn a_partial_beside_the_archives_survives() {
    let sandbox = Sandbox::new("partial");
    let tree = sandbox.tree("11.8.0", true);
    sandbox.register(&[("11.8.0", &tree)]);
    let archive = sandbox.archive("11.8.0", "cudart.tar.xz", 1024);
    let partial = sandbox.archive("11.8.0", "cublas.tar.xz.part", 512);

    let output = sandbox.run(&["gc", "--yes", "--include-archives"]);
    let text = combined(&output);
    assert!(output.status.success(), "{text}");
    assert!(!archive.exists(), "{text}");
    assert!(
        partial.exists(),
        "a resume point is never taken by the archive flag: {text}"
    );
}

#[test]
fn json_separates_the_archive_bytes_from_the_tree_bytes() {
    let sandbox = Sandbox::new("json");
    let tree = sandbox.tree("11.8.0", true);
    sandbox.archive("11.8.0", "cudart.tar.xz", 4096);
    let markerless = sandbox.tree("12.6.3", false);
    // Both trees are registered, so neither is an orphan tree: the only question left is
    // whether the archives belong to a completed install.
    sandbox.register(&[("11.8.0", &tree), ("12.6.3", &markerless)]);
    sandbox.archive("12.6.3", "cudart.tar.xz", 1024);

    let document = sandbox.run_json(&["gc", "--yes", "--include-archives"]);
    let data = &document["data"];
    assert_eq!(
        data["archives_reclaimed_bytes"].as_u64(),
        Some(4096),
        "only the reclaimable archives count: {document}"
    );
    assert_eq!(
        data["archives"].as_array().map(|items| items.len()),
        Some(1),
        "one set is reclaimable: {document}"
    );
    let kept = data["archives_kept"]
        .as_array()
        .expect("archives_kept is a list");
    assert_eq!(kept.len(), 1, "and one stays: {document}");
    assert_eq!(
        kept[0]["version"].as_str(),
        Some("12.6.3"),
        "the kept entry names its version: {document}"
    );
    assert!(
        kept[0]["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("completed install"),
        "and carries the tree's reason, so a script can show it: {document}"
    );
    assert!(
        data["reclaimed_bytes"].as_u64().unwrap_or(0) >= 4096,
        "the total includes what the archives freed: {document}"
    );
}
