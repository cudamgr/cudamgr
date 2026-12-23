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

/// The message `docs/kb/toolchain-compatibility.md` quotes, which is the most common
/// Windows compile failure there is, and the answer used to be the Linux one.
///
/// nvcc states the window it accepts inside its own error. On a `windows-latest` image the
/// default toolset is 14.52 and `vcvars64.bat -vcvars_ver=14.44.35207` compiles the same
/// kernel, so "select an older compiler" sent the reader to download something that was
/// already installed in `C:\Program Files\Microsoft Visual Studio`. The window is now read
/// from the message, printed as its own field, and the fix is the command that selects a
/// toolset inside it.
#[test]
fn an_msvc_that_is_too_new_gets_the_toolset_window_and_the_command() {
    let message = "kernel.cu\nerror: unsupported Microsoft Visual Studio version! Only the \
versions between 2017 and 2022 (build versions 19.20 and 19.44) are supported! The nvcc \
flag '-allow-unsupported-compiler' can be used to override this version check.\n";
    let (stdout, stderr, ok) = run(&["explain", message]);

    assert!(ok, "{stdout}{stderr}");
    assert!(stdout.contains("classified as host_compiler"), "{stdout}");
    assert!(
        stdout.contains("window: 19.20 and 19.44"),
        "nvcc said the window, so the answer has to repeat it: {stdout}"
    );
    assert!(
        stdout.contains("vcvars64.bat -vcvars_ver="),
        "and the fix has to be the command that selects a toolset inside it: {stdout}"
    );
    assert!(
        !stdout.contains("Select an older compiler"),
        "the Linux answer on a Windows failure is how this went wrong: {stdout}"
    );
    assert!(
        !stdout.contains("Install gcc"),
        "there is no gcc on the machine this message came from: {stdout}"
    );
}

/// The document carries the window, and only when nvcc stated one.
#[test]
fn the_json_document_names_the_window_and_omits_it_when_there_is_none() {
    let with_window = "error: unsupported Microsoft Visual Studio version! Only the versions \
between 2017 and 2022 (build versions 19.20 and 19.44) are supported!";
    let (stdout, stderr, ok) = run(&["explain", with_window, "--json"]);
    assert!(ok, "{stdout}{stderr}");
    let value: serde_json::Value =
        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("one document ({e}): {stdout}"));
    let data = &value["data"];
    assert_eq!(data["kind"], "host_compiler", "{stdout}");
    assert_eq!(data["window"], "19.20 and 19.44", "{stdout}");
    assert!(
        data["fix"]
            .as_str()
            .unwrap_or_default()
            .contains("vcvars64.bat"),
        "{stdout}"
    );

    // The same failure without a stated window: the field is absent, not null, so a script
    // can tell "nvcc did not say" from an answer.
    let without = "nvcc fatal   : Unsupported host compiler version. Please check the host \
compiler version support.";
    let (stdout, stderr, ok) = run(&["explain", without, "--json"]);
    assert!(ok, "{stdout}{stderr}");
    let value: serde_json::Value =
        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("one document ({e}): {stdout}"));
    assert_eq!(value["data"]["kind"], "host_compiler", "{stdout}");
    assert!(
        value["data"].get("window").is_none(),
        "an invented window is worse than a missing one: {stdout}"
    );
    assert!(
        value["data"]["fix"]
            .as_str()
            .unwrap_or_default()
            .contains("vcvars64.bat"),
        "the Windows answer survives without a window: {stdout}"
    );
}

/// A GCC that is too new keeps the GCC answer: installing an older one beside it and
/// pointing `-ccbin` at it is the fix, and `vcvars64.bat` would be nonsense here.
#[test]
fn a_gcc_that_is_too_new_keeps_the_gcc_answer() {
    let (stdout, stderr, ok) = run(&[
        "explain",
        "error: #error -- unsupported GNU version! gcc versions later than 13 are not \
supported! The nvcc flag '-allow-unsupported-compiler' can be used to override.",
    ]);

    assert!(ok, "{stdout}{stderr}");
    assert!(stdout.contains("classified as host_compiler"), "{stdout}");
    assert!(stdout.contains("-ccbin"), "{stdout}");
    assert!(
        !stdout.contains("vcvars64.bat"),
        "the Windows command cannot help a gcc: {stdout}"
    );
    assert!(
        !stdout.contains("window:"),
        "GNU states a version, not a window: {stdout}"
    );
}

/// The linker error a hand-written build line produces, in GNU ld's words.
///
/// This is the first wall a person hits after the compile succeeds: the headers were
/// found, the source built, and then `cudaMalloc` has no definition because the link step
/// was never given the runtime. Before 0.52.0 it was answered with "does not match a
/// failure this version knows", which names no cause and no command.
#[test]
fn a_missing_runtime_gets_the_link_line_answer() {
    let (stdout, stderr, ok) = run(&[
        "explain",
        "/usr/bin/ld: /tmp/cc9Jk2.o: in function `main':\nmain.cu:(.text+0x15): undefined reference to `cudaMalloc'\ncollect2: error: ld returned 1 exit status",
    ]);

    assert!(ok, "{stdout}{stderr}");
    assert!(
        stdout.contains("could not find the CUDA runtime"),
        "the cause names the runtime, not the compiler: {stdout}"
    );
    assert!(
        stdout.contains("libcudart"),
        "and the library that defines it: {stdout}"
    );
    // The answer is the platform's own command line: a gcc link on Linux, a Visual Studio
    // project on Windows. Both say what to add, and the test reads the one it is on.
    let (command, token) = if cfg!(windows) {
        ("nvcc -o app.exe app.cu", "cudart.lib")
    } else {
        ("nvcc -o app app.cu", "-lcudart")
    };
    assert!(
        stdout.contains(command),
        "the fix is the command that links it: {stdout}"
    );
    assert!(
        stdout.contains(token),
        "and what the link has to be given: {stdout}"
    );
    assert!(
        stdout.contains("reinstalling it will not change the answer"),
        "a healthy tree must not be sent to reinstall: {stdout}"
    );
    assert!(stdout.contains("classified as linker"), "{stdout}");
}

/// The same failure from MSVC's linker, which says it in its own words.
#[test]
fn the_msvc_linker_error_gets_the_same_kind() {
    let (stdout, stderr, ok) = run(&[
        "explain",
        "main.obj : error LNK2019: unresolved external symbol cudaMalloc referenced in function main",
        "--json",
    ]);

    assert!(ok, "{stdout}{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("one document");
    let data = &value["data"];
    assert_eq!(data["kind"], "linker", "{stdout}");
    assert_eq!(data["matched"], true, "{stdout}");
    let fix = data["fix"].as_str().unwrap_or_default();
    if cfg!(windows) {
        assert!(fix.contains("cudart.lib"), "{fix}");
    } else {
        assert!(fix.contains("-lcudart"), "{fix}");
    }
}

/// An `undefined reference` that is not about CUDA stays unclassified: the classifier is
/// allowed to say "not mine", and a false match here would send a user to the wrong
/// answer with confidence.
#[test]
fn an_undefined_reference_outside_cuda_is_not_claimed() {
    let (stdout, stderr, ok) = run(&[
        "explain",
        "main.c:(.text+0x15): undefined reference to `pthread_create'",
        "--json",
    ]);

    assert!(ok, "{stdout}{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("one document");
    assert_eq!(value["data"]["kind"], "other", "{stdout}");
    assert_eq!(value["data"]["matched"], false, "{stdout}");
}

/// The sentence a program prints when it was built for a newer driver than this machine has.
///
/// `explain` used to answer it with "does not match a failure this version knows", which is
/// the one moment the command exists for and misses: the build succeeded, the toolkit is
/// fine, and the failure is reported at run time because the binary may come from another
/// machine.
#[test]
fn a_driver_that_is_too_old_gets_the_ceiling() {
    let (stdout, stderr, ok) = run(&[
        "explain",
        "CUDA driver version is insufficient for CUDA runtime version",
        "--json",
    ]);

    assert!(ok, "{stdout}{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("one document");
    let data = &value["data"];
    assert_eq!(data["kind"], "driver", "{stdout}");
    assert_eq!(data["matched"], true, "{stdout}");

    let cause = data["cause"].as_str().unwrap_or_default();
    assert!(
        cause.contains("driver is the limit"),
        "the cause has to say what is at fault: {cause}"
    );

    // The fix either quotes this host's ceiling or says nothing could read it, and either
    // way it names the command that answers the question. Both are correct answers on a CI
    // container with no `nvidia-smi`, so the test reads the one it is on.
    let fix = data["fix"].as_str().unwrap_or_default();
    assert!(
        fix.contains("cudamgr list --available"),
        "the fix has to name what lists the versions that fit: {fix}"
    );
    assert!(
        fix.contains("can run CUDA up to") || fix.contains("could read the driver"),
        "the fix is either this machine's ceiling or the reason there is none: {fix}"
    );
    assert!(
        !fix.contains("vcvars64.bat") && !fix.contains("-ccbin"),
        "no compiler advice belongs in a driver answer: {fix}"
    );
}

/// The prose path, which is what a person uses when they paste the line into a terminal.
#[test]
fn the_driver_answer_reads_as_a_sentence() {
    let (stdout, stderr, ok) = run(&[
        "explain",
        "CUDA error: CUDA driver version is insufficient for CUDA runtime version",
    ]);

    assert!(ok, "{stdout}{stderr}");
    assert!(
        stdout.contains("classified as driver"),
        "the reader has to be told what it was classified as: {stdout}"
    );
    assert!(
        stdout.contains("cause:") && stdout.contains("fix:"),
        "both halves are the answer: {stdout}"
    );
}

/// The search-path failure, in the words `ld` actually printed on this host.
///
/// Measured, not composed: `gcc app.o -L/nonexistent -lcudart` prints exactly these two
/// lines. It is a different failure from an undefined symbol, because the library was asked
/// for and not found, and the fix is a directory rather than another library name.
#[test]
fn a_library_the_linker_cannot_find_gets_the_search_path() {
    let (stdout, stderr, ok) = run(&[
        "explain",
        "/usr/bin/ld: cannot find -lcudart: No such file or directory\n\
         collect2: error: ld returned 1 exit status",
        "--json",
    ]);

    assert!(ok, "{stdout}{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("one document");
    let data = &value["data"];
    assert_eq!(data["kind"], "linker_input", "{stdout}");
    assert_eq!(data["matched"], true, "{stdout}");

    let cause = data["cause"].as_str().unwrap_or_default();
    assert!(
        cause.contains("names a library, not a directory"),
        "the cause has to explain the difference: {cause}"
    );
    let fix = data["fix"].as_str().unwrap_or_default();
    if cfg!(windows) {
        assert!(fix.contains("library directories"), "{fix}");
    } else {
        assert!(fix.contains("-L") && fix.contains("lib64"), "{fix}");
    }
}

/// LNK1181 is the same failure on Windows and must not be read as an undefined symbol.
#[test]
fn the_msvc_missing_library_reads_the_same() {
    let (stdout, stderr, ok) = run(&[
        "explain",
        "LINK : fatal error LNK1181: cannot open input file 'cudart.lib'",
        "--json",
    ]);

    assert!(ok, "{stdout}{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("one document");
    assert_eq!(value["data"]["kind"], "linker_input", "{stdout}");
}
