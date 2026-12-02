# AGENTS.md — Grok Build Agent Workflow

This document describes the standard workflow for agents working on this repository.

---

## Release Workflow (from `.github/workflows/release.yml`)

### Version & Tag Requirements

| Item | Required Value |
|------|----------------|
| Git tag | `vX.Y.Z` or `vX.Y.Z-rcN` — `release.yml` accepts both |
| `[workspace.package].version` in root `Cargo.toml` | Must equal the tag without `v` (currently 1.0.51-rc2) |
| `Cargo.lock` | Must be committed in the same change; `--locked` builds fail otherwise |
| Asset names | `grok-<version>-<platform>` and `.gz`, plus `grok-<target>.tar.gz` |
| Platforms | macos-aarch64, macos-x86_64, linux-x86_64, linux-aarch64 |

**Important:** A version bump must commit `Cargo.toml` **and** `Cargo.lock` together. Use `scripts/bump.sh`, which does both, or `cargo metadata --format-version 1` after editing the version.

### Cutting a Release

```bash
# Stable release: bumps 1.0.51-rc2 -> 1.0.52, refreshes Cargo.lock, commits, tags, pushes
scripts/bump.sh patch --push

# Release candidate: 1.0.51-rc2 -> 1.0.51-rc3 (same X.Y.Z, next RC id)
scripts/bump.sh patch --rc --push

# Preview the computed version without touching anything
scripts/bump.sh patch --rc --dry-run
```

### Testing a Release Candidate (optional)

`release.yml` builds and publishes RC tags as GitHub prereleases. Note that `install.sh` resolves `releases/latest`, which skips prereleases, so RC binaries must be installed with an explicit version or a `GROK_RELEASE_REPO` pointing at a test repo.

### Installer Verification

After publishing, `install.sh` works with either form:

```bash
# From latest release
GROK_RELEASE_REPO=hungpham10/grok-build \
  bash <(curl -fsSL https://raw.githubusercontent.com/hungpham10/grok-build/main/crates/codegen/xai-grok-pager/scripts/install.sh)

# Or pin a specific version
GROK_RELEASE_REPO=hungpham10/grok-build \
  bash <(curl -fsSL .../install.sh) 1.0.46
```

---

## Agent Workflow

### 1. Planning
- Analyze the task and create a plan in `plan.md` (or `.grok/sessions/.../plan.md`)
- Use `/plan` or `Shift+Tab` to enter plan mode
- For complex changes, break into sub-tasks with clear acceptance criteria

### 2. Create PR
- Open PR with clear description of changes
- Reference any related issues

### 3. Writing Code
- Follow existing code style and patterns in the codebase
- Run `cargo fmt --all` for formating
- Create a new PR and branch, after that push code to github, waiting github action to run using `gh run list --repo hungpham10/grok-build -L 1 --json databaseId,status` for fetching run by id and status. If status is `completed`, everything is done, if not, check if this pipeline is failed or not and use `gh run view <databaseId> --repo hungpham10/grok-build --json jobs --jq '.jobs[] | select(.conclusion == "failure") | {name, databaseId}'` to see which jobs has bee failed and use `gh run view <databaseId> --repo hungpham10/grok-build --log-failed` to see log of failure jobs. In case of running jobs, we can use `gh run watch <databaseId> --repo hungpham10/grok-build --exit-status`.
- Update change code for fixing and back to pushing commit fix
- Keep changes minimal and focused
- Keep history clean; avoid force-pushing after review starts

### 3. Code Review with MCP Codegraph
Before submitting a PR:
- Use `codegraph_search_symbol` to find related symbols
- Use `codegraph_callers` / `codegraph_callees` to trace impact
- Use `codegraph_flow` to understand call chains
- Verify no unintended side effects on related code paths

### 6. Tag Release RC for Testing (optional)
- For major changes, consider a test release in a fork/test repo
- Verify installer works: `GROK_RELEASE_REPO=<fork> bash <(curl -fsSL .../install.sh)`
- Test the binary on target platforms

### 7. Merge PR
- Ensure all CI checks pass
- Merge via GitHub (squash or merge commit)
- Delete feature branch after merge

### 8. Tag Release
```bash
# After merge to main
scripts/bump.sh patch --push          # stable
scripts/bump.sh patch --rc --push     # RC on the same X.Y.Z
```
`scripts/bump.sh` updates `[workspace.package].version`, refreshes and verifies `Cargo.lock`, then commits, tags, and pushes atomically.
The release workflow will build all 4 platforms, create artifacts, and publish the GitHub release (prerelease for RC tags).

---

## Key Files to Remember

- `Cargo.toml` (`[workspace.package].version`) — version source of truth; `Cargo.lock` must move with it
- `scripts/bump.sh` — bump + lock refresh + commit/tag/push
- `.github/workflows/release.yml` — release automation (prepare job verifies the lock)
- `crates/codegen/xai-grok-pager/scripts/install.sh` — installer script
- `AGENTS.md` — this file

---

## Notes

- The `install.sh` script resolves `releases/latest`, which skips prereleases. Only plain `vX.Y.Z` tags become the "latest" release.
- Asset naming: `grok-<version>-<platform>` and `.gz` for install.sh; `grok-<target>.tar.gz` for release assets.
- Four platforms built in matrix: macOS arm64/x64, Linux x64/arm64.
- `SCCACHE` is used on Linux runners for faster builds.
- Tag validation happens in the `prepare` job: tag must match `^v[0-9]+\.[0-9]+\.[0-9]+(-rc[0-9]+)?$` and version must match `Cargo.toml`. The same job runs `cargo metadata --locked` so a stale `Cargo.lock` fails in ~30s instead of after the build matrix.
