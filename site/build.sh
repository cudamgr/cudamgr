#!/usr/bin/env bash
# Build the published site from this directory.
#
# `site/index.html` is the source. The live site at cudamgr.github.io is a copy
# with two path rewrites, because it is served from the repository root while the
# assets live beside the page here. That rewrite used to be done by hand, and it
# drifted: the deployed page carried an alt-text fix that the source never got,
# so re-deploying from source would have silently reverted it.
#
# This script is the whole build. There is no bundler, no minifier and no
# template step, deliberately — the page is one file and its assets.
#
#   ./site/build.sh /path/to/pages-repo     # write the deployable page
#   ./site/build.sh /path/to/pages-repo --check   # fail if it is stale
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
dest="${1:-}"
mode="${2:-}"

if [ -z "$dest" ]; then
    echo "usage: $(basename "$0") <pages-repo> [--check]" >&2
    exit 2
fi

rewrite() {
    sed -e 's|\.\./assets/|assets/|g' \
        -e 's|data-src="demo-poster.png"|data-src="assets/demo/poster.png"|' \
        "$here/index.html"
}

if [ "$mode" = "--check" ]; then
    if diff -q <(rewrite) "$dest/index.html" >/dev/null; then
        echo "site: $dest/index.html is up to date"
        exit 0
    fi
    echo "site: $dest/index.html is stale — run ./site/build.sh $dest" >&2
    diff <(rewrite) "$dest/index.html" | head -20 >&2
    exit 1
fi

rewrite > "$dest/index.html"
echo "site: wrote $dest/index.html"
