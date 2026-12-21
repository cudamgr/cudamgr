//! Guards that all of CudaMgr's state lives in one directory, and that an upgrade
//! does not lose the list.
//!
//! The layout used to be three: toolkit trees under `$HOME/.cudamgr`, `registry.json`
//! under `dirs::data_local_dir()` (so `$XDG_DATA_HOME` on Linux), and the
//! compatibility cache hardcoded to `$HOME/.local/share/cudamgr`. A CI job that
//! isolated `HOME` therefore saw an empty `list`, and on macOS the cache sat under a
//! Linux path that no other part of the tool used.
//!
//! These tests run the binary, because the question is "what does the tool do with the
//! environment", not "what does a function return".
//!
//! The file is Unix only, deliberately. The old registry path is whatever
//! `dirs::data_local_dir()` returned, and on Windows that is a Win32 known folder that
//! no environment variable can redirect, so a test that seeds it would write to the
//! real profile of whoever runs the suite. The unit test in `version/registry.rs` pins
//! the new location on every platform instead.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

/// A path as a JSON string body. Backslashes are escaped because a Windows path in a
/// JSON file without escaping is not JSON, and the registry then fails to parse rather
/// than failing the assertion that was meant to catch something else.
fn json_escape(path: &Path) -> String {
    path.display().to_string().replace('\\', "\\\\")
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

/// A scratch directory that is never the real home, and its two companions: one for
/// `$XDG_DATA_HOME` (which must no longer matter) and one that pretends to be the old
/// registry location inside it.
struct Sandbox {
    home: PathBuf,
    xdg: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let base = std::env::temp_dir().join(format!("cudamgr-state-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let home = base.join("home");
        let xdg = base.join("xdg");
        std::fs::create_dir_all(&home).expect("home");
        std::fs::create_dir_all(&xdg).expect("xdg");
        Self { home, xdg }
    }

    /// A sandbox whose `HOME` points at a directory that was never created, which is
    /// what a fresh container or a mount that has not happened yet looks like. The
    /// `XDG_DATA_HOME` companion exists and holds a registry, because that is the file
    /// the old fallback used to find.
    fn unknown_home(tag: &str) -> Self {
        let base = std::env::temp_dir().join(format!("cudamgr-state-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let xdg = base.join("xdg");
        std::fs::create_dir_all(&xdg).expect("xdg");
        Self {
            home: base.join("home-that-does-not-exist"),
            xdg,
        }
    }

    /// `HOME` is what `dirs::home_dir()` reads on Unix; `USERPROFILE` is what it reads
    /// on Windows; `XDG_DATA_HOME` and `LOCALAPPDATA` are the two forms the old
    /// registry location took. All four are set so the test means the same on every
    /// platform.
    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = cudamgr();
        cmd.args(args)
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("XDG_DATA_HOME", &self.xdg)
            .env("LOCALAPPDATA", self.xdg.join("localappdata"))
            .env_remove("CUDAMGR_JSON");
        cmd
    }

    fn registry(&self) -> PathBuf {
        self.home.join(".cudamgr").join("registry.json")
    }

    fn legacy_registry(&self) -> PathBuf {
        // The old definition was `data_local_dir()/cudamgr/registry.json`, which on a
        // Unix host is `$XDG_DATA_HOME/cudamgr`.
        self.xdg.join("cudamgr").join("registry.json")
    }

    fn write_legacy_registry(&self, version: &str, install_path: &Path) {
        let path = self.legacy_registry();
        std::fs::create_dir_all(path.parent().expect("parent")).expect("legacy dir");
        let body = format!(
            r#"{{"versions":[{{"version":"{version}","install_path":"{}","is_active":false,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}}],"active_version":null}}"#,
            json_escape(install_path)
        );
        std::fs::write(&path, body).expect("legacy registry");
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if let Some(base) = self.home.parent() {
            let _ = std::fs::remove_dir_all(base);
        }
    }
}

#[test]
fn an_existing_registry_moves_to_the_state_root_and_keeps_working() {
    let sandbox = Sandbox::new("migrate");
    let tree = sandbox.home.join(".cudamgr").join("versions").join("9.9.9");
    std::fs::create_dir_all(&tree).expect("fake tree");
    sandbox.write_legacy_registry("9.9.9", &tree);

    let listed = sandbox.command(&["list", "--json"]).output().expect("list");
    let stdout = stdout_of(&listed);
    assert!(
        stdout.contains("9.9.9"),
        "an upgrade must not hide an installed toolkit; list said: {stdout}"
    );
    assert!(
        sandbox.registry().is_file(),
        "the registry should have been copied to {}, it was not",
        sandbox.registry().display()
    );

    // Now the old file is gone. If anything still read the old location, the list
    // would be empty, which is the failure this test exists to catch.
    std::fs::remove_file(sandbox.legacy_registry()).expect("remove legacy");
    let listed = sandbox
        .command(&["list", "--json"])
        .output()
        .expect("list again");
    let stdout = stdout_of(&listed);
    assert!(
        stdout.contains("9.9.9"),
        "the registry under the state root must be the one that is read; list said: {stdout}"
    );
}

#[test]
fn a_write_goes_to_the_state_root_and_never_to_the_old_data_directory() {
    let sandbox = Sandbox::new("write");
    let tree = sandbox.home.join(".cudamgr").join("versions").join("9.9.9");
    std::fs::create_dir_all(&tree).expect("fake tree");
    // Seed the registry where it belongs. `uninstall` then has to read it and write it
    // back, which is what makes this test about writes rather than about reads.
    std::fs::create_dir_all(sandbox.home.join(".cudamgr")).expect("state root");
    let body = format!(
        r#"{{"versions":[{{"version":"9.9.9","install_path":"{}","is_active":false,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}}],"active_version":null}}"#,
        tree.display()
    );
    std::fs::write(sandbox.registry(), body).expect("seed registry");

    let removed = sandbox
        .command(&["uninstall", "9.9.9", "--yes", "--json"])
        .output()
        .expect("uninstall");
    let stdout = stdout_of(&removed);
    assert!(
        removed.status.success(),
        "uninstall should find the seeded entry; it said: {stdout}"
    );
    assert!(
        !tree.exists(),
        "the toolkit tree should be gone after uninstall"
    );

    // The write must land in the state root, and the old location must stay untouched:
    // a file appearing there is the split layout coming back, and it is what made
    // isolating `HOME` insufficient in CI.
    assert!(
        !sandbox.legacy_registry().exists(),
        "the registry was written to {}, which is the old location",
        sandbox.legacy_registry().display()
    );
    let after = std::fs::read_to_string(sandbox.registry()).expect("read registry");
    assert!(
        !after.contains("9.9.9"),
        "the entry should have been removed from the state-root registry: {after}"
    );
}
#[test]
fn a_migration_does_not_carry_entries_for_trees_this_root_does_not_own() {
    // The old registry is found through the data directory, which a sandbox `HOME`
    // does not move. With `$XDG_DATA_HOME` exported, a scratch home used to inherit the
    // real registry, and then `install` refused because a "real" tree was registered
    // here. Only entries under the target root may be carried.
    let sandbox = Sandbox::new("filter");
    let mine = sandbox
        .home
        .join(".cudamgr")
        .join("versions")
        .join("12.6.3");
    let elsewhere = PathBuf::from("/somewhere/else/versions/11.8.0");
    std::fs::create_dir_all(&mine).expect("mine");
    let legacy = sandbox.legacy_registry();
    std::fs::create_dir_all(legacy.parent().expect("parent")).expect("legacy dir");
    let body = format!(
        r#"{{"versions":[{{"version":"12.6.3","install_path":"{}","is_active":false,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}},{{"version":"11.8.0","install_path":"{}","is_active":false,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}}],"active_version":"11.8.0"}}"#,
        json_escape(&mine),
        json_escape(&elsewhere)
    );
    std::fs::write(&legacy, body).expect("legacy registry");

    let listed = sandbox.command(&["list", "--json"]).output().expect("list");
    let stdout = stdout_of(&listed);
    assert!(
        stdout.contains("12.6.3"),
        "the tree under this root must be carried: {stdout}"
    );
    assert!(
        !stdout.contains("11.8.0"),
        "a tree under another root must not be registered here: {stdout}"
    );

    let migrated = std::fs::read_to_string(sandbox.registry()).expect("new registry");
    let value: serde_json::Value = serde_json::from_str(&migrated).expect("json");
    assert_eq!(
        value["active_version"],
        serde_json::Value::Null,
        "an active version that was not carried must not be claimed: {migrated}"
    );
}

/// A `HOME` that does not exist is an error, not an invitation to read another home.
///
/// `state_path` used to fall back to `dirs::data_local_dir()` when the home directory
/// was unknown. On a Unix host with `XDG_DATA_HOME` set that is exactly the *legacy*
/// registry location, so `list` read a file that describes trees under a different
/// home, and `use` reported one of them as the active version. `install` refused on
/// the same machine, so the tool answered two different questions from one missing
/// value. Nothing here may mention the seeded version.
#[test]
fn an_unknown_home_is_an_error_and_not_the_old_data_directory() {
    let sandbox = Sandbox::unknown_home("unknown-home");
    let foreign = sandbox
        .xdg
        .join("foreign-home")
        .join("versions")
        .join("9.9.9");
    std::fs::create_dir_all(foreign.join("bin")).expect("foreign tree");
    std::fs::write(foreign.join("bin").join("nvcc"), b"").expect("nvcc");
    sandbox.write_legacy_registry("9.9.9", &foreign);

    let output = sandbox
        .command(&["list", "--json"])
        .output()
        .expect("run cudamgr");
    let text = stdout_of(&output);

    assert_eq!(
        output.status.code(),
        Some(1),
        "an unknown home is a failure, not an empty list: {text}"
    );
    assert!(
        text.contains("Cannot determine your home directory"),
        "the document has to name the missing value: {text}"
    );
    assert!(
        !text.contains("9.9.9"),
        "the old data directory is not a state root this process may read: {text}"
    );

    // The human path says the same thing and still exits nonzero, so a script that does
    // not read JSON is not told a different story.
    let human = sandbox.command(&["list"]).output().expect("run cudamgr");
    let stderr = String::from_utf8_lossy(&human.stderr);
    assert_ne!(human.status.code(), Some(0), "stderr: {stderr}");
    assert!(
        stderr.contains("Cannot determine your home directory"),
        "stderr has to name the missing value: {stderr}"
    );
}
