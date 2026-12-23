//! `gc` accounts for the cache directory, and leaves it alone unless asked.
//!
//! Three caches now live under `<root>/cache`: the CUDA manifests, the cuDNN manifest, the
//! TensorRT index, and the wheel sizes learned from `HEAD` (0.80.0 to 0.83.0). They are what
//! makes a reinstall and an offline preview work, so they belong in a report of what could be
//! freed, and they must not be deleted by a command whose whole input is `gc`.
//!
//! The fixture writes one file of each kind and asserts the three states: named and kept by
//! default, kept by `--yes` alone, and taken by `--include-caches`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const KIB: u64 = 1024;

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

struct Sandbox {
    home: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let home =
            std::env::temp_dir().join(format!("cudamgr-gc-cache-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/versions")).expect("home");

        // One registered tree, so the registry is not empty and `gc` has a machine to describe.
        let tree = home.join(".cudamgr/versions/12.6.3");
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::write(tree.join("bin/nvcc"), b"").expect("nvcc");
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

        let cache = home.join(".cudamgr/cache");
        std::fs::create_dir_all(cache.join("manifests")).expect("cache");
        for (name, bytes) in [
            ("manifests/redistrib_12.6.3.json", 40 * KIB),
            ("manifests/cudnn_redistrib_9.17.1.json", 30 * KIB),
            ("tensorrt_cu12_libs.index.html", 20 * KIB),
            ("tensorrt_cu12_libs.sizes.json", 10 * KIB),
        ] {
            std::fs::write(cache.join(name), vec![b'x'; bytes as usize]).expect(name);
        }
        Self { home }
    }

    fn root(&self) -> PathBuf {
        self.home.join(".cudamgr")
    }

    fn cache(&self) -> PathBuf {
        self.root().join("cache")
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

    fn run_json(&self, args: &[&str]) -> serde_json::Value {
        let output = cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", self.root())
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("CUDAMGR_JSON", "1")
            .env_remove("CUDA_HOME")
            .output()
            .expect("run cudamgr");
        let text = String::from_utf8_lossy(&output.stdout);
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}: {text}"))
    }

    fn cache_file_count(&self) -> usize {
        fn walk(dir: &Path, count: &mut usize) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.filter_map(Result::ok) {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, count);
                } else {
                    *count += 1;
                }
            }
        }
        let mut count = 0;
        walk(&self.cache(), &mut count);
        count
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

/// A plain `gc` names each cached file with its size, and removes nothing.
#[test]
fn the_report_names_the_caches_and_keeps_them() {
    let sandbox = Sandbox::new("report");
    let printed = text(&sandbox.run(&["gc"]));

    // Since 0.86.0 the lines are grouped by kind: two manifests are one line with a total, and
    // the count is what tells a reader how many files that line stands for.
    assert!(
        printed.contains("manifests  (2 files, 70.0 KB"),
        "both manifests are accounted for, with their total:\n{printed}"
    );
    assert!(
        printed.contains("TensorRT wheel sizes  (1 file, 10.0 KB"),
        "and the sizes learned from HEAD:\n{printed}"
    );
    assert!(
        printed.contains("kept:"),
        "each line says why it stays:\n{printed}"
    );
    assert_eq!(
        sandbox.cache_file_count(),
        4,
        "a report that deletes is not a report"
    );
}

/// `--yes` alone still leaves them: a reinstall and an offline preview read them.
#[test]
fn yes_alone_keeps_the_caches() {
    let sandbox = Sandbox::new("yes");
    let document = sandbox.run_json(&["gc", "--yes", "--json"]);

    assert_eq!(
        document["data"]["caches_kept"],
        serde_json::json!(true),
        "{document}"
    );
    assert_eq!(
        document["data"]["caches_reclaimed_bytes"],
        serde_json::json!(0),
        "nothing was taken: {document}"
    );
    assert_eq!(sandbox.cache_file_count(), 4, "{document}");
}

/// `--include-caches` takes them, and says how many bytes that freed.
#[test]
fn include_caches_takes_them_and_reports_the_bytes() {
    let sandbox = Sandbox::new("remove");
    let document = sandbox.run_json(&["gc", "--yes", "--include-caches", "--json"]);

    let reclaimed = document["data"]["caches_reclaimed_bytes"]
        .as_u64()
        .unwrap_or_else(|| panic!("{document}"));
    assert_eq!(
        reclaimed,
        100 * KIB,
        "the four files the fixture wrote: {document}"
    );
    assert_eq!(
        document["data"]["caches_kept"],
        serde_json::json!(false),
        "{document}"
    );
    assert_eq!(
        sandbox.cache_file_count(),
        0,
        "and they are gone from disk: {document}"
    );
}

/// The flag is refused without `--yes`, because a dry run has nothing to remove.
#[test]
fn include_caches_without_yes_is_a_usage_error() {
    let sandbox = Sandbox::new("requires");
    let output = sandbox.run(&["gc", "--include-caches"]);

    assert!(!output.status.success(), "{}", text(&output));
    assert_eq!(
        sandbox.cache_file_count(),
        4,
        "and nothing was touched either way"
    );
}
