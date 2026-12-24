use crate::cli::interactive::Interactive;
use crate::cli::output::OutputFormatter;
use crate::error::{CudaMgrError, CudaMgrResult, InstallError, VersionError};
use crate::system::timestamp::Timestamp;
use async_trait::async_trait;
use clap::Subcommand;

use crate::config::path::PathManager;
use crate::config::session::VersionSource;
use crate::config::CudaMgrConfig;
use crate::install::downloader::PackageDownloader;
use crate::install::redist;
use crate::install::{cudnn, tensorrt, DefaultInstaller, Installer};
use crate::system::compatibility::{
    driver_support_warning, CompatibilityRegistry, DriverMoment, DriverSupport, REGISTRY,
};
use crate::system::cuda::CudaInstallation;
use crate::version::registry::{version_key, VersionRegistry};
use crate::version::VersionInfo;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

#[derive(Subcommand)]
pub enum Command {
    /// Check system compatibility for CUDA installation
    Doctor(DoctorArgs),
    /// Install a specific CUDA version
    Install(InstallArgs),
    /// Install NVIDIA cuDNN into an installed CUDA version
    Cudnn(CudnnArgs),
    /// Install NVIDIA TensorRT runtime libraries into an installed CUDA version
    Tensorrt(TensorrtArgs),
    /// Switch to a specific CUDA version
    Use(UseArgs),
    /// List installed and available CUDA versions
    List(ListArgs),
    /// Download CUDA toolkit redistributables (one or more versions) in one go
    Download(DownloadArgs),
    /// Uninstall a CUDA version
    Uninstall(UninstallArgs),
    /// Check that an installed CUDA version actually works
    Verify(VerifyArgs),
    /// Replace this binary with the newest release
    Update(UpdateArgs),
    /// Print shell code that activates the selected CUDA version
    Env(EnvArgs),
    /// Show which CUDA version is active and where it lives
    Current(CurrentArgs),
    /// Pin a CUDA version for the current directory tree (.cuda-version)
    Pin(PinArgs),
    /// Print the shell hook that applies .cuda-version automatically
    Init(InitArgs),
    /// Print a shell completion script
    Completions(CompletionsArgs),
    /// Show the log file, which is what to paste in a bug report
    Logs(LogsArgs),
    /// Reclaim disk from trees and partial downloads that no registry entry claims
    Gc(GcArgs),
    /// Register a toolkit tree the registry lost, after verifying it
    Adopt(AdoptArgs),
    /// Print one redacted document to paste into a bug report
    Bugreport(BugreportArgs),
    /// Explain an nvcc error: what it means and what to do about it
    Explain(ExplainArgs),
}

#[derive(clap::Args)]
pub struct DoctorArgs {
    /// Show detailed system information
    #[arg(short, long)]
    pub verbose: bool,

    /// Update the compatibility registry from remote before checking
    #[arg(long)]
    pub update_registry: bool,
}

impl DoctorArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        // Doctor command has no validation requirements
        Ok(())
    }
}

#[derive(clap::Args)]
pub struct InstallArgs {
    /// CUDA version to install
    pub version: String,
    /// Force installation even if version exists
    #[arg(short, long)]
    pub force: bool,
    /// Install only the compiler, runtime and headers (smallest download)
    #[arg(long, conflicts_with = "full")]
    pub minimal: bool,
    /// Install every available component (large; skips driver libraries)
    #[arg(long)]
    pub full: bool,
    /// Do not ask for confirmation
    #[arg(short = 'y', long)]
    pub yes: bool,
    /// Show the install plan and exit without downloading anything
    #[arg(long)]
    pub dry_run: bool,
}

impl InstallArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        validate_version_string(&self.version)
    }

    /// Which components to install.
    pub fn profile(&self) -> redist::InstallProfile {
        if self.minimal {
            redist::InstallProfile::Minimal
        } else if self.full {
            redist::InstallProfile::Full
        } else {
            redist::InstallProfile::Toolkit
        }
    }
}

/// Validate a CUDA version string: two or three numeric dot-separated segments.
pub fn validate_version_string(version: &str) -> CudaMgrResult<()> {
    if version.is_empty() {
        return Err(CudaMgrError::Cli("Version cannot be empty".to_string()));
    }

    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return Err(CudaMgrError::Cli(format!(
            "Invalid version format '{}'. Expected format: X.Y or X.Y.Z (e.g., 12.0 or 12.0.1)",
            version
        )));
    }
    for part in &parts {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return Err(CudaMgrError::Cli(format!(
                "Invalid version format '{}'. Each segment must be a number",
                version
            )));
        }
    }

    Ok(())
}

#[derive(clap::Args)]
pub struct CudnnArgs {
    #[command(subcommand)]
    pub command: CudnnCommand,
}

/// Subcommands of `cudamgr cudnn`.
#[derive(Subcommand)]
pub enum CudnnCommand {
    /// Install cuDNN into an installed CUDA version
    Install(CudnnInstallArgs),
    /// Remove the cuDNN files a previous install merged into a CUDA version
    Remove(CudnnRemoveArgs),
    /// List the cuDNN version installed alongside each CUDA version
    List,
}

impl CudnnArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        match &self.command {
            CudnnCommand::Install(args) => args.validate(),
            CudnnCommand::Remove(args) => args.validate(),
            CudnnCommand::List => Ok(()),
        }
    }
}

#[derive(clap::Args)]
pub struct CudnnRemoveArgs {
    /// CUDA version to remove cuDNN from [default: the active version]
    #[arg(long, value_name = "VERSION")]
    pub cuda: Option<String>,
    /// Do not ask for confirmation
    #[arg(short = 'y', long)]
    pub yes: bool,
    /// Show what would be deleted and exit without deleting anything
    #[arg(long)]
    pub dry_run: bool,
}

impl CudnnRemoveArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        if let Some(cuda) = &self.cuda {
            validate_version_string(cuda)?;
        }
        Ok(())
    }
}

#[derive(clap::Args)]
pub struct CudnnInstallArgs {
    /// cuDNN version to install (e.g. 9.5, 9.5.0 or 9.5.0.50)
    pub version: String,
    /// CUDA version to install cuDNN into [default: the active version]
    #[arg(long, value_name = "VERSION")]
    pub cuda: Option<String>,
    /// Do not ask for confirmation
    #[arg(short = 'y', long)]
    pub yes: bool,
    /// Show what would be downloaded and exit without downloading anything
    #[arg(long)]
    pub dry_run: bool,
}

impl CudnnInstallArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        validate_cudnn_version(&self.version)?;
        if let Some(cuda) = &self.cuda {
            validate_version_string(cuda)?;
        }
        Ok(())
    }
}

/// Validate a cuDNN version: two to four numeric dot-separated segments.
///
/// Three segments name a manifest (`9.5.0`); four are how NVIDIA prints the
/// library version (`9.5.0.50`) and name the same manifest.
pub fn validate_cudnn_version(version: &str) -> CudaMgrResult<()> {
    if version.is_empty() {
        return Err(CudaMgrError::Cli("Version cannot be empty".to_string()));
    }

    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() < 2 || parts.len() > 4 {
        return Err(CudaMgrError::Cli(format!(
            "Invalid cuDNN version '{}'. Expected X.Y, X.Y.Z or X.Y.Z.P (e.g. 9.5 or 9.5.0)",
            version
        )));
    }
    if parts
        .iter()
        .any(|part| part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()))
    {
        return Err(CudaMgrError::Cli(format!(
            "Invalid cuDNN version '{}'. Each segment must be a number",
            version
        )));
    }

    Ok(())
}

#[derive(clap::Args)]
pub struct TensorrtArgs {
    #[command(subcommand)]
    pub command: TensorrtCommand,
}

/// Subcommands of `cudamgr tensorrt`.
#[derive(Subcommand)]
pub enum TensorrtCommand {
    /// Install TensorRT runtime libraries into an installed CUDA version
    Install(TensorrtInstallArgs),
    /// Remove the TensorRT libraries a previous install merged into a CUDA version
    Remove(TensorrtRemoveArgs),
    /// List the TensorRT version installed alongside each CUDA version
    List,
}

impl TensorrtArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        match &self.command {
            TensorrtCommand::Install(args) => args.validate(),
            TensorrtCommand::Remove(args) => args.validate(),
            TensorrtCommand::List => Ok(()),
        }
    }
}

#[derive(clap::Args)]
pub struct TensorrtInstallArgs {
    /// TensorRT version to install (e.g. 10.13, 11.5 or 11.5.0.63) [default: the newest published for that CUDA major]
    pub version: Option<String>,
    /// CUDA version to install TensorRT into [default: the active version]
    #[arg(long, value_name = "VERSION")]
    pub cuda: Option<String>,
    /// Do not ask for confirmation
    #[arg(short = 'y', long)]
    pub yes: bool,
    /// Show what would be downloaded and exit without downloading anything
    #[arg(long)]
    pub dry_run: bool,
}

impl TensorrtInstallArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        if let Some(version) = &self.version {
            validate_tensorrt_version(version)?;
        }
        if let Some(cuda) = &self.cuda {
            validate_version_string(cuda)?;
        }
        Ok(())
    }
}

/// Validate a TensorRT version: two to four dot separated segments, numeric with an
/// optional trailing word suffix, which is how NVIDIA prints pre-releases (`10.0.0b6`)
/// and post-releases (`10.13.3.9.post1`).
pub fn validate_tensorrt_version(version: &str) -> CudaMgrResult<()> {
    let version = version.trim();
    let parts: Vec<&str> = version.split('.').collect();
    let valid_segment = |part: &str| {
        if part.is_empty() {
            return false;
        }
        // `post1` is how pip spells a post release, and it does not start with a
        // digit. Every other segment does, optionally with a word suffix (`0b6`).
        if let Some(number) = part.strip_prefix("post") {
            return !number.is_empty() && number.chars().all(|c| c.is_ascii_digit());
        }
        part.starts_with(|c: char| c.is_ascii_digit())
            && part
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
    };
    if parts.len() < 2 || parts.len() > 5 || !parts.iter().all(|part| valid_segment(part)) {
        return Err(CudaMgrError::Cli(format!(
            "Invalid TensorRT version '{}'. Expected X.Y, X.Y.Z or X.Y.Z.Q (e.g. 10.13 or 11.5.0.63)",
            version
        )));
    }
    Ok(())
}

#[derive(clap::Args)]
pub struct TensorrtRemoveArgs {
    /// CUDA version to remove TensorRT from [default: the active version]
    #[arg(long, value_name = "VERSION")]
    pub cuda: Option<String>,
    /// Do not ask for confirmation
    #[arg(short = 'y', long)]
    pub yes: bool,
    /// Show what would be deleted and exit without deleting anything
    #[arg(long)]
    pub dry_run: bool,
}

impl TensorrtRemoveArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        if let Some(cuda) = &self.cuda {
            validate_version_string(cuda)?;
        }
        Ok(())
    }
}

#[derive(clap::Args)]
pub struct UseArgs {
    /// CUDA version to switch to
    pub version: String,
    /// Install version if not present
    #[arg(short, long)]
    pub install: bool,
}

impl UseArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        if self.version.is_empty() {
            return Err(CudaMgrError::Cli("Version cannot be empty".to_string()));
        }

        // Basic version format validation
        if !self.version.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return Err(CudaMgrError::Cli(
                "Invalid version format. Use format like '11.8' or '12.0'".to_string(),
            ));
        }

        Ok(())
    }
}

#[derive(clap::Args)]
pub struct ListArgs {
    /// Show available versions for download
    #[arg(short, long)]
    pub available: bool,
    /// Show detailed information
    #[arg(short, long)]
    pub verbose: bool,
}

impl ListArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        // List command has no validation requirements
        Ok(())
    }
}

#[derive(clap::Args)]
pub struct DownloadArgs {
    /// CUDA version(s) to download (e.g. 11.8 12.0 12.6)
    #[arg(value_name = "VERSION")]
    pub versions: Vec<String>,

    /// Download all versions from the compatibility registry
    #[arg(long)]
    pub all: bool,

    /// Directory to save downloads (default: cache under cudamgr data dir)
    #[arg(short, long, value_name = "DIR")]
    pub output_dir: Option<std::path::PathBuf>,
}

impl DownloadArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        if !self.all && self.versions.is_empty() {
            return Err(CudaMgrError::Cli(
                "Specify at least one VERSION or use --all".to_string(),
            ));
        }
        for v in &self.versions {
            if v.is_empty() || !v.chars().all(|c| c.is_ascii_digit() || c == '.') {
                return Err(CudaMgrError::Cli(format!(
                    "Invalid version '{}'. Use format like 11.8 or 12.0",
                    v
                )));
            }
        }
        Ok(())
    }
}

#[derive(clap::Args)]
pub struct UninstallArgs {
    /// CUDA version to uninstall
    pub version: String,
    /// Skip confirmation prompts
    #[arg(short, long)]
    pub yes: bool,
}

impl UninstallArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        if self.version.is_empty() {
            return Err(CudaMgrError::Cli("Version cannot be empty".to_string()));
        }

        // Basic version format validation
        if !self.version.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return Err(CudaMgrError::Cli(
                "Invalid version format. Use format like '11.8' or '12.0'".to_string(),
            ));
        }

        Ok(())
    }
}

#[derive(clap::Args)]
pub struct LogsArgs {
    /// Number of log lines to show, counting back from the end
    #[arg(short, long, default_value = "50")]
    pub lines: usize,
    /// Print the log file's path and exit, without reading it
    #[arg(long)]
    pub path: bool,
    /// Keep printing lines as they are written, until interrupted
    #[arg(short, long)]
    pub follow: bool,
}

impl LogsArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        if self.lines == 0 {
            return Err(CudaMgrError::Cli(
                "Number of lines must be greater than 0".to_string(),
            ));
        }

        if self.lines > 10000 {
            return Err(CudaMgrError::Cli(
                "Number of lines cannot exceed 10000".to_string(),
            ));
        }

        if self.follow && self.path {
            return Err(CudaMgrError::Cli(
                "`logs --follow` streams the file, and `--path` only names it. Ask for one of \
                 them."
                    .to_string(),
            ));
        }

        // A stream has no single document: emitting an envelope and then hundreds of lines
        // would break every parser that reads this command, so the combination is refused
        // here rather than half-printed.
        if self.follow && crate::cli::json::enabled() {
            return Err(CudaMgrError::Cli(
                "`logs --follow` prints lines as they arrive, so it has no document to emit. \
                 Run `cudamgr logs --json` for a snapshot, or drop `--json` to follow."
                    .to_string(),
            ));
        }

        Ok(())
    }
}

#[derive(clap::Args)]
pub struct VerifyArgs {
    /// CUDA version to check (default: the selected version)
    #[arg(value_name = "VERSION")]
    pub cuda_version: Option<String>,
    /// Compile a kernel as part of the check (needs no GPU)
    #[arg(long)]
    pub compile: bool,

    /// Architecture to check, and to compile for with --compile,
    /// e.g. sm_75 (default: this machine's GPU)
    #[arg(long, value_name = "ARCH")]
    pub arch: Option<String>,

    /// Check every installed toolkit instead of one
    #[arg(long, conflicts_with = "cuda_version")]
    pub all: bool,

    /// With --all, also check toolkits on this machine that cudamgr did not install,
    /// such as a distro package under /opt/cuda or an NVIDIA runfile tree
    #[arg(long, requires = "all")]
    pub include_system: bool,
}

impl VerifyArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        if let Some(version) = &self.cuda_version {
            validate_version_string(version)?;
        }
        if let Some(arch) = &self.arch {
            // Valid with or without `--compile`. On its own it asks whether this toolkit
            // can build for that card at all, which nvcc answers from its own list and
            // needs no host compiler for. With `--compile` it is also the `-arch` the
            // kernel is built for.
            crate::install::verify::validate_arch(arch).map_err(CudaMgrError::Cli)?;
        }
        Ok(())
    }
}

#[derive(clap::Args)]
pub struct UpdateArgs {
    /// Only report whether a newer release exists
    #[arg(long)]
    pub check: bool,

    /// Replace the binary without asking
    #[arg(short, long)]
    pub yes: bool,

    /// Release to update to, skipping the GitHub lookup (e.g. v0.9.0). Needed with a
    /// mirror, and the only way to name a build on an air-gapped machine
    #[arg(long, value_name = "TAG")]
    pub version: Option<String>,
}

impl UpdateArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        if let Some(tag) = &self.version {
            crate::update::validate_tag(tag)?;
        }
        Ok(())
    }
}

#[derive(clap::Args)]
pub struct EnvArgs {
    /// Version to activate (default: .cuda-version, then `cudamgr use`)
    #[arg(value_name = "VERSION")]
    pub cuda_version: Option<String>,
    /// Shell dialect to emit [default: detected]
    #[arg(short, long)]
    pub shell: Option<String>,
}

#[derive(clap::Args)]
pub struct CurrentArgs {
    /// Answer for this directory instead of the current one, walking the same
    /// `.cuda-version` chain the shell hook walks
    #[arg(long, value_name = "PATH")]
    pub dir: Option<std::path::PathBuf>,
}

impl CurrentArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        if let Some(dir) = &self.dir {
            if !dir.is_dir() {
                return Err(CudaMgrError::Cli(format!(
                    "--dir {} is not a directory.",
                    dir.display()
                )));
            }
        }
        Ok(())
    }
}

impl EnvArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        if let Some(shell) = &self.shell {
            crate::config::session::Shell::parse(shell)?;
        }
        if let Some(version) = &self.cuda_version {
            validate_version_string(version)?;
        }
        Ok(())
    }
}

#[derive(clap::Args)]
pub struct PinArgs {
    /// CUDA version to pin (omit to print the current pin)
    #[arg(value_name = "VERSION")]
    pub cuda_version: Option<String>,
    /// Remove the pin from this directory
    #[arg(long)]
    pub remove: bool,
}

impl PinArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        if self.remove && self.cuda_version.is_some() {
            return Err(CudaMgrError::Cli(
                "--remove takes no version argument".to_string(),
            ));
        }
        if let Some(version) = &self.cuda_version {
            validate_version_string(version)?;
        }
        Ok(())
    }
}

#[derive(clap::Args)]
pub struct CompletionsArgs {
    /// Shell to generate a completion script for
    #[arg(value_enum)]
    pub shell: clap_complete::Shell,
}

impl CompletionsArgs {
    pub fn validate(&self) -> CudaMgrResult<()> {
        // clap already rejected anything that is not a known shell.
        Ok(())
    }
}

#[derive(clap::Args)]
pub struct InitArgs {
    /// Shell to generate a hook for [default: detected]
    #[arg(value_name = "SHELL")]
    shell: Option<String>,

    /// Shell to generate a hook for, the same spelling `env` uses
    ///
    /// `init` took the shell as a positional only while `env` took `--shell`, and
    /// the message `init` prints for `github` tells the reader to pass `--shell`.
    /// Following that advice produced "unexpected argument '--shell' found", from
    /// the command whose own message recommended it.
    #[arg(long = "shell", value_name = "SHELL")]
    shell_flag: Option<String>,
}

impl InitArgs {
    /// The shell asked for, from either spelling.
    ///
    /// Both at once is not an error when they agree, and is one when they do not,
    /// because silently preferring either would activate the wrong dialect in a
    /// script that says what it wants twice.
    pub fn shell(&self) -> CudaMgrResult<Option<String>> {
        match (&self.shell, &self.shell_flag) {
            (Some(positional), Some(flag)) => {
                if crate::config::session::Shell::parse(positional)?
                    == crate::config::session::Shell::parse(flag)?
                {
                    Ok(Some(positional.clone()))
                } else {
                    Err(CudaMgrError::Cli(format!(
                        "Two shells were given: '{positional}' as an argument and '{flag}' as \
                         --shell. Pass one."
                    )))
                }
            }
            (Some(shell), None) | (None, Some(shell)) => Ok(Some(shell.clone())),
            (None, None) => Ok(None),
        }
    }

    pub fn validate(&self) -> CudaMgrResult<()> {
        self.shell()?;
        Ok(())
    }
}

#[derive(clap::Args)]
pub struct GcArgs {
    /// Report what would be removed and remove nothing
    #[arg(long)]
    pub dry_run: bool,

    /// Remove without asking. Without it this command only reports.
    #[arg(short, long)]
    pub yes: bool,

    /// Also delete partial downloads. They are kept by default, because the downloader
    /// resumes from them and a `.part` can be most of a three gigabyte transfer.
    #[arg(long, requires = "yes")]
    pub include_partials: bool,

    /// Also delete the archives of installs this machine already finished. They are kept
    /// by default, because a reinstall reads them instead of the network.
    #[arg(long, requires = "yes")]
    pub include_archives: bool,

    /// Also delete the cached manifests, indexes and sizes. They are kept by default,
    /// because a reinstall reads them instead of the network and an offline preview
    /// cannot answer without them.
    #[arg(long, requires = "yes")]
    pub include_caches: bool,
}

#[derive(clap::Args)]
pub struct BugreportArgs {
    /// Write the report here instead of printing it
    #[arg(short, long, value_name = "PATH")]
    pub output: Option<PathBuf>,
}

#[derive(clap::Args)]
pub struct ExplainArgs {
    /// The error text, quoted. Omit it to read from stdin, or pass --file.
    #[arg(value_name = "MESSAGE")]
    pub message: Option<String>,

    /// Read the error from a file instead of the argument
    #[arg(short, long, value_name = "PATH", conflicts_with = "message")]
    pub file: Option<PathBuf>,

    /// Read a whole build log: name every line this version recognises, with its line
    /// number, instead of answering the text as one message
    #[arg(long)]
    pub scan: bool,
}

pub struct GcHandler {
    args: GcArgs,
}

impl GcHandler {
    pub fn new(args: GcArgs) -> Self {
        Self { args }
    }
}

/// One thing `gc` can reclaim.
/// One kind of cached file, in the grouped report.
///
/// The count and the total are what a reader wants from a list of hundreds: `caches` still
/// carries every file for a script, and this is the line a person reads.
#[derive(serde::Serialize)]
struct CacheGroup {
    kind: String,
    files: usize,
    bytes: u64,
}

#[derive(serde::Serialize)]
struct Reclaimable {
    version: String,
    path: String,
    bytes: u64,
}

/// A toolkit the registry owns, which `gc` therefore never removes.
///
/// A machine short of space gets a total from `gc` and no idea where the rest of it went.
/// The registered trees are the rest of it, and naming them, with the command that does
/// remove one, is the difference between a report and an answer.
#[derive(serde::Serialize)]
struct RegisteredTree {
    version: String,
    path: String,
    bytes: u64,
    /// What removes it, in the same words the summary prints.
    remedy: String,
}

/// An archive directory `gc` found and left alone, with the tree's reason.
#[derive(serde::Serialize)]
struct KeptArchive {
    version: String,
    bytes: u64,
    reason: String,
}

use crate::fsutil::tree_bytes;

/// Partial downloads under the state root: a `.part` no live process is appending to.
///
/// `download` writes `downloads/<full version>/<file>.part`, so this walks the
/// tree instead of listing one directory. It listed one directory until 0.22.0,
/// and the consequence was measured: 798 MB of `.part` files beneath
/// `downloads/11.8.0/` and `gc` reporting "nothing to reclaim", because the entry
/// it saw was a directory and directories were filtered out. A command whose job
/// is reclaiming space should not go blind one level down.
///
/// Symlinks are neither followed nor reported: deletion is guarded by comparing
/// resolved paths, and walking through a link would find files that are not this
/// command's business. Depth is capped, because `-o` can point the download
/// directory at anything and this is a diagnostic, not a filesystem crawler.
pub(crate) fn partial_downloads(root: &Path) -> Vec<(String, PathBuf)> {
    const MAX_DEPTH: usize = 4;

    let downloads = root.join("downloads");
    if !downloads.is_dir() {
        return Vec::new();
    }

    let mut out: Vec<(String, PathBuf)> = Vec::new();
    let mut stack = vec![(downloads.clone(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            if kind.is_dir() {
                stack.push((path, depth + 1));
                continue;
            }
            if !kind.is_file() || !path.extension().is_some_and(|ext| ext == "part") {
                continue;
            }
            // The label is the path inside `downloads`, so two versions cannot
            // produce two identical-looking lines.
            let label = path
                .strip_prefix(&downloads)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            out.push((label, path));
        }
    }
    out.sort();
    out
}

/// True when `path` sits anywhere under `root`, comparing resolved paths.
///
/// The `.part` files live one directory deeper than they used to, so the flat
/// "direct child" guard would refuse to delete its own findings. Resolving both
/// sides keeps the property that matters: a symlink inside the download tree
/// which points at `$HOME` resolves outside the tree and is refused.
fn is_inside_tree(path: &Path, root: &Path) -> bool {
    match (
        path.parent().map(std::fs::canonicalize),
        std::fs::canonicalize(root),
    ) {
        (Some(Ok(parent)), Ok(root)) => parent.starts_with(&root),
        _ => false,
    }
}

/// Delete one partial download, refusing anything outside the download tree.
///
/// Empty version directories are pruned on the way up, so reclaiming the last
/// `.part` of a version does not leave an empty `downloads/11.8.0/` behind for
/// the next `gc` to walk.
/// Every file under `<root>/cache`, named relative to it.
///
/// The cache holds the three maps an install needs: the CUDA and cuDNN manifests, the TensorRT
/// index, and the wheel sizes learned from `HEAD`. Until 0.84.0 nothing reported it, so the one
/// directory nobody looks at was the one that grew without a number beside it.
///
/// Symlinks are skipped, and so is anything deeper than four levels: this walks a directory the
/// tool writes itself, and a link or a hand-made tree is not the tool's to delete.
pub(crate) fn cached_files(root: &Path) -> Vec<(String, PathBuf)> {
    const MAX_DEPTH: usize = 4;

    let cache = root.join("cache");
    if !cache.is_dir() {
        return Vec::new();
    }

    let mut out: Vec<(String, PathBuf)> = Vec::new();
    let mut stack = vec![(cache.clone(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            if kind.is_dir() {
                stack.push((path, depth + 1));
                continue;
            }
            let name = path
                .strip_prefix(&cache)
                .map(|relative| relative.display().to_string())
                .unwrap_or_else(|_| path.display().to_string());
            out.push((name, path));
        }
    }
    out.sort_by(|left, right| left.0.cmp(&right.0));
    out
}

/// Which kind a cached file belongs to, for the grouped report.
///
/// A file under a directory is grouped by that directory (`manifests`), because that is how the
/// cache is laid out and how a reader thinks about it. The tool's own per-major files carry their
/// kind in the name (`*.index.html`, `*.sizes.json`), and anything else falls back to its parent
/// directory rather than being guessed at.
pub(crate) fn cache_kind(name: &str) -> String {
    // Both separators: the name is a path built by `Path::display`, so on Windows it arrives as
    // `manifests\redistrib_12.6.3.json`. Splitting on `/` alone put every Windows manifest in
    // `other`, which the Windows job caught on the release that introduced this.
    let first = name.split(['/', '\\']).next().unwrap_or(name);
    if first != name {
        return first.to_string();
    }
    if name.ends_with(".index.html") {
        return "TensorRT indexes".to_string();
    }
    if name.ends_with(".sizes.json") {
        return "TensorRT wheel sizes".to_string();
    }
    "other".to_string()
}

fn remove_partial(path: &Path, downloads_root: &Path) -> Result<(), String> {
    if !is_inside_tree(path, downloads_root) {
        return Err(format!(
            "{} is not inside {}, refusing",
            path.display(),
            downloads_root.display()
        ));
    }
    std::fs::remove_file(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    if let Some(parent) = path.parent() {
        let mut dir = parent;
        while dir != downloads_root {
            if std::fs::remove_dir(dir).is_err() {
                break;
            }
            match dir.parent() {
                Some(next) => dir = next,
                None => break,
            }
        }
    }
    Ok(())
}

/// True when `path` sits directly inside `parent`, which is the only place `gc` deletes.
///
/// The registry never names an orphan, so nothing else checks these paths: this is the
/// guard that stops a symlink pointing at `$HOME` from being walked as if it were a
/// toolkit directory.
fn is_direct_child(path: &Path, parent: &Path) -> bool {
    match (path.parent(), std::fs::canonicalize(parent)) {
        (Some(actual), Ok(expected)) => std::fs::canonicalize(actual)
            .map(|actual| actual == expected)
            .unwrap_or(false),
        _ => false,
    }
}

/// Delete one reclaimable, holding the tree's install lock when it has one.
///
/// Returns `Err` with the reason instead of a silent skip, so the document can say what
/// happened rather than reporting a total that does not add up.
fn remove_reclaimable(path: &Path, is_dir: bool, guarded_parent: &Path) -> Result<(), String> {
    if !is_direct_child(path, guarded_parent) {
        return Err(format!(
            "{} is not directly inside {}, refusing",
            path.display(),
            guarded_parent.display()
        ));
    }
    let result = if is_dir {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    result.map_err(|e| format!("{}: {}", path.display(), e))
}

#[async_trait]
impl CommandHandler for GcHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        let root = crate::config::cudamgr_root()?;
        let versions = root.join("versions");

        let registry = VersionRegistry::load_or_create().await?;
        let registered: Vec<PathBuf> = registry
            .versions
            .iter()
            .map(|version| version.install_path.clone())
            .collect();

        let orphans = ListHandler::unregistered_toolkit_dirs(
            ListHandler::toolkit_dirs_on_disk(),
            &registered,
        );
        let partials = partial_downloads(&root);
        // The finished archives: `download` writes them, `install` reads them, and once
        // the tree says the install completed they are the largest reclaimable thing on
        // the machine. Since 0.64.0 `gc` can see them; before that it reported "nothing
        // to reclaim" with three gigabytes of them under `downloads/12.6.3/`.
        let trees: Vec<(String, PathBuf)> = registry
            .versions
            .iter()
            .map(|version| (version.version.clone(), version.install_path.clone()))
            .collect();
        let downloads_root = root.join("downloads");
        let archives = crate::install::archives::install_archives(
            &downloads_root,
            &trees,
            registry.active_version.as_deref(),
        );
        // The maps an install reads instead of the network. Kept for the same reason the
        // archives are, from the other side: without them an offline reinstall and an offline
        // preview cannot answer, and with them the directory is not invisible.
        let caches = cached_files(&root);

        // `--yes` is what removes. Anything else reports, including a bare `gc` on a
        // terminal: deleting gigabytes from a command whose whole input is "gc" would
        // be the least forgiving interface in this tool.
        let removing = self.args.yes && !self.args.dry_run;
        // Kept by default, and the reason is the downloader's own promise: a `.part` is
        // where a resume continues from, so deleting one throws away the gigabytes it
        // holds. Since 0.3.0 the transfer streams into that file and only renames on a
        // digest match, which makes a `.part` an asset rather than debris.
        let remove_partials = removing && self.args.include_partials;
        // Kept for the same reason a `.part` is, from the other direction: these bytes
        // are what makes a reinstall work without a network. Only `--include-archives`
        // takes them, and only from a tree that records a completed install.
        let remove_archives = removing && self.args.include_archives;
        // Kept unless asked: these bytes are what a reinstall reads instead of the network, and
        // what lets `install --dry-run` answer offline.
        let remove_caches = removing && self.args.include_caches;

        // What this command is not going to touch, and why. Collected before anything is
        // removed so the list is the machine as it was found, not after the run.
        let registered_trees: Vec<RegisteredTree> = registry
            .versions
            .iter()
            .map(|info| RegisteredTree {
                version: info.version.clone(),
                path: info.install_path.display().to_string(),
                bytes: tree_bytes(&info.install_path),
                remedy: format!("`cudamgr uninstall {}` removes it", info.version),
            })
            .collect();

        let mut orphan_items = Vec::new();
        let mut partial_items = Vec::new();
        let mut archive_items = Vec::new();
        let mut archive_kept = Vec::new();
        let mut cache_items = Vec::new();
        let mut caches_reclaimed: u64 = 0;
        let mut archives_reclaimed: u64 = 0;
        let mut skipped_in_use = Vec::new();
        let mut failed = Vec::new();
        let mut reclaimed: u64 = 0;

        for (version, path) in orphans {
            let bytes = tree_bytes(&path);
            // The lock is the only thing that separates "left behind by something that
            // died" from "an install is writing here right now": the registry entry is
            // written at the end, so both look unregistered.
            let lock = match crate::install::lock::InstallLock::try_acquire(&path) {
                Ok(lock) => lock,
                Err(error) => {
                    skipped_in_use.push(format!("{} ({})", version, error));
                    continue;
                }
            };
            if lock.is_none() {
                skipped_in_use.push(version.clone());
                continue;
            }
            if removing && remove_reclaimable(&path, true, &versions).is_err() {
                failed
                    .push(remove_reclaimable(&path, true, &versions).expect_err("reported above"));
                continue;
            }
            if removing {
                reclaimed += bytes;
            }
            orphan_items.push(Reclaimable {
                version,
                path: path.display().to_string(),
                bytes,
            });
        }

        for (name, path) in partials {
            let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            if remove_partials {
                if let Err(error) = remove_partial(&path, &root.join("downloads")) {
                    failed.push(error);
                    continue;
                }
                reclaimed += bytes;
            }
            partial_items.push(Reclaimable {
                version: name,
                path: path.display().to_string(),
                bytes,
            });
        }

        for set in &archives {
            if let Some(reason) = &set.kept {
                archive_kept.push(KeptArchive {
                    version: set.version.clone(),
                    bytes: set.bytes,
                    reason: reason.clone(),
                });
                continue;
            }
            if remove_archives {
                match crate::install::archives::remove_archives(set, &downloads_root) {
                    Ok(freed) => {
                        archives_reclaimed += freed;
                        reclaimed += freed;
                    }
                    Err(error) => {
                        failed.push(error);
                        continue;
                    }
                }
            }
            archive_items.push(Reclaimable {
                version: set.version.clone(),
                path: set.path.display().to_string(),
                bytes: set.bytes,
            });
        }

        for (name, path) in &caches {
            let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            if remove_caches {
                // Every path here came from walking `<root>/cache`, but the guard is the same one
                // `remove_partial` uses: a value that decides a delete is checked at the syscall
                // that uses it, not at the place that built it.
                if !is_inside_tree(path, &root.join("cache")) {
                    failed.push(format!(
                        "{} is not inside the cache, refusing",
                        path.display()
                    ));
                    continue;
                }
                if let Err(error) = std::fs::remove_file(path) {
                    failed.push(format!("{}: {}", path.display(), error));
                    continue;
                }
                caches_reclaimed += bytes;
                reclaimed += bytes;
            }
            cache_items.push(Reclaimable {
                version: name.clone(),
                path: path.display().to_string(),
                bytes,
            });
        }

        // Grouped for the reader, per file for the script: one machine, two renderings of the
        // same walk, and the totals are summed from the same numbers.
        let mut kinds: std::collections::BTreeMap<String, (usize, u64)> =
            std::collections::BTreeMap::new();
        for item in &cache_items {
            let entry = kinds.entry(cache_kind(&item.version)).or_insert((0, 0));
            entry.0 += 1;
            entry.1 += item.bytes;
        }
        let cache_groups: Vec<CacheGroup> = kinds
            .into_iter()
            .map(|(kind, (files, bytes))| CacheGroup { kind, files, bytes })
            .collect();

        let total_bytes = orphan_items.iter().map(|item| item.bytes).sum::<u64>()
            + partial_items.iter().map(|item| item.bytes).sum::<u64>()
            + archive_items.iter().map(|item| item.bytes).sum::<u64>()
            + cache_items.iter().map(|item| item.bytes).sum::<u64>();

        if crate::cli::json::enabled() {
            #[derive(serde::Serialize)]
            struct GcData {
                dry_run: bool,
                removed: bool,
                orphans: Vec<Reclaimable>,
                partials: Vec<Reclaimable>,
                /// Whether the partial downloads were left in place. They are, unless
                /// `--include-partials` was passed, because the downloader resumes from
                /// them and a `.part` can be most of a three gigabyte transfer.
                partials_kept: bool,
                /// The finished archives of an install this machine completed. They are
                /// kept unless `--include-archives` was passed.
                archives: Vec<Reclaimable>,
                /// Archive directories that stay, each with the reason the tree gives.
                archives_kept: Vec<KeptArchive>,
                /// The cached manifests, indexes and sizes. They are kept unless
                /// `--include-caches` was passed, because a reinstall and an offline preview
                /// read them instead of the network.
                caches: Vec<Reclaimable>,
                /// The same files, counted by kind, which is the form a reader wants when a
                /// machine has fetched a manifest for every release it ever tried.
                cache_groups: Vec<CacheGroup>,
                caches_kept: bool,
                caches_reclaimed_bytes: u64,
                /// Trees the registry owns. They are never removed by this command, and
                /// naming them is how a reader finds the space this run will not free.
                registered: Vec<RegisteredTree>,
                archives_reclaimed_bytes: u64,
                skipped_in_use: Vec<String>,
                reclaimed_bytes: u64,
                reclaimed_human: String,
                failed: Vec<String>,
            }

            crate::cli::json::emit(
                "gc",
                GcData {
                    dry_run: !removing,
                    removed: removing,
                    orphans: orphan_items,
                    partials: partial_items,
                    partials_kept: !remove_partials,
                    archives: archive_items,
                    archives_kept: archive_kept,
                    archives_reclaimed_bytes: archives_reclaimed,
                    caches: cache_items,
                    cache_groups,
                    caches_kept: !remove_caches,
                    caches_reclaimed_bytes: caches_reclaimed,
                    registered: registered_trees,
                    skipped_in_use,
                    reclaimed_bytes: reclaimed,
                    reclaimed_human: crate::install::downloader::format_bytes(reclaimed),
                    failed,
                },
            )?;
            return Ok(());
        }

        OutputFormatter::section("Reclaimable");
        for item in &orphan_items {
            OutputFormatter::indent(
                1,
                &format!(
                    "{}  {}  (unregistered tree, {})",
                    item.version,
                    item.path,
                    crate::install::downloader::format_bytes(item.bytes)
                ),
            );
        }
        for item in &partial_items {
            // `version` is the path inside `downloads` for these, so printing
            // `path` as well would say the same thing twice on one line.
            // The tail says what the bytes are for: a `.part` is where a resume
            // continues, so this line is an offer rather than a bill.
            let tail = if remove_partials {
                "removed with --include-partials"
            } else {
                "kept: a later download resumes from it"
            };
            OutputFormatter::indent(
                1,
                &format!(
                    "{}  (partial download, {}, {})",
                    item.version,
                    crate::install::downloader::format_bytes(item.bytes),
                    tail
                ),
            );
        }
        for set in &archive_kept {
            OutputFormatter::indent(
                1,
                &format!(
                    "{}  (install archives, {}, kept: {})",
                    set.version,
                    crate::install::downloader::format_bytes(set.bytes),
                    set.reason
                ),
            );
        }
        for item in &archive_items {
            let tail = if remove_archives {
                "removed with --include-archives"
            } else {
                "kept: a reinstall reads these instead of the network"
            };
            OutputFormatter::indent(
                1,
                &format!(
                    "{}  {}  (install archives, {}, {})",
                    item.version,
                    item.path,
                    crate::install::downloader::format_bytes(item.bytes),
                    tail
                ),
            );
        }
        for group in &cache_groups {
            let tail = if remove_caches {
                "removed with --include-caches"
            } else {
                "kept: a reinstall and an offline preview read it"
            };
            let count = if group.files == 1 {
                "1 file".to_string()
            } else {
                format!("{} files", group.files)
            };
            OutputFormatter::indent(
                1,
                &format!(
                    "{}  ({}, {}, {})",
                    group.kind,
                    count,
                    crate::install::downloader::format_bytes(group.bytes),
                    tail
                ),
            );
        }
        if orphan_items.is_empty()
            && partial_items.is_empty()
            && archive_items.is_empty()
            && archive_kept.is_empty()
            && cache_items.is_empty()
        {
            OutputFormatter::indent(1, "nothing to reclaim");
        } else {
            OutputFormatter::indent(
                1,
                &format!(
                    "{} in total{}",
                    crate::install::downloader::format_bytes(total_bytes),
                    if removing {
                        format!(
                            ", {} reclaimed",
                            crate::install::downloader::format_bytes(reclaimed)
                        )
                    } else {
                        String::new()
                    }
                ),
            );
        }
        for skipped in &skipped_in_use {
            OutputFormatter::warning(&format!(
                "{} is being written by another cudamgr, left alone",
                skipped
            ));
        }
        for error in &failed {
            OutputFormatter::warning(&format!("could not remove {}", error));
        }
        let anything =
            !orphan_items.is_empty() || !partial_items.is_empty() || !archive_items.is_empty();
        if !removing && anything {
            // The hint names every extra flag the run would need, because a report that
            // says "add --yes" and then keeps two thirds of the bytes is the report that
            // taught 0.62.0 and 0.64.0 not to trust the footer.
            let mut hint = String::from("nothing was removed; add --yes to remove these");
            if !partial_items.is_empty() || !archive_items.is_empty() {
                hint = String::from(
                    "nothing was removed; --yes removes the unregistered trees and leaves \
                     the partial downloads and install archives, which are what a resume \
                     and a reinstall read",
                );
                if !partial_items.is_empty() {
                    hint.push_str(". Add --include-partials to delete the partial downloads");
                }
                if !archive_items.is_empty() {
                    hint.push_str(", and --include-archives to delete the install archives");
                }
                if !cache_items.is_empty() {
                    hint.push_str(
                        ", and --include-caches to delete the cached manifests and indexes",
                    );
                }
            }
            OutputFormatter::indent(1, &hint);
        }
        if removing && !remove_partials && !partial_items.is_empty() {
            OutputFormatter::info(
                "Partial downloads were kept on purpose: each one is where a resume \
                 continues. `--yes --include-partials` deletes them.",
            );
        }
        if removing && !remove_archives && !archive_items.is_empty() {
            OutputFormatter::info(
                "Install archives were kept on purpose: each one is what a reinstall \
                 reads instead of the network. `--yes --include-archives` deletes them.",
            );
        }
        if !registered_trees.is_empty() {
            // Not a warning: these trees are exactly what the tool is for. They are the
            // other half of a disk question, and the remedy is a command, not a flag.
            OutputFormatter::section("Registered toolkits (not touched)");
            for tree in &registered_trees {
                OutputFormatter::indent(
                    1,
                    &format!(
                        "{}  {}  ({}, {})",
                        tree.version,
                        tree.path,
                        crate::install::downloader::format_bytes(tree.bytes),
                        tree.remedy
                    ),
                );
            }
        }
        Ok(())
    }
}

#[derive(clap::Args)]
pub struct AdoptArgs {
    /// Version to register, or a unique prefix like 12.6
    pub version: String,
}

pub struct AdoptHandler {
    args: AdoptArgs,
}

impl AdoptHandler {
    pub fn new(args: AdoptArgs) -> Self {
        Self { args }
    }
}

/// A version directory name: digits and dots, and nothing else.
///
/// The registry loader applies this rule to entries it reads, so `adopt` applies it to
/// names it is about to write. A directory called `backup` under `versions/` is not a CUDA
/// version, and registering it would put a nonsense row in front of every other command.
fn version_shaped(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_digit() || c == '.')
        && name.chars().any(|c| c.is_ascii_digit())
        && !name.starts_with('.')
        && !name.ends_with('.')
}

/// The unregistered tree the user meant, by exact name or unique prefix.
///
/// Prefixes matter because the version NVIDIA publishes and the version in a path are not
/// always the same length: a user reads `12.6` off a page, and the tree is `12.6.3`.
fn pick_unregistered<'a>(
    candidates: &'a [(String, PathBuf)],
    requested: &str,
) -> Result<&'a (String, PathBuf), String> {
    if let Some(exact) = candidates.iter().find(|(name, _)| name == requested) {
        return Ok(exact);
    }
    let prefix = format!("{requested}.");
    let matches: Vec<&(String, PathBuf)> = candidates
        .iter()
        .filter(|(name, _)| name.starts_with(&prefix))
        .collect();
    match matches.len() {
        0 => Err(format!(
            "No unregistered tree matches CUDA {requested}. Run 'cudamgr gc' to list what is unclaimed, or 'cudamgr list' to see what is installed."
        )),
        1 => Ok(matches[0]),
        _ => {
            let options: Vec<&str> = matches.iter().map(|(name, _)| name.as_str()).collect();
            Err(format!(
                "CUDA {requested} matches several unregistered trees: {}. Name one exactly.",
                options.join(", ")
            ))
        }
    }
}

#[async_trait]
impl CommandHandler for AdoptHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        let mut registry = VersionRegistry::load_or_create().await?;
        let registered: Vec<PathBuf> = registry
            .versions
            .iter()
            .map(|version| version.install_path.clone())
            .collect();
        let unregistered = ListHandler::unregistered_toolkit_dirs(
            ListHandler::toolkit_dirs_on_disk(),
            &registered,
        );

        // Already registered is not an error worth a stack of advice: there is nothing to
        // do, and saying so is cheaper than a puzzle.
        if registered.iter().any(|path| {
            path.file_name()
                .is_some_and(|name| name == self.args.version.as_str())
        }) {
            return Err(CudaMgrError::Cli(format!(
                "CUDA {} is already registered. Run 'cudamgr list' to see it.",
                self.args.version
            )));
        }

        let (version, path) = pick_unregistered(&unregistered, &self.args.version)
            .map_err(CudaMgrError::Cli)?
            .clone();
        if !version_shaped(&version) {
            return Err(CudaMgrError::Cli(format!(
                "{} is not a CUDA version directory name, so it is not adopted. A version is digits and dots.",
                path.display()
            )));
        }

        // In use: an install is writing this tree, and the registry entry is written at the
        // end of that install anyway.
        if crate::install::lock::InstallLock::try_acquire(&path)?.is_none() {
            return Err(CudaMgrError::Cli(format!(
                "Another cudamgr is writing {}, so it is left alone until that finishes.",
                path.display()
            )));
        }

        // Prove what it is before claiming it. Adoption that trusts a directory name would
        // put a broken or mislabelled tree in front of `use`, `env` and every build after
        // that. This runs the same checks as `cudamgr verify`, without the optional compile.
        // No target architecture here: adopting a tree for another machine is
        // supported, and this command answers "is the tree intact", not "can this
        // host's card be built for".
        let report = crate::install::verify::verify_tree(
            &version,
            &path,
            false,
            &crate::install::verify::CompileTarget::NoCard,
        );
        if !report.ok() {
            let failures: Vec<String> = report
                .checks
                .iter()
                .filter(|check| check.required && !check.ok)
                .map(|check| format!("{}: {}", check.name, check.detail))
                .collect();
            return Err(CudaMgrError::Cli(format!(
                "{} does not look like a working CUDA {} toolkit, so it is not adopted: {}. Reinstall it with 'cudamgr install {} --force'.",
                path.display(),
                version,
                failures.join("; "),
                version
            )));
        }

        let size_bytes = tree_bytes(&path);
        let info = VersionInfo {
            version: version.clone(),
            install_path: path.clone(),
            is_active: false,
            install_date: Timestamp::now(),
            size_bytes,
        };
        registry
            .update(move |registry| {
                registry.add_version(info);
                Ok(())
            })
            .await?;

        if crate::cli::json::enabled() {
            #[derive(serde::Serialize)]
            struct AdoptData {
                version: String,
                path: String,
                size_bytes: u64,
                size_human: String,
                checks: Vec<String>,
            }
            crate::cli::json::emit(
                "adopt",
                AdoptData {
                    version,
                    path: path.display().to_string(),
                    size_bytes,
                    size_human: crate::install::downloader::format_bytes(size_bytes),
                    checks: report
                        .checks
                        .iter()
                        .filter(|check| check.required)
                        .map(|check| format!("{}: {}", check.name, check.detail))
                        .collect(),
                },
            )?;
            return Ok(());
        }

        OutputFormatter::success(&format!(
            "Adopted CUDA {} at {} ({})",
            version,
            path.display(),
            crate::install::downloader::format_bytes(size_bytes)
        ));
        for check in report.checks.iter().filter(|check| check.required) {
            OutputFormatter::indent(1, &format!("{}: {}", check.name, check.detail));
        }
        OutputFormatter::indent(1, "Nothing was downloaded and nothing in the tree changed.");
        Ok(())
    }
}

/// Trait for command handlers that can be executed
#[async_trait]
pub trait CommandHandler {
    async fn execute(&self) -> CudaMgrResult<()>;
    fn validate(&self) -> CudaMgrResult<()> {
        Ok(())
    }
}

/// Router for dispatching commands to their handlers
pub struct CommandRouter;

impl CommandRouter {
    pub async fn route(command: Command) -> CudaMgrResult<()> {
        // Validate command before execution
        command.validate()?;

        // Route to appropriate handler
        match command {
            Command::Doctor(args) => DoctorHandler::new(args).execute().await,
            Command::Install(args) => InstallHandler::new(args).execute().await,
            Command::Cudnn(args) => CudnnHandler::new(args).execute().await,
            Command::Tensorrt(args) => TensorrtHandler::new(args).execute().await,
            Command::Use(args) => UseHandler::new(args).execute().await,
            Command::List(args) => ListHandler::new(args).execute().await,
            Command::Download(args) => DownloadHandler::new(args).execute().await,
            Command::Uninstall(args) => UninstallHandler::new(args).execute().await,
            Command::Verify(args) => VerifyHandler::new(args).execute().await,
            Command::Update(args) => UpdateHandler::new(args).execute().await,
            Command::Env(args) => EnvHandler::new(args).execute().await,
            Command::Current(args) => CurrentHandler::new(args).execute().await,
            Command::Pin(args) => PinHandler::new(args).execute().await,
            Command::Init(args) => InitHandler::new(args).execute().await,
            Command::Completions(args) => CompletionsHandler::new(args).execute().await,
            Command::Logs(args) => LogsHandler::new(args).execute().await,
            Command::Gc(args) => GcHandler::new(args).execute().await,
            Command::Adopt(args) => AdoptHandler::new(args).execute().await,
            Command::Bugreport(args) => BugreportHandler::new(args).execute().await,
            Command::Explain(args) => ExplainHandler::new(args).execute().await,
        }
    }
}

impl Command {
    pub async fn execute(self) -> CudaMgrResult<()> {
        CommandRouter::route(self).await
    }

    /// The stable name used in `--json` output and in the help text. Kept
    /// separate from the clap definition so a rename cannot silently change the
    /// machine contract that `docs/kb/json-schema.md` documents.
    pub fn name(&self) -> &'static str {
        match self {
            Command::Doctor(_) => "doctor",
            Command::Install(_) => "install",
            Command::Cudnn(_) => "cudnn",
            Command::Tensorrt(_) => "tensorrt",
            Command::Use(_) => "use",
            Command::List(_) => "list",
            Command::Download(_) => "download",
            Command::Uninstall(_) => "uninstall",
            Command::Verify(_) => "verify",
            Command::Update(_) => "update",
            Command::Env(_) => "env",
            Command::Current(_) => "current",
            Command::Pin(_) => "pin",
            Command::Init(_) => "init",
            Command::Completions(_) => "completions",
            Command::Logs(_) => "logs",
            Command::Gc(_) => "gc",
            Command::Adopt(_) => "adopt",
            Command::Bugreport(_) => "bugreport",
            Command::Explain(_) => "explain",
        }
    }

    pub fn validate(&self) -> CudaMgrResult<()> {
        match self {
            Command::Doctor(args) => args.validate(),
            Command::Install(args) => args.validate(),
            Command::Cudnn(args) => args.validate(),
            Command::Tensorrt(args) => args.validate(),
            Command::Use(args) => args.validate(),
            Command::List(args) => args.validate(),
            Command::Download(args) => args.validate(),
            Command::Uninstall(args) => args.validate(),
            Command::Verify(args) => args.validate(),
            // `--check` and `--yes` are independent: asking to look and confirming a
            // replacement can be the same invocation, and there is nothing to reject.
            // `--version` is validated, because it becomes a URL path.
            Command::Update(args) => args.validate(),
            Command::Env(args) => args.validate(),
            Command::Current(args) => args.validate(),
            Command::Pin(args) => args.validate(),
            Command::Init(args) => args.validate(),
            Command::Completions(args) => args.validate(),
            Command::Logs(args) => args.validate(),
            Command::Gc(_) => Ok(()),
            Command::Adopt(args) => {
                if args.version.trim().is_empty() {
                    return Err(CudaMgrError::Cli("Version cannot be empty".to_string()));
                }
                Ok(())
            }
            Command::Bugreport(_) => Ok(()),
            Command::Explain(_) => Ok(()),
        }
    }
}

// Command Handlers
pub struct DoctorHandler {
    args: DoctorArgs,
}

/// The name the toolkit's compiler has on this platform.
fn nvcc_name() -> &'static str {
    if cfg!(windows) {
        "nvcc.exe"
    } else {
        "nvcc"
    }
}

impl DoctorHandler {
    pub fn new(args: DoctorArgs) -> Self {
        Self { args }
    }
}

#[async_trait]
impl CommandHandler for DoctorHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        use crate::system::compatibility::CompatibilityRegistry;
        use crate::system::SystemReportGenerator;

        tracing::info!("Running system doctor with verbose: {}", self.args.verbose);

        // Update compatibility registry if requested
        if self.args.update_registry {
            OutputFormatter::info("Updating compatibility registry from remote...");
            let mut registry = CompatibilityRegistry::new();
            match registry.update_from_remote().await {
                Ok(true) => {
                    OutputFormatter::success("Registry updated successfully");
                }
                Ok(false) => {
                    OutputFormatter::info("Registry is already up to date");
                }
                Err(e) => {
                    OutputFormatter::warning(&format!(
                        "Failed to update registry (using cached/built-in): {}",
                        e
                    ));
                }
            }
        }

        OutputFormatter::info("Running comprehensive system compatibility check...");

        // Generate comprehensive system report
        let mut report = SystemReportGenerator::generate_report().await?;

        // The report generator knows about GPUs and drivers; it does not know
        // which version this user selected. `doctor` is where "my nvcc is the
        // wrong one" gets diagnosed, so the selection is attached here.
        // A registry that cannot resolve is not fatal: `doctor` gets run when
        // things are broken, so it must still report.
        let selected = resolve_active_version(None).await.ok().flatten();
        // Needed by one question below: whether another *installed* toolkit knows the
        // card. A registry that cannot be read costs a suggestion, nothing more.
        let installed = VersionRegistry::load_or_create().await.ok();
        report.path_shadow = Some(match &selected {
            Some(resolved) => crate::system::path_shadow::inspect(
                Some(&resolved.info.install_path.join("bin")),
                Some(&resolved.info.version),
            ),
            None => crate::system::path_shadow::inspect(None, None),
        });
        // Can the selected toolkit build for the card at all? The card comes from the
        // driver that was just read, and the list from the toolkit's own nvcc, so the
        // answer costs one process and arrives without a compiler.
        let card = report
            .system_info
            .gpu
            .as_ref()
            .and_then(|gpu| gpu.compute_capability);
        // Most NVIDIA users on Linux have a toolkit cudamgr did not install: `apt`, an
        // NVIDIA runfile, or a distro package under `/opt/cuda`. The card question applies
        // to those machines too, and until 0.44.0 the answer was a dropped line because
        // the registry was empty.
        let theirs = Self::system_card_support(card, &report.cuda_detection);
        report.toolkit_arch = match selected.as_ref() {
            Some(resolved) => Self::selected_card_support(resolved, card, installed.as_ref()),
            // Nothing selected is a state `doctor` is run in, usually right after an
            // install. The card is here and a working toolkit may be here too, so the
            // question is answerable even though nothing is in use.
            None => {
                Self::installed_card_support(card, installed.as_ref()).or_else(|| theirs.clone())
            }
        };

        // A `CUDA_HOME` that points at nothing is discovered by a failing build in some
        // other repository, weeks later. `doctor` has the variable and the selection in
        // one hand, so it can say it here and name the tree to point at instead.
        if let Some(warning) = Self::cuda_home_warning(selected.as_ref(), installed.as_ref()) {
            report.warnings.push(warning);
        }

        // The runtime half. Same selection, a different variable, and a failure
        // that surfaces in a program that compiled without complaint.
        report.lib_shadow = crate::system::lib_shadow::inspect(
            selected
                .as_ref()
                .map(|resolved| resolved.info.install_path.as_path()),
            selected
                .as_ref()
                .map(|resolved| resolved.info.version.as_str()),
        );

        // "Compatible" is a claim about the machine; the selection is the claim
        // about what will actually be used. A machine that can run CUDA and a
        // selection that points at nothing is not a clean bill of health, and
        // `doctor` used to print one.
        let selection_state = report.path_shadow.as_ref().map(|shadow| shadow.state());
        report.compatibility_status =
            status_accounting_for_selection(report.compatibility_status, selection_state);

        // Fill the disk facts before anything is printed. Both halves need the registry,
        // which the report generator does not read: a toolkit cudamgr installed lives in
        // the state root and never appears in the detection scan.
        {
            let trees: Vec<(String, PathBuf)> = installed
                .as_ref()
                .map(|registry| {
                    registry
                        .versions
                        .iter()
                        .map(|info| (info.version.clone(), info.install_path.clone()))
                        .collect()
                })
                .unwrap_or_default();
            let mut toolkits: Vec<crate::system::report::ToolkitDiskUse> = Vec::new();
            for installation in &report.cuda_detection.installations {
                let bytes = if installation.size_bytes > 0 {
                    installation.size_bytes
                } else {
                    tree_bytes(&installation.install_path)
                };
                let (card_supported, newest, card_name) = Self::toolkit_card_verdict(
                    card,
                    &installation.version,
                    &installation.toolkit_path.join(nvcc_name()),
                );
                toolkits.push(crate::system::report::ToolkitDiskUse {
                    version: installation.version.clone(),
                    path: installation.install_path.clone(),
                    bytes,
                    card_supported,
                    newest,
                    card: card_name,
                });
            }
            for (version, path) in &trees {
                let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
                let already_listed = toolkits.iter().any(|known| {
                    std::fs::canonicalize(&known.path).unwrap_or_else(|_| known.path.clone())
                        == resolved
                });
                if already_listed {
                    continue;
                }
                let (card_supported, newest, card_name) =
                    Self::toolkit_card_verdict(card, version, &path.join("bin").join(nvcc_name()));
                toolkits.push(crate::system::report::ToolkitDiskUse {
                    version: version.clone(),
                    path: path.clone(),
                    bytes: tree_bytes(path),
                    card_supported,
                    newest,
                    card: card_name,
                });
            }
            report.toolkits = toolkits;
            // One walk for both numbers: the reclaimable archives, and the one set that is
            // kept because it belongs to the toolkit in use. Summing them from the same
            // `install_archives` is what stops `doctor` and `gc` from disagreeing, and the
            // kept pair is what stops the total from looking like a file that was missed.
            let archive_sets = crate::config::cudamgr_root()
                .map(|root| {
                    crate::install::archives::install_archives(
                        &root.join("downloads"),
                        &trees,
                        installed.as_ref().and_then(|r| r.active_version.as_deref()),
                    )
                })
                .unwrap_or_default();
            report.reclaimable_archives_bytes = archive_sets
                .iter()
                .filter(|set| set.is_reclaimable())
                .map(|set| set.bytes)
                .sum();
            // Only the rule this release added, not every kept set: a tree with no
            // completed install keeps its archives for a different reason, and `gc` already
            // says that one in its own line.
            if let Some(selected) = installed.as_ref().and_then(|r| r.active_version.as_deref()) {
                let completed = installed
                    .as_ref()
                    .and_then(|registry| {
                        registry
                            .versions
                            .iter()
                            .find(|info| info.version == selected)
                    })
                    .is_some_and(|info| {
                        crate::install::marker::ToolkitMarker::read(&info.install_path).is_some()
                    });
                if completed {
                    if let Some(set) = archive_sets
                        .iter()
                        .find(|set| set.version == selected && !set.is_reclaimable())
                    {
                        report.kept_archive_version = Some(set.version.clone());
                        report.kept_archive_bytes = set.bytes;
                    }
                }
            }
            // The other list `gc` reports, summed the same way it sums it, so the two
            // commands cannot print different totals for the same machine.
            report.partial_downloads_bytes = crate::config::cudamgr_root()
                .map(|root| {
                    partial_downloads(&root)
                        .iter()
                        .map(|(_, path)| std::fs::metadata(path).map(|m| m.len()).unwrap_or(0))
                        .sum()
                })
                .unwrap_or(0);
            // The third kind of reclaimable byte, from the walk `gc` uses: the same files, the
            // same sizes, so the two commands cannot print different totals for one machine.
            report.cache_bytes = crate::config::cudamgr_root()
                .map(|root| {
                    cached_files(&root)
                        .iter()
                        .map(|(_, path)| std::fs::metadata(path).map(|m| m.len()).unwrap_or(0))
                        .sum()
                })
                .unwrap_or(0);
        }

        // Display the report
        if crate::cli::json::enabled() {
            // `SystemReport` is already `Serialize` for the cache on disk, so the
            // machine output is the same data the text view is built from. No
            // parallel DTO to drift out of sync.
            crate::cli::json::emit("doctor", &report)?;
        } else if self.args.verbose {
            // In verbose mode, show the full report
            println!("{}", report);
        } else {
            // In normal mode, show a summary
            Self::display_summary(&report);
        }

        // Return success/failure based on compatibility status
        match report.compatibility_status {
            crate::system::CompatibilityStatus::Compatible => {
                OutputFormatter::success("System is compatible with CUDA installation");
                Ok(())
            }
            crate::system::CompatibilityStatus::CompatibleWithWarnings => {
                OutputFormatter::warning("System is compatible but has warnings");
                Ok(())
            }
            crate::system::CompatibilityStatus::Incompatible => {
                OutputFormatter::error("System is not compatible with CUDA installation");
                Err(CudaMgrError::System(
                    crate::error::SystemError::Incompatible(
                        "System compatibility check failed".to_string(),
                    ),
                ))
            }
            crate::system::CompatibilityStatus::PrerequisitesMissing => {
                OutputFormatter::warning(
                    "System is compatible but requires setup (Admin/Compiler)",
                );
                Ok(())
            }
            crate::system::CompatibilityStatus::Unknown => {
                OutputFormatter::warning("System compatibility could not be determined");
                Ok(())
            }
        }
    }
}

impl DoctorHandler {
    /// The newest installed toolkit whose `nvcc` lists the card.
    ///
    /// Newest first, and it stops at the first answer: reading every list on a machine
    /// with eight toolkits would cost eight processes to answer one question.
    fn newest_supported(installed: &VersionRegistry, card: (u32, u32)) -> Option<String> {
        let mut versions: Vec<_> = installed.versions.iter().collect();
        versions.sort_by_key(|info| std::cmp::Reverse(version_key(&info.version)));
        for info in versions {
            let candidate = crate::system::toolkit_arch::CardSupport::inspect(
                &info.version,
                &info.install_path.join("bin").join(nvcc_name()),
                Some(card),
            );
            if candidate.and_then(|c| c.card_supported) == Some(true) {
                return Some(info.version.clone());
            }
        }
        None
    }

    /// The answer for the selected toolkit, with a fix attached when it cannot do the job.
    fn selected_card_support(
        resolved: &ResolvedVersion,
        card: Option<(u32, u32)>,
        installed: Option<&VersionRegistry>,
    ) -> Option<crate::system::toolkit_arch::CardSupport> {
        let mut support = crate::system::toolkit_arch::CardSupport::inspect(
            &resolved.info.version,
            &resolved.info.install_path.join("bin").join(nvcc_name()),
            card,
        )?;
        if support.card_supported == Some(false) {
            if let (Some(capability), Some(installed)) = (card, installed) {
                support.suggestion = Self::newest_supported(installed, capability)
                    .filter(|version| version != &support.toolkit);
            }
        }
        Some(support)
    }

    /// The line a machine gets when `CUDA_HOME` points somewhere that is not a toolkit.
    ///
    /// CMake, PyTorch's build and most `Makefile`s read this variable before they look at
    /// `PATH`, so a stale value (a toolkit that was uninstalled, or a path one directory
    /// too deep, since the root holds `bin/nvcc` rather than being `lib64`) fails a build in
    /// another repository. Nothing about that failure mentions the variable.
    ///
    /// Absent when the variable is unset, empty, or points at a tree with `bin/nvcc` in it,
    /// because then there is nothing to say.
    fn cuda_home_warning(
        selected: Option<&ResolvedVersion>,
        installed: Option<&VersionRegistry>,
    ) -> Option<String> {
        let value = std::env::var_os("CUDA_HOME")?;
        if value.is_empty() {
            return None;
        }
        let root = std::path::PathBuf::from(&value);
        if root.join("bin").join(nvcc_name()).is_file() {
            return None;
        }
        // A tree to point at, in order of how good it is: the selection, because that is
        // what this shell is meant to use, then the newest toolkit on disk, which is what a
        // machine with a stale variable usually still has. Only a machine with nothing
        // installed gets the general answer.
        let tree = selected
            .map(|resolved| resolved.info.install_path.clone())
            .or_else(|| {
                let mut versions: Vec<_> = installed?.versions.iter().collect();
                versions.sort_by_key(|info| std::cmp::Reverse(version_key(&info.version)));
                versions.first().map(|info| info.install_path.clone())
            });
        let fix = match tree {
            Some(path) => format!(
                "A tree this variable could hold is {}, and `cudamgr env` exports the \
                 right value.",
                path.display()
            ),
            None => "Select a toolkit with `cudamgr use <version>`, and `cudamgr env` exports \
                     the right value."
                .to_string(),
        };
        Some(format!(
            "CUDA_HOME is set to {}, which has no bin/{}. CMake and most build systems read \
             it before PATH, so a build that trusts it fails to find the compiler and never \
             mentions this variable. {fix}",
            root.display(),
            nvcc_name()
        ))
    }

    /// The card answer for a toolkit cudamgr did not install, which is what most machines
    /// with CUDA on them actually have.
    ///
    /// `/opt/cuda` after an `apt` install, or the tree an NVIDIA runfile wrote, is a real
    /// toolkit with a real `nvcc --list-gpu-arch`, and the question "can it build for this
    /// card" is exactly as answerable as it is for a tree cudamgr downloaded. The answer is
    /// marked `managed: false` because `cudamgr use` cannot select it: reporting it as a
    /// candidate the reader can switch to would send them to a command that refuses.
    /// The card verdict for one toolkit in the list, so every row can carry its own.
    ///
    /// `verify --all` says it checks every toolkit, and `doctor` listed every toolkit while
    /// answering the card question for one of them. The answer costs one `nvcc` run per
    /// tree, the same process the single answer already pays for, and nothing at all is
    /// asked when no card was read: a verdict about an unread card would be a guess.
    fn toolkit_card_verdict(
        card: Option<(u32, u32)>,
        version: &str,
        nvcc: &std::path::Path,
    ) -> (Option<bool>, Option<String>, Option<String>) {
        let Some(card) = card else {
            return (None, None, None);
        };
        match crate::system::toolkit_arch::CardSupport::inspect(version, nvcc, Some(card)) {
            Some(support) => (support.card_supported, Some(support.newest), support.card),
            // A tree whose `nvcc` is gone says nothing here rather than claiming the worst.
            None => (None, None, None),
        }
    }

    fn system_card_support(
        card: Option<(u32, u32)>,
        detection: &crate::system::cuda::CudaDetectionResult,
    ) -> Option<crate::system::toolkit_arch::CardSupport> {
        // The toolkit a shell would find comes first, because that is the one the answer is
        // about: `nvcc` on PATH is what a build invokes. Its path is resolved here rather
        // than read from the report, because the report asks `which` and a host without
        // `which` on PATH (`PATH=/opt/cuda/bin`, which is a normal container image) would
        // otherwise have a version and no file to ask.
        let mut ordered: Vec<(String, std::path::PathBuf)> = Vec::new();
        if let Some(system) = &detection.system_cuda {
            let nvcc = system
                .nvcc_path
                .clone()
                .or_else(|| crate::system::executable::resolve("nvcc"));
            if let (Some(version), Some(nvcc)) = (&system.nvcc_version, nvcc) {
                ordered.push((version.clone(), nvcc));
            }
        }
        // Then every tree the machine already had, newest first. `toolkit_path` is the
        // directory that holds `bin` and `nvcc` inside it is the compiler.
        let mut installations: Vec<(String, std::path::PathBuf)> = detection
            .installations
            .iter()
            .map(|installation| {
                (
                    installation.version.clone(),
                    installation.toolkit_path.join(nvcc_name()),
                )
            })
            .collect();
        installations.sort_by_key(|(version, _)| std::cmp::Reverse(version_key(version)));
        ordered.extend(installations);

        // One process per candidate, and the first that answers wins. A toolkit whose
        // `nvcc` is gone is skipped rather than reported as a version with no list.
        for (version, nvcc) in ordered {
            if let Some(mut support) =
                crate::system::toolkit_arch::CardSupport::inspect(&version, &nvcc, card)
            {
                support.selected = false;
                support.managed = false;
                support.suggestion = None;
                return Some(support);
            }
        }
        None
    }

    /// The answer when nothing is selected: the best installed candidate, and the command
    /// that would select it.
    fn installed_card_support(
        card: Option<(u32, u32)>,
        installed: Option<&VersionRegistry>,
    ) -> Option<crate::system::toolkit_arch::CardSupport> {
        let (capability, installed) = (card?, installed?);
        let mut versions: Vec<_> = installed.versions.iter().collect();
        versions.sort_by_key(|info| std::cmp::Reverse(version_key(&info.version)));

        // The newest one that can build for the card is the useful answer, because it is
        // the one worth selecting.
        let candidate = versions.iter().find_map(|info| {
            let support = crate::system::toolkit_arch::CardSupport::inspect(
                &info.version,
                &info.install_path.join("bin").join(nvcc_name()),
                Some(capability),
            )?;
            (support.card_supported == Some(true)).then_some(support)
        });
        match candidate {
            Some(mut support) => {
                support.selected = false;
                support.suggestion = Some(support.toolkit.clone());
                Some(support)
            }
            // Nothing installed can build for this card, so say that about the newest
            // toolkit there is: an empty line would leave the reader without the reason.
            None => {
                let newest = versions.first()?;
                let mut support = crate::system::toolkit_arch::CardSupport::inspect(
                    &newest.version,
                    &newest.install_path.join("bin").join(nvcc_name()),
                    Some(capability),
                )?;
                support.selected = false;
                Some(support)
            }
        }
    }

    /// Display a summary of the system report
    fn display_summary(report: &crate::system::SystemReport) {
        println!("=== CUDA System Compatibility Summary ===\n");

        // Overall status
        println!("Status: {}\n", report.compatibility_status);

        // Key system info
        println!("System Information:");
        let distro_version = report.system_info.distro.version.trim();
        if distro_version.is_empty() {
            println!("  OS: {}", report.system_info.distro.name.trim());
        } else {
            println!(
                "  OS: {} {}",
                report.system_info.distro.name.trim(),
                distro_version
            );
        }

        if let Some(gpu) = &report.system_info.gpu {
            if let Some((major, minor)) = gpu.compute_capability {
                println!("  GPU: {} (Compute {}.{})", gpu.name, major, minor);
            } else {
                println!("  GPU: {}", gpu.name);
            }
        } else {
            println!("  GPU: ❌ Not detected");
        }

        if let Some(driver) = &report.system_info.driver {
            // The single most useful number before a 3 GB download: the newest
            // toolkit this driver can run.
            match REGISTRY.get_max_cuda_version(&driver.version) {
                Some(max_cuda) => {
                    // Only claim a hard ceiling when the driver is inside the
                    // range the registry actually covers.
                    let driver_major = driver
                        .version
                        .split('.')
                        .next()
                        .and_then(|major| major.parse::<u32>().ok());
                    let beyond_data = matches!(
                        (driver_major, REGISTRY.max_recorded_driver_major()),
                        (Some(driver), Some(max)) if driver > max
                    );
                    if beyond_data {
                        let dated = REGISTRY
                            .data_date()
                            .map(|date| format!(", compatibility data from {date}"))
                            .unwrap_or_default();
                        println!(
                            "  Driver: ✅ NVIDIA {}, supports CUDA {} or newer{}",
                            driver.version, max_cuda, dated
                        );
                    } else {
                        println!(
                            "  Driver: ✅ NVIDIA {}, supports CUDA up to {}",
                            driver.version, max_cuda
                        );
                    }
                }
                None => println!("  Driver: ✅ NVIDIA {}", driver.version),
            }
        } else {
            println!("  Driver: ❌ Not detected");
        }

        // The toolkit answer goes under the driver: the driver says what can be
        // installed, this says whether what is installed can build for the card.
        if let Some(support) = &report.toolkit_arch {
            if let Some(line) = support.sentence() {
                println!("  Toolkit: {} {}", support.toolkit, line);
            }
        }

        if let Some(compiler) = &report.system_info.compiler {
            println!(
                "  Compiler: {} {} {}",
                if compiler.is_compatible {
                    "✅"
                } else {
                    "⚠️"
                },
                compiler.name,
                compiler.version
            );
        } else {
            println!("  Compiler: ❌ Not detected");
        }

        // One clause for both text views, in the unit the probe measured, and `unknown
        // (reason)` for a volume that could not be read: the summary used to print
        // `0 GB available` for that case while the verbose report said `unknown`.
        println!("  Storage: {}", report.system_info.storage.available_line());
        // `has_admin_privileges` means "this process is root", which is not the
        // question a reader is asking. CudaMgr installs are user-scoped, so a
        // plain ❌ on every non-root box read like a blocker that is not real.
        let privileges = report.system_info.security.privilege_summary();
        if report.system_info.security.has_admin_privileges {
            println!("  Admin: ✅ {privileges}");
        } else {
            println!("  Admin: ℹ️  {privileges}; CudaMgr installs to your home, no root needed");
        }

        // CUDA installations. Each row answers the driver question too, because this block
        // is where an `apt` or runfile user's toolkit appears at all: it is not in the
        // registry, so the selected-toolkit line above says nothing about it, and the failure
        // it would produce arrives later as a run-time error from a program that built fine.
        // Every toolkit on the machine, and the disk each one takes. The rows are
        // collected before this function runs, because `doctor --json` prints the same
        // facts from the same fields: a summary that computed its own numbers could
        // disagree with the document beside it.
        if !report.toolkits.is_empty() {
            println!("\nCUDA toolkits on this machine:");
            for row in report.toolkit_rows() {
                println!("  {row}");
            }
        }

        // The other half of the disk question: a finished install leaves its archives in
        // `downloads/<version>/`, and a killed transfer leaves a `.part` beside them. Until
        // 0.64.0 nothing here mentioned the archives, and until 0.71.0 this line counted
        // only them, so `doctor` and `gc` printed different totals for one machine. The
        // sentence is built in one place since 0.74.0, so the verbose report says it too.
        if let Some(note) = report.reclaimable_note() {
            println!("\nReclaimable:\n  {note}");
        }

        // Which `nvcc` the shell actually runs. The line is short and always
        // shown; the problem gets its own block, because the fix is a shell
        // edit and a one-line warning is exactly what gets skipped.
        if let Some(shadow) = &report.path_shadow {
            println!("\nWhich nvcc runs:");
            println!("  {}", shadow.runs_line());
            if let Some(note) = shadow.note() {
                println!("\n⚠️  {note}");
            }
        }

        // The runtime library, one level down. Printed only when there is
        // something to fix: `doctor` already tells a healthy machine a lot, and
        // this line cannot be acted on when it is already right.
        if let Some(shadow) = &report.lib_shadow {
            if let Some(note) = shadow.note() {
                println!("\nWhich libcudart loads:");
                println!("  {}", shadow.loads_line());
                println!("\n⚠️  {note}");
            }
        }

        // Show critical errors
        if !report.errors.is_empty() {
            println!("\nCritical Issues:");
            for error in &report.errors {
                println!("  ❌ {}", error);
            }
        }

        // Show warnings
        if !report.warnings.is_empty() {
            println!("\nWarnings:");
            for warning in &report.warnings {
                println!("  ⚠️  {}", warning);
            }
        }

        // Show key recommendations
        if !report.recommendations.is_empty() {
            println!("\nNext Steps:");
            for (i, recommendation) in report.recommendations.iter().take(3).enumerate() {
                println!("  {}. {}", i + 1, recommendation);
            }
            if report.recommendations.len() > 3 {
                println!(
                    "  ... and {} more (use --verbose for full details)",
                    report.recommendations.len() - 3
                );
            }
        }

        println!("\nRun 'cudamgr doctor --verbose' for detailed information.");
    }
}

/// What an install needs and what the volume has, measured once.
///
/// The preview printed what would be downloaded and stopped, while the space check ran one
/// branch later on the real install: so `--dry-run`, the one command a person runs before
/// spending a multi-gigabyte download, could not answer whether the bytes would fit. Both
/// branches now read this. A preview that says an install fits, followed by an install that
/// refuses it, is the failure this struct exists to make impossible.
struct SpaceCheck {
    needed: u64,
    /// `None` when the probe failed. A failure to look is not a full disk.
    storage: Option<crate::system::StorageInfo>,
}

impl SpaceCheck {
    fn for_plan(plan: &crate::install::InstallationPlan) -> Option<Self> {
        Some(Self::for_bytes(&plan.install_path, plan.download_size?))
    }

    /// The same measurement for the add-ons, which download one archive into a CUDA tree.
    fn for_bytes(target: &std::path::Path, download: u64) -> Self {
        // The volume, not the tree: "25.0 GB available for ~/.cudamgr" is a disk, while
        // "~/.cudamgr/versions/12.6.3" repeats the Location line one row above it. A tree
        // outside the state root keeps its own path, because then the two really differ.
        let root = crate::system::StorageInfo::reported_path();
        let volume = if target.starts_with(&root) {
            root
        } else {
            target.to_path_buf()
        };
        Self {
            // Extraction needs more room than the compressed archive: the same bytes,
            // unpacked, plus working space.
            needed: download.saturating_mul(3),
            storage: crate::system::StorageInfo::detect(&volume).ok(),
        }
    }

    fn fits(&self) -> Option<bool> {
        self.storage
            .as_ref()
            .map(|storage| storage.has_room_for(self.needed))
    }

    fn line(&self) -> String {
        let needed = crate::install::downloader::format_bytes(self.needed);
        match &self.storage {
            Some(storage) if !storage.has_room_for(self.needed) => format!(
                "{}, need about {needed}. This install would be refused; free space or pick \
                 another location.",
                storage.available_line()
            ),
            Some(storage) => format!("{}, need about {needed}", storage.available_line()),
            None => format!("unknown, need about {needed}"),
        }
    }
}

pub struct InstallHandler {
    args: InstallArgs,
}

impl InstallHandler {
    pub fn new(args: InstallArgs) -> Self {
        Self { args }
    }
}

#[async_trait]
impl CommandHandler for InstallHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        tracing::info!("Installing CUDA version: {}", self.args.version);
        OutputFormatter::info(&format!("Installing CUDA version {}", self.args.version));

        let mut registry = VersionRegistry::load_or_create().await?;

        // Short-circuit before any network call when the version is present.
        if !self.args.force {
            if let Some(existing) = registry.find_version(&self.args.version) {
                // A registered version whose nvcc is gone is not "already
                // installed" in any sense the caller cares about: an interrupted
                // install, a deleted file or a half-extracted tree leaves exactly
                // this state, and `list` already flags it. Refusing here sent
                // people to `--force`, or worse, made them believe they were
                // fine. Repair it instead, and say so.
                if has_nvcc(&existing.install_path) {
                    return Err(CudaMgrError::Cli(format!(
                        "CUDA {} is already installed at {}. Use --force to reinstall.",
                        existing.version,
                        existing.install_path.display()
                    )));
                }
                OutputFormatter::warning(&format!(
                    "CUDA {} is registered at {} but its nvcc is missing; repairing it instead of skipping.",
                    existing.version,
                    existing.install_path.display()
                ));
            }
        }

        let installer = DefaultInstaller;
        let plan = installer
            .create_plan(&self.args.version, self.args.profile())
            .await?;

        // `--force` deletes the tree before extracting, and a cuDNN merged into that tree
        // goes with it. That used to happen in silence: the only trace was a tracing log
        // line, so a user could lose a 1.1 GB add-on without being told. The record is
        // read here, before the download, so the warning arrives before the wait.
        // No filter on the file count. `files` was added in 0.13.0, so a cuDNN that an
        // older release merged carries no list, and filtering on `files > 0` hid exactly
        // the deletion this warning exists to announce: `--force` deletes the tree, the
        // add-on goes with it, and the user was told nothing. An empty list means "we do
        // not know which files", never "there is nothing to lose".
        let replaced_addons =
            replaced_addon(crate::install::cudnn::read_metadata(&plan.install_path)?);

        let num_artifacts = plan.artifacts.len();
        if num_artifacts == 0 {
            return Err(CudaMgrError::Cli(
                "No redistributable artifacts found for this version (check network or try another version, e.g. 12.0)".to_string(),
            ));
        }

        let size_label = plan
            .download_size
            .map(crate::install::downloader::format_bytes)
            .unwrap_or_else(|| "unknown size".to_string());

        // Before the dry run branches, not after: a preview that hides a deletion is the
        // bug the warning exists for, and `--dry-run` is exactly when a user is deciding.
        // In JSON mode this goes to stderr, so the document stays parsable.
        if let Some((version, files)) = &replaced_addons {
            let extent = replaced_addon_extent(*files);
            OutputFormatter::warning(&format!(
                "CUDA {} is being reinstalled, and this also deletes the cuDNN {} merged into it ({}). Put it back with: cudamgr cudnn install {} --cuda {}",
                plan.cuda_version,
                version,
                extent,
                cudnn_version_minor(version),
                plan.cuda_version,
            ));
        }

        // One struct for the dry run and the real thing, so `--dry-run` is a preview of
        // the document the install will emit rather than a similar one. They had drifted:
        // the dry run had no `removed_addon`, so a caller that read the field parsed one
        // run and got a missing key on the other.
        #[derive(serde::Serialize)]
        struct InstalledData {
            dry_run: bool,
            installed: bool,
            version: String,
            location: String,
            profile: &'static str,
            components: usize,
            download_bytes: Option<u64>,
            download_human: String,
            /// Whether the volume has room for the download plus its extraction, from the same
            /// measurement the refusal reads. `None` when the plan has no size or the probe
            /// could not answer.
            fits: Option<bool>,
            needed_bytes: Option<u64>,
            available_bytes: Option<u64>,
            /// What this install deletes with the old tree, if anything. A dry run names
            /// it too: a preview that hides a deletion is the bug this field exists for.
            removed_addon: Option<String>,
            /// Whether this machine's driver can run the toolkit being installed.
            driver: DriverSupport,
        }
        let removed_addon = replaced_addons
            .as_ref()
            .map(|(version, _)| format!("cuDNN {version}"));

        // Which CUDA this driver can run. The table was already embedded and `doctor`
        // already read it, but nothing told a user who was about to install a toolkit
        // their driver cannot run: `nvcc` compiled, and the first program died at runtime
        // with "CUDA driver version is insufficient". Detection is best effort and an
        // unknown driver is not a verdict, so this can only ever warn.
        // Before anything is printed or emitted: both the preview and the install read it.
        let space = SpaceCheck::for_plan(&plan);

        let driver_support = REGISTRY.driver_support(
            &plan.cuda_version,
            crate::system::driver::DriverInfo::detect()
                .ok()
                .flatten()
                .map(|info| info.version)
                .as_deref(),
        );
        if let Some(warning) =
            driver_support_warning(&driver_support, &plan.cuda_version, DriverMoment::Install)
        {
            OutputFormatter::warning(&warning);
        }

        // `--json` is documented as valid after any subcommand, and a dry run is
        // exactly what a CI job wants to parse: the plan without the download.
        // Before this, `install --dry-run --json` printed the prose plan, so a
        // parser got a human table where it expected one envelope.
        if self.args.dry_run && crate::cli::json::enabled() {
            crate::cli::json::emit(
                "install",
                InstalledData {
                    dry_run: true,
                    installed: false,
                    version: plan.cuda_version.clone(),
                    location: plan.install_path.display().to_string(),
                    profile: self.args.profile().label(),
                    components: num_artifacts,
                    download_bytes: plan.download_size,
                    download_human: size_label.clone(),
                    fits: space.as_ref().and_then(|check| check.fits()),
                    needed_bytes: space.as_ref().map(|check| check.needed),
                    available_bytes: space
                        .as_ref()
                        .and_then(|check| check.storage.as_ref())
                        .map(|storage| storage.available_space_bytes),
                    removed_addon,
                    driver: driver_support.clone(),
                },
            )?;
            return Ok(());
        }

        // Through the formatter, never `println!`: in JSON mode these go to stderr. A bare
        // `println!` here is why `cudamgr install 12.6 --json` used to print an install
        // plan on stdout and then never emit the document it promised.
        OutputFormatter::section("Install plan");
        OutputFormatter::indent(1, &format!("Version    {}", plan.cuda_version));
        OutputFormatter::indent(1, &format!("Location   {}", plan.install_path.display()));
        OutputFormatter::indent(1, &format!("Profile    {}", self.args.profile().label()));
        OutputFormatter::indent(
            1,
            &format!(
                "Download   {} across {} components",
                size_label, num_artifacts
            ),
        );
        if let Some(check) = &space {
            OutputFormatter::indent(1, &format!("Space      {}", check.line()));
        }

        if self.args.dry_run {
            OutputFormatter::info("Dry run: nothing was downloaded.");
            return Ok(());
        }

        // Refuse to start a multi-gigabyte download that cannot fit. The measurement is the
        // one the plan printed above, so the preview and this refusal cannot disagree.
        if let Some(check) = &space {
            if check.fits() == Some(false) {
                if let Some(storage) = &check.storage {
                    return Err(CudaMgrError::Cli(format!(
                        "Not enough free space at {}: need about {}, have {}. Free space or pick another location.",
                        plan.install_path.display(),
                        crate::install::downloader::format_bytes(check.needed),
                        storage.format_space_info()
                    )));
                }
            }
        }

        if !self.args.yes && std::io::stdin().is_terminal() {
            let question = match &replaced_addons {
                Some((version, _)) => format!(
                    "Download and install CUDA {} ({}), deleting the cuDNN {} in that tree?",
                    plan.cuda_version, size_label, version
                ),
                None => format!(
                    "Download and install CUDA {} ({})?",
                    plan.cuda_version, size_label
                ),
            };
            let proceed = Interactive::confirm(&question).unwrap_or(false);
            if !proceed {
                OutputFormatter::info("Install cancelled; nothing was downloaded.");
                return Ok(());
            }
        }

        installer.execute_plan(&plan).await?;

        // Register the version so list/use can see it
        let version_info = VersionInfo {
            version: plan.cuda_version.clone(),
            install_path: plan.install_path.clone(),
            is_active: false,
            install_date: Timestamp::now(),
            size_bytes: plan
                .download_size
                .unwrap_or_else(|| dir_size(&plan.install_path)),
        };
        // One write, and one entry. The old code asked the copy loaded at the start
        // of the command whether the version was already registered, then removed
        // and added in two separate writes. A second install that had registered the
        // same tree in the meantime was invisible to that check, so both runs added
        // an entry: the reproduction above shows `list` printing the same path
        // twice. `add_version` replaces by version now, inside one `update`.
        registry
            .update(|r| {
                r.add_version(version_info);
                Ok(())
            })
            .await?;

        if crate::cli::json::enabled() {
            crate::cli::json::emit(
                "install",
                InstalledData {
                    dry_run: false,
                    installed: true,
                    version: plan.cuda_version.clone(),
                    location: plan.install_path.display().to_string(),
                    profile: self.args.profile().label(),
                    components: num_artifacts,
                    download_bytes: plan.download_size,
                    download_human: size_label.clone(),
                    fits: space.as_ref().and_then(|check| check.fits()),
                    needed_bytes: space.as_ref().map(|check| check.needed),
                    available_bytes: space
                        .as_ref()
                        .and_then(|check| check.storage.as_ref())
                        .map(|storage| storage.available_space_bytes),
                    removed_addon,
                    driver: driver_support.clone(),
                },
            )?;
            return Ok(());
        }

        OutputFormatter::success(&format!(
            "CUDA {} installed successfully at {}",
            plan.cuda_version,
            plan.install_path.display()
        ));
        println!();
        println!(
            "  Activate it with:  eval \"$(cudamgr env {})\"",
            plan.cuda_version
        );
        println!(
            "  Or make it the default:  cudamgr use {}",
            plan.cuda_version
        );
        if let Some((version, _)) = &replaced_addons {
            println!();
            OutputFormatter::warning(&format!(
                "The cuDNN {} that was merged into this tree went with the old tree. Put it back with: cudamgr cudnn install {} --cuda {}",
                version,
                cudnn_version_minor(version),
                plan.cuda_version
            ));
        }
        Ok(())
    }
}

/// The `X.Y` prefix of a cuDNN version, which is what `cudnn install` accepts.
///
/// A published record holds the four part form (`9.17.1.4`), and telling a user to run
/// `cudnn install 9.17.1.4` would fail on a version string the tool does accept in
/// another shape. Printing the minor form keeps the suggested command one that works.
fn cudnn_version_minor(version: &str) -> String {
    let mut parts = version.split('.');
    match (parts.next(), parts.next()) {
        (Some(major), Some(minor)) => format!("{major}.{minor}"),
        _ => version.to_string(),
    }
}

/// `cudamgr cudnn install|list`.
///
/// cuDNN is merged into a CUDA version's own `include/` and `lib/`, so there is
/// nothing to activate: the `cudamgr env` output the toolkit already has puts
/// those directories on `PATH` and `LD_LIBRARY_PATH`.
pub struct CudnnHandler {
    args: CudnnArgs,
}

impl CudnnHandler {
    pub fn new(args: CudnnArgs) -> Self {
        Self { args }
    }

    async fn install(&self, args: &CudnnInstallArgs) -> CudaMgrResult<()> {
        tracing::info!("Installing cuDNN version: {}", args.version);

        let config = CudaMgrConfig::load()?;
        config.ensure_directories()?;

        let registry = VersionRegistry::load_or_create().await?;
        let target = cudnn::select_cuda_target(
            &registry.versions,
            registry.active_version.as_deref(),
            args.cuda.as_deref(),
        )?;

        let client = crate::install::downloader::build_client()?;
        let plan = cudnn::create_plan(
            &args.version,
            &target.version,
            &target.install_path,
            &client,
        )
        .await?;

        let file_name = plan.artifact.file_name()?;
        // A second install replaces the first; say so before spending 700 MB.
        let previous = cudnn::read_metadata(&target.install_path)?;

        // One measurement for the preview and the refusal, the same shape as `install`.
        let space = SpaceCheck::for_bytes(&plan.cuda_dir, plan.artifact.size);

        // Same contract as `install --dry-run --json`: the flag is accepted after
        // any subcommand, so a dry run has to be one document a parser can read.
        // It printed prose until 0.6.3.
        if args.dry_run && crate::cli::json::enabled() {
            #[derive(serde::Serialize)]
            struct CudnnDryRunData {
                dry_run: bool,
                cudnn_version: String,
                variant: String,
                release_date: String,
                cuda_version: String,
                location: String,
                archive: String,
                download_bytes: u64,
                download_human: String,
                fits: Option<bool>,
                needed_bytes: u64,
                available_bytes: Option<u64>,
                replaces: Option<String>,
            }
            crate::cli::json::emit(
                "cudnn",
                CudnnDryRunData {
                    dry_run: true,
                    cudnn_version: plan.cudnn_version.clone(),
                    variant: plan.variant.clone(),
                    release_date: plan.release_date.clone(),
                    cuda_version: plan.cuda_version.clone(),
                    location: plan.cuda_dir.display().to_string(),
                    archive: file_name.clone(),
                    download_bytes: plan.artifact.size,
                    download_human: plan.artifact.size_label(),
                    fits: space.fits(),
                    needed_bytes: space.needed,
                    available_bytes: space
                        .storage
                        .as_ref()
                        .map(|storage| storage.available_space_bytes),
                    replaces: previous
                        .as_ref()
                        .map(|p| format!("{} ({})", p.cudnn_version, p.variant)),
                },
            )?;
            return Ok(());
        }

        OutputFormatter::section("cuDNN install plan");
        println!("  cuDNN      {} ({})", plan.cudnn_version, plan.variant);
        println!(
            "  Released   {}",
            if plan.release_date.is_empty() {
                "unknown"
            } else {
                plan.release_date.as_str()
            }
        );
        println!("  CUDA       {}", plan.cuda_version);
        println!("  Location   {}", plan.cuda_dir.display());
        println!(
            "  Download   {} ({})",
            plan.artifact.size_label(),
            file_name
        );
        println!("  Space      {}", space.line());
        if let Some(previous) = &previous {
            println!(
                "  Replacing  cuDNN {} ({})",
                previous.cudnn_version, previous.variant
            );
        }
        println!();

        if args.dry_run {
            OutputFormatter::info("Dry run: nothing was downloaded.");
            return Ok(());
        }

        // Refuse to start a multi-hundred-megabyte download that cannot fit: extraction and the
        // merge each need roughly the archive's size again. The measurement is the one the plan
        // printed above, so the preview and this refusal cannot disagree.
        if space.fits() == Some(false) {
            if let Some(storage) = &space.storage {
                return Err(CudaMgrError::Cli(format!(
                    "Not enough free space at {}: need about {}, have {}. Free space and retry.",
                    plan.cuda_dir.display(),
                    crate::install::downloader::format_bytes(space.needed),
                    storage.format_space_info()
                )));
            }
        }

        if !args.yes && std::io::stdin().is_terminal() {
            let proceed = Interactive::confirm(&format!(
                "Download and install cuDNN {} ({}) into CUDA {}?",
                plan.cudnn_version, plan.variant, plan.cuda_version
            ))
            .unwrap_or(false);
            if !proceed {
                OutputFormatter::info("Install cancelled; nothing was downloaded.");
                return Ok(());
            }
        }

        // cuDNN extracts into the toolkit's own include/ and lib/, which is the same
        // tree `cudamgr install <same version> --force` rewrites. Take the install
        // lock for that destination so the two cannot interleave, rather than only
        // locking where this bug happened to be reported.
        let _lock = crate::install::lock::InstallLock::acquire(&plan.cuda_dir).await?;

        let downloader = PackageDownloader::new();
        let metadata = cudnn::install(&plan, &downloader, &config.cache_dir).await?;

        OutputFormatter::success(&format!(
            "cuDNN {} ({}) installed into CUDA {}",
            metadata.cudnn_version, metadata.variant, metadata.cuda_version
        ));
        println!("  {}", plan.cuda_dir.display());
        println!();
        println!(
            "  cuDNN lives in the toolkit's own include/ and lib/, so the activation you already use finds it:"
        );
        println!(
            "    eval \"$({} env {})\"",
            env!("CARGO_PKG_NAME"),
            plan.cuda_version
        );
        Ok(())
    }

    /// Remove exactly the files a previous `cudnn install` wrote.
    ///
    /// The old binary merged cuDNN into the toolkit with no record of which files it
    /// wrote, and the toolkit's own libraries live in the same two directories, so an
    /// older record is refused rather than matched by pattern. See
    /// `docs/kb/cudnn-plan.md`.
    async fn remove(&self, args: &CudnnRemoveArgs) -> CudaMgrResult<()> {
        let config = CudaMgrConfig::load()?;
        config.ensure_directories()?;

        let registry = VersionRegistry::load_or_create().await?;
        let target = cudnn::select_cuda_target(
            &registry.versions,
            registry.active_version.as_deref(),
            args.cuda.as_deref(),
        )?;

        let Some(metadata) = cudnn::read_metadata(&target.install_path)? else {
            OutputFormatter::info(&format!(
                "cuDNN is not installed in CUDA {}.",
                target.version
            ));
            return Ok(());
        };

        // Computed before the prompt so the question can carry a size, and again by
        // `remove` after it, so a file that changed in between is re-checked.
        let plan = cudnn::plan_removal(&target.install_path, &metadata)?;

        if args.dry_run && crate::cli::json::enabled() {
            #[derive(serde::Serialize)]
            struct RemoveDryRun {
                dry_run: bool,
                cudnn_version: String,
                cuda_version: String,
                location: String,
                files: usize,
                missing: usize,
                bytes: u64,
                bytes_human: String,
            }
            crate::cli::json::emit(
                "cudnn",
                RemoveDryRun {
                    dry_run: true,
                    cudnn_version: plan.cudnn_version.clone(),
                    cuda_version: target.version.clone(),
                    location: plan.cuda_dir.display().to_string(),
                    files: plan.files.len(),
                    missing: plan.missing.len(),
                    bytes: plan.bytes,
                    bytes_human: crate::install::downloader::format_bytes(plan.bytes),
                },
            )?;
            return Ok(());
        }

        OutputFormatter::section("cuDNN removal plan");
        println!("  cuDNN      {}", plan.cudnn_version);
        println!("  CUDA       {}", target.version);
        println!("  Location   {}", plan.cuda_dir.display());
        println!(
            "  Delete     {} files, {}",
            plan.files.len(),
            crate::install::downloader::format_bytes(plan.bytes)
        );
        if !plan.missing.is_empty() {
            println!(
                "  Already gone  {} recorded files, which is not an error",
                plan.missing.len()
            );
        }
        println!();

        if args.dry_run {
            OutputFormatter::info("Dry run: nothing was deleted.");
            return Ok(());
        }

        if !args.yes && std::io::stdin().is_terminal() {
            let proceed = Interactive::confirm(&format!(
                "Delete cuDNN {} from CUDA {}?",
                plan.cudnn_version, target.version
            ))
            .unwrap_or(false);
            if !proceed {
                OutputFormatter::info("Removal cancelled; nothing was deleted.");
                return Ok(());
            }
        }

        let _lock = crate::install::lock::InstallLock::acquire(&target.install_path).await?;
        match cudnn::remove(&target.install_path)? {
            Some(removal) => {
                OutputFormatter::success(&format!(
                    "cuDNN {} removed from CUDA {}",
                    removal.cudnn_version, target.version
                ));
                println!(
                    "  {} files deleted, {} freed",
                    removal.removed,
                    crate::install::downloader::format_bytes(removal.bytes)
                );
                if removal.missing > 0 {
                    println!("  {} recorded files were already gone", removal.missing);
                }
                println!();
                println!("  The toolkit itself is untouched. Put cuDNN back with:");
                println!("    cudamgr cudnn install 9 --cuda {}", target.version);
            }
            None => OutputFormatter::info("Nothing to remove; the record was already gone."),
        }
        Ok(())
    }

    /// The machine-readable view of `cudnn list`.
    ///
    /// Same source as the table: the record beside each toolkit, never a guess from
    /// file names. A toolkit with no cuDNN appears with a null version rather than
    /// being omitted, so a caller can ask "is cuDNN in 12.6.3" and get a no instead of
    /// an absent row that looks like a bug in their filter.
    async fn emit_json(registry: &VersionRegistry) -> CudaMgrResult<()> {
        use serde::Serialize;

        #[derive(Serialize)]
        struct Entry {
            cuda_version: String,
            path: String,
            active: bool,
            cudnn_version: Option<String>,
            variant: Option<String>,
            release_date: Option<String>,
            files: usize,
        }

        let mut versions: Vec<&VersionInfo> = registry.versions.iter().collect();
        versions.sort_by_key(|info| version_key(&info.version));

        let mut entries = Vec::with_capacity(versions.len());
        for info in versions {
            let metadata = cudnn::read_metadata(&info.install_path)?;
            entries.push(Entry {
                cuda_version: info.version.clone(),
                path: info.install_path.display().to_string(),
                active: info.is_active,
                cudnn_version: metadata.as_ref().map(|m| m.cudnn_version.clone()),
                variant: metadata.as_ref().map(|m| m.variant.clone()),
                release_date: metadata.as_ref().map(|m| m.release_date.clone()),
                files: metadata.as_ref().map(|m| m.files.len()).unwrap_or(0),
            });
        }

        #[derive(Serialize)]
        struct Data {
            installed: Vec<Entry>,
            /// How many toolkits actually have cuDNN, which is the number a gate wants.
            with_cudnn: usize,
        }

        let with_cudnn = entries
            .iter()
            .filter(|entry| entry.cudnn_version.is_some())
            .count();
        crate::cli::json::emit(
            "cudnn",
            Data {
                installed: entries,
                with_cudnn,
            },
        )
    }

    async fn list() -> CudaMgrResult<()> {
        let registry = VersionRegistry::load_or_create().await?;

        if crate::cli::json::enabled() {
            return Self::emit_json(&registry).await;
        }

        OutputFormatter::section("Installed cuDNN");

        if registry.versions.is_empty() {
            println!("  No CUDA versions are installed.");
            println!();
            println!("  Install CUDA first, then cuDNN into it:");
            println!("    cudamgr install 12.6");
            println!("    cudamgr cudnn install 9.5 --cuda 12.6");
            return Ok(());
        }

        // The record next to each toolkit is the only source of truth here:
        // identifying a cuDNN version from file names would be a guess.
        let mut versions: Vec<&VersionInfo> = registry.versions.iter().collect();
        versions.sort_by_key(|info| version_key(&info.version));

        println!(
            "  {:<10} {:<8} {:<12} {:<12} Location",
            "cuDNN", "Variant", "Released", "CUDA"
        );
        println!("  {}", "─".repeat(64));

        let mut installed = 0usize;
        for info in versions {
            let active = if info.is_active { " (active)" } else { "" };
            match cudnn::read_metadata(&info.install_path)? {
                Some(metadata) => {
                    installed += 1;
                    println!(
                        "  {:<10} {:<8} {:<12} {:<12} {}{}",
                        metadata.cudnn_version,
                        metadata.variant,
                        if metadata.release_date.is_empty() {
                            "unknown"
                        } else {
                            metadata.release_date.as_str()
                        },
                        info.version,
                        info.install_path.join("lib").display(),
                        active
                    );
                }
                None => println!(
                    "  {:<10} {:<8} {:<12} {:<12} {} (no cuDNN)",
                    "-",
                    "-",
                    "-",
                    info.version,
                    info.install_path.display()
                ),
            }
        }

        println!();
        if installed == 0 {
            println!("  No cuDNN is installed. Add it to a toolkit with:");
            match registry.active_version.as_deref() {
                Some(active) => println!("    cudamgr cudnn install 9.5 --cuda {}", active),
                None => println!("    cudamgr cudnn install 9.5 --cuda <version>"),
            }
        }
        Ok(())
    }
}

/// `cudamgr tensorrt install|list`.
///
/// TensorRT publishes no redistributable manifest, so this installs from the pip
/// index at `pypi.nvidia.com`, which is the only source that needs neither root nor
/// an NVIDIA account. The wheel carries the runtime libraries and nothing else, so
/// the command says that out loud instead of letting a missing header be discovered
/// by a compiler.
pub struct TensorrtHandler {
    args: TensorrtArgs,
}

impl TensorrtHandler {
    pub fn new(args: TensorrtArgs) -> Self {
        Self { args }
    }

    async fn install(&self, args: &TensorrtInstallArgs) -> CudaMgrResult<()> {
        tracing::info!(
            "Installing TensorRT version: {}",
            args.version.as_deref().unwrap_or("newest")
        );

        let config = CudaMgrConfig::load()?;
        config.ensure_directories()?;

        if tensorrt::HostPlatform::detect() == tensorrt::HostPlatform::Unsupported {
            return Err(CudaMgrError::Cli(format!(
                "NVIDIA publishes TensorRT wheels for Linux x86_64, Linux aarch64 and Windows x86_64 only. This is {} {}.",
                std::env::consts::OS,
                std::env::consts::ARCH
            )));
        }

        let registry = VersionRegistry::load_or_create().await?;
        let target = cudnn::select_cuda_target(
            &registry.versions,
            registry.active_version.as_deref(),
            args.cuda.as_deref(),
        )?;

        let client = crate::install::downloader::build_client()?;
        let plan = tensorrt::create_plan(
            &client,
            args.version.as_deref(),
            &target.version,
            &target.install_path,
        )
        .await?;

        let previous = tensorrt::read_metadata(&target.install_path)?;

        // One measurement for the preview and the refusal, the same shape as `install` and
        // `cudnn install`. `None` when no size is known, in which case nothing is claimed.
        let space = plan
            .download_bytes
            .map(|bytes| SpaceCheck::for_bytes(&plan.cuda_dir, bytes));

        if args.dry_run && crate::cli::json::enabled() {
            #[derive(serde::Serialize)]
            struct TensorrtDryRunData {
                dry_run: bool,
                tensorrt_version: String,
                platform_tag: String,
                cuda_version: String,
                location: String,
                wheel: String,
                download_bytes: Option<u64>,
                fits: Option<bool>,
                needed_bytes: Option<u64>,
                available_bytes: Option<u64>,
                replaces: Option<String>,
            }
            crate::cli::json::emit(
                "tensorrt",
                TensorrtDryRunData {
                    dry_run: true,
                    tensorrt_version: plan.version.clone(),
                    platform_tag: plan.wheel.platform_tag.clone(),
                    cuda_version: plan.cuda_version.clone(),
                    location: plan.library_dir().display().to_string(),
                    wheel: plan.wheel.filename.clone(),
                    download_bytes: plan.download_bytes,
                    fits: space.as_ref().and_then(|check| check.fits()),
                    needed_bytes: space.as_ref().map(|check| check.needed),
                    available_bytes: space
                        .as_ref()
                        .and_then(|check| check.storage.as_ref())
                        .map(|storage| storage.available_space_bytes),
                    replaces: previous
                        .as_ref()
                        .map(|metadata| metadata.tensorrt_version.clone()),
                },
            )?;
            return Ok(());
        }

        OutputFormatter::section("TensorRT install plan");
        println!("  TensorRT   {}", plan.version);
        println!("  Platform   {}", plan.wheel.platform_tag);
        println!("  CUDA       {}", plan.cuda_version);
        println!("  Location   {}", plan.library_dir().display());
        println!(
            "  Download   {} ({})",
            plan.wheel.size_label(plan.download_bytes),
            plan.wheel.filename
        );
        if let Some(check) = &space {
            println!("  Space      {}", check.line());
        }
        if let Some(previous) = &previous {
            println!("  Replacing  TensorRT {}", previous.tensorrt_version);
        }
        println!();

        if args.dry_run {
            OutputFormatter::info("Dry run: nothing was downloaded.");
            return Ok(());
        }

        // The wheel is downloaded, extracted and copied, so three times the archive is the
        // honest floor before starting a multi-gigabyte transfer. The measurement is the one the
        // plan printed above, so the preview and this refusal cannot disagree.
        if let Some(check) = &space {
            if check.fits() == Some(false) {
                if let Some(storage) = &check.storage {
                    return Err(CudaMgrError::Cli(format!(
                        "Not enough free space at {}: need about {}, have {}. Free space and retry.",
                        plan.cuda_dir.display(),
                        crate::install::downloader::format_bytes(check.needed),
                        storage.format_space_info()
                    )));
                }
            }
        }

        if !args.yes && std::io::stdin().is_terminal() {
            let proceed = Interactive::confirm(&format!(
                "Download and install TensorRT {} ({}) into CUDA {}?",
                plan.version, plan.wheel.platform_tag, plan.cuda_version
            ))
            .unwrap_or(false);
            if !proceed {
                OutputFormatter::info("Install cancelled; nothing was downloaded.");
                return Ok(());
            }
        }

        // The libraries land in the toolkit's own lib/, which `cudamgr install
        // <same version> --force` rewrites, so both take the same destination lock.
        let _lock = crate::install::lock::InstallLock::acquire(&plan.cuda_dir).await?;

        let downloader = PackageDownloader::new();
        let metadata = tensorrt::install(&plan, &downloader, &config.cache_dir).await?;

        OutputFormatter::success(&format!(
            "TensorRT {} ({}) installed into CUDA {}",
            metadata.tensorrt_version, metadata.platform_tag, metadata.cuda_version
        ));
        println!(
            "  {} ({} library files)",
            plan.library_dir().display(),
            metadata.files
        );
        println!();
        println!("  The runtime libraries are in the toolkit's own lib/, so the activation you already use finds them:");
        println!(
            "    eval \"$({} env {})\"",
            env!("CARGO_PKG_NAME"),
            plan.cuda_version
        );
        println!();
        println!("  This is the runtime only. NVIDIA ships NvInfer.h, trtexec and the C++ headers in the");
        println!("  tarball that requires an NVIDIA account, and in the NGC container, so neither is here.");

        // TensorRT uses cuDNN for some layers and loads it lazily, so a missing cuDNN
        // does not fail the install or the load, it fails later, inside a model, with
        // an error that names neither tool. Say it here, once, while the answer is
        // one command away.
        if cudnn::read_metadata(&plan.cuda_dir)?.is_none() {
            println!();
            OutputFormatter::warning(
                "This toolkit has no cuDNN. Some TensorRT layers need it, and they fail at run time rather than here.",
            );
            println!(
                "  Add it with:  cudamgr cudnn install 9 --cuda {}",
                plan.cuda_version
            );
        }
        Ok(())
    }

    async fn remove(&self, args: &TensorrtRemoveArgs) -> CudaMgrResult<()> {
        let config = CudaMgrConfig::load()?;
        config.ensure_directories()?;

        let registry = VersionRegistry::load_or_create().await?;
        let target = cudnn::select_cuda_target(
            &registry.versions,
            registry.active_version.as_deref(),
            args.cuda.as_deref(),
        )?;

        let Some(metadata) = tensorrt::read_metadata(&target.install_path)? else {
            OutputFormatter::info(&format!(
                "TensorRT is not installed in CUDA {}.",
                target.version
            ));
            return Ok(());
        };

        // The plan is computed before the prompt so the question can carry a size, and
        // again by `remove` after it, so a file that changed in between is re-checked.
        let plan = tensorrt::plan_removal(&target.install_path, &metadata)?;

        if args.dry_run && crate::cli::json::enabled() {
            #[derive(serde::Serialize)]
            struct RemoveDryRun {
                dry_run: bool,
                tensorrt_version: String,
                cuda_version: String,
                location: String,
                files: usize,
                missing: usize,
                bytes: u64,
                bytes_human: String,
            }
            crate::cli::json::emit(
                "tensorrt",
                RemoveDryRun {
                    dry_run: true,
                    tensorrt_version: plan.tensorrt_version.clone(),
                    cuda_version: target.version.clone(),
                    location: plan.library_dir.display().to_string(),
                    files: plan.files.len(),
                    missing: plan.missing.len(),
                    bytes: plan.bytes,
                    bytes_human: crate::install::downloader::format_bytes(plan.bytes),
                },
            )?;
            return Ok(());
        }

        OutputFormatter::section("TensorRT removal plan");
        println!("  TensorRT   {}", plan.tensorrt_version);
        println!("  CUDA       {}", target.version);
        println!("  Location   {}", plan.library_dir.display());
        println!(
            "  Delete     {} files, {}",
            plan.files.len(),
            crate::install::downloader::format_bytes(plan.bytes)
        );
        if !plan.missing.is_empty() {
            println!(
                "  Already gone  {} recorded files, which is not an error",
                plan.missing.len()
            );
        }
        println!();

        if args.dry_run {
            OutputFormatter::info("Dry run: nothing was deleted.");
            return Ok(());
        }

        if !args.yes && std::io::stdin().is_terminal() {
            let proceed = Interactive::confirm(&format!(
                "Delete TensorRT {} from CUDA {}?",
                plan.tensorrt_version, target.version
            ))
            .unwrap_or(false);
            if !proceed {
                OutputFormatter::info("Removal cancelled; nothing was deleted.");
                return Ok(());
            }
        }

        let _lock = crate::install::lock::InstallLock::acquire(&target.install_path).await?;
        match tensorrt::remove(&target.install_path)? {
            Some(removal) => {
                OutputFormatter::success(&format!(
                    "TensorRT {} removed from CUDA {}",
                    removal.tensorrt_version, target.version
                ));
                println!(
                    "  {} files deleted, {} freed",
                    removal.removed,
                    crate::install::downloader::format_bytes(removal.bytes)
                );
                if removal.missing > 0 {
                    println!("  {} recorded files were already gone", removal.missing);
                }
                println!();
                println!("  The toolkit itself is untouched. Reinstall with:");
                println!("    cudamgr tensorrt install --cuda {}", target.version);
            }
            None => OutputFormatter::info("Nothing to remove; the record was already gone."),
        }
        Ok(())
    }

    /// The machine-readable view of `tensorrt list`.
    ///
    /// `files` is `null` when no record exists, and a number when one does, because a
    /// record written before 0.11.0 has a count but no names. Reporting that as `0`
    /// would say "installed with nothing in it", which is a different and wrong claim.
    async fn emit_json(registry: &VersionRegistry) -> CudaMgrResult<()> {
        use serde::Serialize;

        #[derive(Serialize)]
        struct Entry {
            cuda_version: String,
            path: String,
            active: bool,
            tensorrt_version: Option<String>,
            platform_tag: Option<String>,
            files: Option<usize>,
            /// Whether `tensorrt remove` can work from this record.
            removable: bool,
        }

        let mut versions: Vec<&VersionInfo> = registry.versions.iter().collect();
        versions.sort_by_key(|info| version_key(&info.version));

        let mut entries = Vec::with_capacity(versions.len());
        for info in versions {
            let metadata = tensorrt::read_metadata(&info.install_path)?;
            entries.push(Entry {
                cuda_version: info.version.clone(),
                path: info.install_path.display().to_string(),
                active: info.is_active,
                tensorrt_version: metadata.as_ref().map(|m| m.tensorrt_version.clone()),
                platform_tag: metadata.as_ref().map(|m| m.platform_tag.clone()),
                files: metadata.as_ref().map(|m| m.files),
                removable: metadata.as_ref().is_some_and(|m| !m.file_names.is_empty()),
            });
        }

        #[derive(Serialize)]
        struct Data {
            installed: Vec<Entry>,
            with_tensorrt: usize,
        }

        let with_tensorrt = entries
            .iter()
            .filter(|entry| entry.tensorrt_version.is_some())
            .count();
        crate::cli::json::emit(
            "tensorrt",
            Data {
                installed: entries,
                with_tensorrt,
            },
        )
    }

    async fn list() -> CudaMgrResult<()> {
        let registry = VersionRegistry::load_or_create().await?;

        if crate::cli::json::enabled() {
            return Self::emit_json(&registry).await;
        }

        OutputFormatter::section("Installed TensorRT");

        if registry.versions.is_empty() {
            println!("  No CUDA versions are installed.");
            println!();
            println!("  Install CUDA first, then TensorRT into it:");
            println!("    cudamgr install 12.6");
            println!("    cudamgr tensorrt install --cuda 12.6");
            return Ok(());
        }

        let mut versions: Vec<&VersionInfo> = registry.versions.iter().collect();
        versions.sort_by_key(|info| version_key(&info.version));

        println!(
            "  {:<12} {:<24} {:<10} {:<8} Location",
            "TensorRT", "Platform", "CUDA", "Files"
        );
        println!("  {}", "─".repeat(78));

        let mut installed = 0usize;
        for info in versions {
            let active = if info.is_active { " (active)" } else { "" };
            match tensorrt::read_metadata(&info.install_path)? {
                Some(metadata) => {
                    installed += 1;
                    println!(
                        "  {:<12} {:<24} {:<10} {:<8} {}{}",
                        metadata.tensorrt_version,
                        metadata.platform_tag,
                        info.version,
                        metadata.files,
                        info.install_path.display(),
                        active
                    );
                }
                None => println!(
                    "  {:<12} {:<24} {:<10} {:<8} {} (no TensorRT)",
                    "-",
                    "-",
                    "-",
                    "-",
                    info.install_path.display()
                ),
            }
        }

        println!();
        if installed == 0 {
            println!("  No TensorRT is installed. Add it to a toolkit with:");
            match registry.active_version.as_deref() {
                Some(active) => println!("    cudamgr tensorrt install --cuda {}", active),
                None => println!("    cudamgr tensorrt install --cuda <version>"),
            }
        }
        Ok(())
    }
}

#[async_trait]
impl CommandHandler for TensorrtHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        match &self.args.command {
            TensorrtCommand::Install(args) => self.install(args).await,
            TensorrtCommand::Remove(args) => self.remove(args).await,
            TensorrtCommand::List => Self::list().await,
        }
    }

    fn validate(&self) -> CudaMgrResult<()> {
        self.args.validate()
    }
}

#[async_trait]
impl CommandHandler for CudnnHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        match &self.args.command {
            CudnnCommand::Install(args) => self.install(args).await,
            CudnnCommand::Remove(args) => self.remove(args).await,
            CudnnCommand::List => Self::list().await,
        }
    }

    fn validate(&self) -> CudaMgrResult<()> {
        self.args.validate()
    }
}

pub struct UseHandler {
    args: UseArgs,
}

impl UseHandler {
    pub fn new(args: UseArgs) -> Self {
        Self { args }
    }
}

impl UseHandler {
    /// Whether the version just selected can build for the card in this machine.
    ///
    /// Returns the verdict and, when it is `false`, the sentence to print. The card is read
    /// once and the list once, so the prose and the document cannot disagree, and a machine
    /// with no card answers `(None, None)` rather than warning about hardware it cannot see.
    fn card_warning(version: &str, nvcc: &std::path::Path) -> (Option<bool>, Option<String>) {
        let card = crate::system::gpu::GpuInfo::detect()
            .ok()
            .flatten()
            .and_then(|gpu| gpu.compute_capability);
        let Some(card) = card else {
            return (None, None);
        };
        let Some(support) =
            crate::system::toolkit_arch::CardSupport::inspect(version, nvcc, Some(card))
        else {
            return (None, None);
        };
        let note = match (support.card.as_deref(), support.card_supported) {
            (Some(card), Some(false)) => Some(format!(
                "CUDA {version} cannot build for the {card} card in this machine: its newest \
                 architecture is {}. `cudamgr doctor` answers this for every toolkit here.",
                support.newest
            )),
            _ => None,
        };
        (support.card_supported, note)
    }
}

#[async_trait]
impl CommandHandler for UseHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        tracing::info!("Switching to CUDA version: {}", self.args.version);
        let mut registry = VersionRegistry::load_or_create().await?;

        let version_info = registry.find_version(&self.args.version);

        let version_info = match version_info {
            Some(v) => v.clone(),
            None => {
                if self.args.install {
                    OutputFormatter::info(&format!(
                        "Version {} not found; installing...",
                        self.args.version
                    ));
                    let installer = DefaultInstaller;
                    let plan = installer
                        .create_plan(&self.args.version, redist::InstallProfile::Toolkit)
                        .await?;
                    installer.execute_plan(&plan).await?;
                    let info = VersionInfo {
                        version: plan.cuda_version.clone(),
                        install_path: plan.install_path.clone(),
                        is_active: false,
                        install_date: Timestamp::now(),
                        size_bytes: 0,
                    };
                    let to_add = info.clone();
                    registry
                        .update(|r| {
                            r.add_version(to_add);
                            Ok(())
                        })
                        .await?;
                    info
                } else {
                    return Err(CudaMgrError::Cli(format!(
                        "CUDA version '{}' is not installed. Run 'cudamgr install {}' or 'cudamgr use {} --install' first.",
                        self.args.version, self.args.version, self.args.version
                    )));
                }
            }
        };

        // A partial tree (no `nvcc`) is a real install profile and may be selected;
        // a directory that is not there is a registry entry, not an install.
        ensure_toolkit_on_disk(&version_info)?;

        let version = version_info.version.clone();
        registry.update(|r| r.set_active_version(&version)).await?;

        let bin_path = version_info.install_path.join("bin");
        let nvcc_path = bin_path.join(if cfg!(windows) { "nvcc.exe" } else { "nvcc" });

        // The driver question, at the moment of selection. `install` warns before the
        // download and `list` marks the row, but the person who just switched to a version
        // this driver cannot run is the one who can change their mind in one line, and a
        // program built against it would fail at run time with an error that names no
        // version. Asked once, so the prose and the document cannot disagree.
        let driver_version = crate::system::driver::DriverInfo::detect()
            .ok()
            .flatten()
            .map(|info| info.version);
        let driver_support =
            REGISTRY.driver_support(&version_info.version, driver_version.as_deref());
        let driver_note = driver_support_warning(
            &driver_support,
            &version_info.version,
            DriverMoment::Selection,
        );

        // The card question, at the same moment as the driver one. A toolkit whose `nvcc`
        // predates the silicon compiles for an architecture the card does not have, and the
        // error arrives later, in a build log, naming `nvcc` rather than the version just
        // selected. The selection still happens: cross-compiling for another machine is a
        // real reason to pick an older toolkit, so this is a warning and not a refusal.
        let (card_supported, card_note) = Self::card_warning(&version_info.version, &nvcc_path);

        // The registry write above has already happened, so the document describes what
        // is true now, including `nvcc_present: false` for a version whose tree is
        // damaged. A caller that wants to fail its build can read that field; the exit
        // code stays 0 because selecting the version did succeed.
        if crate::cli::json::enabled() {
            use serde::Serialize;

            #[derive(Serialize)]
            struct Data {
                version: String,
                path: String,
                nvcc_present: bool,
                /// The parent shell was not modified. This is the field that stops a
                /// script from believing `use` exported anything.
                shell_changed: bool,
                /// Which `nvcc` a shell would reach after this selection. Same
                /// shape as `current`, so a caller reads one schema.
                path_shadow: crate::system::path_shadow::PathShadow,
                /// Whether this machine's driver can run the version just selected.
                /// `None` when no driver could be read, which is every container: a
                /// missing answer is not a `false`.
                runnable: Option<bool>,
                /// The sentence a person needs when it cannot, because the JSON path is
                /// the branch that runs in CI and the prose one does not.
                #[serde(skip_serializing_if = "Option::is_none")]
                driver_warning: Option<String>,
                /// Whether this toolkit can build for the card in this machine. `None`
                /// when there is no card to ask about, which is every build host.
                card_supported: Option<bool>,
                /// The sentence that goes with `false`, because the JSON branch is the
                /// one that runs in CI and the prose one does not.
                #[serde(skip_serializing_if = "Option::is_none")]
                card_warning: Option<String>,
            }

            crate::cli::json::emit(
                "use",
                Data {
                    version: version_info.version.clone(),
                    path: version_info.install_path.display().to_string(),
                    nvcc_present: nvcc_path.exists(),
                    shell_changed: false,
                    path_shadow: crate::system::path_shadow::inspect(
                        Some(&bin_path),
                        Some(&version_info.version),
                    ),
                    runnable: driver_support.adequate,
                    driver_warning: driver_note.clone(),
                    card_supported,
                    card_warning: card_note.clone(),
                },
            )?;
            return Ok(());
        }

        if !nvcc_path.exists() {
            OutputFormatter::warning(&format!(
                "nvcc not found at {}; PATH will not work until you reinstall: cudamgr install {} --force",
                nvcc_path.display(),
                version_info.version
            ));
            println!();
        }

        OutputFormatter::success(&format!(
            "Active CUDA version is now {}",
            version_info.version
        ));
        println!("  {}", version_info.install_path.display());
        println!();

        // Warn here, at the moment of selection. `current` and `doctor` say the
        // same thing, but the person who just chose 12.6 is the one who can fix
        // it in one line, and a diagnostic command they may never run is not
        // where this should first appear.
        let shadow =
            crate::system::path_shadow::inspect(Some(&bin_path), Some(&version_info.version));
        if let Some(note) = shadow.note() {
            OutputFormatter::warning(&note);
            println!();
        }
        if let Some(note) = &driver_note {
            OutputFormatter::warning(note);
            println!();
        }
        if let Some(note) = &card_note {
            OutputFormatter::warning(note);
            println!();
        }

        // A CLI cannot mutate its parent shell, so be explicit about what did
        // and did not happen instead of claiming a PATH change we did not make.
        #[cfg(windows)]
        {
            let path_mgr = PathManager::new();
            match path_mgr.add_cuda_to_path(&bin_path).await {
                Ok(()) => {
                    println!("  Added to your user PATH. New terminals will use it automatically.");
                    println!("  This terminal, right now:");
                }
                Err(e) => {
                    OutputFormatter::warning(&format!("Could not update your user PATH: {}", e));
                    println!("  This terminal, right now:");
                }
            }
            println!(
                "    {} env --shell powershell | Invoke-Expression",
                env!("CARGO_PKG_NAME")
            );
        }
        #[cfg(not(windows))]
        {
            println!("  This affects new shells once the hook is installed:");
            println!(
                "    eval \"$({} init)\"   # then add it to your shell profile",
                env!("CARGO_PKG_NAME")
            );
            println!();
            println!("  Or apply it to this shell only:");
            println!("    eval \"$({} env)\"", env!("CARGO_PKG_NAME"));
        }
        println!();
        Ok(())
    }
}

/// Total size of a directory tree, used when the manifest omits sizes.
fn dir_size(path: &std::path::Path) -> u64 {
    fn walk(dir: &std::path::Path, total: &mut u64) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                walk(&entry.path(), total);
            } else {
                *total = total.saturating_add(meta.len());
            }
        }
    }
    let mut total = 0;
    walk(path, &mut total);
    total
}

/// A resolved CUDA installation together with where the choice came from.
pub struct ResolvedVersion {
    pub info: VersionInfo,
    pub source: VersionSource,
}

/// Decide which installation is active.
///
/// Precedence: explicit `--version`, then `.cuda-version` walking up from the
/// current directory, then the version recorded by `cudamgr use`.
pub async fn resolve_active_version(
    explicit: Option<&str>,
) -> CudaMgrResult<Option<ResolvedVersion>> {
    resolve_active_version_in(explicit, None).await
}

/// The same answer for a directory the caller names, which is what `current --dir` needs.
pub async fn resolve_active_version_in(
    explicit: Option<&str>,
    dir: Option<&std::path::Path>,
) -> CudaMgrResult<Option<ResolvedVersion>> {
    let registry = VersionRegistry::load_or_create().await?;

    if let Some(version) = explicit {
        let info = pick_version(&registry, version)?;
        return Ok(Some(ResolvedVersion {
            info,
            source: VersionSource::Explicit,
        }));
    }

    let cwd = match dir {
        Some(named) => named.to_path_buf(),
        None => std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
    };
    if let Some((version, file)) = crate::config::session::read_pinned_version(&cwd)? {
        // The pin is committed to repositories, so the person at this branch is
        // routinely someone who never installed that version, a teammate
        // cloning, or the same developer on a second machine. "CUDA 12.6.3 is
        // not installed" then reads as a non-sequitur, because nothing they
        // typed mentioned 12.6.3. Name the file that asked, and the way out.
        let installed: Vec<&str> = registry
            .versions
            .iter()
            .map(|v| v.version.as_str())
            .collect();
        let info = pick_version(&registry, &version).map_err(|_| {
            CudaMgrError::Version(crate::error::VersionError::NotFound(
                pinned_missing_message(&file, &version, &installed),
            ))
        })?;
        return Ok(Some(ResolvedVersion {
            info,
            source: VersionSource::Pinned(file),
        }));
    }

    if let Some(active) = registry.active_version.clone() {
        if let Some(info) = registry.get_version(&active) {
            return Ok(Some(ResolvedVersion {
                info: info.clone(),
                source: VersionSource::Global,
            }));
        }
        // The registry points at something that is no longer installed.
        return Err(CudaMgrError::Version(crate::error::VersionError::NotFound(
            format!(
                "Active version {} is no longer installed. Run 'cudamgr use <version>' to pick another.",
                active
            ),
        )));
    }

    Ok(None)
}

/// Pick one installation by exact version or unambiguous prefix.
///
/// An ambiguous prefix is an error that lists the candidates: silently picking
/// the first match would switch the user to an arbitrary patch release.
fn pick_version(registry: &VersionRegistry, requested: &str) -> CudaMgrResult<VersionInfo> {
    if let Some(exact) = registry.get_version(requested) {
        return Ok(exact.clone());
    }

    let prefix = format!("{}.", requested);
    let matches: Vec<&VersionInfo> = registry
        .versions
        .iter()
        .filter(|v| v.version.starts_with(&prefix))
        .collect();

    match matches.len() {
        0 => Err(CudaMgrError::Version(crate::error::VersionError::NotFound(
            format!(
                "CUDA {} is not installed. Run 'cudamgr list' to see installed versions, or 'cudamgr install {}'.",
                requested, requested
            ),
        ))),
        1 => Ok(matches[0].clone()),
        _ => {
            let options: Vec<String> = matches.iter().map(|v| v.version.clone()).collect();
            Err(CudaMgrError::Version(crate::error::VersionError::NotFound(
                format!(
                    "CUDA {} matches several installed versions: {}. Specify one exactly.",
                    requested,
                    options.join(", ")
                ),
            )))
        }
    }
}

pub struct EnvHandler {
    args: EnvArgs,
}

impl EnvHandler {
    pub fn new(args: EnvArgs) -> Self {
        Self { args }
    }
}

#[async_trait]
impl CommandHandler for EnvHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        let shell = match &self.args.shell {
            Some(name) => crate::config::session::Shell::parse(name)?,
            None => crate::config::session::Shell::detect(),
        };

        let resolved = resolve_active_version(self.args.cuda_version.as_deref()).await?;
        let Some(resolved) = resolved else {
            return Err(CudaMgrError::Cli(
                "No active CUDA version. Run 'cudamgr use <version>' or create a .cuda-version file."
                    .to_string(),
            ));
        };

        // Print nothing when the tree is gone: the hook evaluates stdout, so the
        // honest answer is an error on stderr and a shell left exactly as it was.
        ensure_toolkit_on_disk(&resolved.info)?;

        let config = CudaMgrConfig::load()?;

        // The document is for scripts, the fragment is for `eval`. Only the typed flag turns
        // this into JSON: a profile that exports `CUDAMGR_JSON=1` for its other commands must
        // not silently replace the fragment the shell hook evaluates on every `cd`.
        if crate::cli::json::explicit() {
            let lib = crate::config::session::library_dirs(&resolved.info.install_path)
                .first()
                .cloned()
                .unwrap_or_else(|| resolved.info.install_path.join("lib"));
            let active = VersionRegistry::load_or_create()
                .await
                .ok()
                .and_then(|registry| registry.active_version)
                .is_some_and(|version| version == resolved.info.version);
            crate::cli::json::emit(
                "env",
                serde_json::json!({
                    "version": resolved.info.version,
                    "cuda_home": resolved.info.install_path,
                    "path_prepend": resolved.info.install_path.join("bin"),
                    // Windows has no `LD_LIBRARY_PATH`; the runtime is found beside the
                    // executable. Null rather than a path a consumer might export.
                    "ld_library_path": if cfg!(windows) {
                        serde_json::Value::Null
                    } else {
                        serde_json::json!(lib)
                    },
                    "active": active,
                }),
            )?;
            return Ok(());
        }
        if crate::cli::json::enabled() {
            eprintln!(
                "ℹ️  CUDAMGR_JSON is set, but `env` prints a shell fragment for `eval`. Pass \
                 --json explicitly to get the document instead."
            );
        }

        print!(
            "{}",
            crate::config::session::render_env(
                &resolved.info.install_path,
                &config.install_dir,
                shell
            )
        );
        Ok(())
    }
}

pub struct BugreportHandler {
    args: BugreportArgs,
}

impl BugreportHandler {
    pub fn new(args: BugreportArgs) -> Self {
        Self { args }
    }
}

#[async_trait]
impl CommandHandler for BugreportHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        let exe = std::env::current_exe().map_err(|error| {
            CudaMgrError::Cli(format!(
                "Cannot find this binary to collect from: {error}. \
                 Run `cudamgr doctor --json` and `cudamgr list --json` by hand instead."
            ))
        })?;
        let redaction = crate::cli::bugreport::Redaction::from_environment();
        let body = crate::cli::bugreport::build(&exe, &redaction);

        if let Some(path) = &self.args.output {
            crate::cli::bugreport::write_report(path, &body)?;
            // The path is worth printing; the report is not, it is in the file.
            // `emit` writes JSON whether or not `--json` was asked for, so the
            // prose path must not call it: the first version printed a stray
            // envelope next to the success line.
            if crate::cli::json::enabled() {
                crate::cli::json::emit(
                    "bugreport",
                    serde_json::json!({
                        "path": path.display().to_string(),
                        "bytes": body.len(),
                        "redactions_applied": redaction.changed(),
                        "uploaded": false,
                    }),
                )?;
            } else {
                OutputFormatter::success(&format!(
                    "Wrote {}. Nothing was uploaded.",
                    path.display()
                ));
            }
            return Ok(());
        }

        if crate::cli::json::enabled() {
            crate::cli::json::emit(
                "bugreport",
                serde_json::json!({
                    "report": body,
                    "redactions_applied": redaction.changed(),
                    "uploaded": false,
                }),
            )?;
            return Ok(());
        }

        print!("{body}");
        Ok(())
    }
}

pub struct ExplainHandler {
    args: ExplainArgs,
}

impl ExplainHandler {
    pub fn new(args: ExplainArgs) -> Self {
        Self { args }
    }

    /// The text to explain, from the argument, a file, or stdin when it is piped.
    fn text(&self) -> CudaMgrResult<String> {
        use std::io::Read;
        let text = match (&self.args.message, &self.args.file) {
            (Some(message), _) => message.clone(),
            (None, Some(path)) => std::fs::read_to_string(path).map_err(|error| {
                CudaMgrError::Cli(format!("Cannot read {}: {error}", path.display()))
            })?,
            (None, None) => {
                let mut buffer = String::new();
                std::io::stdin()
                    .read_to_string(&mut buffer)
                    .map_err(|error| CudaMgrError::Cli(format!("Cannot read stdin: {error}")))?;
                buffer
            }
        };
        // An empty explanation would be a confident answer about nothing, which is the one
        // thing a diagnostic command must not print.
        if text.trim().is_empty() {
            return Err(CudaMgrError::Cli(
                "Nothing to explain. Pass the error text, `--file <path>`, or pipe it in."
                    .to_string(),
            ));
        }
        Ok(text)
    }
}

impl ExplainHandler {
    /// A build log, answered line by line.
    ///
    /// The exit code stays 0 whatever it finds: this is a reading aid for a log, not a verdict
    /// about a build, and a script that pipes every log through it should not fail on the ones
    /// with nothing to say. The count of lines read is in the answer so "nothing recognised"
    /// can never be confused with "nothing read".
    fn scan(&self, text: &str) -> CudaMgrResult<()> {
        let failures = crate::install::verify::scan_log(text);
        let lines = text.lines().filter(|line| !line.trim().is_empty()).count();

        if crate::cli::json::enabled() {
            let entries: Vec<serde_json::Value> = failures
                .iter()
                .map(|failure| {
                    let explanation = crate::install::verify::explain_compile_error(
                        &failure.text,
                        &crate::install::verify::ExplainContext::default(),
                    );
                    serde_json::json!({
                        "line": failure.line,
                        "kind": failure.kind.tag(),
                        "text": failure.text,
                        "cause": explanation.cause,
                        "fix": explanation.fix,
                    })
                })
                .collect();
            crate::cli::json::emit(
                "explain",
                serde_json::json!({
                    "scan": true,
                    "lines": lines,
                    "recognised": failures.len(),
                    "failures": entries,
                }),
            )?;
            return Ok(());
        }

        if failures.is_empty() {
            println!();
            println!(
                "  Nothing in {lines} lines matches a failure this version knows. The log is \
                 quoted as it is, and `cudamgr bugreport` collects what a maintainer needs."
            );
            return Ok(());
        }

        OutputFormatter::section(&format!(
            "{} recognised in {lines} lines",
            if failures.len() == 1 {
                "1 failure".to_string()
            } else {
                format!("{} failures", failures.len())
            }
        ));
        // One explanation per kind: a log with forty undefined references from one Makefile
        // needs the fix once, at the top, not forty times.
        let mut explained: Vec<&'static str> = Vec::new();
        for failure in &failures {
            println!(
                "  line {:<5} {:<14} {}",
                failure.line,
                failure.kind.tag(),
                failure.text
            );
            let kind = failure.kind.tag();
            if explained.contains(&kind) {
                continue;
            }
            explained.push(kind);
            let explanation = crate::install::verify::explain_compile_error(
                &failure.text,
                &crate::install::verify::ExplainContext::default(),
            );
            println!("         cause: {}", explanation.cause);
            println!("         fix:   {}", explanation.fix);
        }
        println!();
        Ok(())
    }
}

#[async_trait]
impl CommandHandler for ExplainHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        let text = self.text()?;
        if self.args.scan {
            return self.scan(&text);
        }
        // This machine's driver and its ceiling, when both can be read. Detection is best
        // effort: a container without `nvidia-smi` has neither, and the answer then names the
        // command that will print them instead of inventing a number.
        let driver = crate::system::driver::DriverInfo::detect()
            .ok()
            .flatten()
            .and_then(|info| {
                REGISTRY
                    .get_max_cuda_version(&info.version)
                    .map(|ceiling| (info.version, ceiling))
            });
        let explanation = crate::install::verify::explain_compile_error(
            &text,
            &crate::install::verify::ExplainContext {
                host: None,
                driver: driver
                    .as_ref()
                    .map(|(installed, ceiling)| (installed.as_str(), ceiling.as_str())),
            },
        );
        let kind = explanation.kind.tag();
        let matched = explanation.kind != crate::install::verify::FailureKind::Other;

        if crate::cli::json::enabled() {
            // The window is absent rather than null when nvcc did not state one: a script
            // asking `window != null` should get "nvcc did not say", not a field that looks
            // like an answer.
            let mut document = serde_json::json!({
                "kind": kind,
                "matched": matched,
                "cause": explanation.cause,
                "fix": explanation.fix,
            });
            if let Some(window) = &explanation.window {
                document["window"] = serde_json::json!(window);
            }
            crate::cli::json::emit("explain", document)?;
            // A message this version does not know is not a failure of the command: the
            // answer is "here is the text, and here is where to take it". Exit stays 0 so
            // a script can call this on every line of a build log.
            return Ok(());
        }

        OutputFormatter::section("What nvcc said");
        for line in text.lines().filter(|line| !line.trim().is_empty()).take(6) {
            println!("  {line}");
        }
        println!();
        println!("  cause: {}", explanation.cause);
        if let Some(window) = &explanation.window {
            println!("  window: {window} (nvcc's own limit, from the message above)");
        }
        println!("  fix:   {}", explanation.fix);
        if matched {
            OutputFormatter::info(&format!("classified as {kind}"));
        } else {
            OutputFormatter::warning(
                "Nothing here recognises that message, so it is quoted rather than diagnosed.",
            );
        }
        Ok(())
    }
}

/// `Compatible` is a claim about the machine, and it used to ignore the selection.
///
/// A host that can run CUDA with a selection pointing at a deleted directory is
/// not a clean bill of health: the question `doctor` exists to answer ("can I
/// build here") is "not with the version you selected". The status moves one step,
/// and never down: `Incompatible` stays `Incompatible`.
fn status_accounting_for_selection(
    status: crate::system::CompatibilityStatus,
    selection: Option<crate::system::path_shadow::ShadowState>,
) -> crate::system::CompatibilityStatus {
    use crate::system::path_shadow::ShadowState;
    use crate::system::CompatibilityStatus;

    if selection == Some(ShadowState::Missing) && matches!(status, CompatibilityStatus::Compatible)
    {
        return CompatibilityStatus::CompatibleWithWarnings;
    }
    status
}

/// A registry entry is a claim about the disk, and the disk can disagree.
///
/// `list` has flagged a broken tree as `[no nvcc - reinstall with --force]` for a
/// while, but the commands that hand a toolkit to a shell never looked: `env`
/// exported `CUDA_HOME` pointing at a directory that no longer existed, exit 0, and
/// the shell hook runs `env` on every `cd`. The user's next `nvcc` then fails with an
/// error that names no cause, or finds this machine's older toolkit in `/opt/cuda`
/// and compiles against headers nobody chose.
///
/// The check is deliberately about the directory, not about `nvcc`: a profile
/// installed without the compiler has no `nvcc` and is a legitimate tree, while a
/// directory that is not there is a registry entry rather than an install.
fn ensure_toolkit_on_disk(info: &VersionInfo) -> CudaMgrResult<()> {
    if info.install_path.is_dir() {
        return Ok(());
    }
    Err(CudaMgrError::Cli(format!(
        "CUDA {} is in the registry, but {} is not on disk. Reinstall it with \
         `cudamgr install {} --force`, or forget it with `cudamgr uninstall {}`. \
         It was not activated.",
        info.version,
        info.install_path.display(),
        info.version,
        info.version
    )))
}

pub struct CurrentHandler {
    args: CurrentArgs,
}

impl CurrentHandler {
    pub fn new(args: CurrentArgs) -> Self {
        Self { args }
    }
}

#[async_trait]
impl CommandHandler for CurrentHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        // `--dir` answers the question the hook would answer after a `cd` there, so a
        // script can ask about a tree it is not standing in. The resolver is the same one,
        // with the directory handed to it.
        let resolved = resolve_active_version_in(None, self.args.dir.as_deref()).await?;

        // Machine output first: `ok` stays true with `active: null` when nothing
        // is selected. That is a legitimate state, not a failure, and a CI gate
        // reads `data.active` rather than scraping the exit code for it.
        if crate::cli::json::enabled() {
            use serde::Serialize;

            #[derive(Serialize)]
            struct CurrentData {
                active: Option<String>,
                path: Option<String>,
                selected_by: Option<String>,
                nvcc_present: Option<bool>,
                /// The registry names this version and the directory is not there.
                /// `active` alone said "selected" for a tree that had been deleted.
                missing: Option<bool>,
                on_path: Option<bool>,
                /// Order, not membership: `on_path` says whether the selected
                /// bin appears at all, this says whether a shell reaches it
                /// first.
                path_shadow: Option<crate::system::path_shadow::PathShadow>,
            }

            return match resolved {
                Some(resolved) => {
                    let bin = resolved.info.install_path.join("bin");
                    let nvcc = bin.join(if cfg!(windows) { "nvcc.exe" } else { "nvcc" });
                    let on_path = PathManager::new().is_cuda_in_path(&bin).unwrap_or(false);
                    let path_shadow = crate::system::path_shadow::inspect(
                        Some(&bin),
                        Some(&resolved.info.version),
                    );
                    crate::cli::json::emit(
                        "current",
                        CurrentData {
                            active: Some(resolved.info.version),
                            path: Some(resolved.info.install_path.display().to_string()),
                            selected_by: Some(resolved.source.describe()),
                            nvcc_present: Some(nvcc.is_file()),
                            missing: Some(!resolved.info.install_path.is_dir()),
                            on_path: Some(on_path),
                            path_shadow: Some(path_shadow),
                        },
                    )
                }
                None => crate::cli::json::emit(
                    "current",
                    CurrentData {
                        active: None,
                        path: None,
                        selected_by: None,
                        nvcc_present: None,
                        missing: None,
                        on_path: None,
                        path_shadow: None,
                    },
                ),
            };
        }

        let Some(resolved) = resolved else {
            OutputFormatter::section("Active CUDA version");
            println!("  No active version.");
            println!("\n  Install one with 'cudamgr install 12.6', then 'cudamgr use 12.6'.");
            return Ok(());
        };

        let bin = resolved.info.install_path.join("bin");
        let nvcc = bin.join(if cfg!(windows) { "nvcc.exe" } else { "nvcc" });
        let on_path = PathManager::new().is_cuda_in_path(&bin).unwrap_or(false);

        // Membership is not the question a shell asks: it takes the first
        // `nvcc` in `PATH`, so a selected bin that is present but late loses,
        // and this command used to answer "active in this shell" anyway.
        let shadow = crate::system::path_shadow::inspect(Some(&bin), Some(&resolved.info.version));

        OutputFormatter::section("Active CUDA version");
        println!("  Version   {}", resolved.info.version);
        println!("  Path      {}", resolved.info.install_path.display());
        println!("  Selected  {}", resolved.source.describe());
        if !resolved.info.install_path.is_dir() {
            // `list` already flagged this tree; `current` called it active.
            println!(
                "  State     MISSING: the directory is not on disk. Reinstall it with \
                 'cudamgr install {} --force', or drop it with 'cudamgr uninstall {}'.",
                resolved.info.version, resolved.info.version
            );
        }
        println!(
            "  nvcc      {}",
            if nvcc.is_file() {
                "present"
            } else {
                "MISSING (reinstall with --force)"
            }
        );
        println!("  Runs      {}", shadow.resolved_display());
        println!(
            "  PATH      {}",
            match shadow.state() {
                crate::system::path_shadow::ShadowState::Shadowed =>
                    "another nvcc comes first, see below".to_string(),
                // A stale PATH entry survives `rm -rf` on the tree, so membership
                // alone would answer "active in this shell" for a directory that
                // is not there.
                crate::system::path_shadow::ShadowState::Missing => {
                    "nothing to activate: the selected tree is not on disk".to_string()
                }
                _ if on_path => "active in this shell".to_string(),
                _ => format!(
                    "not active, run: eval \"$({} env)\"",
                    env!("CARGO_PKG_NAME")
                ),
            }
        );
        if let Some(note) = shadow.note() {
            println!();
            OutputFormatter::warning(&note);
        }
        Ok(())
    }
}

pub struct PinHandler {
    args: PinArgs,
}

impl PinHandler {
    pub fn new(args: PinArgs) -> Self {
        Self { args }
    }
}

#[async_trait]
impl CommandHandler for PinHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        let cwd = std::env::current_dir()
            .map_err(|e| CudaMgrError::Cli(format!("Cannot determine current directory: {}", e)))?;

        if self.args.remove {
            let path = cwd.join(crate::config::session::VERSION_FILE);
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    OutputFormatter::success(&format!("Removed {}", path.display()));
                    Ok(())
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    OutputFormatter::info("No .cuda-version file in this directory.");
                    Ok(())
                }
                Err(e) => Err(e.into()),
            }
        } else if let Some(version) = &self.args.cuda_version {
            // The pinned version must exist, otherwise the shell hook would
            // put the user in a broken state on every `cd`.
            let registry = VersionRegistry::load_or_create().await?;
            let info = pick_version(&registry, version)?;
            // The registry said it exists; the disk gets a vote too. A pin to a
            // missing tree breaks every `cd` into this directory, which is exactly
            // the failure that resolving through `pick_version` was meant to stop.
            ensure_toolkit_on_disk(&info)?;
            let path = crate::config::session::write_pinned_version(&cwd, &info.version)?;
            OutputFormatter::success(&format!(
                "Pinned CUDA {} in {}",
                info.version,
                path.display()
            ));
            println!(
                "\n  Apply it now with: eval \"$({} env)\"",
                env!("CARGO_PKG_NAME")
            );
            println!(
                "  Or install the shell hook: {} init",
                env!("CARGO_PKG_NAME")
            );
            Ok(())
        } else {
            match crate::config::session::read_pinned_version(&cwd)? {
                Some((version, file)) => {
                    OutputFormatter::section("Pinned CUDA version");
                    println!("  Version  {}", version);
                    println!("  File     {}", file.display());
                    Ok(())
                }
                None => Err(CudaMgrError::Cli(
                    "No .cuda-version file found in this directory or its parents. Pass a version to create one."
                        .to_string(),
                )),
            }
        }
    }
}

pub struct CompletionsHandler {
    args: CompletionsArgs,
}

impl CompletionsHandler {
    pub fn new(args: CompletionsArgs) -> Self {
        Self { args }
    }

    /// Render a completion script for `shell` into `out`.
    ///
    /// Split from `execute` so a test can assert on the text instead of capturing
    /// the process's stdout, which cannot be done safely while other tests run.
    pub fn render(shell: clap_complete::Shell, out: &mut impl std::io::Write) {
        use clap::CommandFactory;
        let mut command = crate::cli::Cli::command();
        let name = command.get_name().to_string();
        clap_complete::generate(shell, &mut command, name, out);
    }
}

#[async_trait]
impl CommandHandler for CompletionsHandler {
    /// Note this one deliberately ignores `--json`.
    ///
    /// Every other command has a structured form worth serialising; a completion
    /// script *is* the output, and wrapping it in a JSON string would help nobody,
    /// `cudamgr completions bash > f` is the only way anyone uses it.
    async fn execute(&self) -> CudaMgrResult<()> {
        // Render into memory first. `clap_complete::generate` writes through a
        // closure it cannot fail, so handing it a real pipe turns EPIPE into a
        // panic. `cudamgr completions bash | head` crashed with a broken-pipe
        // backtrace before this buffer existed.
        let mut script = Vec::new();
        Self::render(self.args.shell, &mut script);

        let mut stdout = std::io::stdout().lock();
        match stdout.write_all(&script).and_then(|()| stdout.flush()) {
            Ok(()) => Ok(()),
            // The reader closed early. That is their choice, not our failure:
            // exit 0 quietly, which is what every pipeline-friendly tool does.
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

pub struct InitHandler {
    args: InitArgs,
}

impl InitHandler {
    pub fn new(args: InitArgs) -> Self {
        Self { args }
    }
}

#[async_trait]
impl CommandHandler for InitHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        let shell = match self.args.shell()? {
            Some(name) => crate::config::session::Shell::parse(&name)?,
            None => crate::config::session::Shell::detect(),
        };
        // `--shell github` is an env-file format, not a shell with a `cd` hook.
        // Printing an empty string would look like success and leave the user
        // with a hook that does nothing.
        if shell == crate::config::session::Shell::Github {
            return Err(CudaMgrError::Cli(
                "`--shell github` has no shell hook: it produces $GITHUB_ENV lines for \
                 `cudamgr env`. Pass a real shell to `cudamgr init`."
                    .to_string(),
            ));
        }
        print!(
            "{}",
            crate::config::session::render_hook(shell, env!("CARGO_PKG_NAME"))
        );
        Ok(())
    }
}

pub struct ListHandler {
    args: ListArgs,
}

impl ListHandler {
    pub fn new(args: ListArgs) -> Self {
        Self { args }
    }
}

#[async_trait]
impl CommandHandler for ListHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        tracing::info!("Listing CUDA versions, available: {}", self.args.available);

        if crate::cli::json::enabled() {
            return Self::emit_json(self.args.available).await;
        }

        if self.args.available {
            Self::list_available(&self.args.verbose).await?;
        } else {
            let registry = VersionRegistry::load_or_create().await?;
            Self::list_installed(&registry, &self.args.verbose)?;
        }

        Ok(())
    }
}

/// The machine-readable view of `list`.
///
/// It follows the same sources as the text view rather than re-deriving them, and
/// it always carries every key the schema documents, an editor plugin should not
/// have to guess whether a field is missing because it is empty or because the
/// flag was not passed. `available` is the one exception: it is omitted unless
/// asked for, because producing it can hit the network.
impl ListHandler {
    async fn emit_json(available: bool) -> CudaMgrResult<()> {
        use serde::Serialize;

        #[derive(Serialize)]
        struct Installed {
            version: String,
            path: String,
            active: bool,
            nvcc_present: bool,
            size_bytes: u64,
            /// `Some(false)` when this machine's driver cannot run this CUDA line, `None`
            /// when there is no driver to ask. In the document because the prose answer
            /// is a sentence a person reads, and a gate reads this field.
            runnable: Option<bool>,
        }

        #[derive(Serialize)]
        struct Detected {
            version: String,
            path: String,
            active: bool,
            managed_by_cudamgr: bool,
        }

        #[derive(Serialize)]
        struct Available {
            version: String,
            min_driver: Option<String>,
            /// `Some(false)` when the driver detected here cannot run this
            /// version. `None` when there is no driver or the table has no
            /// range for it, which is not the same answer as `Some(true)`.
            runnable: Option<bool>,
        }

        #[derive(Serialize)]
        struct ListData {
            active: Option<String>,
            installed: Vec<Installed>,
            detected: Vec<Detected>,
            #[serde(skip_serializing_if = "Option::is_none")]
            available: Option<Vec<Available>>,
            #[serde(skip_serializing_if = "Option::is_none")]
            available_source: Option<&'static str>,
            /// The driver detected here, and the newest CUDA line it runs.
            #[serde(skip_serializing_if = "Option::is_none")]
            driver: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            driver_max_cuda: Option<String>,
        }

        let registry = VersionRegistry::load_or_create().await?;
        let detected = CudaInstallation::detect_all_installations()?;
        let active = resolve_active_version(None)
            .await
            .ok()
            .flatten()
            .map(|resolved| resolved.info.version);

        let managed = registry
            .versions
            .iter()
            .map(|v| (v.version.clone(), v.install_path.display().to_string()))
            .collect::<Vec<_>>();

        // Asked once, before the entries are built, so the prose and the document cannot
        // answer the driver question differently.
        let installed_driver = crate::system::driver::DriverInfo::detect()
            .ok()
            .flatten()
            .map(|info| info.version);

        let installed = registry
            .versions
            .iter()
            .map(|v| Installed {
                version: v.version.clone(),
                path: v.install_path.display().to_string(),
                active: v.is_active,
                runnable: REGISTRY
                    .driver_support(&v.version, installed_driver.as_deref())
                    .adequate,
                nvcc_present: v
                    .install_path
                    .join("bin")
                    .join(if cfg!(windows) { "nvcc.exe" } else { "nvcc" })
                    .is_file(),
                // The tree on disk, not the number recorded at install time: a registry
                // `size_bytes` goes stale the moment a file is added or removed by hand,
                // and `doctor` already answers with the walk. One question, one answer.
                size_bytes: tree_bytes(&v.install_path),
            })
            .collect();

        let detected_entries = detected
            .installations
            .iter()
            .map(|i| Detected {
                version: i.version.clone(),
                path: i.install_path.display().to_string(),
                active: i.is_active,
                managed_by_cudamgr: managed.iter().any(|(version, path)| {
                    *version == i.version && *path == i.install_path.display().to_string()
                }),
            })
            .collect();

        let (available_versions, available_source) = if available {
            let client = crate::install::downloader::build_client()?;
            match redist::fetch_available_versions(&client).await {
                // `nvidia-index-cache` is a different claim from `nvidia-index`:
                // it can be missing a release published since it was written,
                // and a JSON reader has to be able to tell.
                Ok(available) => (available.versions, Some(available.source.as_str())),
                Err(e) => {
                    tracing::debug!("Falling back to the built-in registry: {}", e);
                    (REGISTRY.available_cuda_versions(), Some("builtin-registry"))
                }
            }
        } else {
            (Vec::new(), None)
        };

        let minimums: std::collections::HashMap<String, String> = REGISTRY
            .available_cuda_versions_with_min_driver()
            .into_iter()
            .collect();

        let driver_version = installed_driver;
        let driver_max_cuda = driver_version
            .as_deref()
            .and_then(|driver| REGISTRY.get_max_cuda_version(driver));

        let available_entries = available_source.map(|_| {
            available_versions
                .into_iter()
                .map(|version| Available {
                    min_driver: minimums.get(&version).cloned(),
                    runnable: REGISTRY
                        .driver_support(&version, driver_version.as_deref())
                        .adequate,
                    version,
                })
                .collect::<Vec<_>>()
        });

        crate::cli::json::emit(
            "list",
            ListData {
                active,
                installed,
                detected: detected_entries,
                available: available_entries,
                available_source,
                driver_max_cuda,
                driver: driver_version,
            },
        )
    }
}

impl ListHandler {
    /// List CUDA versions that can be installed.
    ///
    /// Asks NVIDIA for the current release index so the list is never stale, and
    /// falls back to the built-in compatibility registry when offline.
    async fn list_available(verbose: &bool) -> CudaMgrResult<()> {
        OutputFormatter::section("Available CUDA versions (installable)");

        // This list is read before a download, which is the last moment the
        // driver question is free. After 3 GB and an extraction, the same fact
        // arrives as a run time error from a program that compiled fine.
        let driver_version = crate::system::driver::DriverInfo::detect()
            .ok()
            .flatten()
            .map(|info| info.version);
        if let Some(version) = &driver_version {
            match REGISTRY.get_max_cuda_version(version) {
                Some(ceiling) => {
                    println!("  Driver: NVIDIA {} runs CUDA up to {}", version, ceiling)
                }
                None => println!("  Driver: NVIDIA {} (newer than this table)", version),
            }
            println!();
        }

        let client = crate::install::downloader::build_client()?;
        let (versions, source, fallback_cause) = match redist::fetch_available_versions(&client)
            .await
        {
            Ok(available) => {
                let source = match (available.source, available.cache_age) {
                    // A cached list is still the real one, but it stops at the
                    // moment it was written, so the line says which copy this is
                    // instead of implying a fresh fetch.
                    (redist::VersionIndexSource::Cache, age) => {
                        let age = age
                            .map(redist::human_age)
                            .unwrap_or_else(|| "an unknown age".to_string());
                        format!("cached NVIDIA release index ({age} old, network unreachable)")
                    }
                    (redist::VersionIndexSource::Network, _) => "NVIDIA release index".to_string(),
                };
                (available.versions, source, None)
            }
            Err(e) => {
                tracing::debug!("Falling back to the built-in registry: {}", e);
                (
                    REGISTRY.available_cuda_versions(),
                    "built-in registry (offline)".to_string(),
                    // "offline" alone is a dead end for anyone whose network is fine
                    // and whose proxy is not. The cause is printed, then the proxy
                    // that was in play, if there is one.
                    Some(Self::first_line(&e.to_string(), 160)),
                )
            }
        };

        if versions.is_empty() {
            println!("  No version data available.");
            return Ok(());
        }

        if *verbose {
            // Driver minimums only exist for versions the registry knows about.
            let known: std::collections::HashMap<String, String> = REGISTRY
                .available_cuda_versions_with_min_driver()
                .into_iter()
                .collect();
            println!("  {:<12} {:<14} This driver", "Version", "Min. driver");
            println!("  {}", "─".repeat(44));
            for version in &versions {
                let driver = known
                    .get(version)
                    .cloned()
                    .unwrap_or_else(|| "not recorded".to_string());
                let support = REGISTRY.driver_support(version, driver_version.as_deref());
                println!(
                    "  {:<12} {:<14} {}",
                    version,
                    driver,
                    crate::system::compatibility::availability_cell(&support)
                );
            }
        } else {
            for version in &versions {
                let support = REGISTRY.driver_support(version, driver_version.as_deref());
                match crate::system::compatibility::availability_note(&support) {
                    Some(note) => println!("  {:<8} {}", version, note),
                    None => println!("  {}", version),
                }
            }
        }

        println!("\n  Version list: {}", source);
        if let Some(cause) = fallback_cause {
            println!("  Cause: {}", cause);
            if let Some(hint) = crate::install::downloader::proxy_hint_line() {
                println!("  {}", hint);
            }
        }
        println!("  Run 'cudamgr install <version>' to install.");
        Ok(())
    }

    /// The first line of a message, capped, for printing inside an indented block.
    ///
    /// reqwest builds multi-paragraph source chains and a raw `to_string()` breaks
    /// the indentation of every line after the first.
    fn first_line(text: &str, cap: usize) -> String {
        let line = text.lines().next().unwrap_or("").trim();
        if line.chars().count() <= cap {
            return line.to_string();
        }
        // Cut on a character boundary: a proxied hostname can be non-ASCII, and
        // slicing a String by bytes would panic on it.
        let mut out: String = line.chars().take(cap).collect();
        out.push_str("...");
        out
    }

    /// List CUDA versions currently installed (cudamgr registry + system-detected).
    /// Toolkit directories this registry does not know about.
    ///
    /// The registry lives at `dirs::data_local_dir()/cudamgr/registry.json`, so an
    /// exported `XDG_DATA_HOME` decides where it is (`docs/kb/testing.md`). Install
    /// CUDA with one value and later run without it - a different shell, cron,
    /// `sudo`, or an XDG change - and the tree is still on disk while `list`
    /// reports nothing. Nothing adopts those directories (that is deliberate), so
    /// the only honest thing to do is say they exist and where the registry was
    /// looked for.
    fn unregistered_toolkit_dirs(
        on_disk: Vec<(String, PathBuf)>,
        registered: &[PathBuf],
    ) -> Vec<(String, PathBuf)> {
        let mut out: Vec<(String, PathBuf)> = on_disk
            .into_iter()
            .filter(|(_, path)| {
                let canonical = std::fs::canonicalize(path).ok();
                !registered.iter().any(|known| {
                    known == path
                        || std::fs::canonicalize(known)
                            .ok()
                            .zip(canonical.as_ref())
                            .is_some_and(|(a, b)| a == *b)
                })
            })
            .collect();
        out.sort();
        out
    }

    /// Directory names under `<install root>/versions`, sorted. A missing or
    /// unreadable root is not an error here: `list` must still print what the
    /// registry says.
    fn toolkit_dirs_on_disk() -> Vec<(String, PathBuf)> {
        let Ok(root) = crate::config::cudamgr_root() else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(root.join("versions")) else {
            return Vec::new();
        };
        let mut out: Vec<(String, PathBuf)> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            // Dot directories are metadata, not toolkits. `.locks` lives in here and
            // was reported as an orphaned CUDA version on the first run after it was
            // introduced, which is exactly the kind of false alarm that teaches users
            // to ignore the warning. No CUDA version starts with a dot.
            .filter(|path| {
                !path
                    .file_name()
                    .map(|name| name.to_string_lossy().starts_with('.'))
                    .unwrap_or(false)
            })
            .filter_map(|path| {
                let name = path.file_name()?.to_string_lossy().into_owned();
                Some((name, path))
            })
            .collect();
        out.sort();
        out
    }

    fn list_installed(registry: &VersionRegistry, verbose: &bool) -> CudaMgrResult<()> {
        let detected = CudaInstallation::detect_all_installations()?;
        // The driver question, asked once for every row. A toolkit this machine's driver
        // cannot run still installs and still compiles, and the failure arrives later as
        // "CUDA driver version is insufficient" from a program that built fine, so the row
        // that names the version is the cheapest place to say it.
        let driver = crate::system::driver::DriverInfo::detect()
            .ok()
            .flatten()
            .map(|info| info.version);
        let unrunnable_note = |version: &str| -> String {
            let support = REGISTRY.driver_support(version, driver.as_deref());
            if support.is_known_problem() {
                format!(
                    " [this driver runs CUDA up to {}]",
                    support.max_cuda.as_deref().unwrap_or("an older line")
                )
            } else {
                String::new()
            }
        };

        OutputFormatter::section("Installed CUDA versions");

        let has_registry = !registry.versions.is_empty();
        let has_detected = !detected.installations.is_empty();

        if has_registry {
            if *verbose {
                println!(
                    "  {:<10} {:<12} {:<8} {:<9} Path (cudamgr)",
                    "Version", "Size", "nvcc", "Profile"
                );
                println!("  {}", "─".repeat(70));
                for v in &registry.versions {
                    // Truncating to whole gigabytes printed "0 GB" for a minimal install,
                    // which reads as a broken tree rather than a small one.
                    let size_str =
                        crate::install::downloader::format_bytes(tree_bytes(&v.install_path));
                    let nvcc_str = if has_nvcc(&v.install_path) {
                        "✓"
                    } else {
                        "no"
                    };
                    // The tree records what installed it. A tree from before 0.6.17
                    // cannot answer, and saying so is better than guessing "minimal"
                    // from a file count that never was part of the contract.
                    let profile = crate::install::marker::ToolkitMarker::read(&v.install_path)
                        .map(|m| m.profile)
                        .unwrap_or_else(|| "not recorded".to_string());
                    let active = if v.is_active { " (selected)" } else { "" };
                    println!(
                        "  {:<10} {:<12} {:<8} {:<9} {}{}{}",
                        v.version,
                        size_str,
                        nvcc_str,
                        profile,
                        v.install_path.display(),
                        active,
                        unrunnable_note(&v.version)
                    );
                }
            } else {
                for v in &registry.versions {
                    let nvcc_ok = has_nvcc(&v.install_path);
                    // "(selected)", not "(active)": an installed version is
                    // active only once `eval "$(cudamgr env)"` has run, and
                    // `list` already prints "(active in PATH)" for the system
                    // toolkit. Two meanings for one word is how a new user ends
                    // up asking why nvcc is not on PATH after installing.
                    let nvcc_note = if nvcc_ok {
                        ""
                    } else {
                        " [no nvcc - reinstall with --force]"
                    };
                    // The size belongs on the row a person reads. It was only in
                    // `--verbose`, from the registry, and `doctor` answered the same
                    // question with a different number.
                    let size =
                        crate::install::downloader::format_bytes(tree_bytes(&v.install_path));
                    let selected = if v.is_active { ", selected" } else { "" };
                    println!(
                        "  {}  {} ({}{}){}{}",
                        v.version,
                        v.install_path.display(),
                        size,
                        selected,
                        nvcc_note,
                        unrunnable_note(&v.version)
                    );
                }
            }
            if has_detected {
                println!();
            }
        }

        // Show system-detected installations not already in registry (by path)
        for inst in &detected.installations {
            if registry
                .versions
                .iter()
                .any(|v| v.install_path == inst.install_path)
            {
                continue;
            }
            if *verbose {
                let size_str = crate::install::downloader::format_bytes(inst.size_bytes);
                let valid = if inst.is_valid() { "✓" } else { "incomplete" };
                println!(
                    "  {:<10} {:<12} {} {}",
                    inst.version,
                    size_str,
                    inst.install_path.display(),
                    valid
                );
            } else {
                let active = if detected
                    .system_cuda
                    .as_ref()
                    .is_some_and(|s| s.nvcc_version.as_deref() == Some(inst.version.as_str()))
                {
                    " (active in PATH)"
                } else {
                    ""
                };
                // The detected rows answer the same disk question as the managed ones:
                // a `/opt/cuda` of 16 GB is the fact that makes a machine short of space.
                let size = crate::install::downloader::format_bytes(
                    inst.size_bytes.max(tree_bytes(&inst.install_path)),
                );
                println!(
                    "  {}  {} ({}{})",
                    inst.version,
                    inst.install_path.display(),
                    size,
                    if active.is_empty() {
                        String::new()
                    } else {
                        format!(
                            ", {}",
                            active.trim_start_matches(" (").trim_end_matches(')')
                        )
                    }
                );
            }
        }

        // Directories under the install root that the registry does not list. Show
        // them only when there are some: on a healthy machine this is empty, so it
        // costs nothing, and when it is not, it is the whole story.
        let registered: Vec<PathBuf> = registry
            .versions
            .iter()
            .map(|v| v.install_path.clone())
            .collect();
        let on_disk = Self::toolkit_dirs_on_disk();
        let orphans = Self::unregistered_toolkit_dirs(on_disk, &registered);
        if !orphans.is_empty() {
            let root = crate::config::cudamgr_root()
                .map(|r| r.join("versions").display().to_string())
                .unwrap_or_else(|_| "~/.cudamgr/versions".to_string());
            println!();
            if orphans.len() == 1 {
                println!("  ⚠️  1 directory under {root} is not in the registry:");
            } else {
                println!(
                    "  ⚠️  {} directories under {root} are not in the registry:",
                    orphans.len()
                );
            }
            for (_, path) in orphans.iter().take(5) {
                println!("      {}", path.display());
            }
            if orphans.len() > 5 {
                println!("      ... and {} more", orphans.len() - 5);
            }
            println!(
                "      CudaMgr reads its registry from {}, under CUDAMGR_HOME or HOME.",
                VersionRegistry::default_path()?.display()
            );
            // Advice that names the right lever and the command that acts on it. It used
            // to say "re-run with the same XDG_DATA_HOME you installed under", which has
            // not moved the registry since 0.13.5 and left the user chasing a variable the
            // line above it never mentions. It then said `cudamgr install {example}
            // --force`, which downloads gigabytes to reclaim a tree that is sitting right
            // there, and said it long after `adopt` existed for exactly that reason: on 22
            // December 2026 this hint still answered a lost registry with a reinstall while
            // `docs/first-run.md` answered it with `adopt`. A tree is never adopted
            // silently, so the honest options are to claim it or to reclaim it.
            let example = orphans
                .first()
                .map(|(version, _)| version.as_str())
                .unwrap_or("<version>");
            println!(
                "      A tree is never adopted silently. Claim one with: cudamgr adopt {example}"
            );
            println!(
                "      adopt verifies it first and names the check that failed. cudamgr gc reclaims the ones you do not want."
            );
        }

        if !has_registry && !has_detected {
            println!("  No CUDA installations found.");
            if let Some(system) = &detected.system_cuda {
                if let Some(v) = &system.nvcc_version {
                    println!("  nvcc in PATH: {} (source not under cudamgr)", v);
                }
            }
            println!("\n  Run 'cudamgr list --available' to see installable versions.");
        }

        if let Some(system) = &detected.system_cuda {
            if let (Some(nvcc_ver), Some(path)) = (&system.nvcc_version, &system.nvcc_path) {
                let in_registry = registry.versions.iter().any(|v| v.version == *nvcc_ver);
                let in_detected = detected
                    .installations
                    .iter()
                    .any(|i| i.version == *nvcc_ver);
                if !in_registry && !in_detected {
                    println!(
                        "\n  System nvcc in PATH: {} at {}",
                        nvcc_ver,
                        path.display()
                    );
                }
            }
        }

        Ok(())
    }
}

pub struct DownloadHandler {
    args: DownloadArgs,
}

impl DownloadHandler {
    pub fn new(args: DownloadArgs) -> Self {
        Self { args }
    }
}

#[async_trait]
impl CommandHandler for DownloadHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        if !crate::install::redist::host_is_supported() {
            return Err(CudaMgrError::Cli(format!(
                "No CUDA redistributable is published for this host ({}-{}). Supported: linux-x86_64, linux-aarch64 (Jetson), linux-sbsa (Grace/Hopper), windows-x86_64.",
                std::env::consts::ARCH,
                std::env::consts::OS
            )));
        }

        let versions: Vec<String> = if self.args.all {
            REGISTRY.available_cuda_versions()
        } else {
            self.args.versions.clone()
        };

        if versions.is_empty() {
            OutputFormatter::warning("No versions to download");
            return Ok(());
        }

        let base_dir = match self.args.output_dir.clone() {
            Some(dir) => dir,
            None => CompatibilityRegistry::cache_path()?
                .parent()
                .unwrap_or(std::path::Path::new("."))
                .join("downloads"),
        };

        std::fs::create_dir_all(&base_dir)
            .map_err(|e| CudaMgrError::Cli(format!("Create output dir: {}", e)))?;

        let downloader = PackageDownloader::new();
        let client = downloader.client().clone();

        // Every line below goes through `OutputFormatter`, never `println!`. In JSON mode
        // those helpers write to stderr, which is the whole point: a bare `println!` here
        // put "Output directory: ..." on stdout ahead of the document, and
        // `cudamgr download --json | jq` failed on a valid run.
        OutputFormatter::section("Downloading CUDA redistributables");
        OutputFormatter::indent(1, &format!("Output directory: {}", base_dir.display()));
        OutputFormatter::indent(1, &format!("Versions: {}", versions.join(", ")));

        let mut downloaded_files = 0usize;
        let mut failed_versions: Vec<String> = Vec::new();
        let mut error_count = 0usize;

        for version in &versions {
            let (full_version, artifacts) =
                match redist::resolve_version_to_redist_paths(version, &client).await {
                    Ok(x) => x,
                    Err(e) => {
                        OutputFormatter::warning(&format!("{}: {}", version, e));
                        error_count += 1;
                        failed_versions.push(version.clone());
                        continue;
                    }
                };

            let version_dir = base_dir.join(&full_version);
            std::fs::create_dir_all(&version_dir)
                .map_err(|e| CudaMgrError::Cli(format!("Create version dir: {}", e)))?;
            // Same artifact paths as `install`, so the same lock: a second download of
            // this version waits instead of racing on the `.part` file. Held per
            // version so downloading two versions at once still runs in parallel.
            let _lock = crate::install::lock::InstallLock::acquire(&version_dir).await?;

            for artifact in &artifacts {
                let filename = match artifact.file_name() {
                    Some(name) => name,
                    None => {
                        eprintln!("  unsafe artifact path skipped: {}", artifact.relative_path);
                        error_count += 1;
                        continue;
                    }
                };
                let dest = version_dir.join(&filename);
                OutputFormatter::progress(&format!("[{}] {}", full_version, filename));
                match downloader
                    .download(
                        &artifact.url()?,
                        &dest,
                        artifact.sha256.as_deref(),
                        artifact.size,
                    )
                    .await
                {
                    Ok(()) => {
                        OutputFormatter::progress_done();
                        downloaded_files += 1;
                    }
                    Err(e) => {
                        // Errors belong on stderr so a redirected summary stays clean.
                        eprintln!("FAILED: {}", e);
                        println!();
                        error_count += 1;
                        if !failed_versions.contains(version) {
                            failed_versions.push(version.clone());
                        }
                    }
                }
            }
        }

        println!();
        if error_count == 0 {
            OutputFormatter::success(&format!(
                "Downloaded {} file(s) for {} version(s) into {}",
                downloaded_files,
                versions.len(),
                base_dir.display()
            ));
            Ok(())
        } else {
            OutputFormatter::warning(&format!(
                "Downloaded {} file(s); {} error(s) across: {}",
                downloaded_files,
                error_count,
                failed_versions.join(", ")
            ));
            Err(CudaMgrError::Install(crate::error::InstallError::Download(
                format!(
                    "{} of {} requested version(s) failed to download",
                    failed_versions.len(),
                    versions.len()
                ),
            )))
        }
    }
}

/// Payload for `uninstall --json`. `removed` is false when the version was already
/// gone by the time this run got the lock, which is a success and not an error.
#[derive(serde::Serialize)]
struct UninstalledPayload<'a> {
    version: &'a str,
    path: String,
    removed: bool,
    was_active: bool,
    freed_bytes: u64,
}

pub struct VerifyHandler {
    args: VerifyArgs,
}

impl VerifyHandler {
    pub fn new(args: VerifyArgs) -> Self {
        Self { args }
    }

    /// Which tree to check: the one asked for, or the selected version.
    /// Toolkits the machine has that this command will not check, with the reason.
    ///
    /// The registry is the only thing `verify` knows how to check: it holds the version and
    /// the tree cudamgr wrote. A distro toolkit has neither, so it is named as skipped
    /// rather than left out, because a health check that silently omits half the machine is
    /// worse than one that says what it covers. Detection failing costs the list, not the
    /// command: this runs inside a diagnostic.
    fn detected_but_unregistered(registry: &VersionRegistry) -> Vec<SkippedToolkit> {
        let Ok(detected) = crate::system::cuda::CudaInstallation::detect_all_installations() else {
            return Vec::new();
        };
        let registered: Vec<std::path::PathBuf> = registry
            .versions
            .iter()
            .map(|info| {
                std::fs::canonicalize(&info.install_path)
                    .unwrap_or_else(|_| info.install_path.clone())
            })
            .collect();
        let mut skipped: Vec<SkippedToolkit> = detected
            .installations
            .into_iter()
            .filter(|installation| {
                let canonical = std::fs::canonicalize(&installation.install_path)
                    .unwrap_or_else(|_| installation.install_path.clone());
                !registered.contains(&canonical)
            })
            .map(|installation| SkippedToolkit {
                version: installation.version,
                path: installation.install_path,
                reason: "not installed by cudamgr, so there is no registry entry to \
                         check. `cudamgr doctor` answers the card question for it"
                    .to_string(),
            })
            .collect();
        skipped.sort_by(|left, right| left.path.cmp(&right.path));
        skipped
    }

    /// Check every installed toolkit, one line each, and fail if any of them fails.
    ///
    /// A person with three toolkits on disk had to run `verify` three times and read
    /// three screens to answer "is this machine still healthy", which is the question
    /// that matters after a driver update. The checks are the same ones; only the
    /// reporting changes.
    async fn verify_all(
        &self,
        registry: &VersionRegistry,
        target: &crate::install::verify::CompileTarget,
    ) -> CudaMgrResult<()> {
        // What this command covers is the registry by default, and a machine can have CUDA
        // on it that the registry has never heard of: a distro package under `/opt/cuda`, a
        // runfile tree. It used to leave those out of the answer, which reads as "checked
        // and fine", so every one of them is named with the reason it was not checked, or
        // checked with `--include-system`, which is what an `apt` user has.
        let unregistered = Self::detected_but_unregistered(registry);
        let include_system = self.args.include_system;
        let skipped = if include_system {
            Vec::new()
        } else {
            unregistered.clone()
        };
        if registry.versions.is_empty() && !(include_system && !unregistered.is_empty()) {
            // Every one of them, not the first: a machine with two distro toolkits is a
            // machine whose owner needs to know both are outside this command.
            let found = if skipped.is_empty() {
                String::new()
            } else {
                let names: Vec<String> = skipped
                    .iter()
                    .map(|entry| format!("{} at {}", entry.version, entry.path.display()))
                    .collect();
                format!(
                    " Not checked here because cudamgr did not install them: {}. \
                     `cudamgr doctor` answers the card question for each.",
                    names.join(", ")
                )
            };
            return Err(CudaMgrError::Cli(format!(
                "No CUDA versions are installed by cudamgr, so there is nothing to verify.{found}"
            )));
        }

        // Newest first, the same order `list` uses: a reader looks for the version they
        // think they are using at the top.
        let mut versions: Vec<_> = registry.versions.iter().collect();
        versions.sort_by_key(|info| std::cmp::Reverse(version_key(&info.version)));
        let mut trees: Vec<(String, PathBuf, bool)> = versions
            .into_iter()
            .map(|info| (info.version.clone(), info.install_path.clone(), true))
            .collect();
        if include_system {
            // The same newest-first order, and `false` for owned: what a reader needs is one
            // list, ordered by version, that says which entries this tool did not write.
            let mut system: Vec<(String, PathBuf, bool)> = unregistered
                .iter()
                .map(|entry| (entry.version.clone(), entry.path.clone(), false))
                .collect();
            system.sort_by_key(|(version, _, _)| std::cmp::Reverse(version_key(version)));
            trees.extend(system);
        }

        let driver = crate::system::driver::DriverInfo::detect()
            .ok()
            .flatten()
            .map(|info| info.version);
        let mut reports = Vec::with_capacity(trees.len());
        let mut managed_flags = Vec::with_capacity(trees.len());
        for (version, path, managed) in trees {
            let mut report =
                crate::install::verify::verify_tree(&version, &path, self.args.compile, target);
            let support = REGISTRY.driver_support(&report.version, driver.as_deref());
            let (driver_ok, driver_detail) =
                crate::system::compatibility::driver_check(&support, &report.version);
            report.checks.push(crate::install::verify::Check {
                name: "driver",
                ok: driver_ok,
                detail: driver_detail,
                required: false,
            });
            reports.push(report);
            managed_flags.push(managed);
        }

        let failed: Vec<String> = reports
            .iter()
            .filter(|report| !report.ok())
            .map(|report| report.version.clone())
            .collect();
        let all_ok = failed.is_empty();

        let system_count = managed_flags.iter().filter(|managed| !**managed).count();

        if crate::cli::json::enabled() {
            let data = VerifyAllJson {
                ok: all_ok,
                count: reports.len(),
                failed: failed.clone(),
                toolkits: reports
                    .iter()
                    .zip(&managed_flags)
                    .map(|(report, managed)| report_json_as(report, *managed))
                    .collect(),
                skipped: skipped.clone(),
            };
            crate::cli::json::emit("verify", &data)?;
        } else {
            // The heading says what is in the list. "N installed toolkits" would be a lie
            // once one of them is a tree this tool never wrote.
            let heading = if system_count == 0 {
                format!("Verifying {} installed toolkits", reports.len())
            } else {
                format!(
                    "Verifying {} toolkits, {} of them not installed by cudamgr",
                    reports.len(),
                    system_count
                )
            };
            OutputFormatter::section(&heading);
            for (report, managed) in reports.iter().zip(&managed_flags) {
                // The suffix is on every system row, not only the first, because a reader
                // scrolling a list of five should not have to remember which one it was.
                // The path, not just the flag: a machine with two 13.5 trees is common
                // (the distro one and the one a runfile left behind), and two rows that
                // differ only in their provenance would not say which is which.
                let origin = if *managed {
                    String::new()
                } else {
                    format!(" (not installed by cudamgr: {})", report.path.display())
                };
                if report.ok() {
                    let compiled = if report.compiled { ", compiled" } else { "" };
                    println!(
                        "  {:<9} ok      {} checks{}{}",
                        report.version,
                        report.checks.len(),
                        compiled,
                        origin
                    );
                } else {
                    // The first required failure is the one worth a line; the rest are
                    // in `verify <version>` when the reader wants them.
                    let first = report
                        .checks
                        .iter()
                        .find(|check| check.required && !check.ok)
                        .map(|check| format!("{}  {}", check.name, check.detail))
                        .unwrap_or_else(|| "a required check failed".to_string());
                    println!("  {:<9} FAIL    {}{}", report.version, first, origin);
                }
            }
            for skipped_toolkit in &skipped {
                println!(
                    "  {:<9} skipped {} ({})",
                    skipped_toolkit.version,
                    skipped_toolkit.path.display(),
                    skipped_toolkit.reason
                );
            }
            println!();
            if all_ok {
                let noun = if system_count == 0 {
                    "installed toolkits"
                } else {
                    "toolkits"
                };
                OutputFormatter::success(&format!(
                    "All {} {noun} pass verification",
                    reports.len()
                ));
            } else {
                OutputFormatter::error(&format!(
                    "{} of {} did not pass verification: {}",
                    failed.len(),
                    reports.len(),
                    failed.join(", ")
                ));
            }
        }

        if all_ok {
            Ok(())
        } else {
            Err(CudaMgrError::Cli(format!(
                "{} of {} toolkits did not pass verification: {}",
                failed.len(),
                reports.len(),
                failed.join(", ")
            )))
        }
    }

    fn resolve(&self, registry: &VersionRegistry) -> CudaMgrResult<(String, PathBuf)> {
        if let Some(version) = &self.args.cuda_version {
            let info = registry.find_version(version).ok_or_else(|| {
                CudaMgrError::Version(VersionError::NotFound(format!(
                    "CUDA version '{}' is not installed. Run 'cudamgr list' to see installed versions.",
                    version
                )))
            })?;
            return Ok((info.version.clone(), info.install_path.clone()));
        }
        let selected = registry
            .versions
            .iter()
            .find(|v| v.is_active)
            .ok_or_else(|| {
                CudaMgrError::Cli(
                    "No version selected. Pass a version, or run 'cudamgr use <version>' first."
                        .to_string(),
                )
            })?;
        Ok((selected.version.clone(), selected.install_path.clone()))
    }
}

/// One check, as the `--json` document shows it.
#[derive(serde::Serialize)]
struct VerifyCheckJson {
    name: &'static str,
    ok: bool,
    detail: String,
    required: bool,
}

/// One toolkit's verdict, as the `--json` document shows it.
///
/// The same shape is used for one version and for `--all`, so a script that reads
/// `toolkits[0]` and one that reads the single document read the same fields.
#[derive(serde::Serialize)]
struct VerifyJson {
    version: String,
    path: String,
    /// Whether cudamgr installed this tree. `verify <version>` only ever answers for a
    /// registered toolkit, so it is always true there; `verify --all --include-system`
    /// reports distro and runfile trees in the same list with this false, and a script
    /// that has to act on one and not the other reads this instead of guessing from a path.
    managed: bool,
    ok: bool,
    compiled: bool,
    /// False when the tree passes but this host's driver cannot run it. The verdict
    /// (`ok`) still describes the tree; this describes the machine.
    runnable: bool,
    /// The architecture the test kernel was compiled for, and the kind of failure when
    /// it did not compile. Both absent when `--compile` was not asked for, because then
    /// nothing was proved about a card at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    compile_arch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    compile_failure: Option<&'static str>,
    /// The sentence a human needs when the verdict is bad. It is in the document because
    /// JSON mode is also read by people, in a CI log, and the prose path is the branch
    /// that never runs there.
    #[serde(skip_serializing_if = "Option::is_none")]
    remedy: Option<String>,
    checks: Vec<VerifyCheckJson>,
}

/// One report as the document shows it, with what the caller knows about who wrote the tree.
fn report_json_as(report: &crate::install::verify::VerifyReport, managed: bool) -> VerifyJson {
    VerifyJson {
        version: report.version.clone(),
        path: report.path.display().to_string(),
        managed,
        ok: report.ok(),
        compiled: report.compiled,
        runnable: report
            .checks
            .iter()
            .find(|check| check.name == "driver")
            .map(|check| check.ok)
            .unwrap_or(true),
        compile_arch: report.compile_arch.clone(),
        compile_failure: report.compile_failure.as_ref().map(|f| f.tag()),
        remedy: if report.ok() {
            None
        } else {
            Some(report.remedy())
        },
        checks: report
            .checks
            .iter()
            .map(|c| VerifyCheckJson {
                name: c.name,
                ok: c.ok,
                detail: c.detail.clone(),
                required: c.required,
            })
            .collect(),
    }
}

/// The `--all` document: every toolkit, plus the summary a CI job checks first.
#[derive(serde::Serialize)]
struct VerifyAllJson {
    ok: bool,
    count: usize,
    /// The versions that failed, in the order they were checked.
    failed: Vec<String>,
    toolkits: Vec<VerifyJson>,
    /// Toolkits on this machine that this command did not check, and why. A list that
    /// looked complete while a toolkit was missing from it is the failure mode this
    /// field exists to prevent.
    skipped: Vec<SkippedToolkit>,
}

/// One toolkit that is on the machine and was not checked, with the reason in words.
#[derive(serde::Serialize, Clone)]
struct SkippedToolkit {
    version: String,
    path: std::path::PathBuf,
    reason: String,
}

#[async_trait]
impl CommandHandler for VerifyHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        let registry = VersionRegistry::load_or_create().await?;
        // Which GPU is here decides the `-arch` the checks target. A GPU the user names
        // wins, so a build host can prove a toolkit for a card it does not have. The
        // three-way answer matters: a container can have a card passed through with
        // nothing able to read its compute capability, and that is not "no GPU".
        let gpu = crate::system::gpu::GpuInfo::detect().ok().flatten();
        let target = crate::install::verify::target_from(self.args.arch.as_deref(), gpu.as_ref());

        if self.args.all {
            return self.verify_all(&registry, &target).await;
        }

        let (version, path) = self.resolve(&registry)?;
        let mut report =
            crate::install::verify::verify_tree(&version, &path, self.args.compile, &target);

        // The tree can be perfect and the host unable to run it. `verify` is the command
        // that claims an install "actually works", so it says which side of that line this
        // machine is on. Optional, because installing on a build host for another machine
        // is a supported workflow: information, not a verdict.
        let support = REGISTRY.driver_support(
            &report.version,
            crate::system::driver::DriverInfo::detect()
                .ok()
                .flatten()
                .map(|info| info.version)
                .as_deref(),
        );
        let (driver_ok, driver_detail) =
            crate::system::compatibility::driver_check(&support, &report.version);
        report.checks.push(crate::install::verify::Check {
            name: "driver",
            ok: driver_ok,
            detail: driver_detail,
            required: false,
        });

        if crate::cli::json::enabled() {
            let data = report_json_as(&report, true);
            // The document is printed whether or not the verdict is good, so a failing
            // verify still gives a CI job the checks that failed. Then the exit code
            // carries the verdict, the same way `doctor` does it.
            crate::cli::json::emit("verify", &data)?;
            if !report.ok() {
                return Err(CudaMgrError::Cli(format!(
                    "CUDA {} did not pass verification",
                    report.version
                )));
            }
            return Ok(());
        }

        OutputFormatter::section(&format!("Verifying CUDA {}", report.version));
        println!("  Path: {}", report.path.display());
        println!();
        for check in &report.checks {
            let mark = if check.ok {
                "ok"
            } else if check.required {
                "FAIL"
            } else {
                "note"
            };
            println!("  {:<8} {:<8} {}", mark, check.name, check.detail);
        }
        println!();
        if report.ok() {
            let extra = if report.compiled {
                ", compiled a kernel"
            } else {
                ""
            };
            // "works" over a note saying its programs fail at run time is the kind of
            // summary that teaches users to stop reading the lines above it.
            match report
                .checks
                .iter()
                .find(|check| check.name == "driver" && !check.ok)
            {
                Some(note) => {
                    OutputFormatter::warning(&format!(
                        "CUDA {} is installed correctly{}, but this machine cannot run it: {}",
                        report.version, extra, note.detail
                    ));
                }
                None => {
                    OutputFormatter::success(&format!("CUDA {} works{}", report.version, extra));
                }
            }
            Ok(())
        } else {
            Err(CudaMgrError::Cli(format!(
                "CUDA {} did not pass verification. {}",
                report.version,
                report.remedy()
            )))
        }
    }
}

pub struct UpdateHandler {
    args: UpdateArgs,
}

impl UpdateHandler {
    pub fn new(args: UpdateArgs) -> Self {
        Self { args }
    }
}

impl UpdateHandler {
    pub async fn execute(&self) -> CudaMgrResult<()> {
        let current = env!("CARGO_PKG_VERSION");

        // Machine mode has nobody to answer a prompt, and the precedent is `uninstall`:
        // refusing with a reason beats prompting into a closed stdin and reporting
        // success for something that did not happen.
        if !self.args.yes && !self.args.check && crate::cli::json::enabled() {
            return Err(CudaMgrError::Cli(
                "Refusing to replace this binary without --yes: --json is non-interactive, so there is nobody to answer the confirmation prompt. Re-run with --yes, or use --check to only ask whether a newer release exists.".to_string(),
            ));
        }

        if !self.args.check && !self.args.yes {
            let found = crate::update::check_with(current, self.args.version.as_deref()).await;
            if let Some(problem) = found.problem {
                return Err(CudaMgrError::Cli(problem));
            }
            if !found.update_available {
                OutputFormatter::success(&format!("cudamgr {} is the newest release.", current));
                return Ok(());
            }
            let latest = found.latest.clone().unwrap_or_default();
            let message = format!("Replace this cudamgr ({}) with {}?", current, latest);
            if !Interactive::confirm(&message).map_err(CudaMgrError::Io)? {
                OutputFormatter::info("Update cancelled.");
                return Ok(());
            }
        }

        let outcome =
            crate::update::run_with(current, self.args.check, self.args.version.as_deref()).await?;

        if crate::cli::json::enabled() {
            #[derive(serde::Serialize)]
            struct UpdateJson {
                current: String,
                latest: String,
                update_available: bool,
                updated: bool,
                asset: String,
                path: String,
            }
            crate::cli::json::emit(
                "update",
                UpdateJson {
                    current: outcome.current.clone(),
                    latest: outcome.latest.clone(),
                    update_available: outcome.update_available,
                    updated: outcome.updated,
                    asset: outcome.asset.clone(),
                    path: outcome.path.display().to_string(),
                },
            )?;
            return Ok(());
        }

        if !outcome.update_available {
            OutputFormatter::success(&format!(
                "cudamgr {} is the newest release.",
                outcome.current
            ));
            return Ok(());
        }
        if outcome.updated {
            OutputFormatter::success(&format!(
                "Updated cudamgr {} to {} at {}",
                outcome.current,
                outcome.latest,
                outcome.path.display()
            ));
            println!();
            println!(
                "  The running process is still the old binary; the next command uses the new one."
            );
        } else {
            OutputFormatter::section("Update available");
            println!("  Current   {}", outcome.current);
            println!("  Latest    {}", outcome.latest);
            println!("  Asset     {}", outcome.asset);
            println!();
            // A named release has to stay named in the follow-up command: on a mirror,
            // plain `update --yes` would go back to GitHub and fail, which is exactly the
            // situation the flag exists for.
            match self.args.version.as_deref() {
                Some(tag) => println!("  Install it with:  cudamgr update --yes --version {}", tag),
                None => println!("  Install it with:  cudamgr update --yes"),
            }
        }
        Ok(())
    }
}

pub struct UninstallHandler {
    args: UninstallArgs,
}

impl UninstallHandler {
    pub fn new(args: UninstallArgs) -> Self {
        Self { args }
    }
}

#[async_trait]
impl CommandHandler for UninstallHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        self.args.validate()?;
        tracing::info!("Uninstalling CUDA version: {}", self.args.version);

        let mut registry = VersionRegistry::load_or_create().await?;
        let version_info = registry.find_version(&self.args.version).ok_or_else(|| {
            CudaMgrError::Version(VersionError::NotFound(format!(
                "CUDA version '{}' is not installed. Run 'cudamgr list' to see installed versions.",
                self.args.version
            )))
        })?;

        // Only the key for the lock, and what we already know about the version for
        // the "somebody else got there first" document, are taken from this first
        // read; everything used to remove a tree comes from the re-read below.
        let version_str = version_info.version.clone();
        let install_path = version_info.install_path.clone();
        let was_active_at_first_read = version_info.is_active;

        // Deleting a toolkit while another cudamgr is installing or repairing the
        // same one is the fourth writer on this tree, and the only one that removes
        // rather than creates. Take the same lock, then re-read the registry: the
        // wait may have been another uninstall, and deleting a path from a copy of
        // the registry that is now stale is how a user ends up with an error about a
        // version that is simply gone.
        let _lock = crate::install::lock::InstallLock::acquire(&install_path).await?;
        registry = VersionRegistry::load_or_create().await?;
        let Some(still_there) = registry.find_version(&self.args.version) else {
            if crate::cli::json::enabled() {
                crate::cli::json::emit(
                    "uninstall",
                    UninstalledPayload {
                        version: &version_str,
                        path: install_path.display().to_string(),
                        removed: false,
                        was_active: was_active_at_first_read,
                        freed_bytes: 0,
                    },
                )?;
                return Ok(());
            }
            OutputFormatter::info(&format!(
                "CUDA {} is already uninstalled; nothing to do.",
                version_str
            ));
            return Ok(());
        };
        let install_path = still_there.install_path.clone();
        let was_active = still_there.is_active;
        // Measured here, before anything is deleted, and from the tree rather than the
        // registry: `size_bytes` is the number recorded at install time, and it goes stale
        // the moment a file is added or removed by hand. A command that reports what it
        // freed has one chance to measure, and this is it.
        let size_bytes = crate::fsutil::tree_bytes(&install_path);
        let bin_path = install_path.join("bin");

        // Machine mode has nobody to answer a prompt. Prompting anyway wrote prose
        // to stdout and exited 0 after cancelling, so a script saw a success. Both
        // halves were wrong: no JSON document, and an exit code that lied.
        if !self.args.yes {
            if crate::cli::json::enabled() {
                return Err(CudaMgrError::Cli(format!(
                    "Refusing to uninstall CUDA {version_str} without --yes: --json is non-interactive, so there is nobody to answer the confirmation prompt. Re-run with --yes to confirm."
                )));
            }
            let msg = format!(
                "Uninstall CUDA {} from {}?",
                version_str,
                install_path.display()
            );
            if !Interactive::confirm(&msg).map_err(CudaMgrError::Io)? {
                OutputFormatter::info("Uninstall cancelled.");
                return Ok(());
            }
        }

        if was_active {
            PathManager.remove_cuda_from_path(&bin_path).await?;
        }

        let config = CudaMgrConfig::load()?;
        // Two checks, not one. `starts_with` compares components, so
        // `versions/../../home` passes it while resolving outside the tree; the load
        // filter rejects such an entry, and this refuses to act on one anyway. A path
        // that deletes things deserves the second lock on the same door.
        let escapes = install_path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir));
        if escapes {
            OutputFormatter::warning(&format!(
                "Install path {} contains a parent directory reference; refusing to delete anything at it.",
                install_path.display()
            ));
        }
        if !escapes && install_path.starts_with(&config.install_dir) {
            if install_path.exists() {
                std::fs::remove_dir_all(&install_path).map_err(|e| {
                    CudaMgrError::Install(InstallError::Cleanup(format!(
                        "Failed to remove install directory {}: {}",
                        install_path.display(),
                        e
                    )))
                })?;
            }
        } else {
            OutputFormatter::warning(&format!(
                "Install path {} is not under cudamgr install dir; skipping directory removal.",
                install_path.display()
            ));
        }

        let version = version_str.clone();
        registry
            .update(|r| {
                r.remove_version(&version)?;
                Ok(())
            })
            .await?;

        if crate::cli::json::enabled() {
            crate::cli::json::emit(
                "uninstall",
                UninstalledPayload {
                    version: &version_str,
                    path: install_path.display().to_string(),
                    removed: true,
                    was_active,
                    freed_bytes: size_bytes,
                },
            )?;
            return Ok(());
        }

        if size_bytes > 0 {
            OutputFormatter::success(&format!(
                "Uninstalled CUDA {}, freeing {}.",
                version_str,
                crate::install::downloader::format_bytes(size_bytes)
            ));
        } else {
            // A registry entry whose tree is already gone: say so rather than claim zero
            // bytes were freed, which reads as a bug.
            OutputFormatter::success(&format!(
                "Uninstalled CUDA {}. There was nothing on disk to free.",
                version_str
            ));
        }
        if was_active {
            OutputFormatter::info(active_removal_note());
        }
        Ok(())
    }
}

/// What `uninstall` says after it removes the active version.
///
/// One sentence served both platforms until 0.21.1 and it was false on Unix: no
/// process can change its parent shell, so nothing was removed from `PATH`. The
/// shell that already activated the toolkit keeps a directory that no longer
/// exists, and telling its user the tool cleaned up after itself sends them
/// looking for an edit that never happened. On Windows the edit is real, so the
/// sentence is true there and only there.
pub(crate) fn active_removal_note() -> &'static str {
    #[cfg(windows)]
    {
        "Removed from your user PATH. Open a new terminal, or run 'cudamgr use <version>' and re-activate to switch to another version."
    }
    #[cfg(not(windows))]
    {
        "This shell's PATH still points at the deleted directory. Open a new terminal, or run 'cudamgr use <version>' and then 'eval \"$(cudamgr env)\"'."
    }
}

/// Identity of the file a path names, as the platform reports it.
///
/// Size alone cannot tell "the log grew" from "the log was replaced by a shorter one and then
/// grew": a follower that started on a nearly empty file holds a small offset, and the new file
/// can pass it before the next poll.
///
/// Unix answers with device and inode. Windows answers with the volume serial number and the
/// file index, which is the same number Explorer's "file ID" shows, through one call on an open
/// handle. The creation stamp was the first attempt and it is wrong on this platform: Windows
/// gives a file recreated at a path it recently vacated the creation time of the old one (file
/// system tunnelling), so a rotation looked like an append.
///
/// `None` means the platform could not answer, and the caller falls back to comparing sizes.
fn file_identity(path: &std::path::Path) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = std::fs::metadata(path).ok()?;
        Some((metadata.dev(), metadata.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };

        let file = std::fs::File::open(path).ok()?;
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // Safe because the handle is open for the length of this call and the output is a
        // plain struct the function fills in; a zero return means it filled nothing, which is
        // why the answer is checked before it is used.
        let answered = unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) };
        if answered == 0 {
            return None;
        }
        Some((
            info.dwVolumeSerialNumber as u64,
            ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64,
        ))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        None
    }
}

pub struct LogsHandler {
    args: LogsArgs,
}

impl LogsHandler {
    pub fn new(args: LogsArgs) -> Self {
        Self { args }
    }
}

impl LogsHandler {
    /// The machine-readable view of `logs`.
    ///
    /// `exists: false` is a legitimate answer, not a failure: a fresh install has not
    /// logged anything yet, and a caller that treated a missing file as an error would
    /// fail on the state most likely to be healthy. `lines` is always present so a jq
    /// filter never has to distinguish "absent" from "empty".
    /// Print the complete lines of `path` that start at `offset`, keeping a partial tail.
    ///
    /// Shared by the follow loop and by the read that finishes a rotated file, so both split
    /// lines the same way: a log is written line by line, and half a line is never printed.
    fn print_new_bytes(path: &std::path::Path, offset: u64, pending: &mut String) {
        use std::io::{Read, Seek, SeekFrom};

        let Ok(mut file) = std::fs::File::open(path) else {
            return;
        };
        if file.seek(SeekFrom::Start(offset)).is_err() {
            return;
        }
        let mut added = String::new();
        if file.read_to_string(&mut added).is_err() {
            return;
        }
        pending.push_str(&added);
        while let Some(position) = pending.find('\n') {
            let line: String = pending.drain(..=position).collect();
            println!("{}", line.trim_end_matches(['\r', '\n']));
        }
    }

    /// Print the tail, then every line appended after this point, until interrupted.
    ///
    /// No signal handler: `Ctrl-C` terminates the process the way it terminates `tail -f`, and
    /// a follow loop that is being killed has nothing left to flush. What the loop does handle
    /// is rotation, because the writer renames this file to `cudamgr.log.1` when it passes
    /// 2 MiB and a follower reading a shorter file would otherwise reprint the new one from
    /// the start as if it were an append.
    fn follow(path: &std::path::Path, lines: usize) -> CudaMgrResult<()> {
        let mut offset: u64 = 0;
        // A log is written line by line, so the last line of a file can be half-written. It
        // is held here until its newline arrives, which is also why the printed tail drops it.
        let mut pending = String::new();
        // The file being followed, so a replacement is noticed even when the new file is
        // longer than the offset held for the old one.
        let mut identity = file_identity(path);
        match std::fs::read_to_string(path) {
            Ok(body) => {
                let mut complete = body.as_str();
                if !body.ends_with('\n') {
                    pending = body
                        .rsplit_once('\n')
                        .map(|(_, tail)| tail.to_string())
                        .unwrap_or_else(|| body.clone());
                    complete = &body[..body.len() - pending.len()];
                }
                for line in crate::logging::tail_lines(complete, lines) {
                    println!("{line}");
                }
                offset = body.len() as u64;
                identity = file_identity(path);
                // An empty file is the normal state of a fresh install: the writer creates it
                // on the first run, before it has anything to say. "Following" with no lines
                // under it reads as a follower that is broken rather than one that is early.
                if body.is_empty() {
                    OutputFormatter::info(&format!(
                        "{} is empty. Waiting for the first line.",
                        path.display()
                    ));
                    println!();
                    println!("  Interrupt to stop.");
                } else {
                    OutputFormatter::info("Following. Interrupt to stop.");
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                OutputFormatter::info(&format!(
                    "No log file yet at {}. Waiting for the first line.",
                    path.display()
                ));
                println!();
                println!("  Interrupt to stop.");
            }
            Err(error) => {
                return Err(CudaMgrError::Cli(format!(
                    "Cannot read {}: {}",
                    path.display(),
                    error
                )))
            }
        }

        loop {
            std::thread::sleep(std::time::Duration::from_millis(300));
            let Ok(metadata) = std::fs::metadata(path) else {
                continue;
            };
            let length = metadata.len();
            let current = file_identity(path);
            let replaced = matches!((identity, current), (Some(seen), Some(now)) if seen != now);
            if replaced || length < offset {
                // Rotated. The writer renames this file to `cudamgr.log.1` at 2 MiB and starts
                // a new one, so whatever it wrote after our last read is at the end of that
                // file, and it is exactly the part a reader is following. Printing it first
                // finishes the old file instead of jumping to the new one.
                //
                // The size test also covers a truncation, where the file is the same one and
                // the identity cannot see the change.
                if let Ok(previous) = crate::logging::previous_path() {
                    Self::print_new_bytes(&previous, offset, &mut pending);
                    // A partial line at the end of a rotated file is the end of that file, not
                    // the start of one in the new one, so it is printed rather than carried.
                    if !pending.is_empty() {
                        println!("{}", pending.trim_end_matches(['\r', '\n']));
                        pending.clear();
                    }
                }
                offset = 0;
                pending.clear();
            }
            identity = current;
            if length == offset {
                continue;
            }
            Self::print_new_bytes(path, offset, &mut pending);
            offset = length;
        }
    }

    fn emit_json(args: &LogsArgs) -> CudaMgrResult<()> {
        use serde::Serialize;

        #[derive(Serialize)]
        struct Data {
            path: String,
            exists: bool,
            bytes: u64,
            lines: Vec<String>,
        }

        let path = crate::logging::log_path()?;
        let body = match std::fs::read_to_string(&path) {
            Ok(body) => Some(body),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(CudaMgrError::Cli(format!(
                    "Cannot read {}: {}",
                    path.display(),
                    error
                )))
            }
        };

        let lines = body
            .as_deref()
            // `tail_lines` already returns owned strings, so this is a move, not a copy.
            .map(|body| crate::logging::tail_lines(body, args.lines))
            .unwrap_or_default();

        crate::cli::json::emit(
            "logs",
            Data {
                path: path.display().to_string(),
                exists: body.is_some(),
                bytes: body.as_ref().map(|b| b.len() as u64).unwrap_or(0),
                lines,
            },
        )
    }
}

#[async_trait]
impl CommandHandler for LogsHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        let path = crate::logging::log_path()?;

        if crate::cli::json::enabled() {
            return Self::emit_json(&self.args);
        }

        if self.args.path {
            println!("{}", path.display());
            return Ok(());
        }

        if self.args.follow {
            return Self::follow(&path, self.args.lines);
        }

        let body = match std::fs::read_to_string(&path) {
            Ok(body) => body,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                OutputFormatter::info(&format!("No log file yet at {}", path.display()));
                println!();
                println!("  One is written on every run, at warn level and above.");
                println!("  For the install pipeline's own detail, run the command again with:");
                println!();
                println!("    RUST_LOG=debug cudamgr <command>");
                println!();
                println!("  and then `cudamgr logs --lines 200`.");
                return Ok(());
            }
            Err(error) => {
                return Err(CudaMgrError::Cli(format!(
                    "Cannot read {}: {}",
                    path.display(),
                    error
                )))
            }
        };

        let lines = crate::logging::tail_lines(&body, self.args.lines);
        if lines.is_empty() {
            OutputFormatter::info(&format!(
                "{} is empty: nothing has been logged at this level yet.",
                path.display()
            ));
            println!();
            println!("  Run a command with RUST_LOG=debug to record more:");
            println!("    RUST_LOG=debug cudamgr doctor");
            return Ok(());
        }

        // Straight to stdout, unprefixed: the point of this command is text a user
        // can paste into an issue, so it is not decorated.
        for line in lines {
            println!("{line}");
        }
        Ok(())
    }
}

/// The error shown when a `.cuda-version` file names a version this machine does
/// not have.
///
/// A pin is committed to repositories, so the person who hits this is usually a
/// teammate who never installed that version, or the same developer on a second
/// machine, and every `cd` into the directory retriggers it through the shell
/// hook. It therefore has to name the file that asked, say what *is* available,
/// and give both ways out.
pub(crate) fn pinned_missing_message(
    file: &std::path::Path,
    version: &str,
    installed: &[&str],
) -> String {
    let installed = if installed.is_empty() {
        "Nothing is installed.".to_string()
    } else {
        format!("Installed: {}.", installed.join(", "))
    };
    format!(
        "{} asks for CUDA {version}, which is not installed. {installed} Run `cudamgr install {version}` to add it, or remove that file to fall back to whatever `cudamgr use` selected.",
        file.display()
    )
}

#[cfg(test)]
mod pinned_missing_tests {
    use super::pinned_missing_message;
    use std::path::Path;

    #[test]
    fn names_the_file_that_asked() {
        let msg = pinned_missing_message(Path::new("/repo/.cuda-version"), "12.6", &["11.8.0"]);
        assert!(
            msg.starts_with("/repo/.cuda-version asks for CUDA 12.6"),
            "{msg}"
        );
    }

    #[test]
    fn says_what_is_installed_instead() {
        let msg =
            pinned_missing_message(Path::new("/r/.cuda-version"), "12.6", &["11.8.0", "12.6.3"]);
        assert!(msg.contains("Installed: 11.8.0, 12.6.3."), "{msg}");
    }

    #[test]
    fn handles_the_nothing_installed_case_without_dangling_punctuation() {
        let msg = pinned_missing_message(Path::new("/r/.cuda-version"), "12.6", &[]);
        assert!(msg.contains("Nothing is installed."), "{msg}");
        assert!(!msg.contains("Installed: ."), "{msg}");
    }

    #[test]
    fn offers_both_ways_out() {
        let msg = pinned_missing_message(Path::new("/r/.cuda-version"), "12.6", &[]);
        assert!(msg.contains("cudamgr install 12.6"), "{msg}");
        assert!(msg.contains("remove that file"), "{msg}");
    }
}

/// Does this install actually contain the compiler?
///
/// `list` uses the same test to print `[no nvcc - reinstall with --force]`, and
/// `install` uses it to decide between "already installed" and "this tree is
/// broken, rebuild it". One definition, so the two cannot disagree.
pub(crate) fn nvcc_in(install_path: &std::path::Path) -> std::path::PathBuf {
    install_path
        .join("bin")
        .join(if cfg!(windows) { "nvcc.exe" } else { "nvcc" })
}

/// Whether the toolkit at this path can compile anything.
pub(crate) fn has_nvcc(install_path: &std::path::Path) -> bool {
    nvcc_in(install_path).is_file()
}

#[cfg(test)]
mod orphan_dirs_tests {
    use super::ListHandler;
    use std::path::PathBuf;

    /// A tree the registry lists must not be reported as an orphan, or every
    /// healthy `list` prints a warning and the warning becomes noise.
    #[test]
    fn registered_trees_are_not_orphans() {
        let on_disk = vec![
            (
                "11.8.0".to_string(),
                PathBuf::from("/h/.cudamgr/versions/11.8.0"),
            ),
            (
                "12.6.3".to_string(),
                PathBuf::from("/h/.cudamgr/versions/12.6.3"),
            ),
        ];
        let registered = vec![
            PathBuf::from("/h/.cudamgr/versions/11.8.0"),
            PathBuf::from("/h/.cudamgr/versions/12.6.3"),
        ];
        assert!(ListHandler::unregistered_toolkit_dirs(on_disk, &registered).is_empty());
    }

    /// The case that motivated this: a toolkit tree on disk, an empty registry
    /// because `XDG_DATA_HOME` pointed somewhere else.
    #[test]
    fn unlisted_trees_are_reported_and_sorted() {
        let on_disk = vec![
            (
                "9.9.9".to_string(),
                PathBuf::from("/h/.cudamgr/versions/9.9.9"),
            ),
            (
                "8.8.8".to_string(),
                PathBuf::from("/h/.cudamgr/versions/8.8.8"),
            ),
        ];
        let found = ListHandler::unregistered_toolkit_dirs(on_disk, &[]);
        let names: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["8.8.8", "9.9.9"], "sorted, both present");
    }

    /// A registry entry that reaches the same directory through a symlink is the
    /// same tree, and real homes do symlink things.
    ///
    /// `#[cfg(unix)]` on the test, not only on the `symlink` call: gating just the
    /// call leaves `link` nonexistent on Windows, so the assertion fails there for
    /// a reason that has nothing to do with the code under test. CI said so.
    #[cfg(unix)]
    #[test]
    fn a_symlinked_registry_entry_matches_the_real_path() {
        let dir = std::env::temp_dir().join(format!("cudamgr-orphan-{}", std::process::id()));
        let real = dir.join("real");
        let link = dir.join("link");
        std::fs::create_dir_all(&real).expect("temp dir");
        std::os::unix::fs::symlink(&real, &link).expect("symlink");

        let on_disk = vec![("12.6.3".to_string(), real.clone())];
        let registered = vec![link];
        let found = ListHandler::unregistered_toolkit_dirs(on_disk, &registered);
        assert!(found.is_empty(), "same tree through a symlink: {found:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod repair_tests {
    use super::{has_nvcc, nvcc_in};

    #[test]
    fn an_empty_tree_is_not_an_install() {
        let dir = std::env::temp_dir().join("cudamgr-repair-empty");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        assert!(!has_nvcc(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tree_with_the_compiler_is_an_install() {
        let dir = std::env::temp_dir().join("cudamgr-repair-full");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::write(nvcc_in(&dir), b"not a real compiler").unwrap();
        assert!(has_nvcc(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod install_warning_tests {
    use super::cudnn_version_minor;

    /// The restore command printed after a forced reinstall has to be one that runs.
    /// `cudnn install` accepts `X.Y`, `X.Y.Z` and `X.Y.Z.P`, and a record holds the four
    /// part form, so the short form is the safe thing to print.
    #[test]
    fn the_suggested_restore_version_is_one_cudnn_install_accepts() {
        assert_eq!(cudnn_version_minor("9.17.1.4"), "9.17");
        assert_eq!(cudnn_version_minor("9.5.0.50"), "9.5");
        assert_eq!(cudnn_version_minor("9.17"), "9.17");
        // Something that is not a version at all must not be mangled into a wrong one.
        assert_eq!(cudnn_version_minor("9"), "9");
        assert_eq!(cudnn_version_minor(""), "");
    }
}

/// The cuDNN a forced reinstall takes with it, if the record says one is there.
///
/// No filter on the file count. `files` arrived in 0.13.0, so a record written by an
/// older release carries an empty list, and treating that as "nothing to lose" hid the
/// deletion the caller is about to perform. An empty list means the file list is
/// unknown, which is a reason to warn, not a reason to stay quiet.
fn replaced_addon(record: Option<crate::install::cudnn::CudnnMetadata>) -> Option<(String, usize)> {
    record.map(|record| (record.cudnn_version, record.files.len()))
}

/// How much of that add-on the record can account for, in the words the warning uses.
fn replaced_addon_extent(files: usize) -> String {
    if files > 0 {
        format!("{files} files")
    } else {
        // "0 files" reads as "nothing much", and the truth is that a merge happened and
        // this release cannot say what it wrote.
        "recorded by an older release, so the file list is unknown".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEGACY: &str = r#"{
        "cudnn_version": "9.5.1.17",
        "release_date": "2024-10-25",
        "variant": "cuda12",
        "platform": "linux-x86_64",
        "cuda_version": "12.6.3",
        "sha256": "35dd20b9",
        "relative_path": "cudnn/linux-x86_64/x.tzst"
    }"#;

    const MODERN: &str = r#"{
        "cudnn_version": "9.17.1.4",
        "release_date": "2025-09-01",
        "variant": "cuda12",
        "platform": "linux-x86_64",
        "cuda_version": "13.5.1",
        "sha256": "aa",
        "relative_path": "cudnn/linux-x86_64/y.tzst",
        "files": ["include/cudnn.h", "lib/libcudnn.so"]
    }"#;

    fn parse(text: &str) -> crate::install::cudnn::CudnnMetadata {
        serde_json::from_str(text).expect("metadata")
    }

    #[test]
    fn a_record_from_before_the_file_list_still_names_the_addon() {
        // This is the bug: the tree held a cuDNN, the record had no `files`, and the
        // filter dropped it, so `--force` deleted the add-on in silence.
        let addon = replaced_addon(Some(parse(LEGACY))).expect("a merged cuDNN is present");
        assert_eq!(addon.0, "9.5.1.17");
        assert_eq!(addon.1, 0);
        assert!(replaced_addon_extent(addon.1).contains("older release"));
    }

    #[test]
    fn a_record_with_files_counts_them() {
        let addon = replaced_addon(Some(parse(MODERN))).expect("a merged cuDNN is present");
        assert_eq!(addon, ("9.17.1.4".to_string(), 2));
        assert_eq!(replaced_addon_extent(addon.1), "2 files");
    }

    #[test]
    fn no_record_means_nothing_to_warn_about() {
        assert!(replaced_addon(None).is_none());
    }
}

#[cfg(test)]
mod adopt_tests {
    use super::*;

    fn tree(name: &str) -> (String, PathBuf) {
        (name.to_string(), PathBuf::from(format!("/versions/{name}")))
    }

    #[test]
    fn a_version_name_is_digits_and_dots() {
        for good in ["12.6", "12.6.3", "9", "13.5.1"] {
            assert!(version_shaped(good), "{good}");
        }
        for bad in [
            "backup",
            "12.6.old",
            "12.6.3.bak",
            ".locks",
            "12.",
            "",
            "garbage-1",
        ] {
            assert!(!version_shaped(bad), "{bad} should not be adopted");
        }
    }

    #[test]
    fn an_exact_name_wins_over_a_prefix() {
        let candidates = vec![tree("12.6.3"), tree("12.6")];
        let picked = pick_unregistered(&candidates, "12.6").expect("exact match");
        assert_eq!(picked.0, "12.6");
    }

    #[test]
    fn a_prefix_matches_a_patch_release() {
        // What a user reads on a download page is `12.6`; the tree is `12.6.3`.
        let candidates = vec![tree("12.6.3")];
        assert_eq!(
            pick_unregistered(&candidates, "12.6").expect("prefix").0,
            "12.6.3"
        );
    }

    #[test]
    fn an_ambiguous_prefix_names_every_candidate() {
        let candidates = vec![tree("12.6.3"), tree("12.6.4")];
        let error = pick_unregistered(&candidates, "12.6").expect_err("ambiguous");
        assert!(
            error.contains("12.6.3") && error.contains("12.6.4"),
            "{error}"
        );
        assert!(error.contains("Name one exactly"), "{error}");
    }

    #[test]
    fn a_missing_version_points_at_the_two_commands_that_answer_it() {
        let candidates = vec![tree("12.6.3")];
        let error = pick_unregistered(&candidates, "11.8").expect_err("absent");
        assert!(error.contains("cudamgr gc"), "{error}");
        assert!(error.contains("cudamgr list"), "{error}");
    }

    #[test]
    fn a_prefix_does_not_match_a_different_line() {
        // `12` must not match `12.6.3` by string prefix alone... it does, and that is the
        // documented behaviour: `cudamgr adopt 12` means the 12 line.
        let candidates = vec![tree("12.6.3")];
        assert!(pick_unregistered(&candidates, "12").is_ok());
        // But `1` must not match `12.6.3`: the separator is part of the prefix.
        assert!(pick_unregistered(&candidates, "1").is_err());
    }
}

#[cfg(test)]
mod selection_status_tests {
    use super::status_accounting_for_selection;
    use crate::system::path_shadow::ShadowState;
    use crate::system::CompatibilityStatus;

    /// Written as a unit test because the integration sandbox on this host already
    /// carries a glibc warning: asserting the status there would pass whether or
    /// not this function did anything, which is the kind of test worth nothing.
    #[test]
    fn only_a_missing_selection_promotes_a_clean_status() {
        assert_eq!(
            status_accounting_for_selection(
                CompatibilityStatus::Compatible,
                Some(ShadowState::Missing)
            ),
            CompatibilityStatus::CompatibleWithWarnings
        );
        for quiet in [
            Some(ShadowState::InSync),
            Some(ShadowState::Unselected),
            Some(ShadowState::NotOnPath),
            None,
        ] {
            assert_eq!(
                status_accounting_for_selection(CompatibilityStatus::Compatible, quiet),
                CompatibilityStatus::Compatible,
                "{quiet:?} is not a reason to warn"
            );
        }
        // Never moves a real verdict the wrong way.
        assert_eq!(
            status_accounting_for_selection(
                CompatibilityStatus::Incompatible,
                Some(ShadowState::Missing)
            ),
            CompatibilityStatus::Incompatible
        );
    }
}

#[cfg(test)]
mod gc_tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("cudamgr-gc-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("scratch");
        path
    }

    #[test]
    fn tree_bytes_counts_files_and_skips_links_out() {
        let root = scratch("bytes");
        std::fs::create_dir_all(root.join("a/b")).expect("dirs");
        std::fs::write(root.join("a/one.bin"), vec![0u8; 10]).expect("file");
        std::fs::write(root.join("a/b/two.bin"), vec![0u8; 5]).expect("file");

        // A link out of the tree must not be counted: the target is not ours to reclaim,
        // and following it could walk a whole home directory.
        let outside = scratch("bytes-outside");
        std::fs::write(outside.join("huge.bin"), vec![0u8; 4096]).expect("file");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, root.join("a/link")).expect("symlink");

        assert_eq!(tree_bytes(&root), 15);
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn only_part_files_in_the_downloads_directory_are_reported() {
        let root = scratch("partials");
        std::fs::create_dir_all(root.join("downloads")).expect("downloads");
        std::fs::write(root.join("downloads/a.tar.xz.part"), b"x").expect("part");
        std::fs::write(root.join("downloads/b.tar.xz"), b"x").expect("complete");
        std::fs::write(root.join("c.part"), b"x").expect("outside downloads");

        let found: Vec<String> = partial_downloads(&root)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(found, vec!["a.tar.xz.part".to_string()]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_direct_child_check_rejects_a_path_one_level_down() {
        let root = scratch("child");
        std::fs::create_dir_all(root.join("versions/12.6.3/bin")).expect("dirs");
        assert!(is_direct_child(
            &root.join("versions/12.6.3"),
            &root.join("versions")
        ));
        assert!(
            !is_direct_child(&root.join("versions/12.6.3/bin"), &root.join("versions")),
            "a nested path is not a toolkit directory"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn removal_refuses_anything_outside_the_guarded_directory() {
        let root = scratch("guard");
        std::fs::create_dir_all(root.join("versions/13.5.1")).expect("dirs");
        std::fs::create_dir_all(root.join("elsewhere/keep")).expect("dirs");

        // The guard is a second pair of eyes on a path nothing else validated: the
        // registry never names an orphan.
        let refused =
            remove_reclaimable(&root.join("elsewhere/keep"), true, &root.join("versions"));
        assert!(refused.is_err(), "deleted outside versions/: {refused:?}");
        assert!(root.join("elsewhere/keep").is_dir());

        let allowed =
            remove_reclaimable(&root.join("versions/13.5.1"), true, &root.join("versions"));
        assert!(allowed.is_ok(), "{allowed:?}");
        assert!(!root.join("versions/13.5.1").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
