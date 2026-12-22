//! A registry entry is a claim, and the disk can disagree with it.
//!
//! Delete a toolkit tree without telling the registry (`rm -rf ~/.cudamgr/versions/12.6`)
//! and four commands used to hand that claim straight to a shell. `env` exported
//! `CUDA_HOME` to a directory that was gone and exited **0**; the shell hook runs
//! `env` on every `cd`, so the next `nvcc` failed with an error that named no cause,
//! or found this machine's `/opt/cuda` first and compiled against headers nobody
//! chose. `pin` wrote the version into `.cuda-version`, poisoning every `cd` into
//! the tree. `use` warned and then printed a checkmark. `current` called it active.
//!
//! `list` was the only command that told the truth (`[no nvcc - reinstall with
//! --force]`), which is how the gap was found.
//!
//! These tests run the real binary against a registry they own, and they check the
//! *output* of `env` as well as its exit code: the hook evaluates stdout, so an
//! error message on stdout would be executed as shell code.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("cudamgr-ghost-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).expect("home");
        std::fs::create_dir_all(root.join("data")).expect("data");
        Self { root }
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    fn versions(&self) -> PathBuf {
        self.home().join("versions")
    }

    /// A registry naming one version at `install_path`, active.
    fn registry_naming(&self, version: &str, install_path: &Path) -> String {
        let body = format!(
            r#"{{"versions":[{{"version":"{version}","install_path":"{}","is_active":true,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}}],"active_version":"{version}"}}"#,
            install_path.display()
        );
        std::fs::write(self.home().join("registry.json"), &body).expect("registry");
        body
    }

    fn run(&self, args: &[&str]) -> Output {
        cudamgr()
            .args(args)
            // CUDAMGR_HOME decides where the registry and tree live; HOME and
            // XDG_DATA_HOME keep the probe from seeing this machine's own toolkits.
            .env("CUDAMGR_HOME", self.home())
            .env("HOME", self.root.join("home"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            .env_remove("CUDAMGR_JSON")
            .env_remove("CUDA_HOME")
            .env_remove("CUDA_PATH")
            .current_dir(&self.root)
            .output()
            .expect("run cudamgr")
    }

    fn run_in(&self, dir: &Path, args: &[&str]) -> Output {
        let mut command = cudamgr();
        command
            .args(args)
            .env("CUDAMGR_HOME", self.home())
            .env("HOME", self.root.join("home"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            .env_remove("CUDAMGR_JSON")
            .current_dir(dir);
        command.output().expect("run cudamgr")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

/// `env` must fail and print nothing a shell could evaluate.
#[test]
fn env_refuses_a_toolkit_that_is_not_on_disk() {
    let sandbox = Sandbox::new("env");
    let missing = sandbox.versions().join("12.6.3");
    sandbox.registry_naming("12.6.3", &missing);

    let output = sandbox.run(&["env"]);

    assert!(
        !output.status.success(),
        "activating a directory that is not there is not a success: {}",
        stdout_of(&output)
    );
    assert!(
        stdout_of(&output).is_empty(),
        "stdout is evaluated by the hook, so it must be empty: {:?}",
        stdout_of(&output)
    );
    let err = stderr_of(&output);
    assert!(err.contains("12.6.3"), "names the version: {err}");
    assert!(
        err.contains(&missing.display().to_string()),
        "names the path that is gone: {err}"
    );
    assert!(
        err.contains("cudamgr install 12.6.3 --force"),
        "offers the repair: {err}"
    );
    assert!(
        err.contains("cudamgr uninstall 12.6.3"),
        "offers the way out: {err}"
    );
    assert!(
        err.contains("not activated"),
        "says what did not happen: {err}"
    );
}

/// The hook's own shell code, evaluated, must leave the environment alone.
#[test]
fn the_hook_cannot_activate_a_missing_tree() {
    let sandbox = Sandbox::new("hook");
    sandbox.registry_naming("12.6.3", &sandbox.versions().join("12.6.3"));

    let script = format!(
        r#"eval "$({} env --shell bash 2>/dev/null)"; printf '%s' "${{CUDA_HOME:-<unset>}}""#,
        env!("CARGO_BIN_EXE_cudamgr")
    );
    let output = Command::new("bash")
        .arg("--noprofile")
        .arg("--norc")
        .arg("-c")
        .arg(&script)
        .env("CUDAMGR_HOME", sandbox.home())
        .env("HOME", sandbox.root.join("home"))
        .env("XDG_DATA_HOME", sandbox.root.join("data"))
        .env_remove("CUDA_HOME")
        .current_dir(&sandbox.root)
        .output()
        .expect("run bash");

    assert_eq!(
        stdout_of(&output),
        "<unset>",
        "the hook set CUDA_HOME from an error path: {}",
        stderr_of(&output)
    );
}

#[test]
fn pin_refuses_and_writes_no_version_file() {
    let sandbox = Sandbox::new("pin");
    sandbox.registry_naming("12.6.3", &sandbox.versions().join("12.6.3"));
    let project = sandbox.root.join("project");
    std::fs::create_dir_all(&project).expect("project");

    let output = sandbox.run_in(&project, &["pin", "12.6.3"]);

    assert!(!output.status.success(), "{}", stdout_of(&output));
    assert!(
        !project.join(".cuda-version").exists(),
        "a pin to a missing tree breaks every cd into this directory"
    );
    assert!(
        stderr_of(&output).contains("not on disk"),
        "{}",
        stderr_of(&output)
    );
}

#[test]
fn use_refuses_and_leaves_the_selection_alone() {
    let sandbox = Sandbox::new("use");
    let before = sandbox.registry_naming("12.6.3", &sandbox.versions().join("12.6.3"));

    let output = sandbox.run(&["use", "12.6.3"]);
    assert!(!output.status.success(), "{}", stdout_of(&output));

    let after = std::fs::read_to_string(sandbox.home().join("registry.json")).expect("registry");
    assert_eq!(
        after, before,
        "a refused selection rewrote the registry anyway: {after}"
    );
    assert!(
        !stdout_of(&output).contains("Active CUDA version is now"),
        "it must not announce a selection it refused: {}",
        stdout_of(&output)
    );
}

/// `current` may report the selection, but not without saying the tree is gone.
#[test]
fn current_says_the_tree_is_missing() {
    let sandbox = Sandbox::new("current");
    sandbox.registry_naming("12.6.3", &sandbox.versions().join("12.6.3"));

    let json = sandbox.run(&["current", "--json"]);
    assert!(json.status.success(), "{}", stderr_of(&json));
    let document: serde_json::Value =
        serde_json::from_str(&stdout_of(&json)).expect("one JSON document");
    assert_eq!(
        document["data"]["missing"], true,
        "the document has to say it: {document}"
    );

    let text = sandbox.run(&["current"]);
    let body = stdout_of(&text);
    assert!(body.contains("MISSING"), "{body}");
    assert!(body.contains("cudamgr install 12.6.3 --force"), "{body}");
}

/// The guard is about the directory, not about `nvcc`: a profile without the
/// compiler is a legitimate install and keeps working.
#[test]
fn a_real_tree_without_nvcc_still_activates() {
    let sandbox = Sandbox::new("partial");
    let partial = sandbox.versions().join("9.9.9");
    std::fs::create_dir_all(partial.join("bin")).expect("bin");
    std::fs::create_dir_all(partial.join("lib64")).expect("lib64");
    sandbox.registry_naming("9.9.9", &partial);

    let output = sandbox.run(&["env"]);
    assert!(
        output.status.success(),
        "a tree without a compiler is still a tree: {}",
        stderr_of(&output)
    );
    assert!(
        stdout_of(&output).contains(&partial.display().to_string()),
        "{}",
        stdout_of(&output)
    );

    let json = sandbox.run(&["current", "--json"]);
    let document: serde_json::Value =
        serde_json::from_str(&stdout_of(&json)).expect("one JSON document");
    assert_eq!(
        document["data"]["missing"], false,
        "present but incomplete is not missing: {document}"
    );
}

/// `doctor` used to call a machine with no selected toolkit "Compatible" and
/// recommend the one command that now refuses. Both halves of that are the bug.
#[test]
fn doctor_does_not_recommend_a_command_that_refuses() {
    let sandbox = Sandbox::new("doctor");
    sandbox.registry_naming("12.6.3", &sandbox.versions().join("12.6.3"));

    let output = sandbox.run(&["doctor"]);
    let text = format!("{}{}", stdout_of(&output), stderr_of(&output));

    assert!(
        text.contains("is not on disk"),
        "the selection is the problem and has to be named: {text}"
    );
    assert!(
        text.contains("cudamgr install 12.6.3 --force"),
        "and the repair: {text}"
    );
    assert!(
        !text.contains("Add `eval \"$(cudamgr env)\"`"),
        "the removed advice cannot work here, so it must not be printed: {text}"
    );
    assert!(
        text.contains("no PATH change that would help"),
        "say why the usual fix is wrong: {text}"
    );

    // The status promotion itself is unit-tested in commands.rs, because this
    // sandbox already carries a glibc warning: asserting the status here would
    // pass whether or not the selection counted, which is worth nothing.
    let json = sandbox.run(&["doctor", "--json"]);
    let document: serde_json::Value =
        serde_json::from_str(&stdout_of(&json)).expect("one JSON document");
    assert!(
        document["data"]["path_shadow"]["active_version"] == "12.6.3",
        "the document has to carry the selection the warning is about: {document}"
    );
}

/// The stale PATH entry is the trap: `rm -rf` the tree and the variable still
/// points at it, so membership answers "yes" for a directory that is not there.
#[test]
fn current_does_not_call_a_stale_path_entry_active() {
    let sandbox = Sandbox::new("stale-path");
    let missing = sandbox.versions().join("12.6.3");
    sandbox.registry_naming("12.6.3", &missing);

    let mut command = cudamgr();
    command
        .args(["current"])
        .env("CUDAMGR_HOME", sandbox.home())
        .env("HOME", sandbox.root.join("home"))
        .env("XDG_DATA_HOME", sandbox.root.join("data"))
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", missing.join("bin").display()),
        )
        .env_remove("CUDAMGR_JSON")
        .current_dir(&sandbox.root);
    let output = command.output().expect("run cudamgr");
    let text = stdout_of(&output);

    assert!(
        text.contains("nothing to activate: the selected tree is not on disk"),
        "the PATH answer for a deleted directory is not \"active\": {text}"
    );
    assert!(
        !text.contains("active in this shell"),
        "a stale entry is not an active toolkit: {text}"
    );
}
