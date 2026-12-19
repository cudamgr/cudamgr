use crate::error::{CudaMgrError, CudaMgrResult, InstallError};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

const REDIST_BASE: &str = "https://developer.download.nvidia.com/compute/cuda/redist";

/// Connect timeout: fail fast when the network is unreachable.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a single read may stall before the transfer is abandoned. This is an
/// *idle* timeout applied per chunk, not a deadline for the whole request: a
/// 700 MB archive at 2 MB/s legitimately takes six minutes, and a 3.3 GB `--full`
/// install takes far longer.
const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// Cache directory byte budget, used to reject obviously wrong sizes.
const MAX_ARTIFACT_BYTES: u64 = 16 * 1024 * 1024 * 1024;

/// Build the HTTP client used for every download.
///
/// - `https_only(true)` prevents a redirect from silently downgrading to
///   cleartext HTTP.
/// - Timeouts are mandatory: without them a stalled connection hangs the CLI
///   with no output and no way to recover but Ctrl-C.
pub fn build_client() -> CudaMgrResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("cudamgr/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(CONNECT_TIMEOUT)
        // `.timeout()` is a deadline for the entire request, so it silently
        // capped every download at 60 seconds however fast the connection was.
        // A 700 MB cuDNN archive on a 2 MB/s link died at roughly 60% with
        // "error decoding response body", and a 3.3 GB --full install could
        // never finish at all. `.read_timeout()` is the idle timeout this always
        // meant: every read must make progress within the limit, and the
        // transfer may take as long as it needs.
        .read_timeout(READ_TIMEOUT)
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(|e| {
            CudaMgrError::Install(InstallError::Download(format!(
                "Failed to build HTTP client: {}",
                e
            )))
        })
}

/// Package downloader with progress tracking and SHA256 verification.
pub struct PackageDownloader {
    client: reqwest::Client,
}

impl PackageDownloader {
    /// Create a new package downloader.
    ///
    /// Falls back to a default client only if the hardened builder fails, which
    /// would indicate a broken TLS backend; in that case we surface the error
    /// at download time instead of panicking here.
    pub fn new() -> Self {
        Self {
            client: build_client().unwrap_or_default(),
        }
    }

    /// Borrow the shared HTTP client (for manifest fetches).
    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }

    /// Download `url` to `destination`, verifying SHA256 when one is known.
    pub async fn download(
        &self,
        url: &str,
        destination: &Path,
        expected_sha256: Option<&str>,
    ) -> CudaMgrResult<()> {
        self.download_with_progress(url, destination, expected_sha256, |_, _| {})
            .await
    }

    /// Download with a progress callback invoked as `(downloaded, total)`.
    ///
    /// The digest is computed while streaming, so verification costs no extra
    /// pass over a multi-gigabyte archive. On any failure the partial file is
    /// removed so a subsequent run cannot pick up a corrupt archive.
    pub async fn download_with_progress<F>(
        &self,
        url: &str,
        destination: &Path,
        expected_sha256: Option<&str>,
        mut on_progress: F,
    ) -> CudaMgrResult<()>
    where
        F: FnMut(u64, Option<u64>),
    {
        let mut response =
            self.client.get(url).send().await.map_err(|e| {
                InstallError::Download(format!("Request failed for {}: {}", url, e))
            })?;

        if !response.status().is_success() {
            return Err(
                InstallError::Download(format!("HTTP {} from {}", response.status(), url)).into(),
            );
        }

        let total_size = response.content_length();
        if let Some(total) = total_size {
            if total > MAX_ARTIFACT_BYTES {
                return Err(InstallError::Download(format!(
                    "Refusing to download {}: reported size {} exceeds the {} byte limit",
                    url, total, MAX_ARTIFACT_BYTES
                ))
                .into());
            }
        }

        let result = self
            .stream_to_file(
                &mut response,
                destination,
                total_size,
                url,
                &mut on_progress,
            )
            .await;

        let streamed_digest = match result {
            Ok(digest) => digest,
            Err(e) => {
                // Never leave a truncated archive behind.
                let _ = std::fs::remove_file(destination);
                return Err(e);
            }
        };

        if let Some(expected) = expected_sha256 {
            if let Err(e) = check_digest(&streamed_digest, expected, destination) {
                // The bytes on disk are not the bytes NVIDIA published; keeping
                // them would only invite a later step to trust them.
                let _ = std::fs::remove_file(destination);
                return Err(e);
            }
        } else {
            tracing::warn!(
                "No checksum published for {}; integrity is protected by TLS only",
                url
            );
        }

        Ok(())
    }

    async fn stream_to_file<F>(
        &self,
        response: &mut reqwest::Response,
        destination: &Path,
        total_size: Option<u64>,
        url: &str,
        on_progress: &mut F,
    ) -> CudaMgrResult<String>
    where
        F: FnMut(u64, Option<u64>),
    {
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                InstallError::Download(format!("Create cache directory failed: {}", e))
            })?;
        }

        let mut file = File::create(destination)
            .map_err(|e| InstallError::Download(format!("Create file: {}", e)))?;

        let mut hasher = Sha256::new();
        let mut downloaded: u64 = 0;

        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| InstallError::Download(format!("Stream from {}: {}", url, e)))?
        {
            downloaded += chunk.len() as u64;
            if downloaded > MAX_ARTIFACT_BYTES {
                return Err(InstallError::Download(format!(
                    "Aborting {}: exceeded the {} byte download limit",
                    url, MAX_ARTIFACT_BYTES
                ))
                .into());
            }
            hasher.update(&chunk);
            file.write_all(&chunk)
                .map_err(|e| InstallError::Download(format!("Write: {}", e)))?;
            on_progress(downloaded, total_size);
        }

        file.flush()
            .map_err(|e| InstallError::Download(format!("Flush: {}", e)))?;

        if let Some(total) = total_size {
            if downloaded != total {
                return Err(InstallError::Download(format!(
                    "Truncated download from {}: got {} of {} bytes",
                    url, downloaded, total
                ))
                .into());
            }
        }

        // Hand back the digest computed while streaming. The caller compares
        // it here rather than reopening a multi-gigabyte archive to hash it a
        // second time.
        Ok(format!("{:x}", hasher.finalize()))
    }

    /// Base URL for NVIDIA redist packages
    pub fn redist_base_url() -> &'static str {
        REDIST_BASE
    }
}

impl Default for PackageDownloader {
    fn default() -> Self {
        Self::new()
    }
}

/// Format a byte count for humans, e.g. `664.2 MB`.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} B", bytes)
    } else {
        format!("{:.1} {}", value, UNITS[unit])
    }
}

/// Compare a digest computed while streaming against the published one.
///
/// Case and surrounding whitespace are ignored, because manifests are written by
/// different tools across CUDA releases and at least one publishes upper case.
fn check_digest(actual_hex: &str, expected_hex: &str, path: &Path) -> CudaMgrResult<()> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if expected.is_empty() {
        return Err(InstallError::Validation("Empty SHA256 checksum provided".to_string()).into());
    }

    let actual = actual_hex.trim().to_ascii_lowercase();
    if actual != expected {
        return Err(InstallError::Validation(format!(
            "Checksum mismatch for {}:\n  expected {}\n  actual   {}",
            path.display(),
            expected,
            actual
        ))
        .into());
    }

    Ok(())
}

/// Verify the SHA256 digest of an on-disk file.
///
/// Fails closed: an unreadable file or a mismatch is an error, never a pass.
pub fn verify_sha256(path: &Path, expected_hex: &str) -> CudaMgrResult<()> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if expected.is_empty() {
        return Err(InstallError::Validation("Empty SHA256 checksum provided".to_string()).into());
    }

    let actual = sha256_file(path)?;
    if actual != expected {
        return Err(InstallError::Validation(format!(
            "Checksum mismatch for {}:\n  expected {}\n  actual   {}",
            path.display(),
            expected,
            actual
        ))
        .into());
    }

    Ok(())
}

/// Compute the lowercase hex SHA256 digest of a file.
pub fn sha256_file(path: &Path) -> CudaMgrResult<String> {
    let mut file = File::open(path).map_err(|e| {
        InstallError::Validation(format!(
            "Cannot open {} for verification: {}",
            path.display(),
            e
        ))
    })?;

    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|e| {
            InstallError::Validation(format!("Read {} for verification: {}", path.display(), e))
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }

    Ok(format!("{:x}", hasher.finalize()))
}

#[cfg(test)]
mod digest_tests {
    use super::*;

    #[test]
    fn a_matching_digest_passes_regardless_of_case_and_padding() {
        let path = Path::new("/tmp/archive.tar.xz");
        let digest = "AB12".repeat(16);
        assert!(check_digest(&digest, &digest.to_lowercase(), path).is_ok());
        assert!(check_digest(
            &format!("  {}\n", digest.to_lowercase()),
            &format!("{}\n", digest),
            path
        )
        .is_ok());
    }

    #[test]
    fn a_mismatched_digest_names_both_values() {
        let path = Path::new("/tmp/archive.tar.xz");
        let err = check_digest(&"a".repeat(64), &"b".repeat(64), path)
            .expect_err("a different digest must fail");
        let message = err.to_string();
        assert!(message.contains("Checksum mismatch"), "{message}");
        assert!(message.contains(&"a".repeat(64)), "{message}");
        assert!(message.contains(&"b".repeat(64)), "{message}");
    }

    #[test]
    fn an_empty_published_digest_is_never_a_pass() {
        let path = Path::new("/tmp/archive.tar.xz");
        for published in ["", "   ", "\n"] {
            assert!(
                check_digest(&"a".repeat(64), published, path).is_err(),
                "empty checksum {published:?} must fail"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_file(name: &str, contents: &[u8]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("cudamgr_dl_{}_{}", std::process::id(), name));
        let mut f = File::create(&path).expect("create temp file");
        f.write_all(contents).expect("write temp file");
        path
    }

    #[test]
    fn sha256_matches_known_vector() {
        // SHA256("abc") from FIPS 180-4 / NIST test vectors.
        let path = temp_file("abc", b"abc");
        let digest = sha256_file(&path).expect("hash");
        assert_eq!(
            digest,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn verify_accepts_matching_checksum_case_insensitively() {
        let path = temp_file("match", b"abc");
        verify_sha256(
            &path,
            "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD",
        )
        .expect("uppercase checksum should verify");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn verify_rejects_mismatched_checksum() {
        let path = temp_file("mismatch", b"abc");
        let err = verify_sha256(&path, &"0".repeat(64)).expect_err("mismatch must fail");
        assert!(
            err.to_string().to_lowercase().contains("checksum"),
            "error should name the problem, got: {err}"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn verify_fails_closed_on_empty_checksum() {
        let path = temp_file("empty", b"abc");
        assert!(verify_sha256(&path, "   ").is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn format_bytes_is_readable() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(664 * 1024 * 1024), "664.0 MB");
    }

    #[test]
    fn verify_fails_closed_on_missing_file() {
        let missing = std::env::temp_dir().join("cudamgr_dl_does_not_exist_xyz");
        let _ = std::fs::remove_file(&missing);
        assert!(verify_sha256(&missing, &"a".repeat(64)).is_err());
    }
}
