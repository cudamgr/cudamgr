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
        self.run_with(args, &[])
    }

    fn run_with(&self, args: &[&str], env: &[(&str, &std::ffi::OsStr)]) -> (String, String, bool) {
        let mut command = cudamgr();
        command.args(args);
        for (key, value) in env {
            command.env(key, value);
        }
        let out = command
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

/// A machine with a distro toolkit next to the one cudamgr installed.
///
/// The run covers the registry, so `/opt/cuda` is not checked. Leaving it out of the answer
/// reads as "checked and fine", which is the worst possible summary of a toolkit nobody
/// looked at, so it is named as skipped with the reason and the command that does answer
/// for it.
#[test]
fn a_toolkit_outside_the_registry_is_named_as_skipped() {
    let mut sandbox = Sandbox::new("skipped");
    sandbox.toolkit("11.8.0", &["compute_75", "compute_90"]);

    // A distro-shaped tree that detection finds through `CUDA_HOME`. Its version comes
    // from its own nvcc, which is the only thing `detect_from_path` trusts.
    let system = sandbox.root.join("system/13.5");
    std::fs::create_dir_all(system.join("bin")).expect("bin");
    std::fs::create_dir_all(system.join("include")).expect("include");
    std::fs::create_dir_all(system.join("lib64")).expect("lib64");
    std::fs::write(system.join("include/cuda.h"), "// header").expect("header");
    std::fs::write(system.join("lib64/libcudart.so"), "// runtime").expect("runtime");
    write_executable(
        &system.join("bin/nvcc"),
        "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release 13.5, V13.5.67' ;;\n  --list-gpu-arch) echo 'compute_75' ;;\nesac\n",
    );

    let (stdout, stderr, ok) = sandbox.run_with(
        &["verify", "--all", "--arch", "sm_75", "--json"],
        &[("CUDA_HOME", system.as_os_str())],
    );
    assert!(ok, "{stdout}{stderr}");
    let value: serde_json::Value =
        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("one document ({e}): {stdout}"));
    let data = &value["data"];

    assert_eq!(data["count"], 1, "only the registry is checked: {stdout}");
    let skipped = data["skipped"].as_array().expect("an array");
    let ours = skipped
        .iter()
        .find(|entry| entry["path"].as_str().unwrap_or_default() == system.display().to_string())
        .unwrap_or_else(|| panic!("the distro toolkit has to be listed: {stdout}"));
    assert_eq!(ours["version"], "13.5", "{stdout}");
    assert!(
        ours["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("not installed by cudamgr"),
        "the reason is the point of the field: {stdout}"
    );
    assert!(
        ours["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("cudamgr doctor"),
        "and it has to say where the answer lives: {stdout}"
    );

    // The prose says the same, because both views come from one run.
    let (prose, _, ok) = sandbox.run_with(
        &["verify", "--all", "--arch", "sm_75"],
        &[("CUDA_HOME", system.as_os_str())],
    );
    assert!(ok, "{prose}");
    assert!(prose.contains("skipped"), "{prose}");
    assert!(prose.contains("13.5"), "{prose}");
    assert!(
        !prose.contains("13.5       ok"),
        "a toolkit nobody checked is not an ok line: {prose}"
    );
}

/// An empty registry with a distro toolkit on the machine: the error has to say what is
/// there, because "nothing installed" is the wrong sentence about a machine with CUDA on it.
#[test]
fn an_empty_registry_names_the_toolkit_it_cannot_check() {
    let sandbox = Sandbox::new("empty-system");
    let system = sandbox.root.join("system/12.6");
    std::fs::create_dir_all(system.join("bin")).expect("bin");
    std::fs::create_dir_all(system.join("include")).expect("include");
    std::fs::create_dir_all(system.join("lib64")).expect("lib64");
    std::fs::write(system.join("include/cuda.h"), "// header").expect("header");
    std::fs::write(system.join("lib64/libcudart.so"), "// runtime").expect("runtime");
    write_executable(
        &system.join("bin/nvcc"),
        "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release 12.6, V12.6.85' ;;\nesac\n",
    );

    let (stdout, stderr, ok) =
        sandbox.run_with(&["verify", "--all"], &[("CUDA_HOME", system.as_os_str())]);

    assert!(!ok, "nothing registered is not a pass: {stdout}{stderr}");
    assert!(
        stderr.contains("No CUDA versions are installed by cudamgr"),
        "the error has to say whose registry is empty: {stderr}"
    );
    assert!(
        stderr.contains("12.6") && stderr.contains("cudamgr doctor"),
        "and name what it found, with the command that answers for it: {stderr}"
    );
}
