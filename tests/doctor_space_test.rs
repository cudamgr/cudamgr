//! `doctor` answers the disk question: every toolkit, the size of each, and how much of
//! the downloads tree a `gc` would reclaim.
//!
//! Two things were wrong before 0.66.0. The block a reader looks at when the disk fills up
//! listed only the trees the detection scan finds under `/usr/local` and its friends, so the
//! toolkits cudamgr installed were absent from it. And nothing mentioned the archives a
//! finished install leaves in `downloads/<version>/`, which are the largest reclaimable
//! bytes on a machine that has installed a toolkit or two.
//!
//! The sizes here are real directory walks, not recorded numbers: the fixture registers a
//! `size_bytes` it knows to be wrong, and the row has to print what is on disk.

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
            std::env::temp_dir().join(format!("cudamgr-doctor-space-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/versions")).expect("home");
        Self { home }
    }

    fn root(&self) -> PathBuf {
        self.home.join(".cudamgr")
    }

    /// A tree with `payload_bytes` of data, and a completed-install marker when asked.
    fn tree(&self, version: &str, payload_bytes: usize, completed: bool) -> PathBuf {
        let tree = self.root().join("versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::write(tree.join("bin/nvcc"), b"").expect("nvcc");
        std::fs::write(tree.join("payload.bin"), vec![0u8; payload_bytes]).expect("payload");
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

    /// Register both trees, with a `size_bytes` that is deliberately wrong: the row has to
    /// print the tree on disk, not this number.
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

    fn archive(&self, version: &str, bytes: usize) -> PathBuf {
        let path = self
            .root()
            .join("downloads")
            .join(version)
            .join("cudart.tar.xz");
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
            .env_remove("CUDA_HOME")
            .output()
            .expect("run cudamgr")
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

/// The block, the two sizes and the reclaimable line, in one run.
#[test]
fn every_toolkit_is_listed_with_its_disk_use_and_what_gc_could_reclaim() {
    let sandbox = Sandbox::new("both");
    let small = sandbox.tree("11.8.0", 1024 * 1024, false);
    let large = sandbox.tree("12.6.3", 2 * 1024 * 1024, true);
    // The archive belongs to a tree nobody selected: the selected one keeps its own, because
    // `install --force` of the toolkit in use reads it instead of the network.
    let spare = sandbox.tree("12.1.0", 4096, true);
    sandbox.register(&[("11.8.0", &small), ("12.6.3", &large), ("12.1.0", &spare)]);
    let archive = sandbox.archive("12.1.0", 3 * 1024 * 1024);

    let output = sandbox.run(&["doctor"]);
    let text = combined(&output);

    assert!(
        text.contains("CUDA toolkits on this machine:"),
        "the block has to exist under a name that describes its contents: {text}"
    );
    assert!(
        text.contains("11.8.0 at") && text.contains("1.0 MB"),
        "a registered tree the detection scan never finds still gets a row, with its size: {text}"
    );
    assert!(
        text.contains("12.6.3 at") && text.contains("2.0 MB"),
        "and the size is the tree on disk, not the wrong number in the registry: {text}"
    );
    assert!(
        text.contains("Reclaimable:") && text.contains("3.0 MB"),
        "the archives a gc would take are named with their size: {text}"
    );
    assert!(
        text.contains("cudamgr gc --yes --include-archives"),
        "and the command that takes them: {text}"
    );
    assert!(archive.exists(), "doctor never deletes anything");
}

/// A tree with no completed-install marker keeps its archives, so there is nothing to claim.
#[test]
fn no_reclaimable_line_when_no_install_finished() {
    let sandbox = Sandbox::new("markerless");
    let tree = sandbox.tree("12.6.3", 4096, false);
    sandbox.register(&[("12.6.3", &tree)]);
    sandbox.archive("12.6.3", 2048);

    let text = combined(&sandbox.run(&["doctor"]));
    assert!(
        !text.contains("Reclaimable:"),
        "an archive set that no completed install made redundant is not offered: {text}"
    );
    assert!(
        text.contains("CUDA toolkits on this machine:"),
        "the toolkit block is still there: {text}"
    );
}
