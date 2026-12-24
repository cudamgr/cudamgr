//! `doctor` and `gc` must not print different totals for one machine.
//!
//! Since 0.66.0 `doctor` has a `Reclaimable:` line. It counted the install archives and said
//! nothing about the `.part` files beside them, which `gc` reports in the same run, so a
//! person comparing the two commands saw two numbers for one disk and no way to tell which
//! was the truth.
//!
//! The line now names both categories, with only the flags that apply, and the document
//! carries `reclaimable_archives_bytes` and `partial_downloads_bytes` separately because the
//! bytes are kept for different reasons.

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
            "cudamgr-doctor-reclaim-{}-{tag}",
            std::process::id()
        ));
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
        tree
    }

    fn register(&self, version: &str, tree: &Path) {
        std::fs::write(
            self.root().join("registry.json"),
            serde_json::to_string(&serde_json::json!({
                "versions": [{
                    "version": version,
                    "install_path": tree.display().to_string(),
                    "is_active": true,
                    "install_date": "2026-12-24T00:00:00Z",
                    "size_bytes": 1,
                }],
                "active_version": version,
            }))
            .expect("registry json"),
        )
        .expect("registry");
    }

    /// A second tree the registry knows about and nobody selected.
    ///
    /// The archive half of these tests needs one: a tree in use keeps its own archive, so a
    /// fixture with a single selected tree has no reclaimable archive at all.
    fn register_extra(&self, version: &str, tree: &Path) {
        let text = std::fs::read_to_string(self.root().join("registry.json")).expect("registry");
        let mut body: serde_json::Value = serde_json::from_str(&text).expect("registry json");
        let active = body["active_version"].clone();
        body["versions"]
            .as_array_mut()
            .expect("versions")
            .push(serde_json::json!({
                "version": version,
                "install_path": tree.display().to_string(),
                "is_active": false,
                "install_date": "2026-12-24T00:00:00Z",
                "size_bytes": 1,
            }));
        body["active_version"] = active;
        std::fs::write(
            self.root().join("registry.json"),
            serde_json::to_string(&body).expect("registry json"),
        )
        .expect("registry");
    }

    fn archive(&self, version: &str, name: &str, bytes: usize) {
        let path = self.root().join("downloads").join(version).join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("archive dir");
        std::fs::write(&path, vec![0u8; bytes]).expect("archive");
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

/// The document from a run, parsed from stdout only: the prose notes go to stderr even in
/// JSON mode, and the combined text is therefore not one JSON value.
fn json_of(output: &Output) -> serde_json::Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("{error}: {stdout}"))
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// One archive and one partial: the document names both, and the line names both flags.
#[test]
fn the_line_and_the_document_name_both_kinds_of_reclaimable_bytes() {
    let sandbox = Sandbox::new("both");
    let tree = sandbox.tree("12.6.3", 4096);
    sandbox.register("12.6.3", &tree);
    // The archive belongs to the tree nobody selected: the selected one keeps its own, so a
    // fixture with one tree would measure the new rule instead of the line under test.
    let spare = sandbox.tree("12.1.0", 2048);
    sandbox.register_extra("12.1.0", &spare);
    sandbox.archive("12.1.0", "cudart.tar.xz", 3 * 1024 * 1024);
    sandbox.archive("12.6.3", "cublas.tar.xz.part", 512 * 1024);

    let (_output, text) = sandbox.run(&["doctor"], false);
    // Not the exit code: `doctor` reports the machine's compatibility, and a CI runner with
    // no GPU exits non-zero while printing every line this test is about.
    assert!(
        text.contains("3.0 MB in install archives"),
        "the archives are named with their size: {text}"
    );
    assert!(
        text.contains("512.0 KB in partial downloads"),
        "and so are the partials, which the line used to ignore: {text}"
    );
    assert!(
        text.contains("--include-archives") && text.contains("--include-partials"),
        "with both flags, because both apply: {text}"
    );

    let (document, _) = sandbox.run(&["doctor", "--json"], true);
    let value = json_of(&document);
    let document = serde_json::to_string(&value).expect("reserialize");
    assert_eq!(
        value["data"]["reclaimable_archives_bytes"].as_u64(),
        Some(3 * 1024 * 1024),
        "{document}"
    );
    assert_eq!(
        value["data"]["partial_downloads_bytes"].as_u64(),
        Some(512 * 1024),
        "{document}"
    );
}

/// The totals `doctor` and `gc` report for the same downloads tree are the same numbers.
#[test]
fn doctor_and_gc_agree_about_the_same_bytes() {
    let sandbox = Sandbox::new("agree");
    let tree = sandbox.tree("12.6.3", 4096);
    sandbox.register("12.6.3", &tree);
    // Same reason as above: the archive a `gc` would take belongs to an unselected tree.
    let spare = sandbox.tree("12.1.0", 2048);
    sandbox.register_extra("12.1.0", &spare);
    sandbox.archive("12.1.0", "cudart.tar.xz", 2 * 1024 * 1024);
    sandbox.archive("12.6.3", "cublas.tar.xz.part", 256 * 1024);

    let (doctor_output, _) = sandbox.run(&["doctor", "--json"], true);
    let doctor = json_of(&doctor_output);
    let doctor_json = serde_json::to_string(&doctor).expect("reserialize");

    let (gc_output, _) = sandbox.run(&["gc", "--json"], true);
    let gc = json_of(&gc_output);
    let gc_json = serde_json::to_string(&gc).expect("reserialize");

    let gc_archives: u64 = gc["data"]["archives"]
        .as_array()
        .map(|items| items.iter().filter_map(|item| item["bytes"].as_u64()).sum())
        .unwrap_or(0);
    let gc_partials: u64 = gc["data"]["partials"]
        .as_array()
        .map(|items| items.iter().filter_map(|item| item["bytes"].as_u64()).sum())
        .unwrap_or(0);

    assert_eq!(
        doctor["data"]["reclaimable_archives_bytes"].as_u64(),
        Some(gc_archives),
        "one number for one set of archives: doctor {doctor_json} gc {gc_json}"
    );
    assert_eq!(
        doctor["data"]["partial_downloads_bytes"].as_u64(),
        Some(gc_partials),
        "and one number for the partials: doctor {doctor_json} gc {gc_json}"
    );
    assert!(
        gc_archives > 0 && gc_partials > 0,
        "the fixture has to exercise both lists: {gc_json}"
    );
}

/// A machine with only partials names only the partial flag.
#[test]
fn only_the_flag_that_applies_is_named() {
    let sandbox = Sandbox::new("partials-only");
    let tree = sandbox.tree("12.6.3", 4096);
    sandbox.register("12.6.3", &tree);
    sandbox.archive("12.6.3", "cublas.tar.xz.part", 128 * 1024);

    let (_output, text) = sandbox.run(&["doctor"], false);
    assert!(
        text.contains("in partial downloads"),
        "the partials are named: {text}"
    );
    assert!(
        text.contains("--include-partials"),
        "with the flag that takes them: {text}"
    );
    assert!(
        !text.contains("--include-archives"),
        "and not the flag for bytes that are not there: {text}"
    );
}
