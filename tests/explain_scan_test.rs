//! `cudamgr explain --scan` reads a build log, not a message.
//!
//! A support thread arrives as a log: three hundred lines, one of them the failure, and the
//! first thing a reader does is scroll. Classifying the whole file as one message answered
//! with whichever pattern matched first, which is how a log with two independent failures got
//! one answer and no line numbers.
//!
//! The fixture is a hand-written log whose lines are the shapes that were measured from real
//! toolchains elsewhere in the suite: nvcc's architecture refusal and GNU ld's undefined
//! reference. Nothing here depends on a compiler being installed.

use std::process::Command;

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

/// Ten lines, two failures, and eight lines of make noise that must not be mistaken for one.
const LOG: &str = "\
make[1]: Entering directory '/home/you/proj'
nvcc -c kernels/vector.cu -o build/vector.o -arch=sm_120
nvcc fatal   : Value 'sm_120' is not defined for option 'gpu-architecture'
make[1]: *** [Makefile:24: build/vector.o] Error 1
nvcc -O2 -c kernels/main.cu -o build/main.o
gcc build/main.o -o build/app
/usr/bin/ld: build/main.o: in function `main':
main.cu:(.text+0x2a): undefined reference to `cudaMalloc'
collect2: error: ld returned 1 exit status
make: *** [Makefile:31: build/app] Error 1
";

fn scan(log: &str) -> (String, String, bool) {
    let out = cudamgr()
        .args(["explain", "--scan"])
        .env_remove("CUDAMGR_JSON")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child
                .stdin
                .as_mut()
                .expect("stdin")
                .write_all(log.as_bytes())?;
            child.wait_with_output()
        })
        .expect("cudamgr explain --scan runs");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.success(),
    )
}

#[test]
fn a_log_with_two_failures_names_both_by_line() {
    let (stdout, stderr, ok) = scan(LOG);

    assert!(ok, "a log scan is not a verdict: {stdout}{stderr}");
    assert!(
        stdout.contains("2 failures recognised in 10 lines"),
        "the count and the work done are the answer: {stdout}"
    );
    // The line numbers are the point: they are what turns a 300-line paste into two places to
    // look. Line 3 is a command into nvcc from the starter kernel, not part of CUDA itself.
    let architecture = stdout
        .lines()
        .find(|line| line.contains("architecture"))
        .unwrap_or_else(|| panic!("no architecture line: {stdout}"));
    assert!(
        architecture.contains("line 3"),
        "the architecture refusal is on line 3: {architecture}"
    );
    let linker = stdout
        .lines()
        .find(|line| line.contains("linker"))
        .unwrap_or_else(|| panic!("no linker line: {stdout}"));
    assert!(
        linker.contains("line 8"),
        "the undefined reference is on line 8: {linker}"
    );
    assert!(
        stdout.contains("cudaMalloc"),
        "the quoted line has to be the one that failed: {stdout}"
    );
    // Each kind is explained once, not once per line.
    assert_eq!(
        stdout.matches("cause:").count(),
        2,
        "one explanation per kind: {stdout}"
    );
}

#[test]
fn the_document_carries_the_lines_and_the_kinds() {
    let out = cudamgr()
        .args(["explain", "--scan", "--json"])
        .env_remove("CUDAMGR_JSON")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child
                .stdin
                .as_mut()
                .expect("stdin")
                .write_all(LOG.as_bytes())?;
            child.wait_with_output()
        })
        .expect("cudamgr explain --scan --json runs");
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();

    let value: serde_json::Value =
        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("one document ({e}): {stdout}"));
    let data = &value["data"];
    assert_eq!(data["scan"], true, "{stdout}");
    assert_eq!(data["lines"], 10, "{stdout}");
    assert_eq!(data["recognised"], 2, "{stdout}");
    let failures = data["failures"].as_array().expect("an array");
    assert_eq!(failures[0]["line"], 3, "{stdout}");
    assert_eq!(failures[0]["kind"], "architecture", "{stdout}");
    assert_eq!(failures[1]["line"], 8, "{stdout}");
    assert_eq!(failures[1]["kind"], "linker", "{stdout}");
    for failure in failures {
        assert!(
            failure["cause"].as_str().is_some_and(|c| !c.is_empty()),
            "every recognised failure carries its cause: {failure}"
        );
        assert!(
            failure["fix"].as_str().is_some_and(|f| !f.is_empty()),
            "and its fix: {failure}"
        );
    }
}

/// A log with nothing to say is still a log that was read, and the answer has to show the
/// difference between "nothing recognised" and "nothing read".
#[test]
fn a_log_with_nothing_to_say_still_says_how_much_it_read() {
    let log = "make: Entering directory\ncc -O2 -o app app.c\ncc: warning: unused variable\n";
    let (stdout, stderr, ok) = scan(log);

    assert!(ok, "no failure is not an error: {stdout}{stderr}");
    assert!(
        stdout.contains("Nothing in 3 lines matches"),
        "the reader is told how much was read: {stdout}"
    );
}

/// Without `--scan` the command still answers one message, because the default is what every
/// existing script and every `cudamgr explain "<line>"` in the docs uses.
#[test]
fn the_default_still_answers_one_message() {
    let out = cudamgr()
        .args([
            "explain",
            "nvcc fatal   : Value 'sm_120' is not defined for option 'gpu-architecture'",
        ])
        .env_remove("CUDAMGR_JSON")
        .output()
        .expect("cudamgr explain runs");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();

    assert!(out.status.success(), "{stdout}");
    assert!(
        stdout.contains("classified as architecture"),
        "the single-message answer is unchanged: {stdout}"
    );
    assert!(
        !stdout.contains("recognised in"),
        "the scan report is not the default: {stdout}"
    );
}
