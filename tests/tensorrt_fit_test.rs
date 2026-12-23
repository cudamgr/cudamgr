//! The TensorRT preview answers whether the wheel fits, from the size it remembered.
//!
//! The index publishes a digest but not a size, so the plan learns the number from a `HEAD`
//! request. Offline that request fails, `download_bytes` is `None`, and the space check (which
//! runs after the preview returns) never happens at all: a preview that cannot answer "does it
//! fit" is the same hole `install` had before `0.79.0`, one level down.
//!
//! So the size is remembered beside the cached index, and the plan reads it when the request
//! fails. The manifest is seeded the way `0.82.0`'s cache reads it, against
//! `pypi.invalid`, reserved by RFC 2606.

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
            std::env::temp_dir().join(format!("cudamgr-trtt-fit-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/cache")).expect("home");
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

    /// Both desktop platform tags, because `select_wheel` keeps the one this host can run and
    /// a Linux-only fixture fails on Windows for a reason that is not under test.
    fn wheels(&self) -> [String; 2] {
        [
            "tensorrt_cu12_libs-11.5.0.63-py3-none-manylinux_2_28_x86_64.whl".to_string(),
            "tensorrt_cu12_libs-11.5.0.63-py3-none-win_amd64.whl".to_string(),
        ]
    }

    /// Seed the cached index page, and the size the HEAD request would have reported.
    fn seed(&self, size_bytes: u64) {
        let digest = "02".repeat(32);
        let links: String = self
            .wheels()
            .iter()
            .map(|wheel| format!("<a href=\"{wheel}#sha256={digest}\">{wheel}</a>"))
            .collect();
        std::fs::write(
            self.root().join("cache/tensorrt_cu12_libs.index.html"),
            format!("<html><body>{links}</body></html>"),
        )
        .expect("index");

        let sizes: serde_json::Map<String, serde_json::Value> = self
            .wheels()
            .iter()
            .map(|wheel| (wheel.clone(), serde_json::Value::from(size_bytes)))
            .collect();
        std::fs::write(
            self.root().join("cache/tensorrt_cu12_libs.sizes.json"),
            serde_json::to_string(&serde_json::Value::Object(sizes)).expect("sizes json"),
        )
        .expect("sizes");
    }

    fn run(&self, args: &[&str]) -> Output {
        cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", self.root())
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("CUDAMGR_PYPI_MIRROR", "https://pypi.invalid")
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
            .env("CUDAMGR_PYPI_MIRROR", "https://pypi.invalid")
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

/// A wheel whose remembered size fits says so, on the volume it would land on.
#[test]
fn a_preview_that_fits_says_so() {
    let sandbox = Sandbox::new("fits");
    sandbox.seed(300 * MIB);

    let printed = text(&sandbox.run(&["tensorrt", "install", "--cuda", "12.6.3", "--dry-run"]));
    assert!(
        printed.contains("Space"),
        "the plan has to answer the question it is run for:\n{printed}"
    );
    assert!(
        printed.contains(".cudamgr, need about 900.0 MB"),
        "300 MiB of wheel, tripled for extraction and the copy:\n{printed}"
    );
    assert!(
        printed.contains("Dry run: nothing was downloaded."),
        "{printed}"
    );
}

/// A wheel no volume could hold says it would be refused, before the download.
#[test]
fn a_preview_that_cannot_fit_says_so() {
    let sandbox = Sandbox::new("nofit");
    sandbox.seed(2 * 1024 * 1024 * MIB);

    let printed = text(&sandbox.run(&["tensorrt", "install", "--cuda", "12.6.3", "--dry-run"]));
    assert!(
        printed.contains("This install would be refused"),
        "a preview that hides the refusal wastes the download it was meant to prevent:\n{printed}"
    );
}

/// The document carries the same three facts the toolkit install document carries.
#[test]
fn the_document_carries_the_answer() {
    let sandbox = Sandbox::new("json");
    sandbox.seed(300 * MIB);

    let document = sandbox.run_json(&["tensorrt", "install", "--cuda", "12.6.3", "--dry-run"]);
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
