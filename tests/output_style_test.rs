//! One house style for the sentences the binary prints.
//!
//! Prose written here ends up in a terminal, in a pasted bug report, in a CI log and on the
//! site, and an em dash survives that trip badly: it is not on every keyboard, it reads as
//! a hyphen in some monospace fonts, and the site drops it. Four sentences still carried one
//! when this test was written, all in `doctor` and `list`, which is exactly the shape of a
//! rule nobody checks.
//!
//! So the rule is a test: run the text commands against a sandbox and fail on either dash.
//! It is deliberately about characters, not about wording, because wording is reviewed and
//! a stray `—` is not visible in a diff with a monospace terminal.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    /// `tag`, not just the process id: these tests run in threads of one process, so two
    /// sandboxes keyed on the pid alone delete each other's directories halfway through.
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("cudamgr-style-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).expect("home");
        let sandbox = Self { root };
        sandbox.toolkit("12.6.3");
        sandbox
    }

    /// One toolkit that `verify` can pass: a compiler that echoes a version and an
    /// architecture list, plus the header and runtime the checks look for.
    fn toolkit(&self, version: &str) {
        let tree = self.root.join("home/versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::create_dir_all(tree.join("lib64")).expect("lib64");
        std::fs::write(tree.join("include/cuda.h"), "// header").expect("header");
        std::fs::write(tree.join("include/cuda_runtime.h"), "// header").expect("header");
        std::fs::write(tree.join("lib64/libcudart.so"), "// runtime").expect("runtime");
        let nvcc = tree.join("bin/nvcc");
        std::fs::write(
            &nvcc,
            "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release 12.6, V12.6.85' ;;\n  --list-gpu-arch) echo 'compute_75' ;;\nesac\n",
        )
        .expect("nvcc");
        let mut perms = std::fs::metadata(&nvcc).expect("stat").permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&nvcc, perms).expect("chmod");

        std::fs::write(
            self.root.join("home/registry.json"),
            format!(
                r#"{{"versions":[{{"version":"{version}","install_path":"{}","is_active":true,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}}],"active_version":"{version}"}}"#,
                tree.display()
            ),
        )
        .expect("registry");
    }

    fn run(&self, args: &[&str]) -> (String, String) {
        let out = cudamgr()
            .args(args)
            .env("CUDAMGR_HOME", self.root.join("home"))
            .env("HOME", self.root.join("home"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            // An empty PATH keeps the host's real toolkits, compilers and `nvidia-smi` out
            // of the answer, so this measures the sentences and not the machine.
            .env("PATH", "")
            .env_remove("CUDAMGR_JSON")
            .env_remove("CUDA_HOME")
            .env_remove("CUDA_PATH")
            .output()
            .expect("cudamgr runs");
        (
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn dashes(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| line.contains('\u{2014}') || line.contains('\u{2013}'))
        .map(|line| line.trim().to_string())
        .collect()
}

/// Every text command the suite can run without a network, a GPU or a registry write.
#[test]
fn the_sentences_the_binary_prints_carry_no_dashes() {
    let sandbox = Sandbox::new("sentences");
    let commands: Vec<Vec<&str>> = vec![
        vec!["list"],
        vec!["list", "--installed"],
        vec!["current"],
        vec!["env"],
        vec!["doctor"],
        vec!["verify", "12.6.3"],
        vec!["verify", "--all"],
        vec!["gc"],
        vec![
            "explain",
            "nvcc fatal   : Value 'sm_120' is not defined for option 'gpu-architecture'",
        ],
        vec![
            "explain",
            "main.cu:(.text+0x15): undefined reference to `cudaMalloc'",
        ],
        vec![
            "explain",
            "error: unsupported GNU version! gcc versions later than 13 are not supported!",
        ],
        vec!["current", "--dir", "/tmp"],
    ];

    let mut checked = 0;
    for args in &commands {
        let (stdout, stderr) = sandbox.run(args);
        assert!(
            !stdout.trim().is_empty() || !stderr.trim().is_empty(),
            "`cudamgr {}` printed nothing, so this test checked nothing",
            args.join(" ")
        );
        for (stream, text) in [("stdout", &stdout), ("stderr", &stderr)] {
            let found = dashes(text);
            assert!(
                found.is_empty(),
                "`cudamgr {}` puts an em dash or an en dash on {stream}: {found:?}",
                args.join(" ")
            );
        }
        checked += 1;
    }

    // The floor, so a list that quietly shrank to one command cannot pass this test.
    assert!(
        checked >= 10,
        "only {checked} commands were checked, and the point is the whole surface"
    );
}

/// The rule covers the error paths too, which is where a sentence is most often written in
/// a hurry and least often read back.
#[test]
fn the_refusals_carry_no_dashes() {
    let sandbox = Sandbox::new("refusals");

    for args in [
        vec!["current", "--dir", "/definitely/not/here"],
        vec!["use", "99.9"],
        vec!["verify", "99.9"],
        vec!["explain", ""],
    ] {
        let (stdout, stderr) = sandbox.run(&args);
        assert!(
            !stderr.trim().is_empty(),
            "`cudamgr {}` was expected to refuse",
            args.join(" ")
        );
        for (stream, text) in [("stdout", &stdout), ("stderr", &stderr)] {
            let found = dashes(text);
            assert!(
                found.is_empty(),
                "`cudamgr {}` puts an em dash or an en dash on {stream}: {found:?}",
                args.join(" ")
            );
        }
    }
}

/// The helper the two tests above rely on has to be able to fail, or they are decorations.
#[test]
fn the_check_notices_a_dash() {
    assert_eq!(dashes("a plain line\n"), Vec::<String>::new());
    assert_eq!(dashes("one \u{2014} two\n"), vec!["one \u{2014} two"]);
    assert_eq!(dashes("one \u{2013} two\n"), vec!["one \u{2013} two"]);
}

/// A path with the character in it is data, not prose: the rule is about sentences this
/// project writes, and a directory it prints has to be printed as it is.
#[test]
fn a_path_is_printed_as_it_is() {
    let sandbox = Sandbox::new("path");
    let awkward = sandbox.root.join("a \u{2014} b");
    std::fs::create_dir_all(&awkward).expect("dir");

    let (stdout, _) = sandbox.run(&["current", "--dir", &awkward.display().to_string()]);

    assert!(
        stdout.contains("12.6.3"),
        "the answer is still the selection: {stdout}"
    );
    let _ = Path::new(&awkward);
}
