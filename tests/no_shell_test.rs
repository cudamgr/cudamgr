//! CudaMgr never hands a command line to a shell.
//!
//! This exists because a security-review email pointed at
//! `std::process::Command::new("bash").arg("-c").arg(format!(…))` in
//! `src/config/session.rs` and called it an injection risk. The finding was a
//! false positive, that line lives inside `mod tests` and is not compiled into
//! the shipped binary, but "we looked and it is fine" ages badly. A test that
//! scans the production half of every source file keeps the answer current, and
//! gives the next reviewer something to run instead of something to trust.
//!
//! What it checks: in code *before* the first `#[cfg(test)]` in each file, no
//! `Command::new` names a shell, and no `.arg("-c")` appears. Scanning the prefix
//! is a heuristic, it assumes test modules live at the end of a file, which is
//! true for every file here today, and it deliberately errs toward flagging.

use std::path::{Path, PathBuf};

/// Shells and shell-shaped launchers. Naming one is only meaningful with a
/// command line, which is exactly what we do not want to build.
const SHELLS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "ksh",
    "cmd",
    "powershell",
    "pwsh",
];

/// Known-safe exceptions, matched per line so one safe call never exempts a whole
/// file. Each carries the reason it is safe.
const ALLOWED_LINES: &[(&str, &str, &str)] = &[(
    "system/distro.rs",
    "Command::new(\"cmd\")",
    "cmd /C ver: `ver` is a cmd built-in with no standalone binary, and the \
     arguments are a fixed literal, so nothing is interpolated",
)];

/// Source paths are compared against a `/`-separated allowlist, and Windows
/// `Path::display()` uses backslashes. Splitting this out gives the rule a test that
/// fails on Linux too, since a string can be normalised anywhere.
fn normalize_separators(path: &str) -> String {
    path.replace('\\', "/")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_production_code_runs_a_command_through_a_shell() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&root, &mut files);
    assert!(
        !files.is_empty(),
        "found no sources under {}",
        root.display()
    );

    let mut offenders: Vec<String> = Vec::new();
    for path in &files {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        // Normalise separators: `display()` yields `system\\distro.rs` on Windows,
        // which never matched the `/`-separated entries below. That made the
        // legitimate `cmd /C ver` exemption fail there, so the guard flagged it and
        // turned windows-latest red for a day without anyone noticing, because the
        // run that introduced it was never confirmed.
        let relative = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .display()
            .to_string();
        let relative = normalize_separators(&relative);
        // A file that *is* a test module declares its `#[cfg(test)]` in the parent
        // (`cli/mod.rs` has `#[cfg(test)] mod tests;`), so no inline marker exists.
        if path.file_name().is_some_and(|name| name == "tests.rs") {
            continue;
        }
        // Walk the file tracking whether the current line is inside a
        // `#[cfg(test)]` item, rather than assuming test code is a trailing block.
        // The first version cut everything after the first `#[cfg(test)]`, which
        // meant a shell spawn appended *below* a test module passed the guard,
        // the mutation check that injected exactly that proved it.
        let mut in_test = false;
        let mut pending_test = false;
        let mut offenders_here: Vec<(usize, String)> = Vec::new();
        for (index, line) in text.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("#[cfg(test)]") {
                pending_test = true;
                continue;
            }
            if pending_test {
                // The marker precedes an item; everything up to its closing brace
                // at column zero is test code.
                if line.starts_with('}') {
                    pending_test = false;
                    in_test = false;
                } else if !trimmed.is_empty() {
                    pending_test = false;
                    in_test = true;
                }
                continue;
            }
            if in_test {
                if line.starts_with('}') {
                    in_test = false;
                }
                continue;
            }
            if trimmed.starts_with("//") {
                continue;
            }
            let names_a_shell = SHELLS.iter().any(|shell| {
                trimmed.contains(&format!("Command::new(\"{shell}\")"))
                    || trimmed.contains(&format!("Command::new(r\"{shell}\")"))
            });
            let asks_for_a_command_string = trimmed.contains(".arg(\"-c\")");
            if !(names_a_shell || asks_for_a_command_string) {
                continue;
            }
            let exempt = ALLOWED_LINES
                .iter()
                .any(|(file, fragment, _)| relative.ends_with(file) && trimmed.contains(fragment));
            if !exempt {
                offenders_here.push((index + 1, trimmed.to_string()));
            }
        }
        for (line_number, line) in offenders_here {
            offenders.push(format!("{relative}:{line_number}: {line}"));
        }
    }

    assert!(
        offenders.is_empty(),
        "production code must not run a command through a shell: pass arguments to \
         Command::new instead, so no shell parses them:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn windows_separators_normalise_to_the_allowlist_form() {
    assert_eq!(
        normalize_separators(r"system\distro.rs"),
        "system/distro.rs",
        "a Windows path must match the allowlist, or the legitimate cmd /C ver \
         exemption silently stops working there"
    );
    assert_eq!(normalize_separators("system/distro.rs"), "system/distro.rs");
}
