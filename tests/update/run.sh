#!/usr/bin/env bash
# The self-updater writes over the binary that is running, so the one property that has to
# hold is that it refuses bytes nobody signed for. That cannot be tested against GitHub:
# the releases are real, the digests are right, and a failure there looks like a network
# problem rather than a policy.
#
# So this serves a fake release from a local directory and asks the real binary to update
# from it, with `CUDAMGR_VERSION` pinned (no release lookup) and `CUDAMGR_BASE_URL` pointed
# at the server. The replacement asset is a shell script with a marker, so "the file was
# replaced" and "the file was left alone" are both observable facts.
#
# Every refusal case also compares the digest of the target before and after: an updater
# that reports a refusal and quietly half-writes is worse than one that does not check.
#
# Since 0.7.0 the release has to be signed, so this generates a throwaway ed25519 key,
# signs its fake SHA256SUMS with it, and hands the binary the public half through
# `CUDAMGR_TRUSTED_KEY`. That is the same seam a fleet with its own mirror uses. The
# cases that matter now are the ones where the signature is absent, wrong, or from
# another key, because those are the states a hostile mirror would be in.
set -uo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
bin="${CUDAMGR_BIN:-$repo_root/target/debug/cudamgr}"

if [[ ! -x "$bin" ]]; then
    echo "error: no cudamgr binary at $bin (cargo build first)" >&2
    exit 2
fi
if ! command -v python3 >/dev/null 2>&1; then
    echo "error: python3 is needed to serve the fake release" >&2
    exit 2
fi
if ! command -v openssl >/dev/null 2>&1; then
    echo "error: openssl is needed to sign the fake release" >&2
    exit 2
fi

work="$(mktemp -d)"
server_pid=""
cleanup() {
    [[ -n "$server_pid" ]] && kill "$server_pid" 2>/dev/null
    rm -rf "$work"
}
trap cleanup EXIT INT TERM

asset="cudamgr-x86_64-unknown-linux-musl"
if [[ "$(uname -s)" == "Darwin" ]]; then
    echo "error: this harness only knows the Linux asset names" >&2
    exit 2
fi

# The replacement. Not a binary: a script that says which file it is, so the assertions do
# not need to know anything about the build.
mkdir -p "$work/www/ok"
printf '#!/bin/sh\necho replaced-by-the-local-release\n' > "$work/www/ok/$asset"
chmod 755 "$work/www/ok/$asset"
good_digest="$(sha256sum "$work/www/ok/$asset" | awk '{print $1}')"
printf '%s  %s\n' "$good_digest" "$asset" > "$work/www/ok/SHA256SUMS"

# The signing key for this run, and the two ways a release can be signed badly.
openssl genpkey -algorithm ed25519 -out "$work/release.key" 2>/dev/null
openssl pkey -in "$work/release.key" -pubout -out "$work/release.pem"
CUDAMGR_TRUSTED_KEY="$(openssl pkey -in "$work/release.key" -pubout -outform DER |
    tail -c 32 | od -An -tx1 | tr -d ' \n')"
export CUDAMGR_TRUSTED_KEY

# A second key, for a signature that is real but not ours.
openssl genpkey -algorithm ed25519 -out "$work/other.key" 2>/dev/null

sign() {
    openssl pkeyutl -sign -inkey "${2:-$work/release.key}" -rawin \
        -in "$1/SHA256SUMS" -out "$1/SHA256SUMS.sig" 2>/dev/null
}

# A digest that is well formed and wrong.
mkdir -p "$work/www/bad-digest"
cp "$work/www/ok/$asset" "$work/www/bad-digest/$asset"
printf '%s  %s\n' "$(printf '0%.0s' {1..64})" "$asset" > "$work/www/bad-digest/SHA256SUMS"

# A sums file that covers a different file.
mkdir -p "$work/www/no-entry"
cp "$work/www/ok/$asset" "$work/www/no-entry/$asset"
printf '%s  %s\n' "$good_digest" "cudamgr-aarch64-unknown-linux-musl" > "$work/www/no-entry/SHA256SUMS"

# No sums file at all.
mkdir -p "$work/www/no-sums"
cp "$work/www/ok/$asset" "$work/www/no-sums/$asset"

# Sums and a correct digest, but nothing signs them.
mkdir -p "$work/www/unsigned"
cp "$work/www/ok/$asset" "$work/www/unsigned/$asset"
cp "$work/www/ok/SHA256SUMS" "$work/www/unsigned/SHA256SUMS"

# A signature from a key this build does not trust.
mkdir -p "$work/www/other-key"
cp "$work/www/ok/$asset" "$work/www/other-key/$asset"
cp "$work/www/ok/SHA256SUMS" "$work/www/other-key/SHA256SUMS"

# Every case that has sums gets a signature over exactly those bytes.
for dir in ok bad-digest no-entry; do
    sign "$work/www/$dir"
done
sign "$work/www/other-key" "$work/other.key"

# A real signature that no longer matches the sums beside it, which is what a release
# modified after signing looks like. Built after signing on purpose: signing the tampered
# bytes would make the case pass for the wrong reason.
mkdir -p "$work/www/bad-signature"
cp "$work/www/ok/$asset" "$work/www/bad-signature/$asset"
cp "$work/www/ok/SHA256SUMS" "$work/www/bad-signature/SHA256SUMS"
cp "$work/www/ok/SHA256SUMS.sig" "$work/www/bad-signature/SHA256SUMS.sig"
printf 'x' >> "$work/www/bad-signature/SHA256SUMS"

port="$(python3 - <<'PY'
import socket
s = socket.socket()
s.bind(('127.0.0.1', 0))
print(s.getsockname()[1])
s.close()
PY
)" || { echo "error: could not find a free port" >&2; exit 2; }

( cd "$work/www" && exec python3 -m http.server "$port" --bind 127.0.0.1 ) >"$work/server.log" 2>&1 &
server_pid=$!
for _ in $(seq 1 50); do
    curl -fsS "http://127.0.0.1:$port/ok/SHA256SUMS" >/dev/null 2>&1 && break
    sleep 0.1
done
curl -fsS "http://127.0.0.1:$port/ok/SHA256SUMS" >/dev/null 2>&1 ||
    { echo "error: local server did not start: $(tail -3 "$work/server.log")" >&2; exit 2; }

pass=0
fail=0
ok() { printf 'PASS  %s\n' "$1"; pass=$((pass + 1)); }
no() { printf 'FAIL  %s\n      %s\n' "$1" "$2"; fail=$((fail + 1)); }

# A fresh copy of the binary per case, because a successful update replaces it.
fresh_target() {
    local dir="$work/target-$1"
    mkdir -p "$dir"
    cp "$bin" "$dir/cudamgr"
    printf '%s' "$dir/cudamgr"
}

# $1 label, $2 case directory, $3 expected substring in the failure, $4 target
expect_refusal() {
    local label="$1" case_dir="$2" expect="$3" target="$4"
    local before after out status
    before="$(sha256sum "$target" | awk '{print $1}')"
    out="$(CUDAMGR_VERSION=v9.9.9 CUDAMGR_BASE_URL="http://127.0.0.1:$port/$case_dir" \
        "$target" update --yes 2>&1)"
    status=$?
    after="$(sha256sum "$target" | awk '{print $1}')"

    if [[ $status -eq 0 ]]; then
        no "$label" "exit 0, and it printed: $out"
        return
    fi
    if [[ "$out" != *"$expect"* ]]; then
        no "$label" "the message did not say '$expect': $out"
        return
    fi
    if [[ "$before" != "$after" ]]; then
        no "$label" "the binary changed anyway"
        return
    fi
    # A temp file left behind would be an empty binary waiting to be run by a PATH lookup.
    if [[ -n "$(find "$(dirname "$target")" -name '.cudamgr-update-*' -o -name '.cudamgr-old-*' 2>/dev/null)" ]]; then
        no "$label" "temp files were left beside the binary"
        return
    fi
    ok "$label"
}

expect_refusal "a wrong digest is refused and nothing changes" bad-digest "checksum mismatch" "$(fresh_target bad)"
expect_refusal "sums with no signature are refused" unsigned "SHA256SUMS.sig" "$(fresh_target unsigned)"
expect_refusal "a signature over different bytes is refused" bad-signature "does not verify" "$(fresh_target badsig)"
expect_refusal "a signature from an untrusted key is refused" other-key "does not verify" "$(fresh_target otherkey)"
expect_refusal "SHA256SUMS with no line for this asset is refused" no-entry "no entry" "$(fresh_target noentry)"
expect_refusal "a missing SHA256SUMS is refused" no-sums "SHA256SUMS" "$(fresh_target nosums)"

# The happy path, with the target being a copy of the real binary.
target="$(fresh_target ok)"
out="$(CUDAMGR_VERSION=v9.9.9 CUDAMGR_BASE_URL="http://127.0.0.1:$port/ok" "$target" update --yes 2>&1)"
status=$?
if [[ $status -ne 0 ]]; then
    no "a verified download replaces the binary" "exit $status: $out"
elif [[ "$("$target" 2>&1)" != "replaced-by-the-local-release" ]]; then
    no "a verified download replaces the binary" "the file after update does not run the new content"
else
    if [[ "$(stat -c '%a' "$target")" == "755" ]]; then
        ok "a verified download replaces the binary, and it is executable"
    else
        no "a verified download replaces the binary" "mode is $(stat -c '%a' "$target"), not 755"
    fi
fi

# The same happy path, with the tag given on the command line instead of through
# CUDAMGR_VERSION. That is the spelling an air-gapped site uses, and it has to reach the
# same code path as the environment variable the fixtures use.
target="$(fresh_target flag)"
out="$(env -u CUDAMGR_VERSION CUDAMGR_BASE_URL="http://127.0.0.1:$port/ok" \
    "$target" update --yes --version v9.9.9 2>&1)"
status=$?
if [[ $status -ne 0 ]]; then
    no "the tag can be given on the command line" "exit $status: $out"
elif [[ "$("$target" 2>&1)" != "replaced-by-the-local-release" ]]; then
    no "the tag can be given on the command line" "the file after update does not run the new content"
else
    ok "the tag can be given on the command line"
fi

# The follow-up command has to keep the named release, or a mirror user is sent back to
# GitHub by the very hint that is supposed to help them.
target="$(fresh_target hint)"
out="$(env -u CUDAMGR_VERSION "$target" update --check --version v9.9.9 2>&1)"
if [[ "$out" == *"cudamgr update --yes --version v9.9.9"* ]]; then
    ok "a named release stays named in the follow-up command"
else
    no "a named release stays named in the follow-up command" "$out"
fi

# A tag that is not a tag must be refused before any request is made.
target="$(fresh_target badtag)"
out="$(env -u CUDAMGR_VERSION "$target" update --check --version 'v9.9.9/../../etc/passwd' 2>&1)"
status=$?
if [[ $status -ne 0 && "$out" == *"not a release tag"* ]]; then
    ok "a tag that is a path is refused"
else
    no "a tag that is a path is refused" "exit $status: $out"
fi

# A pinned tag older than the running build must not be installed over it.
target="$(fresh_target older)"
out="$(CUDAMGR_VERSION=v0.0.1 CUDAMGR_BASE_URL="http://127.0.0.1:$port/ok" "$target" update --yes 2>&1)"
status=$?
# The handler says "is the newest release" and exits 0 without touching the file.
if [[ $status -eq 0 && "$out" == *"is the newest release"* && ! -L "$target" ]]; then
    ok "an older pinned tag is not installed over a newer build"
else
    no "an older pinned tag is not installed over a newer build" "exit $status: $out"
fi

printf '\n%d passed, %d failed\n' "$pass" "$fail"
[[ $fail -eq 0 ]]
