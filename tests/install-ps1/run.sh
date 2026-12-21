#!/usr/bin/env bash
# Execute install.ps1 without a Windows machine, and check that it refuses to
# install anything it cannot verify.
#
#   ./tests/install-ps1/run.sh
#
# Uses the release files of the latest GitHub release as fixtures, so this also
# catches the case where a release is published with a SHA256SUMS that does not
# match its own assets - which would break every Windows install.
#
# Runs under `pwsh` when it is installed (GitHub's ubuntu runners have it), and
# under a PowerShell container otherwise. No Windows required, no privileges
# required.
set -uo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
installer="$repo/install.ps1"
repo_slug="${CUDAMGR_REPO:-cudamgr/cudamgr}"
asset="cudamgr-x86_64-pc-windows-msvc.exe"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

die() { echo "error: $*" >&2; exit 1; }

# --- fixtures ---------------------------------------------------------------
#
# Real release bytes, not a hand-made stub: the point is to run the installer
# against what users actually download.

mkdir -p "$work/fx"
if [ -n "${FIXTURES_SRC:-}" ]; then
    cp "$FIXTURES_SRC/$asset" "$FIXTURES_SRC/SHA256SUMS" "$work/fx/" \
        || die "FIXTURES_SRC must contain $asset and SHA256SUMS"
    # Optional until 0.7.0 ships one; the signed path is skipped when it is absent.
    [ -f "$FIXTURES_SRC/SHA256SUMS.sig" ] && cp "$FIXTURES_SRC/SHA256SUMS.sig" "$work/fx/"
else
    # Send the token when CI provides one: shared runner addresses burn through
    # the unauthenticated GitHub API limit, and a flaky gate is worse than none.
    auth=()
    [ -n "${GITHUB_TOKEN:-}" ] && auth=(-H "Authorization: Bearer $GITHUB_TOKEN")
    tag="$(curl -fsSL "${auth[@]}" "https://api.github.com/repos/$repo_slug/releases/latest" \
        | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -1)"
    [ -n "$tag" ] || die "could not read the latest release tag for $repo_slug"
    base="https://github.com/$repo_slug/releases/download/$tag"
    echo "fixtures: $repo_slug $tag"
    for f in "$asset" SHA256SUMS; do
        curl -fsSL -o "$work/fx/$f" "$base/$f" || die "could not download $f from $tag"
    done
    # 0.7.0 is the first signed release, and this harness runs against whatever is latest,
    # so the signature is fetched when the release has one and ignored when it does not.
    curl -fsSL -o "$work/fx/SHA256SUMS.sig" "$base/SHA256SUMS.sig" 2>/dev/null || true
fi

# The published hashes must match the published assets. If they do not, the
# installer is not at fault and every Windows install is broken.
( cd "$work/fx" && sha256sum -c --ignore-missing SHA256SUMS >/dev/null 2>&1 ) \
    || die "SHA256SUMS does not match the published assets - a real release bug"

corrupt="$work/corrupt"
cp -r "$work/fx" "$corrupt"
printf 'X' | dd of="$corrupt/$asset" bs=1 seek=1000 conv=notrunc 2>/dev/null \
    || die "could not corrupt the asset fixture"

no_entry="$work/no-entry"
mkdir -p "$no_entry"
cp "$work/fx/$asset" "$no_entry/"
grep -v "windows-msvc" "$work/fx/SHA256SUMS" > "$no_entry/SHA256SUMS"

# --- runner -----------------------------------------------------------------
#
# pwsh is used directly when present; the container is the fallback for machines
# without PowerShell. Both run the same harness against the same fixtures.

powerShellImage="mcr.microsoft.com/powershell:lts-alpine-3.20"
have_pwsh=0
command -v pwsh >/dev/null 2>&1 && have_pwsh=1

run_case() {
    local name="$1" fxdir="$2" expect="$3"
    shift 3
    local -a envs=("$@")
    local out="$work/out-$name" log="$work/log-$name.txt"
    rm -rf "$out" && mkdir -p "$out" && chmod 777 "$out"

    if [ "$have_pwsh" -eq 1 ]; then
        env "${envs[@]}" \
            FIXTURES="$fxdir" INSTALLER="$installer" CUDAMGR_INSTALL_DIR="$out" \
            pwsh -NoLogo -File "$here/harness.ps1" > "$log" 2>&1
    else
        local -a docker_env=()
        for e in "${envs[@]}"; do docker_env+=(-e "$e"); done
        docker run --rm \
            -v "$here:/harness:ro" \
            -v "$installer:/work/install.ps1:ro" \
            -v "$fxdir:/fixtures:ro" \
            -v "$out:/tmp/cudamgr-install" \
            -e FIXTURES=/fixtures \
            -e INSTALLER=/work/install.ps1 \
            -e CUDAMGR_INSTALL_DIR=/tmp/cudamgr-install \
            "${docker_env[@]}" \
            "$powerShellImage" pwsh -NoLogo -File /harness/harness.ps1 > "$log" 2>&1
    fi
    local rc=$?

    local installed refused=no
    installed="$(ls -A "$out" 2>/dev/null | wc -l)"
    grep -qiE 'checksum mismatch|could not download SHA256SUMS|no entry for|signature' "$log" && refused=yes

    local verdict=FAIL
    if [ "$expect" = install ]; then
        # A signed release that verifies has to actually install; the refusal cases below
        # prove the other direction, and a suite that only ever expects failure cannot tell
        # a working check from one that rejects everything.
        if [ "$rc" -eq 0 ] && [ "$installed" -gt 0 ] && grep -q 'signature ok' "$log"; then
            verdict=PASS
        fi
    elif [ "$rc" -ne 0 ] && [ "$refused" = yes ] && [ "$installed" -eq 0 ]; then
        verdict=PASS
    fi
    printf '%-22s %s\n' "$name" "$verdict"
    grep -iE 'checksum mismatch|could not download SHA256SUMS|no entry for|signature' "$log" \
        | head -1 | sed 's/^/    /'
    [ "$verdict" = PASS ]
}

failures=0
# 0.7.0 and later are signed, so the pinned version below is the first one that makes the
# installer check the signature at all. The fixtures carry the release's own .sig.
signed_sums="$work/tampered-sums"
cp -r "$work/fx" "$signed_sums"
printf 'x' >> "$signed_sums/SHA256SUMS"

run_case "signed release installs" "$work/fx" install CUDAMGR_VERSION=v0.7.0 \
    || failures=$((failures + 1))
run_case "wrong signature" "$signed_sums" refuse CUDAMGR_VERSION=v0.7.0 \
    || failures=$((failures + 1))
run_case "missing signature" "$work/fx" refuse CUDAMGR_VERSION=v0.7.0 NO_SIG=1 \
    || failures=$((failures + 1))
run_case "corrupt asset" "$corrupt" refuse     || failures=$((failures + 1))
run_case "no SHA256SUMS" "$work/fx" refuse NO_SUMS=1 || failures=$((failures + 1))
run_case "no entry for asset" "$no_entry" refuse || failures=$((failures + 1))

# Control: the untouched fixtures must install. Without it, the three refusals
# above could be explained by a harness that never worked in the first place.
control_out="$work/out-control"
rm -rf "$control_out" && mkdir -p "$control_out" && chmod 777 "$control_out"
if [ "$have_pwsh" -eq 1 ]; then
    FIXTURES="$work/fx" INSTALLER="$installer" CUDAMGR_INSTALL_DIR="$control_out" \
        pwsh -NoLogo -File "$here/harness.ps1" > "$work/log-control.txt" 2>&1
else
    docker run --rm \
        -v "$here:/harness:ro" \
        -v "$installer:/work/install.ps1:ro" \
        -v "$work/fx:/fixtures:ro" \
        -v "$control_out:/tmp/cudamgr-install" \
        -e FIXTURES=/fixtures \
        -e INSTALLER=/work/install.ps1 \
        -e CUDAMGR_INSTALL_DIR=/tmp/cudamgr-install \
        "$powerShellImage" pwsh -NoLogo -File /harness/harness.ps1 > "$work/log-control.txt" 2>&1
fi
# The shim models the value a real user has: REG_EXPAND_SZ holding a %VAR% reference. The
# assertion is the same property the Windows-only test measures against the real registry.
if grep -q 'registry-calls:.*:ExpandString:.*%USERPROFILE%' "$work/log-control.txt"; then
    printf '%-22s %s\n' "PATH keeps its reference" PASS
else
    printf '%-22s %s\n' "PATH keeps its reference" FAIL
    grep '^registry-calls:' "$work/log-control.txt" | sed 's/^/    /'
    failures=$((failures + 1))
fi

if [ -f "$control_out/cudamgr.exe" ] && grep -q 'HARNESS-OK' "$work/log-control.txt"; then
    printf '%-22s %s\n' "control (real fixtures)" PASS
    grep '^registry-calls:' "$work/log-control.txt" | sed 's/^/    /'
else
    printf '%-22s %s\n' "control (real fixtures)" FAIL
    tail -5 "$work/log-control.txt" | sed 's/^/    /'
    failures=$((failures + 1))
fi

if [ "$failures" -ne 0 ]; then
    echo
    echo "$failures case(s) failed"
    exit 1
fi
echo
echo "install.ps1 behaves: installs what it can verify, refuses what it cannot."
