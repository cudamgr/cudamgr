//! `cudamgr bugreport` has to be safe to paste in public.
//!
//! A bug report needs the machine's facts, and those facts are the things people
//! do not want to publish: a home directory with their name in it, a proxy URL
//! with a password, a username in every path. Asking a reporter to redact by hand
//! produces either a report too vague to act on or a credential in a public
//! tracker, so the redaction is code and these tests are its contract.
//!
//! Every test here spawns the real binary with an environment whose home, username
//! and proxy password are known, then asserts those strings are absent from what
//! it printed. The unit tests in `src/cli/bugreport.rs` cover the shapes; these
//! cover the wiring, because a correct redactor that is not called is the failure
//! mode that matters.

#![cfg(unix)]

use std::path::PathBuf;
use std::process::{Command, Output};

const SECRET: &str = "s3cret-hunter2";

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("cudamgr-bug-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // The home directory deliberately carries a name a human would not want
        // published, because that is what the redaction is for.
        std::fs::create_dir_all(root.join("alice-home/versions")).expect("home");
        let registry = format!(
            r#"{{"versions":[{{"version":"12.6.3","install_path":"{}","is_active":true,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}}],"active_version":"12.6.3"}}"#,
            root.join("alice-home/versions/12.6.3").display()
        );
        std::fs::write(root.join("alice-home/registry.json"), registry).expect("registry");
        Self { root }
    }

    fn home(&self) -> PathBuf {
        self.root.join("alice-home")
    }

    fn run(&self, args: &[&str]) -> Output {
        cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", self.home())
            .env("HOME", self.home())
            .env("USER", "alice")
            .env(
                "HTTPS_PROXY",
                format!("http://alice:{SECRET}@corp-proxy:3128"),
            )
            .env_remove("CUDAMGR_JSON")
            .current_dir(&self.root)
            .output()
            .expect("run cudamgr")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

#[test]
fn the_report_contains_no_home_directory_username_or_proxy_password() {
    let sandbox = Sandbox::new("secrets");
    let output = sandbox.run(&["bugreport"]);
    assert!(output.status.success(), "{}", stdout_of(&output));
    let report = stdout_of(&output);

    assert!(!report.contains(SECRET), "the proxy password survived");
    assert!(
        !report.contains("alice-home"),
        "the home directory survived: {}",
        report
            .lines()
            .find(|line| line.contains("alice-home"))
            .unwrap_or("")
    );
    assert!(!report.contains("/home/alice"), "a /home path survived");
    assert!(!report.contains("alice:"), "proxy credentials survived");
    assert!(
        report.contains('~'),
        "the home directory should be replaced with a tilde, not deleted"
    );
}

/// The sections are the documented `--json` contracts, not a second rendering.
#[test]
fn the_report_carries_the_three_json_contracts() {
    let sandbox = Sandbox::new("sections");
    let report = stdout_of(&sandbox.run(&["bugreport"]));

    for heading in [
        "#### cudamgr doctor --json",
        "#### cudamgr list --json",
        "#### cudamgr current --json",
    ] {
        assert!(report.contains(heading), "missing {heading}");
    }
    for key in [
        "\"schema_version\"",
        "\"compatibility_status\"",
        "\"path_shadow\"",
    ] {
        assert!(report.contains(key), "missing {key} in the report");
    }
    assert!(
        report.contains("Nothing was uploaded"),
        "the report has to say it is not a transmission: {report}"
    );
}

#[test]
fn json_is_one_document_and_marks_the_report_as_not_uploaded() {
    let sandbox = Sandbox::new("json");
    let output = sandbox.run(&["bugreport", "--json"]);
    assert!(output.status.success(), "{}", stdout_of(&output));

    let document: serde_json::Value =
        serde_json::from_str(&stdout_of(&output)).expect("exactly one JSON document");
    assert_eq!(document["command"], "bugreport");
    assert_eq!(document["data"]["uploaded"], false);
    assert_eq!(document["data"]["redactions_applied"], true);
    let report = document["data"]["report"]
        .as_str()
        .expect("the report is a string");
    assert!(!report.contains(SECRET));
}

/// `--output` writes the file and prints a sentence, not a stray JSON envelope.
#[test]
fn writing_to_a_file_prints_a_sentence_in_prose_mode() {
    let sandbox = Sandbox::new("output");
    let path = sandbox.root.join("report.md");
    let output = sandbox.run(&["bugreport", "--output", path.to_str().expect("utf8 path")]);
    assert!(output.status.success(), "{}", stdout_of(&output));

    let printed = stdout_of(&output);
    assert!(
        !printed.contains('{'),
        "prose mode printed a JSON envelope: {printed}"
    );
    assert!(printed.contains("Nothing was uploaded"), "{printed}");

    let written = std::fs::read_to_string(&path).expect("the file exists");
    assert!(written.contains("### CudaMgr bug report"), "{written}");
    assert!(!written.contains(SECRET), "the file leaked the password");

    let json = sandbox.run(&[
        "bugreport",
        "--output",
        path.to_str().expect("utf8 path"),
        "--json",
    ]);
    let document: serde_json::Value =
        serde_json::from_str(&stdout_of(&json)).expect("one JSON document");
    assert_eq!(document["data"]["uploaded"], false);
    assert!(document["data"]["bytes"].as_u64().unwrap_or(0) > 100);
}

/// A directory that does not exist is a refusal, not a panic and not a file at a
/// surprising place.
#[test]
fn a_missing_output_directory_is_named() {
    let sandbox = Sandbox::new("missing-dir");
    let path = sandbox.root.join("nope/report.md");
    let output = sandbox.run(&["bugreport", "--output", path.to_str().expect("utf8 path")]);

    assert!(!output.status.success(), "{}", stdout_of(&output));
    let text = format!(
        "{}{}",
        stdout_of(&output),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(text.contains("No directory at"), "{text}");
}
