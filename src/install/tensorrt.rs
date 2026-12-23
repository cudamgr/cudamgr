//! Install NVIDIA TensorRT's runtime libraries into an existing CUDA version.
//!
//! TensorRT does **not** publish a redistributable manifest. Every
//! `compute/tensorrt/redistrib_<version>.json` returned `404` on 2026-12-20, and
//! the product directory itself does not exist (see `docs/kb/tensorrt.md`, which
//! records the probe). So [`super::redist`] and the cuDNN plan cannot be reused.
//!
//! Three sources exist, and only one works without root and without an account:
//!
//! | Source | Root | Account | Contents |
//! | --- | --- | --- | --- |
//! | pip wheels at `pypi.nvidia.com` | no | no | runtime libraries only |
//! | `.tar.gz` from the download portal | no | **yes** | full SDK, headers, `trtexec` |
//! | NGC container | no | no | full SDK, needs a container runtime |
//!
//! This module installs from the first. That means it can put
//! `libnvinfer.so.11` next to the CUDA libraries, and it cannot provide
//! `NvInfer.h`, `trtexec` or the C++ headers, because those are not in the wheel.
//! The command says so in its own output rather than leaving it to be found by a
//! compiler error.
//!
//! ## Why the pip index rather than a manifest
//!
//! The index is a PEP 503 page: one `<a href>` per file, each with a published
//! `#sha256=` fragment. That is enough for the properties this project requires:
//! a published digest before any byte is downloaded, a version that can be listed
//! without guessing, and a URL that resolves without an API token.
//!
//! The variant lives in the *package name*, `tensorrt-cu12-libs`, not in a manifest
//! key, and the same TensorRT version can be published for two CUDA majors (10.13.2
//! exists for both 12 and 13). A missing pair is therefore a normal answer from
//! NVIDIA, and the error names the majors that version was published for instead of
//! claiming the version does not exist.
//!
//! ## Platform tags
//!
//! A wheel name ends in a platform tag: `manylinux_2_28_x86_64`, `manylinux_2_17_x86_64`,
//! `manylinux_2_35_aarch64`, `win_amd64`. Coverage is not uniform across versions, so
//! the tag is resolved per version and never assumed from the newest release.
//!
//! When a version publishes several `manylinux` tags for the host architecture, the
//! **lowest** glibc wins: a wheel built against older glibc loads on a newer host, and
//! the reverse fails at `dlopen`. Since the TensorRT code is the same in both, the
//! portable one is the correct default.
//!
//! ## Where the files go
//!
//! `tensorrt_libs/*.so*` is merged into the toolkit's own `lib/` (`bin/` on
//! Windows), the directory `cudamgr env` already puts on the library path. A
//! second activation mechanism is exactly what this project refuses to add, so
//! there is none.
//!
//! The merge writes `<cuda-dir>/.cudamgr-tensorrt.json` last, after every file is
//! in place. A partial copy leaves no record, so `tensorrt list` never reports an
//! install that did not finish, and the same rule makes a re-run safe.

use super::downloader::{self, PackageDownloader};
use super::extract_archive;
use crate::error::{CudaMgrError, CudaMgrResult, InstallError};
use crate::system::timestamp::Timestamp;
use crate::version::registry::version_key;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// File recording which TensorRT was merged into a CUDA version directory.
///
/// Written last, after the merge, so `tensorrt list` reports what is installed
/// instead of guessing from library names.
pub const METADATA_FILE: &str = ".cudamgr-tensorrt.json";

/// CUDA majors NVIDIA publishes TensorRT wheels for, as of 2026-12-21.
///
/// Used for two things: the package name to fetch, and the majors a "not published
/// for this CUDA" error can name. The list is data, not a policy: a new major shows
/// up in the index before it shows up here, and the error path tolerates a 404.
pub const CUDA_MAJORS: [u32; 3] = [11, 12, 13];

/// Directory inside the wheel that holds the libraries.
const WHEEL_LIB_DIR: &str = "tensorrt_libs";

/// One published wheel, as listed by the pip index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wheel {
    /// File name, e.g. `tensorrt_cu12_libs-11.5.0.63-py3-none-manylinux_2_28_x86_64.whl`.
    pub filename: String,
    /// Version segment of the file name, e.g. `11.5.0.63`.
    pub version: String,
    /// Platform tag, e.g. `manylinux_2_28_x86_64`.
    pub platform_tag: String,
    /// Published digest, from the `#sha256=` fragment. Never guessed.
    pub sha256: String,
    /// Absolute URL of the file.
    pub url: String,
}

impl Wheel {
    /// Size in bytes when it is known, formatted for a human. `<unknown>` otherwise.
    pub fn size_label(&self, size: Option<u64>) -> String {
        match size {
            Some(bytes) => downloader::format_bytes(bytes),
            None => String::from("<unknown>"),
        }
    }
}

/// The platform this binary can install for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostPlatform {
    /// Linux on x86_64, any `manylinux` tag.
    LinuxX86_64,
    /// Linux on aarch64, any `manylinux` tag.
    LinuxAarch64,
    /// Windows on x86_64, the `win_amd64` tag.
    WindowsX86_64,
    /// Anything else. NVIDIA publishes no wheel, and a clear error beats a guess.
    Unsupported,
}

impl HostPlatform {
    /// The platform this binary was built for.
    pub fn detect() -> Self {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("linux", "x86_64") => Self::LinuxX86_64,
            ("linux", "aarch64") => Self::LinuxAarch64,
            ("windows", "x86_64") => Self::WindowsX86_64,
            _ => Self::Unsupported,
        }
    }

    /// The architecture token a manylinux tag ends in, when there is one.
    fn manylinux_arch(self) -> Option<&'static str> {
        match self {
            Self::LinuxX86_64 => Some("x86_64"),
            Self::LinuxAarch64 => Some("aarch64"),
            _ => None,
        }
    }

    /// The exact tag a non-manylinux platform requires.
    fn fixed_tag(self) -> Option<&'static str> {
        match self {
            Self::WindowsX86_64 => Some("win_amd64"),
            _ => None,
        }
    }
}

/// Split `manylinux_2_28_x86_64` into its glibc floor and architecture.
///
/// Returns `None` for every other family, which is what makes a Windows tag and an
/// unrecognised tag fall out of the manylinux comparison instead of being ranked
/// as if they were comparable.
fn parse_manylinux_tag(tag: &str) -> Option<((u32, u32), &str)> {
    let rest = tag.strip_prefix("manylinux_")?;
    let (major, rest) = rest.split_once('_')?;
    let (minor, arch) = rest.split_once('_')?;
    Some(((major.parse().ok()?, minor.parse().ok()?), arch))
}

/// True when this build can load a wheel with `tag`.
pub fn tag_matches_host(tag: &str, host: HostPlatform) -> bool {
    if let Some(fixed) = host.fixed_tag() {
        return tag == fixed;
    }
    let Some(arch) = host.manylinux_arch() else {
        return false;
    };
    matches!(parse_manylinux_tag(tag), Some((_, tag_arch)) if tag_arch == arch)
}

/// Pick the wheel to download from the candidates for one version.
///
/// Preference: the host's architecture, then the lowest glibc floor, because a wheel
/// built against older glibc loads on a newer host and the reverse does not. Ties are
/// broken by file name so the choice is deterministic and a re-run fetches the same
/// bytes.
pub fn select_wheel(candidates: &[Wheel], host: HostPlatform) -> CudaMgrResult<&Wheel> {
    let mut usable: Vec<&Wheel> = candidates
        .iter()
        .filter(|wheel| tag_matches_host(&wheel.platform_tag, host))
        .collect();

    if usable.is_empty() {
        let mut published: Vec<&str> = candidates
            .iter()
            .map(|wheel| wheel.platform_tag.as_str())
            .collect();
        published.sort_unstable();
        published.dedup();
        let described = if published.is_empty() {
            String::from("none")
        } else {
            published.join(", ")
        };
        return Err(CudaMgrError::Install(InstallError::Validation(format!(
            "No TensorRT wheel for this machine. Published platform tags for this version: {}. Run `cudamgr tensorrt list` to see the versions that do have one.",
            described
        ))));
    }

    usable.sort_by(|left, right| {
        let left_glibc = parse_manylinux_tag(&left.platform_tag).map(|(floor, _)| floor);
        let right_glibc = parse_manylinux_tag(&right.platform_tag).map(|(floor, _)| floor);
        left_glibc
            .cmp(&right_glibc)
            .then_with(|| left.filename.cmp(&right.filename))
    });

    Ok(usable[0])
}

/// Package name for a CUDA major, as it appears in the wheel file name.
fn package_name(cuda_major: u32) -> String {
    format!("tensorrt_cu{}_libs", cuda_major)
}

/// Index URL for a CUDA major, honouring `CUDAMGR_PYPI_MIRROR`.
pub fn index_url(cuda_major: u32) -> CudaMgrResult<String> {
    super::mirror::tensorrt_index(cuda_major)
}

/// Parse a PEP 503 index page into wheels.
///
/// The page is HTML written by a server, not by a person, so parsing is line and
/// fragment based instead of a full HTML parser: every artifact is an `<a href>`
/// whose target is a file name, optionally followed by `#sha256=<hex>`. Anything
/// that does not match the package name, the `.whl` suffix and the digest fragment
/// is skipped, because a link that cannot be verified must not become a download.
pub fn parse_index(html: &str, base_url: &str, expected_name: &str) -> Vec<Wheel> {
    let base = if base_url.ends_with('/') {
        base_url.to_string()
    } else {
        format!("{}/", base_url)
    };

    let mut wheels = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("href=\"") {
        rest = &rest[start + 6..];
        let Some(end) = rest.find('"') else {
            break;
        };
        let href = &rest[..end];
        rest = &rest[end..];

        let Some((file, fragment)) = href.split_once('#') else {
            continue;
        };
        let Some(sha256) = fragment.strip_prefix("sha256=") else {
            continue;
        };
        if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let Some(stem) = file.strip_suffix(".whl") else {
            continue;
        };

        // name-version-python-abi-platform, and a platform tag may not contain `-`.
        let parts: Vec<&str> = stem.split('-').collect();
        if parts.len() < 5 {
            continue;
        }
        if parts[0] != expected_name {
            continue;
        }

        wheels.push(Wheel {
            filename: file.to_string(),
            version: parts[1].to_string(),
            platform_tag: parts[parts.len() - 1].to_string(),
            sha256: sha256.to_ascii_lowercase(),
            url: format!("{}{}", base, file),
        });
    }

    // Newest first: every caller wants the newest, and a stable order makes the
    // resolution tests readable.
    wheels.sort_by(|left, right| {
        version_key(&right.version)
            .cmp(&version_key(&left.version))
            .then_with(|| right.version.cmp(&left.version))
            .then_with(|| left.filename.cmp(&right.filename))
    });
    wheels
}

/// Resolve a requested version against what the index publishes.
///
/// Total by construction: `None` means the newest published, an exact match wins,
/// and a shorter request (`11.5`) selects the newest published patch in that line,
/// the same rule `install 12.6` uses for CUDA itself.
pub fn resolve_version(requested: Option<&str>, available: &[String]) -> CudaMgrResult<String> {
    let newest = available.first().cloned().ok_or_else(|| {
        CudaMgrError::Install(InstallError::Download(String::from(
            "The TensorRT index listed no files for this CUDA major.",
        )))
    })?;

    let Some(requested) = requested else {
        return Ok(newest);
    };
    let requested = requested.trim();
    if requested.is_empty() {
        return Ok(newest);
    }

    if let Some(exact) = available.iter().find(|version| *version == requested) {
        return Ok(exact.clone());
    }

    let prefix = format!("{}.", requested);
    if let Some(line) = available
        .iter()
        .find(|version| version.starts_with(&prefix))
    {
        return Ok(line.clone());
    }

    Err(CudaMgrError::Install(InstallError::Download(format!(
        "TensorRT {} is not published for this CUDA major. Published versions start at {} and end at {}.",
        requested, newest, available.last().map(String::as_str).unwrap_or(&newest)
    ))))
}

/// Everything one install needs, resolved before any byte is downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TensorrtPlan {
    /// TensorRT version, e.g. `11.5.0.63`.
    pub version: String,
    /// The wheel chosen for this host.
    pub wheel: Wheel,
    /// CUDA major the package was built for, e.g. `12`.
    pub cuda_major: u32,
    /// CUDA version the libraries will be merged into, e.g. `12.6.3`.
    pub cuda_version: String,
    /// Toolkit directory that receives `lib/`.
    pub cuda_dir: PathBuf,
    /// Size from `Content-Length` when the index did not publish one.
    pub download_bytes: Option<u64>,
}

impl TensorrtPlan {
    /// The record written next to the toolkit after a successful merge.
    pub fn metadata(&self, file_names: &[String]) -> TensorrtMetadata {
        TensorrtMetadata {
            tensorrt_version: self.version.clone(),
            cuda_version: self.cuda_version.clone(),
            platform_tag: self.wheel.platform_tag.clone(),
            sha256: self.wheel.sha256.clone(),
            wheel: self.wheel.filename.clone(),
            files: file_names.len(),
            file_names: file_names.to_vec(),
            installed_at: Some(Timestamp::now()),
        }
    }

    /// Directory the libraries are copied into: `bin` on Windows, `lib` elsewhere.
    pub fn library_dir(&self) -> PathBuf {
        if self.wheel.platform_tag == "win_amd64" {
            self.cuda_dir.join("bin")
        } else {
            self.cuda_dir.join("lib")
        }
    }
}

/// Record of a finished merge, written last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TensorrtMetadata {
    /// TensorRT version the wheel carried.
    pub tensorrt_version: String,
    /// CUDA version directory the libraries were merged into.
    pub cuda_version: String,
    /// Platform tag of the wheel that was used.
    pub platform_tag: String,
    /// Digest the wheel was verified against.
    pub sha256: String,
    /// Wheel file name, so a record can be traced to one artifact.
    pub wheel: String,
    /// How many library files were copied.
    pub files: usize,
    /// The names that were copied, relative to the library directory.
    ///
    /// Added in 0.11.0 together with `tensorrt remove`: deleting a library directory's
    /// contents by pattern would take a second TensorRT drop or a user's own file with
    /// it, and guessing from the wheel is not possible once the wheel is gone. An older
    /// record has no names, which is why removal refuses rather than guesses.
    #[serde(default)]
    pub file_names: Vec<String>,
    /// When the merge happened. `None` in a record written without a clock.
    #[serde(default)]
    pub installed_at: Option<Timestamp>,
}

/// Where the TensorRT index for one CUDA major is cached, if there is a cache directory.
///
/// Same reason as the CUDA and cuDNN manifests: the index is the map to the files, it is small,
/// and a machine that read it once should be able to read it again with no network. One file per
/// major, because the page is per major and a merged file would answer 11 from 12's list.
pub fn index_cache_path(cuda_major: u32) -> Option<std::path::PathBuf> {
    let config = crate::config::CudaMgrConfig::load().ok()?;
    Some(
        config
            .cache_dir
            .join(format!("{}.index.html", package_name(cuda_major))),
    )
}

/// Where the wheel sizes learned from `HEAD` are remembered, if there is a cache directory.
///
/// The index publishes a digest but no size, so the plan has always asked the server with a
/// `HEAD` request. Offline that request fails and the plan carried `None`, which meant the
/// preview could not answer "does it fit" and the space check never ran at all. The number is a
/// fact about a file that does not change once published, so remembering it is enough.
pub fn sizes_cache_path(cuda_major: u32) -> Option<std::path::PathBuf> {
    let config = crate::config::CudaMgrConfig::load().ok()?;
    Some(
        config
            .cache_dir
            .join(format!("{}.sizes.json", package_name(cuda_major))),
    )
}

/// The size last reported for one wheel, if it was ever learned.
pub fn remembered_size(cuda_major: u32, filename: &str) -> Option<u64> {
    let path = sizes_cache_path(cuda_major)?;
    let body = std::fs::read_to_string(path).ok()?;
    let sizes: serde_json::Value = serde_json::from_str(&body).ok()?;
    sizes.get(filename).and_then(|value| value.as_u64())
}

/// Remember one wheel's size, best effort.
///
/// A read-modify-write, because one page can list many wheels and a later plan should not lose
/// the numbers an earlier one learned. A cache that cannot be written must not fail a plan that
/// already has the number in hand.
fn remember_size(cuda_major: u32, filename: &str, bytes: u64) {
    let Some(path) = sizes_cache_path(cuda_major) else {
        return;
    };
    let mut sizes: serde_json::Map<String, serde_json::Value> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|body| serde_json::from_str(&body).ok())
        .unwrap_or_default();
    sizes.insert(filename.to_string(), serde_json::Value::from(bytes));
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(body) = serde_json::to_string(&serde_json::Value::Object(sizes)) {
        let _ = crate::fsutil::write_atomic(&path, &body);
    }
}

/// Announce the TensorRT fallback once per process.
static OFFLINE_NOTICE: std::sync::Once = std::sync::Once::new();

/// Fetch and parse the index for one CUDA major, with the cached page as a fallback.
///
/// A 404 here is a normal answer for a major NVIDIA does not build for, so it is reported as
/// "no packages" rather than as a network failure, and a 404 does not consult the cache: the
/// published answer is the current one. Every other failure falls back to the page on disk,
/// which is what makes `tensorrt install --dry-run` runnable offline.
pub async fn fetch_index(client: &reqwest::Client, cuda_major: u32) -> CudaMgrResult<Vec<Wheel>> {
    let url = index_url(cuda_major)?;

    // Every step produces an error rather than returning one, so the fallback is always
    // reachable. The CUDA fetcher learned this the hard way; see `super::redist`.
    let fetched: Result<String, InstallError> = async {
        let response =
            client.get(&url).send().await.map_err(|e| {
                InstallError::Download(format!("Fetch TensorRT index {}: {}", url, e))
            })?;

        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(String::new());
        }
        let response = response
            .error_for_status()
            .map_err(|e| InstallError::Download(format!("Fetch TensorRT index {}: {}", url, e)))?;

        response
            .text()
            .await
            .map_err(|e| InstallError::Download(format!("Read TensorRT index {}: {}", url, e)))
    }
    .await;

    let body = match fetched {
        Ok(body) => {
            // A 404 answers "no packages" and is not cached: the empty page would outlive the
            // release that a later major publishes.
            if !body.is_empty() {
                // Best effort: a read-only cache must not fail a merge that has the index.
                if let Some(path) = index_cache_path(cuda_major) {
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = crate::fsutil::write_atomic(&path, &body);
                }
            }
            body
        }
        Err(error) => match index_cache_path(cuda_major)
            .and_then(|path| std::fs::read_to_string(&path).ok())
        {
            Some(cached) => {
                OFFLINE_NOTICE.call_once(|| {
                    eprintln!(
                        "  PyPI is unreachable; using the cached TensorRT index for CUDA \
                         {cuda_major}. Wheels still have to match their published digests."
                    );
                });
                tracing::debug!("TensorRT index fallback: {error}");
                cached
            }
            None => return Err(CudaMgrError::Install(error)),
        },
    };

    Ok(parse_index(&body, &url, &package_name(cuda_major)))
}

/// CUDA majors that publish `version`, checked only when a request failed.
///
/// A user who typed a version that exists for another CUDA major should be told
/// that, not told the version does not exist. Best effort: an index that cannot be
/// fetched is skipped rather than turning the first error into a second one.
async fn majors_publishing(client: &reqwest::Client, cuda_major: u32, version: &str) -> Vec<u32> {
    let prefix = format!("{}.", version);
    let mut found = Vec::new();
    for major in CUDA_MAJORS {
        if major == cuda_major {
            continue;
        }
        let Ok(wheels) = fetch_index(client, major).await else {
            continue;
        };
        if wheels
            .iter()
            .any(|wheel| wheel.version == version || wheel.version.starts_with(&prefix))
        {
            found.push(major);
        }
    }
    found
}

/// Resolve a plan: which wheel, for which toolkit, and how big.
pub async fn create_plan(
    client: &reqwest::Client,
    requested: Option<&str>,
    cuda_version: &str,
    cuda_dir: &Path,
) -> CudaMgrResult<TensorrtPlan> {
    let cuda_major = cuda_major_of(cuda_version)?;

    let wheels = fetch_index(client, cuda_major).await?;
    if wheels.is_empty() {
        return Err(CudaMgrError::Install(InstallError::Download(format!(
            "NVIDIA publishes no TensorRT wheels for CUDA {} (looked at {}).",
            cuda_major,
            index_url(cuda_major)?
        ))));
    }

    let versions: Vec<String> = {
        let mut seen: Vec<String> = wheels.iter().map(|wheel| wheel.version.clone()).collect();
        seen.dedup();
        seen
    };

    let version = match resolve_version(requested, &versions) {
        Ok(version) => version,
        Err(error) => {
            // Only pay for the extra requests when the answer is "not here", and
            // only when the user actually named a version.
            if let Some(requested) = requested {
                let elsewhere = majors_publishing(client, cuda_major, requested.trim()).await;
                if !elsewhere.is_empty() {
                    let majors: Vec<String> = elsewhere.iter().map(u32::to_string).collect();
                    return Err(CudaMgrError::Install(InstallError::Download(format!(
                        "TensorRT {} is not published for CUDA {}. It is published for CUDA {}.",
                        requested.trim(),
                        cuda_major,
                        majors.join(", ")
                    ))));
                }
            }
            return Err(error);
        }
    };

    let candidates: Vec<Wheel> = wheels
        .into_iter()
        .filter(|wheel| wheel.version == version)
        .collect();
    let wheel = select_wheel(&candidates, HostPlatform::detect())?.clone();

    // The index publishes a digest but not a size. A HEAD request supplies the
    // number the progress display wants; if it fails the download still proceeds
    // with an unknown total, since the digest is what correctness depends on.
    // Read the header rather than `Response::content_length`, which reports the
    // length of the body this response carries, and a HEAD response carries none.
    let measured = client
        .head(&wheel.url)
        .send()
        .await
        .ok()
        .and_then(|response| {
            response
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok())
                .filter(|bytes| *bytes > 0)
        });
    // Remember what the server said, and read it back when there is no server: the size of a
    // published wheel does not change, and without it the preview cannot say whether it fits.
    let download_bytes = match measured {
        Some(bytes) => {
            remember_size(cuda_major, &wheel.filename, bytes);
            Some(bytes)
        }
        None => remembered_size(cuda_major, &wheel.filename),
    };

    Ok(TensorrtPlan {
        version,
        wheel,
        cuda_major,
        cuda_version: cuda_version.to_string(),
        cuda_dir: cuda_dir.to_path_buf(),
        download_bytes,
    })
}

/// CUDA major of a full version, refusing anything that is not numeric.
pub fn cuda_major_of(cuda_version: &str) -> CudaMgrResult<u32> {
    let major = cuda_version.trim().split('.').next().unwrap_or("");
    match major.parse::<u32>() {
        Ok(major) if !major.to_string().is_empty() => Ok(major),
        _ => Err(CudaMgrError::Cli(format!(
            "'{}' is not a CUDA version. Use the version directory name, e.g. 12.6.3.",
            cuda_version
        ))),
    }
}

/// Copy `tensorrt_libs` from an extracted wheel into the toolkit, then record it.
///
/// Only regular files are copied: a wheel is a zip, which has no portable symlink
/// representation, so a link would be an unexpected entry rather than something to
/// preserve. The record is written last and the copy is rolled back on failure, so
/// a directory either has both the libraries and the record or neither.
pub fn merge_into_cuda_dir(
    extracted_root: &Path,
    plan: &TensorrtPlan,
) -> CudaMgrResult<TensorrtMetadata> {
    let libs = extracted_root.join(WHEEL_LIB_DIR);
    if !libs.is_dir() {
        return Err(CudaMgrError::Install(InstallError::Installation(format!(
            "The wheel did not contain {}/, so there is nothing to merge. NVIDIA changed the wheel layout; please open an issue.",
            WHEEL_LIB_DIR
        ))));
    }

    let destination = plan.library_dir();
    std::fs::create_dir_all(&destination).map_err(|e| {
        CudaMgrError::Install(InstallError::Installation(format!(
            "Create {}: {}",
            destination.display(),
            e
        )))
    })?;

    let entries = std::fs::read_dir(&libs).map_err(|e| {
        CudaMgrError::Install(InstallError::Installation(format!(
            "Read {}: {}",
            libs.display(),
            e
        )))
    })?;

    let mut copied: Vec<PathBuf> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut failure: Option<CudaMgrError> = None;

    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                failure = Some(CudaMgrError::Install(InstallError::Installation(format!(
                    "Read {}: {}",
                    libs.display(),
                    e
                ))));
                break;
            }
        };
        let from = entry.path();
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(e) => {
                failure = Some(CudaMgrError::Install(InstallError::Installation(format!(
                    "Stat {}: {}",
                    from.display(),
                    e
                ))));
                break;
            }
        };
        if !file_type.is_file() {
            continue;
        }

        let to = destination.join(entry.file_name());
        if let Err(e) = std::fs::copy(&from, &to) {
            failure = Some(CudaMgrError::Install(InstallError::Installation(format!(
                "Copy {} to {}: {}",
                from.display(),
                to.display(),
                e
            ))));
            break;
        }
        copied.push(to);
        if let Some(name) = entry.file_name().to_str() {
            names.push(name.to_string());
        }
    }

    if failure.is_none() && copied.is_empty() {
        failure = Some(CudaMgrError::Install(InstallError::Installation(format!(
            "The wheel's {}/ directory held no library files, so nothing was installed.",
            WHEEL_LIB_DIR
        ))));
    }

    if let Some(error) = failure {
        for path in &copied {
            let _ = std::fs::remove_file(path);
        }
        return Err(error);
    }

    names.sort();
    let metadata = plan.metadata(&names);
    if let Err(e) = write_metadata(&plan.cuda_dir, &metadata) {
        for path in &copied {
            let _ = std::fs::remove_file(path);
        }
        return Err(e);
    }

    Ok(metadata)
}

/// Where a merged wheel lives for a given platform tag.
pub fn library_dir_for(cuda_dir: &Path, platform_tag: &str) -> PathBuf {
    if platform_tag == "win_amd64" {
        cuda_dir.join("bin")
    } else {
        cuda_dir.join("lib")
    }
}

/// What a removal would delete, computed before anything is touched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovalPlan {
    /// Absolute paths that exist and will be deleted.
    pub files: Vec<PathBuf>,
    /// Recorded names that are already gone. A file a user deleted by hand is not an
    /// error: the record still describes what this tool wrote.
    pub missing: Vec<String>,
    /// Total size of [`Self::files`].
    pub bytes: u64,
    /// Libraries removed out of `.../lib`, for the message.
    pub library_dir: PathBuf,
    /// Version the record names.
    pub tensorrt_version: String,
}

/// True when `name` is a single ordinary path component.
///
/// The record is a file on disk, so it is input, not gospel: a name with a separator or a
/// `..` in it would delete something outside the library directory. Install only ever
/// writes base names, so anything else is a corrupted or edited record and is refused.
fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
}

/// Files a replacement swept up.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pruned {
    /// How many files were deleted.
    pub removed: usize,
    /// Bytes those files occupied.
    pub bytes: u64,
    /// Files that were tried and could not be deleted, with the reason.
    pub failed: Vec<String>,
}

/// Delete the previous version's libraries that the new merge did not overwrite.
///
/// Call this only after the new merge committed. Until then the merge rolls its own copy
/// back on failure, and deleting the old files first would leave a tree with neither
/// version in it.
///
/// A failure here never fails the install: the toolkit holds a complete TensorRT, and the
/// only cost is disk held by a version no longer installed. The caller warns instead.
pub fn prune_replaced_files(
    cuda_dir: &Path,
    previous: &TensorrtMetadata,
    keep: &[String],
) -> Pruned {
    let mut pruned = Pruned::default();
    let kept: std::collections::BTreeSet<&str> = keep.iter().map(String::as_str).collect();
    // The previous record says where its files went; a record from another platform tag
    // resolves to the same `lib`, but using its own tag avoids assuming that.
    let dir = library_dir_for(cuda_dir, &previous.platform_tag);

    for name in &previous.file_names {
        if kept.contains(name.as_str()) || !is_plain_file_name(name) {
            continue;
        }
        let path = dir.join(name);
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

/// Work out which files a removal would delete, without deleting anything.
pub fn plan_removal(cuda_dir: &Path, metadata: &TensorrtMetadata) -> CudaMgrResult<RemovalPlan> {
    if metadata.file_names.is_empty() {
        return Err(CudaMgrError::Install(InstallError::Validation(format!(
            "The record beside {} lists no file names, so there is nothing safe to delete: it was written before 0.11.0. Reinstall TensorRT with this version, then remove it, or delete the libnvinfer* files in {} by hand. This tool will not match a pattern against a directory it shares with the CUDA toolkit.",
            cuda_dir.display(),
            library_dir_for(cuda_dir, &metadata.platform_tag).display()
        ))));
    }

    let library_dir = library_dir_for(cuda_dir, &metadata.platform_tag);
    let mut files = Vec::new();
    let mut missing = Vec::new();
    let mut bytes = 0u64;

    for name in &metadata.file_names {
        if !is_plain_file_name(name) {
            return Err(CudaMgrError::Install(InstallError::Validation(format!(
                "The TensorRT record lists '{}', which is not a file name. Refusing to delete anything from it.",
                name
            ))));
        }
        let path = library_dir.join(name);
        match std::fs::metadata(&path) {
            Ok(meta) if meta.is_file() => {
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
        library_dir,
        tensorrt_version: metadata.tensorrt_version.clone(),
    })
}

/// What a completed removal did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removal {
    pub tensorrt_version: String,
    pub removed: usize,
    pub missing: usize,
    pub bytes: u64,
}

/// Delete exactly the files the record names, then the record itself.
///
/// The record goes last for the same reason it is written last: if a deletion fails
/// partway, the record still describes the install and a second `remove` finishes the job
/// rather than leaving orphaned gigabytes nobody can account for.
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
        tensorrt_version: metadata.tensorrt_version,
        removed: plan.files.len(),
        missing: plan.missing.len(),
        bytes: plan.bytes,
    }))
}

/// Write the record that `tensorrt list` reads. Always last.
pub fn write_metadata(cuda_dir: &Path, metadata: &TensorrtMetadata) -> CudaMgrResult<()> {
    let path = cuda_dir.join(METADATA_FILE);
    let body = serde_json::to_string_pretty(metadata).map_err(|e| {
        CudaMgrError::Install(InstallError::Installation(format!(
            "Serialise {}: {}",
            path.display(),
            e
        )))
    })?;
    std::fs::write(&path, body).map_err(|e| {
        CudaMgrError::Install(InstallError::Installation(format!(
            "Write {}: {}",
            path.display(),
            e
        )))
    })
}

/// Read the record left by a successful merge, if there is one.
///
/// An unreadable record is a warning and `None`, never a hard failure: `list` has to
/// keep working on a damaged tree.
pub fn read_metadata(cuda_dir: &Path) -> CudaMgrResult<Option<TensorrtMetadata>> {
    let path = cuda_dir.join(METADATA_FILE);
    let body = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(CudaMgrError::Install(InstallError::Validation(format!(
                "Cannot read {}: {}",
                path.display(),
                e
            ))))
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

/// Download, verify, extract and merge one plan.
pub async fn install(
    plan: &TensorrtPlan,
    downloader: &PackageDownloader,
    cache_dir: &Path,
) -> CudaMgrResult<TensorrtMetadata> {
    std::fs::create_dir_all(cache_dir).map_err(|e| {
        CudaMgrError::Install(InstallError::Download(format!(
            "Failed to create cache directory {}: {}",
            cache_dir.display(),
            e
        )))
    })?;

    let archive = cache_dir.join(&plan.wheel.filename);
    eprintln!(
        "  [1/2] Downloading {} ({}) ...",
        plan.wheel.filename,
        plan.wheel.size_label(plan.download_bytes)
    );

    let mut progress =
        crate::install::progress::Progress::new(format!("[1/2] {}", plan.wheel.filename));
    let downloaded = downloader
        .download_with_progress(
            &plan.wheel.url,
            &archive,
            Some(&plan.wheel.sha256),
            plan.download_bytes,
            |done, total| progress.tick(done, total),
        )
        .await;
    progress.finish();
    downloaded?;

    let staging = cache_dir.join(format!("tensorrt-{}-extract", plan.version));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| {
        CudaMgrError::Install(InstallError::Installation(format!(
            "Failed to create extract directory {}: {}",
            staging.display(),
            e
        )))
    })?;

    eprintln!(
        "  [2/2] Verifying and extracting {} ...",
        plan.wheel.filename
    );
    let extracted = extract_archive(&archive, &staging);
    // The wheel is disposable either way; never leave multi-gigabyte files behind.
    let _ = std::fs::remove_file(&archive);
    extracted?;

    // Read before the merge overwrites the record: this is the only description of what
    // the version being replaced put on disk.
    let previous = read_metadata(&plan.cuda_dir)?;

    eprintln!(
        "  Merging TensorRT {} into {} ...",
        plan.version,
        plan.library_dir().display()
    );
    let result = merge_into_cuda_dir(&staging, plan);
    let _ = std::fs::remove_dir_all(&staging);
    let metadata = result?;

    // Anything the previous record named and this merge did not write belongs to the
    // version just replaced. TensorRT names its libraries with the version in the file
    // (`libnvinfer.so.10.13.3`), so a replacement leaves the old soname behind, and a
    // later `remove` deletes only the current record's names. Left alone those files stay
    // on disk forever.
    if let Some(previous) = &previous {
        let pruned = prune_replaced_files(&plan.cuda_dir, previous, &metadata.file_names);
        if pruned.removed > 0 {
            eprintln!(
                "  Removed {} files from the TensorRT {} it replaced, {} freed",
                pruned.removed,
                previous.tensorrt_version,
                downloader::format_bytes(pruned.bytes)
            );
        }
        if !pruned.failed.is_empty() {
            tracing::warn!(
                "replacing TensorRT {} left {} files that could not be deleted: {:?}",
                previous.tensorrt_version,
                pruned.failed.len(),
                pruned.failed
            );
        }
    }

    tracing::info!(
        "TensorRT {} merged into CUDA {} at {}",
        metadata.tensorrt_version,
        metadata.cuda_version,
        plan.cuda_dir.display()
    );
    Ok(metadata)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX_HTML: &str = r##"
<!DOCTYPE html><html><body>
<h1>Links for tensorrt-cu12-libs</h1>
<a href="#main-content">skip</a>
<a href="../">parent</a>
<a href="tensorrt_cu12_libs-11.5.0.63-py3-none-manylinux_2_28_x86_64.whl#sha256=58eff23337662b3e9a7d7c38fd000d6b1eafc35eef42f5ae4086b25e9f9195c5">tensorrt_cu12_libs-11.5.0.63-py3-none-manylinux_2_28_x86_64.whl</a>
<a href="tensorrt_cu12_libs-11.5.0.63-py3-none-manylinux_2_28_aarch64.whl#sha256=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa">aarch64</a>
<a href="tensorrt_cu12_libs-11.5.0.63-py3-none-win_amd64.whl#sha256=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb">win</a>
<a href="tensorrt_cu12_libs-10.13.3.9-py3-none-manylinux_2_17_x86_64.whl#sha256=cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc">old</a>
<a href="tensorrt_cu12_libs-10.13.3.9-py3-none-manylinux_2_28_x86_64.whl#sha256=dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd">new</a>
<a href="tensorrt_cu11_libs-11.5.0.63-py3-none-manylinux_2_28_x86_64.whl#sha256=eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee">wrong family</a>
<a href="tensorrt_cu12_libs-11.5.0.63-py3-none-manylinux_2_28_x86_64.whl">no digest</a>
</body></html>
"##;

    #[test]
    fn the_index_parser_keeps_only_verified_wheels_of_the_asked_family() {
        let wheels = parse_index(
            INDEX_HTML,
            "https://pypi.nvidia.com/tensorrt-cu12-libs/",
            "tensorrt_cu12_libs",
        );

        // Three 11.5.0.63 wheels (x86_64, aarch64, Windows) and two 10.13.3.9.
        assert_eq!(wheels.len(), 5, "got {:?}", wheels);
        // Newest first.
        assert_eq!(wheels[0].version, "11.5.0.63");
        assert_eq!(wheels[2].version, "11.5.0.63");
        assert_eq!(wheels[3].version, "10.13.3.9");
        assert_eq!(wheels[4].version, "10.13.3.9");
        assert!(
            wheels.iter().all(|wheel| wheel.sha256.len() == 64),
            "a link without a published digest must never become a download"
        );
        assert!(
            wheels
                .iter()
                .all(|wheel| wheel.filename.starts_with("tensorrt_cu12_libs-")),
            "a different package in the same index must be ignored"
        );
        let newest_x86 = wheels
            .iter()
            .find(|wheel| {
                wheel.version == "11.5.0.63" && wheel.platform_tag == "manylinux_2_28_x86_64"
            })
            .expect("the x86_64 wheel of the newest version");
        assert_eq!(
            newest_x86.url,
            "https://pypi.nvidia.com/tensorrt-cu12-libs/tensorrt_cu12_libs-11.5.0.63-py3-none-manylinux_2_28_x86_64.whl"
        );
    }

    #[test]
    fn the_newest_manylinux_wheel_is_not_the_default_choice() {
        let wheels = parse_index(
            INDEX_HTML,
            "https://pypi.nvidia.com/tensorrt-cu12-libs/",
            "tensorrt_cu12_libs",
        );
        let candidates: Vec<Wheel> = wheels
            .into_iter()
            .filter(|wheel| wheel.version == "10.13.3.9")
            .collect();

        let chosen = select_wheel(&candidates, HostPlatform::LinuxX86_64).expect("a wheel");
        assert_eq!(
            chosen.platform_tag, "manylinux_2_17_x86_64",
            "a wheel built against older glibc loads on a newer host, and the reverse does not"
        );
    }

    #[test]
    fn a_windows_host_gets_the_win_amd64_wheel() {
        let wheels = parse_index(
            INDEX_HTML,
            "https://pypi.nvidia.com/tensorrt-cu12-libs/",
            "tensorrt_cu12_libs",
        );
        let chosen = select_wheel(&wheels, HostPlatform::WindowsX86_64).expect("a wheel");
        assert_eq!(chosen.platform_tag, "win_amd64");
    }

    #[test]
    fn an_unsupported_platform_names_what_was_published() {
        let wheels = parse_index(
            INDEX_HTML,
            "https://pypi.nvidia.com/tensorrt-cu12-libs/",
            "tensorrt_cu12_libs",
        );
        let error = select_wheel(&wheels, HostPlatform::Unsupported)
            .expect_err("nothing can be installed")
            .to_string();
        assert!(error.contains("manylinux_2_28_x86_64"), "got: {error}");
        assert!(error.contains("win_amd64"), "got: {error}");
    }

    #[test]
    fn a_version_request_resolves_to_the_newest_patch_in_its_line() {
        let available: Vec<String> = ["11.5.0.63", "11.4.0.106", "11.3.0.99", "10.13.3.9"]
            .iter()
            .map(|value| value.to_string())
            .collect();

        assert_eq!(resolve_version(None, &available).unwrap(), "11.5.0.63");
        assert_eq!(
            resolve_version(Some("11.5"), &available).unwrap(),
            "11.5.0.63"
        );
        assert_eq!(
            resolve_version(Some("11.4.0.106"), &available).unwrap(),
            "11.4.0.106"
        );
        assert_eq!(
            resolve_version(Some(" 11.3 "), &available).unwrap(),
            "11.3.0.99"
        );

        let error = resolve_version(Some("9.0"), &available)
            .expect_err("9.0 is not published")
            .to_string();
        assert!(error.contains("not published"), "got: {error}");
    }

    #[test]
    fn a_cuda_version_must_start_with_a_number() {
        assert_eq!(cuda_major_of("12.6.3").unwrap(), 12);
        assert_eq!(cuda_major_of("13").unwrap(), 13);
        assert!(cuda_major_of("cuda12").is_err());
        assert!(cuda_major_of("").is_err());
    }

    fn temp_dir(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("cudamgr_trt_{}_{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        path
    }

    fn plan_for(cuda_dir: &Path) -> TensorrtPlan {
        TensorrtPlan {
            version: "11.5.0.63".to_string(),
            wheel: Wheel {
                filename: "tensorrt_cu12_libs-11.5.0.63-py3-none-manylinux_2_28_x86_64.whl"
                    .to_string(),
                version: "11.5.0.63".to_string(),
                platform_tag: "manylinux_2_28_x86_64".to_string(),
                sha256: "a".repeat(64),
                url: "https://pypi.nvidia.com/x.whl".to_string(),
            },
            cuda_major: 12,
            cuda_version: "12.6.3".to_string(),
            cuda_dir: cuda_dir.to_path_buf(),
            download_bytes: Some(1024),
        }
    }

    #[test]
    fn the_merge_copies_libraries_and_records_what_it_did() {
        let root = temp_dir("merge");
        let cuda = root.join("cuda");
        std::fs::create_dir_all(cuda.join("lib")).unwrap();
        let extracted = root.join("extract");
        std::fs::create_dir_all(extracted.join("tensorrt_libs")).unwrap();
        std::fs::write(extracted.join("tensorrt_libs/libnvinfer.so.11"), b"lib").unwrap();
        std::fs::write(
            extracted.join("tensorrt_libs/libnvinfer_plugin.so.11"),
            b"lib",
        )
        .unwrap();
        // Nothing outside tensorrt_libs/ belongs in the toolkit.
        std::fs::write(extracted.join("README.txt"), b"no").unwrap();

        let plan = plan_for(&cuda);
        let metadata = merge_into_cuda_dir(&extracted, &plan).expect("merge");

        assert_eq!(metadata.files, 2);
        assert_eq!(
            metadata.file_names,
            vec![
                "libnvinfer.so.11".to_string(),
                "libnvinfer_plugin.so.11".to_string()
            ],
            "the record lists what it wrote, so removal can delete exactly that"
        );
        assert!(cuda.join("lib/libnvinfer.so.11").is_file());
        assert!(cuda.join("lib/libnvinfer_plugin.so.11").is_file());
        assert!(
            !cuda.join("lib/README.txt").exists(),
            "only tensorrt_libs/ is merged"
        );
        let recorded = read_metadata(&cuda).unwrap().expect("a record");
        assert_eq!(recorded.tensorrt_version, "11.5.0.63");
        assert_eq!(recorded.files, 2);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_wheel_without_the_library_directory_fails_before_writing_anything() {
        let root = temp_dir("empty_wheel");
        let cuda = root.join("cuda");
        std::fs::create_dir_all(&cuda).unwrap();
        let extracted = root.join("extract");
        std::fs::create_dir_all(&extracted).unwrap();

        let plan = plan_for(&cuda);
        let error = merge_into_cuda_dir(&extracted, &plan)
            .expect_err("no libraries")
            .to_string();
        assert!(error.contains("tensorrt_libs"), "got: {error}");
        assert!(
            read_metadata(&cuda).unwrap().is_none(),
            "a failed merge must leave no record"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// A record written before 0.11.0 has no names, and guessing is what would delete a
    /// user's own files.
    #[test]
    fn a_record_without_names_refuses_to_delete_anything() {
        let root = temp_dir("legacy_record");
        let cuda = root.join("cuda");
        std::fs::create_dir_all(cuda.join("lib")).unwrap();
        let mut metadata = plan_for(&cuda).metadata(&[]);
        metadata.file_names.clear();
        metadata.files = 20;
        std::fs::write(
            cuda.join(METADATA_FILE),
            serde_json::to_string(&metadata).unwrap(),
        )
        .unwrap();
        std::fs::write(cuda.join("lib/libnvinfer.so.11"), b"lib").unwrap();

        let error = remove(&cuda)
            .expect_err("nothing safe to delete")
            .to_string();
        assert!(error.contains("0.11.0"), "got: {error}");
        assert!(error.contains("libnvinfer*"), "got: {error}");
        assert!(
            cuda.join("lib/libnvinfer.so.11").is_file(),
            "a refusal must not delete anything"
        );
        assert!(
            cuda.join(METADATA_FILE).is_file(),
            "a refusal must keep the record"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// The record is a file on disk, so a name in it is input and gets checked.
    #[test]
    fn a_record_that_names_a_path_is_refused() {
        let root = temp_dir("traversal_record");
        let cuda = root.join("cuda");
        std::fs::create_dir_all(cuda.join("lib")).unwrap();
        std::fs::write(root.join("outside"), b"do not delete me").unwrap();

        let metadata = plan_for(&cuda).metadata(&["../outside".to_string()]);
        std::fs::write(
            cuda.join(METADATA_FILE),
            serde_json::to_string(&metadata).unwrap(),
        )
        .unwrap();

        let error = remove(&cuda)
            .expect_err("a path is not a file name")
            .to_string();
        assert!(error.contains("not a file name"), "got: {error}");
        assert!(
            root.join("outside").is_file(),
            "nothing outside the library directory may be deleted"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn removal_deletes_exactly_what_the_record_lists() {
        let root = temp_dir("remove");
        let cuda = root.join("cuda");
        std::fs::create_dir_all(cuda.join("lib")).unwrap();
        let extracted = root.join("extract");
        std::fs::create_dir_all(extracted.join("tensorrt_libs")).unwrap();
        std::fs::write(extracted.join("tensorrt_libs/libnvinfer.so.11"), b"new").unwrap();
        std::fs::write(
            extracted.join("tensorrt_libs/libnvinfer_plugin.so.11"),
            b"new",
        )
        .unwrap();

        let plan = plan_for(&cuda);
        merge_into_cuda_dir(&extracted, &plan).expect("merge");
        // A neighbour this tool did not write, which must survive.
        std::fs::write(cuda.join("lib/libcudart.so.12"), b"cuda").unwrap();
        // One recorded file the user deleted by hand.
        std::fs::remove_file(cuda.join("lib/libnvinfer_plugin.so.11")).unwrap();

        let removal = remove(&cuda).expect("remove").expect("something installed");
        assert_eq!(removal.removed, 1);
        assert_eq!(removal.missing, 1);
        assert_eq!(removal.bytes, 3);
        assert!(!cuda.join("lib/libnvinfer.so.11").exists());
        assert!(
            cuda.join("lib/libcudart.so.12").is_file(),
            "a file the record does not name must survive"
        );
        assert!(
            read_metadata(&cuda).unwrap().is_none(),
            "the record goes last"
        );
        assert!(
            remove(&cuda).unwrap().is_none(),
            "a second removal is a no-op, not an error"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// Replacing a version must not leave the old one's libraries behind. TensorRT puts
    /// the version in the file name, so a replacement that only overwrites leaves the old
    /// soname on disk, and a later `remove` deletes only the names in the current record.
    #[test]
    fn replacing_a_version_prunes_the_files_it_alone_had() {
        let root = temp_dir("prune");
        let cuda = root.join("cuda");
        std::fs::create_dir_all(cuda.join("lib")).unwrap();

        // The previous version wrote two files; the new one rewrites only the first.
        for name in [
            "libnvinfer.so.10.13.3",
            "libnvinfer_builder_resource.so.10.13.3",
        ] {
            std::fs::write(cuda.join("lib").join(name), b"old").unwrap();
        }
        let mut previous = plan_for(&cuda).metadata(&[
            "libnvinfer.so.10.13.3".to_string(),
            "libnvinfer_builder_resource.so.10.13.3".to_string(),
        ]);
        previous.tensorrt_version = "10.13.3.9".to_string();

        let keep = vec!["libnvinfer.so.10.13.3".to_string()];
        let pruned = prune_replaced_files(&cuda, &previous, &keep);
        assert_eq!(pruned.removed, 1, "{pruned:?}");
        assert!(pruned.failed.is_empty(), "{pruned:?}");
        assert_eq!(pruned.bytes, 3);

        assert!(
            cuda.join("lib/libnvinfer.so.10.13.3").is_file(),
            "a name the new merge wrote must stay"
        );
        assert!(
            std::fs::symlink_metadata(cuda.join("lib/libnvinfer_builder_resource.so.10.13.3"))
                .is_err(),
            "the replaced version's library must be gone"
        );

        // A record is a file on disk, so a name with a separator in it is refused rather
        // than followed out of the library directory.
        let mut hostile = plan_for(&cuda).metadata(&["../../outside.txt".to_string()]);
        hostile.tensorrt_version = "10.0.0.1".to_string();
        std::fs::write(root.join("outside.txt"), b"keep").unwrap();
        let pruned = prune_replaced_files(&cuda, &hostile, &[]);
        assert_eq!(pruned.removed, 0);
        assert!(
            root.join("outside.txt").is_file(),
            "must not reach the parent"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_upgrade_replaces_the_record_and_is_idempotent() {
        let root = temp_dir("reinstall");
        let cuda = root.join("cuda");
        let extracted = root.join("extract");
        std::fs::create_dir_all(extracted.join("tensorrt_libs")).unwrap();
        std::fs::write(extracted.join("tensorrt_libs/libnvinfer.so.11"), b"lib").unwrap();

        let plan = plan_for(&cuda);
        merge_into_cuda_dir(&extracted, &plan).expect("first");
        merge_into_cuda_dir(&extracted, &plan).expect("second");
        assert_eq!(read_metadata(&cuda).unwrap().unwrap().files, 1);

        let _ = std::fs::remove_dir_all(&root);
    }
}
