# 01 — TUI architecture

Status: draft for `crates/codegen/xai-grok-pager/docs/architectures/01-tui.md`.
Derived from codegraph and module docs at `7025243c`.

## 1. Scope

This note describes the terminal UI as a system: its parts, how a frame is
assembled, and how the UI couples to the agent and the services below it. It is
an architecture map, not a user guide. User-facing behavior lives in
`docs/user-guide/`; onboarding lives in `docs/tutorial/`.

## 2. Process model

The pager is an ACP client. It does not embed the model, the session actor, or
the tool runtime.

```mermaid
flowchart LR
  subgraph Pager["xai-grok-pager"]
    EL["event_loop.rs"]
    AV["AppView"]
    AG["AgentView + Scrollback"]
    RC["xai-grok-pager-render"]
  end
  subgraph Agent["xai-grok-shell (agent process)"]
    MA["MvpAgent / ACP"]
    SA["SessionActor"]
    TR["ToolBridge"]
  end
  EL --> AV --> AG --> RC
  EL <-->|"ACP JSON-RPC"| MA
  MA --> SA --> TR
```

The transport is `acp/spawn.rs`; message classification lives in
`acp/tracker.rs`; model state mirrors in `acp/model_state.rs`. A leader/follower
deployment adds `acp/leader_bridge.rs`.

## 3. Crate map

| Crate | Responsibility |
|---|---|
| `xai-grok-pager` | Event loop, view-models, dispatch, ACP client, scrollback, slash commands |
| `xai-grok-pager-render` | Theme, syntax, glyphs, `SafeBuf`, image/video/OSC-8 overlays, terminal flush |
| `xai-grok-pager-minimal` | Minimal front-end (`live.rs`, `full_view.rs`) for embedding and tests |
| `xai-grok-pager-bin` | `grok` / `agent` binary entry point |

## 4. UI model

### 4.1 Surfaces

`AppView::active_view` (`app/app_view.rs:207`) selects one of three surfaces:

| Surface | State owner | Notes |
|---|---|---|
| `Welcome` | `AppView` | Auth, trust, new session, new worktree |
| `Agent(AgentId)` | `AgentView` + `AgentSession` | The main chat surface |
| `AgentDashboard` | `AppView::dashboard` | Multi-session overview; `DashboardReturn` restores the previous surface |

### 4.2 Screen regions

`AgentViewLayout::compute` (`views/agent.rs:178`) stacks the agent surface from
`AgentViewLayoutParams`. Rows, top to bottom:

| Region | Purpose |
|---|---|
| `status_bar` | Session title, mode, branch |
| `tasks` | Background tasks panel |
| `scrollback` / `scrollback_content` | Conversation blocks |
| `todo` | Todo list |
| `queue` | Queued prompts |
| `btw` | `/btw` side-question panel |
| `turn_status` | Running/cancelling/usage row |
| `banner` | Mode-switch banner, ephemeral tips |
| `plugin_cta` | Inline plugin call-to-action |
| `follow_ups` | Suggestion chips |
| `dock` | Consolidated Subagents/Tasks/Watchers/Queued panel |
| `model_notice` | Current-model notice |
| `voice_recording` | Recording indicator |
| `prompt` | Composer |
| `shortcuts` | Context hints |
| `status_line` | Bottom status segments |

`timeline_width` / `scrollbar_x` replace the scrollbar gutter with a timeline
rail when enabled. Short terminals force `cta_height` and `follow_ups_height` to
zero so the prompt and scrollback are never starved.

### 4.3 Panes and focus

`ActivePane` (`views/agent.rs:31`): `Scrollback`, `Todo`, `Queue`, `Prompt`,
`Tasks`, `Dock`. `PaneAreas::hit_test` maps a screen position to a pane;
`active_contexts_for_pane` (`app/agent_view/mod.rs:198`) maps a pane to the
action contexts used for key lookup.

### 4.4 Overlays and modals

`views/` holds the widgets: `modal`, `modal_window`, `overlay`, `overlay_list`,
`list_pane`, `picker`, `permission_view`, `plan_approval_view`,
`question_view`, `file_search`, `history_search`, `dashboard`, `dock`,
`shortcuts_bar`, `status_line`, `context_bar`, `block_viewer`, and the
`extensions_modal` / `mcps_modal` / `memory_modal` / `agents_modal` family.

Overlays are drawn after the base surface and may steal input before panes see
it.

### 4.5 Status line and context bar

`app/status_line.rs` and `app/status_blocks.rs` build the bottom row from
segments (model, usage, branch, mode). `status_line_policy.rs` decides
visibility. `views/context_bar.rs` renders the per-turn context summary.

## 5. State model

| Owner | Holds | Lifetime |
|---|---|---|
| `AppView` | `active_view`, agents map, dashboard, appearance, overlays, auth/trust, pending action | Process |
| `AgentSession` (`app/agent.rs:672`) | `acp_tx`, `session_id`, `models`, `state`, `cwd`, queue, yolo/auto, prompt history | Session |
| `AgentState` (`app/agent.rs:573`) | `Idle`, `TurnRunning`, `TurnCancelling`, `CommandRunning`, `CommandCancelling` | Turn |
| `AgentView` | Scroll, selection, focus, `InputMode`, pane layout, modals | Session |
| `ScrollbackState` | Entries, blocks, turns, selection, search | Session |
| `ModelState` | Available models, current model, effort | Session |

`AgentView` is a view-model: it owns both business state (session, entries) and
UI state (scroll, focus). The module doc flags a future split into `AgentData`
and `AgentViewState` when multi-agent views need shared data.

## 6. Data flow

### 6.1 Keystroke

```mermaid
flowchart TD
  K[crossterm Event] --> EL[event_loop]
  EL --> AV[AppView.handle_input]
  AV --> OV{Overlay or modal?}
  OV -->|yes| ST[Steal Esc / consume]
  OV -->|no| PN{Pane}
  PN -->|Prompt| P1[prompt.handle_key]
  PN -->|Scrollback| S1[scrollback navigation]
  P1 -->|Ignored| AG[AgentScreen lookup]
  S1 -->|Unchanged| AG
  AG -->|Unchanged| ESC[Esc policy]
  ESC -->|Unchanged| GL[Global actions]
  GL --> OUT[InputOutcome]
```

`InputOutcome` (`app/app_view.rs:355`): `Action`, `ActionThenForward`,
`ActionPair`, `ArmPending`, `Changed`, `Unchanged`.

The Esc policy is explicit in `app/agent_view/mod.rs:27-39`: a running turn
never cancels on Esc; a cancelling turn swallows it; idle with a non-empty prompt
arms a double-press clear; idle with messages arms a double-press rewind picker.

### 6.2 Action → Effect → TaskResult

```mermaid
sequenceDiagram
  participant EL as event_loop
  participant D as dispatch
  participant E as effects
  participant T as Task
  EL->>D: Action
  D->>D: mutate AppView (sync)
  D-->>EL: Vec<Effect>
  EL->>E: run effects
  E->>T: spawn on JoinSet
  T-->>EL: TaskResult
  EL->>D: TaskResult
```

`dispatch` is synchronous and deterministic (`dispatch/mod.rs:1-10`): no
terminal, network, or filesystem. `effects` (`effects/mod.rs:1-3`) owns the async
half. This split is what makes dispatch testable without tokio or a terminal.

### 6.3 ACP update

`acp_handler` routes `AcpClientMessage` by concern: `session_notification`,
`permissions`, `interactions`, `queue`, `mcp`, `settings`, `background`,
`subagent_activity`, `subagent_lifecycle`, `workflow_ingest`, `follow_ups`,
`prompt_origin`, `routing`.

A notification mutates `AgentSession`/`AgentView` and appends `RenderBlock`s to
the scrollback. Client decisions (plan approval, permission answers, elicitation)
travel back as ACP ext responses and re-enter as actions.

### 6.4 Config reload

`appearance::ConfigWatcher` and the event loop's config branch re-read
`config.toml` / `pager.toml`, update appearance and settings, and force a redraw.
Security-sensitive gates read the disk layers overlay-free; the overlay is
allowlisted.

## 7. Rendering pipeline

1. `AppView::draw` selects the surface and calls `AgentView::draw`.
2. `AgentView::draw` computes `AgentViewLayout`, draws panes, then overlays.
3. `scrollback::render` walks entries with a `ScratchBuffer`; `wrappers/`
   composes per-block renderers.
4. `pager-render` converts to the ratatui buffer via `SafeBuf`, applies theme,
   syntax, glyph fallback, and media overlays.
5. `terminal_output` flushes; `draw.rs` owns cursor state and escape writing.

Rendering is read-only with respect to state: the draw path must not mutate
business state.

## 8. Integration with core services

| Service | Entry points | What crosses the boundary |
|---|---|---|
| Agent runtime | `acp/spawn.rs`, `acp/tracker.rs`, `app/acp_handler/` | ACP requests, notifications, ext methods |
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

The boundary rule: the pager asks the agent to do work and renders the result.
Business rules (permissions, compaction, tool execution) stay in the shell.

## 9. Extension guide

| Change | Files |
|---|---|
| Keybinding or hint | `actions/defaults.rs`, `ActionId`, `dispatch/router.rs` |
| Slash command | `slash/commands/`, `slash/registry.rs` |
| New view or overlay | `views/`, `ActiveView` or `AppView` overlay state |
| New ACP notification | `acp_handler/session_notification.rs` |
| New config key | `agent/config.rs`, `user-guide/26-config-reference.md` |
| New user doc | `docs/user-guide/`, `src/docs.rs` |
| New architecture note | `docs/architectures/` |

`src/docs.rs` embeds `docs/user-guide/` into the binary. Architecture notes must
stay outside `user-guide/` so they are not shipped to users.

## 10. Invariants and gotchas

- `dispatch` never performs IO; async work is an `Effect`.
- The event loop is the only place that touches the terminal.
- Input bubbling is explicit in code; `context_matches` does not hide it.
- Esc never cancels a running turn.
- `AgentDashboard` state lives on `AppView`, not in the enum variant.
- `AgentView` mixes data and view state today; a split is planned.
- Draw must not mutate business state.
- `ActivePane::Dock` hit-tests its embedded queue body as `Queue` first.

## 11. Source map

| Concern | Path |
|---|---|
| Loop | `src/app/event_loop.rs` |
| Root view | `src/app/app_view.rs` |
| Agent view | `src/app/agent_view/` |
| Actions | `src/app/actions.rs`, `src/actions/` |
| Dispatch | `src/app/dispatch/` |
| Effects | `src/app/effects/` |
| ACP client | `src/acp/` |
| ACP routing | `src/app/acp_handler/` |
| Scrollback | `src/scrollback/` |
| Widgets | `src/views/` |
| Renderer | `xai-grok-pager-render/src/render/` |
| Layout | `src/views/agent.rs` |