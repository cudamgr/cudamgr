//! A TensorRT index already on disk answers when PyPI does not.
//!
//! The CUDA and cuDNN manifests have a disk fallback; the TensorRT index did not, so a machine
//! that had listed or planned a TensorRT merge could not repeat either action offline, and the
//! preview could not be run at all. The index is one HTML page of links with digests: small,
//! and the same thing the install would otherwise fetch again a second later.
//!
//! The mirror here is `pypi.invalid`, reserved by RFC 2606, so this costs one failed lookup
//! rather than a request to NVIDIA. The page is seeded by the test, so the versions under test
//! are the fixture's.

use std::path::{Path, PathBuf};

use cudamgr::install::tensorrt::{fetch_index, index_url};

/// A PEP 503 page with two wheels, the shape NVIDIA's index has.
///
/// Every artifact is an `<a href>` whose target carries `#sha256=`, and both the name and the
/// digest are what the parser checks before a link becomes a download.
fn page(versions: &[&str]) -> String {
    let digest = "01".repeat(32);
    let mut html = String::from("<html><body>\n");
    for version in versions {
        html.push_str(&format!(
            "<a href=\"tensorrt_cu12_libs-{version}-py3-none-manylinux_2_28_x86_64.whl#sha256={digest}\">\
             tensorrt_cu12_libs-{version}-py3-none-manylinux_2_28_x86_64.whl</a><br/>\n"
        ));
    }
    html.push_str("</body></html>\n");
    html
}

struct Sandbox {
    home: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let home = std::env::temp_dir().join(format!(
            "cudamgr-tensorrt-offline-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cudamgr/cache")).expect("home");
        Self { home }
    }

    fn root(&self) -> PathBuf {
        self.home.join(".cudamgr")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// The process has one state root and one mirror setting, so these tests take turns.
static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn exclusive() -> tokio::sync::MutexGuard<'static, ()> {
    ENV_LOCK.lock().await
}

fn set_state_root(home: &Path) {
    std::env::set_var("CUDAMGR_HOME", home.join(".cudamgr"));
    std::env::set_var("HOME", home);
    std::env::set_var("USERPROFILE", home);
    std::env::set_var("CUDAMGR_PYPI_MIRROR", "https://pypi.invalid");
}

#[tokio::test]
async fn a_cached_index_answers_when_pypi_does_not() {
    let sandbox = Sandbox::new("fallback");
    let _guard = exclusive().await;
    set_state_root(&sandbox.home);

    // The cache path is the one the fetcher writes, derived from its own naming: seed it by
    // asking for the path first, which is why this test asserts on the write as well.
    let path = cudamgr::install::tensorrt::index_cache_path(12).expect("a cache path");
    std::fs::create_dir_all(path.parent().expect("parent")).expect("cache dir");
    std::fs::write(&path, page(&["11.5.0.63", "11.4.0.40"])).expect("seed index");

    let client = cudamgr::install::downloader::build_client().expect("client");
    let wheels = fetch_index(&client, 12)
        .await
        .expect("the cached index has to answer");

    assert_eq!(
        wheels.first().map(|wheel| wheel.version.as_str()),
        Some("11.5.0.63"),
        "newest first, from the page on disk"
    );
    assert!(
        path.starts_with(sandbox.root()),
        "and the cache lives under the state root: {}",
        path.display()
    );
}

/// A cache that has never been written is still an error that says what failed.
///
/// The fallback must not become "no packages for this major": that answer is a real answer for
/// a major NVIDIA does not build for, and an empty list here would resolve to a plan for
/// nothing.
#[tokio::test]
async fn without_a_cached_copy_the_fetch_still_fails() {
    let sandbox = Sandbox::new("nocache");
    let _guard = exclusive().await;
    set_state_root(&sandbox.home);

    let client = cudamgr::install::downloader::build_client().expect("client");
    let error = fetch_index(&client, 12)
        .await
        .expect_err("nothing cached, nothing fetched, so nothing to answer");

    let text = error.to_string();
    assert!(
        text.contains("TensorRT index"),
        "the sentence names the thing that failed: {text}"
    );
    assert!(
        text.contains(&index_url(12).expect("url")),
        "and the URL it could not reach: {text}"
    );
}

/// A 404 is an answer, not a failure: NVIDIA does not build every major.
///
/// The first version of this cache must not turn "no packages" into "network unreachable",
/// which is why the offline case is checked with an empty cache above and this one is not.
#[tokio::test]
async fn an_unreachable_index_is_not_reported_as_no_packages() {
    let sandbox = Sandbox::new("empty");
    let _guard = exclusive().await;
    set_state_root(&sandbox.home);

    let client = cudamgr::install::downloader::build_client().expect("client");
    let error = fetch_index(&client, 11)
        .await
        .expect_err("no cache and no network is a failure");

    assert!(
        !error.to_string().contains("listed no files"),
        "an unreachable mirror is not an empty index: {error}"
    );
}
