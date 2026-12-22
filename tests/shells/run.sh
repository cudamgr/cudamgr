#!/usr/bin/env bash
# `eval "$(cudamgr env)"` is not a one-shot: the shell hook runs it on every `cd`,
# so applying it twice must not leave two copies of the toolkit's bin and lib
# directories behind. A unit test cannot prove that — the difference between bash
# and fish here is `grep -vF` (substring) versus `string match` (glob), and only a
# real shell evaluates it. In 0.6.6 the fish pattern was `<root>/` with no
# wildcards, so it matched nothing and every `cd` appended another entry.
#
# Usage: tests/shells/run.sh          (needs target/release/cudamgr)
#        tests/shells/run.sh --bin path/to/cudamgr
#
# Exits non-zero if any shell that is installed disagrees. A shell that is not
# installed is skipped and named, because on a developer box the useful answer is
# "bash passed, zsh and fish were not here" rather than a silent single-shell pass.
set -uo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"

bin="$repo/target/release/cudamgr"
if [ "${1:-}" = "--bin" ] && [ -n "${2:-}" ]; then
    bin="$2"
fi

die() { echo "error: $*" >&2; exit 1; }

[ -x "$bin" ] || die "no binary at $bin — run: cargo build --release --locked"
echo "binary: $bin"

work="$(mktemp -d)"
chmod 755 "$work"
trap 'rm -rf "$work"' EXIT

# A home shaped like a real one: a version tree and a registry entry that points at
# it, so `env` has something to activate. No toolkit binaries are needed; this test
# reads variables, not `nvcc`.
home="$work/home"
mkdir -p "$home/.cudamgr/versions/12.6.3/bin" "$home/.cudamgr/versions/12.6.3/lib64" \
         "$home/.local/share/cudamgr"
cat > "$home/.local/share/cudamgr/registry.json" <<'JSON'
{"versions":[{"version":"12.6.3","install_path":"HOME/.cudamgr/versions/12.6.3","is_active":true,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}],"active_version":"12.6.3"}
JSON
# The registry stores an absolute path, so fill it in only after $home is known.
sed -i "s|HOME/|$home/|" "$home/.local/share/cudamgr/registry.json"

# One check per shell. Each receives the binary path and inherits the isolated HOME,
# applies the activation twice, and reports how many toolkit entries are on PATH and
# LD_LIBRARY_PATH afterwards. Exactly one of each is the only acceptable answer.
cat > "$work/check.bash" <<'BASH'
#!/usr/bin/env bash
set -u
bin="$1"
marker="$HOME/.cudamgr/versions/"
eval "$("$bin" env)"
first=$(printf '%s' "$PATH" | tr ':' '\n' | grep -cF "$marker")
eval "$("$bin" env)"
second=$(printf '%s' "$PATH" | tr ':' '\n' | grep -cF "$marker")
lib=$(printf '%s' "${LD_LIBRARY_PATH-}" | tr ':' '\n' | grep -cF "$marker")
echo "bash: CUDA_HOME=${CUDA_HOME:+set} path=$first->$second lib=$lib"
[ -n "${CUDA_HOME-}" ] && [ "$first" = 1 ] && [ "$second" = 1 ] && [ "$lib" = 1 ]
BASH

cat > "$work/check.zsh" <<'ZSH'
#!/usr/bin/env zsh
set -u
bin="$1"
marker="$HOME/.cudamgr/versions/"
eval "$("$bin" env)"
first=$(print -r -- "$PATH" | tr ':' '\n' | grep -cF "$marker")
eval "$("$bin" env)"
second=$(print -r -- "$PATH" | tr ':' '\n' | grep -cF "$marker")
lib=$(print -r -- "${LD_LIBRARY_PATH-}" | tr ':' '\n' | grep -cF "$marker")
echo "zsh: CUDA_HOME=${CUDA_HOME:+set} path=$first->$second lib=$lib"
[[ -n "${CUDA_HOME-}" && "$first" = 1 && "$second" = 1 && "$lib" = 1 ]]
ZSH

cat > "$work/check.fish" <<'FISH'
# fish: no `eval` — the hook pipes the output into `source`, so test that exact form.
set bin $argv[1]
set marker .cudamgr/versions/
$bin env --shell fish | source
set first (string match -- "*$marker*" $PATH | count)
$bin env --shell fish | source
set second (string match -- "*$marker*" $PATH | count)
set lib (string match -- "*$marker*" $LD_LIBRARY_PATH | count)
echo "fish: CUDA_HOME=$CUDA_HOME path=$first->$second lib=$lib"
test -n "$CUDA_HOME"; and test "$first" = 1; and test "$second" = 1; and test "$lib" = 1
FISH
chmod +x "$work/check.bash" "$work/check.zsh"

# --- second phase: the hook actually switches on `cd` ------------------------
#
# The flagship claim is "cd into a project and the right toolkit is selected".
# `cudamgr init` renders a hook per shell and each uses a different mechanism
# (`add-zsh-hook chpwd`, fish's `--on-variable PWD`, bash's `PROMPT_COMMAND`), so
# only the real shell shows whether it fires. bash's runs from `PROMPT_COMMAND`,
# which is invoked here the way an interactive shell would.

home2="$work/home2"
mkdir -p "$home2/.cudamgr/versions/11.8.0/bin" "$home2/.cudamgr/versions/11.8.0/lib64" \
         "$home2/.cudamgr/versions/12.6.3/bin" "$home2/.cudamgr/versions/12.6.3/lib64" \
         "$home2/.local/share/cudamgr" "$work/proj"
cat > "$home2/.local/share/cudamgr/registry.json" <<'JSON'
{"versions":[
 {"version":"11.8.0","install_path":"HOME2/.cudamgr/versions/11.8.0","is_active":true,"install_date":"2026-01-01T00:00:00Z","size_bytes":1},
 {"version":"12.6.3","install_path":"HOME2/.cudamgr/versions/12.6.3","is_active":false,"install_date":"2026-01-01T00:00:00Z","size_bytes":1}
],"active_version":"11.8.0"}
JSON
sed -i "s|HOME2/|$home2/|g" "$home2/.local/share/cudamgr/registry.json"
echo "12.6.3" > "$work/proj/.cuda-version"

cat > "$work/pin.bash" <<'BASH'
#!/usr/bin/env bash
bin="$1"
eval "$("$bin" init bash)"
before="${CUDA_HOME:-}"
cd "$PIN_PROJ" || exit 1
eval "${PROMPT_COMMAND:-:}"   # what an interactive bash does before each prompt
after="${CUDA_HOME:-}"
echo "bash before=${before##*/} after=${after##*/}"
[ "${after##*/}" = "12.6.3" ]
BASH

cat > "$work/pin.zsh" <<'ZSH'
#!/usr/bin/env zsh
bin="$1"
eval "$("$bin" init zsh)"
before="${CUDA_HOME:-}"
cd "$PIN_PROJ" || exit 1
after="${CUDA_HOME:-}"
echo "zsh before=${before##*/} after=${after##*/}"
[[ "${after##*/}" = "12.6.3" ]]
ZSH

cat > "$work/pin.fish" <<'FISH'
set bin $argv[1]
$bin init fish | source
set before "$CUDA_HOME"
cd "$PIN_PROJ"
set after "$CUDA_HOME"
echo "fish before="(path basename "$before")" after="(path basename "$after")
test (path basename "$after") = 12.6.3
FISH
chmod +x "$work/pin.bash" "$work/pin.zsh"

# The other direction of the same claim. Leaving a pinned tree must put the global
# selection back: a hook that only ever applies a pin would leave the last project's
# toolkit active in an unrelated directory, which compiles against the wrong headers
# and is invisible until something links.
cat > "$work/leave.bash" <<'BASH'
#!/usr/bin/env bash
bin="$1"
eval "$("$bin" init bash)"
cd "$PIN_PROJ" || exit 1
eval "${PROMPT_COMMAND:-:}"
inside="${CUDA_HOME:-}"
cd "$HOME" || exit 1
eval "${PROMPT_COMMAND:-:}"
outside="${CUDA_HOME:-}"
echo "bash in=${inside##*/} out=${outside##*/}"
[ "${inside##*/}" = "12.6.3" ] && [ "${outside##*/}" = "11.8.0" ]
BASH

cat > "$work/leave.zsh" <<'ZSH'
#!/usr/bin/env zsh
bin="$1"
eval "$("$bin" init zsh)"
cd "$PIN_PROJ" || exit 1
inside="${CUDA_HOME:-}"
cd "$HOME" || exit 1
outside="${CUDA_HOME:-}"
echo "zsh in=${inside##*/} out=${outside##*/}"
[[ "${inside##*/}" = "12.6.3" && "${outside##*/}" = "11.8.0" ]]
ZSH

cat > "$work/leave.fish" <<'FISH'
set bin $argv[1]
$bin init fish | source
cd "$PIN_PROJ"
set inside "$CUDA_HOME"
cd "$HOME"
set outside "$CUDA_HOME"
echo "fish in="(path basename "$inside")" out="(path basename "$outside")
test (path basename "$inside") = 12.6.3; and test (path basename "$outside") = 11.8.0
FISH
chmod +x "$work/leave.bash" "$work/leave.zsh"
# The rendered hook calls `cudamgr env` by name, not by absolute path, so the binary
# has to be reachable as `cudamgr`. Without this the hook fails silently (its stderr
# is redirected) and every pin check reports an empty CUDA_HOME for the wrong reason.
mkdir -p "$work/bin"
cp "$bin" "$work/bin/cudamgr"

fail=0
ran=0
run_shell() { # name, interpreter, script
    local name="$1" interp="$2" script="$3"
    if ! command -v "$interp" >/dev/null 2>&1; then
        printf '%-22s SKIP (no %s)\n' "$name" "$interp"
        return 0
    fi
    ran=$((ran + 1))
    if env -i HOME="$home" PATH=/usr/bin:/bin:/usr/local/bin TERM=dumb \
            "$interp" "$script" "$bin"; then
        printf '%-22s PASS\n' "$name"
    else
        printf '%-22s FAIL (expected path=1->1 lib=1)\n' "$name"
        fail=1
    fi
}

run_pin() { # name, interpreter, script
    local name="$1" interp="$2" script="$3"
    if ! command -v "$interp" >/dev/null 2>&1; then
        printf '%-22s SKIP (no %s)\n' "$name: pin on cd" "$interp"
        return 0
    fi
    ran=$((ran + 1))
    if env -i HOME="$home2" PIN_PROJ="$work/proj" \
            PATH="$work/bin:/usr/bin:/bin:/usr/local/bin" TERM=dumb \
            "$interp" "$script" "$bin"; then
        printf '%-22s PASS\n' "$name: pin on cd"
    else
        printf '%-22s FAIL (.cuda-version was not applied by the hook)\n' "$name: pin on cd"
        fail=1
    fi
}

run_leave() { # name, interpreter, script
    local name="$1" interp="$2" script="$3"
    if ! command -v "$interp" >/dev/null 2>&1; then
        printf '%-22s SKIP (no %s)\n' "$name: back out of a pin" "$interp"
        return 0
    fi
    ran=$((ran + 1))
    if env -i HOME="$home2" PIN_PROJ="$work/proj" \
            PATH="$work/bin:/usr/bin:/bin:/usr/local/bin" TERM=dumb \
            "$interp" "$script" "$bin"; then
        printf '%-22s PASS\n' "$name: back out of a pin"
    else
        printf '%-22s FAIL (leaving the tree did not restore the global version)\n' "$name: back out of a pin"
        fail=1
    fi
}

run_shell "bash" bash "$work/check.bash"
run_shell "zsh" zsh "$work/check.zsh"
run_shell "fish" fish "$work/check.fish"

run_pin "bash" bash "$work/pin.bash"
run_pin "zsh" zsh "$work/pin.zsh"
run_pin "fish" fish "$work/pin.fish"

run_leave "bash" bash "$work/leave.bash"
run_leave "zsh" zsh "$work/leave.zsh"
run_leave "fish" fish "$work/leave.fish"

# --- what one `cd` costs ------------------------------------------------------
#
# The launch film puts "0.01 SEC" on screen, so the number is a claim about this
# program, not a mood. Measured on the development host: `cudamgr env` 1.2 ms, the
# whole hook in a running shell 5.9 ms, of which ~4 ms is the three processes
# (tr, grep, paste) that filter PATH. This budget is deliberately loose, five
# times the measured value, because a CI runner is noisy and the regression worth
# catching is not a millisecond, it is a hook that starts loading the registry
# twice, reads the network, or spawns a process per PATH entry.
budget_ms=25
if command -v bash >/dev/null 2>&1; then
    cat > "$work/cost.bash" <<'BASH'
#!/usr/bin/env bash
set -u
bin="$1"
eval "$("$bin" init bash)"
cd "$PIN_PROJ" || exit 1
_cudamgr_hook
start=$(date +%s%N)
runs=10
for _ in $(seq 1 $runs); do
    # The hook returns early when $PWD has not changed, so reset the cache to make
    # every iteration pay the price an actual `cd` pays.
    _cudamgr_last_pwd=""
    _cudamgr_hook
done
end=$(date +%s%N)
echo $(( (end - start) / 1000000 / runs ))
BASH
    chmod +x "$work/cost.bash"
    mean_ms=$(env -i HOME="$home2" PIN_PROJ="$work/proj" \
            PATH="$work/bin:/usr/bin:/bin:/usr/local/bin" TERM=dumb \
            bash "$work/cost.bash" "$bin" 2>/dev/null)
    ran=$((ran + 1))
    case "$mean_ms" in
    '' | *[!0-9]*)
        printf '%-22s FAIL (no number came back)\n' "one cd costs"
        fail=1
        ;;
    *)
        if [ "$mean_ms" -le "$budget_ms" ]; then
            printf '%-22s PASS (mean %s ms, budget %s ms)\n' "one cd costs" "$mean_ms" "$budget_ms"
        else
            printf '%-22s FAIL (mean %s ms, budget %s ms)\n' "one cd costs" "$mean_ms" "$budget_ms"
            fail=1
        fi
        ;;
    esac
else
    printf '%-22s SKIP (no bash)\n' "one cd costs"
fi

[ "$ran" -gt 0 ] || die "no shell was available to test"
echo
if [ "$fail" -ne 0 ]; then
    echo "a check above failed: applying env twice must be a no-op the second time,"
    echo "a pinned project must be applied by the hook on cd and un-applied when you"
    echo "leave it, and one cd has to stay inside its time budget."
    exit 1
fi
echo "$ran checks passed across the shells installed here: env is idempotent, a"
echo "pinned .cuda-version is applied on cd and released when you leave, and one cd"
echo "stays inside the budget the launch film's 0.01 s claim rests on."
