//! `doctor --verbose` describes the same machine as the summary, in the same units.
//!
//! The summary had learned to name every toolkit and the disk each one takes, measured
//! from the tree. The verbose report was still the old detection scan: it listed only the
//! trees found under `/usr/local` and its friends, so the toolkits cudamgr installed were
//! absent, and the one column it printed was `(N GB)` from integer division, which reads as
//! `0 GB` for anything under a gigabyte. Two views of one machine, disagreeing about what
//! is installed and in what unit.
//!
//! These tests hold the two printers to one description. The rows are compared as text, not
//! as numbers, because the complaint was that a reader saw different words.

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
            "cudamgr-verbose-parity-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/versions")).expect("home");
        std::fs::create_dir_all(home.join(".cudamgr/downloads")).expect("downloads");
        Self { home }
    }

    fn root(&self) -> PathBuf {
        self.home.join(".cudamgr")
    }

    /// A finished tree with `payload_bytes` of data, and the marker a complete install leaves.
    fn tree(&self, version: &str, payload_bytes: usize) -> PathBuf {
        let tree = self.root().join("versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::write(tree.join("bin/nvcc"), b"").expect("nvcc");
        std::fs::write(tree.join("payload.bin"), vec![0u8; payload_bytes]).expect("payload");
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
        tree
    }

    /// Register every tree given. `size_bytes` is deliberately wrong, as it is in the
    /// registry of any machine where a file has been added or removed by hand.
    fn register(&self, entries: &[(&str, &Path)]) {
        let versions: Vec<serde_json::Value> = entries
            .iter()
            .enumerate()
            .map(|(index, (version, tree))| {
                serde_json::json!({
                    "version": version,
                    "install_path": tree.display().to_string(),
                    "is_active": index == 0,
                    "install_date": "2026-12-23T00:00:00Z",
                    "size_bytes": 1,
                })
            })
            .collect();
        let body = serde_json::json!({
            "versions": versions,
            "active_version": entries.first().map(|(version, _)| *version),
        });
        std::fs::write(
            self.root().join("registry.json"),
            serde_json::to_string(&body).expect("registry json"),
        )
        .expect("registry");
    }

    /// An archive a finished install left behind, which `gc --include-archives` could take.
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

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The toolkit rows of a view, as a reader sees them, without the driver note.
///
/// The note at the end of a row depends on the driver of the machine the test runs on, and
/// this test is about the toolkit lines agreeing, not about the note. Everything before the
/// bracket is the shared claim.
fn toolkit_rows(printed: &str) -> Vec<String> {
    printed
        .lines()
        .map(str::trim)
        .filter(|line| line.contains(" at ") && line.contains(')'))
        .filter(|line| {
            // Only the toolkit rows: `list` and path lines also say " at ".
            ["11.8.0", "12.6.3"]
                .iter()
                .any(|version| line.starts_with(version))
        })
        .map(|line| line.split(" [").next().unwrap_or(line).trim().to_string())
        .collect()
}

/// Each tree is named by the verbose report with its size in megabytes.
#[test]
fn the_verbose_report_names_every_tree_with_its_size() {
    let sandbox = Sandbox::new("sizes");
    let small = sandbox.tree("11.8.0", 1024 * 1024);
    let large = sandbox.tree("12.6.3", 2 * 1024 * 1024);
    sandbox.register(&[("11.8.0", &small), ("12.6.3", &large)]);

    let printed = text(&sandbox.run(&["doctor", "--verbose"]));
    assert!(
        printed.contains("11.8.0 at") && printed.contains("1.0 MB"),
        "a registered tree is on this machine and the verbose view has to say so:\n{printed}"
    );
    assert!(
        printed.contains("12.6.3 at") && printed.contains("2.0 MB"),
        "and the unit is the one the summary uses, not gigabytes of integer division:\n{printed}"
    );
    assert!(
        !printed.contains("(0 GB)"),
        "a sub-gigabyte tree is not zero gigabytes:\n{printed}"
    );
}

/// The two views print the same rows, character for character.
#[test]
fn the_summary_and_the_verbose_report_agree_on_the_rows() {
    let sandbox = Sandbox::new("parity");
    let small = sandbox.tree("11.8.0", 1024 * 1024);
    let large = sandbox.tree("12.6.3", 2 * 1024 * 1024);
    sandbox.register(&[("11.8.0", &small), ("12.6.3", &large)]);

    let summary = toolkit_rows(&text(&sandbox.run(&["doctor"])));
    let verbose = toolkit_rows(&text(&sandbox.run(&["doctor", "--verbose"])));

    assert_eq!(
        summary.len(),
        2,
        "the summary names both trees, so the comparison is not empty: {summary:?}"
    );
    assert_eq!(
        summary, verbose,
        "one machine described two ways is the bug this test exists for"
    );
}

/// The reclaimable sentence is one sentence, printed by both views.
#[test]
fn both_views_say_the_same_thing_about_reclaimable_bytes() {
    let sandbox = Sandbox::new("reclaimable");
    let tree = sandbox.tree("11.8.0", 1024 * 1024);
    // The archive belongs to the tree nobody selected, because the selected one keeps its
    // own: with a single selected tree there is nothing reclaimable to compare the two
    // views about.
    let spare = sandbox.tree("12.1.0", 2048);
    sandbox.register(&[("11.8.0", &tree), ("12.1.0", &spare)]);
    sandbox.archive("12.1.0", "cuda_12.1.0_linux.run", 3 * 1024 * 1024);

    let summary = text(&sandbox.run(&["doctor"]));
    let verbose = text(&sandbox.run(&["doctor", "--verbose"]));

    let claim = |printed: &str| {
        printed
            .lines()
            .map(str::trim)
            .find(|line| line.contains("in install archives no reinstall needs"))
            .map(str::to_string)
            .unwrap_or_else(|| panic!("no reclaimable sentence in:\n{printed}"))
    };
    assert_eq!(
        claim(&summary),
        claim(&verbose),
        "the same archives cost the same bytes in both views"
    );
}
