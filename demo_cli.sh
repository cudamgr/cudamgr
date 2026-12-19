#!/usr/bin/env bash
#
# A read-only tour of CudaMgr. Safe to run anywhere: nothing is downloaded and
# nothing outside your home directory is touched.
#
# Everything except step 6 is offline; step 6 asks NVIDIA for a release manifest
# and prints the install plan for that version without downloading it.

set -uo pipefail

CUDAMGR="${CUDAMGR:-$PWD/target/debug/cudamgr}"

if [ ! -x "$CUDAMGR" ]; then
    echo "Building cudamgr..."
    cargo build --quiet || exit 1
fi

heading() { printf '\n\033[1m== %s ==\033[0m\n' "$1"; }
run() { echo "\$ $*"; "$@" 2>&1 | head -20; echo; }

heading "Which CUDA can this machine run?"
run "$CUDAMGR" doctor

heading "What is installed?"
run "$CUDAMGR" list

heading "What can be installed?"
"$CUDAMGR" list --available | head -12

heading "Which version is active, and why?"
run "$CUDAMGR" current

heading "Activate a version in this shell"
"$CUDAMGR" env --shell bash | head -6

heading "Per-project pinning"
workdir="$(mktemp -d)"
cp "$CUDAMGR" "$workdir/cudamgr" 2>/dev/null || true
printf '12.6\n' >"$workdir/.cuda-version"
echo "\$ cat .cuda-version"
cat "$workdir/.cuda-version"
echo
echo "With the hook installed (cudamgr init), entering this directory exports"
echo "CUDA_HOME and PATH for 12.6 automatically."
rm -rf "$workdir"

heading "Preview an install without downloading it"
"$CUDAMGR" install 12.6 --minimal --dry-run 2>&1 | head -12

heading "Shell hook (bash)"
"$CUDAMGR" init bash

echo
echo "Done. Nothing was installed by this script."
