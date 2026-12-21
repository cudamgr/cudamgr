//! The log file, and the `cudamgr logs` command that reads it.
//!
//! Until 0.8.1 the program wrote tracing output to stderr and nowhere else, which
//! meant a user could not send the record of a failed install: the terminal had
//! scrolled, and re-running a 4 GB download to reproduce a warning is not a
//! reasonable thing to ask. The `logs` command existed and answered "not yet
//! implemented", which is worse than not having it.
//!
//! Two rules shape this module.
//!
//! - **The file is a debugging aid, never the source of truth.** It is capped at
//!   [`MAX_BYTES`] with one previous file, so a machine that runs `cudamgr` daily for
//!   a year still has a 4 MB ceiling. Losing old lines is fine; filling a disk is not.
//! - **A log file must never break a command.** Every failure here falls back to
//!   stderr: if the directory cannot be created or the file cannot be opened, the
//!   program behaves exactly as it did before this module existed.
//!
//! What is written is whatever the `tracing` calls in this crate emit, at the
//! filter the environment asks for (default `warn`). User-facing output stays on
//! stdout and is not duplicated into the file.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tracing_subscriber::fmt::MakeWriter;

/// Largest the current log file may grow before it is rotated.
///
/// 2 MiB is roughly 20,000 lines of this crate's output, which covers weeks of
/// installs and still cannot surprise anyone's disk quota.
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;

/// Current log file name, inside the state root's `logs/` directory.
pub const FILE_NAME: &str = "cudamgr.log";

/// Previous log file name, kept for one rotation.
pub const PREVIOUS_NAME: &str = "cudamgr.log.1";

/// Directory holding the log files: `<state root>/logs`.
///
/// It follows the same single-root rule as everything else, so `HOME` alone
/// relocates it and a sandbox test cannot read the real machine's log.
pub fn log_dir() -> crate::error::CudaMgrResult<PathBuf> {
    crate::config::state_path("logs")
}

/// Path of the current log file.
pub fn log_path() -> crate::error::CudaMgrResult<PathBuf> {
    Ok(log_dir()?.join(FILE_NAME))
}

/// Path of the previous log file.
pub fn previous_path() -> crate::error::CudaMgrResult<PathBuf> {
    Ok(log_dir()?.join(PREVIOUS_NAME))
}

/// Move `path` to `previous` when it is larger than `max_bytes`.
///
/// Returns whether a rotation happened. A missing file is not an error: the first
/// run of a new install has nothing to rotate, and that is the normal case.
pub fn rotate_if_larger_than(
    path: &Path,
    previous: &Path,
    max_bytes: u64,
) -> std::io::Result<bool> {
    let size = match std::fs::metadata(path) {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    if size <= max_bytes {
        return Ok(false);
    }
    // One previous file, replaced. Keeping a chain would need a policy for how
    // deep it goes, and a deeper chain is not worth the disk on a user's machine.
    if let Err(error) = std::fs::rename(path, previous) {
        // A rename can fail across filesystems or on Windows while the old file is
        // open. Truncating in place keeps the ceiling, which is the property that
        // matters, and loses only the older lines.
        if error.kind() == std::io::ErrorKind::NotFound {
            return Ok(false);
        }
        std::fs::File::create(path)?;
        return Ok(true);
    }
    Ok(true)
}

/// The last `lines` lines of `body`, without a trailing blank line.
///
/// Pure so the `logs` command can be tested without a file, and total: asking for
/// more lines than there are returns everything.
pub fn tail_lines(body: &str, lines: usize) -> Vec<String> {
    let mut all: Vec<&str> = body.lines().collect();
    let keep = lines.min(all.len());
    all.drain(..all.len() - keep);
    all.into_iter().map(str::to_string).collect()
}

/// A writer that duplicates every tracing event to stderr and the log file.
///
/// Both destinations matter: stderr is what a user watching an install already
/// sees, and the file is what they can paste afterwards. `with_ansi(false)` is
/// applied by [`init`] so the file does not collect escape sequences.
#[derive(Clone)]
struct TeeWriter {
    file: Arc<Mutex<File>>,
}

impl Write for TeeWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        // stderr first: if the disk is full, the terminal still gets the record.
        let _ = std::io::stderr().write_all(buf);
        if let Ok(mut file) = self.file.lock() {
            let _ = file.write_all(buf);
            let _ = file.flush();
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let _ = std::io::stderr().flush();
        if let Ok(mut file) = self.file.lock() {
            let _ = file.flush();
        }
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for TeeWriter {
    type Writer = TeeWriter;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// Open the log file for appending, rotating first when it is over the ceiling.
///
/// `None` means "use stderr only". Every reason to return `None` is a filesystem
/// problem the caller does not need to hear about: the command is about to run, and
/// a warning about its own log file would be the loudest thing on the screen.
fn open_for_append() -> Option<File> {
    // An unknown state root means no log file, not a log file somewhere else.
    let dir = log_dir().ok()?;
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(FILE_NAME);
    let previous = dir.join(PREVIOUS_NAME);
    // A rotation failure is not fatal: appending to a file that is over the cap is
    // still better than no log at all, and the next run tries again.
    let _ = rotate_if_larger_than(&path, &previous, MAX_BYTES);
    OpenOptions::new().create(true).append(true).open(path).ok()
}

/// Install the global subscriber: stderr plus the log file.
///
/// Falls back to stderr only when the file cannot be opened, and keeps the same
/// default filter (`warn`) so a normal run stays quiet.
pub fn init() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn"));

    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    match open_for_append() {
        Some(file) => builder
            .with_writer(TeeWriter {
                file: Arc::new(Mutex::new(file)),
            })
            .with_ansi(false)
            .init(),
        None => builder.with_writer(std::io::stderr).init(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("cudamgr_logging_{}_{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        path
    }

    #[test]
    fn a_small_file_is_not_rotated() {
        let dir = temp_dir("small");
        let current = dir.join("a.log");
        let previous = dir.join("a.log.1");
        std::fs::write(&current, b"one line\n").unwrap();

        assert!(!rotate_if_larger_than(&current, &previous, 1024).unwrap());
        assert!(current.is_file());
        assert!(
            !previous.exists(),
            "nothing to rotate means no previous file"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_over_the_ceiling_moves_aside_and_the_new_one_starts_empty() {
        let dir = temp_dir("rotate");
        let current = dir.join("a.log");
        let previous = dir.join("a.log.1");
        std::fs::write(&current, vec![b'x'; 2000]).unwrap();

        assert!(rotate_if_larger_than(&current, &previous, 1024).unwrap());
        assert!(!current.exists());
        assert_eq!(std::fs::metadata(&previous).unwrap().len(), 2000);

        // The ceiling is one file, so a second rotation replaces the previous one
        // rather than growing a chain.
        std::fs::write(&current, vec![b'y'; 2000]).unwrap();
        assert!(rotate_if_larger_than(&current, &previous, 1024).unwrap());
        assert_eq!(std::fs::metadata(&previous).unwrap().len(), 2000);
        let body = std::fs::read(&previous).unwrap();
        assert_eq!(body[0], b'y');

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_file_is_not_a_failure() {
        let dir = temp_dir("missing");
        let current = dir.join("never-written.log");
        let previous = dir.join("never-written.log.1");

        assert!(!rotate_if_larger_than(&current, &previous, 1024).unwrap());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tail_keeps_the_last_lines_and_survives_short_input() {
        let body = "one\ntwo\nthree\nfour";
        assert_eq!(tail_lines(body, 2), vec!["three", "four"]);
        assert_eq!(
            tail_lines(body, 99),
            vec!["one", "two", "three", "four"],
            "asking for more lines than exist returns all of them"
        );
        assert!(tail_lines("", 5).is_empty());
        assert_eq!(tail_lines("one\n", 5), vec!["one"]);
    }

    #[test]
    fn the_log_lives_under_the_state_root_it_reports() {
        // No environment mutation here: the integration suite proves relocation by
        // running the binary with a sandbox `HOME`, which cannot race another test.
        let path = log_path().expect("log path");
        assert!(
            path.ends_with("logs/cudamgr.log"),
            "the log follows the state root, not a second directory: {}",
            path.display()
        );
        assert_eq!(path.parent(), Some(log_dir().expect("log dir").as_path()));
    }
}
