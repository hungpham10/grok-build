# AGENTS.md — Grok Build Agent Workflow

This document describes the standard workflow for agents working on this repository.

---

## Release Workflow (from `.github/workflows/release.yml`)

### Version & Tag Requirements

| Item | Required Value |
|------|----------------|
| Git tag | `vX.Y.Z`, no suffix — release.yml validates `^v[0-9]+\.[0-9]+\.[0-9]+$` |
| `xai-grok-pager-bin/Cargo.toml` version | Must equal the tag without `v` (currently 1.0.45) |
| Asset names | `grok-<version>-<platform>` and `.gz`, plus `grok-<target>.tar.gz` |
| Platforms | macos-aarch64, macos-x86_64, linux-x86_64, linux-aarch64 |

**Important:** A suffix such as `v1.0.46-rc1` is rejected by `release.yml`, and `install.sh` resolves `releases/latest`, which skips prereleases. Use a plain stable tag.

### Cutting a Release

```bash
# 1. Bump crates/codegen/xai-grok-pager-bin/Cargo.toml to new version (e.g., 1.0.46)
# 2. Commit
git commit -am "release: 1.0.46"
# 3. Tag and push
git tag -a v1.0.46 -m "Release 1.0.46"
git push origin HEAD v1.0.46
```

### Testing a Release Candidate (optional)

For pre-release testing, use a separate test repo or fork. The workflow rejects prerelease suffixes, so RC testing must use a plain version in a test repository.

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
# 1. Bump version in crates/codegen/xai-grok-pager-bin/Cargo.toml
# 2. Commit
git commit -am "release: X.Y.Z"
# 3. Tag and push
git tag -a vX.Y.Z -m "Release X.Y.Z"
git push origin HEAD vX.Y.Z
```
The release workflow will build all 4 platforms, create artifacts, and publish the GitHub release.

---

## Key Files to Remember

- `crates/codegen/xai-grok-pager-bin/Cargo.toml` — version source of truth
- `.github/workflows/release.yml` — release automation
- `crates/codegen/xai-grok-pager/scripts/install.sh` — installer script
- `AGENTS.md` — this file

---

## Notes

- The `install.sh` script resolves `releases/latest`, which skips prereleases. Only plain `vX.Y.Z` tags become the "latest" release.
- Asset naming: `grok-<version>-<platform>` and `.gz` for install.sh; `grok-<target>.tar.gz` for release assets.
- Four platforms built in matrix: macOS arm64/x64, Linux x64/arm64.
- `SCCACHE` is used on Linux runners for faster builds.
- Tag validation happens in the `prepare` job: tag must match `^v[0-9]+\.[0-9]+\.[0-9]+$` and version must match `Cargo.toml`.
