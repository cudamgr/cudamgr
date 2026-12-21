//! Does the toolkit on disk actually work?
//!
//! `doctor` answers "will CUDA work on this machine", from the driver, the GPU and the
//! compiler. This answers the narrower question that follows an install: is the tree
//! I just created usable, or is it a directory that exists? They are different failures.
//! A truncated extract, a half-deleted tree restored from a backup, and a toolkit
//! downloaded for the wrong platform all look healthy to a file listing.
//!
//! The checks are deliberately boring: `nvcc` runs and names a version, the header a
//! first program includes is present, and the runtime library resolves. `--compile`
//! adds the one check that matters most and is still cheap: compile a kernel. That needs
//! no GPU, which is why it belongs in CI as much as on a workstation.

use std::path::{Path, PathBuf};
use std::process::Command;

/// One line of the report.
#[derive(Debug, Clone)]
pub struct Check {
    /// Short name, stable enough to grep for in CI output.
    pub name: &'static str,
    pub ok: bool,
    /// What was found, in a form a person can act on.
    pub detail: String,
    /// A failed required check fails the command; an optional one is information.
    pub required: bool,
}

/// Everything the command found.
#[derive(Debug, Clone)]
pub struct VerifyReport {
    pub version: String,
    pub path: PathBuf,
    pub checks: Vec<Check>,
    /// True when `--compile` was asked for and the compile succeeded.
    pub compiled: bool,
}

impl VerifyReport {
    /// The command's verdict: every required check passed.
    pub fn ok(&self) -> bool {
        self.checks.iter().all(|c| c.ok || !c.required)
    }

    /// What the user should try next, based on which check failed.
    ///
    /// "Reinstall with --force" is right for a damaged tree and wrong for a host
    /// compiler that is too new, which is the failure `--compile` finds most often. A
    /// remedy that does not address the failure is worse than none.
    pub fn remedy(&self) -> String {
        let failed: Vec<&str> = self
            .checks
            .iter()
            .filter(|c| c.required && !c.ok)
            .map(|c| c.name)
            .collect();
        if failed.is_empty() {
            return String::new();
        }
        if failed == ["compile"] {
            return format!(
                "The toolkit is installed and its files are present. The host compiler is what failed, so an older g++ or a newer CUDA is the fix; reinstalling {} will not change either.",
                self.version
            );
        }
        format!(
            "Reinstall with 'cudamgr install {} --force', or check the line above for what is missing.",
            self.version
        )
    }
}

fn nvcc_path(install_path: &Path) -> PathBuf {
    let name = if cfg!(windows) { "nvcc.exe" } else { "nvcc" };
    install_path.join("bin").join(name)
}

/// Where the runtime library lives, newest convention first.
fn runtime_library(install_path: &Path) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["cudart64_12.dll", "cudart64_11.dll", "cudart64_110.dll"]
    } else {
        &["libcudart.so", "libcudart.so.12", "libcudart.so.11.0"]
    };
    for dir in ["lib64", "lib", "bin"] {
        for name in names {
            let candidate = install_path.join(dir).join(name);
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    // The versioned soname is often the only real file, with the bare name a symlink
    // that may be missing on a copied tree.
    for dir in ["lib64", "lib"] {
        let Ok(entries) = std::fs::read_dir(install_path.join(dir)) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("libcudart.so") {
                return Some(entry.path());
            }
        }
    }
    None
}

/// Run `nvcc --version` and pull the release out of its output.
fn nvcc_version(nvcc: &Path) -> Result<String, String> {
    let output = Command::new(nvcc)
        .arg("--version")
        .output()
        .map_err(|e| format!("could not run {}: {}", nvcc.display(), e))?;
    if !output.status.success() {
        return Err(format!(
            "{} --version exited {}",
            nvcc.display(),
            output.status.code().unwrap_or(-1)
        ));
    }
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    // "Cuda compilation tools, release 12.6, V12.6.85" is the shape on every version
    // since 8. Keep the whole line: it is what a support thread asks for.
    for line in text.lines() {
        if line.contains("release") {
            return Ok(line.trim().to_string());
        }
    }
    Err("output did not contain a release line".to_string())
}

/// First line of the host compiler's version, if there is one.
///
/// The commonest reason a healthy toolkit fails to compile is that the host `g++` is
/// newer than the toolkit supports, and nvcc reports it as an `#error` three includes
/// deep. Naming the version is most of the fix.
fn host_compiler() -> Option<String> {
    // `cl` first on Windows, because it is the compiler nvcc will actually call there and
    // the one whose version the message has to name. It has no `--version`; with no input
    // files it prints its banner on stderr and exits non-zero, which is why the output is
    // read before the status is checked.
    if cfg!(windows) {
        if let Ok(output) = Command::new("cl").output() {
            let banner = String::from_utf8_lossy(&output.stderr);
            let banner = if banner.trim().is_empty() {
                String::from_utf8_lossy(&output.stdout)
            } else {
                banner
            };
            if let Some(line) = banner
                .lines()
                .find(|line| line.contains("Compiler Version"))
                .map(|line| line.trim().to_string())
            {
                return Some(line);
            }
        }
    }

    for compiler in ["g++", "c++"] {
        let Ok(output) = Command::new(compiler).arg("--version").output() else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let line = String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        if !line.is_empty() {
            return Some(line);
        }
    }
    None
}

/// Turn nvcc's stderr into a sentence that says what to do.
fn explain_compile_failure(stderr: &str, host: Option<&str>) -> String {
    let first = stderr
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("no output")
        .trim();
    if stderr.contains("unsupported Microsoft Visual Studio version")
        || stderr.contains("Unsupported host compiler version")
    {
        // nvcc states the window it accepts and then a workaround, in one paragraph:
        // "Only the versions between 2017 and 2022 (build versions 19.20 and 19.44) are
        // supported!". A toolset inside that window is usually already installed beside
        // the new one, so the fix is to select it, not to install anything.
        let window = stderr
            .split("build versions ")
            .nth(1)
            .and_then(|rest| rest.split(')').next())
            .map(|rest| rest.trim().to_string())
            .filter(|rest| rest.contains(" and "));

        return match window {
            Some(window) => format!(
                "{} is newer than this toolkit accepts. nvcc supports MSVC build {}; \
                 install that toolset beside the current one and open a Developer Prompt \
                 for it, or run `vcvars64.bat -vcvars_ver=<version>` before retrying. \
                 -allow-unsupported-compiler overrides nvcc's check at your own risk.",
                host.unwrap_or("the host compiler"),
                window
            ),
            None => format!(
                "{} is newer than this toolkit accepts. nvcc supports an older MSVC than \
                 the one installed; select it with `vcvars64.bat -vcvars_ver=<version>` \
                 before retrying. -allow-unsupported-compiler overrides nvcc's check at \
                 your own risk.",
                host.unwrap_or("the host compiler")
            ),
        };
    }

    if stderr.contains("unsupported GNU version") || stderr.contains("unsupported clang version") {
        // nvcc's line is a paragraph: the error, then the workaround, then a warning
        // about the workaround. Keep the sentence that states the limit.
        let line = stderr
            .lines()
            .find(|l| l.contains("unsupported"))
            .unwrap_or("")
            .trim();
        let reason = line
            .split("#error -- ")
            .nth(1)
            .unwrap_or(line)
            .split("! The nvcc flag")
            .next()
            .unwrap_or("")
            .trim();
        return format!(
            "{} is too new for this toolkit (nvcc: {}). Use an older host compiler or a newer CUDA; -allow-unsupported-compiler overrides nvcc's check at your own risk.",
            host.unwrap_or("the host compiler"),
            reason
        );
    }
    format!("nvcc failed: {first}")
}

/// Compile a trivial kernel, which proves the compiler and headers agree.
fn compile_kernel(
    nvcc: &Path,
    install_path: &Path,
    host_compiler: Option<&str>,
) -> Result<u64, String> {
    // Unique per call, not per process: two verify runs in one process (a test suite,
    // or a future parallel caller) would otherwise share a directory and delete each
    // other's source halfway through.
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "cudamgr-verify-{}-{}",
        std::process::id(),
        sequence
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("could not create {}: {}", dir.display(), e))?;

    let source = dir.join("kernel.cu");
    std::fs::write(
        &source,
        r#"#include <cuda_runtime.h>
__global__ void cudamgr_verify_kernel(float *out) { if (out) out[0] = 1.0f; }
int main(void) { return 0; }
"#,
    )
    .map_err(|e| format!("could not write the test source: {}", e))?;

    let output = dir.join(if cfg!(windows) {
        "verify.exe"
    } else {
        "verify"
    });
    let result = Command::new(nvcc)
        .arg("-o")
        .arg(&output)
        .arg(&source)
        // The toolkit's own include and lib directories, so a copied tree without the
        // environment active still compiles.
        .arg(format!("-I{}", install_path.join("include").display()))
        .arg(format!("-L{}", install_path.join("lib64").display()))
        .output();

    let cleanup = |path: &Path| {
        let _ = std::fs::remove_dir_all(path);
    };

    match result {
        Ok(out) if out.status.success() => {
            let size = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
            cleanup(&dir);
            if size == 0 {
                Err("the compiler reported success but produced no binary".to_string())
            } else {
                Ok(size)
            }
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            let message = explain_compile_failure(&stderr, host_compiler);
            cleanup(&dir);
            Err(message)
        }
        Err(e) => {
            cleanup(&dir);
            Err(format!("could not run nvcc: {}", e))
        }
    }
}

/// Check a toolkit tree. `compile` adds the kernel compile, which costs a second or two.
pub fn verify_tree(version: &str, path: &Path, compile: bool) -> VerifyReport {
    let mut checks: Vec<Check> = Vec::new();

    checks.push(Check {
        name: "tree",
        ok: path.is_dir(),
        detail: if path.is_dir() {
            path.display().to_string()
        } else {
            format!("{} does not exist", path.display())
        },
        required: true,
    });

    // What installed it, when the tree can say. Not required: every tree from before
    // 0.6.17 lacks the marker and that is not a fault in the install.
    let marker = crate::install::marker::ToolkitMarker::read(path);
    checks.push(Check {
        name: "marker",
        ok: marker.is_some(),
        detail: match &marker {
            Some(m) => format!(
                "{} profile, {} artifacts, {}",
                m.profile, m.artifacts, m.installed_at
            ),
            None => "not recorded (installed before 0.6.17)".to_string(),
        },
        required: false,
    });

    let nvcc = nvcc_path(path);
    match nvcc_version(&nvcc) {
        Ok(line) => checks.push(Check {
            name: "nvcc",
            ok: true,
            detail: line,
            required: true,
        }),
        Err(e) => checks.push(Check {
            name: "nvcc",
            ok: false,
            detail: e,
            required: true,
        }),
    }

    let header = path.join("include").join("cuda_runtime.h");
    checks.push(Check {
        name: "header",
        ok: header.is_file(),
        detail: if header.is_file() {
            header.display().to_string()
        } else {
            format!("{} is missing", header.display())
        },
        required: true,
    });

    match runtime_library(path) {
        Some(lib) => checks.push(Check {
            name: "runtime",
            ok: true,
            detail: lib.display().to_string(),
            required: true,
        }),
        None => checks.push(Check {
            name: "runtime",
            ok: false,
            detail: format!("no libcudart under {}", path.display()),
            required: true,
        }),
    }

    let mut compiled = false;
    if compile {
        let host = host_compiler();
        match compile_kernel(&nvcc, path, host.as_deref()) {
            Ok(size) => {
                compiled = true;
                checks.push(Check {
                    name: "compile",
                    ok: true,
                    detail: format!("kernel.cu compiled to {} bytes", size),
                    required: true,
                });
            }
            Err(e) => checks.push(Check {
                name: "compile",
                ok: false,
                detail: e,
                required: true,
            }),
        }
    }

    VerifyReport {
        version: version.to_string(),
        path: path.to_path_buf(),
        checks,
        compiled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_msvc_that_is_too_new_names_the_window_and_how_to_select_it() {
        let stderr = "kernel.cu\n\
error: unsupported Microsoft Visual Studio version! Only the versions between 2017 \
and 2022 (build versions 19.20 and 19.44) are supported! The nvcc flag \
'-allow-unsupported-compiler' can be used to override this version check.\n";

        let message = explain_compile_failure(
            stderr,
            Some("Microsoft (R) C/C++ Optimizing Compiler Version 19.50.1 for x64"),
        );

        assert!(message.contains("19.20 and 19.44"), "{}", message);
        assert!(message.contains("vcvars64.bat -vcvars_ver="), "{}", message);
        assert!(message.contains("19.50.1"), "{}", message);
        assert!(
            message.contains("allow-unsupported-compiler"),
            "{}",
            message
        );
        // The advice has to be selectable, not "install an older one": the toolset is
        // usually already on the machine.
        assert!(!message.contains("install an older"), "{}", message);
    }

    #[test]
    fn an_unsupported_host_without_a_window_still_says_what_to_do() {
        let message = explain_compile_failure(
            "nvcc fatal   : Unsupported host compiler version. Please check the host compiler version support.",
            Some("Microsoft (R) C/C++ Optimizing Compiler Version 19.50.1 for x64"),
        );

        assert!(
            message.contains("newer than this toolkit accepts"),
            "{}",
            message
        );
        assert!(message.contains("vcvars64.bat -vcvars_ver="), "{}", message);
        // Nothing invented about the range when nvcc did not state one.
        assert!(!message.contains("19.20"), "{}", message);
    }

    #[test]
    fn a_gcc_that_is_too_new_is_still_explained() {
        let stderr = "error: #error -- unsupported GNU version! gcc versions later than 13 \
are not supported! The nvcc flag '-allow-unsupported-compiler' can be used to override.\n";

        let message = explain_compile_failure(stderr, Some("gcc (GCC) 14.2.1"));

        assert!(message.contains("too new"), "{}", message);
        assert!(message.contains("gcc (GCC) 14.2.1"), "{}", message);
    }

    #[test]
    fn a_failure_with_no_known_cause_keeps_nvcc_s_own_words() {
        let message = explain_compile_failure("error: cannot find -lcudart\n", None);

        assert_eq!(
            message, "nvcc failed: error: cannot find -lcudart",
            "{}",
            message
        );
    }

    #[cfg(unix)]
    fn scratch(tag: &str) -> PathBuf {
        // The counter matters: a tag alone is unique today, and a test that is copied
        // and given a reused tag would then race with its twin under the parallel test
        // runner. Failing once in twenty runs is the worst kind of test.
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "cudamgr-verify-{}-{}-{}",
            std::process::id(),
            n,
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("bin")).expect("bin");
        std::fs::create_dir_all(dir.join("include")).expect("include");
        std::fs::create_dir_all(dir.join("lib64")).expect("lib64");
        dir
    }

    /// A fake `nvcc` good enough for these checks: it prints a release line, and when
    /// asked to compile it writes the output file it was given. That keeps the test
    /// honest about argument handling without needing a CUDA install.
    #[cfg(unix)]
    fn fake_nvcc(dir: &Path, works: bool) {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("bin").join("nvcc");
        let body = if works {
            r#"#!/bin/sh
case "$1" in
  --version) echo "Cuda compilation tools, release 12.6, V12.6.85" ;;
  *) out=""; prev=""
     for a in "$@"; do
       if [ "$prev" = "-o" ]; then out="$a"; fi
       prev="$a"
     done
     printf 'binary' > "$out" ;;
esac
"#
        } else {
            "#!/bin/sh\necho 'nvcc: not runnable here' >&2\nexit 1\n"
        };
        std::fs::write(&path, body).expect("write fake nvcc");
        let mut perms = std::fs::metadata(&path).expect("stat").permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).expect("chmod");
    }

    #[cfg(unix)]
    #[test]
    fn a_healthy_tree_passes_every_required_check() {
        let dir = scratch("healthy");
        fake_nvcc(&dir, true);
        std::fs::write(dir.join("include").join("cuda_runtime.h"), "").expect("header");
        std::fs::write(dir.join("lib64").join("libcudart.so.12"), "").expect("lib");

        let report = verify_tree("12.6.3", &dir, true);
        assert!(report.ok(), "reasons: {:#?}", report.checks);
        assert!(report.compiled, "the compile check should have run");
        assert_eq!(
            report.checks.len(),
            6,
            "tree, marker, nvcc, header, runtime, compile"
        );
        let nvcc = report
            .checks
            .iter()
            .find(|c| c.name == "nvcc")
            .expect("nvcc");
        assert!(nvcc.detail.contains("release 12.6"), "got: {}", nvcc.detail);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_tree_without_nvcc_fails_and_says_which_part_is_missing() {
        let dir = scratch("no-nvcc");
        std::fs::write(dir.join("include").join("cuda_runtime.h"), "").expect("header");
        std::fs::write(dir.join("lib64").join("libcudart.so.12"), "").expect("lib");

        let report = verify_tree("12.6.3", &dir, false);
        assert!(!report.ok());
        let nvcc = report
            .checks
            .iter()
            .find(|c| c.name == "nvcc")
            .expect("nvcc");
        assert!(!nvcc.ok);
        assert!(
            nvcc.detail.contains("could not run"),
            "got: {}",
            nvcc.detail
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_missing_tree_fails_without_panicking() {
        let report = verify_tree("12.6.3", Path::new("/nonexistent/cudamgr/tree"), true);
        assert!(!report.ok());
        assert!(!report.compiled);
        for check in &report.checks {
            assert!(
                !check.detail.is_empty(),
                "every check must explain itself: {check:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_broken_compiler_is_reported_as_a_failed_compile() {
        let dir = scratch("broken-nvcc");
        fake_nvcc(&dir, false);
        std::fs::write(dir.join("include").join("cuda_runtime.h"), "").expect("header");
        std::fs::write(dir.join("lib64").join("libcudart.so.12"), "").expect("lib");

        let report = verify_tree("12.6.3", &dir, true);
        assert!(!report.ok());
        assert!(!report.compiled);
        let compile = report
            .checks
            .iter()
            .find(|c| c.name == "compile")
            .expect("compile");
        assert!(!compile.ok);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_verdict_ignores_optional_checks() {
        // A tree without a marker is healthy, it simply predates the file. Treating
        // that as a failure would fail every install made before 0.6.17.
        let report = VerifyReport {
            version: "12.6.3".into(),
            path: PathBuf::from("/tmp/x"),
            checks: vec![Check {
                name: "marker",
                ok: false,
                detail: "not recorded".into(),
                required: false,
            }],
            compiled: false,
        };
        assert!(report.ok());
    }
    #[test]
    fn an_unsupported_host_compiler_is_explained_not_dumped() {
        // The real nvcc line, copied from a 12.6.3 install on a host with GCC 16.
        let stderr = "In file included from /opt/cuda/include/cuda_runtime.h:82,\n\
                 from <command-line>:\n\
/opt/cuda/include/crt/host_config.h:143:2: error: #error -- unsupported GNU version! gcc versions later than 13 are not supported! The nvcc flag '-allow-unsupported-compiler' can be used to override this version check; however, using an unsupported host compiler may cause compilation failure or incorrect run time execution. Use at your own risk.\n";
        let detail = explain_compile_failure(stderr, Some("g++ (GCC) 16.2.1"));
        assert!(detail.contains("g++ (GCC) 16.2.1"), "got: {detail}");
        assert!(detail.contains("later than 13"), "got: {detail}");
        assert!(
            !detail.contains("Use at your own risk"),
            "the trailing warning is noise here: {detail}"
        );
    }

    #[test]
    fn a_generic_compile_failure_keeps_the_first_line() {
        let stderr = "kernel.cu(3): error: identifier \"nope\" is undefined\nmore noise\n";
        let detail = explain_compile_failure(stderr, None);
        assert!(detail.contains("identifier"), "got: {detail}");
        assert!(
            !detail.contains("more noise"),
            "only the first line: {detail}"
        );
    }

    #[test]
    fn the_remedy_matches_the_failure() {
        let compile_only = VerifyReport {
            version: "12.6.3".into(),
            path: PathBuf::from("/tmp/x"),
            checks: vec![Check {
                name: "compile",
                ok: false,
                detail: "g++ too new".into(),
                required: true,
            }],
            compiled: false,
        };
        let remedy = compile_only.remedy();
        assert!(remedy.contains("host compiler"), "got: {remedy}");
        assert!(
            !remedy.contains("--force"),
            "reinstalling cannot change the compiler: {remedy}"
        );

        let damaged = VerifyReport {
            version: "12.6.3".into(),
            path: PathBuf::from("/tmp/x"),
            checks: vec![Check {
                name: "nvcc",
                ok: false,
                detail: "missing".into(),
                required: true,
            }],
            compiled: false,
        };
        assert!(
            damaged.remedy().contains("--force"),
            "got: {}",
            damaged.remedy()
        );

        let healthy = VerifyReport {
            version: "12.6.3".into(),
            path: PathBuf::from("/tmp/x"),
            checks: vec![],
            compiled: false,
        };
        assert!(healthy.remedy().is_empty());
    }
}
