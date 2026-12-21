#!/bin/sh
# CudaMgr installer.
#
#   curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh
#
# Downloads a prebuilt binary from GitHub Releases, verifies the published
# SHA256, and installs it. No Rust toolchain required.
#
# Environment variables:
#   CUDAMGR_VERSION   version to install (default: latest release)
#   CUDAMGR_INSTALL_DIR   destination directory (default: ~/.local/bin)
#   CUDAMGR_LIBC      musl (default) or gnu
#   CUDAMGR_BASE_URL  download root, for a mirror or an air-gapped install.
#                     It replaces https://github.com/<repo>/releases/download/<version>
#                     and must serve `<asset>`, `SHA256SUMS` and `SHA256SUMS.sig` side by
#                     side. The signature is still verified: a mirror cannot opt out of it.
#   CUDAMGR_RELEASE_PUBKEY  PEM of the key that signs SHA256SUMS. Only useful when a fleet
#                     mirrors releases and signs them with its own key; the default is the
#                     cudamgr key below, and replacing it means trusting a different
#                     publisher, which is a decision, not a setting.

set -eu

REPO="cudamgr/cudamgr"
BIN_NAME="cudamgr"

# The release signing key. Ed25519, so this is the whole of it: 32 bytes in a PEM
# wrapper. Pinned here, in the binary (src/update/signature.rs) and in
# release-keys/cudamgr-release.pem, and a test fails when the three disagree, because the
# worst outcome available is a signature that verifies against nothing we publish.
RELEASE_PUBKEY="${CUDAMGR_RELEASE_PUBKEY:------BEGIN PUBLIC KEY-----
MCowBQYDK2VwAyEAFIV0ajeE7BkNuLvTX4FIFH9CaHG6ykoAeXkSvURgjYE=
-----END PUBLIC KEY-----}"
INSTALL_DIR="${CUDAMGR_INSTALL_DIR:-$HOME/.local/bin}"

info() { printf '%s\n' "$*" >&2; }
fail() { printf 'error: %s\n' "$*" >&2; exit 1; }

need() {
    command -v "$1" >/dev/null 2>&1 || fail "required command not found: $1"
}

need uname
need mkdir
need chmod
need mv

case "$(uname -s)" in
    Linux)
        # Default to the static musl build. The gnu build is dynamically linked
        # against glibc 2.39 and liblzma, so it will not start on Ubuntu 22.04,
        # Debian 12 or RHEL 9 - which is most of the machines people actually
        # run. The musl build has no runtime dependencies at all.
        # CUDAMGR_LIBC=gnu opts back in for a native build.
        case "${CUDAMGR_LIBC:-musl}" in
            musl) os="unknown-linux-musl" ;;
            gnu) os="unknown-linux-gnu" ;;
            *) fail "CUDAMGR_LIBC must be 'musl' or 'gnu', not '${CUDAMGR_LIBC}'" ;;
        esac
        ;;
    Darwin)
        # CUDA has not supported macOS since 10.2; do not pretend otherwise.
        fail "macOS is not supported: NVIDIA does not publish a modern CUDA toolkit for it"
        ;;
    *) fail "unsupported operating system: $(uname -s)" ;;
esac

case "$(uname -m)" in
    x86_64 | amd64) arch="x86_64" ;;
    # Both ARM flavours. NVIDIA publishes linux-aarch64 (Jetson) and linux-sbsa
    # (Grace/Hopper) redistributables, and CudaMgr resolves both, so the binary
    # itself is the same build for each - only the toolkit it downloads differs.
    aarch64 | arm64) arch="aarch64" ;;
    *) fail "unsupported architecture: $(uname -m)" ;;
esac

target="${arch}-${os}"

if ! command -v curl >/dev/null 2>&1; then
    need wget
    fetch() { wget -qO- "$1"; }
    download() { wget -qO "$2" "$1"; }
else
    fetch() { curl -fsSL "$1"; }
    download() { curl -fsSL "$1" -o "$2"; }
fi

version="${CUDAMGR_VERSION:-}"
if [ -z "$version" ]; then
    # Follow the /releases/latest redirect rather than the API: anonymous API
    # calls are limited to 60 an hour per IP, which a shared network or a CI box
    # exhausts quickly. The API stays as a fallback for wget-only machines.
    if command -v curl >/dev/null 2>&1; then
        resolved="$(curl -fsSI "https://github.com/${REPO}/releases/latest" 2>/dev/null \
            | tr -d '\r' \
            | sed -n 's#^[Ll]ocation: .*/tag/\([^[:space:]]*\)$#\1#p' | head -n 1)"
    fi
    if [ -z "${resolved:-}" ]; then
        resolved="$(fetch "https://api.github.com/repos/${REPO}/releases/latest" 2>/dev/null \
            | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
    fi
    [ -n "$resolved" ] || fail "could not determine the latest release; set CUDAMGR_VERSION"
    version="$resolved"
fi

# A mirror is allowed to change where the bytes come from, never whether they are
# verified. This is also the seam the test suite uses to point the installer at a
# local server (tests/install-sh/run.sh).
base="${CUDAMGR_BASE_URL:-https://github.com/${REPO}/releases/download/${version}}"
asset="${BIN_NAME}-${target}"

tmp_dir="$(mktemp -d)"
trap 'rm -rf "$tmp_dir"' EXIT INT TERM

# 0.7.0 is the first release with a signature. Everything older has no .sig asset and
# pinning one of those has to keep working, so the requirement starts there.
needs_signature() {
    awk -v a="$1" -v b="0.7.0" 'BEGIN {
        sub(/^v/, "", a)
        split(a, x, "[.-]"); split(b, y, ".")
        for (i = 1; i <= 3; i++) {
            if (x[i] + 0 > y[i] + 0) exit 0
            if (x[i] + 0 < y[i] + 0) exit 1
        }
        exit 0
    }'
}

# Verification is mandatory: a version manager must not install unverified bytes. The sums
# come first, because the digest inside them is worth nothing until the file itself is
# known to be ours. A digest and the binary it describes travel together, so a host that
# can serve one can serve the other; only the signature breaks that.
info "Verifying the download..."
if download "${base}/SHA256SUMS" "${tmp_dir}/SHA256SUMS" 2>/dev/null; then
    if needs_signature "$version"; then
        info "  checking the release signature"
        command -v openssl >/dev/null 2>&1 \
            || fail "openssl is needed to verify the release signature. Install it, or pin a release before 0.7.0 with CUDAMGR_VERSION."
        printf '%s\n' "$RELEASE_PUBKEY" > "${tmp_dir}/cudamgr-release.pem"
        download "${base}/SHA256SUMS.sig" "${tmp_dir}/SHA256SUMS.sig" 2>/dev/null \
            || fail "this release is signed and ${base}/SHA256SUMS.sig could not be downloaded; refusing to install an unverified binary"
        openssl pkeyutl -verify -pubin -inkey "${tmp_dir}/cudamgr-release.pem" -rawin \
            -in "${tmp_dir}/SHA256SUMS" -sigfile "${tmp_dir}/SHA256SUMS.sig" >/dev/null 2>&1 \
            || fail "the signature on SHA256SUMS does not verify against the cudamgr release key; refusing to install"
        info "  signature ok"
    fi
    expected="$(awk -v want="${asset}" '$2 == want { print $1 }' "${tmp_dir}/SHA256SUMS" | head -n 1)"
    [ -n "$expected" ] || fail "SHA256SUMS has no entry for ${asset}"
    if command -v sha256sum >/dev/null 2>&1; then
        hash_file() { sha256sum "$1" | awk '{ print $1 }'; }
    elif command -v shasum >/dev/null 2>&1; then
        hash_file() { shasum -a 256 "$1" | awk '{ print $1 }'; }
    else
        fail "no sha256sum or shasum available to verify the download"
    fi
else
    fail "could not download SHA256SUMS; refusing to install an unverified binary"
fi

info "Downloading ${BIN_NAME} ${version} (${target})..."
download "${base}/${asset}" "${tmp_dir}/${asset}" \
    || fail "download failed: ${base}/${asset}"

# The expected digest came from sums whose signature was checked above, not from a fresh
# copy of them, so this comparison is against something cudamgr signed.
actual="$(hash_file "${tmp_dir}/${asset}" 2>/dev/null)"
[ "$expected" = "$actual" ] || fail "checksum mismatch for ${asset}
  expected ${expected}
  actual   ${actual}"

mkdir -p "$INSTALL_DIR"
mv "${tmp_dir}/${asset}" "${INSTALL_DIR}/${BIN_NAME}"
chmod +x "${INSTALL_DIR}/${BIN_NAME}"

info ""
info "Installed ${BIN_NAME} ${version} to ${INSTALL_DIR}/${BIN_NAME}"

case ":${PATH}:" in
    *":${INSTALL_DIR}:"*) ;;
    *)
        info ""
        info "Add ${INSTALL_DIR} to your PATH:"
        info "  export PATH=\"${INSTALL_DIR}:\$PATH\""
        ;;
esac

info ""
info "Next:"
info "  ${BIN_NAME} doctor          # check GPU, driver and compiler"
info "  ${BIN_NAME} install 12.6    # install a toolkit"
info "  eval \"\$(${BIN_NAME} init)\"  # apply .cuda-version automatically (add to your profile)"
