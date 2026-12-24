//! The card answer for every toolkit on the machine, not for one of them.
//!
//! `verify --all` says it checks every toolkit installed here. `doctor` listed every toolkit
//! and answered "can this build for the card" for a single one, so a reader with two trees
//! had to work out which row the sentence belonged to. Each row now carries its own verdict,
//! read from that tree's `nvcc`, and this file proves the two rows disagree when the toolkits
//! do: an 11.8 compiler that stops at `compute_90` and a 12.8 one that knows `compute_120`, on
//! a card that needs the latter.
//!
//! The lists come from a file next to the stub rather than from two compiled stubs, because
//! both trees are read by one `cudamgr` process: an environment variable could not tell them
//! apart, and the point of the test is that the answers differ by tree.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

const NVCC_STUB: &str = r#"
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version") {
        println!("Cuda compilation tools, release 12.8, V12.8.61");
        return;
    }
    if args.iter().any(|a| a == "--list-gpu-arch") {
        // The list is per tree: this binary is copied into each one with its own file.
        let exe = std::env::current_exe().expect("own path");
        let list = exe.parent().expect("dir").join("archs");
        let archs = std::fs::read_to_string(list).expect("the archs file beside the stub");
        print!("{archs}");
    }
}
"#;

const SMI_STUB: &str = r#"
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a.starts_with("--query-gpu")) {
        println!("NVIDIA GeForce RTX 5090, 32768, 620.85.02, 00000000:01:00.0, 12.0");
        return;
    }
    println!("| NVIDIA-SMI 620.85.02   KMD Version: 620.85.02   CUDA UMD Version: 13.5 |");
}
"#;

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// Compile both stubs once per process and return the directory holding them.
fn stubs() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("cudamgr-allcards-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("stub dir");
        for (name, source) in [("nvcc", NVCC_STUB), ("nvidia-smi", SMI_STUB)] {
            let target = dir.join(exe(name));
            let src = target.with_extension("rs");
            std::fs::write(&src, source).expect("write stub");
            let out = Command::new("rustc")
                .arg("--edition=2021")
                .arg("-O")
                .arg("-o")
                .arg(&target)
                .arg(&src)
                .output()
                .expect("rustc has to be available to compile the stub");
            assert!(
                out.status.success(),
                "rustc failed: {}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        dir
    })
}

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("cudamgr-allcards-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("home");
        let sandbox = Self { root };
        sandbox.write_registry(&[]);
        sandbox
    }

    /// A toolkit tree whose `nvcc` answers with `archs`, registered and not selected.
    fn toolkit(&mut self, version: &str, archs: &str, entries: &mut Vec<serde_json::Value>) {
        let tree = self.root.join("versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::create_dir_all(tree.join("lib64")).expect("lib64");
        std::fs::write(tree.join("include/cuda_runtime.h"), "// header").expect("header");
        let runtime = if cfg!(windows) {
            tree.join("lib64/cudart64_12.dll")
        } else {
            tree.join("lib64/libcudart.so")
        };
        std::fs::write(runtime, "// runtime").expect("runtime");
        std::fs::copy(
            stubs().join(exe("nvcc")),
            tree.join("bin").join(exe("nvcc")),
        )
        .expect("copy the nvcc stub into the tree");
        std::fs::write(tree.join("bin/archs"), archs).expect("archs");

        entries.push(serde_json::json!({
            "version": version,
            "install_path": tree.to_string_lossy(),
            "is_active": false,
            "install_date": "2026-01-01T00:00:00Z",
            "size_bytes": 1
        }));
        self.write_registry(entries);
    }

    fn write_registry(&self, entries: &[serde_json::Value]) {
        let body = serde_json::json!({
            "versions": entries,
            "active_version": null
        });
        std::fs::write(self.root.join("registry.json"), body.to_string()).expect("registry");
    }

    fn run(&self, args: &[&str]) -> (String, String, bool) {
        let out = Command::new(env!("CARGO_BIN_EXE_cudamgr"))
            .args(args)
            .env("CUDAMGR_HOME", &self.root)
            .env("HOME", &self.root)
            .env("USERPROFILE", &self.root)
            .env("XDG_DATA_HOME", self.root.join("data"))
            // The stub directory and nothing else, so this host's real `nvcc` stays out of
            // the answer: a machine with a toolkit under `/opt/cuda` must not lend one here.
            .env("PATH", stubs())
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

/// The row for `version`, from whichever view printed it, so the assertions can talk about a
/// toolkit rather than about a line number.
fn row<'a>(text: &'a str, version: &str) -> &'a str {
    text.lines()
        .find(|line| line.trim_start().starts_with(&format!("{version} at ")))
        .unwrap_or_else(|| panic!("no row for {version} in:\n{text}"))
}

#[test]
fn doctor_answers_the_card_question_for_every_toolkit_it_lists() {
    let mut sandbox = Sandbox::new();
    let mut entries = Vec::new();
    sandbox.toolkit(
        "12.8.0",
        "compute_75\ncompute_86\ncompute_90\ncompute_120\n",
        &mut entries,
    );
    sandbox.toolkit(
        "11.8.0",
        "compute_75\ncompute_86\ncompute_90\n",
        &mut entries,
    );

    let (stdout, stderr, _) = sandbox.run(&["doctor", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("one document ({e}): {stdout}{stderr}"));
    let rows = value["data"]["toolkits"]
        .as_array()
        .expect("the list of toolkits");

    let find = |version: &str| {
        rows.iter()
            .find(|row| row["version"] == version)
            .unwrap_or_else(|| panic!("no {version} row in {stdout}"))
            .clone()
    };

    let new = find("12.8.0");
    assert_eq!(
        new["card_supported"], true,
        "the newer tree knows the card: {stdout}"
    );
    assert_eq!(new["newest"], "compute_120", "{stdout}");
    assert_eq!(new["card"], "sm_120", "the row names the card it is about");

    let old = find("11.8.0");
    assert_eq!(
        old["card_supported"], false,
        "and the older one says it cannot: {stdout}"
    );
    assert_eq!(old["newest"], "compute_90", "{stdout}");
    assert_eq!(old["card"], "sm_120", "one card, two verdicts");

    // The single answer is still there, and it is about the toolkit worth using: the rows
    // add to it rather than replace it.
    let summary = &value["data"]["toolkit_arch"];
    assert_eq!(summary["toolkit"], "12.8.0", "{stdout}");
    assert_eq!(summary["card_supported"], true, "{stdout}");

    // The text view says the same thing on the same two rows, which is the promise: one
    // sentence per toolkit, and the reader does not have to work out which one it meant.
    let (prose, prose_err, _) = sandbox.run(&["doctor"]);
    assert!(
        row(&prose, "12.8.0").contains("builds for sm_120"),
        "the 12.8 row answers for itself: {prose}{prose_err}"
    );
    assert!(
        row(&prose, "11.8.0").contains("cannot build for this sm_120 card"),
        "and so does the 11.8 row: {prose}{prose_err}"
    );

    // `doctor --verbose` lists the same toolkits, so the note has to be in that view too:
    // the two views had drifted apart once already and this is the pair a reader compares.
    let (verbose, verbose_err, _) = sandbox.run(&["doctor", "--verbose"]);
    assert!(
        row(&verbose, "12.8.0").contains("builds for sm_120"),
        "verbose names it too: {verbose}{verbose_err}"
    );
    assert!(
        row(&verbose, "11.8.0").contains("cannot build for this sm_120 card"),
        "and the older tree is still the warning: {verbose}{verbose_err}"
    );
}
