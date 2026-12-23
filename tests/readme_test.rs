//! The README's command table names what the binary actually has.
//!
//! The table is the second thing a reader sees, after the install line, and it is edited by
//! hand. A subcommand added to clap and not to the table is invisible to everyone who has not
//! read `--help`, and a row for a command that was renamed is a broken promise that costs a
//! reader a support thread.
//!
//! The source of truth here is the binary's own `--help`, not a list in this file: a test that
//! hard-codes the subcommands would pass while the table and the binary agreed on something
//! that no longer exists. `docs/kb/shell-activation.md` already holds its own guard for the
//! `ARGV` table, and this is the same rule applied to prose.

use std::path::Path;
use std::process::Command;

/// The subcommand names clap prints in `cudamgr --help`.
fn subcommands() -> Vec<String> {
    let out = Command::new(env!("CARGO_BIN_EXE_cudamgr"))
        .arg("--help")
        .env_remove("CUDAMGR_JSON")
        .output()
        .expect("cudamgr --help runs");
    assert!(out.status.success(), "cudamgr --help failed");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();

    let commands = text
        .split("Commands:")
        .nth(1)
        .unwrap_or_else(|| panic!("no Commands section in --help:\n{text}"));
    let mut names = Vec::new();
    let mut started = false;
    for line in commands.lines() {
        // The block ends at the first blank line. Without that, the `Examples:` section
        // further down the help starts with "  cudamgr doctor ..." and the parser reads
        // `cudamgr` as a subcommand, which is exactly what the first run of this test did.
        if line.trim().is_empty() {
            if started {
                break;
            }
            continue;
        }
        // Entries are indented by two spaces and start with the name; the trailing `help`
        // entry is clap's own and is not this project's subcommand.
        let Some(rest) = line.strip_prefix("  ") else {
            break;
        };
        let Some(name) = rest.split_whitespace().next() else {
            continue;
        };
        if !name.chars().all(|c| c.is_ascii_lowercase()) {
            continue;
        }
        started = true;
        if name == "help" {
            continue;
        }
        names.push(name.to_string());
    }
    names
}

/// The first cell of every row in the README's Commands table, as the words after `cudamgr`.
fn table_commands(text: &str) -> Vec<(String, String)> {
    let start = text
        .find("## Commands")
        .unwrap_or_else(|| panic!("README.md has no Commands section"));
    let rest = &text[start..];
    let end = rest[1..]
        .find("\n## ")
        .map(|index| index + 1)
        .unwrap_or(rest.len());
    let section = &rest[..end];

    let mut rows = Vec::new();
    for line in section.lines() {
        let Some(cells) = line.strip_prefix("| ") else {
            continue;
        };
        let mut parts = cells.split(" | ");
        let first = parts.next().unwrap_or_default().trim();
        let Some(elided) = first.strip_prefix('`') else {
            continue;
        };
        let Some(command) = elided.split('`').next() else {
            continue;
        };
        let Some(after) = command.strip_prefix("cudamgr ") else {
            continue;
        };
        let word = after.split_whitespace().next().unwrap_or_default();
        // `cudamgr --json <command>` is a flag in front of a command, not a command.
        if word.is_empty() || word.starts_with('-') {
            continue;
        }
        rows.push((word.to_string(), line.trim().to_string()));
    }
    rows
}

fn readme() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("README.md");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

#[test]
fn every_subcommand_has_a_row() {
    let names = subcommands();
    let rows = table_commands(&readme());
    let listed: Vec<&str> = rows.iter().map(|(name, _)| name.as_str()).collect();

    assert!(
        names.len() >= 15,
        "only {} subcommands were read from --help, so this test is not measuring much: {names:?}",
        names.len()
    );
    for name in &names {
        assert!(
            listed.contains(&name.as_str()),
            "README.md has no row for `cudamgr {name}`, which the binary accepts and `--help` \
             lists. The table is what a reader who never ran `--help` works from."
        );
    }
}

#[test]
fn every_row_names_a_subcommand_that_exists() {
    let names = subcommands();
    let rows = table_commands(&readme());

    assert!(
        rows.len() >= 15,
        "only {} rows were read from the Commands table: {rows:?}",
        rows.len()
    );
    for (name, row) in &rows {
        assert!(
            names.iter().any(|subcommand| subcommand == name),
            "README.md documents `cudamgr {name}`, which the binary does not have: {row}"
        );
    }
}

/// The parser is the part that can lie, so it is fed a table with the two defects it exists
/// to catch: a command that is missing, and a command that is gone.
#[test]
fn a_table_that_disagrees_is_caught() {
    let table = "\n## Commands\n\n\
                 | Command | What it does |\n\
                 |---|---|\n\
                 | `cudamgr doctor` | check |\n\
                 | `cudamgr frobnicate <x>` | no such command |\n\
                 | `cudamgr --json <command>` | a flag, not a command |\n\
                 \n## Next\n";

    let rows = table_commands(table);

    assert_eq!(
        rows.iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["doctor", "frobnicate"],
        "the flag row must not be read as a command"
    );
    let names = subcommands();
    assert!(
        names.iter().any(|name| name == "doctor"),
        "the fixture expects the binary to have doctor"
    );
    assert!(
        !names.iter().any(|name| name == "frobnicate"),
        "the fixture's stale row has to be one the binary does not have"
    );
    assert!(
        !rows.iter().any(|(name, _)| name == "gc"),
        "the fixture deliberately omits a real subcommand, so the missing-row test has a case"
    );
}
