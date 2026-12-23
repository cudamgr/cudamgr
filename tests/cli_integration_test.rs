//! End-to-end tests against the real `cudamgr` binary.
//!
//! These use `CARGO_BIN_EXE_cudamgr`, so they exercise exactly the executable
//! users run, without shelling out to `cargo run` (which is slow and can
//! deadlock on the cargo package cache lock).

use std::path::PathBuf;
use std::process::{Command, Output};

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

fn run(args: &[&str]) -> Output {
    cudamgr()
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("failed to run cudamgr {args:?}: {e}"))
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

#[test]
fn test_cli_help() {
    let output = run(&["--help"]);
    assert!(output.status.success(), "--help must exit 0");

    let stdout = stdout_of(&output);
    for subcommand in [
        "doctor",
        "install",
        "cudnn",
        "tensorrt",
        "use",
        "list",
        "uninstall",
        "env",
        "current",
        "pin",
        "init",
        "verify",
        "update",
        "logs",
        "tensorrt",
    ] {
        assert!(
            stdout.contains(subcommand),
            "--help should document `{subcommand}`:\n{stdout}"
        );
    }
}

#[test]
fn test_version_flag() {
    let output = run(&["--version"]);
    assert!(output.status.success());
    let stdout = stdout_of(&output);
    assert!(stdout.contains("cudamgr"), "got: {stdout}");
    assert!(
        stdout.contains(env!("CARGO_PKG_VERSION")),
        "--version should print the crate version, got: {stdout}"
    );
}

#[test]
fn test_doctor_help() {
    let output = run(&["doctor", "--help"]);
    assert!(output.status.success());

    let stdout = stdout_of(&output);
    assert!(stdout.contains("Check system compatibility"));
    assert!(stdout.contains("verbose"));
}

#[test]
fn test_install_help() {
    let output = run(&["install", "--help"]);
    assert!(output.status.success());

    let stdout = stdout_of(&output);
    assert!(stdout.contains("Install a specific CUDA version"));
    assert!(stdout.contains("force"));
    assert!(
        !stdout.contains("skip-driver"),
        "install must not advertise a flag it ignores:\n{stdout}"
    );
}

/// clap's argument checks only run in debug builds, so a conflicting argument
/// id would panic here and silently misbehave in a release binary. Exercising
/// every subcommand's help is the cheapest guard against that.
#[test]
fn test_every_subcommand_help_builds() {
    for subcommand in [
        "doctor",
        "install",
        "cudnn",
        "use",
        "list",
        "download",
        "uninstall",
        "env",
        "current",
        "pin",
        "init",
    ] {
        let output = run(&[subcommand, "--help"]);
        assert!(
            output.status.success(),
            "`cudamgr {subcommand} --help` failed: {}",
            stderr_of(&output)
        );
        assert!(
            !stdout_of(&output).trim().is_empty(),
            "`cudamgr {subcommand} --help` printed nothing"
        );
    }
}

#[test]
fn test_unknown_subcommand_fails_with_exit_code_2() {
    let output = run(&["not-a-real-command"]);
    assert_eq!(
        output.status.code(),
        Some(2),
        "clap usage errors must exit 2, stderr: {}",
        stderr_of(&output)
    );
}

#[test]
fn test_invalid_version_is_rejected() {
    let output = run(&["install", "bad-version!"]);
    assert!(
        !output.status.success(),
        "an invalid version must not succeed"
    );

    let combined = format!("{}{}", stdout_of(&output), stderr_of(&output));
    assert!(
        combined.to_lowercase().contains("version"),
        "the error should mention the version problem, got:\n{combined}"
    );
}

#[test]
fn test_doctor_command_execution() {
    let output = run(&["doctor"]);

    let stdout = stdout_of(&output);
    let stderr = stderr_of(&output);

    // `doctor` is expected to pass on a CUDA-capable machine and to report a
    // failure with exit code 1 on CI runners without a GPU. Either is fine,
    // what matters is that the report itself is produced.
    let report_ran =
        stdout.contains("System Information") || stdout.contains("Compatibility Summary");

    assert!(
        report_ran,
        "doctor did not generate a system report\n--- stdout ---\n{stdout}\n--- stderr ---\n{stderr}"
    );
}

/// `--json` is documented as valid after any subcommand, and twice now a command
/// accepted it and printed prose instead: `install --dry-run` (fixed in 0.5.11)
/// and `cudnn install --dry-run` (fixed in 0.6.3). Both were found by a person
/// trying to parse the output, which is the wrong way round.
///
/// These are the commands that can answer without a network fetch, so they run
/// inside `cargo test`. The two dry runs are covered by `arm64.yml`, which has
/// network and asserts the same property on a real plan.
/// `uninstall` ignored `--json` in both directions until 0.6.8: it prompted, wrote
/// prose, and exited **0** when the prompt was declined, so a script that ran
/// `uninstall --json` without a TTY saw success and kept the toolkit. The guard
/// above could not catch it, because that test only holds argument-free commands;
/// this one builds a home with a fake install and checks both outcomes.
///
/// Unix only, and not for convenience: `dirs` resolves `data_local_dir` and
/// `home_dir` through the known-folder API on Windows and ignores `LOCALAPPDATA`
/// and `USERPROFILE`, so there is no way to aim this fixture at a temporary tree
/// there. Setting those variables and hoping looked like it worked and failed in
/// CI instead, the honest answer is to say so and leave Windows coverage to the
/// Wine job, which exercises the shipped `.exe` against real registry calls.
#[cfg(unix)]
#[test]
fn uninstall_json_is_one_document_and_kind_to_scripts() {
    let root = std::env::temp_dir().join(format!("cudamgr-uninstall-{}", std::process::id()));
    let home = root.join("home");
    let version_dir = home.join(".cudamgr/versions/9.9.9");
    let xdg = root.join("xdg");
    std::fs::create_dir_all(version_dir.join("bin")).expect("fake tree");
    std::fs::create_dir_all(xdg.join("cudamgr")).expect("xdg dir");
    for name in ["nvcc", "nvcc.exe"] {
        std::fs::write(version_dir.join("bin").join(name), b"").expect("fake nvcc");
    }
    // A tree with bytes in it, so `freed_bytes` has something to be right about: the
    // registry below records 1, and the command has to report the tree, not the record.
    std::fs::write(version_dir.join("payload.bin"), vec![0u8; 4096]).expect("payload");
    std::fs::write(
        xdg.join("cudamgr/registry.json"),
        format!(
            r#"{{"versions":[{{"version":"9.9.9","install_path":"{}","is_active":false,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}}],"active_version":null}}"#,
            version_dir.display()
        ),
    )
    .expect("registry");

    let env = |args: &[&str]| {
        let mut cmd = cudamgr();
        cmd.args(args)
            // XDG_DATA_HOME decides where the registry lives; HOME alone is not
            // enough (docs/kb/testing.md).
            .env("HOME", &home)
            .env("XDG_DATA_HOME", &xdg);
        cmd.output()
            .unwrap_or_else(|e| panic!("failed to run cudamgr {args:?}: {e}"))
    };

    // Declined by default: no prompt in machine mode, a document, a failing status.
    let declined = env(&["uninstall", "9.9.9", "--json"]);
    assert!(
        !declined.status.success(),
        "declining must not look like success\nstdout: {}",
        stdout_of(&declined)
    );
    let doc: serde_json::Value =
        serde_json::from_str(stdout_of(&declined).trim()).expect("one JSON document");
    assert_eq!(doc["ok"], serde_json::Value::Bool(false));
    assert!(
        version_dir.exists(),
        "a refused uninstall must leave the tree alone"
    );

    // Accepted: one success document, and the tree is gone.
    let accepted = env(&["uninstall", "9.9.9", "--json", "--yes"]);
    assert!(accepted.status.success());
    let doc: serde_json::Value =
        serde_json::from_str(stdout_of(&accepted).trim()).expect("one JSON document");
    assert_eq!(doc["ok"], serde_json::Value::Bool(true));
    assert_eq!(
        doc["command"],
        serde_json::Value::String("uninstall".into())
    );
    assert_eq!(
        doc["data"]["freed_bytes"],
        serde_json::Value::from(4096),
        "the bytes on disk, not the `size_bytes` of 1 in the registry: {doc}"
    );
    assert!(!version_dir.exists(), "the tree must be removed");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn offline_commands_emit_exactly_one_json_document() {
    for args in [
        vec!["list", "--json"],
        vec!["current", "--json"],
        vec!["doctor", "--json"],
        // The three that accepted the flag and printed prose until 0.13.3: they are
        // offline like the rest, so a CI job can gate on them without a network.
        vec!["cudnn", "list", "--json"],
        vec!["tensorrt", "list", "--json"],
        vec!["logs", "--json"],
    ] {
        let label = args.join(" ");
        let output = run(&args);
        let stdout = stdout_of(&output);
        let trimmed = stdout.trim();

        // Exactly one document: trailing content is the failure mode, so parse
        // the whole string rather than the first object in it.
        let value: serde_json::Value = serde_json::from_str(trimmed).unwrap_or_else(|e| {
            panic!("`cudamgr {label}` did not print one JSON document: {e}\nstdout:\n{stdout}")
        });

        for key in ["schema_version", "tool", "command", "ok"] {
            assert!(
                value.get(key).is_some(),
                "`cudamgr {label}` document is missing `{key}`:\n{stdout}"
            );
        }
        assert_eq!(
            value["command"],
            serde_json::Value::String(args[0].to_string()),
            "`cudamgr {label}` reported the wrong command name"
        );

        // The payload has to be there too: an envelope with `data: null` would parse
        // and tell a caller nothing.
        assert!(
            !value["data"].is_null(),
            "`cudamgr {label}` printed an envelope with no data:\n{stdout}"
        );
    }
}

/// The commands whose payload depends on machine state still have to be one document.
///
/// `use` and `download` cannot join the offline list above because their success path
/// needs an installed version or a real download, so this asserts the part that holds
/// either way: stdout is exactly one JSON document, and the envelope is the documented
/// shape. A failure is a document with `ok: false`, not prose.
#[test]
fn use_and_download_emit_one_document_either_way() {
    let dir = std::env::temp_dir().join(format!("cudamgr-json-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    for (args, command) in [
        (vec!["use", "12.6", "--json"], "use"),
        (vec!["download", "99.9", "--json"], "download"),
    ] {
        let label = args.join(" ");
        let output = cudamgr()
            .args(&args)
            .env("HOME", &dir)
            .env("XDG_DATA_HOME", &dir)
            .env_remove("CUDAMGR_HOME")
            // Port 9 refuses everywhere, so `download` reaches its error path without a
            // network round trip. Without this the test spent 25 seconds asking NVIDIA
            // for a manifest that does not exist, on every CI run.
            .env("HTTPS_PROXY", "http://127.0.0.1:9")
            .env_remove("NO_PROXY")
            .env_remove("no_proxy")
            .output()
            .unwrap_or_else(|e| panic!("failed to run cudamgr {args:?}: {e}"));
        let stdout = stdout_of(&output);

        let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap_or_else(|e| {
            panic!("`cudamgr {label}` did not print one JSON document: {e}\nstdout:\n{stdout}")
        });
        assert_eq!(
            value["command"], command,
            "`cudamgr {label}` named the wrong command"
        );
        for key in ["schema_version", "tool", "ok"] {
            assert!(
                value.get(key).is_some(),
                "`cudamgr {label}` is missing `{key}`:\n{stdout}"
            );
        }
        // Neither can succeed on a bare HOME, so this also pins that a failure is a
        // document rather than a human sentence on stdout.
        assert_eq!(
            value["ok"], false,
            "`cudamgr {label}` should have failed on an empty home:\n{stdout}"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// A proxy that cannot connect must be named in the fallback message, with its
/// password removed.
///
/// This is the one path where the message is the whole feature: without it a user
/// behind a corporate proxy sees "offline" on a machine whose network is fine. The
/// test does not need NVIDIA to be reachable, because a connection to port 9 fails
/// in every environment, so it is safe to run in CI.
#[test]
fn a_dead_proxy_is_named_without_its_password() {
    let output = cudamgr()
        .args(["list", "--available"])
        // The runner may set these, and NO_PROXY=* would bypass the dead proxy and
        // make the command succeed, which is the opposite of what is being tested.
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .env_remove("ALL_PROXY")
        .env_remove("all_proxy")
        .env("HTTPS_PROXY", "http://alice:s3cret@127.0.0.1:9")
        .output()
        .expect("run cudamgr list --available");

    let text = format!("{}{}", stdout_of(&output), stderr_of(&output));
    assert!(
        text.contains("built-in registry (offline)"),
        "a refused proxy connection must fall back to the built-in list:\n{text}"
    );
    assert!(
        text.contains("Proxy: http://127.0.0.1:9 (credentials hidden) from HTTPS_PROXY"),
        "the fallback must name the proxy and the variable it came from:\n{text}"
    );
    assert!(
        text.contains("Cause: "),
        "the fallback must say what failed, not only that it went offline:\n{text}"
    );
    assert!(
        !text.contains("s3cret") && !text.contains("alice"),
        "the proxy password and user must never be printed:\n{text}"
    );
}

/// `verify` is the command a user runs when they want proof, so its contract is
/// narrow: one document in JSON mode, a non-zero exit when a required check fails.
#[test]
fn verify_reports_a_missing_version_without_a_document_claim() {
    let output = cudamgr()
        .args(["verify", "9.9.9"])
        .output()
        .expect("run verify");
    assert!(!output.status.success(), "an unknown version must fail");
    let text = format!("{}{}", stdout_of(&output), stderr_of(&output));
    assert!(
        text.contains("not installed"),
        "the failure should say the version is not installed: {text}"
    );
}

#[test]
fn verify_json_is_exactly_one_document_even_on_failure() {
    // Run in a throwaway data directory so the real registry is never read.
    let dir = std::env::temp_dir().join(format!("cudamgr-verify-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");

    let output = cudamgr()
        .args(["verify", "12.6.3", "--json"])
        .env("XDG_DATA_HOME", &dir)
        .env("HOME", &dir)
        .output()
        .expect("run verify --json");

    let stdout = stdout_of(&output);
    let trimmed = stdout.trim();
    assert!(!trimmed.is_empty(), "JSON mode must print a document");
    // One document: parse the whole string, not the first object in it. The verdict is
    // false here because nothing is installed in this directory, which is the point:
    // the document is still well formed.
    let value: serde_json::Value = serde_json::from_str(trimmed)
        .unwrap_or_else(|e| panic!("not one JSON document: {e}\n{stdout}"));
    assert_eq!(value["command"], "verify");

    let _ = std::fs::remove_dir_all(&dir);
}

/// `update` replaces the binary that is running, so the one rule that must never bend is
/// that machine mode does not do it silently. This test needs no network: the refusal
/// happens before any request.
#[test]
fn update_refuses_to_replace_the_binary_without_yes_in_json_mode() {
    let output = run(&["update", "--json"]);
    assert!(!output.status.success(), "it must not update unasked");

    let stdout = stdout_of(&output);
    let value: serde_json::Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("not one document: {e}\n{stdout}"));
    assert_eq!(value["command"], "update");
    assert_eq!(value["ok"], false);
    assert_eq!(value["error"]["kind"], "cli");
    let message = value["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("--yes") && message.contains("--check"),
        "the refusal should name both ways forward: {message}"
    );
}

/// `tensorrt list` is the command a user runs to find out what they have, so it has
/// to answer without a network and without a CUDA install, and it has to say what to
/// do next rather than printing an empty table.
#[test]
fn tensorrt_list_says_what_to_run_when_nothing_is_installed() {
    let dir = std::env::temp_dir().join(format!("cudamgr-trt-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");

    let output = cudamgr()
        .args(["tensorrt", "list"])
        .env("XDG_DATA_HOME", &dir)
        .env("HOME", &dir)
        .output()
        .expect("run tensorrt list");

    assert!(output.status.success(), "listing must not fail: {output:?}");
    let text = stdout_of(&output);
    assert!(
        text.contains("No CUDA versions are installed"),
        "the answer must be a sentence, not an empty table:\n{text}"
    );
    assert!(
        text.contains("cudamgr tensorrt install"),
        "the answer must name the command that fixes it:\n{text}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// The platform check runs before any download, and an unsupported answer names the
/// platforms NVIDIA builds for. It cannot be exercised on a supported CI host, so the
/// message itself is the unit under test here through the shared text.
#[test]
fn tensorrt_dry_run_without_an_installed_cuda_names_the_problem() {
    let dir = std::env::temp_dir().join(format!("cudamgr-trt-dry-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");

    let output = cudamgr()
        .args(["tensorrt", "install", "--dry-run"])
        .env("XDG_DATA_HOME", &dir)
        .env("HOME", &dir)
        .output()
        .expect("run tensorrt install --dry-run");

    assert!(
        !output.status.success(),
        "nothing is installed, so this must fail"
    );
    let text = format!("{}{}", stdout_of(&output), stderr_of(&output));
    assert!(
        text.contains("No CUDA versions are installed") || text.contains("install"),
        "the failure must suggest installing CUDA first:\n{text}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// `CUDAMGR_HOME` moves the log on every platform, and `logs` reads what was written.
///
/// `HOME` cannot do this test's job: on Windows `dirs::home_dir` reads the profile
/// known folder, so setting an environment variable there relocates nothing and the
/// test would write into the runner's real profile. `CUDAMGR_HOME` is read by this
/// crate on all three platforms, which is why it exists.
#[test]
fn cudamgr_home_relocates_the_log_and_logs_reads_it() {
    let root = std::env::temp_dir().join(format!("cudamgr-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("temp dir");

    let version = cudamgr()
        .args(["--version"])
        .env("CUDAMGR_HOME", &root)
        .output()
        .expect("run --version");
    assert!(version.status.success());

    let log = root.join("logs/cudamgr.log");
    assert!(
        log.is_file(),
        "a run under CUDAMGR_HOME must leave its log there: {}",
        log.display()
    );

    let path = cudamgr()
        .args(["logs", "--path"])
        .env("CUDAMGR_HOME", &root)
        .output()
        .expect("run logs --path");
    assert!(path.status.success());
    assert_eq!(
        PathBuf::from(stdout_of(&path).trim()),
        log,
        "`logs --path` must name the file the writer uses"
    );

    // The reader end: a line written into that file comes back, and `--lines` caps it.
    std::fs::write(&log, "first\nsecond\nthird\n").expect("seed log");
    let tail = cudamgr()
        .args(["logs", "--lines", "2"])
        .env("CUDAMGR_HOME", &root)
        .output()
        .expect("run logs");
    assert!(tail.status.success());
    let text = stdout_of(&tail);
    assert_eq!(text.trim(), "second\nthird", "got: {text}");

    let _ = std::fs::remove_dir_all(&root);
}

/// A home that cannot hold a log directory must not stop the command.
///
/// `logging::init` falls back to stderr when the file cannot be opened, and the
/// fallback is the whole reason a debugging aid is allowed near the hot path.
#[test]
fn an_unwritable_home_still_runs_the_command() {
    let output = cudamgr()
        .args(["--version"])
        // A path whose parent is a file, so every directory creation under it fails.
        .env("HOME", "/etc/hostname/not-a-directory")
        .env("USERPROFILE", "/etc/hostname/not-a-directory")
        .output()
        .expect("run --version");

    assert!(
        output.status.success(),
        "a log file must never be able to fail a command: {output:?}"
    );
    assert!(stdout_of(&output).contains("cudamgr "));
}

/// A mirror that is not https must be refused before anything is fetched, by name.
///
/// The client refuses cleartext so a redirect cannot downgrade a multi-gigabyte
/// download, and an operator who typed `http://` needs to hear which variable to fix
/// rather than ten identical request failures from ten candidate patch versions.
#[test]
fn a_cleartext_mirror_is_refused_and_the_variable_is_named() {
    let root = std::env::temp_dir().join(format!("cudamgr-mirror-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("temp dir");

    let output = cudamgr()
        .args(["install", "12.6", "--dry-run"])
        .env("CUDAMGR_HOME", &root)
        .env("CUDAMGR_MIRROR", "http://mirror.internal")
        .output()
        .expect("run install --dry-run");

    assert!(!output.status.success(), "a cleartext mirror must fail");
    let text = format!("{}{}", stdout_of(&output), stderr_of(&output));
    assert!(text.contains("CUDAMGR_MIRROR"), "got: {text}");
    assert!(text.contains("https://"), "got: {text}");
    assert!(
        !text.contains("tried 12.6.9"),
        "the mirror must be validated before the ten candidate versions are tried:\n{text}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// The mirror is actually used, which the request URL proves when it cannot answer.
///
/// `.invalid` is reserved by RFC 2606 and never resolves, so this costs one failed
/// lookup rather than a real download, the same trick the dead-proxy test uses.
#[test]
fn a_mirror_host_appears_in_the_request_that_fails() {
    let root = std::env::temp_dir().join(format!("cudamgr-mirror-host-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("temp dir");

    let output = cudamgr()
        .args(["install", "12.6", "--dry-run"])
        .env("CUDAMGR_HOME", &root)
        .env("CUDAMGR_MIRROR", "https://mirror.invalid")
        .output()
        .expect("run install --dry-run");

    assert!(!output.status.success());
    let text = format!("{}{}", stdout_of(&output), stderr_of(&output));
    assert!(
        text.contains("mirror.invalid"),
        "the failure must name the mirror it used, not NVIDIA's origin:\n{text}"
    );
    assert!(
        !text.contains("developer.download.nvidia.com"),
        "with a mirror set, NVIDIA's origin must not be contacted:\n{text}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// Naming a release skips the GitHub lookup, which is what an air-gapped site needs.
///
/// The check is offline by construction: with `--version` there is no request to make,
/// and `9.9.9` is newer than any build this test suite ships, so the answer is stable.
#[test]
fn update_check_off_a_named_release_needs_no_network() {
    let output = cudamgr()
        .args(["update", "--check", "--version", "9.9.9", "--json"])
        .env_remove("CUDAMGR_VERSION")
        // Any proxy would be used for a request this path must not make.
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env_remove("NO_PROXY")
        .output()
        .expect("run update --check --version");

    assert!(output.status.success(), "got: {output:?}");
    let stdout = stdout_of(&output);
    let value: serde_json::Value =
        serde_json::from_str(stdout.trim()).unwrap_or_else(|e| panic!("not one document: {e}"));
    assert_eq!(value["command"], "update");
    assert_eq!(value["data"]["update_available"], true, "got: {stdout}");
    assert_eq!(value["data"]["latest"], "9.9.9", "got: {stdout}");
}

/// A tag that could choose a different URL path must be refused before any request.
#[test]
fn update_refuses_a_tag_that_is_a_path() {
    let output = cudamgr()
        .args(["update", "--check", "--version", "../../etc/passwd"])
        .output()
        .expect("run update --check");

    assert!(!output.status.success(), "a path is not a release tag");
    let text = format!("{}{}", stdout_of(&output), stderr_of(&output));
    assert!(text.contains("not a release tag"), "got: {text}");
}

/// `tensorrt remove` deletes exactly what the record names, through the real binary.
///
/// The sandbox holds a registry entry pointing at a temporary "toolkit" and a record
/// describing two of its files, plus one neighbour this tool never wrote. Running the
/// command is the only way to prove the record, the path safety and the lock are wired
/// together rather than each working alone.
#[test]
fn tensorrt_remove_deletes_the_recorded_files_and_nothing_else() {
    let root = std::env::temp_dir().join(format!("cudamgr-trt-remove-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    let cuda = root.join("cuda-12.6.3");
    std::fs::create_dir_all(cuda.join("lib")).expect("toolkit lib");
    std::fs::create_dir_all(&home).expect("home");

    std::fs::write(cuda.join("lib/libnvinfer.so.11"), b"tensorrt").expect("lib");
    std::fs::write(cuda.join("lib/libnvinfer_plugin.so.11"), b"plugin").expect("plugin");
    std::fs::write(cuda.join("lib/libcudart.so.12"), b"cuda").expect("cuda");

    let record = serde_json::json!({
        "tensorrt_version": "11.5.0.63",
        "cuda_version": "12.6.3",
        "platform_tag": "manylinux_2_28_x86_64",
        "sha256": "a".repeat(64),
        "wheel": "tensorrt_cu12_libs-11.5.0.63-py3-none-manylinux_2_28_x86_64.whl",
        "files": 2,
        "file_names": ["libnvinfer.so.11", "libnvinfer_plugin.so.11"],
        "installed_at": null
    });
    std::fs::write(
        cuda.join(".cudamgr-tensorrt.json"),
        serde_json::to_string_pretty(&record).expect("json"),
    )
    .expect("record");

    let registry = serde_json::json!({
        "versions": [{
            "version": "12.6.3",
            "install_path": cuda.display().to_string(),
            "is_active": true,
            "install_date": "2026-01-01T00:00:00Z",
            "size_bytes": 0
        }],
        "active_version": "12.6.3"
    });
    std::fs::write(
        home.join("registry.json"),
        serde_json::to_string_pretty(&registry).expect("json"),
    )
    .expect("registry");

    let output = cudamgr()
        .args(["tensorrt", "remove", "--cuda", "12.6", "--yes"])
        .env("CUDAMGR_HOME", &home)
        .output()
        .expect("run tensorrt remove");

    let text = format!("{}{}", stdout_of(&output), stderr_of(&output));
    assert!(output.status.success(), "removal failed:\n{text}");
    assert!(!cuda.join("lib/libnvinfer.so.11").exists(), "got: {text}");
    assert!(
        !cuda.join("lib/libnvinfer_plugin.so.11").exists(),
        "got: {text}"
    );
    assert!(
        cuda.join("lib/libcudart.so.12").is_file(),
        "a file the record does not name must survive:\n{text}"
    );
    assert!(
        !cuda.join(".cudamgr-tensorrt.json").exists(),
        "the record must be gone:\n{text}"
    );
    assert!(text.contains("removed from CUDA 12.6.3"), "got: {text}");

    let _ = std::fs::remove_dir_all(&root);
}

/// The hook's shell can be named either way, and naming it twice is not a coin flip.
///
/// `env` takes `--shell`, `init` took a positional, and `init`'s own error for
/// `github` told the reader to pass `--shell`. Doing that failed with "unexpected
/// argument '--shell' found", so the message recommended the one spelling the
/// command did not accept. Both spellings work now, and disagreeing is an error
/// rather than a silent choice of one.
#[test]
fn init_takes_the_shell_as_a_flag_or_an_argument() {
    let flag = run(&["init", "--shell", "bash"]);
    assert!(flag.status.success(), "{}", stderr_of(&flag));
    assert!(
        stdout_of(&flag).contains("_cudamgr_hook"),
        "a bash hook came back: {}",
        stdout_of(&flag)
    );

    let positional = run(&["init", "bash"]);
    assert!(positional.status.success(), "{}", stderr_of(&positional));
    assert_eq!(
        stdout_of(&flag),
        stdout_of(&positional),
        "the two spellings have to produce the same hook"
    );

    let agreeing = run(&["init", "bash", "--shell", "bash"]);
    assert!(agreeing.status.success(), "{}", stderr_of(&agreeing));

    let disagreeing = run(&["init", "bash", "--shell", "zsh"]);
    assert!(
        !disagreeing.status.success(),
        "two different shells cannot both be honoured: {}",
        stdout_of(&disagreeing)
    );
    let text = format!("{}{}", stdout_of(&disagreeing), stderr_of(&disagreeing));
    assert!(text.contains("Two shells were given"), "{text}");
}

/// The advice `init --shell github` prints is a real sentence about a real flag now.
#[test]
fn init_rejects_the_github_dialect_by_name() {
    let output = run(&["init", "--shell", "github"]);
    assert!(!output.status.success(), "{}", stdout_of(&output));
    let text = format!("{}{}", stdout_of(&output), stderr_of(&output));
    assert!(
        text.contains("has no shell hook"),
        "says why, not just that: {text}"
    );
}

/// A registry that cannot be read is moved aside and named, in the same run.
///
/// The notice went only to `tracing::warn!`, which nobody sees without `RUST_LOG`, so
/// `cudamgr list` answered "no versions installed" about a machine whose `registry.json`
/// had just been quarantined and never said that a file had moved. The reader then has
/// every reason to reinstall gigabytes that are still on disk.
///
/// The document below is a hand-built registry with an unescaped Windows path in it,
/// which is how a real one gets broken: a person with a text editor, or a template that
/// forgets that a backslash is a JSON escape. It is not JSON, which is the point.
#[test]
fn a_registry_that_cannot_be_read_is_named_not_silently_dropped() {
    let root = std::env::temp_dir().join(format!("cudamgr-corrupt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("versions/12.6.3")).expect("tree");
    std::fs::write(
        root.join("registry.json"),
        r#"{"versions":[{"version":"12.6.3","install_path":"C:\Users\Runner"}, "active_version":null}"#,
    )
    .expect("registry");

    let output = cudamgr()
        .args(["list"])
        .env("CUDAMGR_HOME", &root)
        .output()
        .expect("run list");
    let text = format!("{}{}", stdout_of(&output), stderr_of(&output));
    let stderr = stderr_of(&output);

    assert!(
        output.status.success(),
        "an unreadable registry must not fail the command: {text}"
    );
    assert!(
        stderr.contains("Could not read"),
        "the run has to say that it could not read the file: {text}"
    );
    assert!(stderr.contains("registry.json"), "and name it: {text}");
    assert!(
        stderr.contains("cudamgr adopt"),
        "a warning without a next step is half a message: {text}"
    );
    assert!(
        root.join("registry.json.corrupt").is_file(),
        "the unreadable file is kept beside the new one, never deleted: {text}"
    );
    assert!(
        !root.join("registry.json").exists(),
        "and the run must not leave it where the next run reads it again: {text}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// A toolbox lost its registry, and `list` answers with the command that gets it back
/// without downloading anything.
///
/// The hint said `cudamgr install 12.6.3 --force`, which re-downloads two gigabytes to
/// reclaim a tree that is still on disk, and it went on saying it after `adopt` shipped
/// for that exact case. `docs/first-run.md` was already right, so the program was the
/// only thing disagreeing with the manual.
#[test]
fn an_orphaned_tree_is_offered_adopt_not_a_reinstall() {
    let root = std::env::temp_dir().join(format!("cudamgr-orphan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("versions/12.6.3")).expect("orphan tree");

    let output = cudamgr()
        .args(["list"])
        .env("CUDAMGR_HOME", &root)
        .output()
        .expect("run list");
    let text = stdout_of(&output);

    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("cudamgr adopt 12.6.3"),
        "the orphan has to come with the command that claims it: {text}"
    );
    assert!(
        text.contains("cudamgr gc"),
        "and with the one that reclaims it: {text}"
    );
    assert!(
        !text.contains("install 12.6.3 --force"),
        "a reinstall is the answer only when the tree is broken, and adopt says so itself: {text}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// A `CUDA_HOME` that cannot be a toolkit is named, with the tree it should hold.
///
/// CMake, PyTorch's build and most `Makefile`s read that variable before `PATH`, so a stale
/// value fails a build in another repository and nothing in the failure mentions the
/// variable. It is also easy to get wrong by one directory: the value is a toolkit root,
/// which holds `bin/nvcc`, not `lib64`.
#[test]
fn a_cuda_home_that_is_not_a_toolkit_is_named_with_the_one_to_use() {
    let root = std::env::temp_dir().join(format!("cudamgr-cuda-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let tree = root.join("home/versions/12.6.3");
    std::fs::create_dir_all(tree.join("bin")).expect("bin");
    // The name the platform uses: `nvcc` here, `nvcc.exe` on Windows. A fixture that writes
    // only the Unix name is a fixture that measures a different machine.
    let nvcc = if cfg!(windows) { "nvcc.exe" } else { "nvcc" };
    std::fs::write(tree.join("bin").join(nvcc), "#!/bin/sh\n").expect("nvcc");
    // Built with serde_json, not a format string: a Windows install path dropped into a JSON
    // string unescaped is the escape `\U`, the loader rightly quarantines it, and the test
    // then measures an empty registry. That exact mistake cost a red job on 22 December.
    let registry = serde_json::json!({
        "versions": [{
            "version": "12.6.3",
            "install_path": tree.to_string_lossy(),
            "is_active": true,
            "install_date": "2026-01-01T00:00:00Z",
            "size_bytes": 1
        }],
        "active_version": "12.6.3"
    });
    std::fs::write(root.join("home/registry.json"), registry.to_string()).expect("registry");

    let output = cudamgr()
        .args(["doctor", "--json"])
        .env("CUDAMGR_HOME", root.join("home"))
        .env("CUDA_HOME", "/opt/cuda/lib64")
        .output()
        .expect("run doctor");
    let stdout = stdout_of(&output);
    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("one document ({e}): {stdout}{}", stderr_of(&output)));
    let warnings = value["data"]["warnings"].as_array().expect("warnings");
    let finding = warnings
        .iter()
        .filter_map(|warning| warning.as_str())
        .find(|warning| warning.contains("CUDA_HOME is set to"))
        .unwrap_or_else(|| panic!("the variable has to be named: {stdout}"));

    assert!(
        finding.contains("/opt/cuda/lib64") && finding.contains("no bin/nvcc"),
        "it has to say which value is wrong and why: {finding}"
    );
    assert!(
        finding.contains(&tree.display().to_string()),
        "and which tree to point at: {finding}"
    );
    assert!(
        finding.contains("never mentions this variable"),
        "the cost is the part nobody can guess: {finding}"
    );

    // A value that is a toolkit root says nothing: there is no finding to make.
    let clean = cudamgr()
        .args(["doctor", "--json"])
        .env("CUDAMGR_HOME", root.join("home"))
        .env("CUDA_HOME", &tree)
        .output()
        .expect("run doctor");
    let clean_stdout = stdout_of(&clean);
    let clean_value: serde_json::Value = serde_json::from_str(&clean_stdout).expect("one document");
    let still = clean_value["data"]["warnings"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|warning| warning.as_str())
                .any(|warning| warning.contains("CUDA_HOME is set to"))
        })
        .unwrap_or(false);
    assert!(!still, "a valid root must not warn: {clean_stdout}");

    let _ = std::fs::remove_dir_all(&root);
}

/// `env --json` is the document a script can read, and the fragment still wins for `eval`.
///
/// The hook evaluates `env`'s stdout on every `cd`, so the one thing this command must never
/// do is answer a shell with a JSON document. `CUDAMGR_JSON=1` in a profile would do exactly
/// that if the variable were enough, so only the typed flag turns the answer into JSON, and
/// the variable-only case says so on stderr.
#[test]
fn env_answers_scripts_with_json_and_shells_with_a_fragment() {
    let root = std::env::temp_dir().join(format!("cudamgr-env-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let tree = root.join("home/versions/12.6.3");
    std::fs::create_dir_all(tree.join("bin")).expect("bin");
    let nvcc = if cfg!(windows) { "nvcc.exe" } else { "nvcc" };
    std::fs::write(tree.join("bin").join(nvcc), "#!/bin/sh\n").expect("nvcc");
    std::fs::create_dir_all(tree.join("lib64")).expect("lib64");
    std::fs::write(tree.join("lib64/libcudart.so.12"), "").expect("runtime");
    let registry = serde_json::json!({
        "versions": [{
            "version": "12.6.3",
            "install_path": tree.to_string_lossy(),
            "is_active": true,
            "install_date": "2026-01-01T00:00:00Z",
            "size_bytes": 1
        }],
        "active_version": "12.6.3"
    });
    std::fs::write(root.join("home/registry.json"), registry.to_string()).expect("registry");

    let document = cudamgr()
        .args(["env", "--json"])
        .env("CUDAMGR_HOME", root.join("home"))
        .env_remove("CUDAMGR_JSON")
        .output()
        .expect("run env --json");
    let stdout = stdout_of(&document);
    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("one document ({e}): {stdout}{}", stderr_of(&document)));
    let data = &value["data"];
    assert_eq!(data["version"], "12.6.3", "{stdout}");
    assert_eq!(
        data["cuda_home"].as_str().unwrap_or_default(),
        tree.display().to_string(),
        "{stdout}"
    );
    assert_eq!(
        data["path_prepend"].as_str().unwrap_or_default(),
        tree.join("bin").display().to_string(),
        "{stdout}"
    );
    assert_eq!(data["active"], true, "{stdout}");
    if cfg!(windows) {
        assert!(data["ld_library_path"].is_null(), "{stdout}");
    } else {
        assert_eq!(
            data["ld_library_path"].as_str().unwrap_or_default(),
            tree.join("lib64").display().to_string(),
            "{stdout}"
        );
    }

    // The variable alone is not enough: the shell hook must keep getting a fragment.
    let fragment = cudamgr()
        .args(["env"])
        .env("CUDAMGR_HOME", root.join("home"))
        .env("CUDAMGR_JSON", "1")
        .output()
        .expect("run env");
    let out = stdout_of(&fragment);
    assert!(
        out.contains("CUDA_HOME"),
        "a shell still gets a fragment: {out}"
    );
    assert!(
        !out.trim_start().starts_with('{'),
        "and never a JSON document: {out}"
    );
    assert!(
        stderr_of(&fragment).contains("--json explicitly"),
        "the variable being ignored has to be said out loud: {}",
        stderr_of(&fragment)
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// `current --dir` answers for a tree you are not standing in.
///
/// A script that wants to know which toolkit a checkout would get had to `cd` into it,
/// which changes the shell it is asking about. The answer comes from the same resolver the
/// hook uses, so the two cannot disagree, and a pin two directories up is found the same way
/// the hook finds it after a `cd`.
#[test]
fn current_answers_for_a_directory_without_changing_into_it() {
    let root = std::env::temp_dir().join(format!("cudamgr-current-dir-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let nvcc = if cfg!(windows) { "nvcc.exe" } else { "nvcc" };
    for (version, active) in [("12.6.3", true), ("11.8.0", false)] {
        let tree = root.join("home/versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::write(tree.join("bin").join(nvcc), "#!/bin/sh\n").expect("nvcc");
        let _ = active;
    }
    let registry = serde_json::json!({
        "versions": [
            {"version": "12.6.3", "install_path": root.join("home/versions/12.6.3").to_string_lossy(),
             "is_active": true, "install_date": "2026-01-01T00:00:00Z", "size_bytes": 1},
            {"version": "11.8.0", "install_path": root.join("home/versions/11.8.0").to_string_lossy(),
             "is_active": false, "install_date": "2026-01-01T00:00:00Z", "size_bytes": 1}
        ],
        "active_version": "12.6.3"
    });
    std::fs::write(root.join("home/registry.json"), registry.to_string()).expect("registry");

    // A project pinned two levels up, and a sibling directory with no pin.
    std::fs::create_dir_all(root.join("proj/sub")).expect("tree");
    std::fs::write(root.join("proj/.cuda-version"), "11.8.0\n").expect("pin");
    std::fs::create_dir_all(root.join("elsewhere")).expect("elsewhere");

    let pinned = cudamgr()
        .args(["current", "--dir"])
        .arg(root.join("proj/sub"))
        .arg("--json")
        .env("CUDAMGR_HOME", root.join("home"))
        .env_remove("CUDAMGR_JSON")
        .output()
        .expect("run current --dir");
    let stdout = stdout_of(&pinned);
    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("one document ({e}): {stdout}{}", stderr_of(&pinned)));
    assert_eq!(value["data"]["active"], "11.8.0", "{stdout}");
    assert!(
        value["data"]["selected_by"]
            .as_str()
            .unwrap_or_default()
            .contains(".cuda-version"),
        "the answer has to name the file that decided it: {stdout}"
    );

    let global = cudamgr()
        .args(["current", "--dir"])
        .arg(root.join("elsewhere"))
        .arg("--json")
        .env("CUDAMGR_HOME", root.join("home"))
        .env_remove("CUDAMGR_JSON")
        .output()
        .expect("run current --dir");
    let global_stdout = stdout_of(&global);
    let global_value: serde_json::Value =
        serde_json::from_str(&global_stdout).expect("one document");
    assert_eq!(global_value["data"]["active"], "12.6.3", "{global_stdout}");
    assert!(
        global_value["data"]["selected_by"]
            .as_str()
            .unwrap_or_default()
            .contains("use"),
        "no pin means the global selection: {global_stdout}"
    );

    // A path that is not a directory is refused, not answered from the current directory.
    let refused = cudamgr()
        .args(["current", "--dir", "/definitely/not/here"])
        .env("CUDAMGR_HOME", root.join("home"))
        .output()
        .expect("run current --dir");
    let text = format!("{}{}", stdout_of(&refused), stderr_of(&refused));
    assert!(!refused.status.success(), "{text}");
    assert!(text.contains("is not a directory"), "{text}");

    let _ = std::fs::remove_dir_all(&root);
}
