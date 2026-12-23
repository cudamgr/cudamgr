//! An install on a machine with no network, using what the machine already has.
//!
//! The point of `download` followed by `install` is a machine that cannot reach
//! NVIDIA when it installs: a build box behind a proxy, an air-gapped runner, a
//! laptop on a plane. The bytes were already on disk after 0.22.0, but the
//! *manifest* was not, and the manifest is the map that names every artifact and
//! its digest. Without it the install failed before it looked at a single file.
//!
//! These tests prove the plumbing without the network. `CUDAMGR_MIRROR` points at
//! a closed port, so every fetch fails immediately and deterministically, and the
//! only way a cached manifest can be used is the fallback being wired correctly.
//! The full offline install (real archives, real digests) is measured in
//! `docs/kb/install-pipeline.md` and cannot live here: it needs a 200 MB fixture.
//!
//! It also records a real bug: the first version of the fallback used `?` inside
//! the fetch chain, so a connection error returned from the function before the
//! cache was ever read. The unreachable-mirror case below failed exactly as it had
//! before the feature existed, which is why this test uses an unreachable mirror
//! rather than a unit test of the reader.
//!
//! The same shape covers `list --available` as of 0.25.0. Without a cache it
//! answers from the table compiled into this binary, which stops at the day the
//! binary was built: measured on this host, the live index named 24 installable
//! versions and the built-in table named 33 including ones with no redist manifest
//! at all. With a cached page, an offline `list --available` names what NVIDIA
//! published and says how old the copy is.

#![cfg(unix)]

use std::path::PathBuf;
use std::process::{Command, Output};

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("cudamgr-offline-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("cache/manifests")).expect("manifests");
        std::fs::create_dir_all(root.join("downloads")).expect("downloads");
        std::fs::write(
            root.join("registry.json"),
            r#"{"versions":[],"active_version":null}"#,
        )
        .expect("registry");
        Self { root }
    }

    /// A manifest with no artifact for this host, so the install gets past the
    /// fetch and stops at the honest "lists no artifacts" answer.
    fn manifest_without_this_platform(&self, version: &str) {
        let body = format!(
            r#"{{"release_label":"{version}","cuda_cudart":{{"windows-x86_64":{{"relative_path":"cuda_cudart/windows-x86_64/x.zip","sha256":"00","size":1}}}}}}"#
        );
        std::fs::write(
            self.root
                .join(format!("cache/manifests/redistrib_{version}.json")),
            body,
        )
        .expect("manifest");
    }

    /// The page `list --available` fetches, reduced to the links it parses.
    fn version_index(&self, versions: &[&str]) -> &Self {
        let body: String = versions
            .iter()
            .map(|v| format!("<a href=\"redistrib_{v}.json\">redistrib_{v}.json</a>\n"))
            .collect();
        std::fs::write(self.root.join("cache/version-index.json"), body).expect("version index");
        self
    }

    fn run(&self, args: &[&str]) -> Output {
        cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", &self.root)
            // A closed port: the fetch fails at the socket, not at DNS, so the
            // test does not depend on how an unresolvable name behaves.
            .env("CUDAMGR_MIRROR", "https://127.0.0.1:1")
            .env_remove("CUDAMGR_JSON")
            .output()
            .expect("run cudamgr")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn combined(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn a_cached_manifest_is_used_when_the_index_is_unreachable() {
    let sandbox = Sandbox::new("cached");
    sandbox.manifest_without_this_platform("11.8.0");

    let output = sandbox.run(&["install", "11.8.0", "--minimal", "--yes"]);
    let text = combined(&output);

    assert!(
        text.contains("using the cached manifest for 11.8.0"),
        "the fallback must say it happened: {text}"
    );
    // Since 0.63.0 a manifest that resolved and has no entry for this host is
    // answered with the platform it does publish, not with "lists no artifacts".
    // The fixture carries `windows-x86_64` only, so that is the key the sentence
    // has to name whatever host this runs on.
    assert!(
        text.contains("publishes no build for"),
        "the cached manifest was read and understood, which is the whole test: {text}"
    );
    assert!(
        text.contains("It lists: windows-x86_64"),
        "the platforms the manifest does carry are the answer to why: {text}"
    );
    assert!(
        !text.contains("Fetch manifest"),
        "a connection error means the fallback never ran: {text}"
    );
}

#[test]
fn with_no_cached_manifest_the_network_error_is_still_the_answer() {
    let sandbox = Sandbox::new("uncached");

    let output = sandbox.run(&["install", "11.8.0", "--minimal", "--yes"]);
    let text = combined(&output);

    assert!(!output.status.success(), "{text}");
    assert!(
        text.contains("Fetch manifest"),
        "nothing was cached, so the real failure is the one to report: {text}"
    );
    assert!(
        !text.contains("using the cached manifest"),
        "and nothing may claim a cache that does not exist: {text}"
    );
}

#[test]
fn a_cached_version_index_is_used_when_the_index_is_unreachable() {
    let sandbox = Sandbox::new("index-cached");
    // Deliberately not a version the built-in registry can produce from the same
    // run, so the assertion cannot pass on the fallback table by accident.
    sandbox.version_index(&["13.5.1", "12.6.3"]);

    let output = sandbox.run(&["list", "--available"]);
    let text = combined(&output);

    assert!(output.status.success(), "{text}");
    assert!(text.contains("13.5"), "the cached page was read: {text}");
    assert!(
        text.contains("12.6"),
        "every release in the page, not one: {text}"
    );
    assert!(
        text.contains("cached NVIDIA release index"),
        "a cached list has to say it is a cached list: {text}"
    );
    assert!(
        text.contains("network unreachable"),
        "and why it is being used: {text}"
    );
    assert!(
        !text.contains("built-in registry"),
        "the built-in table is the last resort, not this: {text}"
    );
}

#[test]
fn without_a_cached_index_the_builtin_table_still_says_why() {
    let sandbox = Sandbox::new("index-uncached");

    let output = sandbox.run(&["list", "--available"]);
    let text = combined(&output);

    assert!(output.status.success(), "{text}");
    assert!(text.contains("built-in registry (offline)"), "{text}");
    assert!(
        text.contains("Fetch version index"),
        "the cause is printed, so an unreachable mirror is not mistaken for no releases: {text}"
    );
    assert!(
        !text.contains("cached NVIDIA release index"),
        "nothing was cached, so nothing may claim it: {text}"
    );
}
