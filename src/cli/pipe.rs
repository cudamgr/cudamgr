//! What happens when the reader of our stdout goes away.
//!
//! `cudamgr doctor | head -1` closes the pipe as soon as `head` has its line, and
//! `cudamgr list | less` closes it when the user quits. Rust ignores `SIGPIPE` at
//! startup, so the next `println!` returns `EPIPE` and the standard library turns that
//! into a panic: the released 0.13.4 static binary exited **134** (`SIGABRT`) and
//! printed `thread 'main' panicked at ... failed printing to stdout: Broken pipe`. A
//! user piping into `head` sees a crash, and a `set -o pipefail` job fails on a
//! successful command.
//!
//! The obvious fix, restoring the default `SIGPIPE` handler, is wrong here:
//! `InstallGuard` removes a half-written toolkit by dropping, and a signal death runs
//! no destructors, so a closed pipe during `install` would leave exactly the tree that
//! guard exists to prevent. So the process unwinds as usual, the guard cleans up, and
//! only then does `main` turn the unwound broken-pipe panic into the exit code a Unix
//! tool is expected to give.

use std::any::Any;

/// Exit code for "the reader closed the pipe", matching the `128 + SIGPIPE` a C tool
/// reports, so a shell and a `pipefail` job see the same number they always have.
pub const EXIT_BROKEN_PIPE: u8 = 141;

/// Does this panic payload mean the reader of our output went away?
///
/// The message comes from `std` and is stable in shape (`failed printing to stdout:
/// <cause>`), so the prefix alone is not enough: a full disk produces the same prefix
/// with `No space left on device`, and that one is a real failure the user has to see.
/// The cause phrases below are the three ways an OS spells "your reader is gone":
/// `EPIPE` on Unix, error 232 and error 109 on Windows.
pub fn is_broken_pipe(payload: &(dyn Any + Send)) -> bool {
    let text = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied());
    let Some(message) = text else {
        return false;
    };
    if !message.contains("failed printing to std") {
        return false;
    }
    ["Broken pipe", "pipe is being closed", "pipe has been ended"]
        .iter()
        .any(|cause| message.contains(cause))
}

/// Install a panic hook that stays quiet about a closed pipe and lets every other panic
/// print as it always did.
///
/// The redirect is what makes the quiet part hold: after the first failure, `stdout` and
/// `stderr` point at the null device, so cleanup code that prints cannot panic a second
/// time. A panic while unwinding aborts the process, which would undo the whole point of
/// unwinding first.
pub fn install_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if is_broken_pipe(info.payload()) {
            silence_output();
            return;
        }
        default_hook(info);
    }));
}

/// Point the standard streams at the null device, on the platforms where a closed pipe
/// is a real `EPIPE` worth reporting to nobody.
#[cfg(unix)]
fn silence_output() {
    // Safe because the only thing this changes is where this process's own output goes,
    // and it runs while the process is already unwinding.
    unsafe {
        let null = std::fs::OpenOptions::new().write(true).open("/dev/null");
        if let Ok(null) = null {
            use std::os::unix::io::AsRawFd;
            libc::dup2(null.as_raw_fd(), libc::STDOUT_FILENO);
            libc::dup2(null.as_raw_fd(), libc::STDERR_FILENO);
        }
    }
}

/// Windows reports a closed pipe as error 232 rather than a signal, and has no
/// `/dev/null` to fall back to, so the hook only stays quiet here. A second write
/// during unwinding is unlikely enough not to justify a wider change.
#[cfg(not(unix))]
fn silence_output() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_standard_library_message_is_recognised() {
        let payload: Box<dyn Any + Send> =
            Box::new("failed printing to stdout: Broken pipe (os error 32)".to_string());
        assert!(is_broken_pipe(payload.as_ref()));
        let payload: Box<dyn Any + Send> =
            Box::new("failed printing to stderr: The pipe is being closed. (os error 232)");
        assert!(is_broken_pipe(payload.as_ref()));
    }

    #[test]
    fn a_full_disk_is_not_a_closed_pipe() {
        // Same prefix, different problem: the user has to see this one.
        let payload: Box<dyn Any + Send> =
            Box::new("failed printing to stdout: No space left on device (os error 28)");
        assert!(!is_broken_pipe(payload.as_ref()));
    }

    #[test]
    fn every_other_panic_is_somebody_elses_problem() {
        let payload: Box<dyn Any + Send> = Box::new("called `Option::unwrap()` on a `None`");
        assert!(!is_broken_pipe(payload.as_ref()));
        let payload: Box<dyn Any + Send> = Box::new(String::from("assertion failed"));
        assert!(!is_broken_pipe(payload.as_ref()));
    }
}
