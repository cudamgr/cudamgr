#!/usr/bin/env bash
# Print every inline PowerShell block in the workflows, one after another, with a header
# naming the file and line it came from.
#
# A workflow's `shell: pwsh` steps are the only PowerShell in this repository that is never
# parsed before it runs. One of them shipped with `"$label: ..."`, which PowerShell reads as
# a scope-qualified variable and refuses to parse, and the job failed two minutes into a
# download instead of at review time. This makes them parseable by the same harness that
# checks the PowerShell we print.
#
# The awk is a small state machine because a step's `shell:` can appear before or after its
# `run:`, and an inline `run: <command>` must not make the next step's block look like ours.
set -euo pipefail

for file in .github/workflows/*.yml; do
    awk -v name="$file" '
        function leading() { return match($0, /[^ ]/) - 1 }

        # A new step: every per-step fact resets.
        /^[[:space:]]*- / && leading() <= step_indent {
            step_indent = leading()
            in_pwsh = 0
            capture = 0
        }

        /^[[:space:]]*shell: pwsh[[:space:]]*$/ { in_pwsh = 1; next }
        /^[[:space:]]*shell: / { in_pwsh = 0; next }

        in_pwsh && /^[[:space:]]*run: \|/ {
            capture = 1
            block_indent = leading()
            printf "\n# --- %s, line %d ---\n", name, NR
            next
        }

        # An inline run in a pwsh step is a one-liner; nothing to parse.
        in_pwsh && /^[[:space:]]*run: / { in_pwsh = 0; next }

        capture {
            if ($0 ~ /^[[:space:]]*$/) { print ""; next }
            if (leading() > block_indent) { print; next }
            capture = 0
        }
    ' "$file"
done
