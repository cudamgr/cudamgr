//! Adversarial input on the parsers that read things this program does not control.
//!
//! Every byte here arrives from somewhere hostile or merely broken: NVIDIA's index
//! over the network, `registry.json` on disk after a crash or a full disk, and the
//! `.cuda-version` file in a directory this tool happens to be run in. The point is not
//! that these parsers are clever, it is that a panic in any of them is a bug report
//! nobody can act on ("it crashed") and a silent wrong answer is worse.
//!
//! `proptest` would be the obvious tool. It is not a dependency here on purpose: the
//! generator below is 12 lines, deterministic, and a failure is reproducible from the
//! seed without installing a shrinker. `docs/kb/testing.md` explains the trade.

use cudamgr::version::registry::VersionRegistry;
use std::path::PathBuf;

/// xorshift64*, chosen because it is short enough to read and stable across platforms.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A string of `len` bytes drawn from `alphabet`, valid UTF-8 by construction.
    fn string(&mut self, len: usize, alphabet: &[char]) -> String {
        (0..len)
            .map(|_| alphabet[(self.next() as usize) % alphabet.len()])
            .collect()
    }
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cudamgr_adv_{}_{}", std::process::id(), tag));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

const ALPHABET: &[char] = &[
    'r', 'e', 'd', 'i', 's', 't', 'b', '_', '.', 'j', 's', 'o', 'n', '/', '1', '2', '0', '9', '<',
    '>', ' ', '"', '\\', '\n', '\u{0}', 'é', '日',
];

/// NVIDIA's index is HTML scraped with `find`, so the interesting question is what a
/// truncated, binary or hostile body does to it.
#[test]
fn the_version_index_survives_arbitrary_bodies() {
    let mut rng = Rng::new(0x1234_5678_9abc_def0);
    let mut checked = 0;

    for _ in 0..2000 {
        let len = (rng.next() % 200) as usize;
        let body = rng.string(len, ALPHABET);
        let versions = cudamgr::install::redist::parse_version_index(&body);
        checked += 1;

        // Whatever it finds has to be a version this program can resolve: digits and
        // exactly one dot, because the caller turns "13.5.1" into "13.5" or fails.
        for version in &versions {
            assert!(
                version.split('.').count() == 2
                    && version
                        .split('.')
                        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())),
                "parser returned {version:?} from {body:?}"
            );
        }

        // A body cannot yield more versions than it has characters for.
        assert!(
            versions.len() <= body.len(),
            "{} versions from {} bytes",
            versions.len(),
            body.len()
        );
    }

    assert_eq!(checked, 2000);
}

/// A response cut off mid-transfer is the common real failure, so every prefix of a
/// realistic body is worth its own assertion. A prefix of valid input must never panic
/// and must never invent a version that is not a prefix of a real one.
#[test]
fn every_truncation_of_the_index_is_safe() {
    let body = r#"<a href="redistrib_12.6.3.json">redistrib_12.6.3.json</a>
                  <a href="redistrib_11.8.0.json">redistrib_11.8.0.json</a>
                  <a href="redistrib_13.5.1.json">redistrib_13.5.1.json</a>"#;

    for cut in 0..=body.len() {
        if !body.is_char_boundary(cut) {
            continue;
        }
        let partial = &body[..cut];
        let versions = cudamgr::install::redist::parse_version_index(partial);
        for version in &versions {
            assert!(
                body.contains(&format!("redistrib_{version}.")),
                "truncation at {cut} invented {version:?}"
            );
        }
    }
}

/// The registry is written by this program, but it is a file: it can be corrupted by a
/// full disk, a crash, an editor, or a person. Every prefix of a valid document is a
/// state it can be found in.
#[tokio::test]
async fn every_truncation_of_the_registry_is_safe() {
    let dir = scratch("registry-trunc");
    let valid = r#"{
      "versions": [
        {
          "version": "12.6.3",
          "install_path": "/home/x/.cudamgr/versions/12.6.3",
          "is_active": true,
          "install_date": "2026-12-21T00:00:00Z",
          "size_bytes": 86502196
        }
      ],
      "active_version": "12.6.3"
    }"#;

    for cut in 0..=valid.len() {
        if !valid.is_char_boundary(cut) {
            continue;
        }
        let path = dir.join(format!("registry-{cut}.json"));
        std::fs::write(&path, &valid[..cut]).expect("write partial registry");

        let mut registry = VersionRegistry::new(path.clone());
        registry.load().await.unwrap_or_else(|e| {
            panic!("load of a {cut} byte prefix returned an error instead of recovering: {e}")
        });

        // Either it parsed, or it was quarantined and the registry is empty. Both are
        // acceptable; a partially applied registry is not.
        if registry.versions.is_empty() {
            assert!(
                !path.exists()
                    || std::fs::read_to_string(&path)
                        .map(|s| s != valid[..cut])
                        .unwrap_or(true),
                "a corrupt registry was left in place at {cut} bytes"
            );
        } else {
            assert_eq!(registry.versions[0].version, "12.6.3");
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// Random bytes in the registry file: never a panic, never a half loaded state.
#[tokio::test]
async fn arbitrary_registry_bytes_never_panic() {
    let dir = scratch("registry-random");
    let mut rng = Rng::new(0xdead_beef_cafe_f00d);

    for i in 0..300 {
        let len = (rng.next() % 400) as usize;
        let body = rng.string(len, ALPHABET);
        let path = dir.join(format!("registry-{i}.json"));
        std::fs::write(&path, &body).expect("write garbage registry");

        let mut registry = VersionRegistry::new(path);
        registry
            .load()
            .await
            .unwrap_or_else(|e| panic!("load of garbage returned an error: {e}"));
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// A registry entry is a path this program will delete when asked. A version string
/// that contains a separator or a traversal must not be able to name a directory
/// outside the versions directory when it is echoed back by `list`.
#[tokio::test]
async fn hostile_version_strings_do_not_escape_the_registry() {
    let dir = scratch("registry-hostile");
    let path = dir.join("registry.json");
    let body = r#"{
      "versions": [
        {
          "version": "../../etc",
          "install_path": "/home/x/.cudamgr/versions/../../etc",
          "is_active": false,
          "install_date": "2026-12-21T00:00:00Z",
          "size_bytes": 1
        },
        {
          "version": "",
          "install_path": "",
          "is_active": false,
          "install_date": "2026-12-21T00:00:00Z",
          "size_bytes": 0
        }
      ],
      "active_version": "../../etc"
    }"#;
    std::fs::write(&path, body).expect("write hostile registry");

    let mut registry = VersionRegistry::new(path);
    // Whatever this decides, it must decide rather than panic, and it must not hand back
    // a path that resolves outside the tree it was given.
    registry
        .load()
        .await
        .expect("hostile registry must load or be quarantined");
    for version in &registry.versions {
        assert!(
            !version.version.contains('/') && !version.version.contains(".."),
            "registry kept a traversal in the version name: {:?}",
            version.version
        );
        assert!(
            !version.install_path.to_string_lossy().contains(".."),
            "registry kept a traversal in the install path: {:?}",
            version.install_path
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}
