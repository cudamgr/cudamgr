#!/usr/bin/env bash
# Answer "who looks after this file", the way scripts/get_maintainer.pl does in the
# kernel, using this repository's MAINTAINERS file.
#
#   ./scripts/get-maintainer.sh src/install/lock.rs
#   ./scripts/get-maintainer.sh $(git diff --name-only main...)
#
# One block per matching area, then a non-zero exit when a path matches nothing,
# because a file with no area is exactly what this script exists to find.
set -uo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
maintainers="$repo_root/MAINTAINERS"

if [[ ! -f "$maintainers" ]]; then
    echo "error: no MAINTAINERS file at $maintainers" >&2
    exit 2
fi

if [[ $# -eq 0 ]]; then
    echo "usage: $0 <path> [path...]" >&2
    exit 2
fi

# `case` compares against an F: glob. A trailing slash in F: means the directory
# and everything under it, which is not what a bare glob does, so it is handled as
# a prefix instead.
pattern_matches() {
    local path="$1" pattern="$2"
    if [[ "$pattern" == */ ]]; then
        [[ "$path" == "${pattern%/}" || "$path" == "${pattern%/}"/* ]]
    elif [[ "$pattern" == */ ]]; then
        [[ "$path" == $pattern* ]]
    else
        # shellcheck disable=SC2053 # intentional: the pattern is a glob
        [[ "$path" == $pattern ]]
    fi
}

status=0

for arg in "$@"; do
    raw="${arg#./}"
    case "$raw" in
        "$repo_root"/*) path="${raw#"$repo_root"/}" ;;
        *) path="$raw" ;;
    esac

    # Records are separated by lines that do not start with a tab.
    area=""
    owner=""
    state=""
    profile=""
    matched=0
    printed=0

    flush() {
        if [[ "$matched" -eq 1 ]]; then
            from_doc="$profile"
            [[ -n "$from_doc" ]] || from_doc="(none recorded)"
            printf '%s\n  maintainer: %s\n  status:     %s\n  profile:    %s\n' \
                "$area" "$owner" "$state" "$from_doc"
            printed=1
        fi
        area=""
        owner=""
        state=""
        profile=""
        matched=0
    }

    while IFS= read -r line || [[ -n "$line" ]]; do
        # Descriptors sit at column 0 as `M:<tab>value`, exactly as in the kernel's
        # file, so a leading `Letter:` is a descriptor and anything else at column 0
        # is an area header. Tab-indented lines belong to the legend at the top and
        # are skipped.
        if [[ "$line" != [A-Z]:* ]]; then
            [[ "$line" == $'\t'* ]] && continue
            flush
            # Headers and the two legend titles, which are not areas.
            case "$line" in
                ""|"List of maintainers"|"Maintainers List"|"Descriptions of section entries"|"Project-wide infrastructure that is not an area of the product")
                    area=""
                    ;;
                *)
                    area="$line"
                    ;;
            esac
            continue
        fi

        key="${line%%:*}"
        value="${line#*:}"
        value="${value#"${value%%[![:space:]]*}"}"
        case "$key" in
            M) owner="$value" ;;
            S) state="$value" ;;
            P) profile="$value" ;;
            F) pattern_matches "$path" "$value" && matched=1 ;;
        esac
    done < "$maintainers"
    flush

    if [[ "$printed" -eq 0 ]]; then
        printf '%s\n  no area matched\n' "$path"
        status=1
    fi
done

exit "$status"
