//! Where artifacts come from, and how a site points that at its own mirror.
//!
//! Two origins matter: `developer.download.nvidia.com` for CUDA and cuDNN, and
//! `pypi.nvidia.com` for TensorRT. Both can be replaced, because a machine behind an
//! air gap has no route to either, and a tool that cannot be pointed at a local mirror
//! is a tool those sites cannot install with.
//!
//! Two properties are deliberate.
//!
//! - **https only, including mirrors.** The client refuses a cleartext URL so a
//!   redirect cannot downgrade a multi-gigabyte download. A mirror is not an exception:
//!   an internal mirror that only speaks http needs a TLS front, which is a reverse
//!   proxy to configure, not a hole to open in every download this tool makes.
//! - **A mirror moves trust to the mirror, and the docs say so.** Every artifact is
//!   still verified against the digest in the manifest, but the manifest itself comes
//!   from the mirror. A mirror that serves different manifests can serve different
//!   artifacts, which is what mirroring means. That is why the variable is documented
//!   as an operator decision rather than a user preference, and why the file it is set
//!   in is the same file that decides where packages come from.
//!
//! The paths under each base are NVIDIA's own and are not configurable: a mirror is
//! expected to be a copy of the origin's tree, which is how `rsync` and Artifactory
//! remote repositories lay it out.

use crate::error::{CudaMgrError, CudaMgrResult};

/// Environment variable replacing `https://developer.download.nvidia.com`.
pub const REDIST_ENV: &str = "CUDAMGR_MIRROR";

/// Environment variable replacing `https://pypi.nvidia.com`.
pub const PYPI_ENV: &str = "CUDAMGR_PYPI_MIRROR";

/// Origin NVIDIA serves CUDA and cuDNN from.
pub const DEFAULT_REDIST: &str = "https://developer.download.nvidia.com";

/// Origin NVIDIA serves Python packages from.
pub const DEFAULT_PYPI: &str = "https://pypi.nvidia.com";

/// Trim whitespace and any trailing slashes, so joining a path never doubles one.
pub fn normalise(value: &str) -> String {
    value.trim().trim_end_matches('/').to_string()
}

/// Refuse anything the download client would refuse later, with a message that names
/// the variable instead of the request that failed.
fn check(base: &str, variable: &str) -> CudaMgrResult<()> {
    if !base.starts_with("https://") {
        return Err(CudaMgrError::Cli(format!(
            "{} must start with https:// (got '{}'). An internal mirror that only speaks http needs a TLS front; the download client refuses cleartext so a redirect cannot downgrade an install.",
            variable, base
        )));
    }
    let rest = &base["https://".len()..];
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || host.contains(' ') {
        return Err(CudaMgrError::Cli(format!(
            "{} must name a host, e.g. https://mirror.example.com (got '{}').",
            variable, base
        )));
    }
    Ok(())
}

/// Resolve one base from the environment, falling back to the origin NVIDIA serves.
fn base_from_env(variable: &str, default: &str) -> CudaMgrResult<String> {
    match std::env::var(variable) {
        Ok(value) if !value.trim().is_empty() => {
            let base = normalise(&value);
            check(&base, variable)?;
            Ok(base)
        }
        // Empty means "not set", the same rule the proxy variables follow: an empty
        // value is not a mirror at the empty address.
        _ => Ok(default.to_string()),
    }
}

/// Base for CUDA and cuDNN artifacts, without a trailing slash.
pub fn redist_base() -> CudaMgrResult<String> {
    base_from_env(REDIST_ENV, DEFAULT_REDIST)
}

/// Base for NVIDIA's Python packages, without a trailing slash.
pub fn pypi_base() -> CudaMgrResult<String> {
    base_from_env(PYPI_ENV, DEFAULT_PYPI)
}

/// Index of CUDA redistributable manifests, with its trailing slash.
pub fn cuda_redist_index() -> CudaMgrResult<String> {
    Ok(format!("{}/compute/cuda/redist/", redist_base()?))
}

/// Index of cuDNN redistributable manifests, with its trailing slash.
pub fn cudnn_redist_index() -> CudaMgrResult<String> {
    Ok(format!("{}/compute/cudnn/redist/", redist_base()?))
}

/// Index page of the TensorRT package for one CUDA major, with its trailing slash.
pub fn tensorrt_index(cuda_major: u32) -> CudaMgrResult<String> {
    Ok(format!("{}/tensorrt-cu{}-libs/", pypi_base()?, cuda_major))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trailing_slash_never_becomes_two() {
        assert_eq!(
            normalise(" https://m.example.com/ "),
            "https://m.example.com"
        );
        assert_eq!(
            normalise("https://m.example.com///"),
            "https://m.example.com"
        );
        assert_eq!(normalise(""), "");
    }

    #[test]
    fn cleartext_mirrors_are_refused_by_name() {
        let error = check("http://mirror.internal", REDIST_ENV)
            .expect_err("http is a downgrade")
            .to_string();
        assert!(error.contains(REDIST_ENV), "got: {error}");
        assert!(error.contains("https://"), "got: {error}");
    }

    #[test]
    fn a_url_without_a_host_is_refused() {
        assert!(check("https://", REDIST_ENV).is_err());
        assert!(check("https:///compute", REDIST_ENV).is_err());
        assert!(check("https://mirror example", REDIST_ENV).is_err());
        assert!(check("https://mirror.example.com", REDIST_ENV).is_ok());
        assert!(check("https://mirror.example.com:8443/proxy", REDIST_ENV).is_ok());
    }

    #[test]
    fn an_unset_or_empty_variable_means_nvidias_own_origin() {
        // The environment is process-wide, so this asserts on the resolver's rule
        // rather than mutating it: empty and unset take the same branch.
        assert_eq!(
            base_from_env("CUDAMGR_SURELY_UNSET_VARIABLE", DEFAULT_PYPI).unwrap(),
            DEFAULT_PYPI
        );
    }
}
