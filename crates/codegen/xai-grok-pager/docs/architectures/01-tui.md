# 01 — TUI architecture

Status: draft for `crates/codegen/xai-grok-pager/docs/architectures/01-tui.md`.
Derived from codegraph and module docs at `7025243c`.

Companion notes: [02 — State model](02-state-model.md) (ownership, lifetimes,
mutation rules), [03 — Input and actions](03-input-and-actions.md) (keystroke
routing, `ActionId`, `InputOutcome`, Esc policy),
[04 — Dispatch and effects](04-dispatch-and-effects.md) (reducer, `Effect`,
`TaskResult`), [05 — Rendering pipeline](05-rendering.md) (layout, scrollback,
`SafeBuf`, theme, media), [06 — ACP integration](06-acp-integration.md)
(spawn, tracker, `acp_handler`, ext methods), [07 — Core services](07-core-services.md)
(config, auth, sessions, worktrees, memory, MCP, hooks, telemetry, voice, media),
[08 — Extension guide](08-extension-guide.md) (keybindings, views, config,
notifications, docs), [index](index.md) (layer model and document map). This
note describes *flow and composition*; `02` describes *state*; `03` describes
*input*; `04` describes *the reducer*; `05` describes *render*; `06` describes
*ACP*; `07` describes *services*; `08` describes *extensions*. Where a section
below names a state owner, it links to the section that defines it.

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

Owner detail: `AppView` fields in [02 §3](02-state-model.md#3-appview--process-scope),
`AgentView` + `AgentSession` in [02 §4](02-state-model.md#4-agentview--session-scope)
and [02 §5](02-state-model.md#5-agentsession-and-agentstate), dashboard
persistence in [02 §9](02-state-model.md#9-persistence).

### 4.2 Screen regions

`AgentViewLayout::compute` (`views/agent.rs:178`) stacks the agent surface from
`AgentViewLayoutParams`. Rows, top to bottom:

| Region | Purpose | Backed by |
|---|---|---|
| `status_bar` | Session title, mode, branch | `AgentView.session` (`app/agent.rs:672`) → [02 §5](02-state-model.md#5-agentsession-and-agentstate) |
| `tasks` | Background tasks panel | `AgentSession.bg_tasks` (`app/agent.rs:751`) |
| `scrollback` / `scrollback_content` | Conversation blocks | `ScrollbackState` (`scrollback/state/mod.rs:53`) → [02 §7](02-state-model.md#7-scrollbackstate--conversation-plus-viewport) |
| `todo` | Todo list | `AgentView.todo` (`app/agent_view/mod.rs:747`) |
| `queue` | Queued prompts | `AgentSession.pending_prompts` (`app/agent.rs:686`) + `AgentView.shared_queue` (`:752`) → [02 §4](02-state-model.md#4-agentview--session-scope) |
| `btw` | `/btw` side-question panel | `AgentView.btw_state` (`app/agent_view/mod.rs:1201`) |
| `turn_status` | Running/cancelling/usage row | `AgentState` (`app/agent.rs:573`) → [02 §5](02-state-model.md#5-agentsession-and-agentstate) |
| `banner` | Mode-switch banner, ephemeral tips | `AgentView.mode_switch_banner` (`app/agent_view/mod.rs:1228`) |
| `plugin_cta` | Inline plugin call-to-action | `AgentView.plugin_cta` (`app/agent_view/mod.rs:1504`) |
| `follow_ups` | Suggestion chips | `AgentView.follow_ups` (`app/agent_view/mod.rs:1508`) |
| `dock` | Consolidated Subagents/Tasks/Watchers/Queued panel | `AgentView.dock_*` (`app/agent_view/mod.rs:816–843`) |
| `model_notice` | Current-model notice | `ModelState` (`acp/model_state.rs:55`) → [02 §6](02-state-model.md#6-modelstate--two-instances-one-rule) |
| `voice_recording` | Recording indicator | `AppView.voice_state` (`app/app_view.rs:1092`) → [02 §3](02-state-model.md#3-appview--process-scope) |
| `prompt` | Composer | `AgentView.prompt` (`app/agent_view/mod.rs:744`) |
| `shortcuts` | Context hints | `AgentView.input_mode` (`app/agent_view/mod.rs:856`) |
| `status_line` | Bottom status segments | `AppView.status_line` (`app/app_view.rs:549`) → [02 §3](02-state-model.md#3-appview--process-scope) |

`timeline_width` / `scrollbar_x` replace the scrollbar gutter with a timeline
rail when enabled. Short terminals force `cta_height` and `follow_ups_height` to
zero so the prompt and scrollback are never starved.

Regions render state that already exists; none of them compute or cache business
data during draw. See [02 §10](02-state-model.md#10-mutation-rules) for what
draw may touch (`scratch`, `cursor`, layout cache only).

### 4.3 Panes and focus

`ActivePane` (`views/agent.rs:31`): `Scrollback`, `Todo`, `Queue`, `Prompt`,
`Tasks`, `Dock`. `PaneAreas::hit_test` maps a screen position to a pane;
`active_contexts_for_pane` (`app/agent_view/mod.rs:198`) maps a pane to the
action contexts used for key lookup.

Focus is state, not a render artifact: `AgentView.active_pane`
(`app/agent_view/mod.rs:815`) survives redraws and is read by the Esc policy and
by `PaneAreas::hit_test`. Hit rectangles (`pane_areas`, `:967`) are written
during layout and consumed by the next input event, so they lag one frame after
a resize. See [02 §4](02-state-model.md#4-agentview--session-scope).

### 4.4 Overlays and modals

`views/` holds the widgets: `modal`, `modal_window`, `overlay`, `overlay_list`,
`list_pane`, `picker`, `permission_view`, `plan_approval_view`,
`question_view`, `file_search`, `history_search`, `dashboard`, `dock`,
`shortcuts_bar`, `status_line`, `context_bar`, `block_viewer`, and the
`extensions_modal` / `mcps_modal` / `memory_modal` / `agents_modal` family.

Overlays are drawn after the base surface and may steal input before panes see
it.

Overlay state lives on `AgentView` (`active_modal` `app/agent_view/mod.rs:876`,
`question_view` `:1245`, `elicitation_view` `:1246`, `block_viewer` `:1234`,
`plan_approval_view` `:1345`), except surfaces owned by the app
(`AppView.dashboard` `app/app_view.rs:1061`,
`AppView.import_claude_modal` `:1046`). An overlay that needs data from both
should hold only the interaction state and read the rest from its owner. Field
map: [02 §3](02-state-model.md#3-appview--process-scope),
[02 §4](02-state-model.md#4-agentview--session-scope).

### 4.5 Status line and context bar

`app/status_line.rs` and `app/status_blocks.rs` build the bottom row from
segments (model, usage, branch, mode). `status_line_policy.rs` decides
visibility. `views/context_bar.rs` renders the per-turn context summary.

## 5. State model

The full model — ownership tree, lifetimes, per-field clusters, mutation rules —
lives in [02 — State model](02-state-model.md). This is the one-paragraph summary
needed to read the rest of this note.

`AppView` (`app/app_view.rs:499`) is process-scoped and owns the agents map, the
shared `ModelState`, appearance, overlays, auth, and the dashboard
([02 §3](02-state-model.md#3-appview--process-scope)). Each `AgentView`
(`app/agent_view/mod.rs:740`) owns its `AgentSession` by value, its
`ScrollbackState`, its panes, and its mode/overlay state
([02 §4](02-state-model.md#4-agentview--session-scope)). `AgentSession`
(`app/agent.rs:672`) is the business half: ACP handle, session id, model state,
`AgentState`, queue, tracker
([02 §5](02-state-model.md#5-agentsession-and-agentstate)). `AgentState`
(`app/agent.rs:573`) is turn-scoped and mutually exclusive. `ScrollbackState`
(`scrollback/state/mod.rs:53`) owns entries, viewport, selection, and turn
navigation ([02 §7](02-state-model.md#7-scrollbackstate--conversation-plus-viewport)).
`AcpUpdateTracker` (`acp/tracker.rs:360`) is projection state that turns ACP
notifications into scrollback entries and is reset per turn
([02 §8](02-state-model.md#8-acpupdatetracker--the-projection-layer)).

`AgentView` mixes business and UI state today (module doc, `agent_view/mod.rs`
lines 1–5); the planned `AgentData` / `AgentViewState` split is tracked in
[02 §4](02-state-model.md#4-agentview--session-scope).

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

`InputOutcome` ([03 §4](03-input-and-actions.md#4-inputoutcome-and-pendingaction), `app/app_view.rs:355`): `Action`, `ActionThenForward`,
`ActionPair`, `ArmPending`, `Changed`, `Unchanged`.

The Esc policy ([03 §5](03-input-and-actions.md#5-esc-policy-rationale)) is explicit in `app/agent_view/mod.rs:27-39`: a running turn
never cancels on Esc; a cancelling turn swallows it; idle with a non-empty prompt
arms a double-press clear; idle with messages arms a double-press rewind picker.

Every terminal outcome is either a state mutation (via `Action`) or an armed
pending action. `ArmPending` writes `AgentView.pending_action` /
`AppView.pending_action` (`app/app_view.rs:534`), which is what makes the
double-press gestures stateful across frames. Predicates that gate the policy
read `AgentState` ([02 §5](02-state-model.md#5-agentsession-and-agentstate)).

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
half. Field-level write rules are
[04 — Dispatch and effects](04-dispatch-and-effects.md). This split is what
makes dispatch testable without tokio or a terminal.

The diagram is also the write barrier: `dispatch` is the only writer of
`AppView`, and `effects` writes nothing. Effects produced mid-dispatch are
buffered in `AppView.pending_effects` (`app/app_view.rs:682`) and drained by the
loop; `dispatch_depth` (`:754`) guards re-entry. Writer table:
[02 §10](02-state-model.md#10-mutation-rules); buffering rules:
[02 §3](02-state-model.md#3-appview--process-scope).

### 6.3 ACP update

`acp_handler` routes `AcpClientMessage` by concern: `session_notification`,
`permissions`, `interactions`, `queue`, `mcp`, `settings`, `background`,
`subagent_activity`, `subagent_lifecycle`, `workflow_ingest`, `follow_ups`,
`prompt_origin`, `routing`.

A notification mutates `AgentSession`/`AgentView` and appends `RenderBlock`s to
the scrollback. Client decisions (plan approval, permission answers, elicitation)
travel back as ACP ext responses and re-enter as actions.

What a notification writes is not arbitrary. Streaming turns go through
`AcpUpdateTracker::handle_update` (`acp/tracker.rs:941`), which owns in-flight
tool calls and orphan updates until `finish_turn` (`:1034`) commits them to the
scrollback. Anything read from the tracker by the view is a bug; it must first
become an entry
([02 §8](02-state-model.md#8-acpupdatetracker--the-projection-layer)). Replay is
fenced by `AgentView.last_applied_event_seq` / `last_seen_event_seq`
([02 §4](02-state-model.md#4-agentview--session-scope)).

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

Rendering is read-only with respect to business state. The documented exceptions
are `AppView.scratch` (`app/app_view.rs:529`), `AppView.cursor` (`:532`), and the
scrollback layout cache (`scrollback/state/mod.rs:162`). Geometry changes must
bump `ScrollbackState::generation` and content changes
`content_generation`, or the cache serves stale layout
([02 §7](02-state-model.md#7-scrollbackstate--conversation-plus-viewport),
[02 §10](02-state-model.md#10-mutation-rules)).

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

Each service maps to state described in `02`: agent runtime →
`AcpUpdateTracker` ([§8](02-state-model.md#8-acpupdatetracker--the-projection-layer));
configuration → `AppView.current_ui` / `appearance`
([§3](02-state-model.md#3-appview--process-scope)); auth →
`AppView.auth_state` / `trust_state`; sessions → `AgentView` + `AgentSession`
([§4](02-state-model.md#4-agentview--session-scope),
[§5](02-state-model.md#5-agentsession-and-agentstate)); worktrees →
`AgentSession.cwd` / `is_worktree`; voice → `AppView.voice_state`; media →
`AgentView.inline_media_cache`. Only the dashboard layout is persisted by the
pager; everything else is reloaded or replayed
([02 §9](02-state-model.md#9-persistence)).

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
- `AgentDashboard` state lives on `AppView`, not in the enum variant
  ([02 §3](02-state-model.md#3-appview--process-scope)).
- `AgentView` mixes data and view state today; a split is planned
  ([02 §4](02-state-model.md#4-agentview--session-scope)).
- Draw must not mutate business state; see the `scratch` / `cursor` /
  layout-cache exception in [02 §10](02-state-model.md#10-mutation-rules).
- `AppView.models` and `AgentSession.models` move together
  ([02 §6](02-state-model.md#6-modelstate--two-instances-one-rule)).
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
| State model | `docs/architectures/02-state-model.md` |
| Architecture index | `docs/architectures/index.md` |