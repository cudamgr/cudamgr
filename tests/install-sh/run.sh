#!/usr/bin/env bash
# Execute install.sh's verification path, on purpose, in every direction.
#
#   ./tests/install-sh/run.sh
#
# install.sh is the first thing a Linux user runs and the only thing standing
# between a corrupted download and their PATH. The happy path gets exercised by
# hand; the refusals had never been tested. They are now, against a local server
# so the run needs no network and no real release.
#
# The installer's own code runs unmodified. The only thing redirected is the
# download root, through CUDAMGR_BASE_URL — the documented mirror override, which
# exists for air-gapped installs and is exercised here for the same reason.
set -uo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
repo_root="$repo"
installer="$repo/install.sh"

work="$(mktemp -d)"
server_pid=""
cleanup() {
    [ -n "$server_pid" ] && kill "$server_pid" 2>/dev/null
    rm -rf "$work"
}
trap cleanup EXIT

die() { echo "error: $*" >&2; exit 1; }

# --- fixtures ---------------------------------------------------------------
#
# A real release asset would be 5 MB of download for a test that only moves it
# around. A small file is enough: install.sh never executes the binary, it only
# verifies and installs it. What must be real is the *relationship* between the
# file and SHA256SUMS.

asset="cudamgr-x86_64-unknown-linux-musl"
serve="$work/serve"
mkdir -p "$serve"
head -c 4096 /dev/urandom > "$serve/$asset"
( cd "$serve" && sha256sum "$asset" > SHA256SUMS )

corrupt="$work/corrupt" && mkdir -p "$corrupt"
cp "$serve/$asset" "$corrupt/$asset"
cp "$serve/SHA256SUMS" "$corrupt/SHA256SUMS"
printf 'X' | dd of="$corrupt/$asset" bs=1 seek=100 conv=notrunc 2>/dev/null \
    || die "could not corrupt the fixture"

no_entry="$work/no-entry" && mkdir -p "$no_entry"
cp "$serve/$asset" "$no_entry/$asset"
printf '%s  %s\n' "$(sha256sum "$serve/SHA256SUMS" | cut -d' ' -f1)" 'something-else' \
    > "$no_entry/SHA256SUMS"

# install.sh picks the asset name from `uname -m`. This is the ARM one.
arm_asset="cudamgr-aarch64-unknown-linux-musl"
arm="$work/arm" && mkdir -p "$arm"
head -c 4096 /dev/urandom > "$arm/$arm_asset"
( cd "$arm" && sha256sum "$arm_asset" > SHA256SUMS )

no_sums="$work/no-sums" && mkdir -p "$no_sums"
cp "$serve/$asset" "$no_sums/$asset"

# --- signing -----------------------------------------------------------------
#
# 0.7.0 is the first signed release, so the cases that exercise it pin a real version.
# A throwaway key stands in for the release key, handed over through
# CUDAMGR_RELEASE_PUBKEY, which is the same seam a fleet with its own mirror uses. The
# three states worth refusing are: no signature, a signature over other bytes, and a
# signature from a key that is not the one we trust.

openssl genpkey -algorithm ed25519 -out "$work/release.key" 2>/dev/null
openssl pkey -in "$work/release.key" -pubout -out "$work/release.pem"
test_pubkey="$(cat "$work/release.pem")"

signed_ok="$work/signed-ok" && mkdir -p "$signed_ok"
cp "$serve/$asset" "$signed_ok/$asset"
cp "$serve/SHA256SUMS" "$signed_ok/SHA256SUMS"
openssl pkeyutl -sign -inkey "$work/release.key" -rawin \
    -in "$signed_ok/SHA256SUMS" -out "$signed_ok/SHA256SUMS.sig"

signed_bad="$work/signed-bad" && mkdir -p "$signed_bad"
cp "$serve/$asset" "$signed_bad/$asset"
cp "$signed_ok/SHA256SUMS" "$signed_bad/SHA256SUMS"
cp "$signed_ok/SHA256SUMS.sig" "$signed_bad/SHA256SUMS.sig"
printf 'x' >> "$signed_bad/SHA256SUMS"

signed_missing="$work/signed-missing" && mkdir -p "$signed_missing"
cp "$serve/$asset" "$signed_missing/$asset"
cp "$serve/SHA256SUMS" "$signed_missing/SHA256SUMS"

# --- one server, three roots -------------------------------------------------
#
# Served as siblings so a single http.server covers every case, and each case
# gets a different CUDAMGR_BASE_URL.

root="$work/www"
mkdir -p "$root"
cp -r "$serve" "$root/ok"
cp -r "$corrupt" "$root/corrupt"
cp -r "$no_entry" "$root/no-entry"
cp -r "$no_sums" "$root/no-sums"
cp -r "$arm" "$root/arm"
cp -r "$signed_ok" "$root/signed-ok"
cp -r "$signed_bad" "$root/signed-bad"
cp -r "$signed_missing" "$root/signed-missing"

port="$(python3 - <<'PY'
import socket
s = socket.socket()
s.bind(('127.0.0.1', 0))
print(s.getsockname()[1])
s.close()
PY
)" || die "could not find a free port"

( cd "$root" && exec python3 -m http.server "$port" --bind 127.0.0.1 ) >"$work/server.log" 2>&1 &
server_pid=$!

# Wait for it to answer rather than sleeping and hoping.
for _ in $(seq 1 50); do
    curl -fsS "http://127.0.0.1:$port/ok/SHA256SUMS" >/dev/null 2>&1 && break
    sleep 0.1
done
curl -fsS "http://127.0.0.1:$port/ok/SHA256SUMS" >/dev/null 2>&1 \
    || die "local server did not start: $(tail -3 "$work/server.log")"

# --- cases ------------------------------------------------------------------

failures=0

# $1 label, $2 path under the server root, $3 expected outcome: "install" or "refuse",
# $4 version to pin (default is pre-0.7.0, so no signature is required)
run_case() {
    local label="$1" sub="$2" expect="$3" version="${4:-v0.0.0-test}"
    local dest="$work/dest-$sub"
    rm -rf "$dest" && mkdir -p "$dest"

    local log="$work/log-$sub.txt"
    CUDAMGR_VERSION="$version" \
    CUDAMGR_BASE_URL="http://127.0.0.1:$port/$sub" \
    CUDAMGR_RELEASE_PUBKEY="$test_pubkey" \
    CUDAMGR_INSTALL_DIR="$dest" \
        bash "$installer" >"$log" 2>&1
    local rc=$?

    local installed=0
    [ -f "$dest/cudamgr" ] && installed=1

    local verdict=FAIL reason=""
    if [ "$expect" = install ]; then
        if [ "$rc" -eq 0 ] && [ "$installed" -eq 1 ]; then
            verdict=PASS
        else
            reason="expected an install, rc=$rc installed=$installed"
        fi
    else
        # Refusing means: non-zero, a stated reason, and nothing left behind. The
        # last part is the one worth asserting — a refusal that still dropped a
        # binary would be worse than no check at all.
        if [ "$rc" -ne 0 ] && [ "$installed" -eq 0 ] \
            && grep -qiE 'checksum mismatch|could not download SHA256SUMS|no entry for|signature' "$log"; then
            verdict=PASS
        else
            reason="expected a refusal, rc=$rc installed=$installed"
        fi
    fi

    printf '%-24s %s\n' "$label" "$verdict"
    if [ "$verdict" = FAIL ]; then
        failures=$((failures + 1))
        echo "    $reason"
        tail -3 "$log" | sed 's/^/    /'
    else
        grep -iE 'checksum mismatch|could not download SHA256SUMS|no entry for|signature|Installed cudamgr' "$log" \
            | head -1 | sed 's/^/    /'
    fi
}

# `uname` comes from PATH, so a shim is enough to drive the real aarch64 branch
# on an x86_64 machine. install.sh used to refuse aarch64 outright with a message
# claiming NVIDIA ships x86_64 CUDA only, which is false - it publishes
# linux-aarch64 (Jetson) and linux-sbsa (Grace/Hopper).
shim="$work/shim" && mkdir -p "$shim"
cat > "$shim/uname" <<'SHIM'
#!/bin/sh
case "$1" in
    -m) echo aarch64 ;;
    *)  echo Linux ;;
esac
SHIM
chmod +x "$shim/uname"

run_case "control (good sums)"     ok        install
run_case "corrupt asset"           corrupt   refuse
run_case "no SHA256SUMS"           no-sums   refuse
run_case "no entry for asset"      no-entry  refuse

# The signed path, which only applies from 0.7.0 on.
run_case "signed release installs" signed-ok      install v9.9.9
run_case "wrong signature refused" signed-bad     refuse  v9.9.9
run_case "missing signature refused" signed-missing refuse v9.9.9

arm_dest="$work/dest-arm"
rm -rf "$arm_dest" && mkdir -p "$arm_dest"
PATH="$shim:$PATH" \
CUDAMGR_VERSION=v0.0.0-test \
CUDAMGR_BASE_URL="http://127.0.0.1:$port/arm" \
CUDAMGR_INSTALL_DIR="$arm_dest" \
    bash "$installer" >"$work/log-arm.txt" 2>&1
arm_rc=$?
if [ "$arm_rc" -eq 0 ] && [ -f "$arm_dest/cudamgr" ] \
    && grep -q "(aarch64-unknown-linux-musl)" "$work/log-arm.txt"; then
    printf '%-24s %s\n' "aarch64 gets its asset" PASS
else
    printf '%-24s %s\n' "aarch64 gets its asset" FAIL
    failures=$((failures + 1))
    tail -3 "$work/log-arm.txt" | sed 's/^/    /'
fi

# The refusal messages must name the asset, or the user cannot tell which file
# failed to verify.
if grep -q "$asset" "$work/log-corrupt.txt"; then
    printf '%-24s %s\n' "refusal names the file" PASS
else
    printf '%-24s %s\n' "refusal names the file" FAIL
    failures=$((failures + 1))
fi

# The key lives in three places: this repository's PEM, the copy embedded in install.sh,
# and the constant in the binary. Two of them can drift silently, and the failure mode is
# a release nobody can install. This compares the first two; the Rust test compares the
# second and third.
embedded="$(sed -n '/^RELEASE_PUBKEY=/,/END PUBLIC KEY/p' "$installer" |
    sed -e 's/^RELEASE_PUBKEY="\${CUDAMGR_RELEASE_PUBKEY:-//' -e 's/}"$//')"
if [ "$embedded" = "$(cat "$repo_root/release-keys/cudamgr-release.pem")" ]; then
    printf '%-24s %s\n' "install.sh pins the key" PASS
else
    printf '%-24s %s\n' "install.sh pins the key" FAIL
    failures=$((failures + 1))
fi

echo
if [ "$failures" -ne 0 ]; then
    echo "$failures case(s) failed"
    exit 1
fi
echo "install.sh verifies before it installs, and refuses what it cannot verify."
