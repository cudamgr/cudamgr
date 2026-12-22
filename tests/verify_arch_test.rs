//! `verify --compile` used to compile the test kernel for whatever architecture
//! nvcc defaults to, not for the GPU in the machine. On a build host that
//! proved nothing about the card it was meant to serve, and on an old toolkit
//! the "unsupported architecture" error came back as advice about the host
//! compiler, which sent people to reinstall GCC for a CUDA problem.
//!
//! `--arch` is the flag that lets a machine compile for a card it does not
//! have, and from 0.31.0 it also asks the question on its own: whether this
//! toolkit can build for that card at all, answered from the list nvcc
//! publishes rather than from a table in the source.
//!
//! These tests need no toolkit: a fake tree answers `--version` and
//! `--list-gpu-arch`, so CI holds the contract that a typo is named rather
//! than handed to nvcc, that a card the toolkit does not list fails with the
//! newest architecture it does know, and that silence produces no claim.

use std::process::Command;

fn cudamgr() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cudamgr"))
}

fn run(args: &[&str]) -> (String, String, bool) {
    let out = cudamgr()
        .args(args)
        // A scratch home keeps the real registry out of the picture; these
        // errors are decided before any version is looked up.
        .env(
            "CUDAMGR_HOME",
            std::env::temp_dir().join("cudamgr-verify-arch"),
        )
        .output()
        .expect("cudamgr runs");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.success(),
    )
}

/// `--arch` used to require `--compile`, which made "can this toolkit build for the
/// card I am about to buy" unanswerable without a host compiler. Now it names the
/// target for the arch check on its own, and the answer comes from nvcc's own list.
#[cfg(unix)]
#[test]
fn the_arch_flag_answers_without_a_compiler() {
    let toolkit = FakeToolkit::new(
        "arch-alone",
        "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release 11.8, V11.8.89' ;;\n  --list-gpu-arch) printf 'compute_75\\ncompute_86\\ncompute_90\\n' ;;\n  *) exit 0 ;;\nesac\n",
    );
    let (stdout, stderr, ok) = toolkit.run(&["verify", "11.8.0", "--arch", "sm_120", "--json"]);

    assert!(
        !ok,
        "a card this toolkit cannot build for should fail, stdout: {stdout}"
    );
    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout is one document ({e}): {stdout}"));
    let data = &value["data"];
    let arch = data["checks"]
        .as_array()
        .and_then(|checks| checks.iter().find(|check| check["name"] == "arch"))
        .unwrap_or_else(|| panic!("the answer is a check: {stdout}"));
    assert_eq!(arch["ok"], false, "{stdout}");
    let detail = arch["detail"].as_str().unwrap_or_default();
    assert!(
        detail.contains("compute_90") && detail.contains("sm_120"),
        "the detail names the card and the newest the toolkit knows: {detail}"
    );
    assert!(
        !data["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|check| check["name"] == "compile"),
        "no compile was asked for, so none should be claimed: {stdout}"
    );
    let remedy = data["remedy"]
        .as_str()
        .unwrap_or_else(|| panic!("{stdout}"));
    assert!(
        remedy.contains("11.8.0 cannot build for sm_120"),
        "the remedy names both: {remedy}"
    );
    assert!(remedy.contains("host compiler is not involved"), "{remedy}");
    assert!(
        stderr.contains("did not pass verification"),
        "the exit code and the error agree: {stderr}"
    );
}

/// A card the toolkit does list is a pass, and the flag is what said which card.
#[cfg(unix)]
#[test]
fn a_card_the_toolkit_knows_passes_the_arch_check() {
    let toolkit = FakeToolkit::new(
        "arch-known",
        "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release 11.8, V11.8.89' ;;\n  --list-gpu-arch) printf 'compute_75\\ncompute_86\\ncompute_90\\n' ;;\n  *) exit 0 ;;\nesac\n",
    );
    let (stdout, stderr, ok) = toolkit.run(&["verify", "11.8.0", "--arch", "sm_75"]);

    assert!(ok, "sm_75 is in the list, so this passes: {stdout}{stderr}");
    assert!(
        stdout.contains("arch") && stdout.contains("compute_90"),
        "the line names what it consulted: {stdout}"
    );
}

#[test]
fn a_typo_in_arch_names_the_example_instead_of_reaching_nvcc() {
    for typo in ["75", "sm75", "sm_", "sm_7x", "sm_75b", "compute"] {
        let (stdout, stderr, ok) = run(&["verify", "--compile", "--arch", typo]);
        assert!(!ok, "{typo:?} should be refused, stdout: {stdout}");
        let text = format!("{stdout}{stderr}");
        assert!(
            text.contains("is not an architecture"),
            "{typo:?} should be named as a bad architecture: {text}"
        );
        assert!(
            text.contains("sm_75"),
            "{typo:?} should come with the shape to copy: {text}"
        );
    }
}

#[test]
fn the_arch_flag_is_documented_as_taking_one() {
    let (stdout, _, ok) = run(&["verify", "--help"]);
    assert!(ok, "verify --help should succeed");
    assert!(
        stdout.contains("--arch"),
        "the flag has to be discoverable: {stdout}"
    );
    assert!(
        stdout.contains("ARCH"),
        "the flag has to say what it takes: {stdout}"
    );
}

/// A tree with a fake `nvcc` that answers `--version` and then refuses the
/// architecture it was asked for, exactly as CUDA 11.8.0 did when this was found.
#[cfg(unix)]
struct FakeToolkit {
    root: std::path::PathBuf,
}

#[cfg(unix)]
impl FakeToolkit {
    fn new(tag: &str, nvcc_body: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let root =
            std::env::temp_dir().join(format!("cudamgr-arch-json-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let tree = root.join("home/versions/11.8.0");
        std::fs::create_dir_all(tree.join("bin")).expect("bin");
        std::fs::create_dir_all(tree.join("include")).expect("include");
        std::fs::create_dir_all(tree.join("lib64")).expect("lib64");
        std::fs::write(tree.join("include/cuda_runtime.h"), "// header").expect("header");
        std::fs::write(tree.join("lib64/libcudart.so"), "// runtime").expect("runtime");
        let nvcc = tree.join("bin/nvcc");
        std::fs::write(&nvcc, nvcc_body).expect("nvcc");
        let mut perms = std::fs::metadata(&nvcc).expect("stat").permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&nvcc, perms).expect("chmod");
        let registry = format!(
            r#"{{"versions":[{{"version":"11.8.0","install_path":"{}","is_active":true,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}}],"active_version":"11.8.0"}}"#,
            tree.display()
        );
        std::fs::write(root.join("home/registry.json"), registry).expect("registry");
        Self { root }
    }

    fn run(&self, args: &[&str]) -> (String, String, bool) {
        self.run_with_path(args, None)
    }

    /// `path` replaces `PATH`, which is how a container is simulated: a machine whose
    /// `lspci` sees a card but whose `nvidia-smi` (and therefore its compute
    /// capability) is out of reach.
    fn run_with_path(
        &self,
        args: &[&str],
        path: Option<&std::path::Path>,
    ) -> (String, String, bool) {
        let mut command = cudamgr();
        command
            .args(args)
            .env("CUDAMGR_HOME", self.root.join("home"))
            .env("HOME", self.root.join("home"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            .env_remove("CUDAMGR_JSON");
        if let Some(path) = path {
            command.env("PATH", path);
        }
        let out = command.output().expect("cudamgr runs");
        (
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
            out.status.success(),
        )
    }
}

#[cfg(unix)]
impl Drop for FakeToolkit {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The JSON document has to say which architecture was tested and, when the compile
/// failed, which kind of failure it was. A CI job that pins a toolkit for a card the
/// runner does not have needs to assert on that, and a `compile` line of prose is not
/// something a script can read.
#[cfg(unix)]
#[test]
fn the_json_names_the_architecture_and_the_kind_of_failure() {
    let toolkit = FakeToolkit::new(
        "arch",
        "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release 11.8, V11.8.89' ;;\n  *) echo \"nvcc fatal   : Value 'sm_120' is not defined for option 'gpu-architecture'\" >&2; exit 1 ;;\nesac\n",
    );
    let (stdout, stderr, ok) = toolkit.run(&[
        "verify",
        "11.8.0",
        "--compile",
        "--arch",
        "sm_120",
        "--json",
    ]);

    assert!(!ok, "a failed compile should not exit 0, stdout: {stdout}");
    assert!(
        stderr.contains("11.8.0"),
        "the error still has to name the version: {stderr}"
    );
    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout is one document ({e}): {stdout}"));
    let data = &value["data"];
    assert_eq!(data["compile_arch"], "sm_120", "{stdout}");
    assert_eq!(data["compile_failure"], "architecture", "{stdout}");
    assert_eq!(data["compiled"], false, "{stdout}");
    // JSON mode is read by people in a CI log too, and the prose branch that carries
    // this sentence never runs there.
    let remedy = data["remedy"]
        .as_str()
        .unwrap_or_else(|| panic!("a bad verdict carries its remedy: {stdout}"));
    assert!(
        remedy.contains("newer CUDA is the fix"),
        "the remedy has to say what to do: {remedy}"
    );
    assert!(
        remedy.contains("host compiler is not involved"),
        "it has to rule the host compiler out: {remedy}"
    );
}

/// Without `--compile` nothing was proved about a card, so the document must not
/// carry a field that a script could mistake for an answer.
#[cfg(unix)]
#[test]
fn no_compile_means_no_architecture_claim_in_the_json() {
    let toolkit = FakeToolkit::new(
        "nocompile",
        "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release 11.8, V11.8.89' ;;\n  *) exit 0 ;;\nesac\n",
    );
    let (stdout, _, _) = toolkit.run(&["verify", "11.8.0", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout is one document ({e}): {stdout}"));
    assert!(
        value["data"].get("compile_arch").is_none(),
        "no compile, no architecture: {stdout}"
    );
    assert!(
        value["data"].get("compile_failure").is_none(),
        "no compile, no failure kind: {stdout}"
    );
}

/// The container case, end to end: a card that `lspci` can see, no `nvidia-smi` to name
/// it, and the compile line has to say the card is there rather than that it is not.
///
/// The old sentence was "no GPU detected", which is a claim about the machine that is
/// false in exactly the environment where a user is most likely to be confused: a
/// container with `--gpus all` and a slot in `/dev/nvidia0`.
#[cfg(unix)]
#[test]
fn a_card_that_cannot_be_named_is_not_a_missing_card() {
    use std::os::unix::fs::PermissionsExt;

    let toolkit = FakeToolkit::new(
        "card-unknown",
        "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release 11.8, V11.8.89' ;;\n  --list-gpu-arch) printf 'compute_75\\ncompute_90\\n' ;;\n  *) out=\"\"; prev=\"\"; for a in \"$@\"; do if [ \"$prev\" = \"-o\" ]; then out=\"$a\"; fi; prev=\"$a\"; done; printf 'binary' > \"$out\" ;;\nesac\n",
    );
    // A PATH with `lspci` and nothing else: no nvidia-smi, no gcc.
    let bin = toolkit.root.join("fakebin");
    std::fs::create_dir_all(&bin).expect("fakebin");
    let lspci = bin.join("lspci");
    std::fs::write(
        &lspci,
        "#!/bin/sh\necho '01:00.0 3D controller [0302]: NVIDIA Corporation GA107M [GeForce GTX 1650] [10de:1f9d] (rev a1)'\n",
    )
    .expect("lspci");
    let mut perms = std::fs::metadata(&lspci).expect("stat").permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&lspci, perms).expect("chmod");

    let (stdout, stderr, ok) =
        toolkit.run_with_path(&["verify", "11.8.0", "--compile"], Some(&bin));

    assert!(
        ok,
        "a fake compile succeeds, so the verdict is a pass: {stdout}{stderr}"
    );
    assert!(
        stdout.contains("a GPU is present"),
        "the line has to say the card is here: {stdout}"
    );
    assert!(stdout.contains("--arch"), "and how to name it: {stdout}");
    assert!(
        !stdout.contains("no GPU detected"),
        "the false sentence is gone: {stdout}"
    );
}

/// A Windows shell that is not a Developer Command Prompt: nvcc is installed and healthy,
/// and it cannot find `cl.exe`. The verdict belongs to the prompt, not the tree, and the
/// JSON has a stable name for it.
#[cfg(unix)]
#[test]
fn a_missing_host_compiler_is_reported_as_that() {
    let toolkit = FakeToolkit::new(
        "no-compiler",
        "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Cuda compilation tools, release 12.6, V12.6.85' ;;\n  --list-gpu-arch) printf 'compute_75\\n' ;;\n  *) echo \"nvcc fatal   : Cannot find compiler 'cl.exe' in PATH\" >&2; exit 1 ;;\nesac\n",
    );
    let (stdout, stderr, ok) =
        toolkit.run(&["verify", "11.8.0", "--compile", "--arch", "sm_75", "--json"]);

    assert!(!ok, "the compile failed, so the verdict is bad: {stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout is one document ({e}): {stdout}"));
    let data = &value["data"];
    assert_eq!(data["compile_failure"], "no_host_compiler", "{stdout}");

    let remedy = data["remedy"]
        .as_str()
        .unwrap_or_else(|| panic!("{stdout}"));
    assert!(remedy.contains("found no host compiler"), "{remedy}");
    assert!(
        remedy.contains("Reinstalling 11.8.0 will not help"),
        "the download is not the fix: {remedy}"
    );
}
