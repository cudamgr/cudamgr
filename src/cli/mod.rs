pub mod bugreport;
pub mod commands;
pub mod interactive;
pub mod json;
pub mod output;
pub mod pipe;

#[cfg(test)]
mod tests;

use crate::error::CudaMgrResult;
use clap::Parser;

/// Shown at the bottom of `cudamgr --help`. This is the front door, so it names
/// the two commands a new user needs and the one-line shell setup.
const AFTER_HELP: &str = "\
Examples:
  cudamgr doctor                  Check that your GPU, driver, and toolkit can work together
  cudamgr install 12.6            Install CUDA 12.6 into ~/.cudamgr/versions
  cudamgr use 12.6                Make 12.6 the active version
  cudamgr pin 11.8                Pin a version for this project (.cuda-version)

Shell setup (once), so .cuda-version applies automatically when you cd:
  eval \"$(cudamgr init)\"          # add the printed line to your shell profile

Versions are installed under ~/.cudamgr (no sudo, nothing system-wide).
Downloaded archives are checked against NVIDIA's published SHA256 checksums.";

#[derive(Parser)]
#[command(name = "cudamgr")]
#[command(version)]
#[command(
    about = "Install and switch between CUDA toolkit versions - no sudo, no system pollution"
)]
#[command(long_about = "Install and switch between CUDA toolkit versions.

CudaMgr downloads NVIDIA's official CUDA redistributables, extracts them under
~/.cudamgr/versions, and switches between them without root and without
touching a system-wide CUDA install.")]
#[command(after_help = AFTER_HELP)]
#[command(arg_required_else_help = true)]
pub struct Cli {
    /// Emit one JSON document instead of prose. Accepted after any subcommand,
    /// and implied by CUDAMGR_JSON, so a CI job can gate on the result.
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: commands::Command,
}

impl Cli {
    pub async fn execute(self) -> CudaMgrResult<()> {
        // Resolve before dispatch so every handler and OutputFormatter call sees
        // the same answer. The environment is read here, not read twice.
        let env_value = std::env::var(json::ENV_VAR).ok();
        json::set_explicit(self.json);
        json::set_enabled(json::resolve(self.json, env_value.as_deref()));
        self.command.execute().await
    }
}
