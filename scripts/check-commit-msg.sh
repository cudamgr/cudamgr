#!/usr/bin/env bash
# Check a commit message against the rules this project borrowed from the kernel.
#
#   ./scripts/check-commit-msg.sh .git/COMMIT_EDITMSG     # one message file
#   ./scripts/check-commit-msg.sh - < message.txt         # from stdin
#   ./scripts/check-commit-msg.sh --range main..HEAD      # every commit in a range
#
# Only the mechanical rules are enforced. "Describe the problem first" and "imperative
# mood" are in CONTRIBUTING.md because a script cannot judge them, and a script that
# pretends to is worse than one that says what it checks.
#
# The numbers come from the kernel's own documentation and from 100 commits of
# torvalds/linux sampled on 21 December 2026: 75 columns for body text, a subject that
# never ends in a period (0 of 100 did), a blank second line (99 of 100), and a Fixes:
# line that always matched `<sha> ("subject")` (36 of 36).
set -uo pipefail

# Mirrors how the kernel treats these: checkpatch reports an over-long body line as a
# WARNING, not an error, and 7 of 52 non-merge subjects in the sample ran past 72
# characters. A rule that fails real kernel commits is not a rule this project should
# enforce, so width is a warning and only unambiguous breakage is an error.
SUBJECT_HARD=90
SUBJECT_MAX=72
SUBJECT_WARN=60
BODY_MAX=75
FIXES_RE='^Fixes: [0-9a-f]{12,40} \(".+"\)$'
# A contributor list is made of people or bots with an account. An assistant is
# neither, and a trailer claiming otherwise puts a name in the repository's
# contributor list that nobody can hold responsible for the code. This list is the
# policy: add a name here to refuse it, or remove one to allow it.
CREDIT_TRAILER_RE='^(Co-[Aa]uthored-[Bb]y|Co-[Dd]eveloped-[Bb]y|Signed-off-by):'
AI_NAMES_RE='mistral|vibe|claude|chatgpt|openai|gpt|copilot|codex|gemini|llm'
TAG_RE='^[A-Za-z][A-Za-z0-9-]*: '

errors=0
warnings=0

err() { printf '  error: %s\n' "$*"; errors=$((errors + 1)); }
warn() { printf '  warning: %s\n' "$*"; warnings=$((warnings + 1)); }

check_message() {
    local label="$1" text="$2"
    local line_no=0
    local subject=""
    local -a lines=()
    local has_body=0

    # Read into an array without dropping trailing blank lines from the comparison,
    # since "the second line is blank" is one of the rules.
    while IFS= read -r line || [[ -n "$line" ]]; do
        lines+=("$line")
    done <<< "$text"

    if [[ ${#lines[@]} -eq 0 || -z "${lines[0]// /}" ]]; then
        err "$label: empty message"
        return
    fi
    subject="${lines[0]}"

    # The subject. Git convention is 50, tolerance is 72, and a period is wrong
    # because the subject is a heading and not a sentence.
    if [[ ${#subject} -gt $SUBJECT_HARD ]]; then
        err "$label: subject is ${#subject} characters, nothing legitimate is past $SUBJECT_HARD"
    elif [[ ${#subject} -gt $SUBJECT_MAX ]]; then
        warn "$label: subject is ${#subject} characters, aim for $SUBJECT_MAX or less"
    elif [[ ${#subject} -gt $SUBJECT_WARN ]]; then
        warn "$label: subject is ${#subject} characters, aim for $SUBJECT_WARN or less"
    fi
    if [[ "$subject" == *. ]]; then
        err "$label: subject ends with a period"
    fi
    if [[ "$subject" =~ ^(fixup|squash|WIP|wip)!*[:\ ] ]]; then
        warn "$label: subject looks like a work in progress commit"
    fi

    # Second line must be blank when there is a body at all.
    if [[ ${#lines[@]} -gt 1 ]]; then
        if [[ -n "${lines[1]// /}" ]]; then
            err "$label: line 2 is not blank, the body must start after an empty line"
        fi
    fi

    for ((i = 1; i < ${#lines[@]}; i++)); do
        local line="${lines[$i]}"
        line_no=$((i + 1))
        [[ -z "${line// }" ]] && continue
        has_body=1

        # Trailing whitespace is invisible and shows up in every patch viewer.
        if [[ "$line" != "${line%"${line##*[![:space:]]}"}" ]]; then
            err "$label:$line_no: trailing whitespace"
        fi

        # Refused before anything else, because this is the one rule about who gets
        # credited rather than about how the message reads.
        if [[ "$line" =~ $CREDIT_TRAILER_RE ]]; then
            # Matched case insensitively through `tr` rather than with an inline flag,
            # because bash's =~ does not support them and the hook has to work on the
            # bash 3.2 that macOS ships.
            local lower
            lower="$(printf '%s' "$line" | tr '[:upper:]' '[:lower:]')"
            if [[ "$lower" =~ $AI_NAMES_RE ]]; then
                err "$label:$line_no: an AI assistant is not a contributor, credit people (see CONTRIBUTING.md)"
                continue
            fi
        fi

        # Tags are one line and are exempt from wrapping, so scripts can parse them.
        if [[ "$line" =~ $TAG_RE ]]; then
            if [[ "$line" == Fixes:* ]] && ! [[ "$line" =~ $FIXES_RE ]]; then
                err "$label:$line_no: Fixes: must be 'Fixes: <12+ hex sha> (\"subject\")'"
            fi
            continue
        fi

        # Quoted material, compiler output, tables and URLs are not prose and are
        # exempt: 3 of the 10 sample failures were pasted dmesg, a compiler error and
        # an ASCII table, and flagging those teaches people to ignore the checker.
        if [[ "$line" == " "* || "$line" == $'\t'* || "$line" == *http* ]]; then
            continue
        fi
        case "$line" in
            *'|'*|*'->'*|*'::'*|*'='*|*'{'*|*'}'*|*';'*|*'`'*) continue ;;
        esac
        if [[ ${#line} -gt $BODY_MAX ]]; then
            warn "$label:$line_no: body line is ${#line} characters, wrap prose at $BODY_MAX"
        fi
    done

    if [[ "$has_body" -eq 0 ]]; then
        warn "$label: no body, the reasons a change was needed are not written down"
    fi
}

check_file() {
    local path="$1"
    local text
    if [[ "$path" == "-" ]]; then
        text="$(cat)"
    else
        if [[ ! -f "$path" ]]; then
            echo "error: no such message file: $path" >&2
            exit 2
        fi
        text="$(cat "$path")"
    fi
    # Strip the comment lines git leaves in COMMIT_EDITMSG and any scissors block.
    text="$(printf '%s\n' "$text" | sed -e '/^#/d' -e '/^------------------------ >8 ------------------------$/,$d')"
    printf '%s\n' "$path"
    check_message "$path" "$text"
    if [[ "$errors" -eq 0 && "$warnings" -eq 0 ]]; then
        echo "  ok"
    fi
}

if [[ $# -eq 0 ]]; then
    echo "usage: $0 <message-file>|-|--range <git-range>" >&2
    exit 2
fi

if [[ "$1" == "--range" ]]; then
    range="${2:-}"
    if [[ -z "$range" ]]; then
        echo "error: --range needs a git range, e.g. main..HEAD" >&2
        exit 2
    fi
    checked=0
    for sha in $(git rev-list --no-merges "$range"); do
        checked=$((checked + 1))
        printf '%s\n' "$(git log -1 --format='%h %s' "$sha")"
        check_message "$sha" "$(git log -1 --format='%B' "$sha")"
        if [[ "$errors" -eq 0 && "$warnings" -eq 0 ]]; then
            echo "  ok"
        fi
        # Counters are per message in range mode, so one clean commit does not hide a
        # broken one.
        [[ "$errors" -eq 0 ]] || total_errors=$(( ${total_errors:-0} + errors ))
        errors=0
        warnings=0
    done
    if [[ "$checked" -eq 0 ]]; then
        echo "no commits to check in $range"
        exit 0
    fi
    echo
    echo "checked $checked commits, ${total_errors:-0} with errors"
    [[ "${total_errors:-0}" -eq 0 ]]
    exit $?
fi

for arg in "$@"; do
    check_file "$arg"
done

[[ "$errors" -eq 0 ]]
