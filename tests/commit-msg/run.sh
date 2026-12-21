#!/usr/bin/env bash
# Tests for scripts/check-commit-msg.sh.
#
# The checker was calibrated against 52 real messages from torvalds/linux, all of which
# must pass. These cases are the other half: the mistakes a script can catch, each one
# asserted to fail, so a future tidy up cannot quietly turn the checker into a formality.
set -uo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
checker="$repo_root/scripts/check-commit-msg.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

pass=0
fail=0

# run_case <name> <expected-exit: ok|error> <message text>
run_case() {
    local name="$1" expected="$2" text="$3"
    local file="$work/msg"
    printf '%s\n' "$text" > "$file"
    "$checker" "$file" > "$work/out" 2>&1
    local rc=$?
    local got="ok"
    [[ "$rc" -ne 0 ]] && got="error"

    if [[ "$got" == "$expected" ]]; then
        printf 'PASS  %s\n' "$name"
        pass=$((pass + 1))
    else
        printf 'FAIL  %s (expected %s, got %s)\n' "$name" "$expected" "$got"
        sed 's/^/      /' "$work/out"
        fail=$((fail + 1))
    fi
}

good='fix(lock): take the toolkit lock before deleting a tree

Two uninstalls of one version could delete the same directory at
the same time, because uninstall was the only writer that did not
take the lock.

Fixes: 0c6f54612ab3 ("fix(lock): cuDNN and download take the toolkit lock too")'

run_case "a good message passes" ok "$good"
run_case "subject with a period fails" error 'fix(lock): take the lock before deleting.'
run_case "no blank line after the subject fails" error 'fix(lock): take the lock
because two uninstalls could delete the same tree at once.'
run_case "malformed Fixes fails" error 'fix(lock): take the lock

Because two uninstalls raced.

Fixes: 0c6f546 ("fix(lock): take the toolkit lock too")'
run_case "Fixes without the quoted subject fails" error 'fix(lock): take the lock

Because two uninstalls raced.

Fixes: 0c6f54612ab3'
run_case "trailing whitespace fails" error 'fix(lock): take the lock

Because two uninstalls raced. '
run_case "an absurd subject fails" error 'fix(lock): take the toolkit lock before deleting a tree while another process is writing it, which is the last writer'
run_case "a subject only message is allowed but warned" ok 'fix(lock): take the lock'
run_case "an empty message fails" error ''

# A message whose body is pasted compiler output must not be rejected for width, since
# that is the false positive that would make people ignore the checker.
pasted='fix(install): fail with the compiler output when configure breaks

The error was swallowed, so the user saw "build failed" with no
reason. Now it prints the output:

  /usr/include/c++/13/bits/stl_algobase.h:1234:56: error: no matching function for call to "max<long unsigned int>" [-Werror]'
run_case "pasted compiler output is exempt from the width rule" ok "$pasted"

# The contributor list is people and bots with accounts, so an assistant name in a
# credit trailer is refused. The human case is asserted too, because a rule that also
# rejects real co-authors would be worse than no rule.
run_case "an AI co-author trailer fails" error 'fix(install): keep the cache warm

Because re-downloading 87 MB is rude.

Co-Authored-By: Mistral Vibe <vibe@mistral.ai>'
run_case "a human co-author trailer passes" ok 'fix(install): keep the cache warm

Because re-downloading 87 MB is rude.

Co-Authored-By: Jane Developer <jane@example.com>'
run_case "an AI name in a Signed-off-by fails" error 'fix(install): keep the cache warm

Because re-downloading 87 MB is rude.

Signed-off-by: GitHub Copilot <noreply@example.com>'

echo
echo "commit message checks: $pass passed, $fail failed"
[[ "$fail" -eq 0 ]]
