//! `cudamgr logs --follow`, and the two combinations it refuses.
//!
//! `logs` answers "what just happened" after the fact, which is the wrong question while a
//! four gigabyte install is running: the reader wants the line that appears next. `--follow`
//! prints the tail and then every line appended to the file, the same way `tail -f` does, and
//! a stream has no single document, so it is refused in `--json` mode instead of half-printed.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};

struct Sandbox {
    home: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let home =
            std::env::temp_dir().join(format!("cudamgr-logs-follow-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("logs")).expect("log dir");
        Self { home }
    }

    fn log(&self) -> PathBuf {
        self.home.join("logs/cudamgr.log")
    }

    fn write_log(&self, body: &str) {
        std::fs::write(self.log(), body).expect("log file");
    }

    fn append(&self, text: &str) {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(self.log())
            .expect("open the log for append");
        file.write_all(text.as_bytes()).expect("append");
        file.flush().expect("flush");
    }

    fn command(&self, args: &[&str], json: bool) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cudamgr"));
        command
            .args(args)
            .env("CUDAMGR_HOME", &self.home)
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("XDG_DATA_HOME", self.home.join("data"))
            .env_remove("CUDA_HOME");
        if json {
            command.env("CUDAMGR_JSON", "1");
        } else {
            command.env_remove("CUDAMGR_JSON");
        }
        command
    }

    /// Start `logs --follow` and collect its stdout lines on a thread, so the test can wait
    /// for a line that does not exist yet.
    fn follow(&self, args: &[&str]) -> (Child, Receiver<String>) {
        let mut child = self
            .command(args, false)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn cudamgr logs");
        let stdout = child.stdout.take().expect("stdout");
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        (child, receiver)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// Wait for a line containing `needle`, or fail with what was printed instead.
fn wait_for(receiver: &Receiver<String>, needle: &str, seen: &mut Vec<String>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while std::time::Instant::now() < deadline {
        match receiver.recv_timeout(std::time::Duration::from_millis(500)) {
            Ok(line) => {
                if line.contains(needle) {
                    seen.push(line);
                    return;
                }
                seen.push(line);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    panic!("no line containing {needle:?}; saw:\n{}", seen.join("\n"));
}

#[test]
fn follow_prints_the_tail_and_then_the_lines_that_arrive() {
    let sandbox = Sandbox::new("tail");
    sandbox.write_log("first line\nsecond line\nthird line\n");

    let (mut child, lines) = sandbox.follow(&["logs", "--follow", "--lines", "2"]);
    let mut seen = Vec::new();

    // The tail first: two lines, newest last, and not the one before them.
    wait_for(&lines, "second line", &mut seen);
    wait_for(&lines, "third line", &mut seen);
    wait_for(&lines, "Following", &mut seen);
    assert!(
        !seen.iter().any(|line| line.contains("first line")),
        "--lines 2 means two, not the whole file: {seen:?}"
    );

    // A line written while the follower is running is printed when its newline lands.
    sandbox.append("appended while running\n");
    wait_for(&lines, "appended while running", &mut seen);

    // The writer renames this file when it passes 2 MiB, so a follower that sees a shorter
    // file has to read it from the start rather than treat it as an append from its old offset.
    sandbox.write_log("rotated file\n");
    wait_for(&lines, "rotated file", &mut seen);

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn follow_refuses_the_two_combinations_it_cannot_answer() {
    let sandbox = Sandbox::new("refusals");
    sandbox.write_log("a line\n");

    // A stream is not a document. Half an envelope would break the parser that reads it, so
    // this is refused before anything is printed.
    let out = sandbox
        .command(&["logs", "--follow", "--json"], true)
        .output()
        .expect("run cudamgr");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.status.success(), "the combination is refused: {text}");
    assert!(
        text.contains("no document to emit"),
        "and the reason names the problem: {text}"
    );

    // `--path` answers a different question, so asking both is a mistake worth naming.
    let out = sandbox
        .command(&["logs", "--follow", "--path"], false)
        .output()
        .expect("run cudamgr");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.status.success(), "the combination is refused: {text}");
    assert!(
        text.contains("Ask for one of them"),
        "and says which to pick: {text}"
    );
}

#[test]
fn follow_waits_for_a_log_that_does_not_exist_yet() {
    let sandbox = Sandbox::new("missing");
    // A fresh install has no log until the first command writes one, and that is the moment a
    // reader wants to watch, so the follower waits instead of exiting.
    let (mut child, lines) = sandbox.follow(&["logs", "--follow"]);
    let mut seen = Vec::new();
    // The writer creates the file on the first run and leaves it empty until it has something
    // to say, so both "no file" and "empty file" have to read as waiting, not as following.
    wait_for(&lines, "Waiting for the first line", &mut seen);

    sandbox.write_log("the first line\n");
    wait_for(&lines, "the first line", &mut seen);

    let _ = child.kill();
    let _ = child.wait();
    assert!(Path::new(&sandbox.log()).exists());
}
