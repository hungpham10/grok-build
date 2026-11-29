#!/usr/bin/env bash
#
# bump.sh — Bump version and create git tag (auto-fallback to latest tag).
# Usage: ./bump.sh [major|minor|patch] [--rc] [--push]
#
# The script:
#   1. Determines the current version from [workspace.package] version in Cargo.toml
#   2. Increments the version according to the bump type
#   3. With --rc: strips existing -rc suffix, bumps only when X.Y.Z changes,
#      then appends -rc<next_id>
#   4. Writes the new version to Cargo.toml (workspace version)
#   5. Refreshes Cargo.lock so --locked builds pass
#   6. Validates with release-lib.sh before touching git
#   7. Commits, tags, and optionally pushes
#   8. Prints the new version

set -euo pipefail

# Determine script directory (project root)
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CARGO_TOML="$SCRIPT_DIR/Cargo.toml"
CARGO_LOCK="$SCRIPT_DIR/Cargo.lock"
RELEASE_LIB="$SCRIPT_DIR/scripts/release-lib.sh"

# Source the shared library
. "$RELEASE_LIB"

# ------------------------------------------------------------
# Resolve current version from [workspace.package] in Cargo.toml
# ------------------------------------------------------------
if [[ ! -f "$CARGO_TOML" ]]; then
    echo "Error: Cargo.toml not found at $CARGO_TOML" >&2
    exit 1
fi

CURRENT_VERSION=$(grep -m1 '^version = ' "$CARGO_TOML" | cut -d'"' -f2)
if [[ -z "$CURRENT_VERSION" || "$CURRENT_VERSION" != *[0-9]* ]]; then
    echo "Error: Unable to parse a valid version from '$CURRENT_VERSION'." >&2
    exit 1
fi

# Validate version format (MAJOR.MINOR.PATCH[-rcN])
IFS='.' read -r MAJOR MINOR PATCH <<< "$CURRENT_VERSION"
# Strip -rc suffix from patch if present
if [[ "$PATCH" == *-rc* ]]; then
    # This shouldn't happen with a clean state, but handle gracefully
    echo "Warning: current version $CURRENT_VERSION already has -rc suffix; using base version" >&2
    PATCH="${PATCH%%-rc*}"
    CURRENT_VERSION="${MAJOR}.${MINOR}.${PATCH}"
fi

# Validate that all parts are numeric
if [[ -z "$MAJOR" || -z "$MINOR" || -z "$PATCH" ]]; then
    echo "Error: version '$CURRENT_VERSION' is not in MAJOR.MINOR.PATCH format." >&2
    exit 1
fi

# ------------------------------------------------------------
# Parse arguments
# ------------------------------------------------------------
BUMP_LEVEL=2  # default: patch
RC_MODE=false
PUSH=false

while [[ $# -gt 0 ]]; do
    case "$1" in
        major) BUMP_LEVEL=0 ;;
        minor) BUMP_LEVEL=1 ;;
        patch) BUMP_LEVEL=2 ;;
        --rc) RC_MODE=true ;;
        --push) PUSH=true ;;
        *) echo "Error: Invalid argument '$1'. Use 'major', 'minor', 'patch', '--rc', '--push'." >&2; exit 1 ;;
    esac
    shift
done

# ------------------------------------------------------------
# Perform bump
# ------------------------------------------------------------
if [[ "$RC_MODE" == true ]]; then
    # Check if current version already has -rc suffix
    if [[ "$CURRENT_VERSION" == *-rc* ]]; then
        # Current version is already an RC: strip suffix, keep X.Y.Z same, increment RC id
        X_Y_Z="${CURRENT_VERSION%%-rc*}"
        NEXT_RC_ID=$(git tag -l "v${X_Y_Z}-rc*" | sort -V | next_rc_id "$X_Y_Z")
        NEW_VERSION="${X_Y_Z}-rc${NEXT_RC_ID}"
    else
        # Current version is stable: bump X.Y.Z according to level, then start at rc1
        case "$BUMP_LEVEL" in
            0) MAJOR=$((MAJOR + 1)); MINOR=0; PATCH=0 ;;
            1) MINOR=$((MINOR + 1)); PATCH=0 ;;
            2) PATCH=$((PATCH + 1)) ;;
        esac
        X_Y_Z="${MAJOR}.${MINOR}.${PATCH}"
        NEXT_RC_ID=$(git tag -l "v${X_Y_Z}-rc*" | sort -V | next_rc_id "$X_Y_Z")
        NEW_VERSION="${X_Y_Z}-rc${NEXT_RC_ID}"
    fi
else
    # Normal stable bump
    case "$BUMP_LEVEL" in
        0) MAJOR=$((MAJOR + 1)); MINOR=0; PATCH=0 ;;
        1) MINOR=$((MINOR + 1)); PATCH=0 ;;
        2) PATCH=$((PATCH + 1)) ;;
    esac
    NEW_VERSION="${MAJOR}.${MINOR}.${PATCH}"
fi

echo "Bumped version: $CURRENT_VERSION -> $NEW_VERSION"

# ------------------------------------------------------------
# Validate the new version with release-lib.sh before touching git
# ------------------------------------------------------------
TAG="v$NEW_VERSION"
. "$RELEASE_LIB"
parsed=$(parse_tag "$TAG") || { echo "Error: New tag $TAG is invalid (this should never happen)"; exit 1; }
type="${parsed%% *}"
tag_version="${parsed#* }"
if [[ "$type" == "rc" ]]; then
    # Reconstruct full version from tag
    rc_id=$(echo "$TAG" | sed -E 's/^v[0-9]+\.[0-9]+\.[0-9]+-rc([0-9]+)$/\1/')
    full_version="${tag_version}-rc${rc_id}"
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
if ! git diff --quiet || ! git diff --cached --quiet; then
    echo "Error: Working tree is dirty. Commit or stash changes first." >&2
    exit 1
fi

# Refuse to run on detached HEAD
if ! git symbolic-ref -q HEAD >/dev/null; then
    echo "Error: Detached HEAD. Checkout a branch first." >&2
    exit 1
fi

# Refuse if tag already exists
if git rev-parse "v$NEW_VERSION" >/dev/null 2>&1; then
    echo "Error: Tag v$NEW_VERSION already exists." >&2
    exit 1
fi

# ------------------------------------------------------------
# Write the new version to Cargo.toml (workspace version)
# ------------------------------------------------------------
sed -E "s/^version = \"[^\"]*\"/version = \"$NEW_VERSION\"/" "$CARGO_TOML" > "$CARGO_TOML.tmp"
mv "$CARGO_TOML.tmp" "$CARGO_TOML"

# ------------------------------------------------------------
# Refresh Cargo.lock so --locked builds pass
# ------------------------------------------------------------
if [[ -f "$CARGO_LOCK" ]] && command -v cargo >/dev/null 2>&1; then
    cargo update --workspace --offline 2>/dev/null || cargo update --workspace
fi

# ------------------------------------------------------------
# Git operations
# ------------------------------------------------------------
git add "$CARGO_TOML"
if [[ -f "$CARGO_LOCK" ]]; then
    git add "$CARGO_LOCK"
fi
git commit -m "chore(release): $NEW_VERSION"
git tag -a "v$NEW_VERSION" -m "Release $NEW_VERSION"

echo "Version $NEW_VERSION committed and tagged locally."

# Push if requested
if [[ "$PUSH" == true ]]; then
    git push
    git push origin "v$NEW_VERSION"
    echo "Version $NEW_VERSION pushed to remote."
else
    echo "To push: git push && git push origin v$NEW_VERSION"
fi

echo "$NEW_VERSION"