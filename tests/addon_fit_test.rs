//! The cuDNN preview answers whether the download fits, from the refusal's own measurement.
//!
//! `cudnn install --dry-run` printed the archive size and stopped, and the space check ran one
//! branch later on the real install, exactly the way `install` behaved before 0.79.0. A cuDNN
//! archive is the better part of a gigabyte, so "does it fit" is the question the preview is
//! run for.
//!
//! The manifest is seeded into the cache `0.80.0` added, and the mirror is `mirror.invalid`,
//! reserved by RFC 2606, so this costs one failed lookup and downloads nothing.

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
            std::env::temp_dir().join(format!("cudamgr-addon-fit-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/cache/manifests")).expect("home");
        // A registered toolkit for cuDNN to merge into, because the plan refuses a CUDA version
        // that is not installed at the path it is given.
        let tree = home.join(".cudamgr/versions/12.6.3");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::create_dir_all(tree.join("lib")).expect("lib");
        let registry = serde_json::json!({
            "versions": [{
                "version": "12.6.3",
                "install_path": tree.display().to_string(),
                "is_active": true,
                "install_date": "2026-12-23T00:00:00Z",
                "size_bytes": 1
            }],
            "active_version": "12.6.3"
        });
        std::fs::write(
            home.join(".cudamgr/registry.json"),
            serde_json::to_string(&registry).expect("registry json"),
        )
        .expect("registry");
        Self { home }
    }

    fn root(&self) -> PathBuf {
        self.home.join(".cudamgr")
    }

    /// A cuDNN manifest whose single artifact has the size the assertion looks for.
    fn manifest(&self, version: &str, size_bytes: u64) {
        let digest = "ef".repeat(32);
        let body = serde_json::json!({
            "release_date": "2026-12-01",
            "cudnn": {
                "version": version,
                "cuda_variant": ["cuda12"],
                "linux-x86_64": {
                    "cuda12": {
                        "relative_path": format!(
                            "cudnn/linux-x86_64/cudnn-linux-x86_64-{version}_cuda12-archive.tar.xz"
                        ),
                        "sha256": digest,
                        "size": size_bytes
                    }
                },
                "windows-x86_64": {
                    "cuda12": {
                        "relative_path": format!(
                            "cudnn/windows-x86_64/cudnn-windows-x86_64-{version}_cuda12-archive.zip"
                        ),
                        "sha256": digest,
                        "size": size_bytes
                    }
                }
            }
        });
        let path = self
            .root()
            .join("cache/manifests")
            .join(format!("cudnn_redistrib_{version}.json"));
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

/// A cuDNN archive that fits says so, on the volume it would land on.
#[test]
fn a_preview_that_fits_says_so() {
    let sandbox = Sandbox::new("fits");
    sandbox.manifest("9.17.1", 300 * MIB);

    let printed = text(&sandbox.run(&[
        "cudnn",
        "install",
        "9.17.1",
        "--cuda",
        "12.6.3",
        "--dry-run",
    ]));
    assert!(
        printed.contains("Space"),
        "the plan has to answer the question it is run for:\n{printed}"
    );
    assert!(
        printed.contains("available for ~/.cudamgr, need about 900.0 MB"),
        "300 MiB of archive, tripled for extraction and the merge:\n{printed}"
    );
    assert!(
        printed.contains("Dry run: nothing was downloaded."),
        "and still be a preview:\n{printed}"
    );
}

/// An archive no volume could hold says it would be refused, before the download.
#[test]
fn a_preview_that_cannot_fit_says_so() {
    let sandbox = Sandbox::new("nofit");
    sandbox.manifest("9.17.1", 2 * 1024 * 1024 * MIB);

    let printed = text(&sandbox.run(&[
        "cudnn",
        "install",
        "9.17.1",
        "--cuda",
        "12.6.3",
        "--dry-run",
    ]));
    assert!(
        printed.contains("This install would be refused"),
        "a preview that hides the refusal wastes the download it was meant to prevent:\n{printed}"
    );
}

/// The document carries the same three facts as the toolkit install document.
#[test]
fn the_document_carries_the_answer() {
    let sandbox = Sandbox::new("json");
    sandbox.manifest("9.17.1", 300 * MIB);

    let document = sandbox.run_json(&[
        "cudnn",
        "install",
        "9.17.1",
        "--cuda",
        "12.6.3",
        "--dry-run",
    ]);
    let data = &document["data"];
    assert_eq!(
        data["needed_bytes"],
        serde_json::json!(900 * MIB),
        "the requirement the text view prints, as a number: {document}"
    );
    assert_eq!(
        data["fits"],
        serde_json::json!(true),
        "and the verdict, from the same measurement: {document}"
    );
}
