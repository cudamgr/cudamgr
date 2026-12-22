#!/usr/bin/env bash
# Run the Windows binary off Windows, under Wine, and check what only it can show.
#
#   ./tests/windows-wine/run.sh                     # the latest release's .exe
#   ./tests/windows-wine/run.sh path/to/cudamgr.exe # a specific build
#
# `cargo test` on windows-latest covers Windows *logic*. It does not run the
# artifact we publish: the .exe from the release, with its static CRT and its
# import table. Wine is not Windows, and this does not pretend otherwise — but it
# executes the shipped binary end to end, which nothing else in this repository
# does, and it needs no Windows licence.
#
# What it is actually good for: `cudamgr init` decides which shell to render from
# the platform, and on Windows that must be PowerShell. Here that decision runs.
set -uo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"

image="scottyhardy/docker-wine:latest"
work="$(mktemp -d)"
# `mktemp -d` is 0700. The Wine image runs as an unprivileged user, so it cannot
# traverse a 0700 directory even though Docker itself mounted it as root — and
# the symptom is not "permission denied", it is wine printing nothing at all.
chmod 755 "$work"
trap 'rm -rf "$work"' EXIT

die() { echo "error: $*" >&2; exit 1; }

command -v docker >/dev/null 2>&1 || die "docker is required"

# --- the binary under test ---------------------------------------------------

exe="${1:-}"
if [ -z "$exe" ]; then
    repo_slug="${CUDAMGR_REPO:-cudamgr/cudamgr}"
    auth=()
    [ -n "${GITHUB_TOKEN:-}" ] && auth=(-H "Authorization: Bearer $GITHUB_TOKEN")
    tag="$(curl -fsSL "${auth[@]}" "https://api.github.com/repos/$repo_slug/releases/latest" \
        | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -1)"
    [ -n "$tag" ] || die "could not read the latest release tag"
    echo "binary: $repo_slug $tag (published executable)"
    curl -fsSL -o "$work/cudamgr.exe" \
        "https://github.com/$repo_slug/releases/download/$tag/cudamgr-x86_64-pc-windows-msvc.exe" \
        || die "could not download the Windows asset"
    exe="$work/cudamgr.exe"
else
    [ -f "$exe" ] || die "no such file: $exe"
    cp "$exe" "$work/cudamgr.exe"
    echo "binary: $exe"
fi

# --- assertions --------------------------------------------------------------
#
# One container per assertion would pay Wine's prefix setup each time, so all of
# them run in one shell inside one container and report back with markers.

script="$work/inside.sh"
cat > "$script" <<'INSIDE'
export WINEDEBUG=-all
exe=/w/cudamgr.exe
fail=0
err=/tmp/wine.log

# Wine's own complaints are noise when it works and the only useful thing when it
# does not, so they go to a file and are printed only on failure. Hiding them
# unconditionally is how the first CI run failed with four empty strings.
wine_run() { wine "$exe" "$@" 2>"$err" | tr -d '\r'; }

echo "context: uid=$(id -u) home=$HOME"
ls -l "$exe" || echo "context: $exe is missing"

check() { # label, condition-already-evaluated-in-$ok, detail
    if [ "$2" = ok ]; then printf '%-38s PASS\n' "$1"; else printf '%-38s FAIL %s\n' "$1" "$3"; fail=1; fi
}

out="$(wine_run --version)"
case "$out" in cudamgr\ *) ok=ok ;; *) ok=no ;; esac
check "prints its version on Windows" "$ok" "got: ${out:-<empty>}"

out="$(wine_run list --json)"
if [ -n "$out" ] && printf '%s' "$out" | grep -q '"schema_version": 1' \
   && printf '%s' "$out" | grep -q '"ok": true'; then ok=ok; else ok=no; fi
check "list --json is one valid envelope" "$ok" "got: ${out:0:80}"

# The decision this test exists for: on Windows the default shell is PowerShell.
out="$(wine_run init)"
if printf '%s' "$out" | grep -q 'PROFILE' && printf '%s' "$out" | grep -qi 'powershell'; then ok=ok; else ok=no; fi
check "init renders a PowerShell hook" "$ok" "got: $(printf '%s' "$out" | head -1)"

# doctor judges the host, so a non-zero exit is fine here; the document is the point.
out="$(wine_run doctor --json)"
if [ -n "$out" ] && printf '%s' "$out" | grep -q '"name": "Windows"'; then ok=ok; else ok=no; fi
check "doctor sees a Windows host" "$ok" "got: $(printf '%s' "$out" | head -c 80)"

# `runnable` is three-valued by design, and this is the one place the null case can
# be observed on a real artifact: no nvidia-smi under Wine means nobody could judge,
# which must serialize as null and never as true.
out="$(wine_run list --available --json)"
if printf '%s' "$out" | grep -q '"runnable": null'; then ok=ok; else ok=no; fi
check "no driver serializes runnable as null" "$ok" "got: $(printf '%s' "$out" | head -c 120)"

# --- the registry round-trip -------------------------------------------------
# `use` rewrites HKCU\Environment\Path in place. Writing REG_SZ where the value
# was REG_EXPAND_SZ turns every %VAR% entry in the user's PATH into literal text -
# a silent change to state we do not own. Real Windows is the authority here; Wine
# implements the same registry API, so this runs the winreg calls rather than
# modelling them, which is what the crate's tests do.
cdrive="$(winepath -u 'C:\' 2>/dev/null | tr -d '\r\n')"
# 0.6.19 moved the registry from `%LOCALAPPDATA%\cudamgr` to `%USERPROFILE%\.cudamgr`,
# next to the trees. Writing the old location here is not a harmless anachronism: the
# one-time migration carries only entries whose tree sits under the new root, and this
# test's tree is `C:\cudamgr-test`, so the entry was dropped, the registry came back
# empty, and `use` said the version was not installed. It was green only because the
# weekly run had not happened since the move.
profile="$(wine cmd /c 'echo %USERPROFILE%' 2>/dev/null | tr -d '\r\n')"
profile_unix="$(winepath -u "$profile" 2>/dev/null | tr -d '\r\n')"
ok=no
detail="could not reach the registry through winepath/cmd"
if [ -n "$cdrive" ] && [ -n "$profile_unix" ]; then
    mkdir -p "$cdrive/cudamgr-test/12.6.3/bin" "$profile_unix/.cudamgr"
    : > "$cdrive/cudamgr-test/12.6.3/bin/nvcc.exe"
    cat > "$profile_unix/.cudamgr/registry.json" <<'REG'
{"versions":[{"version":"12.6.3","install_path":"C:/cudamgr-test/12.6.3","is_active":false,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}],"active_version":null}
REG
    wine reg add 'HKCU\Environment' /v Path /t REG_EXPAND_SZ \
        /d '%SystemRoot%\system32;%USERPROFILE%\AppData\Local\Microsoft\WindowsApps' /f >/dev/null 2>&1
    wine_run use 12.6.3 >/dev/null
    q="$(wine reg query 'HKCU\Environment' /v Path 2>/dev/null | tr -d '\r')"
    if printf '%s' "$q" | grep -q 'REG_EXPAND_SZ' \
       && printf '%s' "$q" | grep -q '%SystemRoot%' \
       && printf '%s' "$q" | grep -q 'cudamgr-test'; then ok=ok; else ok=no; fi
    detail="type/value: $(printf '%s' "$q" | tail -1 | cut -c1-90) registry: $(ls "$profile_unix/.cudamgr" 2>/dev/null | tr '\n' ' ')"
fi
check "use keeps PATH REG_EXPAND_SZ" "$ok" "$detail"

# The other direction. A PATH that is a plain REG_SZ must stay REG_SZ: promoting it
# to REG_EXPAND_SZ would start expanding % sequences the user wrote literally, which
# is the same class of unowned change. Together these two prove the type is read and
# preserved rather than assumed in one direction.
wine reg add 'HKCU\Environment' /v Path /t REG_SZ \
    /d 'C:\plain\bin;C:\100%done' /f >/dev/null 2>&1
wine_run use 12.6.3 >/dev/null
q="$(wine reg query 'HKCU\Environment' /v Path 2>/dev/null | tr -d '\r')"
if printf '%s' "$q" | grep -q 'REG_SZ' \
   && ! printf '%s' "$q" | grep -q 'REG_EXPAND_SZ' \
   && printf '%s' "$q" | grep -q 'cudamgr-test' \
   && printf '%s' "$q" | grep -q '100%done'; then ok=ok; else ok=no; fi
check "use keeps PATH REG_SZ plain" "$ok" "type/value: $(printf '%s' "$q" | tail -1 | cut -c1-90)"

# The two fields whose Windows behaviour is a decision, not an accident, asserted
# after the registry setup above so a selection exists to describe.
# `path_shadow` must be there: a Windows PATH is ordered like any other, and 0.18.0
# taught the binary to walk it for `nvcc.exe`. `lib_shadow` must be absent: the DLL
# loader does not read LD_LIBRARY_PATH, and the check declines to guess rather than
# reproduce a search order it cannot verify. Both are asserted, because "the field
# came out empty" and "the field was never meant to exist here" print the same JSON
# to a careless reader.
out="$(wine_run current --json)"
if printf '%s' "$out" | grep -q '"path_shadow"' \
   && printf '%s' "$out" | grep -q '"active_on_path"' \
   && ! printf '%s' "$out" | grep -q '"lib_shadow"'; then ok=ok; else ok=no; fi
check "current has path_shadow, no lib_shadow" "$ok" "got: $(printf '%s' "$out" | tr -d '\n' | head -c 160)"

if [ "$fail" -ne 0 ] && [ -s "$err" ]; then
    echo
    echo "wine stderr (first 10 lines):"
    grep -vE 'fixme:|^0[0-9a-f]{3}:' "$err" | head -10 | sed 's/^/    /'
fi

exit "$fail"
INSIDE

chmod +x "$script"
# `seccomp=unconfined`: on a GitHub runner the default Docker profile makes
# wineserver fail immediately with `wine: socket : Function not implemented`,
# which reads like a bug in our binary and is not. This container runs a Wine
# prefix and one offline executable; nothing else is loosened.
docker run --rm \
    --security-opt seccomp=unconfined \
    -v "$work:/w:ro" -v "$script:/inside.sh:ro" \
    "$image" bash /inside.sh
rc=$?

echo
if [ "$rc" -ne 0 ]; then
    echo "the shipped Windows binary misbehaved under Wine"
    exit 1
fi
echo "the shipped Windows binary runs, and its Windows branch is the one that runs."
