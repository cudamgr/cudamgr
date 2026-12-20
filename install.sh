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
#                     and must serve `<asset>` and `SHA256SUMS` side by side. The
#                     checksum is still verified: a mirror cannot opt out of it.

set -eu

REPO="cudamgr/cudamgr"
BIN_NAME="cudamgr"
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

info "Downloading ${BIN_NAME} ${version} (${target})..."
download "${base}/${asset}" "${tmp_dir}/${asset}" \
    || fail "download failed: ${base}/${asset}"

# Verification is mandatory: a version manager must not install unverified bytes.
info "Verifying checksum..."
if download "${base}/SHA256SUMS" "${tmp_dir}/SHA256SUMS" 2>/dev/null; then
    expected="$(awk -v want="${asset}" '$2 == want { print $1 }' "${tmp_dir}/SHA256SUMS" | head -n 1)"
    [ -n "$expected" ] || fail "SHA256SUMS has no entry for ${asset}"
    if command -v sha256sum >/dev/null 2>&1; then
        actual="$(sha256sum "${tmp_dir}/${asset}" | awk '{ print $1 }')"
    elif command -v shasum >/dev/null 2>&1; then
        actual="$(shasum -a 256 "${tmp_dir}/${asset}" | awk '{ print $1 }')"
    else
        fail "no sha256sum or shasum available to verify the download"
    fi
    [ "$expected" = "$actual" ] || fail "checksum mismatch for ${asset}
  expected ${expected}
  actual   ${actual}"
else
    fail "could not download SHA256SUMS; refusing to install an unverified binary"
fi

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
