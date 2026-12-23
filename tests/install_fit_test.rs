//! `install --dry-run` answers the question it is run for: does this fit.
//!
//! The preview printed what would be downloaded and then stopped, while the space check ran
//! one branch later, on the real install. So the only way to learn whether a toolkit fits was
//! to start the download and be refused, or to compare two numbers by hand on two screens. The
//! plan now carries the measurement, and the dry run and the refusal read the same one, which
//! is why a preview that says "fits" cannot be followed by an install that refuses.
//!
//! The manifest is seeded into the cache the offline fallback reads, and the mirror is
//! `mirror.invalid`, reserved by RFC 2606. Nothing here touches the network with a real
//! request, and nothing is downloaded: the sizes are the fixture's own.

use std::path::PathBuf;
use std::process::{Command, Output};

const MIB: u64 = 1024 * 1024;

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

struct Sandbox {
    home: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let home =
            std::env::temp_dir().join(format!("cudamgr-install-fit-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/cache/manifests")).expect("home");
        Self { home }
    }

    fn root(&self) -> PathBuf {
        self.home.join(".cudamgr")
    }

    /// A manifest with two components on both desktop platforms, and the sizes asked for.
    ///
    /// `size` is what the plan sums, so the download figure in the output is this number and
    /// not a guess: the fixture's bytes are the assertion.
    fn manifest(&self, full_version: &str, component_mib: &[u64]) {
        let mut body = serde_json::json!({
            "release_date": "2026-12-20",
            "release_label": format!("fixture {full_version}"),
        });
        // Real component names, because the profile filter drops anything it does not
        // recognise and a preview of zero components would prove nothing.
        let names = ["cuda_cudart", "cuda_nvcc", "cuda_nvrtc"];
        for (index, size) in component_mib.iter().enumerate() {
            let name = names[index % names.len()];
            let version = format!("{full_version}.{index}");
            let digest = "ab".repeat(32);
            let entry = serde_json::json!({
                "name": name,
                "version": version,
                "linux-x86_64": {
                    "relative_path": format!("{name}/linux-x86_64/{name}-{version}.tar.xz"),
                    "sha256": digest,
                    "size": size * MIB
                },
                "windows-x86_64": {
                    "relative_path": format!("{name}/windows-x86_64/{name}-{version}.zip"),
                    "sha256": digest,
                    "size": size * MIB
                }
            });
            body[name] = entry;
        }
        let path = self
            .root()
            .join("cache/manifests")
            .join(format!("redistrib_{full_version}.json"));
        std::fs::create_dir_all(path.parent().expect("parent")).expect("manifest dir");
        std::fs::write(&path, serde_json::to_string(&body).expect("manifest json"))
            .expect("manifest");
    }

    fn run(&self, args: &[&str]) -> Output {
        cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", self.root())
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("CUDAMGR_MIRROR", "https://mirror.invalid")
            .env_remove("CUDAMGR_JSON")
            .env_remove("CUDA_HOME")
            .output()
            .expect("run cudamgr")
    }

    fn run_json(&self, args: &[&str]) -> serde_json::Value {
        let output = cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", self.root())
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("CUDAMGR_MIRROR", "https://mirror.invalid")
            .env("CUDAMGR_JSON", "1")
            .env_remove("CUDA_HOME")
            .output()
            .expect("run cudamgr");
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

/// The preview says what fits, where, and what it would need.
#[test]
fn the_preview_answers_whether_it_fits() {
    let sandbox = Sandbox::new("fits");
    sandbox.manifest("12.6.9", &[1, 2]);

    let printed = text(&sandbox.run(&["install", "12.6.9", "--dry-run"]));
    assert!(
        printed.contains("Space"),
        "the plan has to answer the question it is run for:\n{printed}"
    );
    assert!(
        printed.contains("available for ~/.cudamgr, need about 9.0 MB"),
        "and name the volume, not the tree, with the requirement beside it:\n{printed}"
    );
    assert!(
        printed.contains("Dry run: nothing was downloaded."),
        "and still be a preview:\n{printed}"
    );
}

/// Nothing is written, down to the version directory the install would create.
#[test]
fn the_preview_writes_nothing() {
    let sandbox = Sandbox::new("writes");
    sandbox.manifest("12.6.9", &[1]);

    let printed = text(&sandbox.run(&["install", "12.6.9", "--dry-run"]));
    assert!(printed.contains("Install plan"), "{printed}");
    assert!(
        !sandbox.root().join("versions/12.6.9").exists(),
        "a preview that creates the tree is not a preview"
    );
    assert!(
        !sandbox.root().join("downloads/12.6.9").exists(),
        "and it must not start the downloads directory either"
    );
}

/// A plan that cannot fit says so, in the preview, without starting anything.
///
/// Four terabytes is not a large disk: the point is a requirement no CI runner can meet, so
/// the negative branch is exercised on purpose instead of waiting for a full disk.
#[test]
fn a_plan_that_cannot_fit_says_so_before_downloading() {
    let sandbox = Sandbox::new("nofit");
    sandbox.manifest("12.6.9", &[2 * 1024 * 1024]);

    let printed = text(&sandbox.run(&["install", "12.6.9", "--dry-run"]));
    assert!(
        printed.contains("would be refused"),
        "a preview that hides the refusal wastes the download it was meant to prevent:\n{printed}"
    );
    assert!(
        printed.contains("Dry run: nothing was downloaded."),
        "{printed}"
    );
    assert!(
        !sandbox.root().join("versions/12.6.9").exists(),
        "and it still wrote nothing"
    );
}

/// The document carries the same three facts, so a CI job does not parse prose.
#[test]
fn the_document_carries_the_answer() {
    let sandbox = Sandbox::new("json");
    sandbox.manifest("12.6.9", &[1, 2]);

    let document = sandbox.run_json(&["install", "12.6.9", "--dry-run"]);
    let data = &document["data"];
    assert_eq!(data["dry_run"], serde_json::json!(true), "{document}");
    assert_eq!(
        data["needed_bytes"],
        serde_json::json!(9 * MIB),
        "the requirement the text view prints, as a number: {document}"
    );
    assert_eq!(
        data["fits"],
        serde_json::json!(true),
        "and the verdict, from the same measurement: {document}"
    );
    assert!(
        data["available_bytes"].as_u64().unwrap_or(0) > 9 * MIB,
        "a runner with less than nine megabytes free cannot build this project: {document}"
    );
}
