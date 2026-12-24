//! Who made this release.
//!
//! A checksum answers "did these bytes arrive whole", which is a different question from
//! "did the people who wrote cudamgr publish them". Both the sums file and the binary come
//! down from the same directory, so anyone who can serve that directory can serve a
//! matching pair: the check passes, the binary is theirs. That was the gap behind the
//! install path for thirty releases, and it is the only gap that matters more than the
//! others, because this tool downloads and runs a compiler on a machine someone cares
//! about.
//!
//! The signature is detached, over the exact bytes of `SHA256SUMS`. Ed25519 because it is
//! 64 bytes and one well understood primitive, and because the private key can live in a
//! GitHub secret while the check needs nothing but the public key compiled into the binary.
//!
//! The trust root ships inside the binary, which is the one thing this cannot bootstrap:
//! whoever can replace the binary you already run does not need to forge a signature. What
//! it does prove is the next download, which is the one that has not happened yet.
//!
//! `CUDAMGR_TRUSTED_KEY` replaces the pinned key with 64 hex characters. It exists because
//! a fleet that mirrors releases may sign with its own key, and because the test harness
//! has to prove a bad signature is refused without the real private key. It is the same
//! kind of decision as `CUDAMGR_BASE_URL`: it says who you trust, which nobody can decide
//! for you from inside the programme.

use ed25519_dalek::{Signature, Verifier, VerifyingKey};

use crate::error::{CudaMgrError, CudaMgrResult, InstallError};

/// The release signing key, as 32 bytes of hex.
///
/// Rotating it means the previous binary cannot verify the next release, so a rotation
/// has to ship one release that trusts both keys. That is a deliberate cost and it is
/// written down in `docs/kb/releasing.md` rather than discovered during one.
pub const PINNED_KEY_HEX: &str = "1485746a3784ec190db8bbd35f8148147f426871baca4a00797912bd44608d81";

/// A signature is 64 bytes. The limit is for the download, not the format: a hostile
/// server should not be able to make this read a gigabyte into memory.
pub const SIZE_LIMIT: u64 = 512;

fn trust_error(message: &str) -> CudaMgrError {
    CudaMgrError::Install(InstallError::Download(message.to_string()))
}

/// The key a release must be signed with: pinned, unless the environment replaces it.
fn trusted_key_hex() -> String {
    match std::env::var("CUDAMGR_TRUSTED_KEY") {
        Ok(value) if !value.trim().is_empty() => value.trim().to_string(),
        _ => PINNED_KEY_HEX.to_string(),
    }
}

fn decode_hex<const N: usize>(text: &str, what: &str) -> CudaMgrResult<[u8; N]> {
    let text = text.trim();
    if text.len() != N * 2 {
        return Err(trust_error(&format!(
            "{} should be {} hex characters, and this is {}",
            what,
            N * 2,
            text.len()
        )));
    }

    let mut out = [0u8; N];
    for (index, chunk) in text.as_bytes().chunks(2).enumerate() {
        let high = (chunk[0] as char).to_digit(16);
        let low = (chunk[1] as char).to_digit(16);
        match (high, low) {
            (Some(high), Some(low)) => out[index] = (high * 16 + low) as u8,
            _ => {
                return Err(trust_error(&format!(
                    "{} is not valid hex: {:?}",
                    what, text
                )))
            }
        }
    }

    Ok(out)
}

/// Read a signature file, accepting the raw 64 bytes or their hex spelling.
///
/// The raw form is what the release ships. Hex is accepted because it is what a person
/// gets from `curl .../SHA256SUMS.sig | xxd -p` and then has to paste somewhere, and
/// refusing that would be pedantry at the worst moment.
fn parse_signature(bytes: &[u8]) -> CudaMgrResult<Signature> {
    if let Ok(text) = std::str::from_utf8(bytes) {
        if text.trim().len() == 128 {
            if let Ok(raw) = decode_hex::<64>(text, "the signature") {
                return Ok(Signature::from_bytes(&raw));
            }
        }
    }

    let raw: [u8; 64] = bytes.try_into().map_err(|_| {
        trust_error(&format!(
            "a signature is 64 bytes and this file is {} bytes, \
             so it is not one (an HTML error page, most likely)",
            bytes.len()
        ))
    })?;

    Ok(Signature::from_bytes(&raw))
}

/// Verify `signature` over `sums` with the trusted key.
pub fn verify_sums(sums: &[u8], signature: &[u8]) -> CudaMgrResult<()> {
    let key_bytes = decode_hex::<32>(&trusted_key_hex(), "CUDAMGR_TRUSTED_KEY")?;
    let key = VerifyingKey::from_bytes(&key_bytes).map_err(|e| {
        trust_error(&format!(
            "the trusted key is not a valid ed25519 public key: {}",
            e
        ))
    })?;

    let signature = parse_signature(signature)?;

    key.verify(sums, &signature).map_err(|_| {
        trust_error(
            "the signature on SHA256SUMS does not verify against the key this build \
             trusts.\n\
             The release is not from cudamgr, or it was altered after signing. \
             Nothing was installed.",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    /// The PEM the repository publishes, decoded by hand.
    ///
    /// Three copies of this key exist: the constant above, `release-keys/cudamgr-release.pem`
    /// and the one embedded in `install.sh`. They can drift, and the failure is silent until
    /// the day a release cannot be installed. `tests/install-sh/run.sh` compares the script
    /// with the PEM; this compares the constant with the PEM.
    fn published_key_bytes() -> Vec<u8> {
        let pem = include_str!("../../release-keys/cudamgr-release.pem");
        let body: String = pem
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .collect();

        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = Vec::new();
        let mut buffer: u32 = 0;
        let mut bits = 0;

        for byte in body.bytes() {
            if byte == b'=' {
                break;
            }
            let Some(value) = alphabet.iter().position(|c| *c == byte) else {
                panic!(
                    "the published PEM has a byte that is not base64: {:?}",
                    byte
                );
            };
            buffer = (buffer << 6) | value as u32;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((buffer >> bits) as u8);
            }
        }

        out
    }

    #[test]
    fn the_pinned_key_is_the_published_one() {
        let der = published_key_bytes();
        assert!(
            der.len() > 32,
            "the published PEM decoded to {} bytes, which cannot hold a key",
            der.len()
        );

        let key = &der[der.len() - 32..];
        let hex: String = key.iter().map(|b| format!("{:02x}", b)).collect();

        assert_eq!(
            hex, PINNED_KEY_HEX,
            "the key compiled into the binary is not the key in release-keys/cudamgr-release.pem. \
             A release signed with the PEM would fail every install."
        );
    }

    fn keypair() -> (SigningKey, String) {
        let signing = SigningKey::from_bytes(&[7u8; 32]);
        let hex = signing
            .verifying_key()
            .to_bytes()
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect::<String>();
        (signing, hex)
    }

    /// The trusted key is process-wide, so these tests take turns.
    ///
    /// Every test here calls `set_key`, and `cargo test` runs them on parallel threads: without a
    /// lock, one test's key replaces another's mid-verification and the failure reads
    /// "the signature ... does not verify", which is a sentence about the wrong thing. Measured
    /// on 23 December 2026 as an intermittent red `cargo test --lib`.
    static KEY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn exclusive() -> std::sync::MutexGuard<'static, ()> {
        KEY_LOCK.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn set_key(hex: &str) {
        std::env::set_var("CUDAMGR_TRUSTED_KEY", hex);
    }

    #[test]
    fn a_signature_over_the_exact_bytes_verifies() {
        let _guard = exclusive();
        let (signing, hex) = keypair();
        set_key(&hex);

        let sums = b"abc123  cudamgr-x86_64-unknown-linux-musl\n";
        let signature = signing.sign(sums);

        verify_sums(sums, &signature.to_bytes()).expect("a real signature should verify");
    }

    #[test]
    fn one_changed_byte_in_the_sums_is_refused() {
        let _guard = exclusive();
        let (signing, hex) = keypair();
        set_key(&hex);

        let signed = b"abc123  cudamgr-x86_64-unknown-linux-musl\n";
        let mut tampered = signed.to_vec();
        tampered[0] = b'b';
        let signature = signing.sign(signed);

        let error = verify_sums(&tampered, &signature.to_bytes())
            .expect_err("a changed sum must not verify");
        assert!(error.to_string().contains("does not verify"), "{}", error);
    }

    #[test]
    fn a_signature_from_another_key_is_refused() {
        let _guard = exclusive();
        let (_, hex) = keypair();
        set_key(&hex);

        let other = SigningKey::from_bytes(&[9u8; 32]);
        let sums = b"abc123  cudamgr-x86_64-unknown-linux-musl\n";

        verify_sums(sums, &other.sign(sums).to_bytes())
            .expect_err("a signature from a different key must be refused");
    }

    #[test]
    fn a_truncated_signature_says_so_instead_of_passing() {
        let _guard = exclusive();
        let (signing, hex) = keypair();
        set_key(&hex);

        let sums = b"abc123  cudamgr-x86_64-unknown-linux-musl\n";
        let full = signing.sign(sums).to_bytes();

        let error = verify_sums(sums, &full[..32]).expect_err("half a signature is not one");
        assert!(error.to_string().contains("64 bytes"), "{}", error);
    }

    #[test]
    fn the_hex_spelling_of_a_signature_is_accepted() {
        let _guard = exclusive();
        let (signing, hex) = keypair();
        set_key(&hex);

        let sums = b"abc123  cudamgr-x86_64-unknown-linux-musl\n";
        let spelled = signing
            .sign(sums)
            .to_bytes()
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect::<String>();

        verify_sums(sums, spelled.as_bytes()).expect("hex is a signature file too");
    }

    #[test]
    fn a_key_that_is_not_hex_is_named_as_the_problem() {
        let _guard = exclusive();
        set_key("zz");

        let error = verify_sums(b"sums", &[0u8; 64]).expect_err("a broken key must not verify");
        assert!(
            error.to_string().contains("CUDAMGR_TRUSTED_KEY") || error.to_string().contains("hex"),
            "{}",
            error
        );
    }

    #[test]
    fn the_pinned_key_is_a_real_public_key_shape() {
        // A placeholder would still parse as 32 bytes, so this asserts the length and
        // that nobody shipped an empty string by accident.
        assert_eq!(PINNED_KEY_HEX.len(), 64);
        decode_hex::<32>(PINNED_KEY_HEX, "the pinned key").expect("the pinned key must be hex");
    }
}
