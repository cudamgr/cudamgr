//! `verify --all` answers "is every toolkit on this machine still good" in one run.
//!
//! After a driver update, or when someone inherits a workstation, the question is not
//! about one version. Running `verify` three times and reading three screens is how that
//! question went unanswered, and the exit code told the story of whichever invocation
//! came last.
//!
//! These tests own a registry of fake toolkits, so both branches of the summary are
//! exercised without a toolkit, a compiler or a GPU.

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
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("cudamgr-all-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).expect("home");
        let sandbox = Self {
            root,
            entries: Vec::new(),
        };
        sandbox.write_registry();
        sandbox
    }

    /// Add a toolkit tree whose `nvcc` lists `list`, and register it.
    fn toolkit(&mut self, version: &str, list: &[&str]) {
        let tree = self.root.join("home/versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::create_dir_all(tree.join("lib64")).expect("lib64");
        std::fs::write(tree.join("include/cuda_runtime.h"), "// header").expect("header");
        std::fs::write(tree.join("lib64/libcudart.so"), "// runtime").expect("runtime");

        let mut nvcc = String::from(
            "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release 12.6, V12.6.85' ;;\n  --list-gpu-arch)\n",
        );
        for arch in list {
            nvcc.push_str(&format!("    echo '{arch}'\n"));
        }
        nvcc.push_str("    ;;\n  *) out=\"\"; prev=\"\"; for a in \"$@\"; do if [ \"$prev\" = \"-o\" ]; then out=\"$a\"; fi; prev=\"$a\"; done; printf 'binary' > \"$out\" ;;\nesac\n");
        write_executable(&tree.join("bin/nvcc"), &nvcc);

        self.entries.push(format!(
            r#"{{"version":"{version}","install_path":"{}","is_active":false,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}}"#,
            tree.display()
        ));
        self.write_registry();
    }

    fn write_registry(&self) {
        let body = format!(
            r#"{{"versions":[{}],"active_version":null}}"#,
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
            // An empty PATH keeps this host's real nvidia-smi out of the picture, so the
            // target is whatever `--arch` says and nothing else.
            .env("PATH", "")
            .env_remove("CUDAMGR_JSON")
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

/// Every toolkit passes, so one line each and a clean exit.
#[test]
fn a_healthy_machine_is_one_line_per_toolkit() {
    let mut sandbox = Sandbox::new("healthy");
    sandbox.toolkit("13.5.1", &["compute_75", "compute_120"]);
    sandbox.toolkit("11.8.0", &["compute_75", "compute_90"]);

    let (stdout, stderr, ok) = sandbox.run(&["verify", "--all", "--arch", "sm_75"]);

    assert!(ok, "both toolkits list sm_75: {stdout}{stderr}");
    assert!(stdout.contains("13.5.1"), "{stdout}");
    assert!(stdout.contains("11.8.0"), "{stdout}");
    assert!(
        stdout.contains("All 2 installed toolkits pass verification"),
        "{stdout}"
    );
    assert!(!stdout.contains("FAIL"), "nothing failed: {stdout}");
}

/// One toolkit cannot build for the card, so the run fails and names the version.
#[test]
fn one_bad_toolkit_fails_the_whole_run() {
    let mut sandbox = Sandbox::new("mixed");
    sandbox.toolkit("13.5.1", &["compute_75", "compute_120"]);
    sandbox.toolkit("11.8.0", &["compute_90"]);

    let (stdout, stderr, ok) = sandbox.run(&["verify", "--all", "--arch", "sm_75"]);

    assert!(!ok, "11.8.0 cannot build for sm_75: {stdout}");
    assert!(
        stdout.contains("FAIL") && stdout.contains("11.8.0"),
        "the line has to name the failing version: {stdout}"
    );
    assert!(
        stdout.contains("compute_90"),
        "the line has to say what the toolkit tops out at: {stdout}"
    );
    assert!(
        stderr.contains("1 of 2 toolkits did not pass verification: 11.8.0"),
        "the error names the count and the version: {stderr}"
    );
}

/// The document a CI job reads: one summary for the run, then one report per toolkit in
/// the same shape `verify <version> --json` uses.
#[test]
fn the_json_document_carries_the_summary_and_every_report() {
    let mut sandbox = Sandbox::new("json");
    sandbox.toolkit("13.5.1", &["compute_75", "compute_120"]);
    sandbox.toolkit("11.8.0", &["compute_90"]);

    let (stdout, stderr, ok) = sandbox.run(&["verify", "--all", "--arch", "sm_75", "--json"]);
    assert!(!ok, "the exit code follows the verdict: {stdout}{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout is one document ({e}): {stdout}"));
    let data = &value["data"];
    assert_eq!(data["ok"], false, "{stdout}");
    assert_eq!(data["count"], 2, "{stdout}");
    assert_eq!(data["failed"], serde_json::json!(["11.8.0"]), "{stdout}");

    let toolkits = data["toolkits"].as_array().expect("an array");
    assert_eq!(toolkits.len(), 2, "{stdout}");
    // Newest first, the order `list` uses.
    assert_eq!(toolkits[0]["version"], "13.5.1", "{stdout}");
    assert_eq!(toolkits[0]["ok"], true, "{stdout}");
    assert_eq!(toolkits[1]["version"], "11.8.0", "{stdout}");
    assert_eq!(toolkits[1]["ok"], false, "{stdout}");
    let arch = toolkits[1]["checks"]
        .as_array()
        .and_then(|checks| checks.iter().find(|check| check["name"] == "arch"))
        .expect("the arch check is in the report");
    assert_eq!(arch["ok"], false, "{stdout}");
}

/// No toolkits is not a pass: "nothing to check" and "everything is fine" are different
/// answers, and a script that cannot tell them apart will report health it never checked.
#[test]
fn an_empty_registry_is_refused_rather_than_passed() {
    let sandbox = Sandbox::new("empty");

    let (stdout, stderr, ok) = sandbox.run(&["verify", "--all"]);

    assert!(!ok, "nothing installed is not a pass: {stdout}{stderr}");
    assert!(
        stderr.contains("No CUDA versions are installed"),
        "the error has to say why: {stderr}"
    );
}
