//! Resolving external tools to absolute paths before spawning them.
//!
//! On Windows `Command::new("name")` leaves the program name unresolved, so
//! `CreateProcessW` performs its own search: the directory of the running image,
//! then **the current working directory**, then `System32`, then `PATH`. For a
//! CLI that people run inside freshly cloned repositories that is an untrusted
//! search path — a file called `nvidia-smi.exe` sitting next to the project would
//! be executed with the user's privileges and its output parsed as GPU data.
//!
//! Everything here therefore resolves to an absolute path first, searching fixed
//! system locations and then `PATH`, and never the working directory. Relative
//! `PATH` entries are dropped for the same reason: the OS resolves `.` against
//! the working directory.
//!
//! Two deliberate exceptions remain, neither reachable from a Windows command:
//! the Unix detectors (`gcc`, `clang`, `uname`, `modinfo`, `lspci`) run under
//! `execvp`, which never searches the working directory, and the Windows-only
//! `cmd /c ver` helper in [`super::distro`] is dead code that nothing calls.

use std::path::{Path, PathBuf};
use std::process::Command;

/// File names to try for `name`, in the order the platform would.
fn candidates(name: &str) -> Vec<String> {
    #[cfg(windows)]
    {
        // `CreateProcessW` appends `.exe` to a bare name; an absolute path has to
        // carry the extension itself.
        if name.to_ascii_lowercase().ends_with(".exe") {
            vec![name.to_string()]
        } else {
            vec![name.to_string(), format!("{name}.exe")]
        }
    }
    #[cfg(not(windows))]
    {
        vec![name.to_string()]
    }
}

/// Directories searched, in order: fixed system locations, then `PATH`.
fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();

    #[cfg(windows)]
    {
        // Checked before PATH so a user-writable PATH entry cannot shadow the
        // system copy of `powershell.exe`, `where.exe` or `nvidia-smi.exe`.
        if let Some(root) = std::env::var_os("SystemRoot") {
            let root = PathBuf::from(root);
            dirs.push(root.join("System32"));
            dirs.push(root.join("System32").join("WindowsPowerShell").join("v1.0"));
        }
        if let Some(program_files) = std::env::var_os("ProgramFiles") {
            // Drivers older than the 470 series install nvidia-smi here.
            dirs.push(
                PathBuf::from(program_files)
                    .join("NVIDIA Corporation")
                    .join("NVSMI"),
            );
        }
    }

    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path).filter(|dir| dir.is_absolute()));
    }

    dirs
}

/// Whether `path` is a file this process could execute.
fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// First executable named in `names` inside `dirs`, preserving directory order.
fn find_in(dirs: &[PathBuf], names: &[String]) -> Option<PathBuf> {
    dirs.iter().find_map(|dir| {
        names
            .iter()
            .map(|name| dir.join(name))
            .find(|candidate| is_executable(candidate))
    })
}

/// Absolute path of `name`, or `None` when it is not installed.
///
/// Resolution never consults the working directory, so this is the only answer
/// that can be trusted before spawning a tool by name.
pub fn resolve(name: &str) -> Option<PathBuf> {
    find_in(&search_dirs(), &candidates(name))
}

/// A `Command` for `name`, pinned to the path we resolved.
///
/// Returns the reason instead of falling back to the bare name: a fallback would
/// hand the decision back to `CreateProcessW`, which searches the working
/// directory first — the one thing this module exists to prevent.
pub fn require(name: &str) -> Result<Command, String> {
    match resolve(name) {
        Some(path) => Ok(Command::new(path)),
        None => Err(format!(
            "{name} was not found in the system directories or on PATH"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cudamgr_exec_{}_{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn make_executable(path: &Path) {
        std::fs::write(path, b"").expect("write tool");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
                .expect("chmod +x");
        }
    }

    #[test]
    fn finds_a_tool_in_the_first_directory_that_has_it() {
        let first = temp_dir("order_a");
        let second = temp_dir("order_b");
        make_executable(&first.join("cudamgr-test-tool"));
        make_executable(&second.join("cudamgr-test-tool"));

        let found = find_in(
            &[first.clone(), second.clone()],
            &candidates("cudamgr-test-tool"),
        );

        assert_eq!(found, Some(first.join("cudamgr-test-tool")));
        let _ = std::fs::remove_dir_all(&first);
        let _ = std::fs::remove_dir_all(&second);
    }

    #[test]
    fn a_file_that_cannot_be_executed_is_skipped() {
        let dir = temp_dir("noexec");
        let tool = dir.join("cudamgr-test-tool");
        std::fs::write(&tool, b"").expect("write tool");

        // On Windows there is no execute bit, so presence is enough; on Unix a
        // plain file must not be picked over a usable one.
        let before = find_in(std::slice::from_ref(&dir), &candidates("cudamgr-test-tool"));
        if cfg!(unix) {
            assert_eq!(before, None, "a non-executable file must not resolve");
            make_executable(&tool);
            assert_eq!(
                find_in(std::slice::from_ref(&dir), &candidates("cudamgr-test-tool")),
                Some(tool)
            );
        } else {
            assert!(before.is_some());
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unknown_tool_is_reported_instead_of_being_spawned() {
        let missing = "cudamgr-tool-that-cannot-exist-2b7f";
        assert_eq!(resolve(missing), None);
        let error = require(missing).expect_err("must not resolve");
        assert!(error.contains(missing), "{error}");
    }

    /// The invariant behind this module: a planted binary in the working
    /// directory must never be reachable through the search list.
    #[test]
    fn the_working_directory_is_never_searched() {
        let cwd = std::env::current_dir().expect("cwd");
        for dir in search_dirs() {
            assert!(dir.is_absolute(), "{dir:?} is a relative search entry");
            assert_ne!(dir, cwd, "{dir:?} is the working directory");
        }
    }
}
