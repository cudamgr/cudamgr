//! Resolve a CUDA version to NVIDIA redist download URLs.
//!
//! Uses the `https://developer.download.nvidia.com/compute/cuda/redist/`
//! manifest (`redistrib_X.Y.Z.json`) to get direct download URLs for the
//! current platform.
//!
//! Every entry in that manifest carries a `sha256` and `size`, so downloads can
//! be authenticated end to end instead of trusting TLS alone.

use crate::error::{CudaMgrError, CudaMgrResult, InstallError};
use std::path::PathBuf;

/// Base URL for NVIDIA CUDA redistributable artifacts.
use super::mirror;

/// Manifest platform keys to try for this host, in order.
///
/// Mirrors `install/cudnn.rs`, which has resolved `linux-aarch64` then
/// `linux-sbsa` since cuDNN support landed: NVIDIA publishes two different ARM
/// builds and neither name covers both. `linux-aarch64` is the Tegra/Jetson
/// line; `linux-sbsa` is server-class ARM (Grace, GH200). They are not
/// interchangeable, for 12.6.3 the nvcc archive is 45.54 MB in one and 43.94 MB
/// in the other, so the order matters and is the same one cuDNN already uses.
///
/// An unknown host gets an empty list rather than a guess: fetching x86_64
/// binaries for an architecture nobody checked would produce a toolkit that
/// cannot run, which is the failure this list exists to prevent.
pub fn platform_candidates() -> Vec<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => vec!["windows-x86_64"],
        ("linux", "x86_64") => vec!["linux-x86_64"],
        ("linux", "aarch64") => vec!["linux-aarch64", "linux-sbsa"],
        _ => Vec::new(),
    }
}

/// Whether this build can resolve artifacts for the host it is running on.
pub fn host_is_supported() -> bool {
    !platform_candidates().is_empty()
}

/// A single downloadable component of the CUDA toolkit.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Artifact {
    /// Manifest component key, e.g. `cuda_nvcc` or `libcublas`.
    pub component: String,
    /// Path relative to the CUDA redist index, e.g. `cuda_nvcc/linux-x86_64/x.tar.xz`.
    pub relative_path: String,
    /// SHA256 of the artifact as published by NVIDIA, when present.
    pub sha256: Option<String>,
    /// Expected size in bytes, when published.
    pub size: Option<u64>,
}

impl Artifact {
    /// File name component of the relative path.
    pub fn file_name(&self) -> Option<String> {
        // Split on '/' only: a manifest entry must never carry a separator we
        // would then concatenate onto a local directory.
        let name = self.relative_path.rsplit('/').next()?.trim();
        if name.is_empty() || name.contains('\\') || name == ".." || name == "." {
            return None;
        }
        Some(name.to_string())
    }

    /// Absolute download URL.
    pub fn url(&self) -> CudaMgrResult<String> {
        Ok(format!(
            "{}{}",
            mirror::cuda_redist_index()?,
            self.relative_path
        ))
    }

    /// Human-readable size, e.g. `664.2 MB`.
    pub fn size_label(&self) -> Option<String> {
        self.size.map(super::downloader::format_bytes)
    }
}

/// Build an [`Artifact`] from one manifest platform object.
///
/// `candidates` is tried in order; the first platform key present in this
/// component wins. Components can differ: a manifest may ship `linux-sbsa` for
/// one and only `linux-aarch64` for another.
fn artifact_from_platform(
    component: &str,
    value: &serde_json::Value,
    candidates: &[&'static str],
) -> Option<Artifact> {
    let platform = candidates.iter().find_map(|key| value.get(*key))?;
    let relative_path = platform.get("relative_path")?.as_str()?.to_string();
    let sha256 = platform
        .get("sha256")
        .and_then(|v| v.as_str())
        .map(|s| s.to_ascii_lowercase());
    // Some manifests publish `size` as a string.
    let size = platform.get("size").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
    });
    Some(Artifact {
        component: component.to_string(),
        relative_path,
        sha256,
        size,
    })
}

/// The platform keys a manifest actually publishes, across every component.
///
/// The question this answers is the one a user on a platform NVIDIA did not build for
/// asks: not "does this version exist" but "what did it ship". A key counts when its value
/// is an object naming a `relative_path`, which is what makes it a platform entry rather
/// than the `release_date` and friends that sit at the same level.
pub fn platform_keys_in(json: &serde_json::Value) -> Vec<String> {
    let Some(components) = json.as_object() else {
        return Vec::new();
    };
    let mut keys: Vec<String> = Vec::new();
    for (component, value) in components {
        if component == "release_date"
            || component == "release_label"
            || component == "release_product"
        {
            continue;
        }
        let Some(platforms) = value.as_object() else {
            continue;
        };
        for (key, entry) in platforms {
            if entry
                .get("relative_path")
                .and_then(|p| p.as_str())
                .is_some()
                && !keys.contains(key)
            {
                keys.push(key.clone());
            }
        }
    }
    keys.sort();
    keys
}

/// The sentence for a manifest that exists and has no build for this machine.
///
/// The error this replaces said "No redist manifest found for CUDA 12.6 (tried 12.6.9,
/// 12.6.8, ...)", which reads as "that version does not exist" about a version that was
/// found and published. What a Grace or Jetson user needs instead is the key this host
/// looked for and the keys the manifest does carry, because one of those two is the reason.
pub fn platform_gap_message(full_version: &str, wanted: &[&str], available: &[String]) -> String {
    let host = host_description();
    let looked_for = if wanted.is_empty() {
        "this build does not know which platform it is for".to_string()
    } else {
        format!("looked for {}", wanted.join(" or "))
    };
    let has = if available.is_empty() {
        "The manifest lists no platform at all.".to_string()
    } else {
        format!("It lists: {}.", available.join(", "))
    };
    format!(
        "CUDA {full_version} publishes no build for {host} ({looked_for}). {has} \
         That is NVIDIA's list for this version, not a fetch failure and not a wrong \
         version number; `cudamgr doctor` prints the platform this build of cudamgr targets."
    )
}

/// This machine, in words a sentence can use: the same pair `platform_candidates` reads.
fn host_description() -> String {
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Top-level keys in `redistrib_X.Y.Z.json` are component names; values are
/// objects that may contain platform keys like `linux-x86_64`.
fn extract_platform_artifacts(json: &serde_json::Value) -> Vec<Artifact> {
    let mut artifacts = Vec::new();
    let obj = match json.as_object() {
        Some(o) => o,
        None => return artifacts,
    };
    for (key, value) in obj {
        if key == "release_date" || key == "release_label" || key == "release_product" {
            continue;
        }
        if let Some(artifact) = artifact_from_platform(key, value, &platform_candidates()) {
            artifacts.push(artifact);
        }
    }
    artifacts
}

/// Try to find a full version (X.Y.Z) that has a redist manifest. Tries latest patch first.
fn resolve_version_to_patch(version: &str) -> Vec<String> {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() >= 3 {
        return vec![version.to_string()];
    }
    if parts.len() != 2 {
        return vec![];
    }
    let (major, minor) = (parts[0], parts[1]);
    let mut candidates = Vec::new();
    for patch in (0..=9).rev() {
        candidates.push(format!("{}.{}.{}", major, minor, patch));
    }
    candidates
}

/// Fetch manifest JSON for a full version.
/// Where the manifest for one release is cached, if there is a cache directory.
///
/// The manifest is the small file that names every artifact, its URL and its
/// digest. Without it nothing can be installed, which is why a machine that
/// downloaded a toolkit while it had a network could still not install it once
/// the network was gone: the bytes were on disk and the map to them was not.
pub fn manifest_cache_path(full_version: &str) -> Option<PathBuf> {
    let config = crate::config::CudaMgrConfig::load().ok()?;
    Some(
        config
            .cache_dir
            .join("manifests")
            .join(format!("redistrib_{full_version}.json")),
    )
}

/// Announce the fallback once per process.
///
/// Resolution walks candidate patch versions, so the same note would otherwise
/// print once per candidate, which reads like several different problems.
static OFFLINE_NOTICE: std::sync::Once = std::sync::Once::new();

/// Fetch the manifest for one full version, with the cached copy as a fallback.
///
/// A cached manifest that no longer matches NVIDIA's is safe to use: it names
/// artifacts by URL and digest, so a stale entry either matches the published
/// bytes or fails verification. What it cannot do is invent an artifact that was
/// never downloaded.
pub async fn get_redist_manifest(
    full_version: &str,
    client: &reqwest::Client,
) -> CudaMgrResult<serde_json::Value> {
    let url = format!(
        "{}redistrib_{}.json",
        mirror::cuda_redist_index()?,
        full_version
    );

    // Every step has to *produce* an error rather than return one. The first
    // version of this used `?` inside the chain, so a connection failure left the
    // function before the fallback could run, and the cache was never consulted:
    // measured against an unreachable mirror, the install failed with the same
    // "Fetch manifest" error as before the feature existed.
    let fetched: Result<String, InstallError> = async {
        let response = client
            .get(&url)
            .send()
            .await
            .map_err(|e| InstallError::Download(format!("Fetch manifest: {}", e)))?;
        let response = response
            .error_for_status()
            .map_err(|e| InstallError::Download(format!("Manifest HTTP: {}", e)))?;
        response
            .text()
            .await
            .map_err(|e| InstallError::Download(format!("Read manifest: {}", e)))
    }
    .await;

    let body = match fetched {
        Ok(body) => {
            // Best effort: a read-only cache must not fail an install that has
            // the manifest in hand.
            if let Some(path) = manifest_cache_path(full_version) {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = crate::fsutil::write_atomic(&path, &body);
            }
            body
        }
        Err(error) => {
            let cached = manifest_cache_path(full_version)
                .and_then(|path| std::fs::read_to_string(&path).ok())
                .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok());
            match cached {
                Some(value) => {
                    OFFLINE_NOTICE.call_once(|| {
                        eprintln!(
                            "  NVIDIA's index is unreachable; using the cached manifest for {}. \
                             Artifacts still have to match their published digests.",
                            full_version
                        );
                    });
                    // Debug, not warn: the eprintln above is the one line a user
                    // needs, and a WARN here printed the same fact a second time on
                    // every offline run.
                    tracing::debug!(
                        "using the cached manifest for {} because the fetch failed: {}",
                        full_version,
                        error
                    );
                    return Ok(value);
                }
                None => return Err(error.into()),
            }
        }
    };

    serde_json::from_str(&body).map_err(|e| {
        CudaMgrError::Install(InstallError::Download(format!("Parse manifest: {}", e)))
    })
}

/// Return artifacts for components whose key contains `component_substring` (e.g. "cuda_nvcc").
pub fn get_component_paths_from_manifest(
    json: &serde_json::Value,
    component_substring: &str,
) -> Vec<Artifact> {
    let obj = match json.as_object() {
        Some(o) => o,
        None => return vec![],
    };
    let mut artifacts = Vec::new();
    for (key, value) in obj {
        if !key.contains(component_substring) {
            continue;
        }
        if let Some(artifact) = artifact_from_platform(key, value, &platform_candidates()) {
            artifacts.push(artifact);
        }
    }
    artifacts
}

/// How much of the toolkit to install.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallProfile {
    /// Compiler, runtime and headers: enough for `nvcc` plus a build.
    Minimal,
    /// Compiler, runtime and the commonly used maths/DSL libraries.
    Toolkit,
    /// Everything NVIDIA publishes, minus anything that would shadow the
    /// system GPU driver.
    Full,
}

/// Components that are never installed into a user prefix, in any profile.
///
/// `nvidia_driver` ships the GL/EGL driver libraries themselves, writing those
/// under `~/.cudamgr` and putting them on `LD_LIBRARY_PATH` would shadow the
/// system driver and can break the desktop. The rest are GUIs, debuggers, docs
/// and demo binaries that only cost gigabytes.
const ALWAYS_SKIPPED: &[&str] = &[
    "nvidia_driver",
    "nvidia_fs",
    "cuda_documentation",
    "cuda_demo_suite",
    "fabricmanager",
    "imex",
    "nsight_compute",
    "nsight_systems",
    "cuda_nsight",
    "cuda_gdb",
    "cuda_nvvp",
    "cuda_nvprof",
    "libnvsdm",
    "libnvidia_nscq",
];

/// The pieces required to compile and link against CUDA.
///
/// Names are matched against manifest keys by presence, so listing a component a
/// given release does not have costs nothing. That is what makes it safe to carry
/// both namings across a manifest split instead of branching on the version.
///
/// CUDA 13.0 split this set in two places, and neither split announced itself: a
/// `cuda_*` key that is not in the manifest is skipped silently, so `--minimal` on
/// 13.x installed `nvcc` without the headers it includes, and the first `nvcc`
/// invocation failed with `crt/host_config.h: No such file or directory`.
///
/// - `cuda_crt` (13.x) carries `include/crt/*.h`. In 12.x those files ship inside
///   `cuda_cudart`, which is why this went unnoticed until a 13.x install was
///   compiled rather than merely listed.
/// - `cuda_cccl` (12.x) became `cccl` (13.x): Thrust, CUB and libcu++.
/// - `libnvvm` (13.x) carries `nvvm/bin/cicc`, the compiler `nvcc` shells out to.
///   In 12.x it ships inside `cuda_nvcc`. Without it the first compile fails with
///   `nvvm/bin/cicc: No such file or directory` even though `nvcc` itself runs.
///
/// Each of those was found by installing a real 13.x toolkit and compiling a kernel,
/// not by reading the manifest, which is why the list is verified by
/// `.github/workflows/upstream.yml` on a version that is not 12.x.
const MINIMAL_COMPONENTS: &[&str] = &[
    "cuda_nvcc",
    "cuda_cudart",
    "cuda_crt",
    "cuda_cccl",
    "cccl",
    "libnvvm",
    "cuda_nvrtc",
    "cuda_nvtx",
    "cuda_profiler_api",
];

/// Maths and code-generation libraries most projects link against.
const TOOLKIT_COMPONENTS: &[&str] = &[
    "libcublas",
    "libcufft",
    "libcurand",
    "libcusolver",
    "libcusparse",
    "libnvjitlink",
    "libnpp",
    "libnvjpeg",
    "libnvfatbin",
    "cuda_cupti",
    "cuda_sanitizer_api",
];

impl InstallProfile {
    /// One word for the marker file and for `--json`, where prose does not belong.
    pub fn name(&self) -> &'static str {
        match self {
            InstallProfile::Minimal => "minimal",
            InstallProfile::Toolkit => "toolkit",
            InstallProfile::Full => "full",
        }
    }

    /// Human-readable name for `install --help` and the plan preview.
    pub fn label(&self) -> &'static str {
        match self {
            InstallProfile::Minimal => "minimal (compiler, runtime, headers)",
            InstallProfile::Toolkit => "toolkit (compiler, runtime, core libraries)",
            InstallProfile::Full => "full (all components except driver libraries)",
        }
    }

    /// Keep `component` for this profile?
    pub fn includes(&self, component: &str) -> bool {
        if ALWAYS_SKIPPED.contains(&component) {
            return false;
        }
        match self {
            InstallProfile::Full => true,
            InstallProfile::Toolkit => {
                component_in(component, MINIMAL_COMPONENTS)
                    || component_in(component, TOOLKIT_COMPONENTS)
            }
            InstallProfile::Minimal => component_in(component, MINIMAL_COMPONENTS),
        }
    }
}

/// Match a manifest key against a component list.
///
/// Manifest keys are exact component names, optionally followed by a variant
/// suffix (`_12_6`), so match on the name or a `_`/`-` continuation, never a
/// substring, which would make `cuda_cudart` match an unrelated longer key.
fn component_in(component: &str, allowed: &[&str]) -> bool {
    allowed.iter().any(|candidate| {
        component == *candidate
            || component
                .strip_prefix(candidate)
                .is_some_and(|rest| rest.starts_with('_') || rest.starts_with('-'))
    })
}

/// Filter a resolved artifact list down to one profile.
pub fn select_artifacts(artifacts: Vec<Artifact>, profile: InstallProfile) -> Vec<Artifact> {
    artifacts
        .into_iter()
        .filter(|artifact| profile.includes(&artifact.component))
        .collect()
}

/// Total compressed download size, when every artifact reports one.
pub fn total_size(artifacts: &[Artifact]) -> Option<u64> {
    let mut total = 0u64;
    for artifact in artifacts {
        total = total.checked_add(artifact.size?)?;
    }
    Some(total)
}

/// Fetch `redistrib_X.Y.Z.json` and return artifacts for the current platform.
pub async fn get_redist_download_paths(
    full_version: &str,
    client: &reqwest::Client,
) -> CudaMgrResult<Vec<Artifact>> {
    Ok(get_redist_download_paths_with_keys(full_version, client)
        .await?
        .0)
}

/// The same fetch, plus the platform keys the manifest carries.
///
/// The caller needs both: an empty artifact list is either "no manifest" or "no build for
/// this machine", and only the keys can tell those apart.
pub async fn get_redist_download_paths_with_keys(
    full_version: &str,
    client: &reqwest::Client,
) -> CudaMgrResult<(Vec<Artifact>, Vec<String>)> {
    let json = get_redist_manifest(full_version, client).await?;
    Ok((extract_platform_artifacts(&json), platform_keys_in(&json)))
}

/// Parse the NVIDIA redist directory index into the CUDA minor versions it offers.
///
/// The index is a plain HTML listing of `redistrib_X.Y.Z.json` files. Deriving
/// the list from it means `cudamgr list --available` shows what can actually be
/// installed today, instead of whatever was baked into a data file at release
/// time. Returns newest first, deduplicated to `X.Y`.
pub fn parse_version_index(html: &str) -> Vec<String> {
    let mut versions: Vec<String> = Vec::new();
    let mut rest = html;

    while let Some(start) = rest.find("redistrib_") {
        rest = &rest[start + "redistrib_".len()..];
        let Some(end) = rest.find(".json") else {
            break;
        };
        let candidate = &rest[..end];
        let numeric = candidate.split('.').count() >= 2
            && candidate.chars().all(|c| c.is_ascii_digit() || c == '.');

        if numeric {
            // "13.5.1" -> "13.5": the resolvable minor version.
            let short = match candidate.rsplit_once('.') {
                Some((head, _patch)) => head.to_string(),
                None => candidate.to_string(),
            };
            if !versions.contains(&short) {
                versions.push(short);
            }
        }
        rest = &rest[end..];
    }

    versions.sort_by(|a, b| {
        let key = |v: &String| -> Vec<u32> {
            v.split('.')
                .map(|p| p.parse::<u32>().unwrap_or(0))
                .collect()
        };
        key(b).cmp(&key(a))
    });
    versions
}

/// Fetch the list of installable CUDA minor versions from NVIDIA's index.
pub async fn fetch_available_versions(
    client: &reqwest::Client,
) -> CudaMgrResult<AvailableVersions> {
    // Same reason as `resolve_version_to_redist_paths`: name the variable, once.
    // A misconfigured mirror is not a network failure, so it returns here rather
    // than inside the block; only the fetch itself may fall back to the cache.
    let url = mirror::cuda_redist_index()?;
    let fetched: Result<String, InstallError> = async {
        let body = client
            .get(&url)
            .send()
            .await
            .map_err(|e| InstallError::Download(format!("Fetch version index: {}", e)))?
            .error_for_status()
            .map_err(|e| InstallError::Download(format!("Version index HTTP: {}", e)))?
            .text()
            .await
            .map_err(|e| InstallError::Download(format!("Read version index: {}", e)))?;
        Ok(body)
    }
    .await;

    let body = match fetched {
        Ok(body) => {
            // Best effort: a read-only cache must not fail a list that already
            // has the answer, and the same reason the manifest cache has.
            if let Some(path) = version_index_cache_path() {
                let _ = crate::fsutil::write_atomic(&path, &body);
            }
            body
        }
        Err(error) => {
            // The built-in registry is a table shipped with this binary, so it
            // stops at the day the binary was built. The cached index does not,
            // and "which versions exist" is exactly the question an air-gapped or
            // proxied machine is asking when it runs `list --available`.
            let cached = version_index_cache_path().and_then(|path| {
                let body = std::fs::read_to_string(&path).ok()?;
                let age = std::fs::metadata(&path)
                    .and_then(|meta| meta.modified())
                    .ok()
                    .and_then(|modified| {
                        std::time::SystemTime::now().duration_since(modified).ok()
                    });
                Some((body, age))
            });
            match cached {
                Some((body, age)) => {
                    let versions = parse_version_index(&body);
                    if versions.is_empty() {
                        return Err(error.into());
                    }
                    return Ok(AvailableVersions {
                        versions,
                        source: VersionIndexSource::Cache,
                        cache_age: age,
                    });
                }
                None => return Err(error.into()),
            }
        }
    };

    let versions = parse_version_index(&body);
    if versions.is_empty() {
        return Err(InstallError::Download(
            "NVIDIA's version index returned no CUDA releases".to_string(),
        )
        .into());
    }
    Ok(AvailableVersions {
        versions,
        source: VersionIndexSource::Network,
        cache_age: None,
    })
}

/// Where a list of installable versions came from.
///
/// The CLI prints this, and `--json` carries it, because "these are the versions
/// you can install" is a different claim when it comes from a copy that is a week
/// old. A list that quietly narrows is how a user concludes a release does not
/// exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionIndexSource {
    /// Fetched from NVIDIA's index during this run.
    Network,
    /// Read from the copy in `<root>/cache/version-index.json`.
    Cache,
}

impl VersionIndexSource {
    /// The identifier used in `--json` and in `Version list:`.
    pub fn as_str(&self) -> &'static str {
        match self {
            VersionIndexSource::Network => "nvidia-index",
            VersionIndexSource::Cache => "nvidia-index-cache",
        }
    }
}

/// A version list plus the provenance the caller has to disclose.
#[derive(Debug, Clone)]
pub struct AvailableVersions {
    pub versions: Vec<String>,
    pub source: VersionIndexSource,
    /// How old the cached copy was, when there was one to be old.
    pub cache_age: Option<std::time::Duration>,
}

/// Where the fetched version index is cached, if there is a cache directory.
///
/// The page is a few kilobytes of HTML naming every `redistrib_X.Y.Z.json`
/// NVIDIA publishes, so keeping it costs nothing and answers the question that a
/// table compiled into this binary cannot: what exists now.
pub fn version_index_cache_path() -> Option<PathBuf> {
    let config = crate::config::CudaMgrConfig::load().ok()?;
    Some(config.cache_dir.join("version-index.json"))
}

/// A cache age in words, for a line a person reads.
pub fn human_age(age: std::time::Duration) -> String {
    let seconds = age.as_secs();
    match seconds {
        0..=90 => "under a minute".to_string(),
        91..=3_599 => format!("{} minutes", seconds / 60),
        3_600..=86_399 => {
            let hours = seconds / 3_600;
            if hours == 1 {
                "an hour".to_string()
            } else {
                format!("{hours} hours")
            }
        }
        _ => {
            let days = seconds / 86_400;
            if days == 1 {
                "a day".to_string()
            } else {
                format!("{days} days")
            }
        }
    }
}

/// Resolve a short version (e.g. "12.6") to a full version (e.g. "12.6.3") that
/// has a redist manifest, and return the artifacts to download.
///
/// The last network error is preserved so an offline machine gets "connection
/// timed out" rather than "no such version".
pub async fn resolve_version_to_redist_paths(
    version: &str,
    client: &reqwest::Client,
) -> CudaMgrResult<(String, Vec<Artifact>)> {
    // Validate the mirror before trying ten candidates: a misconfigured base is not
    // going to start working on the second patch version, and ten copies of the same
    // error hide the one that matters.
    let _ = mirror::cuda_redist_index()?;
    let candidates = resolve_version_to_patch(version);
    if candidates.is_empty() {
        return Err(InstallError::Download(format!(
            "Invalid CUDA version '{}'. Expected X.Y or X.Y.Z (e.g. 12.6 or 12.6.3)",
            version
        ))
        .into());
    }

    let mut last_error: Option<String> = None;
    // A manifest that exists but has no build for this machine is not a missing version,
    // and it outranks the generic sentence: the reader can act on "NVIDIA did not build
    // this for your platform", and cannot act on "tried ten version numbers".
    let mut platform_gap: Option<String> = None;
    for full in &candidates {
        match get_redist_download_paths_with_keys(full, client).await {
            Ok((artifacts, _)) if !artifacts.is_empty() => return Ok((full.clone(), artifacts)),
            Ok((_, keys)) => {
                platform_gap = Some(platform_gap_message(full, &platform_candidates(), &keys));
                last_error = Some(format!("manifest for {} lists no artifacts", full));
            }
            Err(e) => {
                last_error = Some(e.to_string());
            }
        }
    }

    if let Some(gap) = platform_gap {
        return Err(InstallError::Download(gap).into());
    }
    Err(InstallError::Download(format!(
        "No redist manifest found for CUDA {} (tried {}).\nLast error: {}",
        version,
        candidates.join(", "),
        last_error.unwrap_or_else(|| "unknown".to_string())
    ))
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_cache_lives_under_the_cache_dir() {
        // The root itself depends on CUDAMGR_HOME, XDG and the platform, so the
        // test asserts the part that is a promise: one file per release, named
        // after the release, in a `manifests` directory under the cache.
        let path = manifest_cache_path("11.8.0").expect("a cache path");
        assert!(
            path.ends_with("cache/manifests/redistrib_11.8.0.json"),
            "{}",
            path.display()
        );
    }

    #[test]
    fn test_resolve_version_to_patch() {
        let c = resolve_version_to_patch("12.6");
        assert!(c.contains(&"12.6.3".to_string()));
        assert_eq!(resolve_version_to_patch("12.6.3"), vec!["12.6.3"]);
    }

    #[test]
    fn test_extract_platform_artifacts() {
        let json = serde_json::json!( {
            "release_label": "12.6.3",
            "cuda_cudart": {
                "linux-x86_64": {
                    "relative_path": "cuda_cudart/linux-x86_64/foo.tar.xz",
                    "sha256": "ABC123",
                    "size": 1024
                },
                "windows-x86_64": { "relative_path": "cuda_cudart/windows-x86_64/bar.zip" }
            }
        });
        let artifacts = extract_platform_artifacts(&json);

        #[cfg(not(target_os = "windows"))]
        {
            assert_eq!(artifacts.len(), 1);
            assert_eq!(
                artifacts[0].relative_path,
                "cuda_cudart/linux-x86_64/foo.tar.xz"
            );
            // Checksums are normalized to lowercase for comparison.
            assert_eq!(artifacts[0].sha256.as_deref(), Some("abc123"));
            assert_eq!(artifacts[0].size, Some(1024));
            assert_eq!(artifacts[0].file_name().as_deref(), Some("foo.tar.xz"));
        }
        #[cfg(target_os = "windows")]
        {
            assert_eq!(artifacts.len(), 1);
            assert_eq!(
                artifacts[0].relative_path,
                "cuda_cudart/windows-x86_64/bar.zip"
            );
            assert_eq!(artifacts[0].sha256, None);
        }
    }

    #[test]
    fn artifact_file_name_rejects_traversal_and_separators() {
        let artifact = Artifact {
            component: "libcublas".to_string(),
            relative_path: "../../etc/passwd".to_string(),
            sha256: None,
            size: None,
        };
        // rsplit('/') yields "passwd"; the traversal prefix must not be reused.
        assert_eq!(artifact.file_name().as_deref(), Some("passwd"));

        let backslash = Artifact {
            component: "cuda_nvcc".to_string(),
            relative_path: "cuda_nvcc\\..\\evil.zip".to_string(),
            sha256: None,
            size: None,
        };
        assert_eq!(backslash.file_name(), None);
    }

    #[test]
    fn size_label_is_human_readable() {
        let artifact = Artifact {
            component: "cuda_nvcc".to_string(),
            relative_path: "a/b.tar.xz".to_string(),
            sha256: None,
            size: Some(664 * 1024 * 1024),
        };
        assert_eq!(artifact.size_label().as_deref(), Some("664.0 MB"));
    }

    #[test]
    fn profiles_exclude_the_driver_and_heavy_tools() {
        for profile in [
            InstallProfile::Minimal,
            InstallProfile::Toolkit,
            InstallProfile::Full,
        ] {
            assert!(
                !profile.includes("nvidia_driver"),
                "{profile:?} must never install driver libraries"
            );
            assert!(!profile.includes("nsight_compute"));
            assert!(!profile.includes("cuda_documentation"));
        }
    }

    #[test]
    fn minimal_profile_stays_small() {
        assert!(InstallProfile::Minimal.includes("cuda_nvcc"));
        assert!(InstallProfile::Minimal.includes("cuda_cudart"));
        assert!(InstallProfile::Minimal.includes("cuda_cccl"));
        // Maths libraries are a toolkit-level extra, not minimal.
        assert!(!InstallProfile::Minimal.includes("libcublas"));
        assert!(InstallProfile::Toolkit.includes("libcublas"));
        assert!(InstallProfile::Full.includes("cuda_nvprune"));
    }

    /// CUDA 13 moved three things out of the components 12.x shipped them in.
    ///
    /// A missing manifest key is skipped in silence, so a minimal install on 13.x
    /// looked correct in `list` and failed at the first `nvcc`: `crt/host_config.h`
    /// was absent, then `nvvm/bin/cicc` was. The components below are the ones that
    /// carry them, and this test is the pin that stops a future tidy up from
    /// trimming them back to the 12.x names.
    #[test]
    fn minimal_profile_covers_the_cuda_13_manifest_split() {
        for component in ["cuda_crt", "cccl", "libnvvm"] {
            assert!(
                InstallProfile::Minimal.includes(component),
                "{component} carries a file nvcc needs on CUDA 13.x"
            );
        }
        // And the 12.x names, which are simply absent from a 13.x manifest.
        for component in ["cuda_cccl", "cuda_cudart", "cuda_nvcc"] {
            assert!(InstallProfile::Minimal.includes(component));
        }
        // None of the three is a maths library, so `minimal` is still the small one.
        assert!(!InstallProfile::Minimal.includes("libcufft"));
    }

    #[test]
    fn component_matching_is_not_a_substring_match() {
        // "cuda_gdb" must not be pulled in by "cuda_g"... and "cuda_nvcc" must
        // not match "cuda_nvccx" style keys.
        assert!(component_in("cuda_cudart", MINIMAL_COMPONENTS));
        assert!(!component_in("cuda_cudartx", MINIMAL_COMPONENTS));
        assert!(!InstallProfile::Toolkit.includes("cuda_gdb"));
    }

    #[test]
    fn total_size_sums_and_gives_up_when_unknown() {
        let known = vec![
            Artifact {
                component: "a".into(),
                relative_path: "a/x".into(),
                sha256: None,
                size: Some(100),
            },
            Artifact {
                component: "b".into(),
                relative_path: "b/y".into(),
                sha256: None,
                size: Some(250),
            },
        ];
        assert_eq!(total_size(&known), Some(350));

        let mut unknown = known;
        unknown[1].size = None;
        assert_eq!(total_size(&unknown), None);
    }

    #[test]
    fn version_index_is_parsed_and_deduplicated() {
        let html = r#"
            <a href="redistrib_12.6.0.json">12.6.0</a>
            <a href="redistrib_12.6.3.json">12.6.3</a>
            <a href="redistrib_13.5.1.json">13.5.1</a>
            <a href="redistrib_11.8.0.json">11.8.0</a>
            <a href="redistrib_12.6.3.json.sha256">ignored</a>
            <a href="other.txt">not a release</a>
        "#;

        let versions = parse_version_index(html);

        assert_eq!(versions, vec!["13.5", "12.6", "11.8"]);
    }

    #[test]
    fn version_index_handles_empty_and_garbage() {
        assert!(parse_version_index("").is_empty());
        assert!(parse_version_index("<html><body>nope</body></html>").is_empty());
    }

    #[test]
    fn host_support_is_reported() {
        // x86_64 Linux and Windows, plus both ARM flavours now that the platform
        // key is chosen per component rather than compiled in.
        let supported = cfg!(all(target_os = "linux", target_arch = "x86_64"))
            || cfg!(all(target_os = "windows", target_arch = "x86_64"))
            || cfg!(all(target_os = "linux", target_arch = "aarch64"));
        assert_eq!(host_is_supported(), supported);
    }

    #[test]
    fn arm_gets_both_keys_tegra_first() {
        // Matches install/cudnn.rs, which has resolved these two in this order
        // since cuDNN support landed. Jetson packages are `linux-aarch64`,
        // Grace/Hopper are `linux-sbsa`, and they are different builds.
        let candidates = platform_candidates();
        if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
            assert_eq!(candidates, vec!["linux-aarch64", "linux-sbsa"]);
        } else if cfg!(target_os = "windows") {
            assert_eq!(candidates, vec!["windows-x86_64"]);
        } else {
            assert_eq!(candidates, vec!["linux-x86_64"]);
        }
    }

    #[test]
    fn a_component_falls_back_to_the_second_key() {
        // A manifest can carry `linux-sbsa` for one component and only
        // `linux-aarch64` for another; the first key present wins, so an ARM host
        // does not silently drop components it could have installed.
        let both = serde_json::json!({
            "linux-aarch64": { "relative_path": "cuda_nvcc/linux-aarch64/x.tar.xz", "size": 1 },
            "linux-sbsa": { "relative_path": "cuda_nvcc/linux-sbsa/y.tar.xz", "size": 2 }
        });
        let artifact = artifact_from_platform("cuda_nvcc", &both, &["linux-aarch64", "linux-sbsa"])
            .expect("first candidate present");
        assert!(
            artifact.relative_path.contains("linux-aarch64"),
            "{artifact:?}"
        );

        let only_second = serde_json::json!({
            "linux-sbsa": { "relative_path": "cuda_cudart/linux-sbsa/y.tar.xz", "size": 2 }
        });
        let artifact = artifact_from_platform(
            "cuda_cudart",
            &only_second,
            &["linux-aarch64", "linux-sbsa"],
        )
        .expect("falls back to sbsa");
        assert!(
            artifact.relative_path.contains("linux-sbsa"),
            "{artifact:?}"
        );

        let neither = serde_json::json!({ "windows-x86_64": { "relative_path": "w" } });
        assert!(
            artifact_from_platform("cuda_nvcc", &neither, &["linux-aarch64", "linux-sbsa"])
                .is_none()
        );
    }

    /// The age line is read by a person deciding whether to trust the list.
    ///
    /// "a minute old" for a cache written five seconds ago is technically true and
    /// reads like rounding; the boundaries here are the ones the sentence uses.
    #[test]
    fn the_cache_age_is_written_the_way_the_sentence_reads() {
        use super::human_age;
        use std::time::Duration;

        let cases = [
            (0, "under a minute"),
            (59, "under a minute"),
            (90, "under a minute"),
            (91, "1 minutes"),
            (600, "10 minutes"),
            (3_599, "59 minutes"),
            (3_600, "an hour"),
            (7_200, "2 hours"),
            (86_400, "a day"),
            (172_800, "2 days"),
        ];
        for (seconds, expected) in cases {
            assert_eq!(
                human_age(Duration::from_secs(seconds)),
                expected,
                "{seconds}s"
            );
        }
    }

    /// The cache lives beside the manifests, under the root the user configured.
    #[test]
    fn the_version_index_sits_in_the_cache_directory() {
        let path = super::version_index_cache_path().expect("a cache directory");
        assert!(
            path.ends_with("cache/version-index.json"),
            "{}",
            path.display()
        );
    }
}
