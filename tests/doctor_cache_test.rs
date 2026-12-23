//! `doctor` counts the cache too, so the two commands that report reclaimable bytes agree.
//!
//! `gc` learned to name `<root>/cache` in `0.84.0`. `doctor`'s `Reclaimable:` line still summed
//! only the archives and the partial downloads, so on the same machine the two commands printed
//! different totals: exactly the drift `0.71.0` fixed for partial downloads and `0.74.0` fixed
//! for the toolkit rows. The figure is now one walk, read by one sentence, printed by one
//! function.
//!
//! The fixture writes cache files of known size and asks both commands the same question.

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
            std::env::temp_dir().join(format!("cudamgr-doctor-cache-{}-{tag}", std::process::id()));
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

        for (name, bytes) in [
            ("manifests/redistrib_12.6.3.json", 40 * KIB),
            ("manifests/cudnn_redistrib_9.17.1.json", 30 * KIB),
            ("tensorrt_cu12_libs.index.html", 20 * KIB),
            ("tensorrt_cu12_libs.sizes.json", 10 * KIB),
        ] {
            std::fs::write(
                home.join(".cudamgr/cache").join(name),
                vec![b'x'; bytes as usize],
            )
            .expect(name);
        }
        Self { home }
    }

    fn root(&self) -> PathBuf {
        self.home.join(".cudamgr")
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

/// The reclaimable sentence in `doctor` names the cache, with the flag that would take it.
#[test]
fn the_summary_counts_the_cache() {
    let sandbox = Sandbox::new("summary");
    let printed = text(&sandbox.run(&["doctor"]));

    assert!(
        printed.contains("100.0 KB in cached manifests and indexes"),
        "the four files the fixture wrote, in the unit measured:\n{printed}"
    );
    assert!(
        printed.contains("--include-caches"),
        "and the flag that would free them:\n{printed}"
    );
}

/// Both views print the same sentence, which the parity test over toolkits also holds.
#[test]
fn the_verbose_view_says_the_same() {
    let sandbox = Sandbox::new("verbose");
    let line = |printed: &str| {
        printed
            .lines()
            .map(str::trim)
            .find(|line| line.contains("in cached manifests and indexes"))
            .map(str::to_string)
            .unwrap_or_else(|| panic!("no cache sentence in:\n{printed}"))
    };
    assert_eq!(
        line(&text(&sandbox.run(&["doctor"]))),
        line(&text(&sandbox.run(&["doctor", "--verbose"]))),
        "one machine, one sentence"
    );
}

/// `doctor --json` and `gc --json` report the same cache bytes, because one walk feeds both.
#[test]
fn both_documents_carry_the_same_number() {
    let sandbox = Sandbox::new("json");
    let doctor = sandbox.run_json(&["doctor", "--json"]);
    let gc = sandbox.run_json(&["gc", "--json"]);

    let from_doctor = doctor["data"]["cache_bytes"]
        .as_u64()
        .unwrap_or_else(|| panic!("cache_bytes: {doctor}"));
    let from_gc: u64 = gc["data"]["caches"]
        .as_array()
        .unwrap_or_else(|| panic!("caches: {gc}"))
        .iter()
        .map(|item| item["bytes"].as_u64().unwrap_or(0))
        .sum();

    assert_eq!(from_doctor, 100 * KIB, "{doctor}");
    assert_eq!(
        from_doctor, from_gc,
        "the two commands print one machine: {doctor} / {gc}"
    );
}

/// A machine with no cache does not get a sentence about it.
#[test]
fn no_cache_no_sentence() {
    let sandbox = Sandbox::new("empty");
    std::fs::remove_dir_all(sandbox.root().join("cache")).expect("remove cache");

    let printed = text(&sandbox.run(&["doctor"]));
    assert!(
        !printed.contains("in cached manifests and indexes"),
        "nothing cached, nothing to say:\n{printed}"
    );
}
