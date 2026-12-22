//! `doctor` answers "can the toolkit I selected build for my card" before any compiler
//! runs, and when the answer is no it says what to do about it.
//!
//! The question used to be answerable only by compiling something and reading nvcc's
//! complaint, and on a host whose GCC is too new the complaint was about the compiler,
//! which sent people to fix the wrong thing. The answer here comes from two measured
//! facts: the card's compute capability from the driver, and the toolkit's own
//! `nvcc --list-gpu-arch`.
//!
//! The fixture is a Blackwell card with old and new toolkits installed, which is the shape
//! that shipped the bug: a new card, an old selection, and no compiler involved.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

struct Sandbox {
    root: PathBuf,
    entries: Vec<String>,
    active: Option<String>,
}

impl Sandbox {
    /// A machine whose driver reports `compute` for the card, with no toolkit installed
    /// yet.
    fn new(tag: &str, compute: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("cudamgr-doctor-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).expect("home");

        let bin = root.join("fakebin");
        std::fs::create_dir_all(&bin).expect("fakebin");
        write_executable(
            &bin.join("nvidia-smi"),
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n  --query-gpu=*) echo 'NVIDIA GeForce RTX 5090, 32768, 620.85.02, 00000000:01:00.0, {compute}' ;;\n  *) echo '| NVIDIA-SMI 620.85.02   KMD Version: 620.85.02   CUDA UMD Version: 13.5 |' ;;\nesac\n"
            ),
        );

        let sandbox = Self {
            root,
            entries: Vec::new(),
            active: None,
        };
        sandbox.write_registry();
        sandbox
    }

    /// Add a toolkit whose `nvcc` lists `list`, and make it the selected one.
    fn toolkit(&mut self, version: &str, list: &[&str]) {
        let tree = self.root.join("home/versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::create_dir_all(tree.join("lib64")).expect("lib64");
        std::fs::write(tree.join("include/cuda_runtime.h"), "// header").expect("header");
        std::fs::write(tree.join("lib64/libcudart.so"), "// runtime").expect("runtime");

        let mut nvcc = String::from(
            "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release 11.8, V11.8.89' ;;\n  --list-gpu-arch)\n",
        );
        for arch in list {
            nvcc.push_str(&format!("    echo '{arch}'\n"));
        }
        nvcc.push_str("    ;;\n  *) exit 0 ;;\nesac\n");
        write_executable(&tree.join("bin/nvcc"), &nvcc);

        self.entries.push(format!(
            r#"{{"version":"{version}","install_path":"{}","is_active":true,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}}"#,
            tree.display()
        ));
        self.active = Some(version.to_string());
        self.write_registry();
    }

    /// Leave every toolkit installed and none selected, the state after an install that
    /// did not ask to switch.
    fn select_nothing(&mut self) {
        self.entries = self
            .entries
            .iter()
            .map(|entry| entry.replace("\"is_active\":true", "\"is_active\":false"))
            .collect();
        self.active = None;
        self.write_registry();
    }

    fn write_registry(&self) {
        let active = self
            .active
            .as_ref()
            .map(|version| format!("\"{version}\""))
            .unwrap_or_else(|| "null".to_string());
        let body = format!(
            r#"{{"versions":[{}],"active_version":{active}}}"#,
            self.entries.join(",")
        );
        std::fs::write(self.root.join("home/registry.json"), body).expect("registry");
    }

    fn run(&self, args: &[&str]) -> (String, String, bool) {
        let out = cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", self.root.join("home"))
            .env("HOME", self.root.join("home"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            .env("PATH", self.root.join("fakebin"))
            .env_remove("CUDAMGR_JSON")
            .env_remove("CUDA_HOME")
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

fn write_executable(path: &Path, body: &str) {
    std::fs::write(path, body).expect("write");
    let mut perms = std::fs::metadata(path).expect("stat").permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms).expect("chmod");
}

/// A new card and an old toolkit, with nothing else on disk: the warning names the newest
/// architecture the toolkit knows and keeps people off the compiler.
#[test]
fn doctor_says_which_card_the_selected_toolkit_cannot_build_for() {
    let mut sandbox = Sandbox::new("blackwell", "12.0");
    sandbox.toolkit("11.8.0", &["compute_75", "compute_86", "compute_90"]);

    let (stdout, stderr, _) = sandbox.run(&["doctor"]);

    let text = format!("{stdout}{stderr}");
    assert!(
        text.contains("cannot build for this sm_120 card"),
        "doctor has to name the card and refuse it: {text}"
    );
    assert!(
        text.contains("compute_90"),
        "and say the newest architecture this toolkit knows: {text}"
    );
    assert!(
        text.contains("host compiler is not involved"),
        "and keep people off the compiler when nothing else is installed: {text}"
    );
}

/// The same machine with a newer toolkit already installed: the fix is one command, and
/// `doctor` names it instead of suggesting a download.
#[test]
fn doctor_names_the_installed_toolkit_that_can_build_for_the_card() {
    let mut sandbox = Sandbox::new("fixable", "12.0");
    sandbox.toolkit("13.5.1", &["compute_75", "compute_120", "compute_121"]);
    sandbox.toolkit("11.8.0", &["compute_75", "compute_86", "compute_90"]);

    let (stdout, stderr, _) = sandbox.run(&["doctor"]);

    let text = format!("{stdout}{stderr}");
    assert!(
        text.contains("13.5.1 is installed and can"),
        "the fix that is already on disk has to be named: {text}"
    );
    assert!(
        text.contains("cudamgr use 13.5.1"),
        "with the command that takes it: {text}"
    );
    assert!(
        !text.contains("host compiler is not involved"),
        "the compiler is not the story when the fix is one command: {text}"
    );
}

/// The same machine, an answer that passes, and the JSON carries the same facts.
#[test]
fn doctor_reports_the_comparison_in_json_too() {
    let mut sandbox = Sandbox::new("supported", "7.5");
    sandbox.toolkit("13.5.1", &["compute_75", "compute_120", "compute_121"]);

    let (stdout, stderr, _) = sandbox.run(&["doctor", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout is one document ({e}): {stdout}{stderr}"));
    let support = &value["data"]["toolkit_arch"];

    assert_eq!(support["toolkit"], "13.5.1", "{stdout}");
    assert_eq!(support["card"], "sm_75", "{stdout}");
    assert_eq!(support["newest"], "compute_121", "{stdout}");
    assert_eq!(support["card_supported"], true, "{stdout}");
    assert_eq!(support["count"], 3, "the list it consulted: {stdout}");
    assert!(
        support.get("suggestion").is_none(),
        "nothing to suggest when the selection works: {stdout}"
    );
}

/// And the suggestion is a field, not only a sentence, so a script can read it.
#[test]
fn the_suggestion_is_in_the_json_document() {
    let mut sandbox = Sandbox::new("json-fixable", "12.0");
    sandbox.toolkit("13.5.1", &["compute_75", "compute_120", "compute_121"]);
    sandbox.toolkit("11.8.0", &["compute_90"]);

    let (stdout, stderr, _) = sandbox.run(&["doctor", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout is one document ({e}): {stdout}{stderr}"));

    assert_eq!(
        value["data"]["toolkit_arch"]["card_supported"], false,
        "{stdout}"
    );
    assert_eq!(
        value["data"]["toolkit_arch"]["suggestion"], "13.5.1",
        "{stdout}"
    );
}

/// Nothing selected, two toolkits installed, a Blackwell card: the answer is the newest
/// toolkit that can build for it, plus the command that puts it to work.
#[test]
fn doctor_answers_with_nothing_selected() {
    let mut sandbox = Sandbox::new("unselected", "12.0");
    sandbox.toolkit("13.5.1", &["compute_75", "compute_120", "compute_121"]);
    sandbox.toolkit("11.8.0", &["compute_75", "compute_90"]);
    sandbox.select_nothing();

    let (stdout, stderr, _) = sandbox.run(&["doctor"]);

    let text = format!("{stdout}{stderr}");
    assert!(
        text.contains("13.5.1 ✅ can build for this sm_120 card"),
        "the candidate has to be named: {text}"
    );
    assert!(
        text.contains("nothing is selected") && text.contains("cudamgr use 13.5.1"),
        "and the command that selects it: {text}"
    );
    assert!(
        !text.contains("11.8.0 ⚠️"),
        "the toolkit that cannot do the job is not the headline: {text}"
    );
}

/// Nothing selected and nothing installed that can build for the card: the newest toolkit
/// is still named, with the reason, because a blank line would tell the reader nothing.
#[test]
fn doctor_says_so_when_no_installed_toolkit_fits() {
    let mut sandbox = Sandbox::new("unselected-none", "12.0");
    sandbox.toolkit("11.8.0", &["compute_75", "compute_90"]);
    sandbox.select_nothing();

    let (stdout, stderr, _) = sandbox.run(&["doctor"]);

    let text = format!("{stdout}{stderr}");
    assert!(
        text.contains("11.8.0 ⚠️") && text.contains("cannot build for this sm_120 card"),
        "the newest installed toolkit is the evidence: {text}"
    );
    assert!(
        text.contains("A newer CUDA is the fix"),
        "and that is the fix when nothing on disk can do it: {text}"
    );

    let (json, _, _) = sandbox.run(&["doctor", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&json).expect("one document");
    assert_eq!(value["data"]["toolkit_arch"]["selected"], false, "{json}");
    assert!(
        value["data"]["toolkit_arch"].get("suggestion").is_none(),
        "nothing to suggest: {json}"
    );
}
