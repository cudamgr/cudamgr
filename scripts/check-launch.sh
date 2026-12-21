#!/usr/bin/env bash
# The launch gate, as one command.
#
# Four numbers have to agree before a launch post goes out: the tag `install.sh` resolves,
# the tag the GitHub API calls latest, the newest entry in `CHANGELOG.md`, and the crate
# version. When they disagree the copy promises a build the installer will not deliver,
# which is exactly what happened once: v0.1.1 was tagged but left as a draft, install.sh
# resolved v0.1.0, and the launch comment named a version whose LICENSE bug aborted the
# install (docs/audits/launch-readiness-2026-12-21.md).
#
# This is deliberately not in CI. Between releases `CHANGELOG.md` has an `Unreleased`
# section and the check would be red for the normal state of the repository. It is for the
# morning of a launch, and for the end of a release.
set -uo pipefail

repo="${CUDAMGR_REPO:-cudamgr/cudamgr}"
fail=0

say() { printf '%-22s %s\n' "$1" "$2"; }
bad() { printf '%-22s %s  <-- %s\n' "$1" "$2" "$3"; fail=$((fail + 1)); }

api_tag="$(curl -fsS "https://api.github.com/repos/$repo/releases/latest" 2>/dev/null |
    sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -1)"
redirect_tag="$(curl -fsSI "https://github.com/$repo/releases/latest" 2>/dev/null |
    sed -n 's/^[Ll]ocation: .*\/tag\/\(.*\)\r$/\1/p' | head -1)"

changelog_tag="$(grep -m1 '^## \[[0-9]' CHANGELOG.md 2>/dev/null |
    sed -n 's/^## \[\([^]]*\)\].*/v\1/p')"
crate_tag="v$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)"

say "API latest" "${api_tag:-<none>}"
say "install.sh resolves" "${redirect_tag:-<none>}"
say "CHANGELOG newest" "${changelog_tag:-<none>}"
say "Cargo.toml" "${crate_tag:-<none>}"

for pair in "API latest:$api_tag:redirect_tag" "redirect:$redirect_tag:api_tag"; do
    name="${pair%%:*}"
    value="${pair#*:}"
    value="${value%%:*}"
    if [[ -z "$value" ]]; then
        bad "$name" "<empty>" "could not read it; check network or rate limit"
    fi
done

if [[ -n "$api_tag" && -n "$redirect_tag" && "$api_tag" != "$redirect_tag" ]]; then
    bad "install.sh" "$redirect_tag" "install.sh would serve $redirect_tag while the API says $api_tag"
fi
if [[ -n "$changelog_tag" && -n "$api_tag" && "$changelog_tag" != "$api_tag" ]]; then
    bad "CHANGELOG" "$changelog_tag" "the newest entry is not the latest release"
fi
if [[ -n "$crate_tag" && -n "$api_tag" && "$crate_tag" != "$api_tag" ]]; then
    bad "Cargo.toml" "$crate_tag" "the crate version is not the latest release"
fi

# One release asset list, so a release that published nothing does not pass.
assets="$(curl -fsS "https://api.github.com/repos/$repo/releases/latest" 2>/dev/null |
    grep -c '"name": "cudamgr-' || true)"
if [[ "${assets:-0}" -lt 4 ]]; then
    bad "assets" "$assets" "expected at least four cudamgr-* assets, the release may be empty"
fi

echo
if [[ $fail -eq 0 ]]; then
    echo "PASS  $api_tag is the latest release, what install.sh resolves, the newest"
    echo "      CHANGELOG entry and the crate version. Safe to paste launch copy that"
    echo "      names $api_tag."
    exit 0
fi
echo "FAIL  $fail mismatch(es). Cut the release, or fix the copy. Do not edit a version"
echo "      number down to match a stale release: the copy is the promise."
exit 1
