use clap::Parser;
use std::io::IsTerminal;
use std::process::ExitCode;

use cudamgr::cli::Cli;
use cudamgr::error::CudaMgrError;

/// Exit code for a runtime failure (anything that is not a usage error).
const EXIT_FAILURE: u8 = 1;

#[tokio::main]
async fn main() -> ExitCode {
    // Logs go to stderr so they can never corrupt machine-readable output on
    // stdout. The default filter is `warn`, not `error`, so real problems in
    // the install pipeline are not silent.
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    // Captured before `execute` consumes the CLI. It is `&'static str`, so it
    // survives into the error path without keeping a borrow alive.
    let command = cli.command.name();

    match cli.execute().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // In JSON mode the caller gets a parsable document on stdout as well
            // as the non-zero exit code, so a CI job can say *why* it failed
            // without regexing stderr. Exactly one document, though: a command
            // like `doctor` prints its payload and then fails on the verdict, and
            // in that case the payload is the document and this is a no-op.
            if cudamgr::cli::json::enabled() {
                cudamgr::cli::json::emit_error(command, &error);
            }
            report(&error);
            ExitCode::from(EXIT_FAILURE)
        }
    }
}

/// Print a failure the way a CLI should: one line, `Display` not `Debug`, on
/// stderr, with a hint when we know one.
fn report(error: &CudaMgrError) {
    let color = std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none();

    if color {
        eprintln!("\x1b[1;31merror\x1b[0m: {}", error);
    } else {
        eprintln!("error: {}", error);
    }

    // Surface the nested cause when it adds information. Several of our error
    // variants forward the inner message verbatim, so printing the chain
    // blindly repeats the same sentence twice.
    let printed = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        let text = cause.to_string();
        if text != printed && !printed.contains(&text) {
            eprintln!("  caused by: {}", text);
        }
        source = cause.source();
    }

    // A transport failure is the one place where knowing a proxy is configured
    // changes what the user does next. reqwest honours the proxy variables but
    // says nothing about them, so an hour into a 4 GB download the error would
    // otherwise be a bare "error sending request".
    if is_transport_failure(error) {
        if let Some(hint) = cudamgr::install::downloader::proxy_hint_line() {
            eprintln!("  {}", hint);
        }
        // The other transport failure a user cannot see the cause of: TLS has no
        // certificate to verify against. The built-in root store covers images
        // that ship no certificates, so this now mostly catches a proxy that
        // re-signs TLS with an internal CA.
        if let Some(hint) = cudamgr::install::downloader::ca_bundle_hint_line() {
            eprintln!("  {}", hint);
        }
    }
}

/// Failures that a proxy or a blocked network can explain.
fn is_transport_failure(error: &CudaMgrError) -> bool {
    matches!(
        error,
        CudaMgrError::Network(_) | CudaMgrError::Install(cudamgr::error::InstallError::Download(_))
    )
}
