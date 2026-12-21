#!/usr/bin/env bash
# PowerShell is the dialect nobody on this project runs day to day, and it showed.
#
# Three bugs shipped in the Windows surface at once, and every existing assertion passed
# through all of them:
#
#   1. `cudamgr init powershell` emitted `'cudamgr' env ...`: a quoted string followed by
#      a bare word. That is a parse error, so a profile that sourced the hook printed an
#      error on every new PowerShell session and the hook never ran.
#   2. The activation split PATH on `;` while PowerShell on Linux and macOS splits on
#      `:`, so every existing entry was merged into one.
#   3. It assigned `$env:Path`, and environment variable names are case sensitive off
#      Windows, so on anything but Windows it set a variable nothing reads.
#
# Substring assertions cannot see any of that. So this runs a real `pwsh`: it parses both
# rendered scripts, then executes the activation and reads the result back.
#
# `pwsh` is preinstalled on GitHub's ubuntu runners, so CI runs this on every push. On a
# host without it the script exits 2 rather than pretending to pass.
set -uo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
bin="${CUDAMGR_BIN:-$repo_root/target/debug/cudamgr}"

if [[ ! -x "$bin" ]]; then
    echo "error: no cudamgr binary at $bin (cargo build first)" >&2
    exit 2
fi
if ! command -v pwsh >/dev/null 2>&1; then
    echo "error: pwsh is not installed; this test is the only thing that reads what we" >&2
    echo "       print for PowerShell, so it does not run without a parser" >&2
    exit 2
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# A sandbox home with one pretend toolkit, so nothing here depends on the host.
home="$work/home"
version="9.9.9"
tree="$home/.cudamgr/versions/$version"
mkdir -p "$tree/bin" "$tree/lib64"
cat > "$home/.cudamgr/registry.json" <<JSON
{"versions":[{"version":"$version","install_path":"$tree","is_active":true,
"install_date":"2026-01-01T00:00:00Z","size_bytes":1}],"active_version":"$version"}
JSON

export HOME="$home"
# The hook invokes `cudamgr` by name, which is what the user's PATH looks like.
export PATH="$(dirname "$bin"):$PATH"

# Absolute path: the sandbox home is temporary, and a relative one would break later.
bin_abs="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"

"$bin_abs" init powershell > "$work/hook.ps1" || {
    echo "error: init powershell failed" >&2
    exit 1
}
"$bin_abs" env "$version" --shell powershell > "$work/env.ps1" || {
    echo "error: env --shell powershell failed" >&2
    exit 1
}

# One pwsh run answers every question, printing `name=value` lines for bash to compare.
# The scripts are read from files, not pasted, so nothing here re-quotes them.
# The work directory travels in the environment: positional arguments after `-Command`
# are parsed as part of the command text, not bound to `$args`.
PWSH_TEST_WORK="$work" pwsh -NoProfile -NonInteractive -Command '
$ErrorActionPreference = "Stop"
$work = $env:PWSH_TEST_WORK
$result = @{}

# Parse with the error collection rather than a try/catch: a throw would end the run and
# the rest of the checks would never print, which hides how much else is wrong.
foreach ($pair in @(@("hook", "hook.ps1"), @("env", "env.ps1"))) {
    $path = Join-Path $work $pair[1]
    $tokens = $null
    $errs = $null
    $null = [System.Management.Automation.Language.Parser]::ParseFile($path, [ref]$tokens, [ref]$errs)
    if ($errs -and $errs.Count -gt 0) {
        $result["parse_" + $pair[0]] = "error: " + $errs[0].Message
    } else {
        $result["parse_" + $pair[0]] = "ok"
    }
}

$before = $env:PATH
if ($result["parse_env"] -eq "ok") {
    . (Join-Path $work "env.ps1")
} else {
    foreach ($key in @("cuda_home", "bin_on_path", "kept_existing", "grew", "copies_after_twice")) {
        $result[$key] = "not run, env.ps1 did not parse"
    }
}
$entries = $env:PATH -split [System.IO.Path]::PathSeparator
$result["cuda_home"] = $env:CUDA_HOME
$result["bin_on_path"] = [string][bool]($entries | Where-Object { $_ -like "*versions/9.9.9/bin" })
$result["kept_existing"] = [string][bool]($entries -contains "/usr/bin")
$result["grew"] = [string]($entries.Count - ($before -split [System.IO.Path]::PathSeparator).Count)

# Applying it again must not add a second copy: the hook runs on every cd.
. (Join-Path $work "env.ps1")
$twice = $env:PATH -split [System.IO.Path]::PathSeparator
$result["copies_after_twice"] = [string](($twice | Where-Object { $_ -like "*versions/9.9.9/bin" }).Count)

# The hook overrides Set-Location, so sourcing it has to leave a working shell behind.
if ($result["parse_hook"] -eq "ok") {
    . (Join-Path $work "hook.ps1")
    $result["hook_defined"] = [string][bool](Get-Command __cudamgr_hook -ErrorAction SilentlyContinue)
} else {
    $result["hook_defined"] = "not run, hook.ps1 did not parse"
}
$env:CUDA_HOME = $null
Push-Location $work
try {
    Set-Location $work
    $result["hook_activated"] = [string][bool]$env:CUDA_HOME
} finally {
    Pop-Location
}

foreach ($key in $result.Keys) { Write-Output ("{0}={1}" -f $key, $result[$key]) }
' > "$work/result.txt" 2> "$work/result.err"
pwsh_status=$?

pass=0
fail=0
check() {
    local name="$1" expected="$2"
    local actual
    actual="$(grep -a "^${name}=" "$work/result.txt" | head -1 | cut -d= -f2-)"
    if [[ "$actual" == "$expected" ]]; then
        printf 'PASS  %s\n' "$name"
        pass=$((pass + 1))
    else
        printf 'FAIL  %s\n      expected: %q\n      actual:   %q\n' "$name" "$expected" "$actual"
        fail=$((fail + 1))
    fi
}

if [[ $pwsh_status -ne 0 ]]; then
    echo "FAIL  pwsh exited $pwsh_status" >&2
    sed 's/^/      /' "$work/result.err" >&2
    exit 1
fi

check parse_hook ok
check parse_env ok
check cuda_home "$tree"
check bin_on_path True
check kept_existing True
check grew 1
check copies_after_twice 1
check hook_defined True
check hook_activated True

# The ed25519 verifier that install.ps1 carries. It is checked against RFC 8032 rather than
# against itself, and the copy inside install.ps1 has to be byte for byte the copy that was
# tested: two implementations of signature checking is one too many.
if pwsh -NoLogo -NoProfile -File "$repo_root/tests/pwsh/ed25519-test.ps1" > "$work/ed25519.log" 2>&1; then
    printf 'PASS  %s\n' "ed25519 verifier agrees with RFC 8032"
    pass=$((pass + 1))
else
    printf 'FAIL  %s\n' "ed25519 verifier agrees with RFC 8032"
    sed 's/^/      /' "$work/ed25519.log"
    fail=$((fail + 1))
fi

# `.gitattributes` checks out every .ps1 with CRLF, so strip the carriage returns before
# matching the markers, not after. Doing it the other way round passes on a working tree
# that was never re-checked-out and fails in CI, which is exactly how this test first ran.
embedded="$(tr -d '\r' < "$repo_root/install.ps1" | sed -n '/^# >>> ed25519$/,/^# <<< ed25519$/p')"
reference="$(tr -d '\r' < "$repo_root/tests/pwsh/ed25519.ps1" | sed -n '/^# >>> ed25519$/,/^# <<< ed25519$/p')"
if [[ -n "$embedded" && "$embedded" == "$reference" ]]; then
    printf 'PASS  %s\n' "install.ps1 carries the tested verifier"
    pass=$((pass + 1))
else
    printf 'FAIL  %s\n' "install.ps1 carries the tested verifier"
    fail=$((fail + 1))
fi

# Workflow PowerShell is parsed here for the same reason the hooks are: it is code that runs
# on a schedule, and a parse error found by the parser costs nothing while one found by a
# runner two minutes into a download costs a morning.
blocks="$work/workflow-blocks"
mkdir -p "$blocks"
./scripts/extract-pwsh-blocks.sh | awk -v dir="$blocks" '
    /^# --- / { if (n > 0) close(file); n++; file = sprintf("%s/block-%02d.ps1", dir, n); print > file; next }
    n > 0 { print >> file }
'
block_count="$(ls "$blocks" 2>/dev/null | wc -l)"
if [[ "$block_count" -ge 4 ]]; then
    printf 'PASS  %s\n' "found $block_count workflow PowerShell blocks"
    pass=$((pass + 1))
else
    printf 'FAIL  %s\n' "found $block_count workflow PowerShell blocks, expected at least 4"
    fail=$((fail + 1))
fi

parse_workflow() {
    BLOCK="$1" pwsh -NoLogo -NoProfile -Command '
        $errors = $null
        $null = [System.Management.Automation.Language.Parser]::ParseFile($env:BLOCK, [ref]$null, [ref]$errors)
        if ($errors.Count -gt 0) { $errors | ForEach-Object { $_.Message }; exit 1 }
    ' 2>&1
}

for block in "$blocks"/*.ps1; do
    [[ -e "$block" ]] || continue
    label="$(head -1 "$block" | sed 's/^# --- //; s/ ---$//')"
    if parse_workflow "$block" > "$work/parse-block.log" 2>&1; then
        printf 'PASS  %s\n' "parses: $label"
        pass=$((pass + 1))
    else
        printf 'FAIL  %s\n' "parses: $label"
        sed 's/^/      /' "$work/parse-block.log"
        fail=$((fail + 1))
    fi
done

# The parser above is only worth having if it rejects what broke. `"$label: x"` is read as a
# scope-qualified variable and is a parse error, which is exactly the bug this caught.
printf 'throw "toolset $label: $($detail)"\n' > "$work/broken.ps1"
if parse_workflow "$work/broken.ps1" > /dev/null 2>&1; then
    printf 'FAIL  %s\n' "the parser rejects a scope-qualified variable in a string"
    fail=$((fail + 1))
else
    printf 'PASS  %s\n' "the parser rejects a scope-qualified variable in a string"
    pass=$((pass + 1))
fi

printf '\n%d passed, %d failed\n' "$pass" "$fail"
[[ $fail -eq 0 ]]
