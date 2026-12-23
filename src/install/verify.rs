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

/// Why the compile check failed, when it did.
///
/// `remedy()` has to tell these apart: "install an older gcc" is the answer to a host
/// compiler nvcc rejects, and it is nonsense for a toolkit that has never heard of the
/// GPU's architecture. Telling them apart from prose would mean matching error text a
/// second time, so the classification is made where the failure is, and the report
/// carries it without changing the JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// nvcc refuses the host compiler (too new, too old, wrong vendor).
    HostCompiler,
    /// The toolkit does not know this `-arch`, so it predates the GPU.
    Architecture,
    /// There is no host compiler to run: nvcc looked and did not find one.
    ///
    /// On Windows this is the first failure most people meet, because `cl.exe` is only on
    /// `PATH` inside a Developer Command Prompt. Telling them the tree is damaged sends
    /// them to reinstall a toolkit that is fine.
    NoHostCompiler,
    /// The source compiled and the link stage could not find the CUDA runtime.
    ///
    /// This is not a compiler failure and not a damaged tree: `cudaMalloc` is declared by
    /// the headers the compile step found, and defined in `libcudart`, which the link step
    /// was never given. Building a `.cu` file with `gcc` instead of `nvcc` ends here, and
    /// so does a Makefile that copied the compile flags out of a build log and stopped
    /// before the link ones. Before 0.52.0 both were answered with "does not match a
    /// failure this version knows", which is a true sentence and a useless one.
    Linker,
    /// A CUDA header was not found, so nothing was compiled.
    ///
    /// The first failure on a machine where `CUDA_HOME` is unset or points somewhere else:
    /// gcc says `cuda_runtime.h: No such file or directory` and MSVC says `cannot open
    /// include file`. It reads like a damaged toolkit, which is why it sent people to
    /// reinstall one that only needed `-I`. Distinct from [`Linker`] and [`LinkerInput`],
    /// which are about the library on the link line.
    MissingHeader,
    /// The link line named a CUDA library the linker could not find at all.
    ///
    /// Different from [`Linker`]: there the runtime was never asked for, so every CUDA
    /// symbol is undefined. Here it was asked for by name and the search path did not have
    /// it, which ld says as `cannot find -lcudart` and MSVC as `cannot open input file
    /// 'cudart.lib'`. The fix is a `-L`, not a `-l`.
    LinkerInput,
    /// The driver on this machine is older than the CUDA line the program was built
    /// with, so the runtime refused to start. Said by `libcudart` at run time, not by
    /// `nvcc` at build time: the build succeeded, often on another machine.
    Driver,
    /// Anything else, including errors nobody has classified yet.
    Other,
}

/// What the compile check knows about the card it is compiling for.
///
/// Three states, because `Option<String>` could only express two and a container
/// without `nvidia-smi` is the third: a GPU is passed through, its compute capability
/// cannot be read, and the old message called that "no GPU detected", which is a
/// statement about the machine that is simply false.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileTarget {
    /// An architecture to pass to nvcc, from `--arch` or from the card.
    Arch(String),
    /// A GPU is here, but nothing on this host could say which compute capability.
    CardUnknown,
    /// No NVIDIA GPU was detected.
    NoCard,
}

impl CompileTarget {
    /// The `-arch` value, when there is one.
    pub fn arch(&self) -> Option<&str> {
        match self {
            CompileTarget::Arch(value) => Some(value.as_str()),
            _ => None,
        }
    }

    /// The architecture this report is *about*, when one is known.
    pub fn target_arch(&self) -> Option<&str> {
        self.arch()
    }
}

/// Decide the target from what was asked for and what the machine says it has.
///
/// Separated from the handler so every combination is a unit test: an AMD card is not a
/// missing GPU either, but it is not a CUDA target, so it counts as no card rather than
/// as an unknown one.
pub fn target_from(
    requested: Option<&str>,
    gpu: Option<&crate::system::gpu::GpuInfo>,
) -> CompileTarget {
    if let Some(value) = requested {
        return CompileTarget::Arch(value.to_string());
    }
    let nvidia = gpu.filter(|info| info.vendor == crate::system::gpu::GpuVendor::Nvidia);
    match nvidia.and_then(|info| info.compute_capability) {
        Some(capability) => match arch_for(Some(capability)) {
            Some(arch) => CompileTarget::Arch(arch),
            None => CompileTarget::CardUnknown,
        },
        None => {
            if nvidia.is_some() {
                CompileTarget::CardUnknown
            } else {
                CompileTarget::NoCard
            }
        }
    }
}

/// A cause and a fix for an `nvcc` failure, with no version to name.
///
/// `verify` has a report and can say "reinstalling 12.6.3 will not help". A person pasting
/// an error into `cudamgr explain` has neither, so the sentences here are the general
/// ones: what the message means, and what to do about it.
pub struct Explanation {
    pub kind: FailureKind,
    pub cause: &'static str,
    /// What to do about it. Owned, because the MSVC answer quotes the window nvcc stated
    /// inside its own error, and that window is different for every toolkit.
    pub fix: String,
    /// The MSVC build window nvcc stated, `19.20 and 19.44`, when the message carried
    /// one. Absent when nvcc did not say, which is most of the time for GNU.
    pub window: Option<String>,
}

/// Which host compiler a message is about, when the message says so.
///
/// The two families need opposite instructions about the same failure: an MSVC that is
/// too new is fixed by selecting a toolset that is already installed beside it, and a GCC
/// that is too new is fixed by installing an older one or pointing `-ccbin` at it. The
/// old single sentence ("select an older compiler") was written for Linux and printed on
/// Windows, where the compiler is not something you select from `PATH` at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostFamily {
    Msvc,
    Gnu,
    /// A host compiler failed and the message does not say which one.
    Unknown,
}

/// Read the family from nvcc's own words. `cl.exe` counts, because that is the name the
/// Windows message uses and a person pastes the whole line.
pub fn host_family(message: &str) -> HostFamily {
    let lower = message.to_ascii_lowercase();
    if lower.contains("microsoft visual studio")
        || lower.contains("build versions ")
        || lower.contains("cl.exe")
        || lower.contains("msvc")
        // The windowless one. Linux nvcc refuses a GCC with "unsupported GNU version", so
        // this sentence is the MSVC refusal with no range in it, and `verify` has treated it
        // that way since 0.38.0. Two commands answering one message differently is the thing
        // this function exists to prevent.
        || lower.contains("unsupported host compiler version")
    {
        return HostFamily::Msvc;
    }
    if lower.contains("gnu version") || lower.contains("gcc") || lower.contains("clang") {
        return HostFamily::Gnu;
    }
    HostFamily::Unknown
}

/// One recognised failure inside a longer log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFailure {
    /// The 1-based line the message was on, which is what an editor and a `sed` both want.
    pub line: usize,
    pub kind: FailureKind,
    /// The line as it was written, trimmed, so a reader can find it again.
    pub text: String,
}

/// Every line of `log` that this version recognises, in the order it appeared.
///
/// A build log is the shape a support thread actually arrives in: three hundred lines, one of
/// them the failure, and the first thing a reader does is scroll. Classifying the whole file as
/// one message answered with whichever pattern matched first, which is why this walks it.
///
/// Lines only. A failure split across two lines is still classified by its own line, because
/// the shapes this tool knows are one line each; anything else stays unquoted rather than
/// guessed at, and the caller says how many lines it read.
pub fn scan_log(log: &str) -> Vec<LogFailure> {
    let mut found = Vec::new();
    for (index, line) in log.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let kind = classify_compile_failure(line);
        if kind == FailureKind::Other {
            continue;
        }
        found.push(LogFailure {
            line: index + 1,
            kind,
            text: line.trim().to_string(),
        });
    }
    found
}

/// The MSVC build window nvcc states in its own error, `19.20 and 19.44`.
///
/// nvcc writes it as "Only the versions between 2017 and 2022 (build versions 19.20 and
/// 19.44) are supported!". One parser, because `verify --compile` and `explain` have to
/// quote the same window from the same sentence.
pub fn msvc_window(message: &str) -> Option<String> {
    message
        .split("build versions ")
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .map(|rest| rest.trim().to_string())
        .filter(|rest| rest.contains(" and "))
}

/// What this host can add to an answer, so a sentence can name its own numbers.
///
/// The driver is here for one reason: the runtime mismatch message names a limit and not a
/// version, and the useful answer is this machine's ceiling, measured, rather than a list of
/// CUDA releases. A container with no `nvidia-smi` has no ceiling to name, and the answer
/// then says so instead of printing a number it did not read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExplainContext<'a> {
    /// The host compiler's own version line, when one was found.
    pub host: Option<&'a str>,
    /// This machine's driver and the newest CUDA line it can run, when both were read.
    pub driver: Option<(&'a str, &'a str)>,
}

/// Turn a failure into a cause and a fix, using the same classification `verify` uses so the
/// two cannot disagree about what a message means.
pub fn explain_compile_error(message: &str, context: &ExplainContext<'_>) -> Explanation {
    let kind = classify_compile_failure(message);
    let host = context.host;
    let window = msvc_window(message);
    let fix = match kind {
        FailureKind::Architecture => "Install a newer CUDA, or drop --arch and let \
             cudamgr read the GPU with `cudamgr verify <version> --compile`. \
             `nvcc --list-gpu-arch` prints what this toolkit does know."
            .to_string(),
        FailureKind::HostCompiler => host_compiler_fix(
            host_family(message),
            window.as_deref(),
            host,
            &gnu_reason(message),
        ),
        FailureKind::NoHostCompiler => if cfg!(windows) {
            "Open a Developer Command Prompt, or run vcvars64.bat, and try again."
        } else {
            "Install gcc or g++, or put the compiler you want on PATH."
        }
        .to_string(),
        // Measured on CUDA 13.5.1: `gcc app.o -L/nonexistent -lcudart` prints exactly the
        // sentence this answers, and `-L/opt/cuda/lib64` is what makes the same command
        // link. `cudamgr current --json` is the portable way to name the directory.
        // The include directory is the whole fix, and nvcc adds it itself, so the answer
        // names both: a gcc line that carries `-I`, and the compiler that would have done
        // it. Measured on CUDA 13.5.1: `gcc -c kernel.cu` fails exactly this way and
        // `gcc -I/opt/cuda/include -c kernel.cu` compiles the same file.
        FailureKind::MissingHeader => if cfg!(windows) {
            "Add this toolkit's `include` directory to the project (C/C++ > General > \
             Additional Include Directories), or compile with nvcc, which adds it: \
             `nvcc -o app.exe app.cu`. `cudamgr current --json` prints the selected \
             toolkit's root."
        } else {
            "Add the toolkit's include directory: `-I\"$CUDA_HOME/include\"`, or compile \
             with nvcc, which adds it: `nvcc -c app.cu`. `cudamgr current --json` prints \
             the selected toolkit's root when the variable is not set."
        }
        .to_string(),
        FailureKind::LinkerInput => if cfg!(windows) {
            "Link with nvcc, which passes its own library directory: `nvcc -o app.exe \
             app.cu`. In a Visual Studio project, add this toolkit's `lib\\x64` to the \
             library directories and `cudart.lib` to the linker inputs."
        } else {
            "Add the toolkit's library directory before the name: `-L\"$CUDA_HOME/lib64\" \
             -lcudart`, or link with nvcc, which passes it for you: `nvcc -o app app.cu`. \
             `cudamgr current --json` prints the selected toolkit's root when the variable \
             is not set."
        }
        .to_string(),
        // The ceiling is this machine's, read from its driver, because the message the
        // user pasted carries a limit and no numbers. When nothing could read the driver,
        // the sentence names the command that will, rather than a guess.
        FailureKind::Driver => match context.driver {
            Some((installed, ceiling)) => format!(
                "This machine runs driver {installed}, which can run CUDA up to {ceiling}. \
                 Install a toolkit at or below that line (`cudamgr list --available` marks \
                 each version, and `cudamgr install <version>` fetches one), or upgrade the \
                 driver to raise the ceiling. Rebuilding the program against the toolkit \
                 this driver can run is what makes it start; the toolkit it was built with \
                 can stay installed for other machines."
            ),
            None => "Nothing on this host could read the driver version, so there is no \
                     ceiling to quote here. `cudamgr doctor` prints the driver and the \
                     newest CUDA it can run, and `cudamgr list --available` marks which \
                     versions fit this machine."
                .to_string(),
        },
        // Measured, not guessed: the gcc line below is the one that linked and ran a real
        // `nvcc -c` object on CUDA 13.5.1, and the static line is the one that did the same
        // with libcudart_static. `-lstdc++ -lm` is not decoration: nvcc compiles as C++, so
        // a gcc link against its object fails on `__gxx_personality_v0` without them.
        FailureKind::Linker => if cfg!(windows) {
            "Link with nvcc, which adds the runtime itself: `nvcc -o app.exe app.cu`. In a \
             Visual Studio project, add `cudart.lib` to the linker inputs and this \
             toolkit's `lib\\x64` to the library directories."
        } else {
            "Link with nvcc, which adds the runtime itself: `nvcc -o app app.cu`. If the \
             link has to stay in gcc or clang, add what nvcc would have added: \
             `-L\"$CUDA_HOME/lib64\" -lcudart -lstdc++ -lm`; for the static runtime, \
             `-lcudart_static` with `-lpthread -ldl -lrt` as well."
        }
        .to_string(),
        FailureKind::Other => "`cudamgr verify <version> --compile` reproduces it with \
             the machine attached, and `cudamgr bugreport` collects what a maintainer needs."
            .to_string(),
    };
    Explanation {
        kind,
        cause: match kind {
            FailureKind::Architecture => {
                "nvcc does not know that architecture: the toolkit was released before the \
                 card it was asked for."
            }
            FailureKind::HostCompiler => {
                "nvcc reached the host compiler and refused it: it is outside the versions \
                 this toolkit accepts."
            }
            FailureKind::NoHostCompiler => {
                "nvcc found no host compiler to run, so nothing was compiled and the toolkit \
                 is not implicated."
            }
            FailureKind::Linker => {
                "the source compiled and the link stage could not find the CUDA runtime: \
                 cudaMalloc is declared by the headers and defined in libcudart, which the \
                 linker was never given. This is not a damaged toolkit, and reinstalling it \
                 will not change the answer."
            }
            FailureKind::MissingHeader => {
                "the compiler ran and could not find a CUDA header, so nothing was \
                 compiled: the include path does not point at a toolkit's `include` \
                 directory. This is not a damaged installation and not a missing runtime."
            }
            FailureKind::LinkerInput => {
                "the link line asked for a CUDA library by name and the linker could not \
                 find the file: `-lcudart` names a library, not a directory, so the \
                 toolkit's own lib64 has to be on the search path. The toolkit and the \
                 build are fine."
            }
            FailureKind::Driver => {
                "the program was built against a CUDA release newer than this machine's \
                 driver can run, so the runtime refused to start. The build is fine and the \
                 toolkit is fine; the driver is the limit, and it is reported at run time \
                 because the program may have been built on another machine."
            }
            FailureKind::Other => {
                "this does not match a failure this version knows, so it is quoted rather \
                 than diagnosed."
            }
        },
        fix,
        window: if kind == FailureKind::HostCompiler {
            window
        } else {
            None
        },
    }
}

/// The fix for a host compiler nvcc refused, which depends on which compiler it is.
///
/// The window matters when nvcc states one, because the answer is then a command with a
/// version in it: `vcvars64.bat -vcvars_ver=14.44.35207` passes nvcc's check on the image
/// this was measured on, and "install an older compiler" sends the reader to download
/// something that is already in `C:\\Program Files\\Microsoft Visual Studio`.
///
/// `verify` and `explain` both call this. They used to hold two copies of these sentences,
/// one written for a real compile and one for a pasted error, and the copies disagreed:
/// the same nvcc output was answered with the Linux advice by one command and the toolset
/// command by the other.
fn host_compiler_fix(
    family: HostFamily,
    window: Option<&str>,
    host: Option<&str>,
    gnu_reason: &str,
) -> String {
    let allow = "-allow-unsupported-compiler overrides nvcc's check at your own risk.";
    // Capitalised when it opens the sentence, which is what `explain` prints: "the host
    // compiler is newer" reads like a continuation of a line that is not there.
    let compiler = match host {
        Some(name) => name.to_string(),
        None => "The host compiler".to_string(),
    };
    match (family, window) {
        (HostFamily::Msvc, Some(window)) => format!(
            "{compiler} is newer than this toolkit accepts: nvcc supports MSVC build \
             {window}. A toolset inside that window is usually installed beside the new \
             one, so open a Developer Prompt that selects it, or run \
             `vcvars64.bat -vcvars_ver=<version>` before retrying. {allow}"
        ),
        (HostFamily::Msvc, None) => format!(
            "{compiler} is newer than this toolkit accepts. This toolkit takes an older \
             MSVC than the one installed, and selecting one is the fix, not downloading \
             anything: run `vcvars64.bat -vcvars_ver=<version>` for a toolset the toolkit \
             accepts before retrying. {allow}"
        ),
        (HostFamily::Gnu, _) if !gnu_reason.is_empty() => format!(
            "{compiler} is too new for this toolkit (nvcc: {gnu_reason}). Install an older \
             gcc or clang that this toolkit accepts and point nvcc at it with \
             `-ccbin /path/to/older/gcc`, or install a newer CUDA. {allow}"
        ),
        (HostFamily::Gnu, _) => format!(
            "{compiler} is too new for this toolkit. Install an older gcc or clang that \
             this toolkit accepts and point nvcc at it with `-ccbin /path/to/older/gcc`, or \
             install a newer CUDA. {allow}"
        ),
        (HostFamily::Unknown, _) => format!(
            "{compiler} is outside the versions this toolkit accepts. Use one it accepts \
             (an older gcc with `-ccbin` on Linux, a Developer Prompt toolset on Windows), \
             or install a newer CUDA. {allow}"
        ),
    }
}

/// The sentence nvcc writes when it refuses a GCC or clang, without the boilerplate.
///
/// nvcc's line is a paragraph: the error, then the workaround, then a warning about the
/// workaround. The sentence that states the limit is the part worth repeating.
fn gnu_reason(message: &str) -> String {
    if !message.contains("unsupported GNU version")
        && !message.contains("unsupported clang version")
    {
        return String::new();
    }
    let line = message
        .lines()
        .find(|line| line.contains("unsupported"))
        .unwrap_or("")
        .trim();
    line.split("#error -- ")
        .nth(1)
        .unwrap_or(line)
        .split("! The nvcc flag")
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

/// Everything the command found.
#[derive(Debug, Clone)]
pub struct VerifyReport {
    pub version: String,
    pub path: PathBuf,
    pub checks: Vec<Check>,
    /// True when `--compile` was asked for and the compile succeeded.
    pub compiled: bool,
    /// Set only when the compile check ran and failed.
    pub compile_failure: Option<FailureKind>,
    /// The `-arch` the compile was given, so the remedy can name it. Absent unless
    /// the compile check ran: a run that compiled nothing proved nothing about a card.
    pub compile_arch: Option<String>,
    /// The architecture this report is *about*, which is the GPU's or `--arch`, and is
    /// known even when no compile ran. The `arch` check compares it against the list
    /// this nvcc publishes, and that comparison needs no host compiler.
    pub target_arch: Option<String>,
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
        // The toolkit does not know the card at all. This outranks the compile
        // sentence: when both fail, the architecture is why, and the compiler never
        // got a chance to be the problem. Answered without a host compiler, so it also
        // arrives for a machine whose GCC is too new for the toolkit.
        if failed.contains(&"arch") {
            return format!(
                "{} cannot build for {}. Its nvcc publishes a fixed list of architectures and that one is not in it, so a newer CUDA is the fix; reinstalling {} will not add it, and the host compiler is not involved.",
                self.version,
                self.target_arch.as_deref().unwrap_or("that architecture"),
                self.version
            );
        }
        if failed == ["compile"] {
            // The three failures want three different sentences, and this used to be
            // one sentence that assumed the host compiler. `--arch sm_120` against a
            // toolkit that predates Blackwell was answered with "install an older
            // g++", which would not have changed anything.
            return match self.compile_failure {
                Some(FailureKind::Architecture) => format!(
                    "{} does not know {}. The toolkit is older than that architecture, so a newer CUDA is the fix; the host compiler is not involved. Drop --arch to test the GPU this machine actually has.",
                    self.version,
                    self.compile_arch.as_deref().unwrap_or("that -arch")
                ),
                Some(FailureKind::NoHostCompiler) => format!(
                    "The toolkit is installed and its files are present, but nvcc found no host compiler to run, so nothing was compiled. {}. Reinstalling {} will not help.",
                    if cfg!(windows) {
                        "Open a Developer Command Prompt, or run vcvars64.bat, and try again"
                    } else {
                        "Install gcc or g++, or put the compiler you want on PATH"
                    },
                    self.version
                ),
                Some(FailureKind::HostCompiler) => format!(
                    "The toolkit is installed and its files are present. The host compiler is what failed, so a compiler this toolkit accepts (a Developer Prompt toolset on Windows, `-ccbin` with an older gcc on Linux) or a newer CUDA is the fix; reinstalling {} will not change either.",
                    self.version
                ),
                // Not reachable from this command: `verify` compiles, it does not run the
                // program, so the driver can only fail the optional `driver` check.
                Some(FailureKind::Driver) => "The program built and then could not start \
                    because this machine's driver is older than the CUDA line it was built \
                    against. `cudamgr doctor` prints both numbers; a newer driver or a build \
                    against an older toolkit is the fix."
                    .to_string(),
                // The link stage could not resolve the runtime. nvcc passes its own library
                // directory, so a compile this command ran ends here only when the tree's
                // runtime is actually missing, which a reinstall repairs.
                Some(FailureKind::Linker) | Some(FailureKind::LinkerInput) => format!(
                    "The toolkit compiled and then failed to link against its own runtime, so {}'s libcudart is missing from the tree. Reinstalling it restores it: `cudamgr install {} --force`.",
                    self.version, self.version
                ),
                _ => "The toolkit is installed and its files are present, and the compile \
                      failed for a reason this command does not classify. The line above is \
                      nvcc's own message; `cudamgr bugreport` collects what a maintainer needs."
                    .to_string(),
            };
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
///
/// The sentences live in [`explain_compile_error`] now. This used to be a second copy with
/// its own if-chains, and a message could be read as one failure by `verify` and another by
/// `explain`; the only thing left here is the quote for a failure nothing recognises, which
/// is the one case where the raw line is the most useful answer.
fn explain_compile_failure(stderr: &str, host: Option<&str>) -> String {
    let explanation = explain_compile_error(stderr, &ExplainContext { host, driver: None });
    if explanation.kind == FailureKind::Other {
        let first = stderr
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("no output")
            .trim();
        return format!("nvcc failed: {first}");
    }
    explanation.fix
}

/// The `-arch` value for a compute capability, e.g. `sm_75`.
///
/// `nvcc` without `-arch` compiles for its own default set, which changes between
/// releases and is not this machine: a Blackwell card with a toolkit that predates
/// it passes a default-arch compile and fails the user's real build. `verify` is
/// the command that claims an install works, so it compiles for the GPU that is
/// here.
pub fn arch_for(compute_capability: Option<(u32, u32)>) -> Option<String> {
    compute_capability.map(|(major, minor)| format!("sm_{major}{minor}"))
}

/// Reject an `--arch` value that `nvcc` would not understand, before spawning it.
///
/// The accepted shapes are `sm_75`, `sm_90a`, `compute_75`; anything else is a
/// typo, and nvcc's own error for a typo is far away from the flag that caused it.
pub fn validate_arch(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let Some((kind, number)) = trimmed.split_once('_') else {
        return Err(format!(
            "'{trimmed}' is not an architecture. Use sm_75 (or compute_75), as nvcc does."
        ));
    };
    if kind != "sm" && kind != "compute" {
        return Err(format!(
            "'{trimmed}' is not an architecture. Use sm_75 (or compute_75), as nvcc does."
        ));
    }
    let digits = number.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let suffix = &number[digits.len()..];
    let valid_digits = !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit());
    let valid_suffix = suffix.is_empty() || suffix == "a";
    if !valid_digits || !valid_suffix {
        return Err(format!(
            "'{trimmed}' is not an architecture. Use sm_75 (or compute_75), as nvcc does."
        ));
    }
    Ok(trimmed.to_string())
}

impl FailureKind {
    /// The name this failure carries in the `--json` document.
    ///
    /// A stable string rather than a Rust variant name, because a CI job greps this
    /// and a rename should not break it.
    pub fn tag(&self) -> &'static str {
        match self {
            FailureKind::HostCompiler => "host_compiler",
            FailureKind::Architecture => "architecture",
            FailureKind::NoHostCompiler => "no_host_compiler",
            FailureKind::Linker => "linker",
            FailureKind::LinkerInput => "linker_input",
            FailureKind::MissingHeader => "missing_header",
            FailureKind::Driver => "driver",
            FailureKind::Other => "other",
        }
    }
}

/// The list of architectures an `nvcc` publishes, and the version parse behind it.
///
/// The implementation lives in `system::toolkit_arch` because `doctor` asks the same
/// question about the selected toolkit, and one copy of "12.0 is newer than 9.0" is
/// enough.
pub use crate::system::toolkit_arch::{arch_key, supported_archs};

/// What kind of failure a message describes, and the one vocabulary `verify` and `explain`
/// share so the two cannot disagree about the same words.
///
/// It is called `FailureKind` rather than `CompileFailure` because one variant, [`Driver`],
/// is not a compile failure at all: it is the runtime refusing to start on a driver older
/// than the CUDA line the program was built with. `verify` never produces it, and `explain`
/// does, which is the honest description of the two commands' questions.
///
/// Two sentences cover almost everything, and both are quoted from nvcc's own
/// output in the tests below. The architecture one is checked first because a
/// toolkit too old for a GPU also tends to be too old for the host compiler, and the
/// architecture is the fact the user asked about.
/// Whether a line says a CUDA header was not found.
///
/// The three phrasings are the ones the compilers actually print, and the header name is
/// matched on `.h` so a message about a header that *does* exist (a warning inside it, an
/// error on line 120 of it) never matches: those carry the file name without one of these
/// phrases in front of it.
fn is_missing_cuda_header(lower: &str) -> bool {
    let mentions_cuda_header = (lower.contains("cuda")
        || lower.contains("cublas")
        || lower.contains("cudnn")
        || lower.contains("nvrtc"))
        && lower.contains(".h");
    if !mentions_cuda_header {
        return false;
    }
    lower.contains("no such file or directory")
        || lower.contains("cannot open source file")
        || lower.contains("cannot open include file")
}

fn classify_compile_failure(message: &str) -> FailureKind {
    let lower = message.to_ascii_lowercase();
    if lower.contains("is not defined for option 'gpu-architecture'")
        || lower.contains("unsupported gpu architecture")
    {
        return FailureKind::Architecture;
    }
    // "Cannot find compiler 'cl.exe' in PATH" on Windows, and "Failed to find
    // compilation tools" on Linux. Both mean nvcc never reached a compiler, which is a
    // different fix from a compiler it reached and refused.
    if lower.contains("cannot find compiler")
        || lower.contains("failed to find compilation tools")
        || lower.contains("is not found in path")
    {
        return FailureKind::NoHostCompiler;
    }
    // A header the compiler never found. Checked before both linker kinds because the
    // message is about the compile step, and before the host-compiler sentences because
    // gcc's own name can appear in the line that carries it.
    if is_missing_cuda_header(&lower) {
        return FailureKind::MissingHeader;
    }
    // The library was asked for by name and the search path did not have it. Checked after
    // the undefined-reference one because a failed `-lcudart` can also produce both, and
    // "never given the runtime" is the better answer when the symbol is what is missing.
    if lower.contains("cannot find -lcud")
        || lower.contains("cannot find -lnvrtc")
        || (lower.contains("cannot open input file") && lower.contains("cudart"))
    {
        return FailureKind::LinkerInput;
    }
    // libcudart's own words when it cannot talk to the driver. Checked before the host
    // compiler sentences because this message has nothing to do with the compiler: the
    // build succeeded, maybe on a different machine.
    if lower.contains("driver version is insufficient")
        || lower.contains("cudaerrorinsufficientdriver")
        || lower.contains("insufficient driver")
    {
        return FailureKind::Driver;
    }
    // GNU ld and MSVC's linker, in their own words. Checked before the host-compiler
    // sentences because the message can contain both: a link line built by a wrapper
    // script mentions gcc and then fails on the runtime.
    if (lower.contains("undefined reference to") && lower.contains("cuda"))
        || (lower.contains("unresolved external symbol") && lower.contains("cuda"))
    {
        return FailureKind::Linker;
    }
    if lower.contains("unsupported gnu version")
        || lower.contains("host compiler")
        || lower.contains("is too new for this toolkit")
        || lower.contains("is older than cuda")
        // nvcc's MSVC refusal, in its own words. It was missing from this classifier until
        // 0.43.0, so `explain` answered a Windows user who pasted the most common Windows
        // compile failure with "this does not match a failure this version knows", while
        // `verify --compile` recognised the very same sentence. One classifier, and it now
        // covers both families of host compiler.
        || lower.contains("unsupported microsoft visual studio version")
        || lower.contains("unsupported host compiler version")
    {
        return FailureKind::HostCompiler;
    }
    FailureKind::Other
}

/// Compile a trivial kernel, which proves the compiler and headers agree.
///
/// `arch` is the `-arch` value, when a GPU (or the user) named one. `None` keeps
/// nvcc's default and says so in the detail line, because "compiled for whatever
/// this nvcc defaults to" is a weaker claim and the report has to show which one
/// it made.
fn compile_kernel(
    nvcc: &Path,
    install_path: &Path,
    host_compiler: Option<&str>,
    arch: Option<&str>,
) -> Result<u64, (String, FailureKind)> {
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
    std::fs::create_dir_all(&dir).map_err(|e| {
        (
            format!("could not create {}: {}", dir.display(), e),
            FailureKind::Other,
        )
    })?;

    let source = dir.join("kernel.cu");
    std::fs::write(
        &source,
        r#"#include <cuda_runtime.h>
__global__ void cudamgr_verify_kernel(float *out) { if (out) out[0] = 1.0f; }
int main(void) { return 0; }
"#,
    )
    .map_err(|e| {
        (
            format!("could not write the test source: {}", e),
            FailureKind::Other,
        )
    })?;

    let output = dir.join(if cfg!(windows) {
        "verify.exe"
    } else {
        "verify"
    });
    let mut command = Command::new(nvcc);
    command.arg("-o").arg(&output).arg(&source);
    if let Some(arch) = arch {
        command.arg(format!("-arch={arch}"));
    }
    let result = command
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
                Err((
                    "the compiler reported success but produced no binary".to_string(),
                    FailureKind::Other,
                ))
            } else {
                Ok(size)
            }
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            let message = explain_compile_failure(&stderr, host_compiler);
            // Classified from nvcc's own words, here, while they are still the raw ones.
            // It used to be re-read from the explained sentence in the caller, which only
            // worked while that sentence happened to repeat them: as soon as `verify` and
            // `explain` shared one builder (0.47.0) the re-read called every refused
            // compiler `other`.
            let kind = classify_compile_failure(&stderr);
            cleanup(&dir);
            Err((message, kind))
        }
        Err(e) => {
            cleanup(&dir);
            Err((
                format!("could not run nvcc: {}", e),
                FailureKind::NoHostCompiler,
            ))
        }
    }
}

/// Check a toolkit tree. `compile` adds the kernel compile, which costs a second or two.
pub fn verify_tree(
    version: &str,
    path: &Path,
    compile: bool,
    target: &CompileTarget,
) -> VerifyReport {
    let arch = target.arch();
    let target_arch = target.target_arch();
    let mut checks: Vec<Check> = Vec::new();
    let mut failure: Option<FailureKind> = None;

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

    // Can this toolkit build for the card at all? nvcc publishes its own list, and the
    // comparison needs no host compiler, so the answer arrives even on a machine whose
    // GCC is too new to compile anything. `11.8.0` on an `sm_120` host used to be
    // discovered only when the compile failed, with `nvcc`'s message as the hint.
    if let Some(target) = target_arch {
        if let (Some(key), Some(list)) = (arch_key(target), supported_archs(&nvcc)) {
            let known = list.iter().any(|entry| entry.key == key);
            let newest = list
                .last()
                .map(|entry| entry.name.clone())
                .unwrap_or_default();
            let count = list.len();
            if known {
                checks.push(Check {
                    name: "arch",
                    ok: true,
                    detail: format!(
                        "{target} is one of the {count} architectures this nvcc lists (newest {newest})"
                    ),
                    required: true,
                });
            } else {
                checks.push(Check {
                    name: "arch",
                    ok: false,
                    detail: format!(
                        "this nvcc lists {count} architectures and {target} is not one of them; the newest it knows is {newest}"
                    ),
                    required: true,
                });
            }
        }
    }

    let mut compiled = false;
    if compile {
        let host = host_compiler();
        match compile_kernel(&nvcc, path, host.as_deref(), arch) {
            Ok(size) => {
                compiled = true;
                // The size goes before the explanation in the two cases where the
                // explanation is long, so the sentence still ends on something a reader
                // can act on. "No GPU detected" used to cover both weaker cases,
                // including the container where a card is passed through and nothing can
                // name it.
                let detail = match target {
                    CompileTarget::Arch(arch) => {
                        format!("kernel.cu compiled for {arch} to {size} bytes")
                    }
                    CompileTarget::CardUnknown => format!(
                        "kernel.cu compiled to {size} bytes for nvcc's default architecture \
                         (a GPU is present, but its compute capability could not be read; pass \
                         --arch to name it)"
                    ),
                    CompileTarget::NoCard => format!(
                        "kernel.cu compiled to {size} bytes for nvcc's default architecture \
                         (no GPU detected)"
                    ),
                };
                checks.push(Check {
                    name: "compile",
                    ok: true,
                    detail,
                    required: true,
                });
            }
            Err((message, kind)) => {
                failure = Some(kind);
                checks.push(Check {
                    name: "compile",
                    ok: false,
                    detail: message,
                    required: true,
                });
            }
        }
    }

    VerifyReport {
        version: version.to_string(),
        path: path.to_path_buf(),
        checks,
        compiled,
        compile_failure: failure,
        // Only a compile proves anything about an architecture, so a report with no
        // compile names none: the arch is resolved before this call even when the
        // user did not ask for one, and a field that admits the wrong thing is worse
        // than a field that is absent.
        compile_arch: if compile {
            arch.map(|value| value.to_string())
        } else {
            None
        },
        target_arch: target_arch.map(|value| value.to_string()),
    }
}

#[cfg(test)]
mod arch_tests {
    use super::{arch_for, arch_key, validate_arch};

    /// The value comes from the GPU, so a 1650 is `sm_75` and a 5090 would be
    /// `sm_120`. Two digits each, no zero padding: `sm_75`, not `sm_075`.
    #[test]
    fn the_arch_follows_the_compute_capability() {
        assert_eq!(arch_for(Some((7, 5))).as_deref(), Some("sm_75"));
        assert_eq!(arch_for(Some((12, 0))).as_deref(), Some("sm_120"));
        assert_eq!(arch_for(Some((8, 9))).as_deref(), Some("sm_89"));
        assert_eq!(arch_for(None), None);
    }

    #[test]
    fn arch_shapes_nvcc_accepts_are_accepted() {
        for value in ["sm_75", "sm_90a", "compute_75", " sm_120 "] {
            assert!(validate_arch(value).is_ok(), "{value} should parse");
        }
        assert_eq!(validate_arch(" sm_120 ").unwrap(), "sm_120");
    }

    /// A typo has to be caught here: nvcc's own complaint about `--arch=75` is far
    /// from the flag a person actually typed.
    #[test]
    fn arch_typos_are_named_with_the_shape_to_use() {
        for bad in [
            "75",
            "sm",
            "sm_",
            "gpu_75",
            "sm_7x5",
            "sm_75b",
            "-arch=sm_75",
        ] {
            let error = validate_arch(bad).expect_err(bad);
            assert!(error.contains("sm_75"), "{bad}: {error}");
        }
    }

    /// The digits are not a number, they are a major and a minor: `sm_120` is 12.0 and
    /// `sm_121` is 12.1, which is why the comparison has to be on the pair.
    #[test]
    fn the_arch_key_reads_the_last_digit_as_the_minor() {
        assert_eq!(arch_key("sm_75"), Some((7, 5)));
        assert_eq!(arch_key("sm_120"), Some((12, 0)));
        assert_eq!(arch_key("sm_121"), Some((12, 1)));
        assert_eq!(arch_key("sm_100"), Some((10, 0)));
        assert_eq!(arch_key("compute_89"), Some((8, 9)));
        // The `a` variant targets the same card as the base architecture.
        assert_eq!(arch_key("sm_90a"), Some((9, 0)));
        for bad in ["sm_", "sm_7", "75", "sm_x5"] {
            assert_eq!(arch_key(bad), None, "{bad}");
        }
    }

    /// 12.1 sorts above 12.0 and 9.0 sorts below 10.0, which string order gets wrong.
    #[test]
    fn architectures_sort_by_version_not_by_name() {
        let mut keys = [
            arch_key("sm_121").unwrap(),
            arch_key("sm_90").unwrap(),
            arch_key("sm_100").unwrap(),
            arch_key("sm_75").unwrap(),
        ];
        keys.sort_by_key(|key| *key);
        assert_eq!(keys, [(7, 5), (9, 0), (10, 0), (12, 1)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every message the knowledge base quotes reaches one answer, whichever command reads
    /// it.
    ///
    /// `verify` and `explain` used to hold separate copies of these sentences, and the
    /// copies drifted: the same MSVC refusal got the Linux advice from one command and the
    /// toolset command from the other. They share one builder now, so this test is what
    /// holds that true if a second copy is ever added back.
    #[test]
    fn the_two_commands_read_every_quoted_message_the_same_way() {
        // The five messages `docs/kb/toolchain-compatibility.md` and `docs/first-run.md`
        // quote.
        let quoted = [
            "nvcc fatal   : Cannot find compiler 'cl.exe' in PATH",
            "error: unsupported Microsoft Visual Studio version! Only the versions between \
             2017 and 2022 (build versions 19.20 and 19.44) are supported! The nvcc flag \
             '-allow-unsupported-compiler' can be used to override this version check.",
            "error: #error -- unsupported GNU version! gcc versions later than 13 are not \
             supported! The nvcc flag '-allow-unsupported-compiler' can be used to override.",
            "nvcc fatal   : Unsupported host compiler version. Please check the host compiler \
             version support.",
            "main.cu:(.text+0x15): undefined reference to `cudaMalloc'",
        ];
        let host = Some("Microsoft (R) C/C++ Optimizing Compiler Version 19.52.37032 for x64");

        for message in quoted {
            let from_verify = explain_compile_failure(message, host);
            let from_explain =
                explain_compile_error(message, &ExplainContext { host, driver: None });
            assert_eq!(
                from_verify, from_explain.fix,
                "two answers for one message: {message}"
            );
            assert_ne!(
                from_explain.kind,
                FailureKind::Other,
                "the knowledge base quotes a message nothing classifies: {message}"
            );
            // Each one has to end in something a person can do.
            assert!(
                from_verify.contains("vcvars64.bat")
                    || from_verify.contains("-ccbin")
                    || from_verify.contains("Developer Command Prompt")
                    || from_verify.contains("gcc")
                    // The linker answer is the platform's own command line, so the token
                    // that proves it is actionable differs: a library flag on Linux, a
                    // library name in a Visual Studio project on Windows.
                    || from_verify.contains("-lcudart")
                    || from_verify.contains("cudart.lib"),
                "no remedy in the answer for {message}: {from_verify}"
            );
        }
    }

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

    /// The runtime mismatch, in the words `libcudart` prints, with this machine's numbers in
    /// the answer. The message contains no version, so the useful sentence is the driver that
    /// is installed and the newest CUDA it can run.
    #[test]
    fn a_driver_that_is_too_old_names_the_ceiling_it_has() {
        let explanation = explain_compile_error(
            "CUDA error at main.cu:20 code=35(cudaErrorInsufficientDriver) \
             \"cudaMalloc(&d_a, bytes)\"",
            &ExplainContext {
                host: None,
                driver: Some(("580.65.06", "12.6")),
            },
        );

        assert_eq!(explanation.kind, FailureKind::Driver);
        assert_eq!(explanation.kind.tag(), "driver");
        assert!(
            explanation.fix.contains("580.65.06") && explanation.fix.contains("12.6"),
            "{}",
            explanation.fix
        );
        assert!(
            explanation.fix.contains("cudamgr list --available"),
            "the fix has to name the command that lists what fits: {}",
            explanation.fix
        );
        assert!(
            explanation.cause.contains("driver is the limit"),
            "the cause has to say what is at fault: {}",
            explanation.cause
        );
        assert!(
            explanation.window.is_none(),
            "a driver message states no MSVC window"
        );
    }

    /// A container with no `nvidia-smi` has no ceiling, and the answer must not invent one.
    #[test]
    fn a_driver_that_cannot_be_read_is_not_guessed_at() {
        let explanation = explain_compile_error(
            "CUDA driver version is insufficient for CUDA runtime version",
            &ExplainContext {
                host: None,
                driver: None,
            },
        );

        assert_eq!(explanation.kind, FailureKind::Driver);
        assert!(
            explanation.fix.contains("Nothing on this host could read"),
            "{}",
            explanation.fix
        );
        assert!(
            explanation.fix.contains("cudamgr doctor"),
            "and it has to say where the number comes from: {}",
            explanation.fix
        );
        assert!(
            !explanation.fix.contains("can run CUDA up to"),
            "a ceiling nothing read must not be printed: {}",
            explanation.fix
        );
    }

    /// The message is not the compiler's, so it must not be answered with compiler advice.
    /// The classifier used to reach the host-compiler branch on any sentence with "host
    /// compiler" in it, and this one mentions the driver only.
    #[test]
    fn the_driver_message_is_not_answered_with_a_compiler() {
        let explanation = explain_compile_error(
            "cudaErrorInsufficientDriver: CUDA driver version is insufficient",
            &ExplainContext {
                host: Some("gcc (GCC) 16.2.1"),
                driver: None,
            },
        );

        assert_eq!(explanation.kind, FailureKind::Driver);
        assert!(
            !explanation.fix.contains("vcvars64.bat") && !explanation.fix.contains("-ccbin"),
            "no compiler fix belongs here: {}",
            explanation.fix
        );
    }

    #[test]
    fn a_failure_with_no_known_cause_keeps_nvcc_s_own_words() {
        // Not a linker message: `cannot find -lcudart` had been the example here until
        // 0.56.0 gave it a kind of its own, which is the drift this test would otherwise
        // hide.
        let message =
            explain_compile_failure("error: identifier \"cudaMallocc\" is undefined\n", None);

        assert_eq!(
            message, "nvcc failed: error: identifier \"cudaMallocc\" is undefined",
            "{}",
            message
        );
    }

    /// The search-path failure, in the words GNU ld prints it, with the fix that names a
    /// directory rather than a library.
    #[test]
    fn a_library_that_cannot_be_found_asks_for_a_search_path() {
        let explanation = explain_compile_error(
            "/usr/bin/ld: cannot find -lcudart: No such file or directory\n\
             collect2: error: ld returned 1 exit status\n",
            &ExplainContext::default(),
        );

        assert_eq!(explanation.kind, FailureKind::LinkerInput);
        assert_eq!(explanation.kind.tag(), "linker_input");
        // The fix is the platform's own: a `-L` on Linux, a library directory in a Visual
        // Studio project on Windows. Asserting one of them from a test that runs on both is
        // how the Windows job found this, twice.
        let fix_is_about_a_directory = if cfg!(windows) {
            explanation.fix.contains("library directories")
        } else {
            explanation.fix.contains("-L") && explanation.fix.contains("lib64")
        };
        assert!(
            fix_is_about_a_directory,
            "the fix is a directory, not a library: {}",
            explanation.fix
        );
        assert!(
            explanation
                .cause
                .contains("names a library, not a directory"),
            "the cause has to explain the difference: {}",
            explanation.cause
        );
    }

    /// MSVC says the same thing about a file, and it must not be read as an undefined
    /// symbol: `cannot open input file` is a search-path answer on both platforms.
    #[test]
    fn the_msvc_missing_library_is_the_same_kind() {
        let explanation = explain_compile_error(
            "LINK : fatal error LNK1181: cannot open input file 'cudart.lib'",
            &ExplainContext::default(),
        );

        assert_eq!(explanation.kind, FailureKind::LinkerInput);
        if cfg!(windows) {
            assert!(
                explanation.fix.contains("library directories"),
                "{}",
                explanation.fix
            );
        }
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
        install_fake_nvcc(dir, if works { "ok" } else { "broken" }, &[]);
    }

    /// A fake `nvcc` that publishes a list and answers `--version`, which is all the
    /// arch check needs: no host compiler, no GPU, no toolkit.
    #[cfg(unix)]
    fn fake_nvcc_listing(dir: &Path, list: &[&str]) {
        install_fake_nvcc(dir, "list", list);
    }

    /// The source of the fake `nvcc` every fixture in this module points at.
    ///
    /// It is a compiled program rather than a shell script, and that is a fix rather than
    /// a preference. A script has to be written and then executed, and in a test process
    /// with a dozen threads another test can `fork` between those two steps: the child
    /// inherits this process's write handle on the file, and the `exec` then fails with
    /// `Text file busy`. Measured on 2026-12-24, that made one full `cargo test --lib` run
    /// in twenty red, on whichever arch test lost the race. A binary is written once, by
    /// `rustc`, before any of that, and every fixture points at it with a symlink.
    #[cfg(unix)]
    const FAKE_NVCC_SOURCE: &str = r#"
use std::io::Write;
use std::path::PathBuf;

fn main() {
    let argv0 = std::env::args().next().unwrap_or_default();
    let bin = PathBuf::from(&argv0);
    let dir = bin.parent().and_then(|bin| bin.parent()).map(PathBuf::from);
    let read = |name: &str| {
        dir.as_ref()
            .and_then(|dir| std::fs::read_to_string(dir.join(name)).ok())
            .unwrap_or_default()
    };
    let mode = read("mode");
    let args: Vec<String> = std::env::args().skip(1).collect();

    // Record what nvcc was told, one line per call: a test can then prove the flag reached
    // the compiler rather than trusting the report's own sentence.
    if let Some(dir) = &dir {
        if let Ok(mut log) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("args.txt"))
        {
            let _ = writeln!(log, "{}", args.join(" "));
        }
    }

    if mode == "broken" {
        eprintln!("nvcc: not runnable here");
        std::process::exit(1);
    }
    if args.first().map(String::as_str) == Some("--version") {
        println!("Cuda compilation tools, release 12.6, V12.6.85");
        return;
    }
    if args.first().map(String::as_str) == Some("--list-gpu-arch") {
        if mode == "list" {
            for line in read("list").lines().filter(|line| !line.is_empty()) {
                println!("{line}");
            }
        }
        return;
    }
    // Every other call is treated as a compile: write the file `-o` named.
    let mut out: Option<&str> = None;
    let mut previous = "";
    for argument in &args {
        if previous == "-o" {
            out = Some(argument);
        }
        previous = argument;
    }
    if let Some(out) = out {
        if let Ok(mut file) = std::fs::File::create(out) {
            let _ = file.write_all(b"binary");
        }
    }
}
"#;

    /// Compile the fake once per process and hand back its path.
    #[cfg(unix)]
    fn fake_nvcc_binary() -> &'static Path {
        use std::sync::OnceLock;
        static BINARY: OnceLock<PathBuf> = OnceLock::new();
        BINARY.get_or_init(|| {
            let dir =
                std::env::temp_dir().join(format!("cudamgr-fake-nvcc-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("stub dir");
            let source = dir.join("fake_nvcc.rs");
            std::fs::write(&source, FAKE_NVCC_SOURCE).expect("stub source");
            let binary = dir.join("fake_nvcc");
            let output = std::process::Command::new("rustc")
                .arg("--edition=2021")
                .arg("-o")
                .arg(&binary)
                .arg(&source)
                .output()
                .expect("run rustc for the fake nvcc");
            assert!(
                output.status.success(),
                "the fake nvcc did not compile: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            binary
        })
    }

    /// Point a fixture's `bin/nvcc` at the shared fake, with the behaviour it needs.
    #[cfg(unix)]
    fn install_fake_nvcc(dir: &Path, mode: &str, list: &[&str]) {
        std::fs::write(dir.join("mode"), mode).expect("mode file");
        std::fs::write(dir.join("list"), list.join("\n")).expect("list file");
        let link = dir.join("bin").join("nvcc");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(fake_nvcc_binary(), &link).expect("fake nvcc symlink");
    }

    /// The most common Windows first run: nvcc is there, `cl.exe` is not on `PATH`
    /// because the shell is not a Developer Command Prompt.
    #[test]
    fn a_missing_host_compiler_is_its_own_failure() {
        // Both messages are quoted from nvcc: the Windows one is the shape a plain
        // PowerShell produces, the Linux one appears on a minimal image.
        let windows = "nvcc fatal   : Cannot find compiler 'cl.exe' in PATH\n";
        let linux = "nvcc fatal   : Failed to find compilation tools, please make sure \
                     'gcc' is in PATH\n";

        assert_eq!(
            classify_compile_failure(windows),
            FailureKind::NoHostCompiler
        );
        assert_eq!(classify_compile_failure(linux), FailureKind::NoHostCompiler);
        assert_eq!(
            classify_compile_failure("cl.exe is not found in path"),
            FailureKind::NoHostCompiler
        );
        assert_eq!(
            classify_compile_failure(windows).tag(),
            "no_host_compiler",
            "the JSON name is stable"
        );
    }

    /// And the remedy is about the prompt, not the tree.
    #[test]
    fn a_missing_host_compiler_says_where_to_find_one() {
        let report = VerifyReport {
            version: "12.6.3".to_string(),
            path: PathBuf::from("/tmp/tree"),
            checks: vec![Check {
                name: "compile",
                ok: false,
                detail: "nvcc failed: Cannot find compiler 'cl.exe' in PATH".to_string(),
                required: true,
            }],
            compiled: false,
            compile_failure: Some(FailureKind::NoHostCompiler),
            compile_arch: None,
            target_arch: None,
        };

        let remedy = report.remedy();
        assert!(
            remedy.contains("found no host compiler"),
            "it has to say what happened: {remedy}"
        );
        assert!(
            remedy.contains("Reinstalling 12.6.3 will not help"),
            "and rule out the download: {remedy}"
        );
        if cfg!(windows) {
            assert!(remedy.contains("Developer Command Prompt"), "{remedy}");
            assert!(remedy.contains("vcvars64.bat"), "{remedy}");
        } else {
            assert!(remedy.contains("gcc or g++"), "{remedy}");
        }
    }

    /// The toolkit does not list the card, and that is answered without a compiler.
    #[cfg(unix)]
    #[test]
    fn the_arch_check_names_the_newest_this_nvcc_knows() {
        let dir = scratch("archlist-miss");
        fake_nvcc_listing(&dir, &["compute_75", "compute_86", "compute_90"]);
        std::fs::write(dir.join("include").join("cuda_runtime.h"), "//").unwrap();
        std::fs::write(dir.join("lib64").join("libcudart.so"), "//").unwrap();

        // CUDA 11.8.0 tops out at sm_90; a Blackwell card is sm_120.
        let report = verify_tree(
            "11.8.0",
            &dir,
            false,
            &CompileTarget::Arch("sm_120".to_string()),
        );

        let arch = report
            .checks
            .iter()
            .find(|check| check.name == "arch")
            .expect("the list was readable, so there is a verdict");
        assert!(!arch.ok, "{}", arch.detail);
        assert!(
            arch.detail.contains("sm_120") && arch.detail.contains("compute_90"),
            "the detail has to name the card and the newest this toolkit knows: {}",
            arch.detail
        );
        assert!(
            !report.ok(),
            "a toolkit that cannot build for this card is not a passing install"
        );
        let remedy = report.remedy();
        assert!(
            remedy.contains("11.8.0 cannot build for sm_120"),
            "the remedy has to name both: {remedy}"
        );
        assert!(
            remedy.contains("host compiler is not involved"),
            "and rule out the compiler: {remedy}"
        );
    }

    /// The card is in the list, so the check passes and says which list it consulted.
    #[cfg(unix)]
    #[test]
    fn the_arch_check_passes_when_the_list_contains_the_card() {
        let dir = scratch("archlist-hit");
        fake_nvcc_listing(&dir, &["compute_75", "compute_120", "compute_121"]);
        std::fs::write(dir.join("include").join("cuda_runtime.h"), "//").unwrap();
        std::fs::write(dir.join("lib64").join("libcudart.so"), "//").unwrap();

        let report = verify_tree(
            "13.5.1",
            &dir,
            false,
            &CompileTarget::Arch("sm_120".to_string()),
        );

        let arch = report
            .checks
            .iter()
            .find(|check| check.name == "arch")
            .unwrap_or_else(|| {
                panic!(
                    "the list was readable; checks were {:#?} and the fake printed {:#?}",
                    report.checks,
                    std::process::Command::new(dir.join("bin").join("nvcc"))
                        .arg("--list-gpu-arch")
                        .output()
                        .map(|out| (
                            out.status.code(),
                            String::from_utf8_lossy(&out.stdout).to_string(),
                            String::from_utf8_lossy(&out.stderr).to_string()
                        ))
                )
            });
        assert!(arch.ok, "{}", arch.detail);
        assert!(
            arch.detail.contains("compute_121"),
            "the newest the toolkit knows is worth naming: {}",
            arch.detail
        );
    }

    /// The fixture is never a file this process wrote, and that is the point.
    ///
    /// A script written and then executed from a dozen-threaded test process loses a race:
    /// another test's `fork` inherits the write handle, and the `exec` fails with
    /// `Text file busy`. Measured on 2026-12-24 at about one full run in twenty; zero in
    /// twenty-five after every fixture was pointed at one compiled stub instead.
    #[cfg(unix)]
    #[test]
    fn the_fake_nvcc_is_never_a_file_this_process_writes() {
        let dir = scratch("fixture-shape");
        install_fake_nvcc(&dir, "ok", &["compute_75"]);

        let link = dir.join("bin").join("nvcc");
        let metadata = std::fs::symlink_metadata(&link).expect("the fixture exists");
        assert!(
            metadata.file_type().is_symlink(),
            "a written file is the race; a symlink to the shared stub is not"
        );
        let target = std::fs::read_link(&link).expect("a link has a target");
        assert_eq!(
            target,
            fake_nvcc_binary(),
            "every fixture shares one binary"
        );
        assert_ne!(
            target.parent(),
            Some(dir.as_path()),
            "the stub is not inside the fixture directory"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A nvcc that will not answer makes no claim, rather than a passing or a failing
    /// one. Silence is not evidence, which is the whole lesson of this release.
    #[cfg(unix)]
    #[test]
    fn no_arch_check_when_nvcc_will_not_list_its_architectures() {
        let dir = scratch("archlist-none");
        // This fake fails every call except --version, so --list-gpu-arch errors.
        fake_nvcc(&dir, true);
        std::fs::write(dir.join("include").join("cuda_runtime.h"), "//").unwrap();
        std::fs::write(dir.join("lib64").join("libcudart.so"), "//").unwrap();

        let report = verify_tree(
            "12.6.3",
            &dir,
            false,
            &CompileTarget::Arch("sm_120".to_string()),
        );

        assert!(
            !report.checks.iter().any(|check| check.name == "arch"),
            "no answer, no verdict: {:?}",
            report.checks.iter().map(|c| c.name).collect::<Vec<_>>()
        );
        assert!(report.ok(), "and no failure invented from silence");
    }

    /// `--list-gpu-arch` output is parsed as a set, in version order, with duplicates
    /// and the `a` suffix tolerated.
    #[cfg(unix)]
    #[test]
    fn the_published_list_is_deduplicated_and_sorted() {
        let dir = scratch("archlist-parse");
        fake_nvcc_listing(
            &dir,
            &[
                "compute_90",
                "compute_75",
                "compute_90a",
                "compute_90",
                "compute_120",
            ],
        );
        let nvcc = dir.join("bin").join("nvcc");
        let list = supported_archs(&nvcc).expect("the list parses");
        let names: Vec<&str> = list.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(
            names,
            ["compute_75", "compute_90", "compute_90a", "compute_120"],
            "sorted by version, duplicates dropped"
        );
    }

    /// Four machines, four answers, and the two that are not "an arch" are different:
    /// a NVIDIA card nobody could read is not the same machine as no card at all.
    #[test]
    fn the_target_is_chosen_from_the_flag_and_the_card() {
        use crate::system::gpu::{GpuInfo, GpuVendor};

        let nvidia = |capability: Option<(u32, u32)>| {
            let mut info = GpuInfo::new("NVIDIA GeForce GTX 1650".to_string(), GpuVendor::Nvidia);
            info.compute_capability = capability;
            info
        };

        assert_eq!(
            target_from(Some("sm_120"), None),
            CompileTarget::Arch("sm_120".to_string()),
            "what the user named wins over anything the machine says"
        );
        assert_eq!(
            target_from(None, Some(&nvidia(Some((7, 5))))),
            CompileTarget::Arch("sm_75".to_string())
        );
        assert_eq!(
            target_from(None, Some(&nvidia(None))),
            CompileTarget::CardUnknown,
            "a card that cannot be named is not a missing card"
        );
        assert_eq!(target_from(None, None), CompileTarget::NoCard);
        let amd = GpuInfo::new("AMD Radeon".to_string(), GpuVendor::Amd);
        assert_eq!(
            target_from(None, Some(&amd)),
            CompileTarget::NoCard,
            "an AMD card is not a CUDA target, and is not an unknown NVIDIA one either"
        );
    }

    /// The container case: a GPU is passed through, nothing can read its capability, and
    /// the old sentence said "no GPU detected", which sends people to look for hardware
    /// that is right there.
    #[cfg(unix)]
    #[test]
    fn the_compile_line_says_a_card_is_present_when_it_cannot_be_read() {
        let dir = scratch("card-unknown");
        fake_nvcc(&dir, true);
        std::fs::write(dir.join("include").join("cuda_runtime.h"), "//").unwrap();
        std::fs::write(dir.join("lib64").join("libcudart.so"), "//").unwrap();

        let report = verify_tree("12.6.3", &dir, true, &CompileTarget::CardUnknown);

        let compile = report
            .checks
            .iter()
            .find(|check| check.name == "compile")
            .expect("the fake compiles");
        assert!(compile.ok, "{}", compile.detail);
        assert!(
            compile.detail.contains("a GPU is present"),
            "it has to say the card is here: {}",
            compile.detail
        );
        assert!(
            compile.detail.contains("--arch"),
            "and how to name it: {}",
            compile.detail
        );
        assert!(
            !compile.detail.contains("no GPU detected"),
            "the sentence that was false: {}",
            compile.detail
        );
        assert!(
            report.compile_arch.is_none(),
            "nothing names an architecture here"
        );
    }

    /// And with no card at all, the old sentence is the true one.
    #[cfg(unix)]
    #[test]
    fn the_compile_line_says_no_card_when_there_is_none() {
        let dir = scratch("card-none");
        fake_nvcc(&dir, true);
        std::fs::write(dir.join("include").join("cuda_runtime.h"), "//").unwrap();
        std::fs::write(dir.join("lib64").join("libcudart.so"), "//").unwrap();

        let report = verify_tree("12.6.3", &dir, true, &CompileTarget::NoCard);

        let compile = report
            .checks
            .iter()
            .find(|check| check.name == "compile")
            .expect("the fake compiles");
        assert!(
            compile.detail.contains("no GPU detected"),
            "a build host has no card and the line should say so: {}",
            compile.detail
        );
    }

    /// The flag has to reach nvcc, and the detail has to say which architecture the
    /// claim is about. A fake nvcc that records its argv proves both without a toolkit.
    #[cfg(unix)]
    #[test]
    fn the_requested_arch_reaches_nvcc_and_the_detail_names_it() {
        let dir = scratch("arch");
        // The shared fake records its argv in `args.txt`, so this proves the flag reached
        // nvcc rather than trusting the report's own sentence.
        install_fake_nvcc(&dir, "ok", &[]);
        std::fs::write(dir.join("include").join("cuda_runtime.h"), "").expect("header");
        std::fs::write(dir.join("lib64").join("libcudart.so.12"), "").expect("lib");

        let report = verify_tree(
            "12.6.3",
            &dir,
            true,
            &CompileTarget::Arch("sm_75".to_string()),
        );
        assert!(report.ok(), "reasons: {:#?}", report.checks);
        let args = std::fs::read_to_string(dir.join("args.txt")).expect("argv recorded");
        assert!(
            args.lines().any(|line| line
                .split_whitespace()
                .any(|argument| argument == "-arch=sm_75")),
            "nvcc was not told the architecture: {args}"
        );
        let compile = report
            .checks
            .iter()
            .find(|c| c.name == "compile")
            .expect("compile");
        assert!(
            compile.detail.contains("for sm_75"),
            "got: {}",
            compile.detail
        );

        // Without a GPU the claim is weaker, and the report says which claim it made.
        let report = verify_tree("12.6.3", &dir, true, &CompileTarget::NoCard);
        let compile = report
            .checks
            .iter()
            .find(|c| c.name == "compile")
            .expect("compile");
        assert!(
            compile.detail.contains("default architecture"),
            "got: {}",
            compile.detail
        );
        let args = std::fs::read_to_string(dir.join("args.txt")).expect("argv recorded");
        let last = args.lines().last().unwrap_or_default();
        assert!(
            !last.contains("-arch="),
            "no architecture was asked for, so none may be passed: {last}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The two nvcc messages, quoted from real runs on this host, have to land in
    /// different buckets: one wants an older gcc, the other wants a newer CUDA.
    #[test]
    fn compile_failures_are_classified_by_what_nvcc_said() {
        assert_eq!(
            classify_compile_failure(
                "nvcc failed: nvcc fatal   : Value 'sm_120' is not defined for option 'gpu-architecture'"
            ),
            FailureKind::Architecture
        );
        assert_eq!(
            classify_compile_failure(
                "g++ (GCC) 16.2.1 20260810 is too new for this toolkit (nvcc: unsupported GNU version! gcc versions later than 11 are not supported)."
            ),
            FailureKind::HostCompiler
        );
        assert_eq!(
            classify_compile_failure("nvcc failed: something nobody has seen before"),
            FailureKind::Other
        );
    }

    /// The remedy names the thing that failed, and the old version named the host
    /// compiler for all three.
    #[test]
    fn the_remedy_follows_the_classification() {
        let base = VerifyReport {
            version: "11.8.0".to_string(),
            path: PathBuf::from("/nowhere"),
            checks: vec![Check {
                name: "compile",
                ok: false,
                detail: String::new(),
                required: true,
            }],
            compiled: false,
            compile_failure: Some(FailureKind::Architecture),
            compile_arch: Some("sm_120".to_string()),
            target_arch: None,
        };
        let arch = base.remedy();
        assert!(arch.contains("does not know sm_120"), "{arch}");
        assert!(arch.contains("newer CUDA"), "{arch}");
        assert!(
            !arch.contains("older g++"),
            "the host compiler is not involved here: {arch}"
        );

        let host = VerifyReport {
            compile_failure: Some(FailureKind::HostCompiler),
            ..base.clone()
        };
        // The host-compiler remedy cannot say "older g++" any more: since 0.43.0 this
        // sentence is reached on Windows too, where the fix is a toolset and not a g++, and
        // a remedy written for one platform is how the MSVC answer went wrong in the first
        // place.
        assert!(
            host.remedy().contains("Developer Prompt toolset"),
            "{}",
            host.remedy()
        );
        assert!(host.remedy().contains("-ccbin"), "{}", host.remedy());

        let other = VerifyReport {
            compile_failure: Some(FailureKind::Other),
            ..base
        };
        assert!(
            other.remedy().contains("does not classify"),
            "{}",
            other.remedy()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_healthy_tree_passes_every_required_check() {
        let dir = scratch("healthy");
        fake_nvcc(&dir, true);
        std::fs::write(dir.join("include").join("cuda_runtime.h"), "").expect("header");
        std::fs::write(dir.join("lib64").join("libcudart.so.12"), "").expect("lib");

        let report = verify_tree("12.6.3", &dir, true, &CompileTarget::NoCard);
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

        let report = verify_tree("12.6.3", &dir, false, &CompileTarget::NoCard);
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
        let report = verify_tree(
            "12.6.3",
            Path::new("/nonexistent/cudamgr/tree"),
            true,
            &CompileTarget::NoCard,
        );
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

        let report = verify_tree("12.6.3", &dir, true, &CompileTarget::NoCard);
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
            compile_failure: None,
            compile_arch: None,
            target_arch: None,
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
            // The classification is what picks the sentence now, so the fixture has
            // to say which failure it is modelling instead of relying on a default.
            compile_failure: Some(FailureKind::HostCompiler),
            compile_arch: None,
            target_arch: None,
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
            compile_failure: None,
            compile_arch: None,
            target_arch: None,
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
            compile_failure: None,
            compile_arch: None,
            target_arch: None,
        };
        assert!(healthy.remedy().is_empty());
    }
}
