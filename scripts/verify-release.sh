#!/usr/bin/env bash
# Everything a published release has to pass, as one command.
#
#   ./scripts/verify-release.sh            # the latest release
#   ./scripts/verify-release.sh v0.21.0    # a specific tag
#
# Every release so far was audited by hand: download the assets, check the
# signature, run the binary, read the JSON. That ritual is exactly the thing that
# silently loses a step at 2am, and the step it loses is the one that matters. So
# it is a script, it is run by `verify-release.yml` on a schedule, and it exits
# non-zero on the first failed check.
#
# What it does not do: install a toolkit. That is a 1 GB download and it belongs
# in the first-run audit (`docs/audits/first-run.md`), not in a nightly gate.
set -uo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_dir="$(cd "$here/.." && pwd)"
repo="${CUDAMGR_REPO:-cudamgr/cudamgr}"
# Overridable so the gate can be tested against a wrong key. A check that has
# never been seen to fail is not a check, and this one guards every byte we ship.
public_key="${CUDAMGR_PUBKEY:-$repo_dir/release-keys/cudamgr-release.pem}"

# The asset set is a promise. A release that quietly gains or loses a file is a
# release whose installers may resolve to something nobody tested, so the names
# are listed here rather than discovered.
expected_assets=(
    cudamgr-x86_64-unknown-linux-gnu
    cudamgr-x86_64-unknown-linux-gnu.tar.gz
    cudamgr-x86_64-unknown-linux-musl
    cudamgr-x86_64-unknown-linux-musl.tar.gz
    cudamgr-aarch64-unknown-linux-musl
    cudamgr-aarch64-unknown-linux-musl.tar.gz
    cudamgr-x86_64-pc-windows-msvc.exe
    cudamgr-x86_64-pc-windows-msvc.zip
    SHA256SUMS
    SHA256SUMS.sig
)

fail=0
say() { printf '%-30s %s\n' "$1" "$2"; }
bad() { printf '%-30s %s  <-- %s\n' "$1" "$2" "$3"; fail=$((fail + 1)); }
die() { echo "error: $*" >&2; exit 1; }

command -v curl >/dev/null 2>&1 || die "curl is required"
command -v openssl >/dev/null 2>&1 || die "openssl is required"
command -v sha256sum >/dev/null 2>&1 || die "sha256sum is required"
[ -f "$public_key" ] || die "no release public key at $public_key"

# The API answers with a rate limit when it feels like it, and CI runners share
# their egress address with everybody else. So: the token when there is one, and
# the `/releases/latest` redirect for the tag, which needs no API at all and is
# the same answer `install.sh` uses. The first CI dispatch of this script failed
# with "could not read the latest release tag" and no other diagnosis, which is
# what an unauthenticated request from a shared address looks like.
auth=()
if [ -n "${GITHUB_TOKEN:-}" ]; then
    auth=(-H "Authorization: Bearer $GITHUB_TOKEN" -H "Accept: application/vnd.github+json")
fi
api_get() { curl -fsSL "${auth[@]}" "$1" 2>/dev/null; }
latest_tag() {
    curl -fsSI "https://github.com/$repo/releases/latest" 2>/dev/null |
        sed -n 's/^[Ll]ocation: .*\/tag\/\(.*\)\r$/\1/p' | head -1
}

tag="${1:-}"
if [ -z "$tag" ]; then
    tag="$(latest_tag)"
    if [ -z "$tag" ]; then
        tag="$(api_get "https://api.github.com/repos/$repo/releases/latest" |
            sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -1)"
    fi
    [ -n "$tag" ] || die "could not read the latest release tag; pass one explicitly"
fi
case "$tag" in
v*) ;;
*) die "tag must look like v1.2.3, got: $tag" ;;
esac
version="${tag#v}"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

download() { # asset-name, destination
    curl -fsSL -o "$2" \
        "https://github.com/$repo/releases/download/$tag/$1" 2>/dev/null
}

# --- the release itself ------------------------------------------------------

# A draft is not a release. `check-launch.sh` catches the mismatch between a tag
# and the API's idea of latest, but it reads a redirect; a claim of existence is
# cheap to check directly.
state="$(api_get "https://api.github.com/repos/$repo/releases/tags/$tag" |
    sed -n 's/.*"draft": *\([a-z]*\).*/\1/p' | head -1)"
case "$state" in
false) say "release state" "published" ;;
"") bad "release state" "<unknown>" "could not read the release; wrong tag or no network" ;;
*) bad "release state" "$state" "a draft is not downloadable, so nothing below matters" ;;
esac

# --- the assets --------------------------------------------------------------

listed="$(api_get "https://api.github.com/repos/$repo/releases/tags/$tag" |
    sed -n 's/.*"name": *"\(cudamgr[^"]*\|SHA256SUMS[^"]*\)".*/\1/p' | sort -u)"
want="$(printf '%s\n' "${expected_assets[@]}" | sort -u)"
if [ "$listed" = "$want" ]; then
    say "asset set" "${#expected_assets[@]} files, as expected"
else
    bad "asset set" "<mismatch>" "missing: $(comm -13 <(printf '%s\n' "$listed") <(printf '%s\n' "$want") | tr '\n' ' ')"
fi

# `CUDAMGR_SUMS_DIR` exists so the signature check can be tested without a
# release: point it at a directory holding a SHA256SUMS and a .sig and the script
# verifies those instead of downloading. The negative case (a signature this
# project did not make) is then deterministic in CI, where the private key is
# rightly absent.
if [ -n "${CUDAMGR_SUMS_DIR:-}" ]; then
    cp "$CUDAMGR_SUMS_DIR/SHA256SUMS" "$work/SHA256SUMS" 2>/dev/null ||
        bad "fixture SHA256SUMS" "<missing>" "CUDAMGR_SUMS_DIR is set but has no SHA256SUMS"
    cp "$CUDAMGR_SUMS_DIR/SHA256SUMS.sig" "$work/SHA256SUMS.sig" 2>/dev/null ||
        bad "fixture SHA256SUMS.sig" "<missing>" "CUDAMGR_SUMS_DIR is set but has no signature"
else
    for asset in SHA256SUMS SHA256SUMS.sig; do
        download "$asset" "$work/$asset" || bad "download $asset" "<failed>" "the sums and their signature are the root of trust"
    done
fi
[ -f "$work/SHA256SUMS" ] || die "no SHA256SUMS; nothing can be verified"

# --- the signature -----------------------------------------------------------

if openssl pkeyutl -verify -pubin -inkey "$public_key" -rawin \
    -in "$work/SHA256SUMS" -sigfile "$work/SHA256SUMS.sig" >/dev/null 2>&1; then
    say "signature" "SHA256SUMS verifies against the release key"
else
    bad "signature" "<invalid>" "the sums are not the ones this project signed"
fi

# --- every asset, against the signed sums ------------------------------------

for asset in "${expected_assets[@]}"; do
    case "$asset" in SHA256SUMS|SHA256SUMS.sig) continue ;; esac
    if ! download "$asset" "$work/$asset"; then
        bad "download" "$asset" "not reachable for $tag"
        continue
    fi
    line="$(grep " $asset\$" "$work/SHA256SUMS" || true)"
    if [ -z "$line" ]; then
        bad "checksum" "$asset" "no entry in SHA256SUMS"
        continue
    fi
    # Checked one asset at a time so a failure names the file rather than a
    # wall of OK lines nobody reads.
    if printf '%s\n' "$line" | (cd "$work" && sha256sum -c - >/dev/null 2>&1); then
        say "checksum" "$asset"
    else
        bad "checksum" "$asset" "does not match the signed sums"
    fi
done

# --- the binary this host can actually run -----------------------------------
#
# Checksums prove the bytes are the ones signed. They say nothing about whether
# the thing starts, which is the failure mode a signature cannot see: 0.5.6 was
# signed and would not launch on a machine without the VC++ redistributable.

case "$(uname -m)" in
x86_64|amd64)
    runnable=cudamgr-x86_64-unknown-linux-gnu
    ;;
aarch64|arm64)
    runnable=cudamgr-aarch64-unknown-linux-musl
    ;;
*)
    runnable=""
    say "execution" "skipped on $(uname -m)"
    ;;
esac

if [ -n "$runnable" ] && [ -f "$work/$runnable" ]; then
    chmod +x "$work/$runnable"
    got="$("$work/$runnable" --version 2>/dev/null)"
    if [ "$got" = "cudamgr $version" ]; then
        say "version" "$got"
    else
        bad "version" "${got:-<empty>}" "the binary does not report $version"
    fi

    # `doctor` judges the host, so a non-zero exit is fine and even expected on a
    # machine with no GPU. The document is what matters, and there must be exactly
    # one of it: two documents mean some human line escaped onto stdout.
    home="$work/home"
    mkdir -p "$home"
    out="$(CUDAMGR_HOME="$home" "$work/$runnable" doctor --json 2>/dev/null)"
    documents="$(printf '%s' "$out" | grep -c '"schema_version": 1' || true)"
    if [ "$documents" = "1" ] && printf '%s' "$out" | grep -q '"command": "doctor"'; then
        say "doctor --json" "one envelope"
    else
        bad "doctor --json" "$documents documents" "expected exactly one"
    fi

    out="$(CUDAMGR_HOME="$home" "$work/$runnable" list --json 2>/dev/null)"
    if printf '%s' "$out" | grep -q '"ok": true'; then
        say "list --json" "ok"
    else
        bad "list --json" "<not ok>" "the binary runs but its own report says otherwise"
    fi
fi

# --- the shell installer agrees with the tag ---------------------------------

if [ "$fail" -eq 0 ] && [ -f "$repo_dir/install.sh" ]; then
    resolved="$(latest_tag)"
    # Only meaningful for the newest release: an older tag is correctly not what
    # install.sh resolves, and asserting otherwise would make this gate useless
    # for the one release it is most often pointed at.
    newest="$(api_get "https://api.github.com/repos/$repo/releases/latest" |
        sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -1)"
    if [ "$tag" = "$newest" ]; then
        if [ "$resolved" = "$tag" ]; then
            say "install.sh" "resolves to $tag"
        else
            bad "install.sh" "${resolved:-<empty>}" "the newest release is $tag but the redirect says otherwise"
        fi
    else
        say "install.sh" "not checked, $tag is not the newest"
    fi
fi

echo
if [ "$fail" -eq 0 ]; then
    echo "$tag passes every check: signed, checksummed, and the binary runs."
    exit 0
fi
echo "$fail check(s) failed for $tag."
exit 1
