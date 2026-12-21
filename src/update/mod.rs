//! Replace this binary with a newer release.
//!
//! Without this, a fix reaches only the people who remember the `curl | sh` line and
//! re-run it. That is a small number, and it means a bug like the PowerShell hook that
//! did not parse stays alive in the wild long after it is fixed here.
//!
//! The rules are the ones the installer already follows, because a second code path that
//! verifies differently is a second chance to get it wrong:
//!
//! - Resolve `/releases/latest` by redirect first, the API second. The API allows 60
//!   anonymous requests an hour, which a CI fleet exhausts; the redirect does not.
//! - The checksum is mandatory. `SHA256SUMS` must have a line whose *second field* is
//!   exactly this asset's name, so `…-musl.tar.gz` can never satisfy `…-musl`.
//! - Write next to the current binary and rename, so a half-written download cannot
//!   leave a machine with no `cudamgr` at all.
//!
//! What it does not do: touch a binary it cannot write. A copy in `/usr/local/bin` owned
//! by root says so and tells you to re-run the installer, rather than failing at the last
//! step with a permission error after a 5 MB download.

use std::io::Write;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::{CudaMgrError, CudaMgrResult, InstallError};

pub mod signature;

const REPO: &str = "cudamgr/cudamgr";

/// Where the assets for a tag come from.
///
/// `CUDAMGR_BASE_URL` overrides it, the same variable and the same meaning as in
/// `install.sh`: a mirror is allowed to change where the bytes come from, never whether
/// they are verified. It is also the seam the test suite uses to point the updater at a
/// local server, which is the only way to prove offline that a bad digest is refused.
pub fn base_for(tag: &str) -> String {
    match std::env::var("CUDAMGR_BASE_URL") {
        Ok(base) if !base.trim().is_empty() => base.trim_end_matches('/').to_string(),
        _ => format!("https://github.com/{}/releases/download/{}", REPO, tag),
    }
}

/// The client for a download, allowing cleartext only to this machine.
///
/// `build_client()` sets `https_only(true)`, and that is the rule everywhere else. A
/// mirror on loopback is the one place it is wrong: a test server, or a sidecar serving a
/// release to an air-gapped job, has no certificate to present, and the bytes are still
/// checked against the digest in the same directory.
///
/// The trust boundary is worth stating plainly: a custom mirror supplies both the bytes
/// and the digests, so the checksum protects against corruption and truncation, not
/// against a hostile mirror. The default path, GitHub over TLS, is the authenticity
/// boundary.
fn client_for(base: &str) -> CudaMgrResult<reqwest::Client> {
    let loopback = base.starts_with("http://127.0.0.1")
        || base.starts_with("http://localhost")
        || base.starts_with("http://[::1]");
    if !loopback {
        return crate::install::downloader::build_client();
    }
    reqwest::Client::builder()
        .user_agent(concat!("cudamgr/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(10))
        .read_timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| download_error(format!("could not build the update client: {}", e)))
}

/// A tag to update to instead of asking which one is newest.
///
/// `CUDAMGR_VERSION`, again matching `install.sh`. A pinned tag skips the network round
/// trip that names the release, which is what makes the update testable offline and what
/// an air-gapped mirror needs.
fn pinned_tag() -> Option<String> {
    std::env::var("CUDAMGR_VERSION")
        .ok()
        .map(|tag| tag.trim().to_string())
        .filter(|tag| !tag.is_empty())
}

/// Validate a release tag before it becomes a URL path.
///
/// The tag arrives from a person (`update --version`) or from an installer's
/// environment (`CUDAMGR_VERSION`), and it is joined onto a base URL. A value with a
/// slash or a `..` would choose a different path than the one meant, so the accepted
/// alphabet is exactly what a release tag uses: an optional `v`, then digits, letters,
/// dots and hyphens, and it must start with a digit.
pub fn validate_tag(tag: &str) -> CudaMgrResult<String> {
    let trimmed = tag.trim();
    let body = trimmed.strip_prefix('v').unwrap_or(trimmed);
    let starts_with_digit = body.chars().next().is_some_and(|c| c.is_ascii_digit());
    let alphabet = body
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if body.is_empty() || !starts_with_digit || !alphabet || body.contains("..") {
        return Err(CudaMgrError::Cli(format!(
            "'{}' is not a release tag. Use the tag as published, e.g. v0.9.0.",
            trimmed
        )));
    }
    Ok(format!("v{}", body))
}

/// The tag to update to: an explicit request first, then the installer's variable.
///
/// Both go through [`validate_tag`], because both end up in a URL path. An explicit
/// request that is malformed is an error the caller reports; a malformed environment
/// value is treated as absent, since the variable exists for scripts and installers
/// and a bad value there should not be able to fail a command that would otherwise
/// ask the network.
fn requested_tag(explicit: Option<&str>) -> CudaMgrResult<Option<String>> {
    match explicit {
        Some(tag) => validate_tag(tag).map(Some),
        None => Ok(pinned_tag().and_then(|tag| validate_tag(&tag).ok())),
    }
}
const REDIRECT_URL: &str = "https://github.com/cudamgr/cudamgr/releases/latest";
const API_URL: &str = "https://api.github.com/repos/cudamgr/cudamgr/releases/latest";

/// What a check found, before anything is downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub current: String,
    /// The version without its `v`, which is what a person reads and what compares.
    pub latest: Option<String>,
    /// The tag exactly as published (`v0.6.22`). Release asset URLs need the `v`; every
    /// human-facing string does not. Keeping both here is what stops the two being
    /// confused, which they were: the first end-to-end update asked GitHub for
    /// `releases/download/0.6.21/SHA256SUMS` and got a 404.
    pub tag: Option<String>,
    pub asset: Option<String>,
    pub update_available: bool,
    /// Why there is no answer, when there is none. A check that cannot reach the network
    /// must say so rather than report "up to date".
    pub problem: Option<String>,
}

/// What an update did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub current: String,
    pub latest: String,
    pub tag: String,
    pub update_available: bool,
    pub updated: bool,
    pub asset: String,
    pub path: PathBuf,
}

/// The release asset for a platform, named exactly as the release publishes it.
///
/// Only the targets the release workflow builds. An unknown pair returns `None` so the
/// caller can explain the situation instead of downloading a binary for the wrong CPU.
pub fn asset_for(os: &str, arch: &str) -> Option<String> {
    match (os, arch) {
        ("linux", "x86_64") => Some("cudamgr-x86_64-unknown-linux-musl".to_string()),
        ("linux", "aarch64") => Some("cudamgr-aarch64-unknown-linux-musl".to_string()),
        ("windows", "x86_64") => Some("cudamgr-x86_64-pc-windows-msvc.exe".to_string()),
        _ => None,
    }
}

/// This machine's asset, or `None` when no build exists for it.
pub fn asset_for_this_host() -> Option<String> {
    asset_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// Split a version into its numbers and whether it carries a pre-release suffix.
///
/// Hand written rather than a `semver` dependency because the only versions here are
/// `MAJOR.MINOR.PATCH` with an optional `-rc.N`, and the comparison rule we need is
/// narrow: `0.6.10` is newer than `0.6.9`, and `0.6.22-rc.1` is older than `0.6.22`.
fn parse_version(version: &str) -> Option<(Vec<u64>, bool)> {
    let trimmed = version.trim().trim_start_matches('v');
    if trimmed.is_empty() {
        return None;
    }
    let (base, suffix) = match trimmed.split_once(['-', '+']) {
        Some((base, rest)) => (base, !rest.is_empty()),
        None => (trimmed, false),
    };
    let mut numbers = Vec::new();
    for part in base.split('.') {
        numbers.push(part.parse::<u64>().ok()?);
    }
    if numbers.is_empty() {
        return None;
    }
    Some((numbers, suffix))
}

/// Is `latest` newer than `current`?
///
/// A pre-release is older than the release it leads to: `0.6.22-rc.1` < `0.6.22`. The
/// reverse never happens, because `/releases/latest` never resolves to a pre-release;
/// this rule exists so a maintainer running an `-rc` build is offered the final one.
pub fn is_newer(current: &str, latest: &str) -> bool {
    let (Some((current_numbers, current_suffix)), Some((latest_numbers, latest_suffix))) =
        (parse_version(current), parse_version(latest))
    else {
        return false;
    };
    let width = current_numbers.len().max(latest_numbers.len());
    for index in 0..width {
        let a = current_numbers.get(index).copied().unwrap_or(0);
        let b = latest_numbers.get(index).copied().unwrap_or(0);
        if b != a {
            return b > a;
        }
    }
    // Same numbers: the one without a pre-release suffix is newer.
    current_suffix && !latest_suffix
}

/// The digest `SHA256SUMS` lists for `asset`, or `None` when it has no line for it.
///
/// The comparison is on the whole second field. `install.sh` does the same with
/// `awk '$2 == want'`, and the reason is a real trap: a prefix match would accept the
/// tarball's digest for the bare binary, which is a different file.
pub fn checksum_for(sums: &str, asset: &str) -> Option<String> {
    for line in sums.lines() {
        let mut fields = line.split_whitespace();
        let Some(digest) = fields.next() else {
            continue;
        };
        let Some(name) = fields.next() else { continue };
        if name == asset && digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(digest.to_ascii_lowercase());
        }
    }
    None
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{:02x}", byte));
    }
    out
}

fn download_error(message: String) -> CudaMgrError {
    CudaMgrError::Install(InstallError::Download(message))
}

/// Resolve the newest stable tag, by redirect first and the API second.
pub async fn latest_tag(client: &reqwest::Client) -> CudaMgrResult<String> {
    // `build_client()` follows redirects, which is right for artifacts and useless here:
    // the answer *is* the Location header. A no-redirect probe is a second client, and
    // that is cheaper than asking every caller to care.
    let probe = reqwest::Client::builder()
        .user_agent(concat!("cudamgr/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| download_error(format!("could not build the update client: {}", e)))?;

    let redirect_problem = match probe.get(REDIRECT_URL).send().await {
        Ok(response) => match response.headers().get("location") {
            Some(location) => {
                if let Some(tag) = location
                    .to_str()
                    .ok()
                    .and_then(|value| value.rsplit('/').next())
                    .filter(|tag| !tag.is_empty())
                {
                    return Ok(tag.to_string());
                }
                format!("the redirect named no tag ({})", response.status())
            }
            None => format!(
                "the redirect had no Location header ({})",
                response.status()
            ),
        },
        Err(e) => format!("the redirect could not be reached: {}", e),
    };

    let response = client
        .get(API_URL)
        .send()
        .await
        .map_err(|e| download_error(format!("could not reach the release list: {}", e)))?;
    if !response.status().is_success() {
        return Err(download_error(format!(
            "could not determine the latest release ({}; {}). Set CUDAMGR_BASE_URL and use install.sh if you are behind a proxy.",
            redirect_problem,
            response.status()
        )));
    }
    let body: serde_json::Value = response
        .json()
        .await
        .map_err(|e| download_error(format!("could not read the release list: {}", e)))?;
    body.get("tag_name")
        .and_then(|value| value.as_str())
        .map(|tag| tag.to_string())
        .ok_or_else(|| download_error("the release list has no tag_name".to_string()))
}

/// Answer "is there a newer one" without downloading a binary.
pub async fn check(current: &str) -> Check {
    check_with(current, None).await
}

/// `check`, with an optional explicit tag that skips the release lookup.
///
/// That is what an air-gapped site needs: with `CUDAMGR_BASE_URL` pointing at a local
/// copy of the release assets, naming the tag means no request to GitHub at all, and the
/// signature is still verified against the key compiled into this binary, so a mirror
/// can withhold an update but cannot forge one.
pub async fn check_with(current: &str, requested: Option<&str>) -> Check {
    let host_asset = asset_for_this_host();
    let mut check = Check {
        current: current.to_string(),
        latest: None,
        tag: None,
        asset: host_asset.clone(),
        update_available: false,
        problem: None,
    };

    if host_asset.is_none() {
        check.problem = Some(format!(
            "there is no published build for {}/{}; reinstall with install.sh",
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
        return check;
    }

    let client = match crate::install::downloader::build_client() {
        Ok(client) => client,
        Err(e) => {
            check.problem = Some(e.to_string());
            return check;
        }
    };
    let resolved = match requested_tag(requested) {
        Ok(Some(tag)) => Ok(tag),
        Ok(None) => latest_tag(&client).await,
        Err(error) => Err(error),
    };
    match resolved {
        Ok(tag) => {
            check.update_available = is_newer(current, &tag);
            check.latest = Some(tag.trim_start_matches('v').to_string());
            check.tag = Some(tag);
        }
        Err(e) => check.problem = Some(e.to_string()),
    }
    check
}

/// Download, verify and install the newest release over this binary.
///
/// `check_only` returns after the version comparison, which is what a script or a CI job
/// wants: no 5 MB download, no replacement, one JSON document either way.
pub async fn run(current: &str, check_only: bool) -> CudaMgrResult<Outcome> {
    run_with(current, check_only, None).await
}

/// `run`, with an explicit tag that skips the release lookup. See [`check_with`].
pub async fn run_with(
    current: &str,
    check_only: bool,
    requested: Option<&str>,
) -> CudaMgrResult<Outcome> {
    let found = check_with(current, requested).await;
    let (Some(latest), Some(tag), Some(asset)) =
        (found.latest.clone(), found.tag.clone(), found.asset.clone())
    else {
        return Err(download_error(found.problem.unwrap_or_else(|| {
            "could not determine the latest release".to_string()
        })));
    };
    let path = std::env::current_exe().map_err(CudaMgrError::Io)?;
    let outcome = Outcome {
        current: found.current.clone(),
        latest: latest.clone(),
        tag: tag.clone(),
        update_available: found.update_available,
        updated: false,
        asset: asset.clone(),
        path: path.clone(),
    };
    if check_only || !found.update_available {
        return Ok(outcome);
    }

    install_from(&base_for(&tag), &asset, &path).await?;
    Ok(Outcome {
        updated: true,
        ..outcome
    })
}

/// Download `asset` from `base`, verify it against that directory's `SHA256SUMS`, and put
/// it at `target`.
///
/// Separate from `run` because this is the part worth testing against a server that lies:
/// the version comparison above it is arithmetic, and the replacement below it is a file
/// operation, but "did we refuse bytes nobody signed for" is the one that decides whether
/// a self-updater is safe to ship.
pub async fn install_from(base: &str, asset: &str, target: &Path) -> CudaMgrResult<()> {
    let client = client_for(base)?;
    let sums = client
        .get(format!("{}/SHA256SUMS", base))
        .send()
        .await
        .map_err(|e| download_error(format!("could not fetch SHA256SUMS: {}", e)))?
        .error_for_status()
        .map_err(|e| download_error(format!("could not fetch SHA256SUMS: {}", e)))?
        .text()
        .await
        .map_err(|e| download_error(format!("could not read SHA256SUMS: {}", e)))?;

    // Before the digests are read, because a digest from an unverified file is a number
    // an attacker chose. This is the line that makes the rest of the function mean
    // something.
    verify_release(&client, base, sums.as_bytes()).await?;

    let expected = checksum_for(&sums, asset).ok_or_else(|| {
        download_error(format!(
            "{} has no entry for {}, so the download would be unverified",
            base, asset
        ))
    })?;

    let bytes = client
        .get(format!("{}/{}", base, asset))
        .send()
        .await
        .map_err(|e| download_error(format!("could not download {}: {}", asset, e)))?
        .error_for_status()
        .map_err(|e| download_error(format!("could not download {}: {}", asset, e)))?
        .bytes()
        .await
        .map_err(|e| download_error(format!("could not read {}: {}", asset, e)))?;

    let actual = hex(&Sha256::digest(&bytes));
    if actual != expected {
        return Err(download_error(format!(
            "checksum mismatch for {}\n  expected {}\n  actual   {}\nNothing was replaced.",
            asset, expected, actual
        )));
    }

    replace(target, &bytes)
}

/// Fetch `SHA256SUMS.sig` and check it against the trusted key.
///
/// Refuses when the signature is missing rather than warning: a release without one is
/// exactly the case this exists for, and an install path that continues anyway has only
/// added a suggestion. The message names the file, because the fix is on the server and
/// the person reading it may be the one running the mirror.
async fn verify_release(client: &reqwest::Client, base: &str, sums: &[u8]) -> CudaMgrResult<()> {
    let response = client
        .get(format!("{}/SHA256SUMS.sig", base))
        .send()
        .await
        .map_err(|e| download_error(format!("could not fetch SHA256SUMS.sig: {}", e)))?;

    let status = response.status();
    if !status.is_success() {
        return Err(download_error(format!(
            "could not fetch SHA256SUMS.sig (HTTP {}).\n\
             Every release from 0.7.0 is signed, and an unsigned release cannot be shown \
             to have come from cudamgr. Nothing was replaced.\n\
             A mirror has to carry the .sig files beside the assets.",
            status.as_u16()
        )));
    }

    let signature = response
        .bytes()
        .await
        .map_err(|e| download_error(format!("could not read SHA256SUMS.sig: {}", e)))?;

    if signature.len() as u64 > signature::SIZE_LIMIT {
        return Err(download_error(format!(
            "SHA256SUMS.sig is {} bytes, which is not a signature",
            signature.len()
        )));
    }

    signature::verify_sums(sums, &signature)
}

/// Replace `target` with `bytes`, or leave it untouched.
///
/// The new file is written beside the old one and renamed over it. Writing in place would
/// mean a failed download or a full disk leaves a truncated `cudamgr` behind, which a
/// version manager cannot recover from: the tool that would fix it is the file that is
/// gone.
fn replace(target: &Path, bytes: &[u8]) -> CudaMgrResult<()> {
    let dir = target
        .parent()
        .ok_or_else(|| download_error(format!("{} has no parent directory", target.display())))?;
    let temp = dir.join(format!(".cudamgr-update-{}", std::process::id()));

    let write = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    })();
    if let Err(e) = write {
        let _ = std::fs::remove_file(&temp);
        return Err(download_error(format!(
            "could not write the new binary next to {}: {}. If it is installed system wide, re-run install.sh with the right permissions.",
            target.display(),
            e
        )));
    }

    // Windows will not let a running executable be replaced, so the old one is moved
    // aside first. The leftover is deleted on the next update, when it is no longer in
    // use; failing to delete it is not worth failing an update over.
    #[cfg(windows)]
    let retired = {
        let retired = dir.join(format!(".cudamgr-old-{}", std::process::id()));
        std::fs::rename(target, &retired).map_err(|e| {
            let _ = std::fs::remove_file(&temp);
            download_error(format!(
                "could not move the running binary aside: {}. Re-run install.sh instead.",
                e
            ))
        })?;
        Some(retired)
    };

    if let Err(e) = std::fs::rename(&temp, target) {
        let _ = std::fs::remove_file(&temp);
        #[cfg(windows)]
        if let Some(retired) = retired {
            // Put the old one back rather than leave the user with nothing.
            let _ = std::fs::rename(&retired, target);
        }
        return Err(download_error(format!(
            "could not replace {}: {}",
            target.display(),
            e
        )));
    }

    #[cfg(windows)]
    if let Some(retired) = retired {
        let _ = std::fs::remove_file(retired);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tag becomes a URL path, so the accepted alphabet is the whole feature.
    #[test]
    fn a_release_tag_is_accepted_only_in_the_shape_releases_use() {
        assert_eq!(validate_tag("0.9.0").unwrap(), "v0.9.0");
        assert_eq!(validate_tag("v0.9.0").unwrap(), "v0.9.0");
        assert_eq!(validate_tag(" v0.10.0-rc.1 ").unwrap(), "v0.10.0-rc.1");

        for bad in [
            "",
            "v",
            "release",
            "v0.9.0/../../etc/passwd",
            "../v0.9.0",
            "v0..9",
            "v0 9 0",
            "0.9.0;rm -rf /",
            "v0.9.0?x=1",
        ] {
            assert!(
                validate_tag(bad).is_err(),
                "'{bad}' must not become a URL path"
            );
        }
    }

    #[test]
    fn versions_compare_numerically_not_lexically() {
        assert!(is_newer("0.6.9", "0.6.10"), "0.6.10 is newer than 0.6.9");
        assert!(!is_newer("0.6.10", "0.6.9"));
        assert!(is_newer("0.6.21", "0.7.0"));
        assert!(!is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("0.6.21", "0.6.21"), "equal is not newer");
    }

    #[test]
    fn a_prerelease_is_older_than_its_release() {
        assert!(is_newer("0.6.22-rc.1", "0.6.22"));
        assert!(
            !is_newer("0.6.22", "0.6.22-rc.1"),
            "a final is not older than its rc"
        );
        assert!(is_newer("0.6.21-rc.1", "0.6.22-rc.1"));
    }

    #[test]
    fn a_leading_v_and_short_versions_are_understood() {
        assert!(is_newer("v0.6.21", "v0.6.22"));
        assert!(is_newer("0.6", "0.6.1"));
        assert!(!is_newer("0.6.0", "0.6"));
        assert!(
            !is_newer("garbage", "0.6.22"),
            "an unparsable current is never upgraded blindly"
        );
    }

    #[test]
    fn assets_are_the_ones_the_release_publishes() {
        assert_eq!(
            asset_for("linux", "x86_64").unwrap(),
            "cudamgr-x86_64-unknown-linux-musl"
        );
        assert_eq!(
            asset_for("linux", "aarch64").unwrap(),
            "cudamgr-aarch64-unknown-linux-musl"
        );
        assert_eq!(
            asset_for("windows", "x86_64").unwrap(),
            "cudamgr-x86_64-pc-windows-msvc.exe"
        );
        assert!(asset_for("macos", "aarch64").is_none());
        assert!(
            asset_for_this_host().is_some(),
            "the host we test on is published"
        );
    }

    #[test]
    fn a_checksum_line_matches_the_whole_name_only() {
        let sums = "\
aaaa1111bbbb2222cccc3333dddd4444eeee5555ffff6666aaaa7777bbbb8888  cudamgr-x86_64-unknown-linux-musl.tar.gz
1111aaaa2222bbbb3333cccc4444dddd5555eeee6666ffff7777aaaa8888bbbb  cudamgr-x86_64-unknown-linux-musl
";
        assert_eq!(
            checksum_for(sums, "cudamgr-x86_64-unknown-linux-musl").unwrap(),
            "1111aaaa2222bbbb3333cccc4444dddd5555eeee6666ffff7777aaaa8888bbbb"
        );
        assert!(
            checksum_for(sums, "cudamgr-x86_64-unknown-linux-mus").is_none(),
            "a prefix must not match"
        );
        assert!(checksum_for(sums, "cudamgr-aarch64-unknown-linux-musl").is_none());
    }

    #[test]
    fn a_malformed_checksum_line_is_not_a_checksum() {
        let sums = "not-a-digest  cudamgr-x86_64-unknown-linux-musl\n";
        assert!(checksum_for(sums, "cudamgr-x86_64-unknown-linux-musl").is_none());
    }

    #[test]
    fn replacing_leaves_a_runnable_file_and_no_temp_behind() {
        let dir = std::env::temp_dir().join(format!("cudamgr-update-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let target = dir.join("cudamgr");
        std::fs::write(&target, b"old").expect("seed");

        replace(&target, b"new bytes").expect("replace");

        assert_eq!(std::fs::read(&target).unwrap(), b"new bytes");
        let leftovers: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| {
                name.starts_with(".cudamgr-update-") || name.starts_with(".cudamgr-old-")
            })
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {:?}",
            leftovers
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&target).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111, "the new binary must be executable");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
