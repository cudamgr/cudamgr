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
use std::path::{Component, Path, PathBuf};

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
            // Filled in by the merge, which is the only place that knows what was
            // actually written. A plan can be printed with `--dry-run`, where nothing is.
            files: Vec::new(),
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
    /// Every path the merge wrote, relative to the CUDA directory, so a removal can
    /// delete exactly those and nothing else.
    ///
    /// cuDNN lands in both `include/` and `lib/`, which the toolkit also owns, so
    /// matching `libcudnn*` by pattern is the thing this list exists to avoid. Empty in
    /// a record written before 0.13.0, and a removal refuses those rather than guess.
    #[serde(default)]
    pub files: Vec<String>,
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

/// Where the cuDNN manifest for one version is cached, if there is a cache directory.
///
/// Same directory and same reason as the CUDA manifests beside it: the manifest is the map to
/// the bytes, so a machine that read it once can read it again with no network. The `cudnn_`
/// prefix keeps the two apart, because CUDA and cuDNN numbers look alike (`9.17.1` is a cuDNN
/// release) and a shared name would let one release answer for the other.
pub fn manifest_cache_path(version: &str) -> Option<std::path::PathBuf> {
    let config = crate::config::CudaMgrConfig::load().ok()?;
    Some(
        config
            .cache_dir
            .join("manifests")
            .join(format!("cudnn_redistrib_{version}.json")),
    )
}

/// Announce the cuDNN fallback once per process, since resolution walks candidate versions.
static OFFLINE_NOTICE: std::sync::Once = std::sync::Once::new();

/// Fetch `redistrib_<version>.json` for cuDNN, with the cached copy as a fallback.
///
/// The CUDA fetcher in [`super::redist`] is bound to the CUDA base URL, so this is the cuDNN
/// equivalent: one small JSON GET, never an artifact download. It had no fallback, so a 700 MB
/// add-on failed with "Fetch cuDNN manifest" on a flaky network even though the same manifest
/// had been read minutes before, and `cudnn install --dry-run` could not be run at all offline.
/// A stale copy is safe to use for the reason the CUDA one is: it names artifacts by URL and
/// digest, so it either matches the published bytes or fails verification.
pub async fn get_cudnn_manifest(
    version: &str,
    client: &reqwest::Client,
) -> CudaMgrResult<serde_json::Value> {
    let url = format!(
        "{}redistrib_{}.json",
        super::mirror::cudnn_redist_index()?,
        version
    );

    // Every step produces an error rather than returning one, so the fallback below is always
    // reachable. The CUDA fetcher learned this the hard way; see `super::redist`.
    let fetched: Result<String, InstallError> = async {
        let response =
            client.get(&url).send().await.map_err(|e| {
                InstallError::Download(format!("Fetch cuDNN manifest {}: {}", url, e))
            })?;
        let response = response.error_for_status().map_err(|e| {
            InstallError::Download(format!("cuDNN manifest request failed for {}: {}", url, e))
        })?;
        response
            .text()
            .await
            .map_err(|e| InstallError::Download(format!("Read cuDNN manifest {}: {}", url, e)))
    }
    .await;

    let body = match fetched {
        Ok(body) => {
            // Best effort: a read-only cache must not fail an install that has the manifest.
            if let Some(path) = manifest_cache_path(version) {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = crate::fsutil::write_atomic(&path, &body);
            }
            body
        }
        Err(error) => match manifest_cache_path(version)
            .and_then(|path| std::fs::read_to_string(&path).ok())
        {
            Some(cached) => {
                OFFLINE_NOTICE.call_once(|| {
                    eprintln!(
                        "  NVIDIA's index is unreachable; using the cached cuDNN manifest for \
                         {version}. Artifacts still have to match their published digests."
                    );
                });
                tracing::debug!("cuDNN manifest fallback: {error}");
                cached
            }
            None => return Err(error.into()),
        },
    };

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
    let mut progress = crate::install::progress::Progress::new(format!("[1/1] {file_name}"));
    let downloaded = downloader
        .download_with_progress(
            &url,
            &archive,
            Some(&plan.artifact.sha256),
            Some(plan.artifact.size),
            |done, total| progress.tick(done, total),
        )
        .await;
    progress.finish();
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

    // Read before the merge overwrites the record: this is the only description of what
    // the version being replaced put on disk.
    let previous = read_metadata(&plan.cuda_dir)?;

    let metadata = plan.metadata();
    merge_into_cuda_dir(&content_root, &plan.cuda_dir, &metadata)?;
    let record = read_metadata(&plan.cuda_dir)?.unwrap_or(metadata);

    // After a successful merge, every file the previous record named and this merge did
    // not write belongs to the version just replaced. Left alone they are up to a
    // gigabyte of libraries nothing links to, which is exactly the state 0.12.2 could
    // reach, because it had no list to compare against.
    if let Some(previous) = &previous {
        let pruned = prune_replaced_files(&plan.cuda_dir, previous, &record.files);
        if pruned.removed > 0 {
            eprintln!(
                "  Removed {} files from the cuDNN {} it replaced, {} freed",
                pruned.removed,
                previous.cudnn_version,
                super::downloader::format_bytes(pruned.bytes)
            );
        }
        if !pruned.failed.is_empty() {
            tracing::warn!(
                "replacing cuDNN {} left {} files that could not be deleted: {:?}",
                previous.cudnn_version,
                pruned.failed.len(),
                pruned.failed
            );
        }
        if previous.files.is_empty() && pruned.removed == 0 {
            tracing::warn!(
                "the record for cuDNN {} listed no file names, so files from an older \
                 install in the same toolkit could not be identified and may still be \
                 there",
                previous.cudnn_version
            );
        }
    }

    tracing::info!(
        "cuDNN {} ({}) merged into CUDA {} at {}",
        record.cudnn_version,
        record.variant,
        plan.cuda_version,
        plan.cuda_dir.display()
    );
    Ok(record)
}

/// Files a replacement swept up.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pruned {
    /// How many files were deleted.
    pub removed: usize,
    /// Bytes those files occupied.
    pub bytes: u64,
    /// Files that was tried and could not be deleted, with the reason.
    pub failed: Vec<String>,
}

/// Delete the previous version's files that the new merge did not overwrite.
///
/// Call this only after the new merge committed. Until then the journal can restore the
/// old version, and deleting its files would make that rollback a lie.
///
/// A failure here never fails the install: the toolkit is complete and usable, and the
/// only cost is disk held by a version no longer installed. The caller warns instead.
pub fn prune_replaced_files(cuda_dir: &Path, previous: &CudnnMetadata, keep: &[String]) -> Pruned {
    let mut pruned = Pruned::default();
    let kept: std::collections::BTreeSet<&str> = keep.iter().map(String::as_str).collect();

    for name in &previous.files {
        if kept.contains(name.as_str()) || !is_contained_relative(name) {
            continue;
        }
        let path = cuda_dir.join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() || meta.file_type().is_symlink() => {
                let size = meta.len();
                match std::fs::remove_file(&path) {
                    Ok(()) => {
                        pruned.removed += 1;
                        pruned.bytes += size;
                    }
                    Err(error) => pruned.failed.push(format!("{}: {}", path.display(), error)),
                }
            }
            // Already gone is not a failure: the user may have deleted it by hand.
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => pruned.failed.push(format!("{}: {}", path.display(), error)),
        }
    }

    pruned
}

/// What a removal would delete, computed before anything is touched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovalPlan {
    /// Absolute paths that exist and will be deleted.
    pub files: Vec<PathBuf>,
    /// Recorded paths that are already gone. A file a user deleted by hand is not an
    /// error: the record still describes what this tool wrote.
    pub missing: Vec<String>,
    /// Total size of [`Self::files`].
    pub bytes: u64,
    /// Version the record names.
    pub cudnn_version: String,
    /// The toolkit the files live in.
    pub cuda_dir: PathBuf,
}

/// True when `name` is a relative path with no way out of the tree.
///
/// The record is a file on disk, so it is input rather than gospel. The merge only ever
/// writes paths inside the toolkit, so anything with a root, a `..`, or a nul byte is a
/// corrupted or edited record, and deleting by it could reach outside the install.
fn is_contained_relative(name: &str) -> bool {
    if name.is_empty() || name.contains('\0') {
        return false;
    }
    let path = Path::new(name);
    path.is_relative()
        && path
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
}

/// Work out which files a removal would delete, without deleting anything.
pub fn plan_removal(cuda_dir: &Path, metadata: &CudnnMetadata) -> CudaMgrResult<RemovalPlan> {
    if metadata.files.is_empty() {
        return Err(CudaMgrError::Install(InstallError::Validation(format!(
            "The record beside {} lists no file names, so there is nothing safe to delete: it was written before 0.13.0. Reinstall cuDNN with this version, then remove it, or delete the cuDNN files in {}/lib and {}/include by hand. This tool will not match a pattern against a directory it shares with the CUDA toolkit.",
            cuda_dir.display(),
            cuda_dir.display(),
            cuda_dir.display(),
        ))));
    }

    let mut files = Vec::new();
    let mut missing = Vec::new();
    let mut bytes = 0u64;

    for name in &metadata.files {
        if !is_contained_relative(name) {
            return Err(CudaMgrError::Install(InstallError::Validation(format!(
                "The cuDNN record lists '{}', which is not a path inside the toolkit. Refusing to delete anything from it.",
                name
            ))));
        }
        let path = cuda_dir.join(name);
        // `symlink_metadata`, not `metadata`: the merge writes `libcudnn.so` as a symlink
        // to `libcudnn.so.9`, and following it would measure and then delete the target,
        // leaving the link behind.
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() || meta.file_type().is_symlink() => {
                bytes += meta.len();
                files.push(path);
            }
            Ok(_) => missing.push(name.clone()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                missing.push(name.clone())
            }
            Err(error) => {
                return Err(CudaMgrError::Install(InstallError::Validation(format!(
                    "Cannot read {}: {}",
                    path.display(),
                    error
                ))))
            }
        }
    }

    Ok(RemovalPlan {
        files,
        missing,
        bytes,
        cudnn_version: metadata.cudnn_version.clone(),
        cuda_dir: cuda_dir.to_path_buf(),
    })
}

/// What a completed removal did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removal {
    pub cudnn_version: String,
    pub removed: usize,
    pub missing: usize,
    pub bytes: u64,
}

/// Delete exactly the files the record names, then the record itself.
///
/// The record goes last for the same reason it is written last: if a deletion fails
/// partway, the record still describes the install, so a second `remove` finishes the job
/// instead of leaving orphaned files nobody can account for.
pub fn remove(cuda_dir: &Path) -> CudaMgrResult<Option<Removal>> {
    let Some(metadata) = read_metadata(cuda_dir)? else {
        return Ok(None);
    };
    let plan = plan_removal(cuda_dir, &metadata)?;

    for path in &plan.files {
        std::fs::remove_file(path).map_err(|e| {
            CudaMgrError::Install(InstallError::Installation(format!(
                "Delete {}: {}",
                path.display(),
                e
            )))
        })?;
    }

    let record = cuda_dir.join(METADATA_FILE);
    match std::fs::remove_file(&record) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(CudaMgrError::Install(InstallError::Installation(format!(
                "Delete {}: {}",
                record.display(),
                error
            ))))
        }
    }

    Ok(Some(Removal {
        cudnn_version: plan.cudnn_version,
        removed: plan.files.len(),
        missing: plan.missing.len(),
        bytes: plan.bytes,
    }))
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
        // The journal is the only record of what this merge touched, and the removal
        // that may come later depends on it being written down now. The metadata file
        // itself is excluded: it is not part of the install, it describes it.
        let mut record = metadata.clone();
        record.files = journal.written_relative(cuda_dir, METADATA_FILE);
        write_metadata(cuda_dir, &record, &mut journal)?;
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
    /// Paths this merge wrote, relative to `cuda_dir`, excluding `skip`.
    ///
    /// A replaced file counts as written: the toolkit holds this merge's copy now, so a
    /// removal that skipped it would leave cuDNN behind under a name the record named.
    /// Sorted so the record is stable and a diff of two records is readable.
    fn written_relative(&self, cuda_dir: &Path, skip: &str) -> Vec<String> {
        self.created
            .iter()
            .chain(self.replaced.iter().map(|(dest, _)| dest))
            .filter_map(|path| path.strip_prefix(cuda_dir).ok())
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .filter(|path| path != skip)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }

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

    /// Every file and symlink under `root`, relative to it, slash separated.
    ///
    /// The fixture tree differs by platform: the symlink aliases only exist on unix, and
    /// the library has a different name on Windows. Asserting against this set rather than
    /// a literal list keeps one test covering both, instead of a green run on Linux and a
    /// red one on the only runner that has the real import library.
    fn files_in_tree(root: &Path) -> std::collections::BTreeSet<String> {
        let mut out = std::collections::BTreeSet::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.is_dir() {
                    stack.push(path);
                } else if let Ok(relative) = path.strip_prefix(root) {
                    out.insert(relative.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        out
    }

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
            files: Vec::new(),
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
        // The one field the merge adds is the list of what it wrote, which a plan cannot
        // know. Everything else has to come back exactly as it was planned.
        assert_eq!(
            recorded,
            CudnnMetadata {
                files: recorded.files.clone(),
                ..metadata.clone()
            }
        );
        let staged: std::collections::BTreeSet<String> = files_in_tree(&content);
        assert_eq!(
            recorded
                .files
                .iter()
                .cloned()
                .collect::<std::collections::BTreeSet<_>>(),
            staged,
            "the record must name every file the merge wrote, symlinks included"
        );
        assert!(
            !recorded.files.iter().any(|name| name == "include/cuda.h"),
            "a toolkit header the merge never wrote must not be in the record"
        );

        // The licence file is part of the archive and lands at the toolkit root.
        assert!(cuda.join("LICENSE").is_file());

        assert!(
            merge_workspaces(&cuda).is_empty(),
            "a committed merge must not leave a workspace behind: {:?}",
            merge_workspaces(&cuda)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Replacing a version must not leave the old one's libraries behind. 0.12.2 could
    /// reach exactly that state, because its record had no list to compare against.
    #[test]
    fn replacing_a_version_prunes_the_files_it_alone_had() {
        let dir = temp_dir("prune");
        let cuda = dir.join("versions/12.6.3");
        std::fs::create_dir_all(cuda.join("lib")).unwrap();
        std::fs::create_dir_all(cuda.join("include")).unwrap();

        // The previous version wrote three files. One of them has a name the new version
        // also uses, so it is not a leftover; the other two are.
        for name in [
            "lib/libcudnn.so.9.5.0",
            "lib/libcudnn_adv.so.9.5.0",
            "include/cudnn.h",
        ] {
            std::fs::write(cuda.join(name), b"old").unwrap();
        }
        let mut previous = metadata_for("9.5.0.50");
        previous.files = vec![
            "lib/libcudnn.so.9.5.0".to_string(),
            "lib/libcudnn_adv.so.9.5.0".to_string(),
            "include/cudnn.h".to_string(),
        ];
        // The merge that just ran wrote the shared name plus one of its own.
        let keep = vec![
            "include/cudnn.h".to_string(),
            "lib/libcudnn.so.9.17.1".to_string(),
        ];

        let pruned = prune_replaced_files(&cuda, &previous, &keep);
        assert_eq!(pruned.removed, 2, "{pruned:?}");
        assert!(pruned.failed.is_empty(), "{pruned:?}");
        assert_eq!(pruned.bytes, 6, "two files of three bytes each");

        assert!(cuda.join("include/cudnn.h").is_file(), "a kept name stays");
        assert!(
            std::fs::symlink_metadata(cuda.join("lib/libcudnn.so.9.5.0")).is_err(),
            "the replaced version's library must be gone"
        );
        assert!(
            std::fs::symlink_metadata(cuda.join("lib/libcudnn_adv.so.9.5.0")).is_err(),
            "the replaced version's sub-library must be gone"
        );

        // A name outside the toolkit is never deleted, even if a record names it.
        let mut hostile = metadata_for("9.5.0.50");
        hostile.files = vec!["../outside.txt".to_string()];
        std::fs::write(dir.join("outside.txt"), b"keep").unwrap();
        let pruned = prune_replaced_files(&cuda, &hostile, &[]);
        assert_eq!(pruned.removed, 0);
        assert!(
            dir.join("outside.txt").is_file(),
            "must not reach the parent"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The pair that makes removal safe: the record names every file the merge wrote,
    /// and deleting those leaves the toolkit's own files exactly as they were.
    #[test]
    fn a_removal_deletes_the_recorded_files_and_nothing_else() {
        let dir = temp_dir("remove");
        let staging = write_staging_tree(&dir);
        let cuda = dir.join("versions/12.6.3");
        std::fs::create_dir_all(cuda.join("include")).unwrap();
        std::fs::create_dir_all(cuda.join("lib")).unwrap();
        std::fs::write(cuda.join("include/cuda.h"), b"/* cuda */").unwrap();
        std::fs::write(cuda.join("lib/libcudart.so"), b"not cudnn").unwrap();

        let metadata = metadata_for("9.5.0.50");
        let content = find_content_root(&staging).expect("one wrapper directory");
        merge_into_cuda_dir(&content, &cuda, &metadata).expect("merge");

        let recorded = read_metadata(&cuda).unwrap().expect("record");
        let expected = recorded.files.clone();
        let plan = plan_removal(&cuda, &recorded).expect("plan");
        assert_eq!(
            plan.files.len(),
            expected.len(),
            "every recorded file exists here: {:?}",
            plan.files
        );
        assert!(plan.missing.is_empty(), "nothing has been deleted yet");
        assert_eq!(plan.cudnn_version, "9.5.0.50");

        let removal = remove(&cuda).expect("remove").expect("something to remove");
        assert_eq!(removal.removed, expected.len());
        assert_eq!(removal.cudnn_version, "9.5.0.50");

        for gone in &expected {
            assert!(
                std::fs::symlink_metadata(cuda.join(gone)).is_err(),
                "{gone} must be gone"
            );
        }
        // The two files the merge never wrote are the whole point of recording names.
        assert_eq!(
            std::fs::read_to_string(cuda.join("include/cuda.h")).unwrap(),
            "/* cuda */",
            "a toolkit header must survive"
        );
        assert_eq!(
            std::fs::read(cuda.join("lib/libcudart.so")).unwrap(),
            b"not cudnn",
            "a toolkit library must survive"
        );
        assert!(
            read_metadata(&cuda).unwrap().is_none(),
            "the record goes last, so nothing is left to remove twice"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A record written before 0.13.0 has no names. Guessing by pattern would delete
    /// toolkit files, so the removal refuses and says why.
    #[test]
    fn a_record_without_file_names_is_refused_rather_than_guessed() {
        let dir = temp_dir("old-record");
        let cuda = dir.join("versions/12.6.3");
        std::fs::create_dir_all(cuda.join("lib")).unwrap();
        std::fs::write(cuda.join("lib/libcudnn.so.9"), TEST_LIB_BYTES).unwrap();

        let mut metadata = metadata_for("9.5.0.50");
        metadata.files.clear();
        std::fs::write(
            cuda.join(METADATA_FILE),
            serde_json::to_string_pretty(&metadata).unwrap(),
        )
        .unwrap();

        let error = plan_removal(&cuda, &metadata).expect_err("no names must mean no removal");
        let message = error.to_string();
        assert!(message.contains("before 0.13.0"), "{message}");
        assert!(message.contains("Reinstall cuDNN"), "{message}");
        assert!(
            cuda.join("lib/libcudnn.so.9").is_file(),
            "refusing must delete nothing"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The record is a file on disk, so it is input. A name that could reach outside the
    /// toolkit is refused before anything is deleted.
    #[test]
    fn a_record_that_points_outside_the_tree_deletes_nothing() {
        let dir = temp_dir("escape");
        let cuda = dir.join("versions/12.6.3");
        std::fs::create_dir_all(cuda.join("lib")).unwrap();
        std::fs::write(dir.join("outside.txt"), b"keep me").unwrap();

        for evil in [
            "../outside.txt",
            "/etc/passwd",
            "lib/../../outside.txt",
            "",
            "lib/\0evil",
        ] {
            let mut metadata = metadata_for("9.5.0.50");
            metadata.files = vec![evil.to_string()];
            let error =
                plan_removal(&cuda, &metadata).expect_err(&format!("{evil:?} must be refused"));
            assert!(
                error.to_string().contains("not a path inside the toolkit"),
                "{evil:?} gave {error}"
            );
        }

        assert!(
            dir.join("outside.txt").is_file(),
            "a refusal must not have deleted the file the record pointed at"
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
            recorded,
            CudnnMetadata {
                files: recorded.files.clone(),
                ..second.clone()
            },
            "the metadata must describe the last merge, not the first"
        );
        assert_eq!(
            recorded
                .files
                .iter()
                .cloned()
                .collect::<std::collections::BTreeSet<_>>(),
            files_in_tree(&cuda)
                .into_iter()
                .filter(|name| name != METADATA_FILE)
                .collect::<std::collections::BTreeSet<_>>(),
            "a repeated merge must name the same paths once, not twice: {:?}",
            recorded.files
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
