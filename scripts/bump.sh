#!/usr/bin/env bash
#
# bump.sh — Bump the workspace version, refresh Cargo.lock, commit and tag.
# Usage: scripts/bump.sh [major|minor|patch] [--rc] [--push] [--dry-run]
#
# The script:
#   1. Reads the version from [workspace.package] in Cargo.toml (x.y.z[-rcN])
#   2. Computes the next version:
#        - stable current: bump the level (default patch), then start at rc1 with --rc
#        - rc current: with --rc and no explicit level, increment the RC id on the
#          same x.y.z; an explicit level or no --rc bumps x.y.z
#   3. Refreshes Cargo.lock so `--locked` builds pass, and fails if the refresh
#      changed anything other than the workspace members' own versions
#   4. Validates the new tag with release-lib.sh before touching git
#   5. Commits Cargo.toml + Cargo.lock, tags, and optionally pushes
#   6. Prints the new version
#
# Exit codes: 0 on success, 1 on any validation, lock or git failure.

set -euo pipefail

# Determine script directory (project root)
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CARGO_TOML="$SCRIPT_DIR/Cargo.toml"
CARGO_LOCK="$SCRIPT_DIR/Cargo.lock"
RELEASE_LIB="$SCRIPT_DIR/scripts/release-lib.sh"

# Source the shared library
. "$RELEASE_LIB"

# ------------------------------------------------------------
# Read the version from [workspace.package] (section-scoped, not first match)
# ------------------------------------------------------------
read_workspace_version() {
    awk '
        /^\[workspace\.package\]/ { in_section = 1; next }
        /^\[/ { in_section = 0 }
        in_section && /^version[[:space:]]*=/ {
            line = $0
            sub(/^version[[:space:]]*=[[:space:]]*"/, "", line)
            sub(/".*$/, "", line)
            print line
            exit
        }
    ' "$CARGO_TOML"
}

write_workspace_version() {
    local new_version="$1"
    awk -v new_version="$new_version" '
        /^\[workspace\.package\]/ { in_section = 1 }
        /^\[/ && !/^\[workspace\.package\]/ { in_section = 0 }
        in_section && /^version[[:space:]]*=/ {
            print "version = \"" new_version "\""
            next
        }
        { print }
    ' "$CARGO_TOML" > "$CARGO_TOML.tmp"
    mv "$CARGO_TOML.tmp" "$CARGO_TOML"
}

if [[ ! -f "$CARGO_TOML" ]]; then
    echo "Error: Cargo.toml not found at $CARGO_TOML" >&2
    exit 1
fi

CURRENT_VERSION=$(read_workspace_version)
if ! parsed=$(parse_version "$CURRENT_VERSION"); then
    echo "Error: '$CURRENT_VERSION' in [workspace.package] is not x.y.z or x.y.z-rcN." >&2
    exit 1
fi

# ------------------------------------------------------------
# Parse arguments
# ------------------------------------------------------------
BUMP_LEVEL=2  # default: patch
RC_MODE=false
PUSH=false
DRY_RUN=false
LEVEL_EXPLICIT=false

while [[ $# -gt 0 ]]; do
    case "$1" in
        major) BUMP_LEVEL=0; LEVEL_EXPLICIT=true ;;
        minor) BUMP_LEVEL=1; LEVEL_EXPLICIT=true ;;
        # `patch` is the default level: on an RC it means "same X.Y.Z, next RC id".
        patch) BUMP_LEVEL=2; LEVEL_EXPLICIT=false ;;
        --rc) RC_MODE=true ;;
        --push) PUSH=true ;;
        --dry-run) DRY_RUN=true ;;
        *) echo "Error: Invalid argument '$1'. Use 'major', 'minor', 'patch', '--rc', '--push', '--dry-run'." >&2; exit 1 ;;
    esac
    shift
done

# ------------------------------------------------------------
# Compute the next version
# ------------------------------------------------------------
version_type="${parsed%% *}"
version_rest="${parsed#* }"

if [[ "$version_type" == "rc" ]]; then
    base_version="${version_rest% *}"
    current_rc_id="${version_rest##* }"
else
    base_version="$CURRENT_VERSION"
    current_rc_id=0
fi

next_base="$base_version"
rc_id=0
if [[ "$RC_MODE" == true ]]; then
    if [[ "$version_type" == "rc" && "$LEVEL_EXPLICIT" != true ]]; then
        # Same x.y.z, next RC id (never below current + 1).
        rc_id=$((current_rc_id + 1))
        tag_next=$(git -C "$SCRIPT_DIR" tag -l "v${base_version}-rc*" | sort -V | next_rc_id "$base_version")
        if (( tag_next > rc_id )); then
            rc_id="$tag_next"
        fi
    else
        # Stable current, or an explicit level change: bump x.y.z and start a new RC series.
        case "$BUMP_LEVEL" in
            0) next_base=$(bump_version "$base_version" major) ;;
            1) next_base=$(bump_version "$base_version" minor) ;;
            2) next_base=$(bump_version "$base_version" patch) ;;
        esac
        rc_id=$(git -C "$SCRIPT_DIR" tag -l "v${next_base}-rc*" | sort -V | next_rc_id "$next_base")
    fi
    NEW_VERSION="${next_base}-rc${rc_id}"
else
    case "$BUMP_LEVEL" in
        0) NEW_VERSION=$(bump_version "$base_version" major) ;;
        1) NEW_VERSION=$(bump_version "$base_version" minor) ;;
        2) NEW_VERSION=$(bump_version "$base_version" patch) ;;
    esac
fi

echo "Bumped version: $CURRENT_VERSION -> $NEW_VERSION"

# ------------------------------------------------------------
# Validate the new version with release-lib.sh before touching git
# ------------------------------------------------------------
TAG="v$NEW_VERSION"
parsed=$(parse_tag "$TAG") || { echo "Error: New tag $TAG is invalid (this should never happen)"; exit 1; }
type="${parsed%% *}"
tag_version="${parsed#* }"
if [[ "$type" == "rc" ]]; then
    # Reconstruct full version from tag
    rc_id_from_tag=$(echo "$TAG" | sed -E 's/^v[0-9]+\.[0-9]+\.[0-9]+-rc([0-9]+)$/\1/')
    full_version="${tag_version}-rc${rc_id_from_tag}"
    if [[ "$full_version" != "$NEW_VERSION" ]]; then
        echo "Error: Version mismatch after parsing tag $TAG (got $full_version, expected $NEW_VERSION)" >&2
        exit 1
    fi
else
    if [[ "$tag_version" != "$NEW_VERSION" ]]; then
        echo "Error: Version mismatch after parsing tag $TAG (got $tag_version, expected $NEW_VERSION)" >&2
        exit 1
    fi
fi

# ------------------------------------------------------------
# Pre-flight checks
# ------------------------------------------------------------
# Refuse to run on a dirty tree
if ! git -C "$SCRIPT_DIR" diff --quiet || ! git -C "$SCRIPT_DIR" diff --cached --quiet; then
    echo "Error: Working tree is dirty. Commit or stash changes first." >&2
    exit 1
fi

# Refuse to run on detached HEAD
if ! git -C "$SCRIPT_DIR" symbolic-ref -q HEAD >/dev/null; then
    echo "Error: Detached HEAD. Checkout a branch first." >&2
    exit 1
fi

# Refuse if tag already exists
if git -C "$SCRIPT_DIR" rev-parse "v$NEW_VERSION" >/dev/null 2>&1; then
    echo "Error: Tag v$NEW_VERSION already exists." >&2
    exit 1
fi

if [[ "$DRY_RUN" == true ]]; then
    echo "Dry run: no files changed, no tag created."
    echo "$NEW_VERSION"
    exit 0
fi

# ------------------------------------------------------------
# Write the new version to Cargo.toml and refresh Cargo.lock
# ------------------------------------------------------------
# Roll back the version bump if anything below fails before the commit.
COMMITTED=0
restore_on_failure() {
    if [[ "$COMMITTED" != 1 ]]; then
        git -C "$SCRIPT_DIR" checkout -- Cargo.toml 2>/dev/null || true
        git -C "$SCRIPT_DIR" checkout -- Cargo.lock 2>/dev/null || true
    fi
}
trap restore_on_failure EXIT

write_workspace_version "$NEW_VERSION"

if ! command -v cargo >/dev/null 2>&1; then
    echo "Error: cargo not found; cannot refresh Cargo.lock." >&2
    exit 1
fi

# Minimal-churn refresh: rewrites the workspace members' versions while keeping
# third-party pins. `cargo update` is not used because it can move dependencies.
if ! cargo metadata --format-version 1 --manifest-path "$CARGO_TOML" >/dev/null 2>&1; then
    echo "Error: cargo metadata failed; Cargo.lock was not refreshed." >&2
    exit 1
fi

# Prove the lock now satisfies --locked (the CI/release build gate).
if ! cargo metadata --locked --format-version 1 --manifest-path "$CARGO_TOML" >/dev/null; then
    echo "Error: Cargo.lock still does not satisfy --locked." >&2
    exit 1
fi

# The bump must not change resolved dependencies, only workspace member versions.
if git -C "$SCRIPT_DIR" diff --unified=0 -- Cargo.lock | grep -Eq '^[+-](name|source|checksum|dependencies)'; then
    echo "Error: Cargo.lock refresh changed resolved dependencies; review before releasing." >&2
    exit 1
fi

# ------------------------------------------------------------
# Git operations
# ------------------------------------------------------------
git -C "$SCRIPT_DIR" commit -m "chore(release): $NEW_VERSION" -- Cargo.toml Cargo.lock
COMMITTED=1
git -C "$SCRIPT_DIR" tag -a "v$NEW_VERSION" -m "Release $NEW_VERSION"

echo "Version $NEW_VERSION committed and tagged locally."

if [[ "$PUSH" == true ]]; then
    git -C "$SCRIPT_DIR" push --atomic origin HEAD "refs/tags/v$NEW_VERSION"
    echo "Version $NEW_VERSION pushed to remote."
else
    echo "To push: git push && git push origin v$NEW_VERSION"
fi

echo "$NEW_VERSION"