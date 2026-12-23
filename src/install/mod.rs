pub mod archives;
pub mod cudnn;
pub mod downloader;
pub mod lock;
pub mod marker;
pub mod mirror;
pub mod progress;
pub mod redist;
pub mod tensorrt;
pub mod verify;

/// Profile name for a plan that predates the field.
fn unknown_profile() -> String {
    "unknown".to_string()
}

use crate::config::CudaMgrConfig;
use crate::error::{CudaMgrError, CudaMgrResult, InstallError};
use crate::system::timestamp::Timestamp;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// Hard ceiling on bytes extracted from a single archive. CUDA redist archives
/// are well under 2 GB, so anything approaching this is a decompression bomb.
const MAX_EXTRACTED_BYTES: u64 = 32 * 1024 * 1024 * 1024;

/// Installation plan containing all necessary information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallationPlan {
    pub cuda_version: String,
    /// First/legacy single URL (e.g. first artifact)
    pub download_url: String,
    /// Redistributable artifacts to download and extract, with their published
    /// SHA256 checksums and sizes.
    pub artifacts: Vec<redist::Artifact>,
    /// Total compressed download size, when NVIDIA publishes every size.
    pub download_size: Option<u64>,
    pub install_path: PathBuf,
    /// Which profile produced this plan. Recorded in the tree so `list` can report it
    /// later without guessing from filenames. Defaulted for plans serialised by an
    /// older build.
    #[serde(default = "unknown_profile")]
    pub profile: String,
    pub required_driver: Option<String>,
    pub dependencies: Vec<Dependency>,
}

/// Dependency information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Dependency {
    pub name: String,
    pub version: Option<String>,
    pub required: bool,
}

/// Installer trait for platform-specific installation
pub trait Installer {
    async fn create_plan(
        &self,
        version: &str,
        profile: redist::InstallProfile,
    ) -> CudaMgrResult<InstallationPlan>;
    async fn execute_plan(&self, plan: &InstallationPlan) -> CudaMgrResult<()>;
    async fn validate_installation(&self, path: &std::path::Path) -> CudaMgrResult<bool>;
}

/// Default installer implementation
pub struct DefaultInstaller;

impl Installer for DefaultInstaller {
    async fn create_plan(
        &self,
        version: &str,
        profile: redist::InstallProfile,
    ) -> CudaMgrResult<InstallationPlan> {
        if !redist::host_is_supported() {
            return Err(CudaMgrError::System(
                crate::error::SystemError::UnsupportedPlatform(format!(
                    "No CUDA redistributable is published for this host ({}-{}). Supported: linux-x86_64, linux-aarch64 (Jetson), linux-sbsa (Grace/Hopper), windows-x86_64.",
                    std::env::consts::ARCH,
                    std::env::consts::OS
                )),
            ));
        }

        let config = CudaMgrConfig::load()?;
        config.ensure_directories()?;

        let client = downloader::build_client()?;
        let (full_version, artifacts) =
            redist::resolve_version_to_redist_paths(version, &client).await?;

        let artifacts = redist::select_artifacts(artifacts, profile);
        let download_size = redist::total_size(&artifacts);
        let install_path = config.install_dir.join(&full_version);
        let download_url = artifacts
            .first()
            .map(|a| a.url())
            .transpose()?
            .unwrap_or_default();

        Ok(InstallationPlan {
            cuda_version: full_version,
            download_url,
            artifacts,
            download_size,
            install_path,
            profile: profile.name().to_string(),
            required_driver: None,
            dependencies: vec![],
        })
    }

    async fn execute_plan(&self, plan: &InstallationPlan) -> CudaMgrResult<()> {
        // One writer per destination tree. Two installs of the same version used to
        // share a `.part` file in the cache and then write into the same prefix,
        // which is a failed rename at best and an interleaved tree at worst. The
        // lock is keyed on the destination so different versions stay parallel, and
        // it is held for the whole run, extraction included.
        let _lock = lock::InstallLock::acquire(&plan.install_path).await?;

        // Start from a clean prefix when one is already there.
        //
        // Reachable in two ways that both matter: `--force` over a healthy
        // install, and an unregistered leftover directory from an interrupted
        // run. Extraction only overwrites the files an archive contains, so
        // without this a `--full` tree followed by `--minimal --force` keeps the
        // full components on disk while claiming to be minimal. `list` would
        // report a toolkit that does not match what was asked for. Removing it
        // first is the same promise InstallGuard makes for failures: a prefix
        // that exists is a prefix this run produced.
        if plan.install_path.exists() {
            tracing::info!(
                "Removing existing tree at {} before extracting",
                plan.install_path.display()
            );
            std::fs::remove_dir_all(&plan.install_path).map_err(|e| {
                CudaMgrError::Install(InstallError::Installation(format!(
                    "Failed to clear the existing install at {}: {}",
                    plan.install_path.display(),
                    e
                )))
            })?;
        }
        std::fs::create_dir_all(&plan.install_path).map_err(|e| {
            CudaMgrError::Install(InstallError::Installation(format!(
                "Failed to create install directory: {}",
                e
            )))
        })?;

        if plan.artifacts.is_empty() {
            return Err(CudaMgrError::Install(InstallError::Installation(
                "No redist artifacts in plan; cannot install toolkit.".to_string(),
            )));
        }

        let downloader = downloader::PackageDownloader::new();
        let cache_dir = CudaMgrConfig::load()
            .map(|c| c.cache_dir)
            .unwrap_or_else(|_| {
                plan.install_path
                    .join("..")
                    .join(".cache")
                    .join(&plan.cuda_version)
            });
        std::fs::create_dir_all(&cache_dir).map_err(|e| {
            CudaMgrError::Install(InstallError::Download(format!(
                "Failed to create cache dir: {}",
                e
            )))
        })?;

        let total = plan.artifacts.len();
        // A failed install must not leave a half-written toolkit behind: it
        // wastes hundreds of megabytes and the next attempt would merge into
        // whatever survived. The guard disarms once the toolkit is complete.
        let mut guard = InstallGuard {
            path: plan.install_path.clone(),
            armed: true,
        };

        // `download` writes the same archives under `downloads/<full version>/`,
        // one directory above this cache. Reading them here is what makes a
        // download ahead of time worth anything: the install then touches the
        // network not at all. The file is verified before it is used, so a stale
        // or truncated one is fetched again rather than trusted. A concurrent
        // `download` cannot race this: it renames the `.part` into place, so this
        // tree only ever holds finished files.
        let downloads_root = cache_dir.parent().map(|parent| parent.join("downloads"));

        let fetch = FetchContext {
            downloader: &downloader,
            cache_dir: &cache_dir,
            downloads_root: downloads_root.as_deref(),
            version: &plan.cuda_version,
            install_path: &plan.install_path,
            total,
        };
        for (i, artifact) in plan.artifacts.iter().enumerate() {
            fetch.fetch_and_extract(artifact, i + 1).await?;
        }

        // If nvcc is still missing (e.g. not in some manifests or wrong layout),
        // install the cuda_nvcc component explicitly.
        if !nvcc_binary_path(&plan.install_path).exists() {
            tracing::info!("nvcc not found after install; fetching cuda_nvcc component...");
            let client = downloader::build_client()?;
            let manifest = redist::get_redist_manifest(&plan.cuda_version, &client).await?;
            let nvcc_artifacts = redist::get_component_paths_from_manifest(&manifest, "cuda_nvcc");
            let nvcc_total = nvcc_artifacts.len();
            let fetch = FetchContext {
                downloader: &downloader,
                cache_dir: &cache_dir,
                downloads_root: downloads_root.as_deref(),
                version: &plan.cuda_version,
                install_path: &plan.install_path,
                total: nvcc_total,
            };
            for (i, artifact) in nvcc_artifacts.iter().enumerate() {
                fetch.fetch_and_extract(artifact, i + 1).await?;
            }
            if !nvcc_binary_path(&plan.install_path).exists() {
                return Err(CudaMgrError::Install(InstallError::Installation(format!(
                    "nvcc was not found at {} after installing {} artifacts; the toolkit at {} is incomplete",
                    nvcc_binary_path(&plan.install_path).display(),
                    total,
                    plan.install_path.display()
                ))));
            }
        }

        ensure_lib64_symlink(&plan.install_path);

        // Last, and after the files are in place, so a marker means what it says. A
        // write failure is not fatal: the toolkit is installed and usable, and failing
        // the command over a provenance file would be the wrong trade.
        let marker = marker::ToolkitMarker::new(
            &plan.cuda_version,
            &plan.profile,
            plan.artifacts.len(),
            Timestamp::now().to_string(),
        );
        if let Err(e) = marker.write(&plan.install_path) {
            tracing::warn!(
                "Could not record {} in {}: {}",
                marker::MARKER_FILE,
                plan.install_path.display(),
                e
            );
        }

        guard.armed = false;

        tracing::info!(
            "CUDA {} installed at {}",
            plan.cuda_version,
            plan.install_path.display()
        );
        Ok(())
    }

    async fn validate_installation(&self, path: &std::path::Path) -> CudaMgrResult<bool> {
        // An installation is only usable if nvcc is present and the directory
        // looks like a toolkit, so `list` never reports a broken install as ok.
        if !path.is_dir() {
            return Ok(false);
        }
        let nvcc = nvcc_binary_path(path);
        Ok(nvcc.is_file() && path.join("include").is_dir())
    }
}

/// Where one install's bytes come from, and where they go.
///
/// A struct rather than eight arguments: the parameter list grew past what clippy
/// accepts when the download cache joined it, and the fix that keeps the next
/// addition honest is grouping the things that never vary inside one plan.
struct FetchContext<'a> {
    downloader: &'a downloader::PackageDownloader,
    cache_dir: &'a Path,
    downloads_root: Option<&'a Path>,
    version: &'a str,
    install_path: &'a Path,
    total: usize,
}

impl FetchContext<'_> {
    /// Download one artifact (verifying its published SHA256), or reuse a
    /// verified copy, then extract it into the install directory.
    async fn fetch_and_extract(
        &self,
        artifact: &redist::Artifact,
        index: usize,
    ) -> CudaMgrResult<()> {
        let (downloader, cache_dir, install_path, total) = (
            self.downloader,
            self.cache_dir,
            self.install_path,
            self.total,
        );
        let filename = artifact.file_name().ok_or_else(|| {
            CudaMgrError::Install(InstallError::Validation(format!(
                "Manifest contains an unsafe artifact path: {}",
                artifact.relative_path
            )))
        })?;

        let dest_file = cache_dir.join(&filename);
        let label = artifact
            .size_label()
            .map(|s| format!(" ({})", s))
            .unwrap_or_default();

        // An artifact a previous `download` left behind, already verified. Using it
        // in place avoids both the transfer and a copy: the extraction reads the
        // user's file and leaves it where they asked for it.
        let from_download = self
            .downloads_root
            .map(|root| root.join(self.version).join(&filename))
            .filter(|path| {
                downloader::PackageDownloader::complete_at(
                    path,
                    artifact.sha256.as_deref(),
                    artifact.size,
                )
            });

        let archive = match from_download {
            Some(path) => {
                eprintln!(
                    "  [{}/{}] {} (from the download cache, verified)",
                    index, total, filename
                );
                path
            }
            None => {
                eprintln!(
                    "  [{}/{}] Downloading {}{} ...",
                    index, total, filename, label
                );
                // Live progress only when a human is watching: redirected output would otherwise
                // fill a log with carriage returns. The line itself lives in `install::progress`, so
                // this command, `cudnn` and `tensorrt` cannot drift apart on the numbers they show.
                let mut progress = crate::install::progress::Progress::new(format!(
                    "[{index}/{total}] {filename}"
                ));
                downloader
                    .download_with_progress(
                        &artifact.url()?,
                        &dest_file,
                        artifact.sha256.as_deref(),
                        artifact.size,
                        |done, total_bytes| progress.tick(done, total_bytes),
                    )
                    .await?;
                progress.finish();
                dest_file.clone()
            }
        };

        eprintln!(
            "  [{}/{}] Verifying and extracting {} ...",
            index, total, filename
        );
        let extract_result = extract_and_merge(&archive, install_path);
        // The cache copy is disposable; never leave multi-GB files there. A file the
        // user asked `download` to keep is theirs, and stays.
        if archive == dest_file {
            let _ = std::fs::remove_file(&dest_file);
        }
        extract_result
    }
}

/// Expected path to the nvcc binary for a given install path.
fn nvcc_binary_path(install_path: &Path) -> PathBuf {
    let bin = install_path.join("bin");
    #[cfg(windows)]
    return bin.join("nvcc.exe");
    #[cfg(not(windows))]
    return bin.join("nvcc");
}

/// Extract an archive (.zip or .tar.xz) to a temp dir, then merge contents into target.
/// NVIDIA redist archives have one top-level dir (e.g. *-archive) with bin/, lib/, include/.
fn extract_and_merge(archive_path: &Path, target: &Path) -> CudaMgrResult<()> {
    let parent = archive_path.parent().unwrap_or(Path::new("."));
    let stem = archive_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("extract");
    // For .tar.xz the stem is e.g. "cuda_nvcc-...-archive" (one less extension)
    let extract_dir = parent.join(format!("{}_extract", stem));

    extract_archive(archive_path, &extract_dir)?;

    // Merge: find the single top-level dir (e.g. *-archive) and copy its contents into target.
    // NVIDIA zips can be either: (1) one wrapper dir *-archive with bin/lib/include inside,
    // or (2) just bin/ (and/or lib/, include/) at root. We must merge so files end up in target/bin etc.
    let entries: Vec<_> = std::fs::read_dir(&extract_dir)
        .map_err(|e| {
            CudaMgrError::Install(InstallError::Installation(format!(
                "Read extract dir: {}",
                e
            )))
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| {
            CudaMgrError::Install(InstallError::Installation(format!("Read dir entry: {}", e)))
        })?;

    let content_root = if entries.len() == 1 {
        let e = &entries[0];
        let p = e.path();
        if p.is_dir() {
            p
        } else {
            extract_dir.clone()
        }
    } else {
        extract_dir.clone()
    };

    // If the only top-level entry is "bin", "lib", or "include", merge it into target/bin etc.,
    // so we don't put nvcc.exe directly in target/.
    let merge_dest = content_root
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| match s {
            "bin" => target.join("bin"),
            "lib" => target.join("lib"),
            "include" => target.join("include"),
            _ => target.to_path_buf(),
        })
        .unwrap_or_else(|| target.to_path_buf());

    merge_dir_into(&content_root, &merge_dest)?;
    let _ = std::fs::remove_dir_all(&extract_dir);
    Ok(())
}

/// Unpack `archive_path` into `dest`, choosing the decoder by extension.
///
/// Both the CUDA and the cuDNN install paths go through here so they share one
/// set of guards. [`safe_relative_path`], symlink skipping and
/// [`MAX_EXTRACTED_BYTES`], instead of each reimplementing them.
pub(crate) fn extract_archive(archive_path: &Path, dest: &Path) -> CudaMgrResult<()> {
    let ext = archive_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");

    // A wheel is a zip with a different suffix, and that is the only archive NVIDIA
    // ships TensorRT in. The extraction guards are the same ones every other
    // archive gets, including the traversal check and the extracted-bytes budget.
    if archive_path.to_string_lossy().ends_with(".zip")
        || archive_path.to_string_lossy().ends_with(".whl")
    {
        extract_zip(archive_path, dest)
    } else if ext == "xz" || archive_path.to_string_lossy().ends_with(".tar.xz") {
        extract_tar_xz(archive_path, dest)
    } else {
        Err(InstallError::Installation(format!(
            "Unsupported archive format: {}",
            archive_path.display()
        ))
        .into())
    }
}

/// Unpack a `.zip` into `dest`, refusing traversal paths and skipping symlinks.
pub(crate) fn extract_zip(zip_path: &Path, dest: &Path) -> CudaMgrResult<()> {
    std::fs::create_dir_all(dest).map_err(|e| {
        CudaMgrError::Install(InstallError::Installation(format!("Create dir: {}", e)))
    })?;
    let file = std::fs::File::open(zip_path)
        .map_err(|e| CudaMgrError::Install(InstallError::Download(format!("Open zip: {}", e))))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| {
        CudaMgrError::Install(InstallError::Installation(format!("Invalid zip: {}", e)))
    })?;

    let mut extracted_bytes: u64 = 0;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| {
            CudaMgrError::Install(InstallError::Installation(format!("Zip entry: {}", e)))
        })?;

        // A name we cannot even read cannot be validated, so fail closed
        // rather than guessing where the entry would land.
        let entry_name = entry.name().map_err(|e| {
            CudaMgrError::Install(InstallError::Validation(format!(
                "Refusing to extract {}: unreadable entry name ({})",
                zip_path.display(),
                e
            )))
        })?;

        // Symlinks in an archive let a "file" point anywhere on disk once
        // extracted, so they are never written.
        if entry.is_symlink() {
            tracing::warn!("Skipping symlink entry in archive: {}", entry_name);
            continue;
        }

        // Path-traversal guard: never trust the archive for where a file lands.
        let out_path = match safe_relative_path(dest, &entry_name) {
            Some(path) => path,
            None => {
                return Err(InstallError::Validation(format!(
                    "Refusing to extract unsafe path '{}' from {}",
                    entry_name,
                    zip_path.display()
                ))
                .into())
            }
        };

        if entry.is_dir() {
            std::fs::create_dir_all(&out_path).map_err(|e| {
                CudaMgrError::Install(InstallError::Installation(format!("Mkdir: {}", e)))
            })?;
            continue;
        }

        extracted_bytes += entry.size();
        if extracted_bytes > MAX_EXTRACTED_BYTES {
            return Err(InstallError::Validation(format!(
                "Refusing to extract {}: contents exceed the {} byte limit",
                zip_path.display(),
                MAX_EXTRACTED_BYTES
            ))
            .into());
        }

        if let Some(p) = out_path.parent() {
            std::fs::create_dir_all(p).map_err(|e| {
                CudaMgrError::Install(InstallError::Installation(format!("Mkdir: {}", e)))
            })?;
        }
        clear_existing(&out_path)?;
        let mut out = std::fs::File::create(&out_path).map_err(|e| {
            CudaMgrError::Install(InstallError::Installation(format!("Create file: {}", e)))
        })?;
        io::copy(&mut entry, &mut out).map_err(|e| {
            CudaMgrError::Install(InstallError::Installation(format!("Copy: {}", e)))
        })?;
    }
    Ok(())
}

/// Resolve an archive entry name to a path that is guaranteed to stay inside
/// `dest`.
///
/// Rejects absolute paths, Windows drive prefixes, and any `..` component.
/// Backslashes are treated as separators so a Windows-authored archive cannot
/// smuggle `..\..\x` past a `/`-only check.
fn safe_relative_path(dest: &Path, entry_name: &str) -> Option<PathBuf> {
    use std::path::Component;

    let normalized = entry_name.replace('\\', "/");
    let mut relative = PathBuf::new();

    for component in Path::new(&normalized).components() {
        match component {
            Component::Normal(part) => relative.push(part),
            Component::CurDir => {}
            // ParentDir, RootDir, Prefix all escape or re-root the path.
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }

    if relative.as_os_str().is_empty() {
        return None;
    }

    let joined = dest.join(relative);
    // Belt and braces: the resolved path must still be under `dest`.
    if joined.starts_with(dest) {
        Some(joined)
    } else {
        None
    }
}

/// Unpack a `.tar.xz` into `dest` within [`MAX_EXTRACTED_BYTES`].
pub(crate) fn extract_tar_xz(archive_path: &Path, dest: &Path) -> CudaMgrResult<()> {
    std::fs::create_dir_all(dest).map_err(|e| {
        CudaMgrError::Install(InstallError::Installation(format!("Create dir: {}", e)))
    })?;
    let file = std::fs::File::open(archive_path).map_err(|e| {
        CudaMgrError::Install(InstallError::Download(format!("Open tar.xz: {}", e)))
    })?;
    let dec = xz2::read::XzDecoder::new(file);
    let mut archive = tar::Archive::new(dec);
    // `unpack` already rejects entries that escape the destination and strips
    // setuid/setgid bits; the byte budget below bounds decompression bombs.
    let mut extracted_bytes: u64 = 0;
    let entries = archive.entries().map_err(|e| {
        CudaMgrError::Install(InstallError::Installation(format!(
            "Read tar entries: {}",
            e
        )))
    })?;
    for entry in entries {
        let mut entry = entry.map_err(|e| {
            CudaMgrError::Install(InstallError::Installation(format!("Tar entry: {}", e)))
        })?;
        extracted_bytes = extracted_bytes.saturating_add(entry.size());
        if extracted_bytes > MAX_EXTRACTED_BYTES {
            return Err(InstallError::Validation(format!(
                "Refusing to extract {}: contents exceed the {} byte limit",
                archive_path.display(),
                MAX_EXTRACTED_BYTES
            ))
            .into());
        }
        entry.unpack_in(dest).map_err(|e| {
            CudaMgrError::Install(InstallError::Installation(format!(
                "Unpack tar entry (possible path traversal): {}",
                e
            )))
        })?;
    }
    Ok(())
}

/// Add the `lib64 -> lib` symlink that `.run` installers create.
///
/// NVIDIA's redistributable archives ship shared libraries in `lib/` only, but
/// plenty of build systems and docs assume `$CUDA_HOME/lib64`. Providing the
/// symlink keeps both spellings working without duplicating gigabytes.
#[cfg(unix)]
fn ensure_lib64_symlink(install_path: &Path) {
    let lib = install_path.join("lib");
    let lib64 = install_path.join("lib64");
    if lib.is_dir() && !lib64.exists() {
        let _ = std::os::unix::fs::symlink("lib", &lib64);
    }
}

#[cfg(not(unix))]
fn ensure_lib64_symlink(_install_path: &Path) {}

/// Recursively copy contents of src into target (merge: existing dirs are merged).
fn merge_dir_into(src: &Path, target: &Path) -> CudaMgrResult<()> {
    for entry in std::fs::read_dir(src).map_err(|e| {
        CudaMgrError::Install(InstallError::Installation(format!("Read dir: {}", e)))
    })? {
        let entry = entry.map_err(|e| {
            CudaMgrError::Install(InstallError::Installation(format!("Dir entry: {}", e)))
        })?;
        let path = entry.path();
        let name = entry.file_name();
        let dest = target.join(&name);
        if path.is_dir() {
            clear_existing(&dest)?;
            std::fs::create_dir_all(&dest).map_err(|e| {
                CudaMgrError::Install(InstallError::Installation(format!("Mkdir: {}", e)))
            })?;
            merge_dir_into(&path, &dest)?;
        } else {
            if let Some(p) = dest.parent() {
                std::fs::create_dir_all(p).map_err(|e| {
                    CudaMgrError::Install(InstallError::Installation(format!("Mkdir: {}", e)))
                })?;
            }
            clear_existing(&dest)?;
            std::fs::copy(&path, &dest).map_err(|e| {
                CudaMgrError::Install(InstallError::Installation(format!("Copy: {}", e)))
            })?;
        }
    }
    Ok(())
}

/// Removes a partially installed toolkit unless the install completed.
///
/// Dropping an armed guard deletes the install directory, which turns every
/// early return, a checksum mismatch, a dropped connection, a failed
/// extraction, into a clean slate for the next attempt.
struct InstallGuard {
    path: PathBuf,
    armed: bool,
}

impl Drop for InstallGuard {
    fn drop(&mut self) {
        if self.armed {
            // Report rather than discard. Windows cannot delete a read-only or
            // still-open file, so the cleanup this guard promises can fail while
            // the install error is already on its way out; discarding the error
            // leaves the user with a prefix that `list` does not mention and the
            // next attempt silently merges into, exactly the state the guard
            // exists to prevent.
            if let Err(error) = std::fs::remove_dir_all(&self.path) {
                if self.path.exists() {
                    tracing::warn!(
                        path = %self.path.display(),
                        %error,
                        "could not remove the partial install; delete it by hand before retrying"
                    );
                }
            }
        }
    }
}

/// How many times an unlink is attempted before the install gives up.
const REMOVE_ATTEMPTS: u32 = 5;

/// First backoff between unlink attempts; doubled after each failure.
///
/// A sharing violation is usually an antivirus scan or an indexer, so it clears
/// in tens of milliseconds; 20 + 40 + 80 + 160 ms keeps a permanently locked
/// file from costing more than a third of a second.
const REMOVE_DELAY: std::time::Duration = std::time::Duration::from_millis(20);

/// Unlink an existing non-directory so a new file can take its place.
///
/// NVIDIA ships `LICENSE` as mode `0444`, and more than one component archive
/// carries that same path. Neither `std::fs::copy` nor `File::create` can open
/// an existing read-only file for writing, not even as its owner, so a plain
/// overwrite fails with `EACCES` partway through an install. Unlinking only
/// needs write access to the parent directory, which the install always has.
///
/// Windows needs two further steps, because unlinking there is not the POSIX
/// operation the paragraph above describes: `DeleteFileW` refuses a file with
/// `FILE_ATTRIBUTE_READONLY` set (`ERROR_ACCESS_DENIED`, why `del` needs `/f`),
/// and fails with `ERROR_SHARING_VIOLATION` while Defender, an indexer or a
/// build still holds the previous install's DLL open.
fn clear_existing(path: &Path) -> CudaMgrResult<()> {
    clear_existing_with(path, |target| std::fs::remove_file(target))
}

/// [`clear_existing`] with the unlink injected.
///
/// A held-open file cannot be forged in-process on a POSIX host, so the retry
/// policy is exercised through the closure rather than through a real lock.
fn clear_existing_with<F>(path: &Path, mut remove: F) -> CudaMgrResult<()>
where
    F: FnMut(&Path) -> io::Result<()>,
{
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        // Missing is the normal case; any other error surfaces on write.
        Err(_) => return Ok(()),
    };
    // A directory is merged into, never replaced.
    if meta.is_dir() {
        return Ok(());
    }

    make_deletable(path, &meta);

    let mut last: Option<io::Error> = None;
    for attempt in 0..REMOVE_ATTEMPTS {
        match remove(path) {
            Ok(()) => return Ok(()),
            // Deleted by someone else inside the window: the goal state is
            // "no file at this path", so this is success.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => last = Some(error),
        }
        if attempt + 1 < REMOVE_ATTEMPTS {
            std::thread::sleep(REMOVE_DELAY * (1 << attempt));
        }
    }

    match last {
        Some(error) => Err(CudaMgrError::Install(InstallError::Installation(format!(
            "Replace {}: {}",
            path.display(),
            error
        )))),
        // Unreachable: the loop only falls out after a failed attempt.
        None => Ok(()),
    }
}

/// Clear `FILE_ATTRIBUTE_READONLY` so the file can be unlinked.
///
/// The attribute belongs to the file, not to the directory the installer owns,
/// so `remove_file` fails until it is dropped. POSIX has no equivalent: a `0444`
/// file unlinks as long as the directory is writable.
#[cfg(windows)]
// `clippy::permissions_set_readonly_false` exists because on Unix
// `set_readonly(false)` does not restore the old mode, it grants write to
// everyone, which is a privilege bug. This function is `#[cfg(windows)]`, where
// the bit means exactly one thing: `FILE_ATTRIBUTE_READONLY`. Clearing it is the
// whole point, and there is no `std` alternative short of `SetFileAttributesW`.
#[allow(clippy::permissions_set_readonly_false)]
fn make_deletable(path: &Path, meta: &std::fs::Metadata) {
    if !meta.permissions().readonly() {
        return;
    }
    let mut permissions = meta.permissions();
    permissions.set_readonly(false);
    if let Err(error) = std::fs::set_permissions(path, permissions) {
        // `remove_file` fails with the same `ERROR_ACCESS_DENIED` and carries the
        // path, so there is nothing worth failing here for.
        tracing::debug!(path = %path.display(), %error, "could not clear the read-only attribute");
    }
}

#[cfg(not(windows))]
fn make_deletable(_path: &Path, _meta: &std::fs::Metadata) {}

#[cfg(test)]
mod extraction_tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cudamgr_zip_{}_{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn safe_relative_path_accepts_normal_entries() {
        let dest = Path::new("/tmp/dest");
        assert_eq!(
            safe_relative_path(dest, "cuda_nvcc/bin/nvcc"),
            Some(PathBuf::from("/tmp/dest/cuda_nvcc/bin/nvcc"))
        );
        // Current-directory components are harmless and skipped.
        assert_eq!(
            safe_relative_path(dest, "./bin/nvcc"),
            Some(PathBuf::from("/tmp/dest/bin/nvcc"))
        );
    }

    #[test]
    fn safe_relative_path_never_escapes_the_destination() {
        let dest = Path::new("/tmp/dest");

        // Payloads that escape on every platform, including the Windows
        // spellings of `..`.
        for hostile in [
            "../evil",
            "../../etc/cron.d/evil",
            "bin/../../evil",
            "/etc/passwd",
            "\\\\server\\share\\evil",
            r"..\..\AppData\Roaming\Microsoft\Windows\Start Menu\evil.exe",
        ] {
            assert_eq!(
                safe_relative_path(dest, hostile),
                None,
                "must reject {hostile:?}"
            );
        }

        // A drive-letter path is only a traversal risk on Windows: there,
        // `C:` is a path prefix and must be rejected. On Unix it is an ordinary
        // (if odd) directory name, and the important property is that the
        // result still stays under `dest`.
        let drive_path = safe_relative_path(dest, "C:\\Windows\\evil.dll");
        if cfg!(windows) {
            assert_eq!(drive_path, None, "must reject a drive-relative path");
        } else {
            let resolved = drive_path.expect("a plain name should resolve");
            assert!(
                resolved.starts_with(dest),
                "resolved outside dest: {resolved:?}"
            );
        }
    }

    #[test]
    fn safe_relative_path_rejects_empty_names() {
        let dest = Path::new("/tmp/dest");
        assert_eq!(safe_relative_path(dest, ""), None);
        assert_eq!(safe_relative_path(dest, "."), None);
        assert_eq!(safe_relative_path(dest, "./"), None);
    }

    /// A crafted archive must be rejected before anything is written outside
    /// the extraction directory. This is the regression test for the zip-slip
    /// hole; it fails if `safe_relative_path` is bypassed.
    #[test]
    fn extract_zip_refuses_traversal_entries() {
        use std::io::Write;

        let dir = temp_dir("traversal");
        let archive_path = dir.join("evil.zip");
        let dest = dir.join("out");

        {
            let file = std::fs::File::create(&archive_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("../escaped.txt", options).unwrap();
            writer.write_all(b"pwned").unwrap();
            writer.finish().unwrap();
        }

        let result = extract_zip(&archive_path, &dest);

        assert!(
            result.is_err(),
            "extracting a traversal entry must fail, got {result:?}"
        );
        // Nothing may be written next to the destination directory.
        assert!(
            !dir.join("escaped.txt").exists(),
            "file escaped the extraction directory"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_zip_writes_normal_entries() {
        use std::io::Write;

        let dir = temp_dir("normal");
        let archive_path = dir.join("ok.zip");
        let dest = dir.join("out");

        {
            let file = std::fs::File::create(&archive_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("pkg/bin/tool.txt", options).unwrap();
            writer.write_all(b"content").unwrap();
            writer.finish().unwrap();
        }

        extract_zip(&archive_path, &dest).expect("normal archive should extract");

        let extracted = dest.join("pkg/bin/tool.txt");
        assert_eq!(std::fs::read_to_string(&extracted).unwrap(), "content");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extraction_replaces_a_read_only_file_from_an_earlier_component() {
        use std::io::Write;

        // NVIDIA ships LICENSE as 0444, and several component archives carry
        // that same path. Installing a second component used to fail with
        // "Copy: Permission denied" because an owner cannot reopen a 0444 file
        // for writing. Every installer hits this, so it is pinned here.
        let dir = temp_dir("readonly");
        let dest = dir.join("prefix");
        std::fs::create_dir_all(&dest).unwrap();

        let previous = dest.join("LICENSE");
        std::fs::write(&previous, b"old licence").unwrap();
        // `set_readonly(true)` is `FILE_ATTRIBUTE_READONLY` on Windows and the
        // absence of every write bit on Unix, so this runs, and means something
        //, on both CI hosts. Gating it to Unix is how the Windows failure
        // (`ERROR_ACCESS_DENIED`, because `DeleteFileW` refuses a read-only file)
        // went unnoticed.
        let mut permissions = std::fs::metadata(&previous).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&previous, permissions).unwrap();

        // Same path arriving from the next component, twice over: once through
        // the zip path and once through the directory merge.
        let archive_path = dir.join("second.zip");
        {
            let file = std::fs::File::create(&archive_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("LICENSE", options).unwrap();
            writer.write_all(b"new licence").unwrap();
            writer.finish().unwrap();
        }
        extract_zip(&archive_path, &dest).expect("zip must replace a read-only file");
        assert_eq!(std::fs::read_to_string(&previous).unwrap(), "new licence");

        // The zip extraction above replaced the file, so its mode is the fresh
        // one; make it read-only again before the merge exercises the same path.
        let mut permissions = std::fs::metadata(&previous).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&previous, permissions).unwrap();
        let staged = dir.join("staged");
        std::fs::create_dir_all(&staged).unwrap();
        std::fs::write(staged.join("LICENSE"), b"merged licence").unwrap();
        merge_dir_into(&staged, &dest).expect("merge must replace a read-only file");
        assert_eq!(
            std::fs::read_to_string(&previous).unwrap(),
            "merged licence"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file another process still holds open fails with
    /// `ERROR_SHARING_VIOLATION` on Windows and disappears moments later. The
    /// unlink has to be retried instead of surfacing as a failed install that
    /// then takes the whole prefix with it.
    #[test]
    fn a_transient_unlink_failure_is_retried() {
        let dir = temp_dir("retry_transient");
        let victim = dir.join("cudart64_12.dll");
        std::fs::write(&victim, b"dll").unwrap();

        let mut attempts = 0;
        clear_existing_with(&victim, |path| {
            attempts += 1;
            if attempts < 3 {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "in use"));
            }
            std::fs::remove_file(path)
        })
        .expect("a sharing violation that clears must not fail the install");

        assert_eq!(attempts, 3, "the unlink must be attempted again");
        assert!(!victim.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The retry is bounded and the last error is the one reported: a file that
    /// stays locked must fail the install with a reason, not hang it. A file
    /// that is already gone is the goal state, not an error.
    #[test]
    fn a_permanent_unlink_failure_is_reported_after_bounded_retries() {
        let dir = temp_dir("retry_permanent");
        let victim = dir.join("LICENSE");
        std::fs::write(&victim, b"old licence").unwrap();

        let mut attempts = 0;
        let error = clear_existing_with(&victim, |_| {
            attempts += 1;
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "locked"))
        })
        .expect_err("a file that cannot be replaced must fail the install");

        assert_eq!(attempts, REMOVE_ATTEMPTS, "retries must be bounded");
        assert!(error.to_string().contains("locked"), "{error}");
        assert!(error.to_string().contains("LICENSE"), "{error}");

        let mut attempts = 0;
        clear_existing_with(&victim, |_| {
            attempts += 1;
            Err(io::Error::new(io::ErrorKind::NotFound, "gone"))
        })
        .expect("a file that is already gone is already replaced");
        assert_eq!(attempts, 1, "a missing file needs no retry");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A destructor must not panic, and a prefix it cannot delete must not be
    /// silently reported as cleaned: `InstallGuard` is the last thing that runs
    /// on the error path.
    #[test]
    fn a_guard_that_cannot_delete_the_prefix_does_not_panic() {
        let dir = temp_dir("guard_error");
        let not_a_directory = dir.join("prefix_is_a_file");
        std::fs::write(&not_a_directory, b"not a directory").unwrap();

        {
            let _guard = InstallGuard {
                path: not_a_directory.clone(),
                armed: true,
            };
        }

        assert!(
            not_a_directory.exists(),
            "a file is not a directory to delete, and the guard must leave it alone"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_install_removes_the_partial_prefix() {
        let dir = temp_dir("guard");
        let prefix = dir.join("versions/12.6.0");
        std::fs::create_dir_all(prefix.join("include")).unwrap();

        {
            let _guard = InstallGuard {
                path: prefix.clone(),
                armed: true,
            };
        }
        assert!(!prefix.exists(), "an armed guard must remove the prefix");

        std::fs::create_dir_all(&prefix).unwrap();
        {
            let mut guard = InstallGuard {
                path: prefix.clone(),
                armed: true,
            };
            guard.armed = false;
        }
        assert!(prefix.exists(), "a disarmed guard must keep the prefix");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
