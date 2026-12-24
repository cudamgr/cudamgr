//! The archive of the toolkit in use, and the one command that would remove it.
//!
//! `gc --include-archives --yes` takes the archives of installs this machine already
//! finished, because a tree is the thing that matters and the download beside it is
//! redundant. The exception is the toolkit the reader is using right now: when that tree
//! breaks, `install <version> --force` rebuilds it from this archive without a network, and
//! a laptop with no connection has no other way back. The archive stays, the run says why,
//! and every other tree's archive is still taken.

use std::path::PathBuf;
use std::process::Command;

struct Sandbox {
    root: PathBuf,
    /// The selection, held here so building the second tree cannot clear the first one's.
    active: Option<String>,
}

impl Sandbox {
    /// One root per test: both tests in this file run on two threads and both delete their
    /// root when they finish, so a shared one takes the other test's archives with it.
    fn new(tag: &str) -> Self {
        let mut root = std::env::temp_dir();
        root.push(format!("cudamgr-gc-archive-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("root");
        Self { root, active: None }
    }

    /// A finished tree with its marker, an archive under `downloads/<version>/`, and a
    /// registry entry saying whether it is the selected one.
    fn toolkit(&mut self, version: &str, selected: bool) {
        let tree = self.root.join("versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::write(tree.join("bin/nvcc"), "// compiler").expect("nvcc");
        let marker = serde_json::json!({
            "schema": 1,
            "version": version,
            "profile": "toolkit",
            "artifacts": 3,
            "installed_at": "2026-01-01T00:00:00Z"
        });
        std::fs::write(tree.join(".cudamgr-toolkit.json"), marker.to_string()).expect("marker");

        let downloads = self.root.join("downloads").join(version);
        std::fs::create_dir_all(&downloads).expect("downloads");
        std::fs::write(
            downloads.join(format!("cuda_{version}.tar.gz")),
            vec![7u8; 4096],
        )
        .expect("archive");

        if selected {
            self.active = Some(version.to_string());
        }
        let mut entries = self.entries();
        entries.push(serde_json::json!({
            "version": version,
            "install_path": tree.to_string_lossy(),
            "is_active": self.active.as_deref() == Some(version),
            "install_date": "2026-01-01T00:00:00Z",
            "size_bytes": 1
        }));
        let active = self.active.clone();
        self.write_registry(&entries, active);
    }

    fn entries(&self) -> Vec<serde_json::Value> {
        let path = self.root.join("registry.json");
        let Ok(text) = std::fs::read_to_string(path) else {
            return Vec::new();
        };
        let value: serde_json::Value = serde_json::from_str(&text).expect("registry");
        value["versions"].as_array().cloned().unwrap_or_default()
    }

    fn write_registry(&self, entries: &[serde_json::Value], active: Option<String>) {
        let body = serde_json::json!({
            "versions": entries,
            "active_version": active
        });
        std::fs::write(self.root.join("registry.json"), body.to_string()).expect("registry");
    }

    fn archive(&self, version: &str) -> PathBuf {
        self.root
            .join("downloads")
            .join(version)
            .join(format!("cuda_{version}.tar.gz"))
    }

    fn run(&self, args: &[&str]) -> (String, String, bool) {
        let out = Command::new(env!("CARGO_BIN_EXE_cudamgr"))
            .args(args)
            .env("CUDAMGR_HOME", &self.root)
            .env("HOME", &self.root)
            .env("USERPROFILE", &self.root)
            .env("XDG_DATA_HOME", self.root.join("data"))
            .env_remove("CUDAMGR_JSON")
            .env_remove("CUDA_HOME")
            .env_remove("CUDA_PATH")
            .output()
            .expect("cudamgr runs");
        (
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
            out.status.success(),
        )
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn gc_keeps_the_archive_of_the_toolkit_in_use() {
    let mut sandbox = Sandbox::new("json");

    sandbox.toolkit("12.8.0", true);
    sandbox.toolkit("11.8.0", false);

    // `doctor` sums the same walk, so the two commands have to agree about this machine
    // before anything is removed: one reclaimable archive, not two.
    let (doctor, doctor_err, _) = sandbox.run(&["doctor", "--json"]);
    let doctor: serde_json::Value = serde_json::from_str(&doctor)
        .unwrap_or_else(|e| panic!("one document ({e}): {doctor}{doctor_err}"));
    assert_eq!(
        doctor["data"]["reclaimable_archives_bytes"], 4096,
        "the kept archive is not counted as reclaimable: {doctor}"
    );

    let (stdout, stderr, _) = sandbox.run(&["gc", "--include-archives", "--yes", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("one document ({e}): {stdout}{stderr}"));
    let data = &value["data"];

    assert!(
        sandbox.archive("12.8.0").exists(),
        "the selected tree's way back is still on disk: {stdout}"
    );
    assert!(
        !sandbox.archive("11.8.0").exists(),
        "and the tree nobody is using gave its archive up: {stdout}"
    );

    assert_eq!(
        doctor["data"]["kept_archive_version"], "12.8.0",
        "and the document says which archive it kept: {doctor}"
    );
    assert_eq!(
        doctor["data"]["kept_archive_bytes"], 4096,
        "with its size, so the total is explainable: {doctor}"
    );

    let kept = data["archives_kept"]
        .as_array()
        .expect("the list of archives that stayed");
    let selected = kept
        .iter()
        .find(|entry| entry["version"] == "12.8.0")
        .unwrap_or_else(|| panic!("the kept archive is named: {stdout}"));
    assert!(
        selected["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("selected"),
        "and the reason says why: {stdout}"
    );

    let removed: Vec<&serde_json::Value> = data["archives"]
        .as_array()
        .expect("the list of archives taken")
        .iter()
        .collect();
    assert_eq!(removed.len(), 1, "one archive was taken: {stdout}");
    assert_eq!(removed[0]["version"], "11.8.0", "{stdout}");
}

#[test]
fn the_sentence_names_the_kept_archive_in_the_text_view() {
    let mut sandbox = Sandbox::new("text");

    sandbox.toolkit("12.8.0", true);
    sandbox.toolkit("11.8.0", false);

    // `doctor` says why the total leaves it out, in the same run the reader compares with
    // `gc`: a smaller number with no explanation reads like a file that was missed.
    let (prose, prose_err, _) = sandbox.run(&["doctor"]);
    assert!(
        prose.contains("archive of 12.8.0 is kept") && prose.contains("instead of the network"),
        "the doctor sentence explains the kept archive: {prose}{prose_err}"
    );

    let (stdout, stderr, _) = sandbox.run(&["gc", "--include-archives", "--yes"]);
    assert!(
        stdout.contains("12.8.0") && stdout.contains("selected"),
        "the text view names the archive it kept and why: {stdout}{stderr}"
    );
    assert!(sandbox.archive("12.8.0").exists(), "{stdout}");
    assert!(!sandbox.archive("11.8.0").exists(), "{stdout}");
}
