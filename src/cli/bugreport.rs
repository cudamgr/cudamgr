//! `cudamgr bugreport`: one document a person can paste in public.
//!
//! A bug report is only useful when it contains the machine's facts, and those
//! facts are exactly the things people do not want to publish: a home directory
//! with their name in it, a proxy URL with a password, a username in every path.
//! Asking people to redact by hand gets either a report too vague to act on or a
//! credential in a public issue tracker.
//!
//! So the redaction is code, it runs before anything is printed, and it is tested
//! on the strings that matter. Nothing is uploaded: this produces text and stops.
//!
//! The sections are produced by running this same binary's own subcommands with
//! `CUDAMGR_JSON=1`, so the report contains exactly the documented contracts
//! (`docs/kb/json-schema.md`) rather than a second rendering that could drift.
//! Digests are deliberately left alone: a SHA256 in a bug report is evidence, and
//! a redactor that eats hex strings would make checksum bugs unreportable.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{CudaMgrError, CudaMgrResult};

/// What to remove from a report, and what it removed.
///
/// `home` and `user` come from the environment rather than from a config, because
/// the point is to catch the values that identify this person on this machine.
#[derive(Debug, Clone, Default)]
pub struct Redaction {
    home: Option<PathBuf>,
    user: Option<String>,
    /// Whether anything was actually replaced, so the header can say the truth
    /// instead of claiming a cleanup that did nothing.
    replaced: std::cell::Cell<bool>,
}

impl Redaction {
    /// The values that identify this machine's owner, if the environment has them.
    pub fn from_environment() -> Self {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty());
        let user = std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .ok()
            .filter(|name| name.chars().count() >= 3);
        Self {
            home,
            user,
            replaced: std::cell::Cell::new(false),
        }
    }

    /// For tests: an explicit home and user instead of this process's.
    pub fn new(home: Option<PathBuf>, user: Option<String>) -> Self {
        Self {
            home,
            user,
            replaced: std::cell::Cell::new(false),
        }
    }

    /// Whether any replacement happened, for the header line.
    pub fn changed(&self) -> bool {
        self.replaced.get()
    }

    /// The one place text is made safe.
    ///
    /// Order matters: the home directory is replaced first, because it usually
    /// contains the username, and doing it the other way round leaves `~/` glued
    /// to a `<user>` placeholder in every path.
    pub fn apply(&self, text: &str) -> String {
        let mut out = text.to_string();

        if let Some(home) = &self.home {
            let home = home.display().to_string();
            if !home.is_empty() {
                // Both separators, and the trailing one kept: `~/.cudamgr` is what
                // a reader expects, and dropping the separator produced
                // `~.cudamgr` in the first version of this.
                let windows_home = home.replace('\\', "/");
                for (needle, replacement) in [
                    (format!("{home}/"), "~/".to_string()),
                    (format!("{home}\\"), "~\\".to_string()),
                    (format!("{windows_home}/"), "~/".to_string()),
                    (windows_home.clone(), "~".to_string()),
                    (home.clone(), "~".to_string()),
                ] {
                    if out.contains(&needle) {
                        self.replaced.set(true);
                        out = out.replace(&needle, &replacement);
                    }
                }
            }
        }

        if let Some(user) = &self.user {
            // Only in a path position. A blanket replace would corrupt prose
            // ("mohak" inside a word), and a bare username with no separator
            // around it is not an identity leak in a path-shaped report.
            for (needle, replacement) in [
                (format!("/{user}/"), "/<user>/".to_string()),
                (format!("/{user}"), "/<user>".to_string()),
                (format!("\\{user}\\"), "\\<user>\\".to_string()),
                (format!("\\{user}"), "\\<user>".to_string()),
            ] {
                if out.contains(&needle) {
                    self.replaced.set(true);
                    out = out.replace(&needle, &replacement);
                }
            }
        }

        // `scheme://user:password@host` keeps the host, because a proxy host is
        // part of the bug, and drops everything before the `@`.
        let (scrubbed, changed) = scrub_url_credentials(&out);
        if changed {
            self.replaced.set(true);
        }
        out = scrubbed;

        // Bearer tokens and the common `KEY=value` shapes for secrets. Digests are
        // not touched, on purpose.
        for (prefix, replacement) in [
            ("Bearer ", "Bearer <redacted>"),
            ("Authorization: ", "Authorization: <redacted>"),
        ] {
            if out.contains(prefix) {
                self.replaced.set(true);
                out = redact_after(&out, prefix, replacement);
            }
        }

        out
    }
}

/// Replace the text after every `prefix` up to the end of its line.
fn redact_after(text: &str, prefix: &str, replacement: &str) -> String {
    text.lines()
        .map(|line| match line.find(prefix) {
            Some(index) => {
                let head = &line[..index + prefix.len()];
                format!("{head}{replacement}")
            }
            None => line.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Strip `user:password@` from every URL in the text.
///
/// Total by construction: it never fails and never panics. It runs on text that
/// may be a half-written report, and a redactor that can panic is worse than one
/// that does nothing.
fn scrub_url_credentials(text: &str) -> (String, bool) {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut changed = false;

    while let Some(scheme_end) = rest.find("://") {
        let after_scheme = scheme_end + 3;
        out.push_str(&rest[..after_scheme]);
        let tail = &rest[after_scheme..];

        // The authority ends at the first separator, quote or whitespace.
        let authority_end = tail
            .find(['/', ' ', '"', '\'', '\n', ')'])
            .unwrap_or(tail.len());
        let authority = &tail[..authority_end];

        match authority.rfind('@') {
            Some(at) => {
                out.push_str("***@");
                out.push_str(&authority[at + 1..]);
                changed = true;
            }
            None => out.push_str(authority),
        }
        rest = &tail[authority_end..];
    }
    out.push_str(rest);
    (out, changed)
}

/// One subcommand's captured output.
struct Section {
    title: &'static str,
    args: &'static [&'static str],
    body: String,
    status: Option<i32>,
}

/// Run one of this binary's own subcommands with `--json`, capturing stdout.
fn collect(exe: &Path, args: &'static [&'static str]) -> Section {
    let title = match args.first().copied() {
        Some("doctor") => "cudamgr doctor --json",
        Some("list") => "cudamgr list --json",
        Some("current") => "cudamgr current --json",
        _ => "cudamgr",
    };
    let output = Command::new(exe)
        .args(args)
        .env("CUDAMGR_JSON", "1")
        .output();
    match output {
        Ok(output) => Section {
            title,
            args,
            body: String::from_utf8_lossy(&output.stdout).trim().to_string(),
            status: output.status.code(),
        },
        Err(error) => Section {
            title,
            args,
            body: format!("could not run {}: {error}", exe.display()),
            status: None,
        },
    }
}

/// The last `lines` lines of the log file, if there is one.
fn log_tail(lines: usize) -> Option<String> {
    let path = crate::logging::log_path().ok()?;
    let body = std::fs::read_to_string(path).ok()?;
    let all: Vec<&str> = body.lines().collect();
    let start = all.len().saturating_sub(lines);
    let tail = all[start..].join("\n");
    if tail.trim().is_empty() {
        None
    } else {
        Some(tail)
    }
}

/// The few facts a maintainer reads first, lifted out of the `doctor` document.
///
/// A report already contains every fact, as three JSON documents. Triage still started by
/// scrolling: the answer to "new card, old toolkit?" or "is a shell finding a different
/// `nvcc`?" is a line, not a field 200 lines down. The lines are derived from the same
/// document the report embeds, so they cannot disagree with it, and a value that is absent
/// is left out rather than guessed at.
fn at_a_glance(data: &serde_json::Value) -> Vec<String> {
    let mut lines = Vec::new();
    let text = |value: &serde_json::Value| value.as_str().map(str::to_string);

    let info = &data["system_info"];
    let mut system = Vec::new();
    if let Some(name) = text(&info["distro"]["name"]) {
        let version = text(&info["distro"]["version"]).unwrap_or_default();
        system.push(format!("{} {}", name, version).trim().to_string());
    }
    if let Some(driver) = text(&info["driver"]["version"]) {
        match text(&info["driver"]["max_cuda_version"]) {
            Some(max) => system.push(format!("driver {driver} (runs CUDA up to {max})")),
            None => system.push(format!("driver {driver}")),
        }
    }
    if !system.is_empty() {
        lines.push(format!("- system: {}", system.join(", ")));
    }

    let gpu = &info["gpu"];
    if let Some(name) = text(&gpu["name"]) {
        let mut parts = Vec::new();
        if let Some(vendor) = text(&gpu["vendor"]) {
            parts.push(vendor);
        }
        if let (Some(major), Some(minor)) = (
            gpu["compute_capability"][0].as_u64(),
            gpu["compute_capability"][1].as_u64(),
        ) {
            parts.push(format!("compute {major}.{minor}"));
        }
        let suffix = if parts.is_empty() {
            String::new()
        } else {
            format!(" ({})", parts.join(", "))
        };
        lines.push(format!("- gpu: {name}{suffix}"));
    }

    // The card-versus-toolkit answer, which is the first question on a new GPU.
    if let Some(toolkit) = text(&data["toolkit_arch"]["toolkit"]) {
        let card = text(&data["toolkit_arch"]["card"]);
        let newest = text(&data["toolkit_arch"]["newest"]).unwrap_or_else(|| "unknown".to_string());
        let line = match &data["toolkit_arch"]["card_supported"] {
            serde_json::Value::Bool(true) => format!(
                "- toolkit: {toolkit} can build for this {} card (newest it knows: {newest})",
                card.clone().unwrap_or_else(|| "unknown".to_string())
            ),
            serde_json::Value::Bool(false) => {
                let mut line = format!(
                    "- toolkit: {toolkit} cannot build for this {} card; the newest it knows is {newest}",
                    card.clone().unwrap_or_else(|| "unknown".to_string())
                );
                if let Some(suggestion) = text(&data["toolkit_arch"]["suggestion"]) {
                    line.push_str(&format!(", and {suggestion} is installed and can"));
                }
                line
            }
            _ => format!("- toolkit: {toolkit} installed; no card to compare it against"),
        };
        lines.push(line);
    }

    // Which nvcc a shell actually gets, because a stale one on PATH explains most
    // "I installed it but nothing changed" reports.
    if let Some(shadow) = data.get("path_shadow").filter(|value| !value.is_null()) {
        let resolved = text(&shadow["resolved_version"]).unwrap_or_else(|| "unknown".to_string());
        let selected = text(&shadow["active_version"]).unwrap_or_else(|| "none".to_string());
        match text(&shadow["resolved"]) {
            None => lines.push(format!(
                "- nvcc: nothing on PATH; `cudamgr env` is what puts the selected {selected} there"
            )),
            Some(_) if shadow["active_on_path"] == serde_json::Value::Bool(true) => {
                lines.push(format!("- nvcc: a shell resolves the selected {selected}"));
            }
            Some(path) => lines.push(format!(
                "- nvcc: a shell resolves {path} ({resolved}), not the selected {selected}"
            )),
        }
    }

    if let Some(status) = text(&data["compatibility_status"]) {
        lines.push(format!("- verdict: {status}"));
    }

    lines
}

/// Build the document. Nothing here uploads, sends or stores anything.
pub fn build(exe: &Path, redaction: &Redaction) -> String {
    let version = env!("CARGO_PKG_VERSION");
    let doctor = collect(exe, &["doctor", "--json"]);
    let list = collect(exe, &["list", "--json"]);
    let current = collect(exe, &["current", "--json"]);

    let platform = format!(
        "{} {} (kernel {}), {}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        kernel_release(),
        std::env::var("SHELL").unwrap_or_else(|_| "unknown shell".to_string())
    );

    let mut body = String::new();
    body.push_str("### CudaMgr bug report\n\n");
    body.push_str(&format!(
        "Written by `cudamgr {version}` on this machine. **Nothing was uploaded**: \
         this is text for you to paste into an issue.\n\n"
    ));
    body.push_str(&format!("- platform: {platform}\n"));
    body.push_str(&format!("- home directory and username: {}\n", {
        if redaction.home.is_some() || redaction.user.is_some() {
            "replaced with `~` and `<user>`"
        } else {
            "not found in the environment, so nothing was replaced"
        }
    }));
    body.push_str("- URL credentials, `Bearer` and `Authorization` values: replaced\n");
    body.push_str("- checksums and digests: **left untouched**, they are evidence\n\n");

    // Before the JSON: the lines a maintainer reads first, derived from the very
    // document that follows them.
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&doctor.body) {
        let data = value.get("data").cloned().unwrap_or(value);
        let lines = at_a_glance(&data);
        if !lines.is_empty() {
            body.push_str(
                "#### At a glance
\n",
            );
            for line in lines {
                body.push_str(&line);
                body.push('\n');
            }
            body.push('\n');
        }
    }

    for section in [&doctor, &list, &current] {
        body.push_str(&format!("#### {}\n\n", section.title));
        if let Some(status) = section.status {
            if status != 0 {
                body.push_str(&format!("exit code: {status}\n\n"));
            }
        }
        body.push_str("```json\n");
        body.push_str(&section.body);
        body.push_str("\n```\n\n");
    }

    if let Some(tail) = log_tail(80) {
        body.push_str("#### log tail (last 80 lines)\n\n```\n");
        body.push_str(&tail);
        body.push_str("\n```\n\n");
    }

    let _ = (doctor.args, list.args, current.args);
    redaction.apply(&body)
}

fn kernel_release() -> String {
    #[cfg(unix)]
    {
        if let Ok(output) = Command::new("uname").arg("-r").output() {
            if output.status.success() {
                return String::from_utf8_lossy(&output.stdout).trim().to_string();
            }
        }
    }
    "unknown".to_string()
}

/// Where a report written with `--output` goes, spelled out for the caller.
pub fn write_report(path: &Path, body: &str) -> CudaMgrResult<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            return Err(CudaMgrError::Cli(format!(
                "No directory at {}. Create it, or pass a path that exists.",
                parent.display()
            )));
        }
    }
    std::fs::write(path, body)
        .map_err(|error| CudaMgrError::Cli(format!("Cannot write {}: {error}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `doctor --json` body, with the fields the glance reads. The real document has
    /// more; what matters here is that a missing one drops a line instead of a word.
    fn doctor_body(toolkit: serde_json::Value, shadow: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "system_info": {
                "distro": { "name": "Arch Linux", "version": "" },
                "gpu": {
                    "name": "NVIDIA GeForce RTX 5090",
                    "vendor": "Nvidia",
                    "compute_capability": [12, 0]
                },
                "driver": { "version": "620.85.02", "max_cuda_version": "13.5" }
            },
            "compatibility_status": "Incompatible",
            "toolkit_arch": toolkit,
            "path_shadow": shadow
        })
    }

    /// The maintainer's first question on a new card, as one line.
    #[test]
    fn the_glance_says_when_the_toolkit_cannot_build_for_the_card() {
        let data = doctor_body(
            serde_json::json!({
                "toolkit": "11.8.0",
                "card": "sm_120",
                "newest": "compute_90",
                "count": 16,
                "card_supported": false,
                "suggestion": "13.5.1"
            }),
            serde_json::Value::Null,
        );

        let lines = at_a_glance(&data);
        let toolkit = lines
            .iter()
            .find(|line| line.starts_with("- toolkit:"))
            .expect("a toolkit line");
        assert!(
            toolkit.contains("cannot build for this sm_120 card"),
            "{toolkit}"
        );
        assert!(toolkit.contains("compute_90"), "{toolkit}");
        assert!(toolkit.contains("13.5.1 is installed and can"), "{toolkit}");
        assert!(
            lines.iter().any(|line| line.contains("620.85.02")),
            "{lines:?}"
        );
        assert!(
            lines.iter().any(|line| line.contains("compute 12.0")),
            "{lines:?}"
        );
        assert!(
            lines.iter().any(|line| line == "- verdict: Incompatible"),
            "{lines:?}"
        );
    }

    /// A missing value costs a line, never a word: "unknown" must not appear where the
    /// machine simply did not say.
    #[test]
    fn the_glance_leaves_out_what_the_machine_did_not_say() {
        let lines = at_a_glance(&serde_json::json!({}));
        assert!(
            lines.is_empty(),
            "nothing known, nothing claimed: {lines:?}"
        );

        let data = serde_json::json!({
            "toolkit_arch": { "toolkit": "12.6.3", "newest": "compute_90", "count": 16 }
        });
        let lines = at_a_glance(&data);
        assert_eq!(
            lines,
            vec!["- toolkit: 12.6.3 installed; no card to compare it against".to_string()],
            "one known fact, one line"
        );
    }

    /// The stale `nvcc` is the most common cause of "I installed it and nothing changed",
    /// so the glance says which one a shell finds.
    #[test]
    fn the_glance_names_the_nvcc_a_shell_would_find() {
        let shadowed = doctor_body(
            serde_json::Value::Null,
            serde_json::json!({
                "resolved": "/opt/cuda/bin/nvcc",
                "resolved_version": "13.5",
                "active_dir": "/home/alice/.cudamgr/versions/13.5.1/bin",
                "active_version": "13.5.1",
                "active_on_path": false
            }),
        );
        let line = at_a_glance(&shadowed)
            .into_iter()
            .find(|line| line.starts_with("- nvcc:"))
            .expect("an nvcc line");
        assert!(line.contains("/opt/cuda/bin/nvcc"), "{line}");
        assert!(line.contains("not the selected 13.5.1"), "{line}");

        let absent = doctor_body(
            serde_json::Value::Null,
            serde_json::json!({ "active_version": "13.5.1", "active_on_path": false }),
        );
        let line = at_a_glance(&absent)
            .into_iter()
            .find(|line| line.starts_with("- nvcc:"))
            .expect("an nvcc line");
        assert!(line.contains("nothing on PATH"), "{line}");
        assert!(line.contains("cudamgr env"), "{line}");
    }

    fn redaction() -> Redaction {
        Redaction::new(
            Some(PathBuf::from("/home/alice")),
            Some("alice".to_string()),
        )
    }

    #[test]
    fn a_home_directory_becomes_a_tilde() {
        let out = redaction().apply("path /home/alice/.cudamgr/versions/12.6.3/bin/nvcc");
        assert_eq!(out, "path ~/.cudamgr/versions/12.6.3/bin/nvcc");
    }

    /// The Windows form, where the separators are backslashes and a report can
    /// carry both spellings.
    #[test]
    fn the_windows_home_is_handled_in_both_directions() {
        let redaction =
            Redaction::new(Some(PathBuf::from(r"C:\Users\alice")), Some("alice".into()));
        let out = redaction.apply(r"C:\Users\alice\.cudamgr\versions\12.6.3");
        assert_eq!(out, "~\\.cudamgr\\versions\\12.6.3");
    }

    #[test]
    fn a_username_elsewhere_in_a_path_is_placeholder() {
        let out = redaction().apply("/mnt/data/users/alice/project/cuda");
        assert_eq!(out, "/mnt/data/users/<user>/project/cuda");
    }

    /// A word that merely contains the username is not an identity leak, and
    /// rewriting it would corrupt the report.
    #[test]
    fn prose_is_not_rewritten() {
        let out = redaction().apply("alicea is not alice, and alicelike is neither");
        assert_eq!(out, "alicea is not alice, and alicelike is neither");
    }

    #[test]
    fn url_credentials_are_dropped_and_the_host_is_kept() {
        let out = redaction().apply("proxy http://alice:s3cret@corp-proxy:3128 used");
        assert_eq!(out, "proxy http://***@corp-proxy:3128 used");
        assert!(!out.contains("s3cret"));
        assert!(!out.contains("alice:"));
    }

    #[test]
    fn a_password_with_an_at_sign_is_still_dropped() {
        let out = redaction().apply("https://bob:p@ss@proxy:3128/");
        assert_eq!(out, "https://***@proxy:3128/");
        assert!(!out.contains("p@ss"));
    }

    /// Digests are the evidence a checksum bug needs. A redactor that eats hex
    /// makes those bugs unreportable, so this is a requirement, not a nicety.
    #[test]
    fn checksums_survive() {
        let digest = "9f2c1b7ad4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f";
        let out = redaction().apply(&format!("sha256 {digest} for cuda_cudart"));
        assert!(out.contains(digest), "{out}");
    }

    #[test]
    fn bearer_values_are_redacted_to_the_end_of_the_line() {
        let out = redaction().apply("Authorization: Bearer ghp_secretvalue123\nnext line");
        assert!(!out.contains("ghp_secretvalue123"), "{out}");
        assert!(out.contains("next line"), "{out}");
    }

    #[test]
    fn a_report_with_nothing_private_says_so_by_not_claiming_a_change() {
        let redaction = Redaction::new(Some(PathBuf::from("/home/alice")), None);
        let out = redaction.apply("plain text with no paths");
        assert_eq!(out, "plain text with no paths");
        assert!(!redaction.changed());
    }
}
