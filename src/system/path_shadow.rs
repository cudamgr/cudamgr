//! Which `nvcc` does your shell actually run?
//!
//! `cudamgr use 12.6` changes what `cudamgr env` prints. It cannot change a
//! shell that already has another CUDA earlier in `PATH`: the shell resolves
//! the first `nvcc` it meets, and the selected toolkit never runs. The tool
//! used to answer "on PATH: yes" for its own bin while `nvcc --version` still
//! printed the system toolkit, which is the worst of both answers: a green
//! line and a wrong compiler.
//!
//! So this module asks the question the shell asks. Given `PATH` in order,
//! which `nvcc` wins, and is it the selected one? A build that mixes a newer
//! `nvcc` with older headers fails with errors that name neither, and the
//! first thing anyone does is reinstall the toolkit that was already correct.
//!
//! Only an ordering comparison can see this. Membership tests cannot: the
//! selected directory can be in `PATH` and still lose to an earlier one.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

/// `nvcc` (or `nvcc.exe`) on Windows. The name is part of the behaviour, not
/// a detail: `nvcc` without an extension is not executable there.
pub fn exe_name() -> &'static str {
    if cfg!(windows) {
        "nvcc.exe"
    } else {
        "nvcc"
    }
}

/// The `nvcc` a shell resolves, next to the directory `cudamgr` selected.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathShadow {
    /// The `nvcc` that `PATH` reaches first, if any.
    pub resolved: Option<PathBuf>,
    /// Its release number, when it can be run.
    pub resolved_version: Option<String>,
    /// The bin directory of the selected toolkit, when one is selected.
    pub active_dir: Option<PathBuf>,
    /// The selected version, so prose can name it.
    pub active_version: Option<String>,
    /// Whether the selected bin directory appears in `PATH` at all. The state
    /// below needs this because "not there" and "there but later" want
    /// different sentences.
    pub active_on_path: bool,
}

/// The six answers worth distinguishing, decided without printing anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShadowState {
    /// No toolkit is selected, so there is nothing to compare against.
    Unselected,
    /// A toolkit is selected and its directory is not on disk, so there is
    /// nothing to run and no `PATH` edit that would help.
    Missing,
    /// A toolkit is selected but `PATH` has no `nvcc` at all.
    NoNvcc,
    /// The selected directory is the one `PATH` reaches first.
    InSync,
    /// Another directory wins, and the selected one is in `PATH` behind it.
    Shadowed,
    /// Another directory wins because the selected one is not in `PATH`.
    NotOnPath,
}

impl PathShadow {
    /// What `PATH` does with the current selection.
    pub fn state(&self) -> ShadowState {
        let Some(active) = &self.active_dir else {
            return ShadowState::Unselected;
        };
        // A selection whose tree is gone is not a `PATH` question: no ordering of
        // `PATH` makes a deleted directory runnable, and every sentence below would
        // be advice that cannot work. `active` is `<tree>/bin`, so the tree is its
        // parent; a bin directory that is not under a tree at all counts as gone.
        if !active.parent().is_some_and(|tree| tree.is_dir()) {
            return ShadowState::Missing;
        }
        let Some(resolved) = &self.resolved else {
            return ShadowState::NoNvcc;
        };
        if same_dir(resolved.parent(), Some(active.as_path())) {
            ShadowState::InSync
        } else if self.active_on_path {
            ShadowState::Shadowed
        } else {
            ShadowState::NotOnPath
        }
    }

    /// The line `doctor` and `current` both print: what `nvcc` resolves to.
    /// Always available, because "which one am I running" is a fair question
    /// even when the answer is the expected one.
    pub fn runs_line(&self) -> String {
        format!("nvcc on PATH: {}", self.resolved_display())
    }

    /// The same answer without the label, for a caller that already has one
    /// (`current` prints it in a column next to `Version` and `Path`).
    pub fn resolved_display(&self) -> String {
        match (&self.resolved, &self.resolved_version) {
            (Some(path), Some(version)) => format!("{} ({})", path.display(), version),
            (Some(path), None) => format!("{} (version unknown)", path.display()),
            (None, _) => "none".to_string(),
        }
    }

    /// The problem, in one sentence, or `None` when there is nothing to fix.
    ///
    /// `InSync` is deliberately silent: a confirmation printed under every
    /// command trains people to skip the block, and this block is only worth
    /// their attention when it is wrong.
    pub fn note(&self) -> Option<String> {
        let active = self
            .active_version
            .as_deref()
            .unwrap_or("the selected version");
        let active_dir = self.active_dir.as_deref();
        let resolved = self.resolved.as_deref();
        let version = self.resolved_version.as_deref();

        match self.state() {
            ShadowState::Unselected | ShadowState::InSync => None,
            ShadowState::Missing => {
                // Name the toolkit directory, not its `bin`: the reader has to
                // compare this against `cudamgr current` and against whatever they
                // deleted, and `.../12.6.3/bin` is one level past the answer.
                let path = active_dir
                    .and_then(|dir| dir.parent())
                    .map(|tree| tree.display().to_string())
                    .unwrap_or_else(|| "its install directory".to_string());
                Some(format!(
                    "The selected {active} is not on disk ({path}), so there is nothing to \
                     activate and no PATH change that would help. Reinstall it with \
                     `cudamgr install {active} --force`, or drop it with \
                     `cudamgr uninstall {active}`."
                ))
            }
            ShadowState::Shadowed => Some(format!(
                "Your shell runs {} instead of the selected {}, so nvcc, its headers and \
                 its libraries come from two toolkits. Move `eval \"$(cudamgr env)\"` after \
                 your system CUDA lines in the shell profile, or take the system one off \
                 PATH.",
                describe(resolved, version),
                active
            )),
            ShadowState::NotOnPath => Some(match resolved {
                Some(_) => format!(
                    "The selected {} is not on your PATH, so a plain nvcc runs {}. Add \
                     `eval \"$(cudamgr env)\"` to your shell profile.",
                    active,
                    describe(resolved, version)
                ),
                None => format!(
                    "The selected {} is not on your PATH. Add `eval \"$(cudamgr env)\"` to \
                     your shell profile, or builds will not find it.",
                    active
                ),
            }),
            ShadowState::NoNvcc => Some(match active_dir {
                Some(dir) => format!(
                    "No nvcc was found on your PATH, and {} holds none. Minimal installs ship \
                     without the compiler, so reinstall {} without --minimal to get one.",
                    dir.display(),
                    active
                ),
                None => "No nvcc was found on your PATH.".to_string(),
            }),
        }
    }
}

/// `path` plus, when known, its version, in the phrasing the notes use.
fn describe(path: Option<&Path>, version: Option<&str>) -> String {
    match (path, version) {
        (Some(path), Some(version)) => format!("{} ({})", path.display(), version),
        (Some(path), None) => path.display().to_string(),
        (None, _) => "another nvcc".to_string(),
    }
}

/// Same directory, comparing resolved spellings so a symlinked toolkit counts.
///
/// `pub(crate)` because the library shadow check asks the same question about
/// `libcudart` that this one asks about `nvcc`; a second copy would drift.
pub(crate) fn same_dir(a: Option<&Path>, b: Option<&Path>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return false;
    };
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// The first `exe` that `PATH` reaches, in order. The order is the whole
/// point, so this never sorts, dedupes or prefers anything.
pub fn resolve_first(path_var: &OsStr, exe: &str) -> Option<PathBuf> {
    std::env::split_paths(path_var)
        .filter(|entry| !entry.as_os_str().is_empty())
        .map(|entry| entry.join(exe))
        .find(|candidate| is_executable(candidate))
}

/// Whether a `PATH` entry names this directory, by spelling or by resolution.
fn path_contains_dir(path_var: &OsStr, dir: &Path) -> bool {
    std::env::split_paths(path_var).any(|entry| same_dir(Some(&entry), Some(dir)))
}

#[cfg(unix)]
fn is_executable(candidate: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(candidate) {
        Ok(metadata) => {
            // A file named `nvcc` without an execute bit is not what a shell
            // will run, and reporting it as the winner would send someone
            // chasing a permission problem they do not have.
            metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
        }
        Err(_) => false,
    }
}

#[cfg(not(unix))]
fn is_executable(candidate: &Path) -> bool {
    candidate.is_file()
}

/// The release number from `nvcc --version` output.
///
/// Kept here, and used by the toolkit detector too, because there were going
/// to be two copies of this parser the moment a second caller wanted it.
pub fn parse_release(output: &str) -> Option<String> {
    for line in output.lines() {
        if let Some(rest) = line.split("release ").nth(1) {
            let version = rest.split(',').next().unwrap_or(rest).trim();
            if !version.is_empty() {
                return Some(version.to_string());
            }
        }
    }
    None
}

/// Run `nvcc --version` and read the release out of it.
fn release_of(nvcc: &Path) -> Option<String> {
    let output = Command::new(nvcc).arg("--version").output().ok()?;
    if !output.status.success() {
        return None;
    }
    parse_release(&String::from_utf8_lossy(&output.stdout))
}

/// Ask `PATH` what it does, and put the answer next to the selection.
///
/// The process `PATH` is the right one on purpose: it is what a child process
/// started from this shell will search. On Windows the registry copy can
/// differ from it, but the question here is not "what would a new terminal
/// get", it is "what did the tool being run right now get".
pub fn inspect(active_dir: Option<&Path>, active_version: Option<&str>) -> PathShadow {
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    let resolved = resolve_first(&path_var, exe_name());
    let resolved_version = resolved.as_deref().and_then(release_of);
    let active_on_path = active_dir.is_some_and(|dir| path_contains_dir(&path_var, dir));

    PathShadow {
        resolved,
        resolved_version,
        active_dir: active_dir.map(Path::to_path_buf),
        active_version: active_version.map(str::to_string),
        active_on_path,
    }
}

// Unix only: the fixtures are shell scripts with a shebang, and the execute
// bit check below is the Unix one.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A selection whose tree was deleted is not a `PATH` question.
    ///
    /// Measured on 0.27.0: `doctor` called this machine "Compatible with warnings"
    /// and told the reader to add `eval "$(cudamgr env)"` to their profile, while
    /// `env` itself refused with exit 1. Advice that cannot work is worse than no
    /// advice, so the state is decided before any `PATH` comparison happens.
    #[test]
    fn a_deleted_toolkit_is_missing_not_misordered() {
        let root = temp_dir("missing");
        let tree = root.join("versions/12.6.3");
        let bin = tree.join("bin");
        let system = root.join("system/bin");
        let system_nvcc = fake_nvcc(&system, "13.5");

        // The tree is gone, but a stale PATH entry for it survives, which is the
        // case that used to read as "active in this shell".
        let shadow = PathShadow {
            resolved: Some(system_nvcc),
            resolved_version: Some("13.5".to_string()),
            active_dir: Some(bin),
            active_version: Some("12.6.3".to_string()),
            active_on_path: true,
        };
        assert_eq!(shadow.state(), ShadowState::Missing);

        let note = shadow.note().expect("a missing tree is worth a sentence");
        assert!(
            note.contains(tree.display().to_string().as_str()),
            "names the toolkit directory, not its bin: {note}"
        );
        assert!(
            !note.contains(&format!("{}/bin", tree.display())),
            "the bin directory is one level past the answer: {note}"
        );
        assert!(note.contains("cudamgr install 12.6.3 --force"), "{note}");
        assert!(note.contains("cudamgr uninstall 12.6.3"), "{note}");
        assert!(
            !note.contains("eval"),
            "the snippet it used to recommend now refuses to run: {note}"
        );
        assert!(
            note.contains("no PATH change that would help"),
            "says why the usual advice is wrong here: {note}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cudamgr-shadow-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn fake_nvcc(dir: &Path, release: &str) -> PathBuf {
        std::fs::create_dir_all(dir).expect("bin");
        let nvcc = dir.join(exe_name());
        std::fs::write(
            &nvcc,
            format!(
                "#!/bin/sh\necho 'nvcc: NVIDIA (R) Cuda compiler driver'\n\
                 echo 'Cuda compilation tools, release {release}, V{release}.0'\n"
            ),
        )
        .expect("nvcc");
        std::fs::set_permissions(&nvcc, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        dir.to_path_buf()
    }

    fn path_from(entries: &[&Path]) -> std::ffi::OsString {
        std::env::join_paths(entries.iter().map(|entry| entry.as_os_str())).expect("join")
    }

    fn selected(dir: &Path, version: &str, path_var: &OsStr) -> PathShadow {
        // Built by hand so the test owns `PATH` instead of inheriting one from
        // whatever machine runs the suite.
        PathShadow {
            resolved: resolve_first(path_var, exe_name()),
            resolved_version: None,
            active_dir: Some(dir.to_path_buf()),
            active_version: Some(version.to_string()),
            active_on_path: path_contains_dir(path_var, dir),
        }
    }

    #[test]
    fn the_first_entry_wins_even_when_the_selected_one_is_also_in_path() {
        let system = fake_nvcc(&temp_dir("sys").join("bin"), "13.0");
        let ours = fake_nvcc(&temp_dir("ours").join("bin"), "12.6");
        let path = path_from(&[&system, &ours]);

        let shadow = selected(&ours, "12.6.3", &path);
        assert_eq!(shadow.state(), ShadowState::Shadowed);
        let note = shadow.note().expect("a note");
        assert!(note.contains("instead of the selected 12.6.3"), "{note}");
        assert!(note.contains("cudamgr env"), "{note}");
    }

    #[test]
    fn our_own_directory_first_is_in_sync_and_stays_silent() {
        let system = fake_nvcc(&temp_dir("sys2").join("bin"), "13.0");
        let ours = fake_nvcc(&temp_dir("ours2").join("bin"), "12.6");
        let path = path_from(&[&ours, &system]);

        let shadow = selected(&ours, "12.6.3", &path);
        assert_eq!(shadow.state(), ShadowState::InSync);
        assert!(
            shadow.note().is_none(),
            "an expected answer is not a warning"
        );
        assert!(shadow
            .runs_line()
            .contains(&ours.join(exe_name()).display().to_string()));
    }

    #[test]
    fn a_selection_missing_from_path_says_which_one_runs_instead() {
        let system = fake_nvcc(&temp_dir("sys3").join("bin"), "13.0");
        let ours = fake_nvcc(&temp_dir("ours3").join("bin"), "12.6");
        let path = path_from(&[&system]);

        let shadow = selected(&ours, "12.6.3", &path);
        assert_eq!(shadow.state(), ShadowState::NotOnPath);
        let note = shadow.note().expect("a note");
        assert!(note.contains("not on your PATH"), "{note}");
        assert!(
            note.contains(&system.join(exe_name()).display().to_string()),
            "the note names the nvcc that runs instead: {note}"
        );
    }

    #[test]
    fn nothing_on_path_is_its_own_answer() {
        let ours = temp_dir("ours4").join("bin");
        std::fs::create_dir_all(&ours).expect("bin");
        let path = path_from(&[]);

        let shadow = selected(&ours, "12.6.3", &path);
        assert_eq!(shadow.state(), ShadowState::NoNvcc);
        assert!(shadow.runs_line().starts_with("nvcc on PATH: none"));
    }

    #[test]
    fn no_selection_produces_no_warning_at_all() {
        let shadow = PathShadow::default();
        assert_eq!(shadow.state(), ShadowState::Unselected);
        assert!(shadow.note().is_none());
    }

    #[test]
    fn a_file_without_an_execute_bit_is_not_the_winner() {
        let dir = temp_dir("noexec").join("bin");
        std::fs::create_dir_all(&dir).expect("bin");
        let candidate = dir.join(exe_name());
        std::fs::write(&candidate, b"#!/bin/sh\n").expect("write");
        std::fs::set_permissions(&candidate, std::fs::Permissions::from_mode(0o644))
            .expect("chmod");

        assert!(resolve_first(&path_from(&[&dir]), exe_name()).is_none());
    }

    #[test]
    fn empty_path_entries_are_skipped_not_read_as_the_current_directory() {
        let empty = OsStr::new("");
        let joined =
            std::env::join_paths([OsStr::new(""), OsStr::new("/nonexistent-cudamgr-shadow")])
                .expect("join");
        assert!(resolve_first(&joined, exe_name()).is_none());
        assert!(resolve_first(empty, exe_name()).is_none());
    }

    #[test]
    fn the_release_parser_reads_nvdias_own_line() {
        let sample = "nvcc: NVIDIA (R) Cuda compiler driver\n\
                      Copyright (c) 2005-2024 NVIDIA Corporation\n\
                      Cuda compilation tools, release 12.6, V12.6.85\n\
                      Build cuda_12.6.r12.6/compiler.35059454_0\n";
        assert_eq!(parse_release(sample).as_deref(), Some("12.6"));
        assert_eq!(parse_release("no version here"), None);
    }

    #[test]
    fn a_note_never_uses_a_dash_as_punctuation() {
        let system = fake_nvcc(&temp_dir("sys5").join("bin"), "13.0");
        let ours = fake_nvcc(&temp_dir("ours5").join("bin"), "12.6");
        let path = path_from(&[&system, &ours]);
        let note = selected(&ours, "12.6.3", &path).note().expect("a note");
        assert!(!note.contains(" - "), "{note}");
        assert!(!note.contains('\u{2014}'), "{note}");
    }
}
