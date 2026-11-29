#!/usr/bin/env bash
#
# test_release_lib.sh — CI test for release-lib.sh contract
# Runs the self-test embedded in release-lib.sh.
# Exits non-zero on any failure.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LIB="${SCRIPT_DIR}/release-lib.sh"

if [[ ! -f "$LIB" ]]; then
    echo "ERROR: release-lib.sh not found at $LIB" >&2
    exit 1
fi

echo "=== Running release-lib.sh self-test ==="
bash "$LIB"
exit_code=$?

if [[ $exit_code -eq 0 ]]; then
    echo "=== test_release_lib.sh: PASS ==="
else
    echo "=== test_release_lib.sh: FAIL ===" >&2
fi

exit $exit_code