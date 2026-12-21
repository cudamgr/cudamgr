#!/usr/bin/env bash
# `eval "$(cudamgr env)"` is the documented way to activate a toolkit, so the script it
# prints is executed by the user's shell with the user's privileges. Every path in it
# comes from outside the program: HOME, the install directory, and the registry.
#
# On 21 December 2026 the comment line carried the path unescaped, so a HOME of
# `/tmp/evil\nid > /tmp/PWNED\n#` put `id > /tmp/PWNED` on a line of its own. Sourcing
# the output ran it. This test is that bug, kept: for a set of hostile paths, the
# rendered script must run in a real shell and do nothing but set variables.
set -uo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
bin="${CUDAMGR_BIN:-$repo_root/target/debug/cudamgr}"

if [[ ! -x "$bin" ]]; then
    echo "error: no cudamgr binary at $bin (cargo build first)" >&2
    exit 2
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

pass=0
fail=0

check() {
    local name="$1" expected="$2" actual="$3"
    if [[ "$actual" == "$expected" ]]; then
        printf 'PASS  %s\n' "$name"
        pass=$((pass + 1))
    else
        printf 'FAIL  %s\n      expected: %q\n      actual:   %q\n' \
            "$name" "$expected" "$actual"
        fail=$((fail + 1))
    fi
}

# A HOME containing a newline and a command, registered as an installed toolkit, so
# both the comment and the quoted assignments see it.
run_case() {
    local label="$1" payload="$2"
    local home="$work/$label"
    local marker="$home/PWNED"
    # The marker path goes into the payload, so a command that ran leaves proof of it.
    # Without this substitution the payload would touch a relative name and the test
    # would pass while proving nothing.
    local filled="${payload//PLACEHOLDER/$marker}"
    local hostile="$home/x$(printf '%b' "$filled")"

    mkdir -p "$hostile/.cudamgr/versions/12.6.3/bin" "$hostile/.local/share/cudamgr"
    python3 - "$hostile" <<'PY'
import json, os, sys
home = sys.argv[1]
install = os.path.join(home, ".cudamgr", "versions", "12.6.3")
os.makedirs(install, exist_ok=True)
registry = {
    "versions": [{
        "version": "12.6.3",
        "install_path": install,
        "is_active": True,
        "install_date": "2026-12-21T00:00:00Z",
        "size_bytes": 1,
    }],
    "active_version": "12.6.3",
}
path = os.path.join(home, ".local", "share", "cudamgr", "registry.json")
os.makedirs(os.path.dirname(path), exist_ok=True)
open(path, "w").write(json.dumps(registry))
PY

    local script="$work/$label.sh"
    env -i HOME="$hostile" PATH=/usr/bin:/bin "$bin" env > "$script" 2>/dev/null
    # The registry filter rejects control characters in a path, so this may print an
    # error instead of a script. Both outcomes are acceptable, as long as nothing ran.
    env -i PATH=/usr/bin:/bin sh -c ". '$script'" >/dev/null 2>&1

    if [[ -e "$marker" ]]; then
        check "$label: nothing executed" "no marker" "marker created: $(cat "$marker" 2>/dev/null | head -1)"
    else
        check "$label: nothing executed" "no marker" "no marker"
    fi
}

run_case "newline-command" 'evil\nid > PLACEHOLDER\n#'
run_case "command-substitution" 'x$(touch PLACEHOLDER)'
run_case "backticks" 'x`touch PLACEHOLDER`'
run_case "semicolon" 'x; touch PLACEHOLDER'
run_case "quote-break" "x'; touch PLACEHOLDER; '"

# A blockchain of ordinary characters, to be sure the common case still works.
mkdir -p "$work/plain/.cudamgr/versions/12.6.3/bin" "$work/plain/.local/share/cudamgr"
python3 - "$work/plain" <<'PY'
import json, os, sys
home = sys.argv[1]
install = os.path.join(home, ".cudamgr", "versions", "12.6.3")
os.makedirs(install, exist_ok=True)
registry = {"versions": [{"version": "12.6.3", "install_path": install, "is_active": True,
            "install_date": "2026-12-21T00:00:00Z", "size_bytes": 1}], "active_version": "12.6.3"}
path = os.path.join(home, ".local", "share", "cudamgr", "registry.json")
os.makedirs(os.path.dirname(path), exist_ok=True)
open(path, "w").write(json.dumps(registry))
PY
env -i HOME="$work/plain" PATH=/usr/bin:/bin "$bin" env > "$work/plain.sh" 2>/dev/null
checked=$(env -i PATH=/usr/bin:/bin sh -c ". '$work/plain.sh'; printf '%s' \"\${CUDA_HOME-}\"" 2>/dev/null)
check "a normal path still activates" "$work/plain/.cudamgr/versions/12.6.3" "$checked"

echo
echo "env script safety: $pass passed, $fail failed"
[[ "$fail" -eq 0 ]]
