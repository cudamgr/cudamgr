//! A reader that goes away is not a crash.
//!
//! `cudamgr doctor | head -1` is what people type. `head` exits after one line, the pipe
//! closes, and the next `println!` in the tool gets `EPIPE`. Rust turns that into a panic,
//! so the released 0.13.4 binary printed `thread 'main' panicked at ... failed printing
//! to stdout: Broken pipe` and exited 134 (`SIGABRT`), which looks like a segfault. This
//! file is the guard that it stays quiet and exits 141 from now on.
//!
//! Unix only: the exit code is the `128 + SIGPIPE` a C tool would report, and Windows has
//! no signal to be worth matching.

#![cfg(unix)]

use std::process::{Command, Stdio};

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

/// Close the read end of the child's stdout immediately, which is what `head -1` does as
/// soon as it has its line, and report what the child did about it.
fn run_with_closed_stdout(args: &[&str]) -> (Option<i32>, String) {
    let mut child = cudamgr()
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn cudamgr");

    // Dropping the handle closes the read end. The child has not written anything yet:
    // exec is slower than this drop by orders of magnitude, and `doctor` prints its first
    // line after it has inspected the system.
    drop(child.stdout.take());

    let output = child.wait_with_output().expect("wait for cudamgr");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

#[test]
fn a_closed_stdout_is_not_a_panic() {
    let (code, stderr) = run_with_closed_stdout(&["doctor"]);

    assert!(
        !stderr.contains("panicked at"),
        "a closed pipe is not a panic: {stderr}"
    );
    assert!(
        !stderr.contains("failed printing to stdout"),
        "the user's terminal is already gone, and stderr is not the place to complain: {stderr}"
    );
    assert_eq!(
        code,
        Some(141),
        "a closed pipe exits like a Unix tool, 128 + SIGPIPE; stderr: {stderr}"
    );
}

#[test]
fn the_same_is_true_for_json() {
    // `cudamgr list --json | jq` closes the pipe when `jq` has what it needs, and a CI job
    // reading one field does the same.
    let (code, stderr) = run_with_closed_stdout(&["list", "--json"]);

    assert!(
        !stderr.contains("panicked at"),
        "a closed pipe is not a panic, JSON or not: {stderr}"
    );
    assert_eq!(code, Some(141), "stderr: {stderr}");
}
