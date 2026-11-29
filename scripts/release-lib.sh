#!/usr/bin/env bash
#
# release-lib.sh — shared release tag contract used by release.yml and bump.sh
#
# Functions:
#   parse_tag <tag>           → prints "stable <version>" or "rc <version>"; exits non-zero on invalid tag
#   version_matches_tag <version> <tag>  → exits 0 if tag's version equals version, else non-zero
#   next_rc_id <x.y.z>        → prints the next RC id for the given X.Y.Z (1 if none)

set -euo pipefail

# parse_tag <tag>
# Prints "stable <version>" or "rc <version>" (without the leading 'v').
# Exits non-zero and prints nothing on invalid tag.
parse_tag() {
    local tag="$1"
    # Must start with 'v' and have at least X.Y.Z
    if [[ ! "$tag" =~ ^v([0-9]+)\.([0-9]+)\.([0-9]+)(-rc([0-9]+))?$ ]]; then
        return 1
    fi
    local major="${BASH_REMATCH[1]}"
    local minor="${BASH_REMATCH[2]}"
    local patch="${BASH_REMATCH[3]}"
    local rc="${BASH_REMATCH[5]}"
    local version="${major}.${minor}.${patch}"
    if [[ -n "$rc" ]]; then
        # RC ids must not have leading zeros and must be >= 1
        if [[ "$rc" =~ ^0[0-9] ]] || [[ "$rc" -eq 0 ]]; then
            return 1
        fi
        echo "rc $version"
    else
        echo "stable $version"
    fi
}

# version_matches_tag <version> <tag>
# Exits 0 if the tag's version equals the given version.
# Version may have an -rc suffix; tag is validated and its version is extracted.
version_matches_tag() {
    local version="$1"
    local tag="$2"
    local parsed
    parsed=$(parse_tag "$tag") || return 1
    local type="${parsed%% *}"
    local tag_version="${parsed#* }"
    # For matching: if version has -rc suffix, it must match exactly.
    # If version is bare X.Y.Z, tag must be stable (no rc).
    if [[ "$version" == *-rc* ]]; then
        # Reconstruct full version from tag (e.g., "rc 1.0.46" -> "1.0.46-rc1")
        local rc_id
        rc_id=$(echo "$tag" | sed -E 's/^v[0-9]+\.[0-9]+\.[0-9]+-rc([0-9]+)$/\1/')
        local full_tag_version="${tag_version}-rc${rc_id}"
        [[ "$type" == "rc" && "$version" == "$full_tag_version" ]]
    else
        [[ "$type" == "stable" && "$version" == "$tag_version" ]]
    fi
}

# next_rc_id <x.y.z>
# Prints the next RC id for the given X.Y.Z (1 if none exist).
# Reads the list of tags from stdin (one per line, as from `git tag -l`).
next_rc_id() {
    local x_y_z="$1"
    local max_id=0
    while IFS= read -r tag; do
        local parsed
        parsed=$(parse_tag "$tag") || continue
        local type="${parsed%% *}"
        local tag_version="${parsed#* }"
        if [[ "$type" == "rc" && "$tag_version" == "$x_y_z" ]]; then
            # Extract RC id from the tag
            local rc_id
            rc_id=$(echo "$tag" | sed -E 's/^v[0-9]+\.[0-9]+\.[0-9]+-rc([0-9]+)$/\1/')
            if [[ "$rc_id" -gt "$max_id" ]]; then
                max_id="$rc_id"
            fi
        fi
    done
    echo $((max_id + 1))
}

# If script is executed directly (not sourced), run a simple self-test
if [[ "${BASH_SOURCE[0]}" == "${0}" ]]; then
    echo "=== Self-test for release-lib.sh ==="
    
    # Test parse_tag
    echo "Testing parse_tag..."
    parse_tag "v1.0.46" | grep -q "^stable 1.0.46$" && echo "  PASS: v1.0.46" || { echo "  FAIL: v1.0.46"; exit 1; }
    parse_tag "v1.0.46-rc1" | grep -q "^rc 1.0.46$" && echo "  PASS: v1.0.46-rc1" || { echo "  FAIL: v1.0.46-rc1"; exit 1; }
    parse_tag "v1.0.46-rc12" | grep -q "^rc 1.0.46$" && echo "  PASS: v1.0.46-rc12" || { echo "  FAIL: v1.0.46-rc12"; exit 1; }
    ! parse_tag "1.0.46" >/dev/null && echo "  PASS: rejects 1.0.46" || { echo "  FAIL: should reject 1.0.46"; exit 1; }
    ! parse_tag "v1.0" >/dev/null && echo "  PASS: rejects v1.0" || { echo "  FAIL: should reject v1.0"; exit 1; }
    ! parse_tag "v1.0.46-test" >/dev/null && echo "  PASS: rejects v1.0.46-test" || { echo "  FAIL: should reject v1.0.46-test"; exit 1; }
    ! parse_tag "v1.0.46-rc" >/dev/null && echo "  PASS: rejects v1.0.46-rc" || { echo "  FAIL: should reject v1.0.46-rc"; exit 1; }
    ! parse_tag "v1.0.46-rc0a" >/dev/null && echo "  PASS: rejects v1.0.46-rc0a" || { echo "  FAIL: should reject v1.0.46-rc0a"; exit 1; }
    ! parse_tag "v1.0.46-alpha.1" >/dev/null && echo "  PASS: rejects v1.0.46-alpha.1" || { echo "  FAIL: should reject v1.0.46-alpha.1"; exit 1; }
    ! parse_tag "v1.0.46-rc0" >/dev/null && echo "  PASS: rejects v1.0.46-rc0" || { echo "  FAIL: should reject v1.0.46-rc0"; exit 1; }
    
    # Test version_matches_tag
    echo "Testing version_matches_tag..."
    version_matches_tag "1.0.46" "v1.0.46" && echo "  PASS: 1.0.46 matches v1.0.46" || { echo "  FAIL: 1.0.46 should match v1.0.46"; exit 1; }
    ! version_matches_tag "1.0.46-rc1" "v1.0.46" && echo "  PASS: 1.0.46-rc1 does not match v1.0.46" || { echo "  FAIL: 1.0.46-rc1 should not match v1.0.46"; exit 1; }
    version_matches_tag "1.0.46-rc1" "v1.0.46-rc1" && echo "  PASS: 1.0.46-rc1 matches v1.0.46-rc1" || { echo "  FAIL: 1.0.46-rc1 should match v1.0.46-rc1"; exit 1; }
    ! version_matches_tag "1.0.46" "v1.0.46-rc1" && echo "  PASS: 1.0.46 does not match v1.0.46-rc1" || { echo "  FAIL: 1.0.46 should not match v1.0.46-rc1"; exit 1; }
    ! version_matches_tag "1.0.46-rc2" "v1.0.46-rc1" && echo "  PASS: 1.0.46-rc2 does not match v1.0.46-rc1" || { echo "  FAIL: 1.0.46-rc2 should not match v1.0.46-rc1"; exit 1; }
    
    # Test next_rc_id
    echo "Testing next_rc_id..."
    printf "v1.0.46-rc1\nv1.0.46-rc7\nv1.0.45\n" | next_rc_id "1.0.46" | grep -q "^8$" && echo "  PASS: next_rc_id over rc1, rc7, 1.0.45 -> 8" || { echo "  FAIL: next_rc_id should be 8"; exit 1; }
    printf "" | next_rc_id "1.0.46" | grep -q "^1$" && echo "  PASS: next_rc_id over empty -> 1" || { echo "  FAIL: next_rc_id over empty should be 1"; exit 1; }
    printf "v1.0.46-rc1\nv1.0.46-rc9\nv1.0.46-rc10\n" | next_rc_id "1.0.46" | grep -q "^11$" && echo "  PASS: next_rc_id over rc1, rc9, rc10 -> 11" || { echo "  FAIL: next_rc_id should be 11"; exit 1; }
    printf "v1.0.46-rc1\nv1.0.45-rc5\n" | next_rc_id "1.0.46" | grep -q "^2$" && echo "  PASS: next_rc_id ignores other X.Y.Z" || { echo "  FAIL: next_rc_id should ignore other X.Y.Z"; exit 1; }
    
    echo "=== All tests passed ==="
fi