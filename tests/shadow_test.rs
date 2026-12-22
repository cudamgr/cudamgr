//! `current` and `doctor` answer the question a shell answers: which `nvcc`
//! comes first in `PATH`.
//!
//! The failure this pins is the reason a version manager needs this check at
//! all. `cudamgr use 12.6` cannot change a shell whose `PATH` already has
//! another CUDA ahead of the selected one, so `nvcc` keeps reporting 13.0
//! while every cudamgr command says 12.6 is selected. The old answer,
//! "PATH: active in this shell", was a membership test: the selected directory
//! was in `PATH`, so it passed, and the compiler that actually ran was still
//! the wrong one.
//!
//! Unix only: the fixture needs an executable `nvcc` stand-in, and a shell
//! script is the only portable way to make one here.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

fn write_nvcc(dir: &Path, release: &str) {
    std::fs::create_dir_all(dir).expect("bin");
    let nvcc = dir.join("nvcc");
    std::fs::write(
        &nvcc,
        format!(
            "#!/bin/sh\necho 'nvcc: NVIDIA (R) Cuda compiler driver'\n\
             echo 'Cuda compilation tools, release {release}, V{release}.0'\n"
        ),
    )
    .expect("nvcc");
    std::fs::set_permissions(&nvcc, std::fs::Permissions::from_mode(0o755)).expect("chmod");
}

struct Sandbox {
    root: PathBuf,
    /// A stand-in for a system toolkit, first in `PATH` unless a test says
    /// otherwise.
    system_bin: PathBuf,
    /// The selected version's bin directory.
    selected_bin: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("cudamgr-shadow-it-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("versions")).expect("versions");
        std::fs::write(
            root.join("registry.json"),
            r#"{"versions":[],"active_version":null}"#,
        )
        .expect("registry");

        // A tree `adopt` accepts: an `nvcc` that answers, a header, a runtime.
        let tree = root.join("versions/12.6.3");
        write_nvcc(&tree.join("bin"), "12.6");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::create_dir_all(tree.join("lib64")).expect("lib64");
        std::fs::write(tree.join("include/cuda_runtime.h"), b"").expect("header");
        std::fs::write(tree.join("lib64/libcudart.so"), b"").expect("runtime");

        let system_bin = root.join("system/bin");
        write_nvcc(&system_bin, "13.0");

        let sandbox = Self {
            selected_bin: tree.join("bin"),
            root,
            system_bin,
        };
        for args in [["adopt", "12.6"], ["use", "12.6"]] {
            let output = sandbox.run(&args, &[]);
            assert!(
                output.status.success(),
                "setup {args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        sandbox
    }

    /// Run with `prepend` ahead of the inherited `PATH`, so the fixture stands
    /// in for a system toolkit without taking away the tools the binary needs.
    /// A stand-in runtime library directory, the way a system CUDA ships one.
    fn library_dir(&self, tag: &str, soname: &str) -> PathBuf {
        let dir = self.root.join(tag).join("lib64");
        std::fs::create_dir_all(&dir).expect("lib dir");
        std::fs::write(dir.join(soname), b"").expect("library");
        dir
    }

    /// Run with `LD_LIBRARY_PATH` set, which is where the loader looks first.
    fn run_with_load_path(&self, args: &[&str], entries: &[&Path]) -> Output {
        let inherited = std::env::var_os("LD_LIBRARY_PATH")
            .map(|value| std::env::split_paths(&value).collect::<Vec<_>>())
            .unwrap_or_default();
        let all: Vec<PathBuf> = entries
            .iter()
            .map(|entry| entry.to_path_buf())
            .chain(inherited)
            .collect();

        cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", &self.root)
            .env("LD_LIBRARY_PATH", std::env::join_paths(all).expect("join"))
            .env_remove("CUDAMGR_JSON")
            .output()
            .expect("run cudamgr")
    }

    fn run(&self, args: &[&str], prepend: &[&Path]) -> Output {
        let mut entries: Vec<PathBuf> = prepend.iter().map(|p| p.to_path_buf()).collect();
        if let Some(inherited) = std::env::var_os("PATH") {
            entries.extend(std::env::split_paths(&inherited));
        }
        let path = std::env::join_paths(entries).expect("join PATH");

        cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", &self.root)
            .env("PATH", path)
            .env_remove("CUDAMGR_JSON")
            .output()
            .expect("run cudamgr")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn document(output: &Output) -> serde_json::Value {
    let text = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("not one document ({e}): {text}"))
}

#[test]
fn a_system_nvcc_earlier_in_path_is_named_and_the_selected_one_is_not_called_active() {
    let sandbox = Sandbox::new("shadowed");
    let output = sandbox.run(&["current"], &[&sandbox.system_bin, &sandbox.selected_bin]);
    let text = String::from_utf8_lossy(&output.stdout);

    assert!(
        text.contains("instead of the selected 12.6.3"),
        "the warning must name both sides: {text}"
    );
    assert!(
        !text.contains("active in this shell"),
        "the selected version is in PATH and still loses, so it is not active: {text}"
    );
}

#[test]
fn the_document_says_which_nvcc_wins_and_whether_the_selection_is_even_in_path() {
    let sandbox = Sandbox::new("json");
    let output = sandbox.run(
        &["current", "--json"],
        &[&sandbox.system_bin, &sandbox.selected_bin],
    );
    let data = &document(&output)["data"];

    assert_eq!(data["active"], "12.6.3");
    // Membership: the selected bin is in PATH. That answer alone is why this
    // bug survived, so the document carries the ordering too.
    assert_eq!(data["on_path"], true);
    assert_eq!(data["path_shadow"]["active_on_path"], true);
    assert_eq!(
        data["path_shadow"]["resolved"],
        sandbox.system_bin.join("nvcc").display().to_string()
    );
    assert_eq!(data["path_shadow"]["resolved_version"], "13.0");
}

#[test]
fn our_own_directory_first_is_active_and_produces_no_warning() {
    let sandbox = Sandbox::new("insync");
    let output = sandbox.run(&["current"], &[&sandbox.selected_bin, &sandbox.system_bin]);
    let text = String::from_utf8_lossy(&output.stdout);

    assert!(text.contains("active in this shell"), "{text}");
    assert!(
        !text.contains("instead of the selected"),
        "nothing is wrong here, so there is nothing to warn about: {text}"
    );
}

#[test]
fn doctor_reports_the_same_resolution() {
    let sandbox = Sandbox::new("doctor");
    let output = sandbox.run(
        &["doctor", "--json"],
        &[&sandbox.system_bin, &sandbox.selected_bin],
    );
    let text = String::from_utf8_lossy(&output.stdout);
    let Ok(document) = serde_json::from_str::<serde_json::Value>(&text) else {
        // A machine with no GPU makes `doctor` exit non-zero, and a report it
        // cannot produce is not this test's subject.
        eprintln!("doctor produced no document: {text}");
        return;
    };

    assert_eq!(
        document["data"]["path_shadow"]["resolved"],
        sandbox.system_bin.join("nvcc").display().to_string()
    );
}

#[test]
fn use_warns_at_the_moment_of_selection_not_only_in_a_diagnostic() {
    let sandbox = Sandbox::new("use-warns");
    // Both directories in `PATH`, the system one first: the selection is
    // present and still loses, which is the case the warning exists for.
    let output = sandbox.run(
        &["use", "12.6"],
        &[&sandbox.system_bin, &sandbox.selected_bin],
    );
    let text = String::from_utf8_lossy(&output.stdout);

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        text.contains("instead of the selected 12.6.3"),
        "the person who just selected the version is the one who can fix it: {text}"
    );
}

#[test]
fn the_use_document_carries_the_same_shadow_as_current() {
    let sandbox = Sandbox::new("use-json");
    let output = sandbox.run(
        &["use", "12.6", "--json"],
        &[&sandbox.system_bin, &sandbox.selected_bin],
    );
    let data = &document(&output)["data"];

    assert_eq!(data["shell_changed"], false);
    assert_eq!(
        data["path_shadow"]["resolved"],
        sandbox.system_bin.join("nvcc").display().to_string()
    );
    assert_eq!(data["path_shadow"]["active_on_path"], true);
}

#[test]
fn doctor_names_the_runtime_library_the_loader_would_pick() {
    let sandbox = Sandbox::new("lib-shadowed");
    let system_lib = sandbox.library_dir("system", "libcudart.so.13");
    let selected_lib = sandbox.selected_bin.parent().expect("tree").join("lib64");

    // A system CUDA ahead of the selection, both present: the program compiles
    // with 12.6 and loads 13, the failure that prints neither version.
    let output = sandbox.run_with_load_path(&["doctor"], &[&system_lib, &selected_lib]);
    let text = String::from_utf8_lossy(&output.stdout);

    assert!(text.contains("Which libcudart loads"), "{text}");
    assert!(
        text.contains("instead of the 12.6.3 runtime"),
        "the warning names both sides: {text}"
    );
    assert!(text.contains("LD_LIBRARY_PATH"), "{text}");
}

#[test]
fn the_loader_verdict_travels_in_the_document() {
    let sandbox = Sandbox::new("lib-json");
    let system_lib = sandbox.library_dir("system", "libcudart.so.13");

    let output = sandbox.run_with_load_path(&["doctor", "--json"], &[&system_lib]);
    let text = String::from_utf8_lossy(&output.stdout);
    let Ok(document) = serde_json::from_str::<serde_json::Value>(&text) else {
        eprintln!("doctor produced no document: {text}");
        return;
    };
    let shadow = &document["data"]["lib_shadow"];

    assert_eq!(shadow["resolved_version"], "13");
    assert_eq!(shadow["active_version"], "12.6.3");
    assert_eq!(shadow["active_on_load_path"], false);
}

#[test]
fn a_selection_the_loader_reaches_first_says_nothing() {
    let sandbox = Sandbox::new("lib-insync");
    let system_lib = sandbox.library_dir("system", "libcudart.so.13");
    let selected_lib = sandbox.selected_bin.parent().expect("tree").join("lib64");

    let output = sandbox.run_with_load_path(&["doctor"], &[&selected_lib, &system_lib]);
    let text = String::from_utf8_lossy(&output.stdout);

    assert!(
        !text.contains("Which libcudart loads"),
        "an expected answer is not a warning: {text}"
    );
}
