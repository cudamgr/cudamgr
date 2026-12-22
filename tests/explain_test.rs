//! `cudamgr explain` turns a pasted `nvcc` error into a cause and a fix.
//!
//! A support thread usually starts with one line of compiler output, and the answer lives
//! in `docs/kb/toolchain-compatibility.md` where the person asking has no reason to look.
//! The classification is the same code `verify` uses, so the two cannot disagree about
//! what a message means; these tests hold the three shapes it knows and the honest
//! behaviour for a message it does not.

use std::process::Command;

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

fn run(args: &[&str]) -> (String, String, bool) {
    let out = cudamgr()
        .args(args)
        .env_remove("CUDAMGR_JSON")
        .output()
        .expect("cudamgr runs");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.success(),
    )
}

/// The message CUDA 11.8.0 gives when asked for a Blackwell card.
#[test]
fn an_unknown_architecture_gets_the_cuda_answer() {
    let (stdout, stderr, ok) = run(&[
        "explain",
        "nvcc fatal   : Value 'sm_120' is not defined for option 'gpu-architecture'",
    ]);

    assert!(ok, "{stdout}{stderr}");
    assert!(
        stdout.contains("does not know that architecture"),
        "{stdout}"
    );
    assert!(stdout.contains("Install a newer CUDA"), "{stdout}");
    assert!(
        stdout.contains("--list-gpu-arch"),
        "the way to see what it does know: {stdout}"
    );
    assert!(stdout.contains("classified as architecture"), "{stdout}");
}

/// The most common Windows first run, and the fix is the prompt rather than the toolkit.
#[test]
fn a_missing_compiler_gets_the_prompt_answer() {
    let (stdout, stderr, ok) = run(&[
        "explain",
        "nvcc fatal   : Cannot find compiler 'cl.exe' in PATH",
    ]);

    assert!(ok, "{stdout}{stderr}");
    assert!(stdout.contains("found no host compiler to run"), "{stdout}");
    if cfg!(windows) {
        assert!(stdout.contains("Developer Command Prompt"), "{stdout}");
    } else {
        assert!(stdout.contains("Install gcc or g++"), "{stdout}");
    }
    assert!(
        !stdout.contains("Install a newer CUDA"),
        "the toolkit is not the problem here: {stdout}"
    );
}

/// A message this version does not know is quoted, not invented, and the command still
/// succeeds: a script may call it on every line of a build log.
#[test]
fn an_unknown_message_is_quoted_rather_than_diagnosed() {
    let (stdout, stderr, ok) = run(&["explain", "error: something new in nvcc 15"]);

    assert!(
        ok,
        "not knowing a message is not a failure: {stdout}{stderr}"
    );
    assert!(stdout.contains("does not match a failure"), "{stdout}");
    assert!(stdout.contains("reproduces it"), "{stdout}");
    assert!(
        stdout.contains("quoted rather than diagnosed"),
        "the reader has to know it was not classified: {stdout}"
    );
}

/// Reading from a file and from stdin are the two ways a person actually has the text.
#[test]
fn the_error_can_come_from_a_file_or_stdin() {
    use std::io::Write;

    let dir = std::env::temp_dir().join(format!("cudamgr-explain-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("error.txt");
    std::fs::write(
        &path,
        "nvcc fatal   : Unsupported gpu architecture 'compute_120'\n",
    )
    .expect("write");
    let (stdout, _, ok) = run(&["explain", "--file", path.display().to_string().as_str()]);
    assert!(ok, "{stdout}");
    assert!(
        stdout.contains("does not know that architecture"),
        "{stdout}"
    );
    let _ = std::fs::remove_dir_all(&dir);

    let mut child = cudamgr()
        .arg("explain")
        .env_remove("CUDAMGR_JSON")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(
            b"nvcc fatal   : Failed to find compilation tools, please make sure 'gcc' is in PATH\n",
        )
        .expect("write stdin");
    let out = child.wait_with_output().expect("wait");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("found no host compiler"), "{stdout}");
}

/// Nothing to explain is refused: a confident answer about an empty string is the one
/// thing a diagnostic command must not print.
#[test]
fn an_empty_message_is_refused() {
    let (stdout, stderr, ok) = run(&["explain", "   "]);

    assert!(!ok, "an empty message is not a verdict: {stdout}");
    let text = format!("{stdout}{stderr}");
    assert!(text.contains("Nothing to explain"), "{text}");
    assert!(text.contains("--file"), "{text}");
}

/// The document a script reads: a stable kind, whether it matched, and both sentences.
#[test]
fn the_json_document_carries_the_kind_and_both_sentences() {
    let (stdout, stderr, ok) = run(&[
        "explain",
        "nvcc fatal   : Value 'sm_120' is not defined for option 'gpu-architecture'",
        "--json",
    ]);
    assert!(ok, "{stdout}{stderr}");

    let value: serde_json::Value =
        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("one document ({e}): {stdout}"));
    assert_eq!(value["command"], "explain", "{stdout}");
    let data = &value["data"];
    assert_eq!(data["kind"], "architecture", "{stdout}");
    assert_eq!(data["matched"], true, "{stdout}");
    assert!(
        data["cause"]
            .as_str()
            .unwrap_or_default()
            .contains("does not know"),
        "{stdout}"
    );
    assert!(
        data["fix"]
            .as_str()
            .unwrap_or_default()
            .contains("newer CUDA"),
        "{stdout}"
    );
}
