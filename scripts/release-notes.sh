#!/usr/bin/env bash
# Print the changelog section for a tag, for use as the release body.
#
# The alternative is GitHub's generated notes, which list commits. Someone reading a
# release wants to know what they can now do. That is written once, in CHANGELOG.md, by
# whoever knew why the release exists. Commit titles are a worse second copy of it.
#
# Usage: scripts/release-notes.sh v0.6.23
# Exits 1 when the file has no section for that version, so a caller can fall back or
# refuse rather than publish an empty page.
set -euo pipefail

version="${1:?usage: release-notes.sh <tag>}"
version="${version#v}"

if [[ ! -f CHANGELOG.md ]]; then
    echo "no CHANGELOG.md in $PWD" >&2
    exit 1
fi

notes="$(awk -v want="$version" '
    $0 ~ "^## \\[" want "\\]" { inside = 1; next }
    inside && /^## \[/ { exit }
    inside { print }
' CHANGELOG.md | sed -e '/./,$!d')"

if [[ -z "${notes//[[:space:]]/}" ]]; then
    echo "CHANGELOG.md has no section for $version" >&2
    exit 1
fi

printf '%s\n' "$notes"
