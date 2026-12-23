//! The free-space line describes the volume cudamgr installs into, and says which one.
//!
//! `doctor` probed the platform's default CUDA directory, `/usr/local/cuda` on Linux, while
//! cudamgr installs toolkits into `~/.cudamgr/versions`. On a machine where `/` and `/home`
//! are separate filesystems those are two different disks, so the figure a user read could be
//! the free space of a volume their toolkits never touch. The line did not name a volume
//! either, so there was no way to tell from the output.
//!
//! The fixture points `CUDAMGR_HOME` at a directory of its own, which is how a reader with a
//! second disk sees the tool: if the probe ignored it, `install_path` would still name the
//! platform default.

use std::path::PathBuf;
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
            "cudamgr-storage-volume-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/versions")).expect("home");
        Self { home }
    }

    fn root(&self) -> PathBuf {
        self.home.join(".cudamgr")
    }

    /// The same path with every symlink resolved, which `/tmp` on some systems is.
    fn resolved(&self, path: &std::path::Path) -> PathBuf {
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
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

    fn json(&self) -> serde_json::Value {
        let output = self.run(&["doctor", "--json"]);
        let text = String::from_utf8_lossy(&output.stdout);
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}: {text}"))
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

/// The storage line of one view, without the leading indent.
fn storage_line(printed: &str) -> String {
    printed
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("Storage:"))
        .map(str::to_string)
        .unwrap_or_else(|| panic!("no Storage line in:\n{printed}"))
}

/// The probed volume is the state root, not the platform's default CUDA directory.
#[test]
fn the_probe_measures_the_volume_the_toolkits_go_to() {
    let sandbox = Sandbox::new("probe");
    let document = sandbox.json();
    let storage = &document["data"]["system_info"]["storage"];
    let recorded = storage["install_path"]
        .as_str()
        .unwrap_or_else(|| panic!("install_path: {document}"));

    assert_eq!(
        sandbox.resolved(std::path::Path::new(recorded)),
        sandbox.resolved(&sandbox.root()),
        "the figure has to be about the disk the toolkits land on: {document}"
    );
    assert!(
        storage["available_space_bytes"].as_u64().unwrap_or(0) > 0,
        "and it has to be a measurement, not a placeholder: {document}"
    );
}

/// The line names the volume, in the short form the rest of the documentation uses.
#[test]
fn the_line_names_the_volume_it_measured() {
    let sandbox = Sandbox::new("named");
    let printed = text(&sandbox.run(&["doctor"]));

    // `.cudamgr` rather than `~/.cudamgr`: on Windows `dirs::home_dir()` answers from the OS
    // profile and not from the environment this test sets, so the short form is right in
    // production and cannot be asserted from a fabricated home. The volume is still named,
    // which is the claim.
    assert!(
        printed.contains("available for ") && printed.contains(".cudamgr"),
        "a figure without a volume is a figure about nothing:\n{printed}"
    );
    assert!(
        !printed.contains("for /usr/local/cuda"),
        "and not a directory the toolkits never touch:\n{printed}"
    );
}

/// Both views print the same sentence, from the same field.
#[test]
fn both_views_name_the_same_volume() {
    let sandbox = Sandbox::new("parity");
    let summary = storage_line(&text(&sandbox.run(&["doctor"])));
    let verbose = storage_line(&text(&sandbox.run(&["doctor", "--verbose"])));

    assert_eq!(
        summary, verbose,
        "one volume, one description: the summary and --verbose must agree"
    );
}
