//! glibc version, and the wall it puts in front of CUDA 12.x.
//!
//! This exists because of a trap that costs a day if you find it yourself: at
//! glibc **2.41 and newer**, CUDA 12.x cannot compile *anything*. Its
//! `crt/math_functions.h` and glibc's `bits/mathcalls.h` both declare `rsqrt`,
//! `cospif`, `sinpif` and friends, and disagree about `noexcept`:
//!
//! ```text
//! /usr/include/x86_64-linux-gnu/bits/mathcalls.h(206): error:
//!     exception specification is incompatible with that of previous function "rsqrt"
//!     (declared at math_functions.h:591)
//! ```
//!
//! It is not a host-compiler problem, and no flag fixes it. Measured on the same
//! toolkit and the same program:
//!
//! | glibc | result |
//! |---|---|
//! | 2.39 (`ubuntu:24.04`) | compiles, links, runs |
//! | 2.41 (`ubuntu:25.04`) | 4 of these errors |
//! | 2.42 (`ubuntu:25.10`) | 6 of these errors |
//!
//! `-std=c++17`, `--expt-relaxed-constexpr`, `-D__CUDA_NO_MATH_FUNCTIONS__` and
//! `-Xcompiler -fno-exceptions` were each tried; `nvcc -ptx` fails too, because
//! the host preprocessor runs even for device-only output.
//!
//! The point of knowing this in `doctor` is that the answer arrives *before* a
//! 700 MB download and before an afternoon of compiling: on such a host you build
//! inside a container whose libc CUDA understands, which is a different
//! instruction from "install a different GCC".

use serde::{Deserialize, Serialize};

/// The first glibc that CUDA 12.x cannot parse. See the module docs for the
/// measurements behind the number.
pub const FIRST_BLOCKING_MINOR: u32 = 41;

/// glibc as reported by the running libc, plus the verdict that matters.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GlibcInfo {
    /// Full version string as glibc reports it, e.g. `2.39`.
    pub version: String,
    pub major: u32,
    pub minor: u32,
    /// `false` means `nvcc` will fail on this host for any CUDA 12.x toolkit.
    pub can_compile_cuda12: bool,
}

impl GlibcInfo {
    /// Read the version from the process's own libc.
    ///
    /// glibc exposes this directly, which is better than shelling out to
    /// `ldd --version`: no subprocess, and it cannot describe a different libc
    /// than the one we are linked against. musl has no equivalent call and no
    /// `mathcalls.h` conflict, so the answer there is "nothing to say".
    pub fn detect() -> Option<Self> {
        // Exact answer when we are linked against glibc: no subprocess, and it
        // cannot describe a different libc than the one we run on.
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            // SAFETY: `gnu_get_libc_version` returns a pointer to a static,
            // NUL-terminated string owned by libc for the life of the process. It
            // takes no arguments and cannot fail on glibc.
            let raw = unsafe { libc::gnu_get_libc_version() };
            if raw.is_null() {
                return None;
            }
            // SAFETY: guaranteed NUL-terminated by the call above.
            let text = unsafe { std::ffi::CStr::from_ptr(raw) }
                .to_string_lossy()
                .into_owned();
            Self::from_version_str(&text)
        }

        // The musl build has no such symbol - and that build is what `install.sh`
        // hands out by default, because it runs on any Linux. So ask the host.
        #[cfg(all(target_os = "linux", not(target_env = "gnu")))]
        {
            return Self::detect_from_ldd();
        }

        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }

    /// Read the *host's* libc by asking `ldd`, for builds that are not linked
    /// against it (the static musl binary on a glibc machine).
    ///
    /// Best effort on purpose: a machine without `ldd` gets `None`, which reads as
    /// "not applicable" rather than "fine". Nothing here is used for security.
    #[cfg(all(target_os = "linux", not(target_env = "gnu")))]
    fn detect_from_ldd() -> Option<Self> {
        let output = std::process::Command::new("ldd")
            .arg("--version")
            .output()
            .ok()?;
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        Self::from_ldd_output(&text)
    }

    /// Parse the banner `ldd --version` prints. Pure, so the shapes are testable.
    pub fn from_ldd_output(text: &str) -> Option<Self> {
        // A musl host prints "musl libc (x86_64)" and a version like 1.2.5. There
        // is no glibc to reason about, and no mathcalls conflict either.
        if text.to_ascii_lowercase().contains("musl") {
            return None;
        }

        // glibc prints, depending on the build:
        //   ldd (Ubuntu GLIBC 2.39-0ubuntu8.13) 2.39
        //   ldd (GNU libc) 2.44
        // The first token that starts with a digit is the version in both, and the
        // vendor suffix is tolerated by the parser.
        let line = text.lines().next().unwrap_or_default();
        line.split_whitespace()
            .find(|token| token.starts_with(|c: char| c.is_ascii_digit()))
            .and_then(Self::from_version_str)
    }

    /// Build from a version string, or `None` when it cannot be parsed.
    ///
    /// Split out from [`Self::detect`] so the parsing and the threshold are
    /// testable without depending on the libc of the machine running the tests.
    pub fn from_version_str(text: &str) -> Option<Self> {
        let (major, minor) = parse_major_minor(text)?;
        Some(Self {
            version: text.trim().to_string(),
            major,
            minor,
            can_compile_cuda12: !blocks_cuda12(major, minor),
        })
    }
}

/// Whether this glibc refuses CUDA 12.x. A pure function, so the table in the
/// module docs is enforceable by a test rather than by memory.
pub fn blocks_cuda12(major: u32, minor: u32) -> bool {
    // glibc 3.x does not exist yet. Treat it as blocking rather than assuming
    // the conflict went away: a false warning is cheap, a false all-clear is not.
    major > 2 || (major == 2 && minor >= FIRST_BLOCKING_MINOR)
}

/// Parse `MAJOR.MINOR` out of the front of a version string.
///
/// Tolerates a trailing patch or vendor suffix (`2.39-0ubuntu8.13`), because
/// distros append those and they do not change the answer.
fn parse_major_minor(text: &str) -> Option<(u32, u32)> {
    let trimmed = text.trim();
    let mut parts = trimmed.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor_digits: String = parts
        .next()?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let minor = minor_digits.parse::<u32>().ok()?;
    Some((major, minor))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_measured_boundary_is_the_threshold() {
        // The three rows in the module docs, as assertions.
        assert!(!blocks_cuda12(2, 39), "2.39 compiles and runs");
        assert!(blocks_cuda12(2, 41), "2.41 fails with 4 noexcept errors");
        assert!(blocks_cuda12(2, 42), "2.42 fails with 6 noexcept errors");

        // And the edges around it.
        assert!(!blocks_cuda12(2, 40));
        assert!(blocks_cuda12(2, 43));
        assert!(
            blocks_cuda12(3, 0),
            "a future major cannot be assumed fixed"
        );
    }

    #[test]
    fn parses_the_strings_distros_actually_report() {
        assert_eq!(parse_major_minor("2.39"), Some((2, 39)));
        assert_eq!(parse_major_minor("2.44"), Some((2, 44)));
        // Ubuntu appends its own build suffix.
        assert_eq!(parse_major_minor("2.41-6ubuntu1.2"), Some((2, 41)));
        assert_eq!(parse_major_minor("  2.42-0ubuntu3.1  "), Some((2, 42)));
        // Garbage is None rather than a panic: this runs inside `doctor`.
        assert_eq!(parse_major_minor(""), None);
        assert_eq!(parse_major_minor("glibc"), None);
        assert_eq!(parse_major_minor("2"), None);
        assert_eq!(parse_major_minor("2.x"), None);
    }

    #[test]
    fn info_carries_the_verdict_and_the_original_string() {
        let blocked = GlibcInfo::from_version_str("2.41-6ubuntu1.2").expect("parses");
        assert!(!blocked.can_compile_cuda12);
        assert_eq!(blocked.version, "2.41-6ubuntu1.2");
        assert_eq!((blocked.major, blocked.minor), (2, 41));

        let fine = GlibcInfo::from_version_str("2.39").expect("parses");
        assert!(fine.can_compile_cuda12);

        assert!(GlibcInfo::from_version_str("not-a-version").is_none());
    }

    #[test]
    fn detection_agrees_with_its_own_version() {
        // The value differs between this machine and CI, so the assertion is
        // internal consistency rather than a number: whatever version is
        // reported, the verdict must follow from it.
        if let Some(info) = GlibcInfo::detect() {
            assert_eq!(
                info.can_compile_cuda12,
                !blocks_cuda12(info.major, info.minor),
                "verdict disagrees with its own version for {}",
                info.version
            );
            assert_eq!(
                parse_major_minor(&info.version),
                Some((info.major, info.minor)),
                "the reported version must round-trip through the parser"
            );
        }
    }

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn a_gnu_build_always_reports_the_libc_it_is_linked_against() {
        // Not a constant assertion: this runs against whatever the build machine
        // actually has. Silently returning None here would hide the feature.
        assert!(
            GlibcInfo::detect().is_some(),
            "a gnu build must read its own libc"
        );
    }

    #[test]
    fn parses_the_ldd_banners_that_actually_appear() {
        // Ubuntu appends its own build suffix, then repeats the clean version.
        let ubuntu = "ldd (Ubuntu GLIBC 2.39-0ubuntu8.13) 2.39\n";
        assert_eq!(
            GlibcInfo::from_ldd_output(ubuntu).map(|i| (i.major, i.minor)),
            Some((2, 39))
        );

        let plain = "ldd (GNU libc) 2.44\n";
        assert_eq!(
            GlibcInfo::from_ldd_output(plain).map(|i| (i.major, i.minor)),
            Some((2, 44))
        );

        // The static musl binary, run on a musl host: nothing to say about glibc.
        assert!(GlibcInfo::from_ldd_output("musl libc (x86_64)\nVersion 1.2.5\n").is_none());
        assert!(GlibcInfo::from_ldd_output("").is_none());
        assert!(GlibcInfo::from_ldd_output("not a version banner").is_none());
    }
}
