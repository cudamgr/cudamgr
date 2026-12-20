//! End-to-end tests against the real `cudamgr` binary.
//!
//! These use `CARGO_BIN_EXE_cudamgr`, so they exercise exactly the executable
//! users run, without shelling out to `cargo run` (which is slow and can
//! deadlock on the cargo package cache lock).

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
        "use",
        "list",
        "uninstall",
        "env",
        "current",
        "pin",
        "init",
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
    // failure with exit code 1 on CI runners without a GPU. Either is fine —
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
#[test]
fn offline_commands_emit_exactly_one_json_document() {
    for args in [
        vec!["list", "--json"],
        vec!["current", "--json"],
        vec!["doctor", "--json"],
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
    }
}
