//! The rotation window in `cudamgr logs --follow`.
//!
//! The writer renames `<root>/logs/cudamgr.log` to `cudamgr.log.1` when the current file passes
//! 2 MiB, and starts a new one. A follower watching the path sees it shrink, and everything the
//! writer logged between the last poll and the rename is in the *previous* file. Skipping it
//! means the reader watches an install and never sees the line that explains why it stopped.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};

struct Sandbox {
    home: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let home =
            std::env::temp_dir().join(format!("cudamgr-logs-rotate-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("logs")).expect("log dir");
        Self { home }
    }

    fn log(&self) -> PathBuf {
        self.home.join("logs/cudamgr.log")
    }

    fn previous(&self) -> PathBuf {
        self.home.join("logs/cudamgr.log.1")
    }

    fn follow(&self) -> (Child, Receiver<String>) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cudamgr"))
            .args(["logs", "--follow"])
            .env("CUDAMGR_HOME", &self.home)
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("XDG_DATA_HOME", self.home.join("data"))
            .env_remove("CUDAMGR_JSON")
            .env_remove("CUDA_HOME")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn cudamgr logs --follow");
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

fn collect_until(
    receiver: &Receiver<String>,
    needles: &[&str],
    seen: &mut Vec<String>,
) -> Vec<String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut found: Vec<String> = Vec::new();
    while std::time::Instant::now() < deadline && found.len() < needles.len() {
        match receiver.recv_timeout(std::time::Duration::from_millis(500)) {
            Ok(line) => {
                for needle in needles {
                    if line.contains(needle) && !found.iter().any(|f| f.contains(needle)) {
                        found.push(line.clone());
                    }
                }
                seen.push(line);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if found.len() < needles.len() {
        panic!(
            "missing {:?}; saw:\n{}",
            needles
                .iter()
                .filter(|needle| !found.iter().any(|f| f.contains(*needle)))
                .collect::<Vec<_>>(),
            seen.join("\n")
        );
    }
    found
}

#[test]
fn follow_finishes_the_rotated_file_before_reading_the_new_one() {
    let sandbox = Sandbox::new("window");
    std::fs::write(sandbox.log(), "before rotation\n").expect("log");

    let (mut child, lines) = sandbox.follow();
    let mut seen = Vec::new();
    collect_until(&lines, &["before rotation"], &mut seen);

    // The window: the writer appends, renames, writes a last line into the old file, then
    // starts the new one. A follower that only watches `cudamgr.log` loses that last line.
    std::fs::rename(sandbox.log(), sandbox.previous()).expect("rotate");
    {
        use std::io::Write;
        let mut previous = std::fs::OpenOptions::new()
            .append(true)
            .open(sandbox.previous())
            .expect("previous file");
        previous
            .write_all(b"written just before the rename\n")
            .expect("append to the rotated file");
        previous.flush().expect("flush");
    }
    std::fs::write(sandbox.log(), "first line of the new file\n").expect("new log");

    collect_until(
        &lines,
        &[
            "written just before the rename",
            "first line of the new file",
        ],
        &mut seen,
    );

    // Each line once: a follower that reread the new file from the start after having already
    // printed part of it would show the reader a duplicate and no way to tell why.
    assert_eq!(
        seen.iter()
            .filter(|line| line.contains("written just before the rename"))
            .count(),
        1,
        "the rotated tail is printed once: {seen:?}"
    );
    assert_eq!(
        seen.iter()
            .filter(|line| line.contains("first line of the new file"))
            .count(),
        1,
        "and so is the new file's first line: {seen:?}"
    );

    let _ = child.kill();
    let _ = child.wait();
    assert!(Path::new(&sandbox.log()).exists());
}
