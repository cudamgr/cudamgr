//! The card question at the moment of selection.
//!
//! `doctor` answers "can this toolkit build for the card" for every tree, and `use` is where a
//! person chooses one anyway. A toolkit older than the silicon compiles for an architecture the
//! card does not have, and the failure arrives later, in a build log, naming `nvcc` rather than
//! the version just selected. `use` warns instead, and still selects: cross-compiling for another
//! machine is a real reason to pick an older toolkit, so this is a sentence, not a refusal.
//!
//! The lists come from a file beside each stub `nvcc`, because one `cudamgr` process reads both
//! trees and an environment variable could not tell them apart.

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

fn stubs() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("cudamgr-usecard-{}", std::process::id()));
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
    /// One root per test: the two tests here run on two threads and both delete their root
    /// when they finish, so a shared one would take the other test's registry with it.
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("cudamgr-usecard-home-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("home");
        let mut sandbox = Self { root };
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
        sandbox
    }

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
        let body = serde_json::json!({
            "versions": entries,
            "active_version": serde_json::Value::Null
        });
        std::fs::write(self.root.join("registry.json"), body.to_string()).expect("registry");
    }

    fn active_version(&self) -> serde_json::Value {
        let body = std::fs::read_to_string(self.root.join("registry.json")).expect("registry");
        let value: serde_json::Value = serde_json::from_str(&body).expect("one document");
        value["active_version"].clone()
    }

    fn run(&self, args: &[&str]) -> (String, String, bool) {
        let out = Command::new(env!("CARGO_BIN_EXE_cudamgr"))
            .args(args)
            .env("CUDAMGR_HOME", &self.root)
            .env("HOME", &self.root)
            .env("USERPROFILE", &self.root)
            .env("XDG_DATA_HOME", self.root.join("data"))
            // The stub directory and nothing else: this host's real card and real `nvcc`
            // stay out of the answer.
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

#[test]
fn use_names_the_card_when_the_toolkit_cannot_build_for_it() {
    let sandbox = Sandbox::new("cannot");

    let (stdout, stderr, ok) = sandbox.run(&["use", "11.8.0"]);
    assert!(ok, "the selection still happens: {stdout}{stderr}");
    assert!(
        stdout.contains("cannot build for the sm_120 card"),
        "the sentence names the card: {stdout}{stderr}"
    );
    assert!(
        stdout.contains("compute_90"),
        "and the architecture the toolkit stops at: {stdout}{stderr}"
    );
    assert!(
        stdout.contains("cudamgr doctor"),
        "and the command that answers it for every tree: {stdout}{stderr}"
    );
    assert_eq!(
        sandbox.active_version(),
        serde_json::json!("11.8.0"),
        "a warning is not a refusal"
    );

    // The document says the same thing, and it is the branch CI runs.
    let (json, json_err, _) = sandbox.run(&["use", "12.8.0", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&json)
        .unwrap_or_else(|e| panic!("one document ({e}): {json}{json_err}"));
    assert_eq!(
        value["data"]["card_supported"], true,
        "a toolkit that knows the card says so: {json}"
    );
    assert!(
        value["data"]["card_warning"].is_null(),
        "and carries no warning: {json}"
    );

    let (json, json_err, _) = sandbox.run(&["use", "11.8.0", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&json)
        .unwrap_or_else(|e| panic!("one document ({e}): {json}{json_err}"));
    assert_eq!(
        value["data"]["card_supported"], false,
        "the older tree is a false, not a null: {json}"
    );
    let warning = value["data"]["card_warning"]
        .as_str()
        .unwrap_or_else(|| panic!("the sentence sits beside the verdict: {json}"));
    assert!(warning.contains("sm_120"), "{json}");
}

#[test]
fn use_is_quiet_when_the_toolkit_can_build_for_the_card() {
    let sandbox = Sandbox::new("can");

    let (stdout, stderr, ok) = sandbox.run(&["use", "12.8.0"]);
    assert!(ok, "{stdout}{stderr}");
    assert!(
        !stdout.contains("cannot build"),
        "nothing to warn about, so nothing is said: {stdout}{stderr}"
    );
    assert_eq!(sandbox.active_version(), serde_json::json!("12.8.0"));
}
