//! The card-versus-toolkit answer, proved with a real executable on both platforms.
//!
//! Every other test in this area fakes `nvcc` with a shell script, which cannot work on
//! Windows: the toolkit's compiler there is `nvcc.exe`, and a `.bat` renamed to `.exe` is
//! not a program. So this file compiles two tiny stubs with `rustc` - one that answers
//! `--version` and `--list-gpu-arch` like `nvcc`, one that answers `--query-gpu` like
//! `nvidia-smi` - and runs the real binary against them.
//!
//! That makes the same test meaningful on `ubuntu-latest` and on `windows-latest`: on both,
//! `doctor` has to find the toolkit's compiler by the name the platform uses, read its
//! list, and compare it with the card the driver reports.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

const NVCC_STUB: &str = r#"
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version") {
        println!("Cuda compilation tools, release 11.8, V11.8.89");
        return;
    }
    if args.iter().any(|a| a == "--list-gpu-arch") {
        // CUDA 11.8.0's list, which does not include a Blackwell card.
        print!("compute_75\ncompute_86\ncompute_90\n");
        return;
    }
}
"#;

const SMI_STUB: &str = r#"
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a.starts_with("--query-gpu")) {
        println!("NVIDIA GeForce RTX 5090, 32768, 620.85.02, 00000000:01:00.0, 12.0");
        return;
    }
    println!("| NVIDIA-SMI 620.85.02   KMD Version: 620.85.02   CUDA UMD Version: 13.5 |");
}
"#;

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// Compile `source` into a program called `name`, once per process.
fn stub(name: &str, source: &str) -> &'static Path {
    static DIRS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();
    let (nvcc, smi) = DIRS.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("cudamgr-stub-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("stub dir");
        (dir.join(exe("nvcc")), dir.join(exe("nvidia-smi")))
    });
    let (nvcc, smi) = (nvcc, smi);
    let target = match name {
        "nvcc" => nvcc,
        _ => smi,
    };
    if !target.exists() {
        let src = target.with_extension("rs");
        std::fs::write(&src, source).expect("write stub");
        let out = Command::new("rustc")
            .arg("--edition=2021")
            .arg("-O")
            .arg("-o")
            .arg(target)
            .arg(&src)
            .output()
            .expect("rustc has to be available to compile the stub");
        assert!(
            out.status.success(),
            "rustc failed: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    target
}

struct Sandbox {
    root: PathBuf,
    /// Entries as JSON values, not as formatted strings: a Windows install path is full
    /// of backslashes, and a template that drops one into a JSON string unescaped is not
    /// a registry at all. `C:\Users\...` reads as the escape `\U`, the loader rightly
    /// quarantines the file as corrupt, and the test then measures an empty registry
    /// instead of the thing it meant to measure. It cost one red Windows job on 22
    /// December 2026 to learn that.
    entries: Vec<serde_json::Value>,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("cudamgr-stub-sandbox-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).expect("home");
        let sandbox = Self {
            root,
            entries: Vec::new(),
        };
        sandbox.write_registry();
        sandbox
    }

    /// A toolkit tree whose `nvcc` is the compiled stub, registered and not selected.
    fn toolkit(&mut self, version: &str) {
        let tree = self.root.join("home/versions").join(version);
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::create_dir_all(tree.join("lib64")).expect("lib64");
        std::fs::write(tree.join("include/cuda_runtime.h"), "// header").expect("header");
        let runtime = if cfg!(windows) {
            tree.join("lib64/cudart64_12.dll")
        } else {
            tree.join("lib64/libcudart.so")
        };
        std::fs::write(runtime, "// runtime").expect("runtime");
        std::fs::copy(stub("nvcc", NVCC_STUB), tree.join("bin").join(exe("nvcc")))
            .expect("copy the nvcc stub into the tree");

        self.entries.push(serde_json::json!({
            "version": version,
            "install_path": tree.to_string_lossy(),
            "is_active": false,
            "install_date": "2026-01-01T00:00:00Z",
            "size_bytes": 1
        }));
        self.write_registry();
    }

    fn write_registry(&self) {
        let body = serde_json::json!({
            "versions": self.entries,
            "active_version": null
        });
        std::fs::write(self.root.join("home/registry.json"), body.to_string()).expect("registry");
    }

    fn run(&self, args: &[&str]) -> (String, String, bool) {
        let out = Command::new(env!("CARGO_BIN_EXE_cudamgr"))
            .args(args)
            .env("CUDAMGR_HOME", self.root.join("home"))
            .env("HOME", self.root.join("home"))
            .env("USERPROFILE", self.root.join("home"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            // The directory that holds both stubs, and nothing else: this host's real
            // `nvidia-smi` and `nvcc` stay out of the answer.
            .env("PATH", stub("nvidia-smi", SMI_STUB).parent().expect("dir"))
            .env_remove("CUDAMGR_JSON")
            .env_remove("CUDA_HOME")
            .env_remove("CUDA_PATH")
            .output()
            .expect("cudamgr runs");
        (
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
            out.status.success(),
        )
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The whole answer, from a card the driver reports to a toolkit list read from a real
/// executable, with nothing selected.
#[test]
fn doctor_compares_a_real_card_with_a_real_compiler_on_this_platform() {
    let mut sandbox = Sandbox::new("answer");
    sandbox.toolkit("11.8.0");

    let (stdout, stderr, _) = sandbox.run(&["doctor", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("one document ({e}): {stdout}{stderr}"));

    let support = &value["data"]["toolkit_arch"];
    assert_eq!(support["toolkit"], "11.8.0", "{stdout}");
    assert_eq!(support["newest"], "compute_90", "{stdout}");
    assert_eq!(
        support["selected"], false,
        "nothing is selected on this machine: {stdout}"
    );

    // The card half is a Linux assertion, and the reason is the platform, not the code: Windows
    // reads the adapter and its compute capability from WMI, so a runner with `Microsoft Hyper-V
    // Video` has no NVIDIA card for a PATH'd `nvidia-smi` stub to describe. The driver half is
    // still read from the stub, which is why the document above carries `620.85.02` on both.
    #[cfg(unix)]
    {
        assert_eq!(
            support["card"], "sm_120",
            "the card came from the driver: {stdout}"
        );
        assert_eq!(support["card_supported"], false, "{stdout}");

        // And the prose says the same thing, because both views come from one document.
        let (prose, _, _) = sandbox.run(&["doctor"]);
        assert!(
            prose.contains("cannot build for this sm_120 card"),
            "the sentence has to match the document: {prose}"
        );
    }
    #[cfg(windows)]
    {
        // A runner has no NVIDIA adapter, so the answer is still an answer: the toolkit list was
        // read from a real executable, and the card is simply not there to compare.
        assert!(
            support["card"].is_null(),
            "no NVIDIA adapter means no card, not a guessed one: {stdout}"
        );
        assert_ne!(
            support["card_supported"],
            serde_json::json!(false),
            "and no verdict against a card that was never read: {stdout}"
        );
    }
}

/// The machine most NVIDIA users actually have: a toolkit from `apt` or the NVIDIA
/// runfile, and no registry at all.
///
/// `cudamgr` did not install it, so `cudamgr use` cannot select it, and until 0.44.0 the
/// card question was dropped on those machines because the answer had only ever been read
/// from the registry. `/opt/cuda` is a real toolkit with a real `nvcc --list-gpu-arch`, so
/// the question is answerable; the answer just has to say it is reported, not managed.
#[test]
fn a_toolkit_cudamgr_did_not_install_is_still_answered() {
    let sandbox = Sandbox::new("system");
    // No registry entries: `versions` stays empty and `registry.json` lists nothing.

    let (stdout, stderr, _) = sandbox.run(&["doctor", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("one document ({e}): {stdout}{stderr}"));
    let support = &value["data"]["toolkit_arch"];

    assert_eq!(
        support["toolkit"], "11.8",
        "the version nvcc in PATH reported: {stdout}"
    );
    assert_eq!(support["card"], "sm_120", "{stdout}");
    assert_eq!(support["newest"], "compute_90", "{stdout}");
    assert_eq!(support["card_supported"], false, "{stdout}");
    assert_eq!(
        support["managed"], false,
        "a toolkit found on the machine is not one cudamgr installed: {stdout}"
    );
    assert_eq!(support["selected"], false, "{stdout}");

    let (prose, _, _) = sandbox.run(&["doctor"]);
    assert!(
        prose.contains("cannot build for this sm_120 card"),
        "the sentence has to match the document: {prose}"
    );
    assert!(
        prose.contains("not installed by cudamgr") || prose.contains("newer CUDA from NVIDIA"),
        "and say that it is the machine's toolkit: {prose}"
    );
    assert!(
        !prose.contains("cudamgr use 11.8"),
        "use cannot select a toolkit we did not install: {prose}"
    );
}
