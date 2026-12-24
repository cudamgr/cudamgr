//! `doctor --json` carries the disk facts, so a script does not parse the summary.
//!
//! The text summary has printed each toolkit's size since 0.66.0, and a CI job that wanted
//! the same number had to read prose. The document now carries `data.toolkits` and
//! `data.reclaimable_archives_bytes`, filled by `doctor` from the same pass that prints the
//! lines, so the two cannot disagree.
//!
//! The sizes are real walks: the fixture registers a `size_bytes` it knows to be wrong.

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
        let home = std::env::temp_dir().join(format!(
            "cudamgr-doctor-json-space-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/versions")).expect("home");
        Self { home }
    }

    fn root(&self) -> PathBuf {
        self.home.join(".cudamgr")
    }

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
                    "installed_at": "2026-12-23T00:00:00Z",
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
                    "install_date": "2026-12-23T00:00:00Z",
                    // Deliberately not the size on disk.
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

    fn archive(&self, version: &str, bytes: usize) {
        let path = self
            .root()
            .join("downloads")
            .join(version)
            .join("cudart.tar.xz");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("archive dir");
        std::fs::write(&path, vec![0u8; bytes]).expect("archive");
    }

    fn run_json(&self) -> serde_json::Value {
        let output: Output = cudamgr()
            .args(["doctor", "--json"])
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

/// Both registered trees appear, with the size on disk, and the reclaimable bytes are named.
///
/// The archives belong to two different trees on purpose: the selected toolkit keeps its
/// archive (a reinstall of the tree in use reads it instead of the network), so the number
/// this test measures is the one `gc` would actually take.
#[test]
fn the_document_names_each_toolkit_size_and_the_reclaimable_bytes() {
    let sandbox = Sandbox::new("both");
    let small = sandbox.tree("11.8.0", 1024 * 1024, false);
    let large = sandbox.tree("12.6.3", 2 * 1024 * 1024, true);
    let spare = sandbox.tree("12.1.0", 512 * 1024, true);
    sandbox.register(&[("11.8.0", &small), ("12.6.3", &large), ("12.1.0", &spare)]);
    sandbox.archive("12.6.3", 3 * 1024 * 1024);
    sandbox.archive("12.1.0", 2 * 1024 * 1024);

    let document = sandbox.run_json();
    let toolkits = document["data"]["toolkits"]
        .as_array()
        .unwrap_or_else(|| panic!("toolkits: {document}"));

    let find = |version: &str| {
        toolkits
            .iter()
            .find(|toolkit| toolkit["version"] == version)
            .unwrap_or_else(|| panic!("{version} missing: {document}"))
            .clone()
    };
    assert_eq!(
        find("11.8.0")["bytes"].as_u64(),
        Some(1024 * 1024),
        "the size is the tree on disk, not the registry number: {document}"
    );
    // The 2 MiB payload plus the marker file, which is part of the tree like any other
    // file. The point is that the number is not the registry's 1 byte.
    let large_bytes = find("12.6.3")["bytes"].as_u64().unwrap_or(0);
    assert!(
        (2 * 1024 * 1024..2 * 1024 * 1024 + 1024).contains(&large_bytes),
        "the size is the tree on disk, payload plus marker, not the registry number: {document}"
    );
    assert_eq!(
        document["data"]["reclaimable_archives_bytes"].as_u64(),
        Some(2 * 1024 * 1024),
        "the archives a gc would take, which excludes the selected tree's: {document}"
    );
}

/// A toolkit with no completed install leaves nothing to claim, and the number is zero.
#[test]
fn a_markerless_install_leaves_the_reclaimable_bytes_at_zero() {
    let sandbox = Sandbox::new("markerless");
    let tree = sandbox.tree("12.6.3", 4096, false);
    sandbox.register(&[("12.6.3", &tree)]);
    sandbox.archive("12.6.3", 2048);

    let document = sandbox.run_json();
    assert_eq!(
        document["data"]["reclaimable_archives_bytes"].as_u64(),
        Some(0),
        "no completed install, so nothing is redundant: {document}"
    );
    // Found by version, not by position: the host running this may also have a toolkit
    // under `/opt/cuda`, and an index would then point at that one.
    let toolkit = document["data"]["toolkits"]
        .as_array()
        .and_then(|toolkits| {
            toolkits
                .iter()
                .find(|toolkit| toolkit["version"] == "12.6.3")
        })
        .unwrap_or_else(|| panic!("12.6.3 missing: {document}"));
    assert!(
        toolkit["bytes"].as_u64().unwrap_or(0) >= 4096,
        "the tree is still measured, payload plus marker: {document}"
    );
}

/// The document and the summary agree, because they read the same fields.
#[test]
fn the_summary_and_the_document_name_the_same_size() {
    let sandbox = Sandbox::new("agree");
    let tree = sandbox.tree("12.6.3", 2 * 1024 * 1024, true);
    sandbox.register(&[("12.6.3", &tree)]);
    sandbox.archive("12.6.3", 1024 * 1024);

    let document = sandbox.run_json();
    let bytes = document["data"]["toolkits"][0]["bytes"]
        .as_u64()
        .unwrap_or_else(|| panic!("bytes: {document}"));

    let summary = cudamgr()
        .arg("doctor")
        .env("CUDAMGR_HOME", sandbox.root())
        .env("HOME", &sandbox.home)
        .env("USERPROFILE", &sandbox.home)
        .env_remove("CUDAMGR_JSON")
        .env_remove("CUDA_HOME")
        .output()
        .expect("run cudamgr");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&summary.stdout),
        String::from_utf8_lossy(&summary.stderr)
    );
    assert!(
        text.contains("2.0 MB"),
        "the summary prints the same 2 MiB the document reports as {bytes}: {text}"
    );
}
