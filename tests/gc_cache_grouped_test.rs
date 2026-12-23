//! `gc` groups the cache by kind, so a year of manifests is one line, not a wall.
//!
//! 0.84.0 printed one line per cached file. That is honest on a machine with four of them and
//! unreadable on a machine that has fetched a manifest for every CUDA release it ever tried:
//! the list is the same length as the count, and the number a reader wants is the total.
//!
//! The group is the directory for files under one (`manifests/…`), and the kind for files the
//! tool writes at the top of the cache (`*.index.html`, `*.sizes.json`). `--include-caches`
//! still takes every file, which is the half that matters: grouping is a display decision and
//! must not change what a delete does.

use std::path::PathBuf;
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
            std::env::temp_dir().join(format!("cudamgr-gc-grouped-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/cache/manifests")).expect("home");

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
        Self { home }
    }

    fn root(&self) -> PathBuf {
        self.home.join(".cudamgr")
    }

    /// Six manifests of 10 KiB each, and one file of each top-level kind.
    fn seed(&self) {
        let cache = self.root().join("cache");
        std::fs::create_dir_all(cache.join("manifests")).expect("manifests");
        for version in ["12.6.3", "12.6.2", "12.6.1", "11.8.0", "11.7.1", "11.7.0"] {
            std::fs::write(
                cache.join(format!("manifests/redistrib_{version}.json")),
                vec![b'x'; (10 * KIB) as usize],
            )
            .expect("manifest");
        }
        std::fs::write(
            cache.join("tensorrt_cu12_libs.index.html"),
            vec![b'x'; (5 * KIB) as usize],
        )
        .expect("index");
        std::fs::write(
            cache.join("tensorrt_cu12_libs.sizes.json"),
            vec![b'x'; KIB as usize],
        )
        .expect("sizes");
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

    fn cached_file_count(&self) -> usize {
        fn walk(dir: &std::path::Path, count: &mut usize) {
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
        walk(&self.root().join("cache"), &mut count);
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

/// Six manifests are one line with a count and a total, and the kinds are named.
#[test]
fn six_manifests_are_one_line() {
    let sandbox = Sandbox::new("grouped");
    sandbox.seed();
    let printed = text(&sandbox.run(&["gc"]));

    assert!(
        printed.contains("manifests  (6 files, 60.0 KB"),
        "six files, one line, the total they add up to:\n{printed}"
    );
    assert!(
        !printed.contains("redistrib_12.6.2.json"),
        "and not one line per file, which is what made the list unreadable:\n{printed}"
    );
    assert!(
        printed.contains("TensorRT indexes  (1 file, 5.0 KB"),
        "the other kinds are named too:\n{printed}"
    );
}

/// Grouping is display only: `--include-caches` still takes every file.
#[test]
fn the_flag_takes_every_file_behind_one_line() {
    let sandbox = Sandbox::new("remove");
    sandbox.seed();
    let document = sandbox.run_json(&["gc", "--yes", "--include-caches", "--json"]);

    let files = document["data"]["caches"]
        .as_array()
        .unwrap_or_else(|| panic!("{document}"))
        .len();
    assert_eq!(
        files, 8,
        "six manifests and two top-level files: {document}"
    );
    assert_eq!(
        document["data"]["caches_reclaimed_bytes"],
        serde_json::json!(66 * KIB),
        "{document}"
    );
    assert_eq!(
        sandbox.cached_file_count(),
        0,
        "one line in the report, eight files gone: {document}"
    );
}

/// The document carries the groups, and they add up to the files they describe.
#[test]
fn the_document_carries_the_groups() {
    let sandbox = Sandbox::new("json");
    sandbox.seed();
    let document = sandbox.run_json(&["gc", "--json"]);

    let groups = document["data"]["cache_groups"]
        .as_array()
        .unwrap_or_else(|| panic!("cache_groups: {document}"));
    let by_kind: Vec<(&str, u64, u64)> = groups
        .iter()
        .map(|group| {
            (
                group["kind"].as_str().unwrap_or_default(),
                group["files"].as_u64().unwrap_or(0),
                group["bytes"].as_u64().unwrap_or(0),
            )
        })
        .collect();
    assert_eq!(
        by_kind,
        [
            ("TensorRT indexes", 1, 5 * KIB),
            ("TensorRT wheel sizes", 1, KIB),
            ("manifests", 6, 60 * KIB),
        ],
        "sorted by kind, each with its count and total: {document}"
    );

    let from_files: u64 = document["data"]["caches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["bytes"].as_u64().unwrap_or(0))
        .sum();
    let from_groups: u64 = by_kind.iter().map(|(_, _, bytes)| bytes).sum();
    assert_eq!(
        from_files, from_groups,
        "one machine, one total: {document}"
    );
}
