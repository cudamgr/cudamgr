//! Which `libcudart` does your shell actually load?
//!
//! This is the runtime half of the question `path_shadow` answers about `nvcc`.
//! `cudamgr env` puts the selected toolkit's library directory at the front of
//! `LD_LIBRARY_PATH`, but a shell that already has a system CUDA earlier in that
//! variable keeps it: the dynamic loader takes the first directory that holds
//! the soname the binary asks for, exactly the way a shell takes the first
//! `nvcc` in `PATH`.
//!
//! The failure mode is nastier than a wrong compiler. `nvcc` at least prints a
//! release number you can compare. A program linked against 12.6 that loads a
//! 13.x `libcudart` fails at run time, if it fails at all, with a message about
//! a symbol or a driver version that names neither toolkit.
//!
//! Scope, stated because the boundary is not obvious: this inspects
//! `LD_LIBRARY_PATH`, the variable this tool owns and rewrites. The system
//! linker cache (`/etc/ld.so.cache`) is a system install's business, is skipped
//! here, and is reported separately by the installation detector.
//!
//! Unix only. Windows resolves DLLs through `PATH` with a different search order
//! (application directory, system directories, then `PATH`), and guessing at it
//! would be worse than saying nothing.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::path_shadow::same_dir;

/// The variable that decides which runtime library a process loads.
pub const LOAD_VAR: &str = "LD_LIBRARY_PATH";

/// The library name every CUDA runtime file starts with.
pub const STEM: &str = "libcudart.so";

/// The `libcudart` a shell resolves, next to the directory `cudamgr` selected.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibShadow {
    /// The `libcudart` that `LD_LIBRARY_PATH` reaches first, if any.
    pub resolved: Option<PathBuf>,
    /// Its major version, read from the soname (`libcudart.so.12` is `12`).
    pub resolved_version: Option<String>,
    /// The selected toolkit's library directory.
    pub active_dir: Option<PathBuf>,
    /// The selected version, so prose can name it.
    pub active_version: Option<String>,
    /// Whether the selected library directory appears in `LD_LIBRARY_PATH` at
    /// all. "Not there" and "there but later" want different sentences.
    pub active_on_load_path: bool,
}

/// The answers worth distinguishing, decided without printing anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibState {
    /// No toolkit is selected, so there is nothing to compare against.
    Unselected,
    /// A toolkit is selected but no `libcudart` is anywhere on the load path.
    NoLibrary,
    /// The selected library directory is the one the loader reaches first.
    InSync,
    /// Another directory wins, and the selected one is in the variable behind it.
    Shadowed,
    /// Another directory wins because the selected one is not in the variable.
    NotOnLoadPath,
}

impl LibShadow {
    /// What `LD_LIBRARY_PATH` does with the current selection.
    pub fn state(&self) -> LibState {
        let Some(active) = &self.active_dir else {
            return LibState::Unselected;
        };
        let Some(resolved) = &self.resolved else {
            return LibState::NoLibrary;
        };
        if same_dir(resolved.parent(), Some(active.as_path())) {
            LibState::InSync
        } else if self.active_on_load_path {
            LibState::Shadowed
        } else {
            LibState::NotOnLoadPath
        }
    }

    /// The observed line, for `doctor --verbose`. Always available, because
    /// "which runtime am I loading" is a fair question with the expected answer.
    pub fn loads_line(&self) -> String {
        format!("libcudart on {}: {}", LOAD_VAR, self.resolved_display())
    }

    /// The same answer without the label, for a caller that prints one.
    pub fn resolved_display(&self) -> String {
        match (&self.resolved, &self.resolved_version) {
            (Some(path), Some(version)) => format!("{} ({})", path.display(), version),
            (Some(path), None) => path.display().to_string(),
            (None, _) => "none".to_string(),
        }
    }

    /// The problem, in one sentence, or `None` when there is nothing to fix.
    ///
    /// Silent when in sync, for the same reason the `nvcc` check is: a
    /// confirmation under every run trains people to skip the block.
    pub fn note(&self) -> Option<String> {
        let active = self
            .active_version
            .as_deref()
            .unwrap_or("the selected version");

        match self.state() {
            LibState::Unselected | LibState::InSync => None,
            LibState::Shadowed => Some(format!(
                "Your shell loads {} instead of the {} runtime, so a program built against \
                 {} runs against a different CUDA. Move `eval \"$(cudamgr env)\"` after your \
                 system CUDA lines in the shell profile, or take them off {}.",
                self.resolved_display(),
                active,
                active,
                LOAD_VAR
            )),
            LibState::NotOnLoadPath => Some(format!(
                "The {} runtime is not on your {}, so a plain process loads {}. Add \
                 `eval \"$(cudamgr env)\"` to your shell profile.",
                active,
                LOAD_VAR,
                self.resolved_display()
            )),
            LibState::NoLibrary => Some(format!(
                "No libcudart was found on your {}, and the selected {} has none. Programs \
                 will fail to start until one is reachable: check that the install finished, \
                 then re-run `eval \"$(cudamgr env)\"`.",
                LOAD_VAR, active
            )),
        }
    }
}

/// The major version in a soname: `libcudart.so.12` is `12`, `libcudart.so` is
/// unknown (a bare name is a development symlink, not a runtime file).
pub fn library_version(file_name: &str) -> Option<String> {
    let rest = file_name.strip_prefix(STEM)?;
    let rest = rest.strip_prefix('.')?;
    let major: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if major.is_empty() {
        None
    } else {
        Some(major)
    }
}

/// Which of two sonames a loader would prefer is decided by the binary's need,
/// not by us, so this only has to be stable: the highest version in a directory
/// stands in for the line that directory provides.
fn best_in_dir(dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(u32, PathBuf)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with(STEM) {
            continue;
        }
        let rank = library_version(&name)
            .and_then(|version| version.parse::<u32>().ok())
            .unwrap_or(0);
        let path = entry.path();
        if best.as_ref().is_none_or(|(known, _)| rank > *known) {
            best = Some((rank, path));
        }
    }
    best.map(|(_, path)| path)
}

/// The first `libcudart` that `LD_LIBRARY_PATH` reaches, in order. The order is
/// the whole point, so this never sorts or prefers anything.
pub fn resolve_first(load_path: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(load_path)
        .filter(|entry| !entry.as_os_str().is_empty())
        .find_map(|entry| best_in_dir(&entry))
}

/// Whether the variable names this directory, by spelling or by resolution.
fn load_path_contains_dir(load_path: &OsStr, dir: &Path) -> bool {
    std::env::split_paths(load_path).any(|entry| same_dir(Some(&entry), Some(dir)))
}

/// Where a toolkit keeps its runtime library, newest convention first.
pub fn library_dir(install_path: &Path) -> Option<PathBuf> {
    ["lib64", "lib"]
        .into_iter()
        .map(|dir| install_path.join(dir))
        .find(|dir| dir.is_dir())
}

/// Ask the variable what it does, and put the answer next to the selection.
///
/// `None` on Windows, where this check has no meaning: the loader does not read
/// this variable, and a guess about its own search order would be worse than
/// saying nothing.
pub fn inspect(install_path: Option<&Path>, active_version: Option<&str>) -> Option<LibShadow> {
    if cfg!(windows) {
        return None;
    }

    let load_path = std::env::var_os(LOAD_VAR).unwrap_or_default();
    let resolved = resolve_first(&load_path);
    let resolved_version = resolved
        .as_ref()
        .and_then(|path| path.file_name())
        .and_then(|name| library_version(&name.to_string_lossy()));

    let active_dir = install_path.and_then(library_dir);
    let active_on_load_path = active_dir
        .as_ref()
        .is_some_and(|dir| load_path_contains_dir(&load_path, dir));

    Some(LibShadow {
        resolved,
        resolved_version,
        active_dir,
        active_version: active_version.map(str::to_string),
        active_on_load_path,
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cudamgr-lib-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn with_library(dir: &Path, soname: &str) -> PathBuf {
        std::fs::create_dir_all(dir).expect("lib dir");
        std::fs::write(dir.join(soname), b"").expect("library");
        dir.to_path_buf()
    }

    fn load_path_from(entries: &[&Path]) -> std::ffi::OsString {
        std::env::join_paths(entries.iter().map(|entry| entry.as_os_str())).expect("join")
    }

    #[test]
    fn the_first_entry_wins_even_when_the_selected_one_is_also_on_the_path() {
        let system = with_library(&temp_dir("sys").join("lib64"), "libcudart.so.13");
        let ours = with_library(&temp_dir("ours").join("lib64"), "libcudart.so.12");
        let load_path = load_path_from(&[&system, &ours]);

        let shadow = LibShadow {
            resolved: resolve_first(&load_path),
            resolved_version: Some("13".to_string()),
            active_dir: Some(ours),
            active_version: Some("12.6.3".to_string()),
            active_on_load_path: true,
        };
        assert_eq!(shadow.state(), LibState::Shadowed);
        let note = shadow.note().expect("a note");
        assert!(note.contains("instead of the 12.6.3 runtime"), "{note}");
        assert!(note.contains("LD_LIBRARY_PATH"), "{note}");
    }

    #[test]
    fn our_own_directory_first_is_in_sync_and_stays_silent() {
        let system = with_library(&temp_dir("sys2").join("lib64"), "libcudart.so.13");
        let ours = with_library(&temp_dir("ours2").join("lib64"), "libcudart.so.12");
        let load_path = load_path_from(&[&ours, &system]);

        let shadow = LibShadow {
            resolved: resolve_first(&load_path),
            resolved_version: Some("12".to_string()),
            active_dir: Some(ours.clone()),
            active_version: Some("12.6.3".to_string()),
            active_on_load_path: true,
        };
        assert_eq!(shadow.state(), LibState::InSync);
        assert!(shadow.note().is_none());
        assert!(shadow
            .loads_line()
            .contains(&ours.join("libcudart.so.12").display().to_string()));
    }

    #[test]
    fn a_selection_missing_from_the_variable_says_which_one_loads_instead() {
        let system = with_library(&temp_dir("sys3").join("lib64"), "libcudart.so.13");
        let ours = with_library(&temp_dir("ours3").join("lib64"), "libcudart.so.12");
        let load_path = load_path_from(&[&system]);

        let shadow = LibShadow {
            resolved: resolve_first(&load_path),
            resolved_version: Some("13".to_string()),
            active_dir: Some(ours),
            active_version: Some("12.6.3".to_string()),
            active_on_load_path: false,
        };
        assert_eq!(shadow.state(), LibState::NotOnLoadPath);
        let note = shadow.note().expect("a note");
        assert!(note.contains("not on your LD_LIBRARY_PATH"), "{note}");
    }

    #[test]
    fn nothing_on_the_load_path_is_its_own_answer() {
        let ours = temp_dir("ours4").join("lib64");
        std::fs::create_dir_all(&ours).expect("lib");
        let shadow = LibShadow {
            resolved: resolve_first(&load_path_from(&[])),
            resolved_version: None,
            active_dir: Some(ours),
            active_version: Some("12.6.3".to_string()),
            active_on_load_path: false,
        };
        assert_eq!(shadow.state(), LibState::NoLibrary);
        assert!(shadow.loads_line().ends_with("none"));
    }

    #[test]
    fn no_selection_produces_no_warning_at_all() {
        let shadow = LibShadow::default();
        assert_eq!(shadow.state(), LibState::Unselected);
        assert!(shadow.note().is_none());
    }

    #[test]
    fn the_soname_parser_reads_majors_and_rejects_the_dev_symlink() {
        assert_eq!(library_version("libcudart.so.12").as_deref(), Some("12"));
        assert_eq!(library_version("libcudart.so.11.0").as_deref(), Some("11"));
        assert_eq!(library_version("libcudart.so"), None);
        assert_eq!(library_version("libcudart.a"), None);
        assert_eq!(library_version("libcublas.so.12"), None);
    }

    #[test]
    fn the_highest_soname_in_a_directory_stands_for_that_directory() {
        let dir = temp_dir("rank");
        std::fs::write(dir.join("libcudart.so"), b"").expect("dev symlink stand-in");
        std::fs::write(dir.join("libcudart.so.11.0"), b"").expect("old");
        std::fs::write(dir.join("libcudart.so.12"), b"").expect("new");
        std::fs::write(dir.join("libcublas.so.12"), b"").expect("other library");

        let chosen = best_in_dir(&dir).expect("a library");
        assert_eq!(
            chosen.file_name().unwrap().to_string_lossy(),
            "libcudart.so.12"
        );
    }

    #[test]
    fn a_directory_without_the_runtime_is_skipped_not_chosen() {
        let empty = temp_dir("empty");
        let ours = with_library(&temp_dir("ours5").join("lib64"), "libcudart.so.12");
        let load_path = load_path_from(&[&empty, &ours]);

        let chosen = resolve_first(&load_path).expect("a library");
        assert!(chosen.starts_with(&ours), "{}", chosen.display());
    }

    #[test]
    fn a_note_never_uses_a_dash_as_punctuation() {
        let system = with_library(&temp_dir("sys6").join("lib64"), "libcudart.so.13");
        let ours = with_library(&temp_dir("ours6").join("lib64"), "libcudart.so.12");
        let load_path = load_path_from(&[&system, &ours]);
        let shadow = LibShadow {
            resolved: resolve_first(&load_path),
            resolved_version: Some("13".to_string()),
            active_dir: Some(ours),
            active_version: Some("12.6.3".to_string()),
            active_on_load_path: true,
        };
        let note = shadow.note().expect("a note");
        assert!(!note.contains(" - "), "{note}");
        assert!(!note.contains('\u{2014}'), "{note}");
    }
}
