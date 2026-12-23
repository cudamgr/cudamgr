//! Hold `docs/kb/json-schema.md` to the documents the binary actually prints.
//!
//! The page is the contract a script author reads, and it drifted twice in one day: the
//! `explain` shape grew `window` and the `verify --all` shape grew `skipped`, both after
//! the page had been written. A hand-written contract that nothing checks is a promise
//! nobody keeps.
//!
//! So every shape line the page states for a command this suite can run is parsed and
//! checked against a captured document. Field names are read from the page, never listed
//! here, because a list in the test would be the second copy that drifts.
//!
//! Unix only: the fixture needs a toolkit whose `bin/nvcc` is an executable stand-in, and
//! a shell script is the only portable way to write one here.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const PAGE: &str = include_str!("../docs/kb/json-schema.md");

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

fn write_executable(path: &Path, body: &str) {
    std::fs::write(path, body).expect("write");
    let mut perms = std::fs::metadata(path).expect("stat").permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms).expect("chmod");
}

/// Every `### \`command\`` section of the page with the first shape in it.
///
/// The shape is read from the whole section, not from one line, because a shape wraps:
/// `gc`'s is written across two lines and its nested item shape is on the second, which a
/// line-based reader mistook for the document's own shape.
fn documented_shapes() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut current: Option<(String, String)> = None;
    for line in PAGE.lines() {
        if let Some(rest) = line.strip_prefix("### `") {
            if let Some((name, body)) = current.take() {
                if let Some(shape) = shape_of(&body) {
                    out.push((name, shape));
                }
            }
            let name = rest.split('`').next().unwrap_or("").to_string();
            current = Some((name, String::new()));
            continue;
        }
        if line.starts_with("## ") {
            if let Some((name, body)) = current.take() {
                if let Some(shape) = shape_of(&body) {
                    out.push((name, shape));
                }
            }
            continue;
        }
        if let Some((_, body)) = current.as_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    if let Some((name, body)) = current.take() {
        if let Some(shape) = shape_of(&body) {
            out.push((name, shape));
        }
    }
    out
}

/// The first `{ ... }` in a section, with its braces counted so a nested shape does not
/// end it early.
fn shape_of(body: &str) -> Option<String> {
    let chars: Vec<char> = body.chars().collect();
    let start = chars.iter().position(|ch| *ch == '{')?;
    let mut depth = 0;
    for (index, ch) in chars.iter().enumerate().skip(start) {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let shape: String = chars[start..=index].iter().collect();
                    // A shape names fields; prose with a brace in it does not.
                    if !shape.contains(',') && !shape.contains(':') {
                        return None;
                    }
                    return Some(shape);
                }
            }
            _ => {}
        }
    }
    None
}

/// Identifiers in a shape that sit in a field position: after `{` or `,`, and before `,`,
/// `:`, `?` or `}`. The second element is true for a field the page marks optional, which
/// it does with a `?` and a sentence saying when it is absent.
fn field_names(shape: &str) -> Vec<(String, bool)> {
    let chars: Vec<char> = shape.chars().collect();
    let mut names = Vec::new();
    let mut index = 0;
    let mut after_field_boundary = false;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '{' || ch == ',' {
            after_field_boundary = true;
            index += 1;
            continue;
        }
        if ch == '_' || ch.is_ascii_alphanumeric() {
            let start = index;
            while index < chars.len()
                && (chars[index] == '_' || chars[index].is_ascii_alphanumeric())
            {
                index += 1;
            }
            let token: String = chars[start..index].iter().collect();
            let mut look = index;
            while look < chars.len() && chars[look] == ' ' {
                look += 1;
            }
            let terminator = chars.get(look).copied().unwrap_or(' ');
            if after_field_boundary && matches!(terminator, ',' | ':' | '?' | '}') {
                names.push((token, terminator == '?'));
            }
            after_field_boundary = false;
            continue;
        }
        if !ch.is_whitespace() {
            after_field_boundary = false;
        }
        index += 1;
    }
    names
}

/// Whether `key` appears anywhere in `value`, at any depth.
fn has_key(value: &serde_json::Value, key: &str) -> bool {
    match value {
        serde_json::Value::Object(map) => {
            map.contains_key(key) || map.values().any(|nested| has_key(nested, key))
        }
        serde_json::Value::Array(items) => items.iter().any(|item| has_key(item, key)),
        _ => false,
    }
}

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("cudamgr-schema-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).expect("home");
        let sandbox = Self { root };
        sandbox.toolkit("12.6.3");
        // A toolkit cudamgr did not install, found through `CUDA_HOME`. It is what makes
        // `verify --all` carry a `skipped` entry, and the page documents the shape of that
        // entry. Without it the array is empty on a CI runner with no distro CUDA, the
        // nested field names never appear, and the guard quietly checked less than it says.
        sandbox.system_toolkit("11.8");
        sandbox
    }

    fn system(&self) -> PathBuf {
        self.root.join("system/11.8")
    }

    fn system_toolkit(&self, version: &str) {
        let tree = self.root.join("system").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::create_dir_all(tree.join("lib64")).expect("lib64");
        std::fs::write(tree.join("include/cuda.h"), "// header").expect("header");
        std::fs::write(tree.join("lib64/libcudart.so"), "// runtime").expect("runtime");
        let (major, minor) = version.split_once('.').unwrap_or((version, "0"));
        write_executable(
            &tree.join("bin/nvcc"),
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release {major}.{minor}, V{major}.{minor}.0' ;;\n  --list-gpu-arch) echo 'compute_70' ;;\nesac\n"
            ),
        );
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    /// A toolkit tree that passes the checks with `PATH` empty, so the document for
    /// `verify` is a normal one rather than an error.
    fn toolkit(&self, version: &str) {
        let tree = self.home().join("versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::create_dir_all(tree.join("lib64")).expect("lib64");
        std::fs::write(tree.join("include/cuda_runtime.h"), "// header").expect("header");
        std::fs::write(tree.join("lib64/libcudart.so"), "// runtime").expect("runtime");
        write_executable(
            &tree.join("bin/nvcc"),
            "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release 12.6, V12.6.85' ;;\n  --list-gpu-arch) echo 'compute_75' ;;\n  *) out=\"\"; prev=\"\"; for a in \"$@\"; do if [ \"$prev\" = \"-o\" ]; then out=\"$a\"; fi; prev=\"$a\"; done; printf 'binary' > \"$out\" ;;\nesac\n",
        );
        let registry = format!(
            r#"{{"versions":[{{"version":"{version}","install_path":"{}","is_active":true,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}}],"active_version":"{version}"}}"#,
            tree.display()
        );
        std::fs::write(self.home().join("registry.json"), registry).expect("registry");
    }

    /// The `data` object of one command's document.
    fn data(&self, args: &[&str], stdin: Option<&str>) -> serde_json::Value {
        let mut command = cudamgr();
        command
            .args(args)
            .env("CUDAMGR_HOME", self.home())
            .env("HOME", self.home())
            .env("XDG_DATA_HOME", self.root.join("data"))
            .env("PATH", "")
            .env("CUDA_HOME", self.system())
            .env_remove("CUDAMGR_JSON");
        if let Some(text) = stdin {
            use std::io::Write;
            let mut child = command
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .expect("spawn");
            child
                .stdin
                .as_mut()
                .expect("stdin")
                .write_all(text.as_bytes())
                .expect("write stdin");
            let out = child.wait_with_output().expect("wait");
            return parse(&String::from_utf8_lossy(&out.stdout), args);
        }
        let out = command.output().expect("cudamgr runs");
        parse(&String::from_utf8_lossy(&out.stdout), args)
    }
}

fn parse(stdout: &str, args: &[&str]) -> serde_json::Value {
    let value: serde_json::Value = serde_json::from_str(stdout)
        .unwrap_or_else(|e| panic!("one document for {args:?} ({e}): {stdout}"));
    value
        .get("data")
        .cloned()
        .unwrap_or_else(|| panic!("a document with data for {args:?}: {stdout}"))
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The commands this suite can produce a document for. The rest of the page describes
/// commands that need a download, a toolkit this fixture does not build, or that change
/// state, and saying so here is better than pretending the page is fully covered.
fn document_for(sandbox: &Sandbox, command: &str) -> Option<serde_json::Value> {
    match command {
        "doctor" => Some(sandbox.data(&["doctor", "--json"], None)),
        "list" => Some(sandbox.data(&["list", "--json"], None)),
        "current" => Some(sandbox.data(&["current", "--json"], None)),
        "verify" => Some(sandbox.data(&["verify", "12.6.3", "--json"], None)),
        "verify --all" => Some(sandbox.data(&["verify", "--all", "--json"], None)),
        "gc" => Some(sandbox.data(&["gc", "--json"], None)),
        "bugreport" => Some(sandbox.data(&["bugreport", "--json"], None)),
        "explain" => Some(sandbox.data(
            &[
                "explain",
                "--json",
                "error: unsupported Microsoft Visual Studio version! Only the versions between \
                 2017 and 2022 (build versions 19.20 and 19.44) are supported!",
            ],
            None,
        )),
        _ => None,
    }
}

/// Every field the page states, found in the document the command prints.
#[test]
fn every_documented_field_is_one_the_binary_prints() {
    let shapes = documented_shapes();
    assert!(
        shapes.len() >= 8,
        "the page has to keep its shapes: only {} parsed",
        shapes.len()
    );

    let sandbox = Sandbox::new();
    let mut checked = 0;
    let mut unchecked: Vec<String> = Vec::new();
    let mut optional_seen = 0;
    for (command, shape) in &shapes {
        let fields = field_names(shape);
        if fields.is_empty() {
            // A JSON example in the page (`{"version":"2.44",...}`) is not a shape. Anything
            // else that parses to no fields is this parser failing, not the page.
            assert!(
                shape.contains("\":"),
                "a brace with neither field names nor JSON in it: {command} {shape}"
            );
            continue;
        }
        let Some(document) = document_for(&sandbox, command) else {
            unchecked.push(command.clone());
            continue;
        };
        for (field, optional) in fields {
            if optional {
                // The page says when an optional field is absent, and this fixture does not
                // compile anything or provoke a failure, so absence is the documented answer.
                // What it must not do is claim a name the document cannot produce at all,
                // which the required fields below cover.
                optional_seen += 1;
                continue;
            }
            assert!(
                has_key(&document, &field),
                "`{field}` is documented for `{command}` and is not in its document: {document}"
            );
        }
        if command == "verify --all" {
            // Ours, by path: a runner that happens to have `/opt/cuda` must not be what
            // makes this pass, or the test measures a different machine each time.
            let ours = sandbox.system().display().to_string();
            let found = document["skipped"]
                .as_array()
                .is_some_and(|list| list.iter().any(|entry| entry["path"] == ours.as_str()));
            assert!(
                found,
                "the fixture has to give this command a skipped toolkit at {ours}, or the \
                 nested shape is never checked: {document}"
            );
        }
        checked += 1;
    }

    // The floor is the point of the test: it can only pass while it is looking at most of
    // the shapes it parses.
    assert!(
        checked >= 6,
        "only {checked} commands were checked, and the rest were: {unchecked:?}"
    );
    assert!(
        optional_seen >= 3,
        "the page has to keep its optional markers, and {optional_seen} were read"
    );
}

/// The parser is the part that can lie, so it is fed shapes it has to read correctly,
/// including the nested one and the optional markers this page uses.
#[test]
fn the_shape_parser_reads_fields_and_not_values() {
    let shape = "{ ok, count, failed, toolkits: [<the document above>], skipped: [{ version, path, reason }] }";
    let read: Vec<String> = field_names(shape)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    for expected in [
        "ok", "count", "failed", "toolkits", "skipped", "version", "path", "reason",
    ] {
        assert!(
            read.iter().any(|field| field == expected),
            "{expected} in {read:?}"
        );
    }
    assert!(
        !read.iter().any(|field| field == "above"),
        "prose inside a shape is not a field: {read:?}"
    );

    let optional = "{ version, path, ok, compile_arch?, remedy?, checks: [{ name, ok }] }";
    let read = field_names(optional);
    for expected in ["compile_arch", "remedy", "name"] {
        assert!(
            read.iter().any(|(field, _)| field == expected),
            "{expected} in {read:?}"
        );
    }
    assert_eq!(
        read.iter().filter(|(_, optional)| *optional).count(),
        2,
        "two optional markers in that shape: {read:?}"
    );
}
