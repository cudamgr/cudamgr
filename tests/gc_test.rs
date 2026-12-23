//! `gc` reclaims what no registry entry claims, and refuses everything else.
//!
//! The command deletes gigabytes, so the tests are about what it leaves alone as much as
//! what it removes: a registered tree survives, a tree another cudamgr has locked is
//! skipped and named, and a plain `gc` on a terminal only reports. No network is involved,
//! so this runs anywhere.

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
        let home = std::env::temp_dir().join(format!("cudamgr-gc-it-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/versions")).expect("home");
        std::fs::create_dir_all(home.join(".cudamgr/downloads")).expect("downloads");
        Self { home }
    }

    fn root(&self) -> PathBuf {
        self.home.join(".cudamgr")
    }

    fn tree(&self, version: &str, bytes: usize) -> PathBuf {
        let tree = self.root().join("versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("tree");
        std::fs::write(tree.join("bin/nvcc"), b"").expect("nvcc");
        std::fs::write(tree.join("payload.bin"), vec![0u8; bytes]).expect("payload");
        tree
    }

    fn register(&self, version: &str, tree: &Path) {
        // Backslashes escaped: a Windows path in a JSON string without escaping is not
        // JSON, and the registry then fails to parse rather than failing the assertion
        // that was meant to catch something else.
        let install_path = tree.display().to_string().replace('\\', "\\\\");
        let body = format!(
            r#"{{"versions":[{{"version":"{version}","install_path":"{install_path}","is_active":true,"install_date":"2026-12-01T00:00:00Z","size_bytes":1}}],"active_version":"{version}"}}"#
        );
        std::fs::write(self.root().join("registry.json"), body).expect("registry");
    }

    fn partial(&self, name: &str, bytes: usize) {
        std::fs::write(self.root().join("downloads").join(name), vec![0u8; bytes])
            .expect("partial");
    }

    fn run(&self, args: &[&str]) -> Output {
        cudamgr()
            .args(args)
            // `CUDAMGR_HOME` and not `HOME`: on Windows `dirs::home_dir()` reads the profile
            // known folder, which no environment variable moves, so a `HOME` sandbox there
            // would point this test at the runner's real profile. `CUDAMGR_HOME` is the
            // documented seam and works on all three platforms.
            .env("CUDAMGR_HOME", self.root())
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env_remove("CUDAMGR_JSON")
            .output()
            .expect("run cudamgr")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn data(output: &Output) -> serde_json::Value {
    let text = String::from_utf8_lossy(&output.stdout);
    let document: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("not one document ({e}): {text}"));
    assert_eq!(document["ok"], true, "gc reports, it does not fail: {text}");
    document["data"].clone()
}

#[test]
fn a_bare_gc_reports_and_removes_nothing() {
    let sandbox = Sandbox::new("report");
    let kept = sandbox.tree("12.6.3", 0);
    sandbox.register("12.6.3", &kept);
    let orphan = sandbox.tree("13.5.1", 4096);
    sandbox.partial("cuda_cudart.tar.xz.part", 2048);

    let document = data(&sandbox.run(&["gc", "--json"]));
    assert_eq!(document["removed"], false);
    assert_eq!(document["dry_run"], true);
    assert_eq!(document["orphans"].as_array().map(Vec::len), Some(1));
    assert_eq!(document["partials"].as_array().map(Vec::len), Some(1));
    assert_eq!(document["reclaimed_bytes"], 0, "nothing was reclaimed yet");

    // Still on disk, both of them: reporting is not removing.
    assert!(orphan.is_dir(), "the report must not delete");
    assert!(sandbox
        .root()
        .join("downloads/cuda_cudart.tar.xz.part")
        .is_file());
}

#[test]
fn yes_removes_the_orphans_and_keeps_the_registered_tree() {
    let sandbox = Sandbox::new("remove");
    let kept = sandbox.tree("12.6.3", 0);
    sandbox.register("12.6.3", &kept);
    let orphan = sandbox.tree("13.5.1", 4096);
    sandbox.partial("cuda_cudart.tar.xz.part", 2048);

    // `--yes` removes the trees and leaves the partial download, because that file is
    // where a resume continues. Deleting gigabytes that the downloader would have used is
    // the one thing this command should not do by default.
    let document = data(&sandbox.run(&["gc", "--yes", "--json"]));
    assert_eq!(document["removed"], true);
    assert_eq!(document["reclaimed_bytes"], 4096);
    assert_eq!(document["partials_kept"], true, "{document}");

    assert!(!orphan.exists(), "an unregistered tree is reclaimed");
    assert!(
        sandbox
            .root()
            .join("downloads/cuda_cudart.tar.xz.part")
            .is_file(),
        "a partial download survives --yes: it is what a resume continues from"
    );

    // And the second step removes it, on request.
    let document = data(&sandbox.run(&["gc", "--yes", "--include-partials", "--json"]));
    assert_eq!(document["reclaimed_bytes"], 2048, "{document}");
    assert_eq!(document["partials_kept"], false, "{document}");
    assert!(
        !sandbox
            .root()
            .join("downloads/cuda_cudart.tar.xz.part")
            .exists(),
        "the partial is removed when it is named"
    );
    assert!(
        kept.join("bin/nvcc").is_file(),
        "a registered tree is not gc's to delete"
    );
}

#[test]
fn dry_run_wins_over_yes() {
    let sandbox = Sandbox::new("dry");
    let orphan = sandbox.tree("13.5.1", 1024);

    // The pair is contradictory, and the safe reading is the one that does nothing.
    let document = data(&sandbox.run(&["gc", "--dry-run", "--yes", "--json"]));
    assert_eq!(document["removed"], false);
    assert_eq!(document["reclaimed_bytes"], 0);
    assert!(orphan.is_dir(), "--dry-run must win: {document}");
}

#[test]
fn a_second_run_finds_nothing() {
    let sandbox = Sandbox::new("idempotent");
    let kept = sandbox.tree("12.6.3", 0);
    sandbox.register("12.6.3", &kept);
    sandbox.tree("13.5.1", 16);

    data(&sandbox.run(&["gc", "--yes", "--json"]));
    let document = data(&sandbox.run(&["gc", "--yes", "--json"]));
    assert_eq!(document["orphans"].as_array().map(Vec::len), Some(0));
    assert_eq!(document["partials"].as_array().map(Vec::len), Some(0));
    assert_eq!(document["reclaimed_bytes"], 0);
}

/// A tree an install is writing right now must survive, because a registry entry is only
/// written at the end: an in-flight install and a tree left behind by a killed one look
/// identical on disk, and the lock is the only thing that separates them.
#[test]
fn a_locked_tree_is_skipped_and_named() {
    let sandbox = Sandbox::new("locked");
    let kept = sandbox.tree("12.6.3", 0);
    sandbox.register("12.6.3", &kept);
    let busy = sandbox.tree("13.5.1", 4096);

    // Held for the whole run, the way an install holds it while extracting.
    let lock = cudamgr::install::lock::InstallLock::try_acquire(&busy)
        .expect("lock attempt")
        .expect("nobody else holds a fresh tree");

    let document = data(&sandbox.run(&["gc", "--yes", "--json"]));
    assert_eq!(
        document["skipped_in_use"].as_array().map(Vec::len),
        Some(1),
        "{document}"
    );
    assert!(
        busy.is_dir(),
        "a locked tree must not be deleted: {document}"
    );
    drop(lock);

    // Once released, the same tree is an ordinary orphan again.
    let document = data(&sandbox.run(&["gc", "--yes", "--json"]));
    assert_eq!(document["reclaimed_bytes"], 4096, "{document}");
    assert!(!busy.exists());
}

#[test]
fn a_partial_download_one_directory_down_is_still_found() {
    let sandbox = Sandbox::new("nested");
    // `download` writes `downloads/<full version>/<file>.part`. Until 0.22.0 the
    // collector listed only the top of `downloads`, saw a directory, and reported
    // "nothing to reclaim" over hundreds of megabytes.
    let version_dir = sandbox.root().join("downloads/11.8.0");
    std::fs::create_dir_all(&version_dir).expect("version dir");
    let part = version_dir.join("libcublas-linux-x86_64-11.11.3.6-archive.tar.xz.part");
    std::fs::write(&part, vec![0u8; 4096]).expect("part");

    let document = data(&sandbox.run(&["gc", "--json"]));
    assert_eq!(document["partials"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        document["partials"][0]["version"],
        "11.8.0/libcublas-linux-x86_64-11.11.3.6-archive.tar.xz.part",
        "the label says where inside the download tree it is"
    );
    assert!(part.is_file(), "reporting is not removing");

    let document = data(&sandbox.run(&["gc", "--yes", "--json"]));
    assert_eq!(
        document["reclaimed_bytes"], 0,
        "nothing was removed: {document}"
    );
    assert_eq!(document["partials_kept"], true, "{document}");
    assert!(part.is_file(), "a resumable partial is kept by default");

    let document = data(&sandbox.run(&["gc", "--yes", "--include-partials", "--json"]));
    assert_eq!(document["reclaimed_bytes"], 4096);
    assert!(
        !part.exists(),
        "the nested partial is reclaimed when it is asked for"
    );
    assert!(
        !version_dir.exists(),
        "and the empty version directory goes with it"
    );
    assert!(
        sandbox.root().join("downloads").is_dir(),
        "the download root itself stays: gc does not delete the place it looked in"
    );
}

#[test]
fn a_completed_download_is_not_a_partial_and_survives() {
    let sandbox = Sandbox::new("complete");
    let version_dir = sandbox.root().join("downloads/11.8.0");
    std::fs::create_dir_all(&version_dir).expect("version dir");
    let complete = version_dir.join("cuda_cudart-linux-x86_64-12.6.85-archive.tar.xz");
    std::fs::write(&complete, vec![0u8; 8192]).expect("archive");

    let document = data(&sandbox.run(&["gc", "--yes", "--json"]));
    assert_eq!(document["partials"].as_array().map(Vec::len), Some(0));
    assert_eq!(document["reclaimed_bytes"], 0);
    assert!(
        complete.is_file(),
        "a finished archive is the user's, not gc's"
    );
}

#[cfg(unix)]
#[test]
fn a_symlinked_partial_pointing_outside_is_ignored() {
    let sandbox = Sandbox::new("symlink");
    let outside = sandbox.home.join("outside.part");
    std::fs::write(&outside, vec![0u8; 1024]).expect("outside");
    std::os::unix::fs::symlink(&outside, sandbox.root().join("downloads/linked.part"))
        .expect("symlink");

    let document = data(&sandbox.run(&["gc", "--yes", "--json"]));
    assert_eq!(document["partials"].as_array().map(Vec::len), Some(0));
    assert!(
        outside.is_file(),
        "a link is not a partial, and following it would delete a file outside the tree"
    );
}
