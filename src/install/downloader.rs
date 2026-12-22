//! Artifact transport: resumable, verified downloads.
//!
//! Every transfer writes to `<destination>.part` and renames it over
//! `destination` only after the published SHA256 matches, so a file at the final
//! path is always complete, a half-written archive can never be mistaken for an
//! artifact.
//!
//! A non-empty `.part` is resumed with `Range: bytes=<len>-`. The prefix already
//! on disk is hashed into the same `Sha256` the new bytes go into, so the final
//! digest covers the whole artifact exactly once and the finished file is never
//! re-read. A server that ignores the range (200) or answers with a
//! `Content-Range` we cannot place restarts from zero rather than appending
//! bytes whose origin we cannot prove.
//!
//! Transient failures (I/O, connection reset, timeout, 5xx) keep the `.part` and
//! retry a bounded number of times, resuming each time. Permanent failures (404,
//! checksum mismatch, size violation) fail immediately: retrying a wrong answer
//! only wastes the user's time.

use crate::error::{CudaMgrError, CudaMgrResult, InstallError};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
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

/// Total attempts for one artifact: the first try plus two retries. A flaky link
/// is worth three; an answer that is wrong is not worth a second.
const MAX_ATTEMPTS: u32 = 3;

/// Delay before the second attempt. It doubles per attempt, so three attempts
/// wait 500 ms and then one second: long enough for a reset connection to come
/// back, short enough that a user notices nothing.
const RETRY_BACKOFF_BASE: Duration = Duration::from_millis(500);

/// Suffix of the in-progress file. A transfer writes this path and nothing else.
const PART_SUFFIX: &str = ".part";

/// Buffer size for re-hashing the prefix of an existing `.part`.
const HASH_BUFFER_BYTES: usize = 64 * 1024;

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

/// A proxy that will be used for `https://` requests, described in a form that is
/// safe to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxySetting {
    /// The environment variable the value came from, e.g. `HTTPS_PROXY`.
    pub source: &'static str,
    /// Scheme and authority, with any `user:password@` removed.
    pub shown: String,
    /// True when the original value carried credentials. The caller says so
    /// instead of printing them: a proxy URL with a password ends up pasted into
    /// bug reports and screenshots.
    pub had_credentials: bool,
}

/// Strip credentials and any path from a proxy URL, and say whether there were any.
///
/// Total by construction: it never fails and never panics, because it runs while
/// formatting an error message that is already the "something went wrong" path.
fn redact_proxy_url(value: &str) -> (String, bool) {
    let trimmed = value.trim();

    // Split off the path: everything from the first `/` after the authority.
    let (scheme, rest) = match trimmed.find("://") {
        Some(index) => (&trimmed[..index + 3], &trimmed[index + 3..]),
        None => ("", trimmed),
    };
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];

    // `user:password@host` hides the host behind the last `@` (a password may
    // itself contain one, so the last separator is the one that matters).
    match authority.rfind('@') {
        Some(index) => (format!("{}{}", scheme, &authority[index + 1..]), true),
        None => (format!("{}{}", scheme, authority), false),
    }
}

/// Resolve the proxy that applies to `https://` requests from the environment.
///
/// reqwest reads these variables itself, with no feature gate, and a probe of the
/// released binary confirmed the precedence rather than assuming it: `HTTPS_PROXY`
/// (and `https_proxy`) applies to https, `ALL_PROXY` (and `all_proxy`) is the
/// fallback, `HTTP_PROXY` does not apply to https at all, and `NO_PROXY` bypasses
/// any of them. `docs/kb/network.md` records the experiment and its results.
pub fn https_proxy_setting() -> Option<ProxySetting> {
    https_proxy_from(|name| std::env::var(name).ok())
}

/// The lookup is a parameter so the precedence can be tested without mutating the
/// process environment, which every test in the binary shares.
fn https_proxy_from(get: impl Fn(&str) -> Option<String>) -> Option<ProxySetting> {
    for source in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"] {
        let Some(value) = get(source) else { continue };
        if value.trim().is_empty() {
            continue;
        }
        let (shown, had_credentials) = redact_proxy_url(&value);
        return Some(ProxySetting {
            source,
            shown,
            had_credentials,
        });
    }
    None
}

/// True when `NO_PROXY`/`no_proxy` is set, which means the proxy above may be
/// bypassed for some hosts. Reported as "may be bypassed" rather than resolved:
/// the patterns support domain suffixes, ports and `*`, and guessing which one
/// matches would be a second implementation of reqwest's matcher.
pub fn no_proxy_is_set() -> bool {
    ["NO_PROXY", "no_proxy"]
        .iter()
        .any(|name| std::env::var(name).is_ok_and(|value| !value.trim().is_empty()))
}

/// One line naming the proxy in play, for a message that is already reporting a
/// failure.
///
/// Proxy support needs no code of its own: reqwest reads the environment and does
/// the tunnelling. What it does not do is tell a user why a download failed when a
/// proxy is what failed. This is the sentence that turns "error sending request"
/// into something a person behind a corporate proxy can act on.
pub fn proxy_hint_line() -> Option<String> {
    let setting = https_proxy_setting()?;
    let mut hint = format!(
        "Proxy: {}{} from {}. If that proxy cannot reach NVIDIA, unset it or add developer.download.nvidia.com to NO_PROXY.",
        setting.shown,
        if setting.had_credentials {
            " (credentials hidden)"
        } else {
            ""
        },
        setting.source
    );
    if no_proxy_is_set() {
        hint.push_str(" NO_PROXY is also set, so hosts it matches already skip the proxy.");
    }
    Some(hint)
}

/// Places the major Linux distributions keep a PEM bundle rustls can load.
///
/// The list is the same set `openssl-probe` searches, which is what
/// `rustls-native-certs` uses, so "none of these exist" really does mean the
/// system store is empty and not just stored somewhere unusual.
const CA_BUNDLE_PATHS: &[&str] = &[
    "/etc/ssl/certs/ca-certificates.crt", // Debian, Ubuntu
    "/etc/pki/tls/certs/ca-bundle.crt",   // Fedora, RHEL, Amazon
    "/etc/ssl/ca-bundle.pem",             // openSUSE
    "/etc/pki/tls/cacert.pem",            // OpenELEC
    "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem", // CentOS, Red Hat
    "/etc/ssl/cert.pem",                  // Alpine, LibreSSL
];

/// True when `path` is a file with bytes in it.
///
/// A dangling symlink, an empty placeholder and a missing file all count as
/// absent: TLS cannot load a certificate out of any of them, and minimal images
/// produce all three (Alpine ships `/etc/ssl/cert.pem` as a symlink that only
/// resolves once `ca-certificates-bundle` is installed).
fn bundle_is_usable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
}

/// True when at least one candidate path holds a usable bundle.
fn any_bundle_usable<'a>(paths: impl IntoIterator<Item = &'a Path>) -> bool {
    paths.into_iter().any(bundle_is_usable)
}

/// The certificate file named by `SSL_CERT_FILE`/`ssl_cert_file`, when set.
///
/// rustls-native-certs reads this variable, which makes it the portable way to
/// hand a container a bundle it does not have: bind mount a single file and point
/// the variable at it. `cudamgr` reads it for the same reason, so a machine that
/// works because of it is not reported as broken.
fn explicit_ca_bundle() -> Option<PathBuf> {
    ["SSL_CERT_FILE", "ssl_cert_file"]
        .iter()
        .find_map(std::env::var_os)
        .map(PathBuf::from)
}

/// The decision `trust_store_is_empty` makes, with the environment passed in so a
/// test can describe a machine it is not running on.
fn trust_store_is_empty_with(explicit: Option<&Path>, candidates: &[&str]) -> bool {
    if explicit.is_some_and(bundle_is_usable) {
        return false;
    }
    !any_bundle_usable(candidates.iter().map(Path::new))
}

/// True when this machine appears to have no CA certificates at all.
///
/// Only Unix is probed: Windows and macOS verify against the OS store, which
/// exists on every install, so a missing file on disk there means nothing.
fn trust_store_is_empty() -> bool {
    if cfg!(not(unix)) {
        return false;
    }
    let explicit = explicit_ca_bundle();
    trust_store_is_empty_with(explicit.as_deref(), CA_BUNDLE_PATHS)
}

/// One line explaining that TLS failed because there are no CA certificates.
///
/// `build_client` now trusts the webpki root store as well as the native one, so
/// an image without `ca-certificates` downloads fine and this hint is not the
/// difference between working and broken. What it still catches is the machine
/// whose proxy re-signs TLS with an internal CA that was never installed: there
/// the error is the same "error sending request", and "the trust store is empty"
/// is the sentence that turns it into an action.
///
/// Returns `None` when a bundle exists, because then the cause is something else
/// and guessing would only mislead.
pub fn ca_bundle_hint_line() -> Option<String> {
    if !trust_store_is_empty() {
        return None;
    }
    Some(format!(
        "CA certificates: this system has no readable certificate bundle (looked for {}), so TLS cannot verify developer.download.nvidia.com. Install the ca-certificates package, or set SSL_CERT_FILE to a mounted bundle.",
        CA_BUNDLE_PATHS[0]
    ))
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
        expected_size: Option<u64>,
    ) -> CudaMgrResult<()> {
        self.download_with_progress(url, destination, expected_sha256, expected_size, |_, _| {})
            .await
    }

    /// Whether the destination already holds the artifact the manifest describes.
    ///
    /// Both facts have to be checkable: a digest is the only proof the bytes are
    /// the right ones. A file with no expected digest and no expected size is
    /// never treated as complete, because "it exists" is not a reason to trust
    /// several hundred megabytes of anything.
    pub fn complete_at(
        destination: &Path,
        expected_sha256: Option<&str>,
        expected_size: Option<u64>,
    ) -> bool {
        let Ok(metadata) = std::fs::metadata(destination) else {
            return false;
        };
        if !metadata.is_file() {
            return false;
        }
        if let Some(size) = expected_size {
            if metadata.len() != size {
                return false;
            }
        }
        match expected_sha256 {
            Some(expected) => verify_sha256(destination, expected).is_ok(),
            None => false,
        }
    }

    /// Download with a progress callback invoked as `(downloaded, total)`.
    ///
    /// The transfer streams into `<destination>.part` and renames it into place
    /// once the published digest matches, so the destination only ever holds a
    /// complete artifact. An existing non-empty `.part` is resumed; the digest is
    /// computed while streaming, with the resumed prefix hashed from disk first,
    /// so verification costs no extra pass over a multi-gigabyte archive.
    ///
    /// `expected_size` is the size the manifest published. When the server
    /// disagrees, the artifact is not the one the manifest describes and the
    /// transfer fails rather than silently truncating.
    ///
    /// On a transient failure the `.part` is kept and the request is retried,
    /// resuming from the bytes already on disk. A permanent failure, 404,
    /// checksum mismatch, size violation, returns immediately, and bytes that
    /// failed verification are removed rather than left for a later run to
    /// resume from.
    pub async fn download_with_progress<F>(
        &self,
        url: &str,
        destination: &Path,
        expected_sha256: Option<&str>,
        expected_size: Option<u64>,
        mut on_progress: F,
    ) -> CudaMgrResult<()>
    where
        F: FnMut(u64, Option<u64>),
    {
        // The bytes may already be here. Until 0.22.0 they were fetched again
        // anyway, so a re-install or a resumed `download` paid for gigabytes it
        // already had.
        if Self::complete_at(destination, expected_sha256, expected_size) {
            tracing::info!(
                "{} is already complete and matches its published digest; not fetching it again",
                destination.display()
            );
            return Ok(());
        }

        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                InstallError::Download(format!("Create cache directory failed: {}", e))
            })?;
        }

        let part = part_path(destination);
        let mut attempt = 0u32;
        loop {
            attempt += 1;
            // Recomputed per attempt: a failed try leaves more bytes on disk than
            // the one before it, and that is exactly what the retry resumes from.
            let existing = resumable_bytes(&part);
            let transfer =
                Transfer::new(url, destination, expected_sha256, expected_size, existing);

            match self.attempt(&transfer, &mut on_progress).await {
                Ok(()) => return Ok(()),
                Err(failure) => {
                    if failure.is_permanent() || attempt >= MAX_ATTEMPTS {
                        return Err(failure.into_error());
                    }
                    let delay = retry_backoff(attempt);
                    tracing::warn!(
                        "Download attempt {}/{} for {} failed ({}); retrying in {} ms",
                        attempt,
                        MAX_ATTEMPTS,
                        url,
                        failure.error,
                        delay.as_millis()
                    );
                    // `tokio::time` is not in this crate's feature list; reqwest
                    // enables it transitively. Declare the feature here if that
                    // dependency ever goes away.
                    tokio::time::sleep(delay).await;
                }
            }
        }
    }

    /// One attempt: ask for the bytes we do not have, then let [`Transfer`] place
    /// them, verify them and publish the result.
    async fn attempt<F>(&self, transfer: &Transfer<'_>, on_progress: &mut F) -> Result<(), Failure>
    where
        F: FnMut(u64, Option<u64>),
    {
        let mut request = self
            .client
            .get(transfer.url)
            // A byte offset only means the same thing on both ends under the
            // identity encoding; a transcoding proxy would make `Range` lie.
            .header(reqwest::header::ACCEPT_ENCODING, "identity");
        if let Some(range) = range_header_value(transfer.existing) {
            request = request.header(reqwest::header::RANGE, range);
        }

        let response = request.send().await.map_err(|e| {
            Failure::transient(
                InstallError::Download(format!("Request failed for {}: {}", transfer.url, e))
                    .into(),
            )
        })?;

        let status = response.status();
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            // The `.part` is longer, or older, than anything the server can
            // describe. It cannot be resumed into a correct artifact, so drop it
            // and let the retry start from zero.
            let _ = std::fs::remove_file(&transfer.part);
            return Err(Failure::transient(
                InstallError::Download(format!(
                    "HTTP {} from {}: discarding the {} byte partial file and restarting",
                    status, transfer.url, transfer.existing
                ))
                .into(),
            ));
        }
        if !status.is_success() {
            return Err(status_failure(status, transfer.url));
        }

        let head = ResponseHead::from_response(&response);
        let mut body = HttpBody {
            url: transfer.url.to_string(),
            response,
        };
        transfer.run(&head, &mut body, on_progress).await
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

// ---------------------------------------------------------------------------
// Resumable transfer primitives
// ---------------------------------------------------------------------------

/// `<destination>.part`: the only path a transfer ever writes.
///
/// Appending a suffix rather than replacing the extension keeps the part file
/// recognisable next to the artifact it belongs to, so a user staring at a cache
/// directory can tell what is in flight and what is finished.
fn part_path(destination: &Path) -> PathBuf {
    let mut name = destination
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(PART_SUFFIX);
    destination.with_file_name(name)
}

/// `Range: bytes=<offset>-` for a resume, `None` when there is nothing to resume.
fn range_header_value(offset: u64) -> Option<String> {
    if offset == 0 {
        None
    } else {
        Some(format!("bytes={}-", offset))
    }
}

/// The parts of a `Content-Range` response header this downloader acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ContentRange {
    /// First byte of the artifact this body starts at.
    start: u64,
    /// Last byte included in the body.
    end: u64,
    /// Complete artifact length, `None` when the server sent `*`.
    total: Option<u64>,
}

/// Parse `Content-Range: bytes <start>-<end>/<total>`.
///
/// Returns `None` for anything this transfer cannot use: a refused range
/// (`bytes */1234`), another unit, a backwards range, a range outside the
/// representation. A caller that gets `None` treats the response as unusable
/// rather than guessing, because a wrong offset is silent corruption.
fn parse_content_range(raw: &str) -> Option<ContentRange> {
    let trimmed = raw.trim();
    let (unit, rest) = trimmed.split_once(char::is_whitespace)?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (range, total) = rest.trim().split_once('/')?;
    let (start, end) = range.trim().split_once('-')?;
    let start: u64 = start.trim().parse().ok()?;
    let end: u64 = end.trim().parse().ok()?;
    if end < start {
        return None;
    }
    let total = match total.trim() {
        "*" => None,
        other => Some(other.parse::<u64>().ok()?),
    };
    if let Some(total) = total {
        // A body that claims to extend past the artifact is not a response we
        // can resume from.
        if end >= total {
            return None;
        }
    }
    Some(ContentRange { start, end, total })
}

/// What the transfer logic needs to know about an HTTP response.
///
/// Deliberately not a `reqwest::Response`: the placement rules are the part that
/// must be provably right, and they are testable only if a test can describe a
/// response without a socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ResponseHead {
    status: u16,
    /// For a 206 this is the length of the remaining body, not of the artifact.
    content_length: Option<u64>,
    content_range: Option<ContentRange>,
}

impl ResponseHead {
    fn from_response(response: &reqwest::Response) -> Self {
        Self {
            status: response.status().as_u16(),
            content_length: response.content_length(),
            content_range: response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
                .and_then(parse_content_range),
        }
    }

    /// Absolute artifact length, as far as this response says.
    ///
    /// A ranged body names its own last byte, so `end + 1` is the artifact even
    /// when the server sent `*` instead of a total. For a whole body the
    /// advertised length is already absolute.
    fn total_size(&self) -> Option<u64> {
        if self.status == 206 {
            self.content_range
                .map(|range| range.total.unwrap_or(range.end + 1))
        } else {
            self.content_length
        }
    }
}

/// Where the body of a response belongs on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placement {
    /// Byte zero of the artifact: truncate any `.part` and restart the digest.
    Restart,
    /// Continues the bytes already in the `.part` file.
    Resume,
    /// Starts somewhere that does not match the `.part`, so writing it anywhere
    /// would produce a file that is quietly wrong.
    Unusable,
}

fn placement(head: &ResponseHead, existing: u64) -> Placement {
    match head.status {
        // The server ignored the range request and is sending the whole
        // artifact, so the bytes already on disk are the ones to discard.
        200 => Placement::Restart,
        206 => match head.content_range {
            Some(range) if range.start == existing => Placement::Resume,
            // A body that starts at zero is a complete artifact however it was
            // labelled, so it is a restart rather than an append.
            Some(range) if range.start == 0 => Placement::Restart,
            _ => Placement::Unusable,
        },
        _ => Placement::Unusable,
    }
}

/// Whether another attempt could plausibly succeed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FailureKind {
    /// I/O, connection reset, timeout, 5xx: the same request may work.
    Transient,
    /// 404, checksum mismatch, size violation: the same request cannot.
    Permanent,
}

/// An attempt failure with the retry decision attached, so the classification
/// travels with the error instead of being re-derived from a message string.
#[derive(Debug)]
struct Failure {
    error: CudaMgrError,
    kind: FailureKind,
}

impl Failure {
    fn transient(error: CudaMgrError) -> Self {
        Self {
            error,
            kind: FailureKind::Transient,
        }
    }

    fn permanent(error: CudaMgrError) -> Self {
        Self {
            error,
            kind: FailureKind::Permanent,
        }
    }

    fn is_permanent(&self) -> bool {
        self.kind == FailureKind::Permanent
    }

    fn into_error(self) -> CudaMgrError {
        self.error
    }
}

/// Classify a non-success status: a 5xx (and the two retryable 4xx) is worth
/// another attempt, everything else is the server's final answer.
fn status_failure(status: reqwest::StatusCode, url: &str) -> Failure {
    let message = InstallError::Download(format!("HTTP {} from {}", status, url));
    if status.is_server_error()
        || status == reqwest::StatusCode::REQUEST_TIMEOUT
        || status == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        Failure::transient(message.into())
    } else {
        Failure::permanent(message.into())
    }
}

/// Delay before attempt `attempt + 1` (1-based), doubling from the base.
fn retry_backoff(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(MAX_ATTEMPTS);
    RETRY_BACKOFF_BASE * (1u32 << shift)
}

/// Bytes already on disk for a resumable transfer, `0` when there are none.
///
/// A `.part` beyond the artifact ceiling cannot be a prefix of anything worth
/// installing, so it is discarded rather than resumed into.
fn resumable_bytes(part: &Path) -> u64 {
    let existing = std::fs::metadata(part).map(|meta| meta.len()).unwrap_or(0);
    if existing > MAX_ARTIFACT_BYTES {
        let _ = std::fs::remove_file(part);
        return 0;
    }
    existing
}

/// Publish the finished `.part` as the artifact.
///
/// A rename is atomic on POSIX and on Windows' `ReplaceFile` path, so a reader
/// sees either no artifact or a complete one. Windows cannot rename onto an
/// existing file, and a destination that is already there is a previous complete
/// artifact, so replacing it is safe: the window in which neither exists contains
/// no partial file.
fn rename_into_place(part: &Path, destination: &Path) -> CudaMgrResult<()> {
    match std::fs::rename(part, destination) {
        Ok(()) => Ok(()),
        Err(_) if destination.exists() => {
            std::fs::remove_file(destination).map_err(|e| {
                InstallError::Download(format!(
                    "Replace {} with the verified download: {}",
                    destination.display(),
                    e
                ))
            })?;
            std::fs::rename(part, destination).map_err(|e| {
                InstallError::Download(format!("Rename {} into place: {}", part.display(), e))
                    .into()
            })
        }
        Err(e) => {
            Err(
                InstallError::Download(format!("Rename {} into place: {}", part.display(), e))
                    .into(),
            )
        }
    }
}

// ---------------------------------------------------------------------------
// Transport seam
// ---------------------------------------------------------------------------

/// The byte source for one transfer.
///
/// The HTTP body and a test script both implement this, so the loop that hashes
/// and appends bytes is exercised without a socket: everything a resume must get
/// right lives above this line.
trait ChunkSource {
    /// The next chunk of the body, or `None` at the end of it. An error is a
    /// transport failure and leaves the transfer resumable.
    async fn next_chunk(&mut self) -> CudaMgrResult<Option<Vec<u8>>>;
}

/// A live HTTP response body.
struct HttpBody {
    url: String,
    response: reqwest::Response,
}

impl ChunkSource for HttpBody {
    async fn next_chunk(&mut self) -> CudaMgrResult<Option<Vec<u8>>> {
        self.response
            .chunk()
            .await
            .map(|chunk| chunk.map(|bytes| bytes.to_vec()))
            .map_err(|e| InstallError::Download(format!("Stream from {}: {}", self.url, e)).into())
    }
}

// ---------------------------------------------------------------------------
// On-disk state
// ---------------------------------------------------------------------------

/// The `.part` file plus the hasher that covers the whole artifact exactly once.
///
/// `offset` is the number of bytes on disk, and the same number of bytes have
/// been fed to `hasher`, so digest and file can never drift apart by more than
/// the chunk in flight. A write failure leaves the hasher ahead of the file, but
/// that only aborts the attempt: the next one rebuilds both from disk.
struct PartFile {
    path: PathBuf,
    file: File,
    hasher: Sha256,
    offset: u64,
}

impl PartFile {
    /// Start from byte zero, discarding whatever the `.part` held.
    fn create(path: &Path) -> CudaMgrResult<Self> {
        let file = File::create(path)
            .map_err(|e| InstallError::Download(format!("Create file: {}", e)))?;
        Ok(Self {
            path: path.to_path_buf(),
            file,
            hasher: Sha256::new(),
            offset: 0,
        })
    }

    /// Continue an existing `.part`, hashing the bytes already on disk.
    ///
    /// This is what keeps a resumed transfer verifiable: the digest of the final
    /// file is the digest of the whole artifact, not just of the bytes that
    /// arrived after the connection dropped.
    fn open_resumed(path: &Path) -> CudaMgrResult<Self> {
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .open(path)
            .map_err(|e| InstallError::Download(format!("Open partial file: {}", e)))?;

        let mut hasher = Sha256::new();
        let mut offset = 0u64;
        let mut buffer = vec![0u8; HASH_BUFFER_BYTES];
        loop {
            let read = file
                .read(&mut buffer)
                .map_err(|e| InstallError::Download(format!("Read partial file: {}", e)))?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
            offset += read as u64;
        }

        // Appending writes at the end regardless of the read position, so the
        // bytes just hashed and the bytes about to arrive cannot overlap.
        Ok(Self {
            path: path.to_path_buf(),
            file,
            hasher,
            offset,
        })
    }

    fn open_for(path: &Path, offset: u64) -> CudaMgrResult<Self> {
        if offset == 0 {
            Self::create(path)
        } else {
            Self::open_resumed(path)
        }
    }

    fn offset(&self) -> u64 {
        self.offset
    }

    /// Append one chunk to the hasher and the file, in that order.
    fn append(&mut self, chunk: &[u8]) -> CudaMgrResult<()> {
        self.hasher.update(chunk);
        self.file
            .write_all(chunk)
            .map_err(|e| InstallError::Download(format!("Write {}: {}", self.path.display(), e)))?;
        self.offset += chunk.len() as u64;
        Ok(())
    }

    /// Flush, make durable, and hand back the length and digest.
    fn seal(mut self) -> CudaMgrResult<(u64, String)> {
        self.file
            .flush()
            .map_err(|e| InstallError::Download(format!("Flush {}: {}", self.path.display(), e)))?;
        // The rename that publishes this file must not land before its bytes do.
        self.file
            .sync_all()
            .map_err(|e| InstallError::Download(format!("Sync {}: {}", self.path.display(), e)))?;
        Ok((self.offset, format!("{:x}", self.hasher.finalize())))
    }
}

// ---------------------------------------------------------------------------
// One transfer
// ---------------------------------------------------------------------------

/// Everything one transfer needs that is not the byte source itself.
struct Transfer<'a> {
    url: &'a str,
    destination: &'a Path,
    /// `<destination>.part`, resolved once so every cleanup path agrees.
    part: PathBuf,
    expected_sha256: Option<&'a str>,
    expected_size: Option<u64>,
    /// Bytes already on disk when the request was made.
    existing: u64,
}

impl<'a> Transfer<'a> {
    fn new(
        url: &'a str,
        destination: &'a Path,
        expected_sha256: Option<&'a str>,
        expected_size: Option<u64>,
        existing: u64,
    ) -> Self {
        Self {
            url,
            destination,
            part: part_path(destination),
            expected_sha256,
            expected_size,
            existing,
        }
    }

    /// Consume the body, verify it, and publish it. Network-free by construction:
    /// the bytes arrive through `source`.
    async fn run<S, F>(
        &self,
        head: &ResponseHead,
        source: &mut S,
        on_progress: &mut F,
    ) -> Result<(), Failure>
    where
        S: ChunkSource,
        F: FnMut(u64, Option<u64>),
    {
        let placement = placement(head, self.existing);
        if placement == Placement::Unusable {
            // Dropping the prefix costs the user bytes but saves them from a
            // file that is silently wrong; the retry starts from zero.
            let _ = std::fs::remove_file(&self.part);
            return Err(Failure::transient(
                InstallError::Download(format!(
                    "Unusable response from {}: the body does not continue the {} bytes on disk",
                    self.url, self.existing
                ))
                .into(),
            ));
        }

        // Where this body starts on disk: the bytes we already have, or zero
        // after a restart. The implied artifact length follows from it.
        let offset = match placement {
            Placement::Resume => self.existing,
            _ => 0,
        };
        let total = head.total_size();
        if let Some(total) = total {
            if total > MAX_ARTIFACT_BYTES {
                return Err(Failure::permanent(
                    InstallError::Download(format!(
                        "Refusing to download {}: reported size {} exceeds the {} byte limit",
                        self.url, total, MAX_ARTIFACT_BYTES
                    ))
                    .into(),
                ));
            }
        }

        // A manifest size that disagrees with the server is a hard error: the
        // artifact on offer is not the one whose checksum we hold. Retrying
        // cannot reconcile the two, and the bytes cannot be trusted.
        if let (Some(expected), Some(total)) = (self.expected_size, total) {
            if expected != total {
                let _ = std::fs::remove_file(&self.part);
                return Err(Failure::permanent(
                    InstallError::Download(format!(
                        "Size mismatch for {}: the manifest says {} bytes, the server offers {}",
                        self.url, expected, total
                    ))
                    .into(),
                ));
            }
        }

        let mut part = PartFile::open_for(&self.part, offset).map_err(Failure::transient)?;
        if part.offset() != offset {
            // Something grew the `.part` between measuring it and opening it,
            // another cudamgr on the same cache, say. The body was ranged from
            // `offset`, so appending it to a longer file would place every byte
            // at the wrong offset. Discard, then start over.
            let actual = part.offset();
            drop(part);
            let _ = std::fs::remove_file(&self.part);
            return Err(Failure::transient(
                InstallError::Download(format!(
                    "Partial file for {} is {} bytes, expected {}: restarting",
                    self.url, actual, offset
                ))
                .into(),
            ));
        }

        // Report the resume point immediately: a download that picks up at 80%
        // must not print 0%.
        on_progress(part.offset(), total);

        while let Some(chunk) = source.next_chunk().await.map_err(Failure::transient)? {
            let arriving = part.offset() + chunk.len() as u64;
            if arriving > MAX_ARTIFACT_BYTES {
                // Dropping the handle first keeps the cleanup working on Windows.
                drop(part);
                let _ = std::fs::remove_file(&self.part);
                return Err(Failure::permanent(
                    InstallError::Download(format!(
                        "Aborting {}: exceeded the {} byte download limit",
                        self.url, MAX_ARTIFACT_BYTES
                    ))
                    .into(),
                ));
            }
            part.append(&chunk).map_err(Failure::transient)?;
            on_progress(part.offset(), total);
        }

        let (length, digest) = part.seal().map_err(Failure::transient)?;

        // A body shorter than the length these headers promised is a truncation,
        // and a truncation is exactly what a resume fixes, so this is transient,
        // and the error only surfaces once the attempts run out.
        match (self.expected_size, self.expected_size.or(total)) {
            (Some(expected), _) if length != expected => {
                return Err(Failure::transient(
                    InstallError::Download(format!(
                        "Size mismatch for {}: the manifest says {} bytes, {} arrived",
                        self.url, expected, length
                    ))
                    .into(),
                ));
            }
            (None, Some(expected)) if length != expected => {
                return Err(Failure::transient(
                    InstallError::Download(format!(
                        "Truncated download from {}: got {} of {} bytes",
                        self.url, length, expected
                    ))
                    .into(),
                ));
            }
            _ => {}
        }

        self.publish(&digest)
    }

    /// Check the streamed digest, then rename the `.part` into place.
    fn publish(&self, digest: &str) -> Result<(), Failure> {
        if let Some(expected) = self.expected_sha256 {
            if let Err(e) = check_digest(digest, expected, self.destination) {
                // The bytes on disk are not the bytes NVIDIA published. Keeping
                // them would invite a later run to resume from them, so both the
                // part file and the destination go.
                let _ = std::fs::remove_file(&self.part);
                let _ = std::fs::remove_file(self.destination);
                return Err(Failure::permanent(e));
            }
        } else {
            tracing::warn!(
                "No checksum published for {}; integrity is protected by TLS only",
                self.url
            );
        }

        // Permanent on purpose. The bytes are already complete, and a retry would
        // ask for `Range: bytes=<full length>-`, get a 416, and throw the whole
        // download away to start over. Failing leaves the `.part` intact for the
        // next run.
        rename_into_place(&self.part, self.destination).map_err(Failure::permanent)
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
    fn a_destination_that_already_matches_is_complete() {
        let path = temp_file("complete", b"abc");
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

        assert!(PackageDownloader::complete_at(&path, Some(digest), Some(3)));
        // Case-insensitive, like every other digest comparison here.
        assert!(PackageDownloader::complete_at(
            &path,
            Some(&digest.to_uppercase()),
            None
        ));
        // A size the file does not have is a mismatch, not a detail.
        assert!(!PackageDownloader::complete_at(
            &path,
            Some(digest),
            Some(4)
        ));
        // A different digest means these are not the bytes.
        assert!(!PackageDownloader::complete_at(
            &path,
            Some(&"0".repeat(64)),
            Some(3)
        ));
        // Nothing to check against: fetch it.
        assert!(!PackageDownloader::complete_at(&path, None, Some(3)));
        // A file that is not there is not complete.
        let _ = std::fs::remove_file(&path);
        assert!(!PackageDownloader::complete_at(
            &path,
            Some(digest),
            Some(3)
        ));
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

    /// A minimal image is exactly the case this probe exists for, and every part
    /// of it is a filesystem fact, so the test can build those facts.
    #[test]
    fn an_empty_or_dangling_bundle_counts_as_no_bundle() {
        let good = temp_file("ca_good", b"-----BEGIN CERTIFICATE-----\n");
        let empty = temp_file("ca_empty", b"");

        assert!(bundle_is_usable(&good), "a non-empty file is a bundle");
        assert!(
            !bundle_is_usable(&empty),
            "an empty placeholder cannot verify anything, and a zero-byte file is what a failed install leaves behind"
        );
        assert!(
            !bundle_is_usable(&std::env::temp_dir().join("cudamgr_dl_no_such_bundle")),
            "a missing path is not a bundle"
        );

        // A dangling symlink is how Alpine ships /etc/ssl/cert.pem before
        // ca-certificates-bundle is installed.
        let link = std::env::temp_dir().join(format!("cudamgr_dl_dangling_{}", std::process::id()));
        let _ = std::fs::remove_file(&link);
        #[cfg(unix)]
        std::os::unix::fs::symlink(std::env::temp_dir().join("cudamgr_dl_nope"), &link)
            .expect("create dangling symlink");
        #[cfg(unix)]
        assert!(
            !bundle_is_usable(&link),
            "a dangling symlink is not a bundle"
        );

        let _ = std::fs::remove_file(&good);
        let _ = std::fs::remove_file(&empty);
        let _ = std::fs::remove_file(&link);
    }

    /// The hint has to be silent on a healthy machine: a wrong "install
    /// ca-certificates" sends the user after the wrong problem.
    #[test]
    fn the_trust_store_probe_finds_any_usable_candidate() {
        let good = temp_file("ca_candidate", b"cert");
        let empty = temp_file("ca_candidate_empty", b"");
        let missing = std::env::temp_dir().join("cudamgr_dl_missing_candidate");
        let good_s = good.to_string_lossy().into_owned();
        let empty_s = empty.to_string_lossy().into_owned();
        let missing_s = missing.to_string_lossy().into_owned();

        // Nothing readable anywhere.
        assert!(
            trust_store_is_empty_with(None, &[missing_s.as_str(), empty_s.as_str()]),
            "no usable candidate means the store is empty"
        );

        // One usable candidate is enough, even when others are broken.
        assert!(
            !trust_store_is_empty_with(None, &[missing_s.as_str(), good_s.as_str()]),
            "one readable bundle means TLS has something to verify against"
        );

        // SSL_CERT_FILE pointing at nothing does not rescue the machine, and
        // pointing at a real file does even when every default path is missing.
        assert!(
            trust_store_is_empty_with(Some(&missing), &[missing_s.as_str()]),
            "an SSL_CERT_FILE that does not exist cannot be read"
        );
        assert!(
            !trust_store_is_empty_with(Some(&good), &[missing_s.as_str()]),
            "SSL_CERT_FILE is how a read-only container is handed a bundle"
        );

        let _ = std::fs::remove_file(&good);
        let _ = std::fs::remove_file(&empty);
    }
}

/// Resumable-transfer tests. None of them open a socket: the byte source is a
/// script, so a dropped connection, a 200 in answer to a ranged request and a
/// `Content-Range` that starts in the wrong place are all ordinary inputs.
#[cfg(test)]
mod resume_tests {
    use super::*;

    const URL: &str = "https://example.invalid/compute/cuda/redist/archive.tar.xz";

    /// One step of a scripted response body.
    enum Step {
        Chunk(Vec<u8>),
        Fail(&'static str),
    }

    struct Scripted {
        steps: std::vec::IntoIter<Step>,
    }

    impl ChunkSource for Scripted {
        async fn next_chunk(&mut self) -> CudaMgrResult<Option<Vec<u8>>> {
            match self.steps.next() {
                None => Ok(None),
                Some(Step::Chunk(bytes)) => Ok(Some(bytes)),
                Some(Step::Fail(message)) => {
                    Err(InstallError::Download(message.to_string()).into())
                }
            }
        }
    }

    fn scripted(steps: Vec<Step>) -> Scripted {
        Scripted {
            steps: steps.into_iter(),
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("cudamgr_resume_{}_{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        format!("{:x}", hasher.finalize())
    }

    fn head(status: u16, content_length: Option<u64>, content_range: Option<&str>) -> ResponseHead {
        ResponseHead {
            status,
            content_length,
            content_range: content_range.and_then(parse_content_range),
        }
    }

    /// `content_range` for a body that starts at `start` and ends at `end` of a
    /// `total` byte artifact.
    fn range(start: u64, end: u64, total: u64) -> String {
        format!("bytes {}-{}/{}", start, end, total)
    }

    #[tokio::test]
    async fn a_fresh_download_writes_part_then_renames_on_success() {
        let dir = temp_dir("fresh");
        let destination = dir.join("cuda_nvcc.tar.xz");
        let part = part_path(&destination);
        let body = b"the entire artifact, in two chunks".to_vec();
        let digest = sha256_hex(&body);

        let transfer = Transfer::new(URL, &destination, Some(&digest), Some(body.len() as u64), 0);
        let mut source = scripted(vec![
            Step::Chunk(body[..10].to_vec()),
            Step::Chunk(body[10..].to_vec()),
        ]);

        // Only the `.part` file may exist while bytes are being written: that is
        // the whole guarantee the final path carries.
        let mut saw_part_without_destination = false;
        {
            let mut on_progress = |done: u64, _total: Option<u64>| {
                if done > 0 && part.exists() && !destination.exists() {
                    saw_part_without_destination = true;
                }
            };
            transfer
                .run(
                    &head(200, Some(body.len() as u64), None),
                    &mut source,
                    &mut on_progress,
                )
                .await
                .expect("a fresh download should succeed");
        }

        assert!(
            saw_part_without_destination,
            "bytes must land in {} first",
            part.display()
        );
        assert!(
            !part.exists(),
            "the part file must be gone after the rename"
        );
        assert_eq!(std::fs::read(&destination).expect("destination"), body);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_resumed_download_hashes_the_existing_prefix() {
        let dir = temp_dir("resume");
        let destination = dir.join("cudnn.tar.xz");
        let part = part_path(&destination);
        let body = b"a partial file resumed from byte eleven".to_vec();
        let split = 11;
        std::fs::write(&part, &body[..split]).expect("seed the part file");

        // The digest is of the *whole* file, so this only passes when the eleven
        // bytes already on disk were fed to the hasher before the new ones.
        let digest = sha256_hex(&body);
        let transfer = Transfer::new(
            URL,
            &destination,
            Some(&digest),
            Some(body.len() as u64),
            split as u64,
        );
        let mut source = scripted(vec![Step::Chunk(body[split..].to_vec())]);
        transfer
            .run(
                &head(
                    206,
                    Some((body.len() - split) as u64),
                    Some(&range(
                        split as u64,
                        body.len() as u64 - 1,
                        body.len() as u64,
                    )),
                ),
                &mut source,
                &mut |_, _| {},
            )
            .await
            .expect("a resumed download must verify as the whole file");

        assert_eq!(std::fs::read(&destination).expect("destination"), body);
        assert!(!part.exists(), "the part file is renamed into place");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_resumed_download_whose_prefix_is_wrong_fails_verification() {
        let dir = temp_dir("resume_bad_prefix");
        let destination = dir.join("cudnn.tar.xz");
        let part = part_path(&destination);
        let body = b"the published artifact".to_vec();
        // A prefix from a different (or corrupted) download.
        std::fs::write(&part, b"not the published").expect("seed the part file");

        let published = sha256_hex(&body);
        let transfer = Transfer::new(
            URL,
            &destination,
            Some(&published),
            Some(body.len() as u64),
            17,
        );
        let mut source = scripted(vec![Step::Chunk(body[17..].to_vec())]);
        let err = transfer
            .run(
                &head(
                    206,
                    Some((body.len() - 17) as u64),
                    Some(&range(17, body.len() as u64 - 1, body.len() as u64)),
                ),
                &mut source,
                &mut |_, _| {},
            )
            .await
            .expect_err("a wrong prefix must fail the digest check");
        assert_eq!(err.kind, FailureKind::Permanent);
        assert!(err.error.to_string().contains("Checksum mismatch"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_interrupted_transfer_leaves_the_bytes_it_received() {
        let dir = temp_dir("interrupted");
        let destination = dir.join("archive.tar.xz");
        let part = part_path(&destination);
        let body = b"the connection drops halfway through".to_vec();

        let transfer = Transfer::new(URL, &destination, None, None, 0);
        let mut source = scripted(vec![
            Step::Chunk(body[..12].to_vec()),
            Step::Fail("connection reset by peer"),
        ]);
        let err = transfer
            .run(
                &head(200, Some(body.len() as u64), None),
                &mut source,
                &mut |_, _| {},
            )
            .await
            .expect_err("a dropped connection must fail the attempt");

        assert_eq!(
            err.kind,
            FailureKind::Transient,
            "a reset connection is worth retrying"
        );
        assert!(
            !destination.exists(),
            "an incomplete transfer must never appear at the destination"
        );
        assert_eq!(
            std::fs::read(&part).expect("part file survives"),
            body[..12],
            "the bytes received so far stay on disk for the retry"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_200_answer_to_a_ranged_request_restarts_from_zero() {
        let dir = temp_dir("restart_200");
        let destination = dir.join("archive.tar.xz");
        let part = part_path(&destination);
        let body = b"the whole artifact".to_vec();
        let stale = b"stale bytes from a different run".to_vec();
        std::fs::write(&part, &stale).expect("seed the part file");

        // The server ignored `Range` and is sending everything. Appending it
        // would leave the stale prefix in front and the digest would fail.
        let published = sha256_hex(&body);
        let transfer = Transfer::new(
            URL,
            &destination,
            Some(&published),
            Some(body.len() as u64),
            stale.len() as u64,
        );
        let mut source = scripted(vec![Step::Chunk(body.clone())]);
        transfer
            .run(
                &head(200, Some(body.len() as u64), None),
                &mut source,
                &mut |_, _| {},
            )
            .await
            .expect("a server without range support must still produce a correct file");

        assert_eq!(std::fs::read(&destination).expect("destination"), body);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_content_range_that_starts_at_zero_restarts_from_zero() {
        let dir = temp_dir("restart_range");
        let destination = dir.join("archive.tar.xz");
        let part = part_path(&destination);
        let body = b"the whole artifact".to_vec();
        let stale = b"stale".to_vec();
        std::fs::write(&part, &stale).expect("seed the part file");

        // A 206 whose start is 0 is a full body however it was labelled.
        let published = sha256_hex(&body);
        let transfer = Transfer::new(
            URL,
            &destination,
            Some(&published),
            Some(body.len() as u64),
            stale.len() as u64,
        );
        let mut source = scripted(vec![Step::Chunk(body.clone())]);
        transfer
            .run(
                &head(
                    206,
                    Some(body.len() as u64),
                    Some(&range(0, body.len() as u64 - 1, body.len() as u64)),
                ),
                &mut source,
                &mut |_, _| {},
            )
            .await
            .expect("a body that starts at zero is written from zero");

        assert_eq!(std::fs::read(&destination).expect("destination"), body);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_content_range_that_starts_elsewhere_is_discarded_rather_than_appended() {
        let dir = temp_dir("unplaceable");
        let destination = dir.join("archive.tar.xz");
        let part = part_path(&destination);
        std::fs::write(&part, b"stale").expect("seed the part file");

        // We asked from byte 5 and the server sent bytes from 2. Those bytes
        // belong nowhere in the artifact, and writing them at 5 would be silent
        // corruption: the prefix goes and the next attempt starts over.
        let published = "0".repeat(64);
        let transfer = Transfer::new(URL, &destination, Some(&published), Some(20), 5);
        let mut source = scripted(vec![Step::Chunk(b"0123456789abcdefghij".to_vec())]);
        let err = transfer
            .run(
                &head(206, Some(18), Some(&range(2, 19, 20))),
                &mut source,
                &mut |_, _| {},
            )
            .await
            .expect_err("a body we cannot place must not be written");

        assert_eq!(err.kind, FailureKind::Transient);
        assert!(!part.exists(), "the unsettled prefix is discarded");
        assert!(!destination.exists(), "and nothing reaches the destination");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_digest_mismatch_deletes_the_part_and_the_destination() {
        let dir = temp_dir("mismatch");
        let destination = dir.join("archive.tar.xz");
        let part = part_path(&destination);
        std::fs::write(&destination, b"an older artifact").expect("seed the destination");
        std::fs::write(&part, b"partial bytes").expect("seed the part file");

        // Bytes arrive that are not the published artifact.
        let wrong = b"elsewhere these are not the bytes".to_vec();
        let published = sha256_hex(b"the real artifact");
        let transfer = Transfer::new(URL, &destination, Some(&published), None, 13);
        let mut source = scripted(vec![Step::Chunk(wrong.clone())]);
        let err = transfer
            .run(
                &head(
                    206,
                    Some(wrong.len() as u64),
                    Some(&range(
                        13,
                        13 + wrong.len() as u64 - 1,
                        13 + wrong.len() as u64,
                    )),
                ),
                &mut source,
                &mut |_, _| {},
            )
            .await
            .expect_err("a digest mismatch must fail");

        assert_eq!(
            err.kind,
            FailureKind::Permanent,
            "a mismatch is not retried"
        );
        assert!(
            err.error.to_string().contains("Checksum mismatch"),
            "{:?}",
            err.error
        );
        assert!(
            !part.exists(),
            "bytes that failed verification must not survive to be resumed from"
        );
        assert!(
            !destination.exists(),
            "the destination must not survive a failed verification either"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn progress_is_reported_from_the_existing_offset() {
        let dir = temp_dir("progress");
        let destination = dir.join("cudnn.tar.xz");
        let part = part_path(&destination);
        let body = b"resumed at eleven bytes".to_vec();
        let split = 11;
        std::fs::write(&part, &body[..split]).expect("seed the part file");

        let published = sha256_hex(&body);
        let transfer = Transfer::new(
            URL,
            &destination,
            Some(&published),
            Some(body.len() as u64),
            split as u64,
        );
        let mut source = scripted(vec![Step::Chunk(body[split..].to_vec())]);

        let mut reports: Vec<(u64, Option<u64>)> = Vec::new();
        {
            let mut on_progress = |done: u64, total: Option<u64>| reports.push((done, total));
            transfer
                .run(
                    &head(
                        206,
                        Some((body.len() - split) as u64),
                        Some(&range(
                            split as u64,
                            body.len() as u64 - 1,
                            body.len() as u64,
                        )),
                    ),
                    &mut source,
                    &mut on_progress,
                )
                .await
                .expect("a resumed download should succeed");
        }

        assert_eq!(
            reports.first().copied(),
            Some((split as u64, Some(body.len() as u64))),
            "a resumed download reports the bytes it already has, not 0%"
        );
        assert_eq!(
            reports.last().copied(),
            Some((body.len() as u64, Some(body.len() as u64)))
        );
        assert!(
            reports.windows(2).all(|pair| pair[0].0 <= pair[1].0),
            "progress must not go backwards: {reports:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_expected_size_the_server_contradicts_is_a_hard_error() {
        let dir = temp_dir("size");
        let destination = dir.join("archive.tar.xz");
        let part = part_path(&destination);
        std::fs::write(&part, b"partial").expect("seed the part file");

        let transfer = Transfer::new(URL, &destination, None, Some(100), 7);
        let mut source = scripted(vec![Step::Chunk(b"x".repeat(93))]);
        let err = transfer
            .run(
                &head(206, Some(93), Some(&range(7, 99, 120))),
                &mut source,
                &mut |_, _| {},
            )
            .await
            .expect_err("a manifest size the server contradicts must fail");

        assert_eq!(err.kind, FailureKind::Permanent);
        assert!(
            err.error.to_string().contains("Size mismatch"),
            "{:?}",
            err.error
        );
        assert!(
            !part.exists(),
            "bytes that cannot be the artifact are removed"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_range_without_a_total_still_knows_the_artifact_length() {
        let dir = temp_dir("no_total");
        let destination = dir.join("archive.tar.xz");
        let part = part_path(&destination);
        let body = b"eleven byte".to_vec();
        // A stale prefix that the response explicitly does not continue.
        let stale = b"stale!!".to_vec();
        std::fs::write(&part, &stale).expect("seed the part file");

        // `bytes 0-10/*` names its last byte but no total. The artifact is
        // therefore 11 bytes, not `existing + body`; getting that wrong would
        // reject a perfectly good response as a size mismatch.
        let published = sha256_hex(&body);
        let transfer = Transfer::new(
            URL,
            &destination,
            Some(&published),
            Some(body.len() as u64),
            stale.len() as u64,
        );
        let mut source = scripted(vec![Step::Chunk(body.clone())]);
        transfer
            .run(
                &head(
                    206,
                    Some(body.len() as u64),
                    Some(&format!("bytes 0-{}/*", body.len() - 1)),
                ),
                &mut source,
                &mut |_, _| {},
            )
            .await
            .expect("a range without a total still implies an artifact length");

        assert_eq!(std::fs::read(&destination).expect("destination"), body);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- pure helpers -------------------------------------------------------

    #[test]
    fn the_part_file_sits_beside_the_destination() {
        assert_eq!(
            part_path(Path::new("/home/u/.cudamgr/cache/cuda_nvcc.tar.xz")),
            Path::new("/home/u/.cudamgr/cache/cuda_nvcc.tar.xz.part")
        );
        // A bare file name and a name with several dots both keep every segment.
        assert_eq!(
            part_path(Path::new("archive.tar.xz")),
            Path::new("archive.tar.xz.part")
        );
        assert_ne!(
            part_path(Path::new("a.tar.xz")),
            Path::new("a.tar.part"),
            "the suffix is appended, never substituted for the extension"
        );
    }

    #[test]
    fn the_range_header_only_exists_when_there_is_something_to_resume() {
        assert_eq!(range_header_value(0), None);
        assert_eq!(range_header_value(1).as_deref(), Some("bytes=1-"));
        assert_eq!(
            range_header_value(3 * 1024 * 1024 * 1024).as_deref(),
            Some("bytes=3221225472-")
        );
    }

    #[test]
    fn a_content_range_is_parsed_into_the_bytes_it_describes() {
        assert_eq!(
            parse_content_range("bytes 100-199/1234"),
            Some(ContentRange {
                start: 100,
                end: 199,
                total: Some(1234)
            })
        );
        assert_eq!(
            parse_content_range("bytes 0-0/1"),
            Some(ContentRange {
                start: 0,
                end: 0,
                total: Some(1)
            })
        );
        // An unknown total is still a usable range.
        assert_eq!(
            parse_content_range("bytes 100-199/*"),
            Some(ContentRange {
                start: 100,
                end: 199,
                total: None
            })
        );
        // Unit case and surrounding spaces are not semantic.
        assert_eq!(
            parse_content_range("  BYTES 5-9/10  ").map(|range| range.start),
            Some(5)
        );
    }

    #[test]
    fn a_content_range_that_cannot_be_trusted_is_rejected() {
        for raw in [
            "",
            "   ",
            "bytes",
            "bytes */1234",
            "bytes 0-9",
            "bytes 0-9/x",
            "items 0-9/10",
            "bytes0-9/10",
            "bytes 9-0/10",
            "bytes -9/10",
            "bytes 0-/10",
            "garbage",
            // A range that extends past the representation it describes.
            "bytes 0-10/10",
        ] {
            assert_eq!(parse_content_range(raw), None, "{raw:?} must be rejected");
        }
    }

    #[test]
    fn a_partial_body_only_appends_when_its_start_matches_the_part_file() {
        let resume = head(206, Some(900), Some(&range(100, 999, 1000)));
        assert_eq!(placement(&resume, 100), Placement::Resume);

        // Range ignored: the body is the whole artifact, so discard the prefix.
        assert_eq!(
            placement(&head(200, Some(1000), None), 100),
            Placement::Restart
        );
        assert_eq!(
            placement(&head(200, Some(1000), None), 0),
            Placement::Restart
        );

        // A 206 that starts at zero is a full body too.
        let from_zero = head(206, Some(1000), Some(&range(0, 999, 1000)));
        assert_eq!(placement(&from_zero, 100), Placement::Restart);

        // A range we did not ask for, or one we cannot parse, is unplaceable.
        let wrong_start = head(206, Some(998), Some(&range(2, 999, 1000)));
        assert_eq!(placement(&wrong_start, 100), Placement::Unusable);
        let unparsable = head(206, Some(900), Some("bytes */1000"));
        assert_eq!(placement(&unparsable, 100), Placement::Unusable);
        assert_eq!(placement(&head(404, None, None), 100), Placement::Unusable);
    }

    #[test]
    fn a_server_error_is_retried_and_a_missing_artifact_is_not() {
        for status in [500u16, 502, 503, 504, 408, 429] {
            let status = reqwest::StatusCode::from_u16(status).expect("known status");
            assert_eq!(
                status_failure(status, URL).kind,
                FailureKind::Transient,
                "{status} is worth another attempt"
            );
        }
        for status in [400u16, 401, 403, 404, 410] {
            let status = reqwest::StatusCode::from_u16(status).expect("known status");
            assert_eq!(
                status_failure(status, URL).kind,
                FailureKind::Permanent,
                "{status} will not change on a retry"
            );
        }
        assert!(status_failure(reqwest::StatusCode::NOT_FOUND, URL)
            .error
            .to_string()
            .contains("HTTP 404"));
    }

    #[test]
    fn repeated_attempts_wait_longer_each_time() {
        let first = retry_backoff(1);
        let second = retry_backoff(2);
        assert_eq!(first, RETRY_BACKOFF_BASE);
        assert!(second > first, "backoff must grow");
        assert!(
            second <= Duration::from_secs(2),
            "a retry delay must stay short enough to sit through"
        );
    }

    #[test]
    fn a_part_file_beyond_the_size_cap_is_not_resumed_into() {
        let dir = temp_dir("oversized_part");
        let part = dir.join("archive.tar.xz.part");
        let file = File::create(&part).expect("create part");
        // Sparse: the length is what matters, not the disk usage.
        file.set_len(MAX_ARTIFACT_BYTES + 1).expect("extend");
        drop(file);

        assert_eq!(resumable_bytes(&part), 0);
        assert!(!part.exists(), "an impossible prefix is discarded");
        assert_eq!(resumable_bytes(&dir.join("absent.part")), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_proxy_password_never_reaches_the_terminal() {
        // The value itself is worth printing, the password is not: a proxy URL with
        // credentials gets pasted into issues and screenshots, and the user has no
        // idea it was in there.
        let (shown, had) = redact_proxy_url("http://alice:s3cret@corp-proxy:3128");
        assert_eq!(shown, "http://corp-proxy:3128");
        assert!(
            had,
            "the caller must be able to say credentials were hidden"
        );
        assert!(!shown.contains("s3cret"));
        assert!(!shown.contains("alice"));

        // A password may contain `@`, so the last separator is the one that counts.
        let (shown, had) = redact_proxy_url("http://alice:p@ss@corp-proxy:3128");
        assert_eq!(shown, "http://corp-proxy:3128");
        assert!(had);
    }

    #[test]
    fn a_plain_proxy_url_is_shown_unchanged() {
        let (shown, had) = redact_proxy_url("http://127.0.0.1:3128");
        assert_eq!(shown, "http://127.0.0.1:3128");
        assert!(!had);

        // No scheme, as some environments set these to `host:port`.
        let (shown, had) = redact_proxy_url("  corp-proxy:3128  ");
        assert_eq!(shown, "corp-proxy:3128");
        assert!(!had);

        // A path is not part of the proxy address and only makes the line longer.
        let (shown, _) = redact_proxy_url("http://corp-proxy:3128/some/path");
        assert_eq!(shown, "http://corp-proxy:3128");
    }

    #[test]
    fn proxy_precedence_matches_what_the_binary_did() {
        // Measured against the released binary, not assumed: HTTPS_PROXY applies to
        // https, ALL_PROXY is the fallback, HTTP_PROXY is irrelevant for https.
        let env = |pairs: Vec<(&'static str, &'static str)>| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.to_string())
            }
        };

        let setting = https_proxy_from(env(vec![("HTTPS_PROXY", "http://upper:1")]));
        assert_eq!(setting.expect("https wins").source, "HTTPS_PROXY");

        let setting = https_proxy_from(env(vec![("https_proxy", "http://lower:1")]));
        assert_eq!(
            setting.expect("lowercase is honoured").source,
            "https_proxy"
        );

        let setting = https_proxy_from(env(vec![("ALL_PROXY", "http://all:1")]));
        assert_eq!(
            setting.expect("all_proxy is the fallback").source,
            "ALL_PROXY"
        );

        assert!(
            https_proxy_from(env(vec![("HTTP_PROXY", "http://plain:1")])).is_none(),
            "HTTP_PROXY does not apply to https, and saying otherwise would send the user to the wrong variable"
        );

        // Windows CI used to run with `HTTPS_PROXY` present but empty; an empty
        // value means "not configured", not "proxy at the empty address".
        assert!(https_proxy_from(env(vec![("HTTPS_PROXY", "   ")])).is_none());
        assert!(https_proxy_from(env(vec![])).is_none());

        // Precedence, not merely presence: both set, the https one is used.
        let setting = https_proxy_from(env(vec![
            ("ALL_PROXY", "http://all:1"),
            ("HTTPS_PROXY", "http://upper:1"),
        ]));
        assert_eq!(setting.expect("configured").shown, "http://upper:1");
    }
}
