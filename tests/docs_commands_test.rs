//! The first-run page has to describe the binary that exists.
//!
//! A walkthrough is the one document a new user follows literally, and it rots quietly: a
//! flag is renamed, a subcommand gains a required argument, and the page keeps telling
//! people to run something that errors. Nobody notices, because the page is prose and prose
//! has no compiler.
//!
//! So the page is checked against `--help`. Every command it names must exist, every flag it
//! shows must appear in that command's help, and every relative link must resolve. The check
//! runs `cudamgr --help` against the binary this test was built with, which is the same
//! binary the release ships.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

const PAGE: &str = include_str!("../docs/first-run.md");

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

/// The help text for a command path, cached by the test that asks for it.
fn help_for(path: &[String]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_cudamgr"))
        .args(path)
        .arg("--help")
        .output()
        .unwrap_or_else(|e| panic!("could not run cudamgr {}: {}", path.join(" "), e));

    // clap prints help on stdout and, for an unknown command, usage on stderr. Either way
    // the text is what a user would see.
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    text
}

/// Every `cudamgr ...` invocation in the page, as its argument list.
///
/// Only spans that a reader would copy are considered: fenced blocks, indented code, and
/// inline code. Prose such as "cudamgr installs under your home" is skipped because the
/// token after the name is not a subcommand.
fn invocations() -> BTreeSet<Vec<String>> {
    let mut spans: Vec<String> = Vec::new();
    let mut in_fence = false;
    let mut fence: Vec<String> = Vec::new();

    for line in PAGE.lines() {
        if line.trim_start().starts_with("```") {
            if in_fence {
                spans.push(fence.join("\n"));
                fence.clear();
                in_fence = false;
            } else {
                in_fence = true;
            }
            continue;
        }

        if in_fence {
            fence.push(line.to_string());
            continue;
        }

        // Inline code in prose and in tables.
        let mut rest = line;
        while let Some(open) = rest.find('`') {
            let after = &rest[open + 1..];
            let Some(close) = after.find('`') else { break };
            spans.push(after[..close].to_string());
            rest = &after[close + 1..];
        }
    }

    let shell_end = |token: &str| {
        token.contains('|')
            || token.contains('>')
            || token.contains('<')
            || token.contains(';')
            || token.contains('&')
            || token.contains('#')
            || token.contains('`')
            || token == "then"
            || token == "or"
    };

    let mut found = BTreeSet::new();

    for span in spans {
        // A fenced block usually holds several commands, one per line, and a line can hold
        // more than one (inside `$(...)`). Both are command boundaries.
        for line in span.split('\n') {
            let tokens: Vec<&str> = line.split_whitespace().collect();

            for (index, token) in tokens.iter().enumerate() {
                if *token != "cudamgr" {
                    continue;
                }

                let mut args: Vec<String> = Vec::new();
                for next in &tokens[index + 1..] {
                    if *next == "cudamgr" || shell_end(next) {
                        break;
                    }
                    // `<version>` and friends are placeholders, not arguments.
                    if next.starts_with('<') || next.starts_with("$(") {
                        break;
                    }
                    let cleaned = next.trim_matches(|c: char| {
                        matches!(c, ',' | '.' | ')' | '"' | '\'' | ';' | ':')
                    });
                    if cleaned.is_empty() {
                        break;
                    }
                    args.push(cleaned.to_string());
                }

                if !args.is_empty() {
                    found.insert(args);
                }
            }
        }
    }

    found
}

fn top_level_help() -> String {
    help_for(&[])
}

fn is_known_subcommand(name: &str) -> bool {
    // The Commands: list is the authority; matching a whole word keeps `install` from
    // matching `installer`.
    top_level_help().lines().any(|line| {
        line.trim_start()
            .strip_prefix(name)
            .is_some_and(|rest| rest.starts_with(' ') || rest.is_empty())
            && line.starts_with("  ")
    })
}

#[test]
fn every_command_in_the_walkthrough_exists() {
    let mut problems: Vec<String> = Vec::new();
    let top = top_level_help();

    for args in invocations() {
        let first = &args[0];

        if first.starts_with('-') {
            // A global flag, such as `cudamgr --version`.
            if !top.contains(first.as_str()) {
                problems.push(format!("global flag {} is not in --help", first));
            }
            continue;
        }

        if !is_known_subcommand(first) {
            problems.push(format!(
                "`cudamgr {}` is not a subcommand in --help",
                args.join(" ")
            ));
            continue;
        }

        // `cudamgr cudnn install 9.5` is two levels deep.
        let mut path = vec![first.clone()];
        let mut rest = &args[1..];
        if first == "cudnn" {
            if let Some(child) = rest.first() {
                if !child.starts_with('-') && !child.chars().all(|c| c.is_ascii_digit()) {
                    path.push(child.clone());
                    rest = &rest[1..];
                }
            }
        }

        let help = help_for(&path);
        for token in rest {
            let is_flag = token.starts_with("--") || (token.starts_with('-') && token.len() == 2);
            if is_flag && !help.contains(token.as_str()) {
                problems.push(format!(
                    "`{}` is shown for `cudamgr {}` but missing from its help",
                    token,
                    path.join(" ")
                ));
            }
        }
    }

    assert!(
        problems.is_empty(),
        "the first-run page and the binary disagree:\n  {}\n\n\
         Either the page is stale or the help lost something a user is told to type.",
        problems.join("\n  ")
    );
}

#[test]
fn the_walkthrough_actually_names_commands() {
    // A parser that finds nothing would pass every other assertion here.
    let found = invocations();
    assert!(
        found.len() >= 10,
        "only {} invocations were found in the page, so the extractor is broken: {:?}",
        found.len(),
        found
    );
}

#[test]
fn the_extractor_finds_the_commands_written_in_prose_and_tables() {
    // The three shapes the page uses: a fenced block, an inline command in a sentence, and
    // a command inside a table cell. If any of them stopped being parsed, the flag check
    // above would pass for the wrong reason.
    let found = invocations();

    for expected in [
        vec!["install", "12.6", "--minimal"],
        vec!["verify", "12.6", "--compile"],
        vec!["doctor", "--update-registry"],
        vec!["update", "--check"],
        vec!["uninstall", "12.6", "--yes"],
    ] {
        let as_strings: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
        assert!(
            found.contains(&as_strings),
            "the extractor missed `cudamgr {}`; it found {:?}",
            as_strings.join(" "),
            found
        );
    }
}

/// Every shell block on the page has to be valid shell.
///
/// Command check above proves each `cudamgr` line exists; this proves the block around it
/// would not die at a quoting error, which is the mistake prose invites and no compiler
/// catches. Skipped where there is no `sh`, since the page is read on Windows too.
#[cfg(unix)]
#[test]
fn every_shell_block_parses() {
    let mut blocks: Vec<(usize, String)> = Vec::new();
    let mut current: Option<(usize, Vec<String>)> = None;

    for (number, line) in PAGE.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            if let Some((start, body)) = current.take() {
                blocks.push((start, body.join("\n")));
            } else if trimmed.starts_with("```sh") || trimmed.starts_with("```bash") {
                current = Some((number + 1, Vec::new()));
            }
            continue;
        }
        if let Some((_, body)) = current.as_mut() {
            body.push(line.to_string());
        }
    }

    assert!(
        blocks.len() >= 5,
        "found only {} shell blocks, so the fence parser is broken",
        blocks.len()
    );

    let dir = std::env::temp_dir().join(format!("cudamgr-docs-sh-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");

    let mut broken: Vec<String> = Vec::new();
    for (index, (start, body)) in blocks.iter().enumerate() {
        let file = dir.join(format!("block-{index}.sh"));
        std::fs::write(&file, body).expect("write block");
        let status = Command::new("sh")
            .arg("-n")
            .arg(&file)
            .status()
            .expect("run sh -n");
        if !status.success() {
            broken.push(format!("block at line {start}"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        broken.is_empty(),
        "these blocks are not valid shell: {broken:?}"
    );
}

#[test]
fn every_relative_link_resolves() {
    // Links in a page are relative to the page, not to the repository root.
    let root = repo_root().join("docs");
    let mut missing: Vec<String> = Vec::new();

    let mut rest = PAGE;
    while let Some(open) = rest.find("](") {
        let after = &rest[open + 2..];
        let Some(close) = after.find(')') else { break };
        let target = &after[..close];
        rest = &after[close + 1..];

        if target.starts_with("http") || target.starts_with('#') {
            continue;
        }

        // Drop an anchor and any title.
        let path = target.split('#').next().unwrap_or(target).trim();
        if path.is_empty() {
            continue;
        }
        if !root.join(path).exists() {
            missing.push(path.to_string());
        }
    }

    assert!(
        missing.is_empty(),
        "the page links to files that do not exist: {:?}",
        missing
    );
}
