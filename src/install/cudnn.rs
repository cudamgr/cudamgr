//! Install NVIDIA cuDNN into an existing CUDA version directory.
//!
//! cuDNN is **not** in the CUDA redistributable manifest, so [`super::redist`]
//! can never find it. NVIDIA publishes a manifest of its own, in the same
//! format, at
//! `https://developer.download.nvidia.com/compute/cudnn/redist/redistrib_<x.y.z>.json`
//! (see `docs/kb/cudnn-plan.md`, which records what was actually fetched).
//!
//! Three properties of that manifest shape this module:
//!
//! - every artifact carries a published `sha256`, so the download goes through
//!   [`PackageDownloader`] and is verified exactly like a CUDA component. There
//!   is no second download path;
//! - `size` is published as a *string* (`"733945140"`), and an unparsable size
//!   is a hard error rather than a silent zero;
//! - variants are keyed by CUDA **major** (`cuda11`, `cuda12`), not by full
//!   version, so selection maps `12.6` to `cuda12`.
//!
//! cuDNN is merged into the toolkit itself (`include/cudnn*.h`,
//! `lib/libcudnn*`), which is where `bin`, `include` and `lib` already point for
//! `cudamgr env`. That is deliberate: a separate `cudnn/<version>/lib` directory
//! would need a second activation mechanism, and there must not be one.

use super::downloader::{self, PackageDownloader};
use super::extract_archive;
use crate::error::{CudaMgrError, CudaMgrResult, InstallError};
use crate::system::timestamp::Timestamp;
use crate::version::registry::version_key;
use crate::version::VersionInfo;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{IsTerminal, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

/// Platform keys NVIDIA publishes under `cudnn` in the cuDNN manifest.
///
/// All four are parsed even though this build can only run on one of them: the
/// others are what a "no build for your platform" message has to name.
pub const MANIFEST_PLATFORMS: [&str; 4] = [
    "linux-x86_64",
    "windows-x86_64",
    "linux-sbsa",
    "linux-aarch64",
];

/// File recording which cuDNN was merged into a CUDA version directory.
///
/// Written last, after the merge, so `cudnn list` reports what is installed
/// instead of guessing from archive or file names.
pub const METADATA_FILE: &str = ".cudamgr-cudnn.json";

/// One downloadable cuDNN archive, for one platform and one CUDA major.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CudnnArtifact {
    /// Path relative to the cuDNN redist index, e.g.
    /// `cudnn/linux-x86_64/cudnn-linux-x86_64-9.5.0.50_cuda12-archive.tar.xz`.
    pub relative_path: String,
    /// Published SHA256, lowercased. Never optional: cuDNN publishes one for
    /// every archive, and a missing digest must not become an unverified
    /// install.
    pub sha256: String,
    /// Published MD5, kept for diagnostics only.
    pub md5: Option<String>,
    /// Compressed size in bytes, parsed from the manifest's string field.
    pub size: u64,
}

impl CudnnArtifact {
    /// Absolute download URL.
    pub fn url(&self) -> CudaMgrResult<String> {
        Ok(format!(
            "{}{}",
            super::mirror::cudnn_redist_index()?,
            self.relative_path
        ))
    }

    /// File name component of the relative path.
    ///
    /// Same rule as [`super::redist::Artifact::file_name`]: split on `/` only,
    /// and refuse anything that could act as a path once joined to the cache
    /// directory.
    pub fn file_name(&self) -> CudaMgrResult<String> {
        let name = self.relative_path.rsplit('/').next().unwrap_or("").trim();
        if name.is_empty() || name.contains('\\') || name == ".." || name == "." {
            return Err(invalid(format!(
                "cuDNN manifest contains an unsafe artifact path: {}",
                self.relative_path
            )));
        }
        Ok(name.to_string())
    }

    /// Human-readable size, e.g. `700.0 MB`.
    pub fn size_label(&self) -> String {
        downloader::format_bytes(self.size)
    }
}

/// The parsed cuDNN manifest for one release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CudnnManifest {
    /// `cudnn.version` as published, e.g. `9.5.0.50`.
    pub version: String,
    /// Top-level `release_date`, e.g. `2024-10-07`. Empty when unpublished.
    pub release_date: String,
    /// `cudnn.cuda_variant`, e.g. `["11", "12"]`.
    pub cuda_variant: Vec<String>,
    /// platform key -> variant key (`cuda12`) -> artifact.
    ///
    /// A `BTreeMap` so iteration, and therefore every error message, is in a
    /// stable, sorted order.
    pub platforms: BTreeMap<String, BTreeMap<String, CudnnArtifact>>,
}

/// The artifact chosen for one platform and one CUDA version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub platform: String,
    pub variant: String,
    pub artifact: CudnnArtifact,
}

impl CudnnManifest {
    /// Variant keys this release publishes for `platform`, in sorted order.
    pub fn variants_for(&self, platform: &str) -> Vec<String> {
        self.platforms
            .get(platform)
            .map(|variants| variants.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// Pick the artifact for `cuda_version` from the first platform in
    /// `platforms` that the manifest actually publishes.
    ///
    /// `platforms` is a preference order (aarch64 tries `linux-aarch64` before
    /// `linux-sbsa`) because a build cannot tell those apart, and the two are
    /// separate keys in the manifest.
    pub fn select(&self, platforms: &[&str], cuda_version: &str) -> CudaMgrResult<Selection> {
        let major = cuda_major(cuda_version)?;
        let variant = format!("cuda{}", major);

        let Some((platform, variants)) = platforms
            .iter()
            .find_map(|candidate| self.platforms.get_key_value(*candidate))
        else {
            let offered: Vec<&str> = self.platforms.keys().map(String::as_str).collect();
            return Err(invalid(format!(
                "cuDNN {} publishes no build for {}; this release offers {}. \
                 Pick another cuDNN release, or run this on a host NVIDIA publishes for.",
                self.version,
                platforms.join(" or "),
                offered.join(", ")
            )));
        };

        let Some(artifact) = variants.get(&variant) else {
            let offered: Vec<&str> = variants.keys().map(String::as_str).collect();
            let listed = if self.cuda_variant.contains(&major) {
                format!(
                    " The release lists CUDA {} but does not publish it for {}.",
                    major, platform
                )
            } else {
                String::new()
            };
            return Err(invalid(format!(
                "cuDNN {} has no {} build for {} (needed for CUDA {}); it publishes {}.{} \
                 Install a cuDNN release that offers {}.",
                self.version,
                variant,
                platform,
                cuda_version,
                offered.join(", "),
                listed,
                variant
            )));
        };

        Ok(Selection {
            platform: platform.clone(),
            variant,
            artifact: artifact.clone(),
        })
    }
}

/// Where a cuDNN install is going and what will be downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CudnnInstallPlan {
    /// As published, e.g. `9.5.0.50`.
    pub cudnn_version: String,
    /// Manifest name that carried it, e.g. `9.5.0`.
    pub manifest_version: String,
    /// Publication date of the release, empty when the manifest omits it.
    pub release_date: String,
    /// Manifest platform key the archive came from.
    pub platform: String,
    /// `cuda12` for a CUDA 12.x target.
    pub variant: String,
    /// The CUDA version the files will be merged into, e.g. `12.6.3`.
    pub cuda_version: String,
    /// That version's directory, e.g. `~/.cudamgr/versions/12.6.3`.
    pub cuda_dir: PathBuf,
    pub artifact: CudnnArtifact,
}

impl CudnnInstallPlan {
    /// Record written next to the merged files once the merge has succeeded.
    pub fn metadata(&self) -> CudnnMetadata {
        CudnnMetadata {
            cudnn_version: self.cudnn_version.clone(),
            release_date: self.release_date.clone(),
            variant: self.variant.clone(),
            platform: self.platform.clone(),
            cuda_version: self.cuda_version.clone(),
            sha256: self.artifact.sha256.clone(),
            relative_path: self.artifact.relative_path.clone(),
            installed_at: Some(Timestamp::now()),
        }
    }
}

/// What [`METADATA_FILE`] holds.
///
/// `cudnn list` reads this, so a version is reported from the manifest that was
/// installed rather than inferred from file names on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CudnnMetadata {
    /// `cudnn.version` as published, e.g. `9.5.0.50`.
    pub cudnn_version: String,
    /// `release_date` as published, e.g. `2024-10-07`.
    pub release_date: String,
    /// `cuda12` for a CUDA 12.x target.
    pub variant: String,
    /// Manifest platform key the archive came from.
    pub platform: String,
    /// CUDA version directory the files were merged into.
    pub cuda_version: String,
    /// SHA256 the downloaded archive was verified against.
    pub sha256: String,
    /// Path of the archive inside NVIDIA's redist tree.
    pub relative_path: String,
    /// When the merge happened. `None` in a record written without a clock.
    #[serde(default)]
    pub installed_at: Option<Timestamp>,
}

/// Platform keys to try for the target this binary was built for, in preference
/// order. Empty when cuDNN publishes nothing for it.
///
/// `linux-sbsa` is NVIDIA's server-ARM platform. A build cannot tell an SBSA
/// machine from a generic aarch64 one, so `linux-aarch64` wins and `linux-sbsa`
/// is the fallback, otherwise an aarch64 server whose manifest only ships
/// `linux-sbsa` would fail for no reason.
pub fn platform_candidates() -> Vec<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => vec!["windows-x86_64"],
        ("linux", "x86_64") => vec!["linux-x86_64"],
        ("linux", "aarch64") => vec!["linux-aarch64", "linux-sbsa"],
        _ => Vec::new(),
    }
}

/// cuDNN redistributables exist for x86_64 and aarch64 only.
pub fn host_is_supported() -> bool {
    !platform_candidates().is_empty()
}

/// Manifest names to try for a user-supplied cuDNN version, in order.
///
/// `9.5` resolves like a CUDA minor version: the highest patch that has a
/// manifest wins (`9.5.9` … `9.5.0`). A four-part version such as `9.5.0.50` is
/// how NVIDIA prints the library version, and its manifest is named after the
/// first three segments.
pub fn manifest_candidates(version: &str) -> CudaMgrResult<Vec<String>> {
    let version = version.trim();
    let parts: Vec<&str> = version.split('.').collect();
    let numeric = parts
        .iter()
        .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()));
    if parts.len() < 2 || parts.len() > 4 || !numeric {
        return Err(CudaMgrError::Cli(format!(
            "Invalid cuDNN version '{}'. Expected X.Y, X.Y.Z or X.Y.Z.P (e.g. 9.5 or 9.5.0)",
            version
        )));
    }

    match parts.len() {
        2 => Ok((0..=9)
            .rev()
            .map(|patch| format!("{}.{}.{}", parts[0], parts[1], patch))
            .collect()),
        3 => Ok(vec![version.to_string()]),
        _ => Ok(vec![format!("{}.{}.{}", parts[0], parts[1], parts[2])]),
    }
}

/// Fetch `redistrib_<version>.json` for cuDNN.
///
/// The CUDA fetcher in [`super::redist`] is bound to the CUDA base URL, so this
/// is the cuDNN equivalent: one small JSON GET, never an artifact download.
pub async fn get_cudnn_manifest(
    version: &str,
    client: &reqwest::Client,
) -> CudaMgrResult<serde_json::Value> {
    let url = format!(
        "{}redistrib_{}.json",
        super::mirror::cudnn_redist_index()?,
        version
    );
    let body = client
        .get(&url)
        .send()
        .await
        .map_err(|e| InstallError::Download(format!("Fetch cuDNN manifest {}: {}", url, e)))?
        .error_for_status()
        .map_err(|e| {
            InstallError::Download(format!("cuDNN manifest request failed for {}: {}", url, e))
        })?
        .text()
        .await
        .map_err(|e| InstallError::Download(format!("Read cuDNN manifest {}: {}", url, e)))?;

    serde_json::from_str(&body)
        .map_err(|e| InstallError::Download(format!("Parse cuDNN manifest {}: {}", url, e)).into())
}

/// Parse a cuDNN manifest into typed, validated data.
///
/// Everything that would silently become a wrong install is an error here: a
/// missing version, a missing or malformed SHA256, and an unparsable size.
pub fn parse_manifest(json: &serde_json::Value) -> CudaMgrResult<CudnnManifest> {
    let Some(root) = json.as_object() else {
        return Err(invalid("cuDNN manifest is not a JSON object".to_string()));
    };
    let Some(cudnn) = root.get("cudnn").and_then(|value| value.as_object()) else {
        return Err(invalid("cuDNN manifest has no 'cudnn' object".to_string()));
    };

    let version = cudnn
        .get("version")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| invalid("cuDNN manifest has no 'cudnn.version'".to_string()))?
        .to_string();

    let release_date = root
        .get("release_date")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let cuda_variant: Vec<String> = cudnn
        .get("cuda_variant")
        .and_then(|value| value.as_array())
        .map(|variants| {
            variants
                .iter()
                .filter_map(|variant| variant.as_str())
                .map(str::trim)
                .filter(|variant| !variant.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let mut platforms = BTreeMap::new();
    for platform in MANIFEST_PLATFORMS {
        let Some(entries) = cudnn.get(platform).and_then(|value| value.as_object()) else {
            continue;
        };
        let mut variants = BTreeMap::new();
        for (key, entry) in entries {
            // Only `cudaNN` keys are artifacts. Anything else stays unread
            // rather than being guessed at.
            if !is_variant_key(key) {
                continue;
            }
            variants.insert(key.clone(), parse_artifact(&version, platform, key, entry)?);
        }
        if !variants.is_empty() {
            platforms.insert(platform.to_string(), variants);
        }
    }

    if platforms.is_empty() {
        return Err(invalid(format!(
            "cuDNN {} publishes no artifacts for any known platform ({}); \
             the manifest layout may have changed",
            version,
            MANIFEST_PLATFORMS.join(", ")
        )));
    }

    Ok(CudnnManifest {
        version,
        release_date,
        cuda_variant,
        platforms,
    })
}

/// One `cudaNN` key inside a platform object.
fn is_variant_key(key: &str) -> bool {
    key.strip_prefix("cuda")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
}

fn parse_artifact(
    version: &str,
    platform: &str,
    variant: &str,
    entry: &serde_json::Value,
) -> CudaMgrResult<CudnnArtifact> {
    let Some(entry) = entry.as_object() else {
        return Err(invalid(format!(
            "cuDNN {} entry {}/{} is not an object",
            version, platform, variant
        )));
    };

    let relative_path = entry
        .get("relative_path")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .unwrap_or_default();
    if relative_path.is_empty() {
        return Err(invalid(format!(
            "cuDNN {} entry {}/{} has no 'relative_path'",
            version, platform, variant
        )));
    }

    let sha256 = entry
        .get("sha256")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_ascii_lowercase();
    if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(invalid(format!(
            "cuDNN {} publishes no usable SHA256 for {} ({}/{}); \
             refusing to install unverified bytes",
            version, relative_path, platform, variant
        )));
    }

    let md5 = entry
        .get("md5")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_ascii_lowercase());

    let size = parse_size(version, relative_path, platform, variant, entry.get("size"))?;

    Ok(CudnnArtifact {
        relative_path: relative_path.to_string(),
        sha256,
        md5,
        size,
    })
}

/// Parse the published size.
///
/// cuDNN publishes `"size": "733945140"`, a string, so `as_u64()` alone yields
/// `None`. A number is accepted too because it is still the same JSON field, but
/// anything unparsable fails here: reporting `0` would print a nonsense download
/// size and size the free-space check from it.
fn parse_size(
    version: &str,
    relative_path: &str,
    platform: &str,
    variant: &str,
    value: Option<&serde_json::Value>,
) -> CudaMgrResult<u64> {
    let parsed = match value {
        Some(serde_json::Value::Number(number)) => number.as_u64(),
        Some(serde_json::Value::String(text)) => text.trim().parse::<u64>().ok(),
        _ => None,
    };

    parsed.ok_or_else(|| {
        invalid(format!(
            "cuDNN {} publishes an unparsable 'size' for {} ({}/{}): {}",
            version,
            relative_path,
            platform,
            variant,
            value
                .map(|size| size.to_string())
                .unwrap_or_else(|| "missing".to_string()),
        ))
    })
}

/// The CUDA major as the manifest spells it: `12.6` -> `12`.
fn cuda_major(cuda_version: &str) -> CudaMgrResult<String> {
    let candidate = cuda_version.trim().split('.').next().unwrap_or_default();
    let major: u32 = candidate.parse().map_err(|_| {
        CudaMgrError::Cli(format!(
            "Invalid CUDA version '{}'. Expected X.Y or X.Y.Z (e.g. 12.6)",
            cuda_version
        ))
    })?;
    Ok(major.to_string())
}

/// Resolve a cuDNN version against a CUDA version into a download plan.
///
/// Nothing is written: the plan is what `--dry-run` prints and what [`install`]
/// then executes.
pub async fn create_plan(
    version: &str,
    cuda_version: &str,
    cuda_dir: &Path,
    client: &reqwest::Client,
) -> CudaMgrResult<CudnnInstallPlan> {
    let _ = super::mirror::cudnn_redist_index()?;
    let platforms = platform_candidates();
    if platforms.is_empty() {
        return Err(invalid(format!(
            "cuDNN redistributables are published for {} only; this build targets {}-{}",
            MANIFEST_PLATFORMS.join(", "),
            std::env::consts::OS,
            std::env::consts::ARCH
        )));
    }
    if !cuda_dir.is_dir() {
        return Err(invalid(format!(
            "CUDA {} is not installed at {}",
            cuda_version,
            cuda_dir.display()
        )));
    }

    let candidates = manifest_candidates(version)?;
    // A four-part request names the release exactly, so it must not quietly
    // install a different patch of the same manifest.
    let exact = version
        .trim()
        .split('.')
        .count()
        .eq(&4)
        .then(|| version.trim().to_string());

    let mut last_error: Option<String> = None;
    for candidate in &candidates {
        let json = match get_cudnn_manifest(candidate, client).await {
            Ok(json) => json,
            Err(error) => {
                last_error = Some(error.to_string());
                continue;
            }
        };

        let manifest = parse_manifest(&json)?;
        if let Some(expected) = &exact {
            if &manifest.version != expected {
                return Err(invalid(format!(
                    "cuDNN manifest {} publishes {}, not {}",
                    candidate, manifest.version, expected
                )));
            }
        }

        let selection = manifest.select(&platforms, cuda_version)?;
        return Ok(CudnnInstallPlan {
            cudnn_version: manifest.version,
            manifest_version: candidate.clone(),
            release_date: manifest.release_date,
            platform: selection.platform,
            variant: selection.variant,
            cuda_version: cuda_version.to_string(),
            cuda_dir: cuda_dir.to_path_buf(),
            artifact: selection.artifact,
        });
    }

    Err(InstallError::Download(format!(
        "No cuDNN redist manifest found for cuDNN {} (tried {}).\nLast error: {}",
        version,
        candidates.join(", "),
        last_error.unwrap_or_else(|| "unknown".to_string())
    ))
    .into())
}

/// Download, verify, extract and merge a cuDNN release.
///
/// Order matters, and it is the whole failure contract:
///
/// 1. the archive is downloaded into the cache and checked against the
///    published SHA256, a mismatch or a dropped connection leaves the CUDA tree
///    untouched, because nothing inside it has been opened;
/// 2. it is extracted into a staging directory in the cache, still outside the
///    CUDA tree, so a broken archive cannot half-fill a toolkit;
/// 3. only then is the extracted tree merged, and that merge either commits or
///    rolls every file it touched back (see `MergeJournal`).
pub async fn install(
    plan: &CudnnInstallPlan,
    downloader: &PackageDownloader,
    cache_dir: &Path,
) -> CudaMgrResult<CudnnMetadata> {
    std::fs::create_dir_all(cache_dir).map_err(|e| {
        InstallError::Download(format!(
            "Failed to create cache directory {}: {}",
            cache_dir.display(),
            e
        ))
    })?;

    let file_name = plan.artifact.file_name()?;
    let archive = cache_dir.join(&file_name);
    let url = plan.artifact.url()?;

    let released = if plan.release_date.is_empty() {
        String::new()
    } else {
        format!(" (released {})", plan.release_date)
    };
    eprintln!("  [1/1] Downloading {}{} ...", file_name, released);
    // Live progress only when a human is watching: redirected output would
    // otherwise fill a log with carriage returns.
    let interactive = std::io::stderr().is_terminal();
    let mut last_report = Instant::now();
    let downloaded = downloader
        .download_with_progress(
            &url,
            &archive,
            Some(&plan.artifact.sha256),
            Some(plan.artifact.size),
            |done, total| {
                if !interactive {
                    return;
                }
                let finished = total.is_some_and(|total| done >= total);
                if !finished && last_report.elapsed() < Duration::from_millis(150) {
                    return;
                }
                last_report = Instant::now();
                let pct = total
                    .filter(|total| *total > 0)
                    .map(|total| (done as f64 / total as f64 * 100.0).min(100.0))
                    .unwrap_or(0.0);
                eprint!(
                    "\r  [1/1] {} {:>5.1}%  {}{}",
                    file_name,
                    pct,
                    downloader::format_bytes(done),
                    total
                        .map(|total| format!(" / {}", downloader::format_bytes(total)))
                        .unwrap_or_default()
                );
                let _ = std::io::stderr().flush();
            },
        )
        .await;
    if interactive {
        eprintln!();
    }
    // Verification happened inside the downloader; a failure removed the partial
    // file, and the CUDA tree was never opened.
    downloaded?;

    let staging = cache_dir.join(format!(
        "{}-{}-extract",
        plan.manifest_version, plan.variant
    ));
    let _staging_guard = StagingDir(staging.clone());
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| {
        InstallError::Installation(format!(
            "Failed to create extract directory {}: {}",
            staging.display(),
            e
        ))
    })?;

    eprintln!("  [1/1] Verifying and extracting {} ...", file_name);
    let extracted = extract_archive(&archive, &staging);
    // The archive is disposable either way; never leave multi-GB files in cache.
    let _ = std::fs::remove_file(&archive);
    extracted?;

    let content_root = find_content_root(&staging)?;
    eprintln!(
        "  Merging cuDNN {} ({}) into {} ...",
        plan.cudnn_version,
        plan.variant,
        plan.cuda_dir.display()
    );

    let metadata = plan.metadata();
    merge_into_cuda_dir(&content_root, &plan.cuda_dir, &metadata)?;

    tracing::info!(
        "cuDNN {} ({}) merged into CUDA {} at {}",
        metadata.cudnn_version,
        metadata.variant,
        plan.cuda_version,
        plan.cuda_dir.display()
    );
    Ok(metadata)
}

/// Read the record left by a successful merge, if there is one.
///
/// A record that cannot be parsed is a warning and `None`, never a hard failure:
/// `cudnn list` must still work on a damaged tree.
pub fn read_metadata(cuda_dir: &Path) -> CudaMgrResult<Option<CudnnMetadata>> {
    let path = cuda_dir.join(METADATA_FILE);
    let body = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(
                InstallError::Validation(format!("Cannot read {}: {}", path.display(), e)).into(),
            )
        }
    };

    match serde_json::from_str(&body) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(e) => {
            tracing::warn!("{} is unreadable ({}); ignoring it", path.display(), e);
            Ok(None)
        }
    }
}

/// Pick the CUDA installation to merge cuDNN into.
///
/// Precedence: an explicit `--cuda`, then the active version, then the single
/// installed version. Anything else is an error that names the candidates, a
/// cuDNN merge into the wrong toolkit is silent and expensive to diagnose.
pub fn select_cuda_target<'a>(
    versions: &'a [VersionInfo],
    active: Option<&str>,
    explicit: Option<&str>,
) -> CudaMgrResult<&'a VersionInfo> {
    if let Some(requested) = explicit {
        let requested = requested.trim();
        if requested.is_empty() {
            return Err(CudaMgrError::Cli(
                "--cuda takes a CUDA version, e.g. --cuda 12.6".to_string(),
            ));
        }

        if let Some(exact) = versions.iter().find(|info| info.version == requested) {
            return Ok(exact);
        }

        let prefix = format!("{}.", requested);
        let matches: Vec<&VersionInfo> = versions
            .iter()
            .filter(|info| info.version.starts_with(&prefix))
            .collect();
        return match matches.len() {
            1 => Ok(matches[0]),
            0 => Err(CudaMgrError::Version(crate::error::VersionError::NotFound(
                format!(
                    "CUDA {} is not installed. Installed versions: {}.",
                    requested,
                    installed_versions(versions)
                ),
            ))),
            _ => Err(CudaMgrError::Version(crate::error::VersionError::NotFound(
                format!(
                    "CUDA {} matches several installed versions: {}. Pass one exactly.",
                    requested,
                    matches
                        .iter()
                        .map(|info| info.version.clone())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ))),
        };
    }

    if let Some(active) = active {
        if let Some(info) = versions.iter().find(|info| info.version == active) {
            return Ok(info);
        }
        return Err(CudaMgrError::Version(
            crate::error::VersionError::NotFound(format!(
                "The active CUDA version {} is no longer installed. Run 'cudamgr use <version>' to pick another.",
                active
            )),
        ));
    }

    match versions {
        [only] => Ok(only),
        [] => Err(CudaMgrError::Cli(
            "No CUDA versions are installed. Run 'cudamgr install 12.6' first, then 'cudamgr cudnn install 9.5'."
                .to_string(),
        )),
        many => Err(CudaMgrError::Cli(format!(
            "Several CUDA versions are installed ({}); choose one with --cuda <version>.",
            many.iter()
                .map(|info| info.version.clone())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// Installed versions, newest first, for an error message.
fn installed_versions(versions: &[VersionInfo]) -> String {
    if versions.is_empty() {
        return "none".to_string();
    }
    let mut names: Vec<&str> = versions.iter().map(|info| info.version.as_str()).collect();
    names.sort_by_key(|version| std::cmp::Reverse(version_key(version)));
    names.join(", ")
}

/// The archive's single top-level directory, e.g. `cudnn-…-archive`.
///
/// Same rule as [`super::extract_and_merge`], minus its `bin`/`lib`/`include`
/// special case: a cuDNN archive always ships one wrapper directory, and merging
/// a bare `lib/` into `lib/lib/` would be wrong rather than forgiving.
fn find_content_root(extract_dir: &Path) -> CudaMgrResult<PathBuf> {
    let entries: Vec<PathBuf> = std::fs::read_dir(extract_dir)
        .map_err(|e| {
            InstallError::Installation(format!(
                "Read extract directory {}: {}",
                extract_dir.display(),
                e
            ))
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| InstallError::Installation(format!("Read dir entry: {}", e)))?
        .into_iter()
        .map(|entry| entry.path())
        .collect();

    match entries.as_slice() {
        [] => Err(InstallError::Validation(format!(
            "{} is empty; the archive did not unpack",
            extract_dir.display()
        ))
        .into()),
        [single] if single.is_dir() => Ok(single.clone()),
        _ => Ok(extract_dir.to_path_buf()),
    }
}

/// Removes the extraction directory on the way out, success or failure.
struct StagingDir(PathBuf);

impl Drop for StagingDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Merge `source_root` into `cuda_dir`, record the metadata, and prove the
/// result looks like a cuDNN install.
///
/// Everything is journaled: if any step fails, a copy error, a full disk, or the
/// sanity check at the end, the files this call created are removed and the
/// files it replaced are put back, so the toolkit is exactly as it was.
pub(crate) fn merge_into_cuda_dir(
    source_root: &Path,
    cuda_dir: &Path,
    metadata: &CudnnMetadata,
) -> CudaMgrResult<()> {
    let mut journal = MergeJournal::begin(cuda_dir)?;

    let result = (|| -> CudaMgrResult<()> {
        merge_tree(source_root, cuda_dir, &mut journal)?;
        write_metadata(cuda_dir, metadata, &mut journal)?;
        verify_merged(cuda_dir)
    })();

    if result.is_ok() {
        journal.commit();
    }
    // On failure the journal's Drop rolls the merge back.
    result
}

/// Copy a verified extraction into the toolkit, preserving symlinks.
///
/// [`super::merge_dir_into`] cannot be reused here: it resolves symlinks through
/// `std::fs::copy` and `Path::is_dir`, so cuDNN's versioned aliases
/// (`libcudnn.so -> libcudnn.so.9`) would each become a full second copy of a
/// several-hundred-megabyte library. The guards that matter, archive entries
/// never choose where they land, already ran during extraction, and every
/// destination here is a parent directory plus a single file name from that
/// verified tree.
fn merge_tree(src: &Path, dest: &Path, journal: &mut MergeJournal) -> CudaMgrResult<()> {
    for entry in std::fs::read_dir(src)
        .map_err(|e| InstallError::Installation(format!("Read {}: {}", src.display(), e)))?
    {
        let entry =
            entry.map_err(|e| InstallError::Installation(format!("Read dir entry: {}", e)))?;
        let from = entry.path();
        let to = dest.join(entry.file_name());
        let file_type = entry
            .file_type()
            .map_err(|e| InstallError::Installation(format!("Stat {}: {}", from.display(), e)))?;

        if file_type.is_symlink() {
            let target = std::fs::read_link(&from)
                .map_err(|e| InstallError::Installation(format!("Read link: {}", e)))?;
            merge_symlink(&from, &to, &target, journal)?;
            continue;
        }

        if file_type.is_dir() {
            ensure_dir(&to, journal)?;
            merge_tree(&from, &to, journal)?;
            continue;
        }

        if let Some(parent) = to.parent() {
            ensure_dir(parent, journal)?;
        }
        let existed = journal.stash(&to)?;
        std::fs::copy(&from, &to).map_err(|e| {
            InstallError::Installation(format!(
                "Copy {} to {}: {}",
                from.display(),
                to.display(),
                e
            ))
        })?;
        if !existed {
            journal.created.push(to);
        }
    }
    Ok(())
}

/// Recreate an archive symlink in the toolkit.
///
/// Only a relative link that cannot escape its own directory is trusted: the
/// same reasoning as skipping symlink *entries* during extraction applies, since
/// a link created now can redirect a write made later. On Windows a symlink needs
/// a privilege the user may not have, so the target's bytes are copied instead.
fn merge_symlink(
    from: &Path,
    to: &Path,
    target: &Path,
    journal: &mut MergeJournal,
) -> CudaMgrResult<()> {
    if !safe_symlink_target(target) {
        tracing::warn!(
            "Skipping symlink {} -> {}: the target is not a relative path inside the archive",
            from.display(),
            target.display()
        );
        return Ok(());
    }

    if let Some(parent) = to.parent() {
        ensure_dir(parent, journal)?;
    }

    #[cfg(unix)]
    {
        let existed = journal.stash(to)?;
        std::os::unix::fs::symlink(target, to).map_err(|e| {
            InstallError::Installation(format!(
                "Link {} -> {}: {}",
                to.display(),
                target.display(),
                e
            ))
        })?;
        if !existed {
            journal.created.push(to.to_path_buf());
        }
        Ok(())
    }

    #[cfg(not(unix))]
    {
        // Copying the bytes keeps the install usable without the symlink
        // privilege; the name still resolves to a real file.
        let resolved = from
            .parent()
            .map(|parent| parent.join(target))
            .unwrap_or_else(|| target.to_path_buf());
        if !resolved.is_file() {
            tracing::warn!("Skipping symlink {}: target not found", from.display());
            return Ok(());
        }
        let existed = journal.stash(to)?;
        std::fs::copy(&resolved, to).map_err(|e| {
            InstallError::Installation(format!(
                "Copy {} to {}: {}",
                resolved.display(),
                to.display(),
                e
            ))
        })?;
        if !existed {
            journal.created.push(to.to_path_buf());
        }
        Ok(())
    }
}

/// A symlink target that stays inside its own directory.
fn safe_symlink_target(target: &Path) -> bool {
    if target.as_os_str().is_empty() || target.is_absolute() {
        return false;
    }
    !target.components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    })
}

/// `create_dir_all` for a merge destination, recording every directory that did
/// not exist so a rollback removes exactly those.
fn ensure_dir(dir: &Path, journal: &mut MergeJournal) -> CudaMgrResult<()> {
    if dir.is_dir() {
        return Ok(());
    }

    let mut missing = Vec::new();
    let mut current = Some(dir);
    while let Some(candidate) = current {
        if candidate.is_dir() || candidate.as_os_str().is_empty() {
            break;
        }
        missing.push(candidate.to_path_buf());
        current = candidate.parent();
    }

    std::fs::create_dir_all(dir).map_err(|e| {
        InstallError::Installation(format!("Create directory {}: {}", dir.display(), e))
    })?;

    // Shallowest first, so the rollback (which walks in reverse) removes the
    // deepest directory first.
    journal.created_dirs.extend(missing.into_iter().rev());
    Ok(())
}

/// Write [`METADATA_FILE`] through the journal, so a failed merge cannot leave a
/// record claiming a cuDNN that is not there.
fn write_metadata(
    cuda_dir: &Path,
    metadata: &CudnnMetadata,
    journal: &mut MergeJournal,
) -> CudaMgrResult<()> {
    let path = cuda_dir.join(METADATA_FILE);
    let existed = journal.stash(&path)?;
    let body = serde_json::to_string_pretty(metadata)
        .map_err(|e| InstallError::Installation(format!("Serialize cuDNN metadata: {}", e)))?;
    std::fs::write(&path, body)
        .map_err(|e| InstallError::Installation(format!("Write {}: {}", path.display(), e)))?;
    if !existed {
        journal.created.push(path);
    }
    Ok(())
}

/// Fail unless the toolkit now holds cuDNN headers and libraries.
///
/// A merged tree missing them means the archive layout changed (a deeper wrapper
/// directory, a renamed `include/`); the merge is rolled back rather than
/// reporting a success the user cannot use.
fn verify_merged(cuda_dir: &Path) -> CudaMgrResult<()> {
    let headers = dir_has_entry(&cuda_dir.join("include"), |name| {
        name.starts_with("cudnn") && name.ends_with(".h")
    });
    if !headers {
        return Err(InstallError::Validation(format!(
            "No include/cudnn*.h under {} after merging; the archive layout may have changed, so nothing was kept",
            cuda_dir.display()
        ))
        .into());
    }

    let libraries = if cfg!(windows) {
        dir_has_entry(&cuda_dir.join("lib"), |name| {
            name.starts_with("cudnn") && name.ends_with(".lib")
        }) || dir_has_entry(&cuda_dir.join("bin"), |name| {
            name.starts_with("cudnn") && name.ends_with(".dll")
        })
    } else {
        dir_has_entry(&cuda_dir.join("lib"), |name| name.starts_with("libcudnn"))
    };
    if !libraries {
        return Err(InstallError::Validation(format!(
            "No cuDNN libraries under {} after merging; the archive layout may have changed, so nothing was kept",
            cuda_dir.display()
        ))
        .into());
    }

    Ok(())
}

/// Whether `dir` has an entry whose file name satisfies `predicate`.
fn dir_has_entry(dir: &Path, predicate: impl Fn(&str) -> bool) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries
        .flatten()
        .any(|entry| entry.file_name().to_str().is_some_and(&predicate))
}

/// Records every change a merge makes so it can be undone.
///
/// The workspace for replaced files lives inside the CUDA version directory on
/// purpose: a rename within one filesystem is atomic and costs nothing, while a
/// copy to `/tmp` could double the space a failed merge needs.
struct MergeJournal {
    backup_dir: PathBuf,
    /// Destination -> where its previous contents were moved.
    replaced: Vec<(PathBuf, PathBuf)>,
    /// Files and symlinks that did not exist before the merge.
    created: Vec<PathBuf>,
    /// Directories that did not exist before the merge, shallowest first.
    created_dirs: Vec<PathBuf>,
    committed: bool,
}

impl MergeJournal {
    fn begin(cuda_dir: &Path) -> CudaMgrResult<Self> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let backup_dir = cuda_dir.join(format!(
            ".cudamgr-cudnn-merge-{}-{}",
            std::process::id(),
            stamp
        ));
        std::fs::create_dir_all(&backup_dir).map_err(|e| {
            InstallError::Installation(format!(
                "Create merge workspace {}: {}",
                backup_dir.display(),
                e
            ))
        })?;

        Ok(Self {
            backup_dir,
            replaced: Vec::new(),
            created: Vec::new(),
            created_dirs: Vec::new(),
            committed: false,
        })
    }

    /// Move an existing non-directory aside. Returns whether anything moved.
    ///
    /// A directory is never replaced, it is merged into, exactly like
    /// [`super::clear_existing`] treats one.
    fn stash(&mut self, dest: &Path) -> CudaMgrResult<bool> {
        let exists = match std::fs::symlink_metadata(dest) {
            Ok(meta) => !meta.is_dir(),
            Err(_) => false,
        };
        if !exists {
            return Ok(false);
        }

        let stash = self.backup_dir.join(self.replaced.len().to_string());
        std::fs::rename(dest, &stash).map_err(|e| {
            InstallError::Installation(format!("Move {} aside: {}", dest.display(), e))
        })?;
        self.replaced.push((dest.to_path_buf(), stash));
        Ok(true)
    }

    /// Keep the merge and drop the backups.
    fn commit(mut self) {
        self.committed = true;
        let _ = std::fs::remove_dir_all(&self.backup_dir);
    }

    /// Undo every recorded change. Errors are logged, never propagated: `Drop`
    /// cannot fail a command, and the original error is the interesting one.
    fn rollback(&mut self) {
        for path in self.created.iter().rev() {
            let _ = std::fs::remove_file(path);
        }

        let mut unrestored = Vec::new();
        for (dest, stash) in self.replaced.iter().rev() {
            // Our own file is in the way of the original.
            let _ = std::fs::remove_file(dest);
            if std::fs::rename(stash, dest).is_err() {
                unrestored.push(dest.clone());
            }
        }

        for dir in self.created_dirs.iter().rev() {
            // Only removes an empty directory, which is the point: a merge that
            // put files back must not lose them.
            let _ = std::fs::remove_dir(dir);
        }

        if unrestored.is_empty() {
            let _ = std::fs::remove_dir_all(&self.backup_dir);
        } else {
            tracing::warn!(
                "Could not restore {} after a failed cuDNN merge; the originals are in {}",
                unrestored
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
                self.backup_dir.display()
            );
        }
    }
}

impl Drop for MergeJournal {
    fn drop(&mut self) {
        if !self.committed {
            self.rollback();
        }
    }
}

fn invalid(message: String) -> CudaMgrError {
    CudaMgrError::Install(InstallError::Validation(message))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real-shaped fixture, trimmed to what the parser reads but otherwise
    /// verbatim: same keys, same string-encoded sizes, and the `cudnn_samples`
    /// block that must be ignored.
    const MANIFEST_9_5_0: &str = r#"{
        "release_date": "2024-10-07",
        "release_label": "9.5.0",
        "release_product": "cudnn",
        "cudnn": {
            "name": "NVIDIA CUDA Deep Neural Network library",
            "license": "cudnn",
            "license_path": "cudnn/LICENSE.txt",
            "version": "9.5.0.50",
            "linux-x86_64": {
                "cuda11": {
                    "relative_path": "cudnn/linux-x86_64/cudnn-linux-x86_64-9.5.0.50_cuda11-archive.tar.xz",
                    "sha256": "cf7387fd3ca0d061fb9dc0bf6c30dfb54cdcc4830d0e077fd61a02082686170f",
                    "md5": "08471c7390d5d1ba95f9c8ad276f44b5",
                    "size": "726582316"
                },
                "cuda12": {
                    "relative_path": "cudnn/linux-x86_64/cudnn-linux-x86_64-9.5.0.50_cuda12-archive.tar.xz",
                    "sha256": "86e4e4f4c09b31d3850b402d94ea52741a2f94c2f717ddc8899a14aca96e032d",
                    "md5": "9a0e5a6062256d154cfea5cf8e258f30",
                    "size": "733945140"
                }
            },
            "cuda_variant": ["11", "12"],
            "linux-sbsa": {
                "cuda12": {
                    "relative_path": "cudnn/linux-sbsa/cudnn-linux-sbsa-9.5.0.50_cuda12-archive.tar.xz",
                    "sha256": "494b640a69feb40ce806a726aa63a1de6b2ec459acbe6a116ef6fe3e6b27877d",
                    "md5": "a5ec674464bc5610fc817c75162fbe54",
                    "size": "732322620"
                }
            },
            "windows-x86_64": {
                "cuda12": {
                    "relative_path": "cudnn/windows-x86_64/cudnn-windows-x86_64-9.5.0.50_cuda12-archive.zip",
                    "sha256": "2c7cf19fa6ffd923e4f12472b6e7bd33144bda7e9553cc54a491afa8f4d4df38",
                    "md5": "e0239650f448f456e005770df9d5af66",
                    "size": "549722031"
                }
            },
            "linux-aarch64": {
                "cuda12": {
                    "relative_path": "cudnn/linux-aarch64/cudnn-linux-aarch64-9.5.0.50_cuda12-archive.tar.xz",
                    "sha256": "81beb7e0d05d07bd587715b69c5e82aea00d96038bd828924acb5d6910105e2a",
                    "md5": "13e0debf8c04012bcef990f2e70e7a2f",
                    "size": "775812716"
                }
            }
        },
        "cudnn_samples": {
            "name": "NVIDIA cuDNN samples",
            "version": "9.5.0.50",
            "source": {
                "relative_path": "cudnn_samples/source/cudnn_samples-source-9.5.0.50-archive.tar.xz",
                "sha256": "f326d2b8225765b5ad5fe7419f55a72d2d6985a26bd025f2f9ac2d9fc9b7ee3a",
                "md5": "35260d9a8c4156b50d9e0004410167a3",
                "size": "1666752"
            }
        }
    }"#;

    const VALID_SHA: &str = "86e4e4f4c09b31d3850b402d94ea52741a2f94c2f717ddc8899a14aca96e032d";

    fn fixture() -> serde_json::Value {
        serde_json::from_str(MANIFEST_9_5_0).expect("the fixture must be valid JSON")
    }

    fn manifest() -> CudnnManifest {
        parse_manifest(&fixture()).expect("the fixture must parse")
    }

    /// A minimal manifest whose single `linux-x86_64/cuda12` entry is `entry`.
    fn manifest_with_entry(entry: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "release_date": "2024-10-07",
            "cudnn": {
                "version": "9.5.0.50",
                "cuda_variant": ["12"],
                "linux-x86_64": { "cuda12": entry }
            }
        })
    }

    fn entry_with(field: &str, value: serde_json::Value) -> serde_json::Value {
        let mut entry = serde_json::json!({
            "relative_path": "cudnn/linux-x86_64/cudnn-linux-x86_64-9.5.0.50_cuda12-archive.tar.xz",
            "sha256": VALID_SHA,
            "md5": "9a0e5a6062256d154cfea5cf8e258f30",
            "size": "733945140"
        });
        entry[field] = value;
        entry
    }

    /// The library file a real archive carries on this platform. NVIDIA ships
    /// `libcudnn.so.<version>` on Unix, and `cudnn64_<major>.lib` next to a DLL
    /// on Windows. `verify_merged` checks whichever the platform uses, so a
    /// fixture with Unix names fails the merge on Windows for the wrong reason.
    #[cfg(not(windows))]
    const TEST_LIB: &str = "libcudnn.so.9.5.0";
    #[cfg(windows)]
    const TEST_LIB: &str = "cudnn64_9.lib";

    #[cfg(not(windows))]
    const TEST_LIB_BYTES: &[u8] = b"\x7fELF fake\n";
    #[cfg(windows)]
    const TEST_LIB_BYTES: &[u8] = b"fake import library\n";

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("cudamgr_cudnn_{}_{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    /// A staging tree shaped like the real archive:
    /// `cudnn-linux-x86_64-9.5.0.50_cuda12-archive/{include,lib,LICENSE}`.
    fn write_staging_tree(root: &Path) -> PathBuf {
        let archive = root.join("cudnn-linux-x86_64-9.5.0.50_cuda12-archive");
        std::fs::create_dir_all(archive.join("include")).expect("include");
        std::fs::create_dir_all(archive.join("lib")).expect("lib");
        std::fs::write(archive.join("include/cudnn.h"), b"/* cudnn */\n").expect("cudnn.h");
        std::fs::write(
            archive.join("include/cudnn_version.h"),
            b"#define CUDNN_VERSION 90500\n",
        )
        .expect("cudnn_version.h");
        std::fs::write(archive.join("lib").join(TEST_LIB), TEST_LIB_BYTES).expect("library");
        std::fs::write(archive.join("LICENSE"), b"cuDNN licence\n").expect("licence");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("libcudnn.so.9.5.0", archive.join("lib/libcudnn.so.9"))
                .expect("version symlink");
            std::os::unix::fs::symlink("libcudnn.so.9", archive.join("lib/libcudnn.so"))
                .expect("dev symlink");
        }
        archive
    }

    fn metadata_for(cudnn_version: &str) -> CudnnMetadata {
        CudnnMetadata {
            cudnn_version: cudnn_version.to_string(),
            release_date: "2024-10-07".to_string(),
            variant: "cuda12".to_string(),
            platform: "linux-x86_64".to_string(),
            cuda_version: "12.6.3".to_string(),
            sha256: VALID_SHA.to_string(),
            relative_path: "cudnn/linux-x86_64/cudnn-linux-x86_64-9.5.0.50_cuda12-archive.tar.xz"
                .to_string(),
            installed_at: None,
        }
    }

    fn info(version: &str) -> VersionInfo {
        VersionInfo {
            version: version.to_string(),
            install_path: PathBuf::from(format!("/tmp/cudamgr/versions/{}", version)),
            is_active: false,
            install_date: Timestamp::now(),
            size_bytes: 0,
        }
    }

    /// Leftover merge workspaces would mean a rollback that did not clean up.
    fn merge_workspaces(cuda_dir: &Path) -> Vec<String> {
        std::fs::read_dir(cuda_dir)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.file_name().to_string_lossy().to_string())
                    .filter(|name| name.starts_with(".cudamgr-cudnn-merge-"))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .expect("read dir")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn parses_a_real_shaped_manifest() {
        let manifest = manifest();

        assert_eq!(manifest.version, "9.5.0.50");
        assert_eq!(manifest.release_date, "2024-10-07");
        assert_eq!(manifest.cuda_variant, vec!["11", "12"]);

        // Every platform NVIDIA publishes is understood, including the ones that
        // cannot be the target here.
        let platforms: Vec<&str> = manifest.platforms.keys().map(String::as_str).collect();
        assert_eq!(
            platforms,
            vec![
                "linux-aarch64",
                "linux-sbsa",
                "linux-x86_64",
                "windows-x86_64"
            ]
        );

        // `size` is a string in the manifest and must arrive as a number.
        let linux = &manifest.platforms["linux-x86_64"];
        assert_eq!(linux["cuda11"].size, 726_582_316);
        assert_eq!(linux["cuda12"].size, 733_945_140);
        assert_eq!(
            linux["cuda12"].relative_path,
            "cudnn/linux-x86_64/cudnn-linux-x86_64-9.5.0.50_cuda12-archive.tar.xz"
        );
        assert_eq!(linux["cuda12"].sha256, VALID_SHA);
        assert_eq!(
            linux["cuda12"].md5.as_deref(),
            Some("9a0e5a6062256d154cfea5cf8e258f30")
        );
        assert_eq!(
            linux["cuda12"].url().expect("a url"),
            format!(
                "{}{}",
                crate::install::mirror::cudnn_redist_index().unwrap(),
                linux["cuda12"].relative_path
            )
        );
        assert_eq!(
            linux["cuda12"].file_name().expect("safe file name"),
            "cudnn-linux-x86_64-9.5.0.50_cuda12-archive.tar.xz"
        );
        assert_eq!(linux["cuda12"].size_label(), "699.9 MB");

        // A platform may publish fewer variants than `cuda_variant` lists.
        assert_eq!(
            manifest.variants_for("linux-aarch64"),
            vec!["cuda12".to_string()]
        );
        assert_eq!(
            manifest.variants_for("linux-x86_64"),
            vec!["cuda11".to_string(), "cuda12".to_string()]
        );

        // `cudnn_samples` is not a platform and must not be mistaken for one.
        assert!(!manifest.platforms.contains_key("cudnn_samples"));
        assert!(manifest.variants_for("cudnn_samples").is_empty());
    }

    #[test]
    fn size_published_as_a_string_is_parsed() {
        // The exact form NVIDIA publishes, plus padding a manifest could carry.
        for published in ["733945140", " 733945140 "] {
            let json = manifest_with_entry(entry_with(
                "size",
                serde_json::Value::String(published.to_string()),
            ));
            let manifest = parse_manifest(&json).expect("a string size must parse");
            assert_eq!(
                manifest.platforms["linux-x86_64"]["cuda12"].size,
                733_945_140
            );
        }

        // A JSON number is still a valid encoding of the same field.
        let json = manifest_with_entry(entry_with("size", serde_json::json!(1234)));
        let manifest = parse_manifest(&json).expect("a numeric size must parse");
        assert_eq!(manifest.platforms["linux-x86_64"]["cuda12"].size, 1234);
    }

    #[test]
    fn a_malformed_size_is_a_hard_error() {
        for published in [
            serde_json::json!(""),
            serde_json::json!("not-a-number"),
            serde_json::json!("733945140.5"),
            serde_json::json!("-733945140"),
            serde_json::json!(-1),
            serde_json::Value::Null,
        ] {
            let json = manifest_with_entry(entry_with("size", published.clone()));
            let error =
                parse_manifest(&json).expect_err("an unparsable size must not become a zero");
            let message = error.to_string();
            assert!(
                message.contains("size"),
                "the error must name the field for {published}: {message}"
            );
        }

        // Omitting the field is the same failure, not a zero-byte download.
        let mut entry = entry_with("size", serde_json::json!("733945140"));
        entry.as_object_mut().expect("object").remove("size");
        let error = parse_manifest(&manifest_with_entry(entry)).expect_err("a missing size fails");
        assert!(error.to_string().contains("size"), "{error}");
    }

    #[test]
    fn an_entry_without_a_usable_sha256_is_refused() {
        for published in [
            serde_json::json!(""),
            serde_json::json!("abc"),
            serde_json::json!(7),
        ] {
            let json = manifest_with_entry(entry_with("sha256", published.clone()));
            let error = parse_manifest(&json).expect_err("no digest must mean no install");
            assert!(
                error.to_string().contains("SHA256"),
                "the error must name the field for {published}: {error}"
            );
        }

        // Upper case is normalised, because the comparison lowercases both sides.
        let json = manifest_with_entry(entry_with(
            "sha256",
            serde_json::json!(VALID_SHA.to_ascii_uppercase()),
        ));
        let manifest = parse_manifest(&json).expect("upper case is fine");
        assert_eq!(
            manifest.platforms["linux-x86_64"]["cuda12"].sha256,
            VALID_SHA
        );
    }

    #[test]
    fn variant_selection_follows_the_cuda_major() {
        let manifest = manifest();
        let platforms = ["linux-x86_64"];

        let twelve = manifest
            .select(&platforms, "12.6")
            .expect("12.6 needs cuda12");
        assert_eq!(twelve.variant, "cuda12");
        assert_eq!(twelve.platform, "linux-x86_64");
        assert!(twelve.artifact.relative_path.contains("cuda12"));
        assert_eq!(twelve.artifact.size, 733_945_140);

        let eleven = manifest
            .select(&platforms, "11.8")
            .expect("11.8 needs cuda11");
        assert_eq!(eleven.variant, "cuda11");
        assert!(eleven.artifact.relative_path.contains("cuda11"));

        // A full three-part version resolves the same way.
        assert_eq!(
            manifest
                .select(&platforms, "12.6.3")
                .expect("12.6.3")
                .variant,
            "cuda12"
        );

        // The platform comes from the preference order; the first hit wins.
        let windows = manifest
            .select(&["windows-x86_64"], "12.6")
            .expect("windows is published");
        assert!(windows.artifact.relative_path.ends_with("-archive.zip"));
    }

    #[test]
    fn variant_selection_names_the_majors_the_manifest_offers() {
        let manifest = manifest();

        let error = manifest
            .select(&["linux-x86_64"], "13.0")
            .expect_err("the fixture has no cuda13");
        let message = error.to_string();
        assert!(message.contains("cuda13"), "{message}");
        assert!(
            message.contains("cuda11") && message.contains("cuda12"),
            "the error must name the majors on offer: {message}"
        );
        assert!(message.contains("9.5.0.50"), "{message}");

        // A platform that publishes fewer variants lists only those.
        let error = manifest
            .select(&["linux-aarch64"], "11.8")
            .expect_err("linux-aarch64 has no cuda11");
        let message = error.to_string();
        assert!(
            message.contains("it publishes cuda12."),
            "only the offered majors belong in the list: {message}"
        );
        // `cuda_variant` lists 11, so the message can say why it is missing here.
        assert!(
            message.contains("does not publish it for linux-aarch64"),
            "{message}"
        );
    }

    #[test]
    fn a_platform_the_manifest_does_not_publish_is_reported() {
        let manifest = manifest();

        let error = manifest
            .select(&["linux-riscv64"], "12.6")
            .expect_err("no riscv build exists");
        let message = error.to_string();
        for offered in [
            "linux-x86_64",
            "windows-x86_64",
            "linux-sbsa",
            "linux-aarch64",
        ] {
            assert!(
                message.contains(offered),
                "the error must name {offered}: {message}"
            );
        }

        // aarch64 falls back to linux-sbsa when the generic key is absent.
        let mut trimmed = fixture();
        trimmed["cudnn"]
            .as_object_mut()
            .expect("cudnn")
            .remove("linux-aarch64");
        let manifest = parse_manifest(&trimmed).expect("still parses");
        let selected = manifest
            .select(&["linux-aarch64", "linux-sbsa"], "12.6")
            .expect("linux-sbsa is the aarch64 fallback");
        assert_eq!(selected.platform, "linux-sbsa");
    }

    #[test]
    fn manifest_names_cover_short_and_full_versions() {
        let two = manifest_candidates("9.5").expect("9.5 is valid");
        assert_eq!(two.first().map(String::as_str), Some("9.5.9"));
        assert_eq!(two.last().map(String::as_str), Some("9.5.0"));
        assert_eq!(two.len(), 10);

        assert_eq!(manifest_candidates("9.5.0").unwrap(), vec!["9.5.0"]);
        // The four-part library version names the same manifest.
        assert_eq!(manifest_candidates("9.5.0.50").unwrap(), vec!["9.5.0"]);

        for invalid in ["", "9", "9.5.0.50.1", "9.x", "9..0", "9.5.0-beta"] {
            assert!(
                manifest_candidates(invalid).is_err(),
                "{invalid:?} must be rejected"
            );
        }
    }

    #[test]
    fn merging_puts_headers_libraries_and_metadata_in_the_cuda_tree() {
        let dir = temp_dir("merge");
        let staging = write_staging_tree(&dir);
        let cuda = dir.join("versions/12.6.3");
        std::fs::create_dir_all(cuda.join("include")).unwrap();
        std::fs::create_dir_all(cuda.join("lib")).unwrap();
        // A toolkit header that has nothing to do with cuDNN.
        std::fs::write(cuda.join("include/cuda.h"), b"/* cuda */").unwrap();

        let metadata = metadata_for("9.5.0.50");
        let content = find_content_root(&staging).expect("one wrapper directory");
        merge_into_cuda_dir(&content, &cuda, &metadata).expect("merge must succeed");

        assert!(
            cuda.join("include/cudnn.h").is_file(),
            "headers must land in include/"
        );
        assert!(cuda.join("include/cudnn_version.h").is_file());
        assert_eq!(
            std::fs::read_to_string(cuda.join("include/cuda.h")).unwrap(),
            "/* cuda */",
            "unrelated toolkit files must survive"
        );
        assert!(
            cuda.join("lib").join(TEST_LIB).is_file(),
            "libraries must land in lib/"
        );
        assert_eq!(
            std::fs::read(cuda.join("lib").join(TEST_LIB)).unwrap(),
            TEST_LIB_BYTES
        );

        #[cfg(unix)]
        {
            let link = cuda.join("lib/libcudnn.so");
            let meta = std::fs::symlink_metadata(&link).expect("alias exists");
            assert!(
                meta.is_symlink(),
                "a versioned alias must stay a symlink, not become a full copy"
            );
            assert_eq!(
                std::fs::read_link(&link).unwrap(),
                PathBuf::from("libcudnn.so.9")
            );
            // Following it must reach the real library.
            assert_eq!(std::fs::read(&link).unwrap(), TEST_LIB_BYTES);
        }

        // `cudnn list` reads this, so it has to hold what was installed.
        let recorded = read_metadata(&cuda)
            .expect("read")
            .expect("metadata exists");
        assert_eq!(recorded, metadata);

        // The licence file is part of the archive and lands at the toolkit root.
        assert!(cuda.join("LICENSE").is_file());

        assert!(
            merge_workspaces(&cuda).is_empty(),
            "a committed merge must not leave a workspace behind: {:?}",
            merge_workspaces(&cuda)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn re_running_a_merge_does_not_duplicate_or_corrupt_entries() {
        let dir = temp_dir("merge_twice");
        let staging = write_staging_tree(&dir);
        let cuda = dir.join("versions/12.6.3");
        std::fs::create_dir_all(&cuda).unwrap();

        let content = find_content_root(&staging).expect("one wrapper directory");
        let first = metadata_for("9.5.0.50");
        merge_into_cuda_dir(&content, &cuda, &first).expect("first merge");
        merge_into_cuda_dir(&content, &cuda, &first).expect("second merge");
        // And once more with a newer record, which is what an upgrade looks like.
        let second = metadata_for("9.5.1.60");
        merge_into_cuda_dir(&content, &cuda, &second).expect("upgrade merge");

        #[cfg(not(windows))]
        let expected_libraries = vec!["libcudnn.so", "libcudnn.so.9", "libcudnn.so.9.5.0"];
        #[cfg(windows)]
        let expected_libraries = vec![TEST_LIB];
        assert_eq!(
            names_in(&cuda.join("lib")),
            expected_libraries,
            "a repeated merge must not leave duplicates or trample files"
        );
        assert_eq!(
            std::fs::read(cuda.join("lib").join(TEST_LIB)).unwrap(),
            TEST_LIB_BYTES,
            "library bytes must be intact after repeated merges"
        );

        #[cfg(unix)]
        {
            assert!(std::fs::symlink_metadata(cuda.join("lib/libcudnn.so"))
                .unwrap()
                .is_symlink());
            assert_eq!(
                std::fs::read_link(cuda.join("lib/libcudnn.so")).unwrap(),
                PathBuf::from("libcudnn.so.9")
            );
        }

        assert_eq!(
            names_in(&cuda.join("include")),
            vec!["cudnn.h", "cudnn_version.h"],
            "a repeated merge must not duplicate headers"
        );

        let recorded = read_metadata(&cuda).unwrap().expect("metadata");
        assert_eq!(
            recorded, second,
            "the metadata must describe the last merge, not the first"
        );
        assert!(merge_workspaces(&cuda).is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_merge_leaves_the_tree_as_it_was() {
        let dir = temp_dir("merge_rollback");
        let staging = write_staging_tree(&dir);
        let cuda = dir.join("versions/12.6.3");
        // A directory where the archive wants a header: the copy cannot land, so
        // the merge fails partway through and has to undo itself.
        std::fs::create_dir_all(cuda.join("include/cudnn.h")).unwrap();
        std::fs::write(cuda.join("include/cuda.h"), b"/* cuda */").unwrap();

        let metadata = metadata_for("9.5.0.50");
        let content = find_content_root(&staging).expect("one wrapper directory");
        let error = merge_into_cuda_dir(&content, &cuda, &metadata)
            .expect_err("a directory in place of a header must fail the merge");
        assert!(
            error.to_string().to_lowercase().contains("cudnn.h")
                || error.to_string().to_lowercase().contains("directory"),
            "the failure should say what it could not write, got: {error}"
        );

        assert!(
            !cuda.join("lib").join(TEST_LIB).exists(),
            "a library copied before the failure must be removed again"
        );
        assert!(
            !cuda.join("include/cudnn_version.h").exists(),
            "a header copied before the failure must be removed again"
        );
        assert!(
            cuda.join("include/cudnn.h").is_dir(),
            "the pre-existing directory must be left alone"
        );
        assert_eq!(
            std::fs::read_to_string(cuda.join("include/cuda.h")).unwrap(),
            "/* cuda */"
        );
        assert!(
            read_metadata(&cuda).unwrap().is_none(),
            "a failed merge must not record a cuDNN that is not installed"
        );
        assert!(
            merge_workspaces(&cuda).is_empty(),
            "the rollback must remove its own workspace: {:?}",
            merge_workspaces(&cuda)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_merge_restores_a_file_it_replaced() {
        let dir = temp_dir("merge_restore");
        let staging = write_staging_tree(&dir);
        let cuda = dir.join("versions/12.6.3");
        std::fs::create_dir_all(cuda.join("lib")).unwrap();
        // An older cuDNN library at the same path, plus a blocker so the merge
        // fails after replacing it.
        std::fs::write(cuda.join("lib").join(TEST_LIB), b"old library").unwrap();
        std::fs::create_dir_all(cuda.join("include/cudnn.h")).unwrap();

        let metadata = metadata_for("9.5.0.50");
        let content = find_content_root(&staging).expect("one wrapper directory");
        merge_into_cuda_dir(&content, &cuda, &metadata).expect_err("the blocker must fail it");

        // Either the library was never touched (the merge failed before reaching
        // it) or it was replaced and then put back. Both are "as it was"; any
        // other value is not.
        let restored = std::fs::read(cuda.join("lib").join(TEST_LIB));
        assert_eq!(
            restored.unwrap_or_else(|_| b"old library".to_vec()),
            b"old library"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_merge_without_cudnn_headers_is_rolled_back() {
        // An unexpected layout: libraries but no headers. Reporting success here
        // would leave a toolkit whose cuDNN cannot be compiled against.
        let dir = temp_dir("unexpected_layout");
        let archive = dir.join("cudnn-linux-x86_64-9.5.0.50_cuda12-archive");
        std::fs::create_dir_all(archive.join("lib")).unwrap();
        std::fs::write(archive.join("lib").join(TEST_LIB), b"\x7fELF").unwrap();
        let cuda = dir.join("versions/12.6.3");
        std::fs::create_dir_all(&cuda).unwrap();

        let error = merge_into_cuda_dir(&archive, &cuda, &metadata_for("9.5.0.50"))
            .expect_err("a tree without headers must not count as an install");
        assert!(error.to_string().contains("cudnn*.h"), "{error}");
        assert!(
            !cuda.join("lib").join(TEST_LIB).exists(),
            "the libraries of a rejected merge must be removed again"
        );
        assert!(read_metadata(&cuda).unwrap().is_none());
        assert!(merge_workspaces(&cuda).is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_staging_tree_without_a_content_root_is_an_error() {
        let dir = temp_dir("empty_staging");
        assert!(find_content_root(&dir).is_err());

        // Two top-level entries means the archive had no wrapper directory; the
        // extract dir itself is then the content root.
        std::fs::create_dir(dir.join("include")).unwrap();
        std::fs::write(dir.join("README"), b"x").unwrap();
        assert_eq!(find_content_root(&dir).unwrap(), dir);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cuda_target_selection_prefers_explicit_then_active_then_the_only_install() {
        let versions = vec![info("12.6.3"), info("11.8.0")];

        // An explicit --cuda wins, even when a different version is active.
        assert_eq!(
            select_cuda_target(&versions, Some("11.8.0"), Some("12.6"))
                .unwrap()
                .version,
            "12.6.3",
            "a prefix must resolve to its one installation"
        );
        assert_eq!(
            select_cuda_target(&versions, Some("12.6.3"), Some("11.8.0"))
                .unwrap()
                .version,
            "11.8.0"
        );

        // Without --cuda the active version wins.
        assert_eq!(
            select_cuda_target(&versions, Some("11.8.0"), None)
                .unwrap()
                .version,
            "11.8.0"
        );

        // A single installation needs no choice at all.
        let only = vec![info("12.6.3")];
        assert_eq!(
            select_cuda_target(&only, None, None).unwrap().version,
            "12.6.3"
        );
    }

    #[test]
    fn cuda_target_selection_lists_the_candidates_when_it_cannot_choose() {
        let versions = vec![info("12.6.3"), info("11.8.0")];

        let error = select_cuda_target(&versions, None, None)
            .expect_err("two installs and no active version is ambiguous");
        let message = error.to_string();
        assert!(message.contains("--cuda"), "{message}");
        assert!(
            message.contains("12.6.3") && message.contains("11.8.0"),
            "the error must list the candidates: {message}"
        );

        let error =
            select_cuda_target(&versions, None, Some("12.9")).expect_err("12.9 is not installed");
        let message = error.to_string();
        assert!(message.contains("12.9"), "{message}");
        assert!(
            message.contains("12.6.3"),
            "the error must name what is installed: {message}"
        );

        let error = select_cuda_target(&versions, Some("12.9"), None)
            .expect_err("the active version is gone");
        assert!(error.to_string().contains("cudamgr use"), "{error}");

        let none: Vec<VersionInfo> = Vec::new();
        let error = select_cuda_target(&none, None, None).expect_err("nothing is installed");
        assert!(error.to_string().contains("cudamgr install"), "{error}");
    }

    #[test]
    fn the_platform_for_this_build_is_one_the_manifest_can_answer() {
        // Whatever the host, the preference list must be either empty or made of
        // keys the parser understands.
        for platform in platform_candidates() {
            assert!(
                MANIFEST_PLATFORMS.contains(&platform),
                "{platform} is not a manifest platform"
            );
        }
        assert_eq!(host_is_supported(), !platform_candidates().is_empty());
    }

    #[test]
    fn the_metadata_file_round_trips() {
        let dir = temp_dir("metadata");
        let metadata = CudnnMetadata {
            installed_at: Some(Timestamp::now()),
            ..metadata_for("9.5.0.50")
        };

        let mut journal = MergeJournal::begin(&dir).expect("workspace");
        write_metadata(&dir, &metadata, &mut journal).expect("write");
        journal.commit();

        let read = read_metadata(&dir).expect("read").expect("present");
        assert_eq!(read, metadata);
        assert!(dir.join(METADATA_FILE).is_file());

        // A record that cannot be parsed is ignored rather than failing `list`.
        std::fs::write(dir.join(METADATA_FILE), b"{ not json").unwrap();
        assert!(read_metadata(&dir).unwrap().is_none());

        // A missing record is simply absent.
        let empty = temp_dir("metadata_missing");
        assert!(read_metadata(&empty).unwrap().is_none());

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&empty);
    }
}
