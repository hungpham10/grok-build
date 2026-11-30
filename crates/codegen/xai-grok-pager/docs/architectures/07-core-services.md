# 07 — Core services

Status: draft for `crates/codegen/xai-grok-pager/docs/architectures/07-core-services.md`.
Derived from codegraph and module docs at `7025243c`.

Companion notes: [01 — TUI](01-tui.md) §8 (the service table),
[02 — State model](02-state-model.md) (each service’s state owners),
[04 — Dispatch and effects](04-dispatch-and-effects.md) (effects that talk to these services),
[06 — ACP integration](06-acp-integration.md) (notifications that update service state),
[index](index.md).

## 1. Scope

This note maps the service table from [01 §8](01-tui.md#8-integration-with-core-services)
to entry points. It does not repeat state ownership — see [02](02-state-model.md).

| Service | Entry points | What crosses the boundary |
|---|---|---|
| Configuration | `app/appearance`, `app/settings`, `app/event_loop.rs` | `ConfigWatcher` reload, settings writes |
| Auth | `app/app_view.rs` (`AuthState`), `app/dispatch/auth.rs` | Login, token paste, auth-method metadata |
| Sessions | `app/dispatch/session/`, `sessions_cmd.rs` | Create, load, resume, fork, rewind, compact |
| Worktrees | `worktree_cmd/`, `app/worktree_session.rs` | Create/attach/remove worktrees |
| Memory | `memory_cmd.rs`, `views/memory_modal.rs` | `/flush`, `/dream`, memory search |
| Skills and commands | `slash/`, `acp/skills_listing.rs` | Skill discovery, slash registry |
| Agents and personas | `app/roster.rs`, `views/agents_modal.rs` | Agent definitions, personas |
| MCP | `mcp_cmd.rs`, `app/acp_handler/mcp.rs`, `views/mcps_modal.rs` | Server list, OAuth, tool inventory |
| Hooks and plugins | `plugin_cmd.rs`, `views/extensions_modal.rs` | Lifecycle hooks, plugin state |
| Telemetry | `tracing.rs`, `unified_log.rs` | Spans, unified log, startup phases |
| Background tasks | `app/acp_handler/background.rs`, `views/dock` | Task lifecycle, scheduling, monitors |
| Voice | `voice/`, `app/voice_state.rs` | Capture, transcription, recording indicator |
| Media | `inline_media_ffmpeg.rs`, `pager-render/image_overlay` | Inline images, video, previews |

## 2. Configuration

- `app/appearance`: `AppearanceConfig`, `ConfigWatcher` (reloads `config.toml`/`pager.toml`)
- `app/settings`: persisted UI settings, defaults, migration
- Event loop branch re-reads on `ConfigWatcher` event and forces a redraw
- Security-sensitive gates read disk layers overlay-free; the overlay is allowlisted ([01 §6.4](01-tui.md#64-config-reload))

## 3. Auth

- `AppView.auth_state` (`app/app_view.rs:275`): `Authenticating`, `Authenticated`, `Unauthenticated`
- `AppView.trust_state`: folder trust for welcome screen
- Dispatch: `app/dispatch/auth.rs` handles login, token paste, provider metadata
- Effect: `Effect::RunStatusLineCommand` for provider web flows

## 4. Sessions

- Dispatch: `app/dispatch/session/` (lifecycle, load, fork, rewind, compact)
- `sessions_cmd.rs` builds the session picker and recent list
- State owners: `AgentView` + `AgentSession` ([02 §4](02-state-model.md#4-agentview--session-scope), [§5](02-state-model.md#5-agentsession-and-agentstate))
- Home session (optimistic husk) and foreign resume are special cases

## 5. Worktrees

- `worktree_cmd/`: CLI commands (`/worktree create`, `list`, `remove`, `attach`)
- `app/worktree_session.rs`: worktree-aware session creation and cwd resolution
- `AgentSession.cwd` / `is_worktree` track the worktree root
- Dashboard persistence ([02 §9](02-state-model.md#9-persistence)) includes worktree layout

## 6. Memory

- `memory_cmd.rs`: `/flush`, `/dream`, search
- `views/memory_modal.rs`: browse and apply memory entries
- Persisted to disk; read by the agent at session start

## 7. Skills and commands

- `slash/commands/`: each slash command is a file; `slash/registry.rs` collects them
- `acp/skills_listing.rs`: queries the agent for available skills
- `dispatch/router.rs` routes `Action::Slash` to the command

## 8. Agents and personas

- `app/roster.rs`: agent definitions, built-in and user
- `views/agents_modal.rs`: picker UI
- Personas live in the agent definition; tone sliders map to NNGroup dimensions

## 9. MCP

- `mcp_cmd.rs`: CLI commands (`/mcp add`, `list`, `remove`, `auth`)
- `app/acp_handler/mcp.rs`: server status, init progress, tools changed notifications
- `views/mcps_modal.rs`: OAuth flows, tool inventory, server config

## 10. Hooks and plugins

- `plugin_cmd.rs`: `/plugin` lifecycle
- `views/extensions_modal.rs`: enable/disable, config
- Hooks fire on session events; plugins are external processes

## 11. Telemetry

- `tracing.rs`: spans, ACP trace target
- `unified_log.rs`: structured log for diagnostics
- `startup/` phases recorded in `xai_grok_telemetry`

## 12. Background tasks

- `app/acp_handler/background.rs`: task spawn, stdout routing, completion, git head, monitors, scheduled tasks
- `views/dock`: consolidated Subagents/Tasks/Watchers/Queued panel
- `BgTaskState` on `AgentSession` ([02 §5](02-state-model.md#5-agentsession-and-agentstate))

## 13. Voice

- `voice/`: capture, VAD, transcription
- `app/voice_state.rs`: `VoiceState` on `AppView`, recording indicator in render params
- Push-to-talk and toggle modes; interim transcript overlay on prompt

## 14. Media

- `inline_media_ffmpeg.rs`: video thumbnail, duration probe
- `pager-render/image_overlay`: Kitty/ITerm2/Sixel image render, video playback
- `AgentView.inline_media_cache` holds decoded frames and hit areas

## 15. Source map

| Concern | Path |
|---|---|
| Configuration | `src/app/appearance/`, `src/app/settings.rs`, `src/app/event_loop.rs` |
| Auth | `src/app/app_view.rs`, `src/app/dispatch/auth.rs` |
| Sessions | `src/app/dispatch/session/`, `src/sessions_cmd.rs` |
| Worktrees | `src/worktree_cmd/`, `src/app/worktree_session.rs` |
| Memory | `src/memory_cmd.rs`, `src/views/memory_modal.rs` |
| Skills | `src/slash/`, `src/acp/skills_listing.rs` |
| Agents | `src/app/roster.rs`, `src/views/agents_modal.rs` |
| MCP | `src/mcp_cmd.rs`, `src/app/acp_handler/mcp.rs`, `src/views/mcps_modal.rs` |
| Hooks | `src/plugin_cmd.rs`, `src/views/extensions_modal.rs` |
| Telemetry | `src/tracing.rs`, `src/unified_log.rs` |
| Background | `src/app/acp_handler/background.rs`, `src/views/dock.rs` |
| Voice | `src/voice/`, `src/app/voice_state.rs` |
| Media | `src/inline_media_ffmpeg.rs`, `xai-grok-pager-render/src/render/image_overlay.rs` |
| Architecture index | `docs/architectures/index.md` |
| State model | `docs/architectures/02-state-model.md` |