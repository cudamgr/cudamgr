//! A cuDNN manifest already on disk answers when NVIDIA's index does not.
//!
//! The CUDA path has had this since the offline manifest cache landed: the map to the bytes is
//! cached, so a machine that downloaded a toolkit can still install it later. cuDNN's fetcher
//! did not, so a 700 MB add-on failed with "Fetch cuDNN manifest" on a flaky network even
//! though the same manifest had been read minutes before, and a preview could not be run at
//! all without a network.
//!
//! The mirror here is `mirror.invalid`, reserved by RFC 2606: one failed lookup, no request to
//! NVIDIA. The cache is seeded by the test, so the bytes under test are the fixture's.

use std::path::{Path, PathBuf};

use cudamgr::install::cudnn::get_cudnn_manifest;

const MIB: u64 = 1024 * 1024;

/// A manifest shaped like `redistrib_9.17.1.json`, with one `cuda12` artifact per platform.
fn manifest(version: &str, size_bytes: u64) -> serde_json::Value {
    let digest = "cd".repeat(32);
    serde_json::json!({
        "release_date": "2026-12-01",
        "cudnn": {
            "version": version,
            "cuda_variant": ["cuda12", "cuda13"],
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
    })
}

struct Sandbox {
    home: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let home = std::env::temp_dir().join(format!(
            "cudamgr-cudnn-offline-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/cache/manifests")).expect("home");
        Self { home }
    }

    fn cache_dir(&self) -> PathBuf {
        self.home.join(".cudamgr/cache/manifests")
    }

    /// Seed the cache the fetcher falls back to, at the path its own naming uses.
    fn seed(&self, version: &str, size_bytes: u64) -> PathBuf {
        let path = self
            .cache_dir()
            .join(format!("cudnn_redistrib_{version}.json"));
        std::fs::write(
            &path,
            serde_json::to_string(&manifest(version, size_bytes)).expect("manifest json"),
        )
        .expect("seed manifest");
        path
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// The process has one state root, so these tests take turns.
///
/// `CUDAMGR_HOME` is read when the config is loaded, and Rust runs the tests in a binary on
/// parallel threads: without this, one test's sandbox can answer another's cache lookup. That
/// is what happened on the first run of this file, and it is the same class of race as the
/// shared-root tests in `docs/kb/testing.md`.
/// Async, because the guard is held across the fetch: a `std::sync::Mutex` held over an
/// `.await` is the lint `await_holding_lock`, and it is right, since the fetch can be waiting on
/// a socket while another test waits for this lock.
static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn exclusive() -> tokio::sync::MutexGuard<'static, ()> {
    ENV_LOCK.lock().await
}

/// `CUDAMGR_HOME` is read when the config is loaded, so the process has one state root and the
/// tests in this file take turns.
fn set_state_root(home: &Path) {
    std::env::set_var("CUDAMGR_HOME", home.join(".cudamgr"));
    std::env::set_var("HOME", home);
    std::env::set_var("USERPROFILE", home);
    std::env::set_var("CUDAMGR_MIRROR", "https://mirror.invalid");
}

#[tokio::test]
async fn a_cached_manifest_answers_when_the_index_does_not() {
    let sandbox = Sandbox::new("fallback");
    let _guard = exclusive().await;
    set_state_root(&sandbox.home);
    sandbox.seed("9.17.1", 700 * MIB);

    let client = cudamgr::install::downloader::build_client().expect("client");
    let manifest = get_cudnn_manifest("9.17.1", &client)
        .await
        .expect("the cached manifest has to answer");

    assert_eq!(
        manifest["cudnn"]["version"], "9.17.1",
        "the document came from the cache: {manifest}"
    );
}

/// A cache that has never been written is still an error that says what failed.
///
/// The fallback must not turn "no manifest" into an empty document: a plan built from nothing
/// would download nothing and report success.
#[tokio::test]
async fn without_a_cached_copy_the_fetch_still_fails() {
    let sandbox = Sandbox::new("nocache");
    let _guard = exclusive().await;
    set_state_root(&sandbox.home);

    let client = cudamgr::install::downloader::build_client().expect("client");
    let error = get_cudnn_manifest("9.17.2", &client)
        .await
        .expect_err("nothing cached, nothing fetched, so nothing to answer");

    let text = error.to_string();
    assert!(
        text.to_lowercase().contains("manifest"),
        "the sentence names the thing that failed: {text}"
    );
}
