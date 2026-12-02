# 06 — ACP integration

Status: draft for `crates/codegen/xai-grok-pager/docs/architectures/06-acp-integration.md`.
Derived from codegraph and module docs at `7025243c`.

Companion notes: [01 — TUI](01-tui.md) §6.3 (ACP update flow),
[04 — Dispatch and effects](04-dispatch-and-effects.md) (effects ask ACP),
[02 — State model](02-state-model.md) §8 (`AcpUpdateTracker`),
[05 — Rendering pipeline](05-rendering.md) (scrollback is where updates land),
[index](index.md).

## 1. Scope

The pager is an ACP client. It spawns the agent (`acp/spawn.rs`), sends
requests, and handles notifications. Notifications are not keystrokes; they
mutate `AgentSession`/`AgentView` and append `RenderBlock`s to the scrollback.
Client decisions (plan approval, permission answers, elicitation) travel back
as ACP ext responses and re-enter dispatch as actions.

## 2. Transport and spawn

`acp/spawn.rs` launches `xai-grok-shell` (or the configured ACP server) over
stdio. The transport is `xai_acp_lib::AcpClient`. `acp/leader_bridge.rs`
adds a leader/follower mode for multi-window sessions. Message classification
lives in `acp/tracker.rs`; model state mirrors in `acp/model_state.rs`.

## 3. Notification routing

`app/acp_handler/mod.rs` is the entry point. It routes `AcpClientMessage`
by concern into the modules declared there:

| Module | Concern |
|---|---|
| `session_notification.rs` | `SessionUpdate`, `SessionNotification` (turn deltas, tool calls, thinking, session events) |
| `permissions.rs` | Permission requests, auto-recap, MCP scope |
| `interactions.rs` | `AskUserQuestion`, `McpElicit`, `ExitPlanMode` |
| `queue.rs` | Queued prompt adoption, session handoff |
| `mcp.rs` | Server status, init progress, tools changed |
| `settings.rs` | Settings updates from the agent |
| `background.rs` | Background task lifecycle, git head, monitors, scheduled tasks |
| `subagent_activity.rs` | Subagent turn progress |
| `subagent_lifecycle.rs` | Subagent spawn, complete, kill |
| `workflow_ingest.rs` | Workflow events |
| `follow_ups.rs` | Suggestion chips |
| `prompt_origin.rs` | Child-turn clock anchoring |
| `routing.rs` | Model/agent routing updates |

A notification mutates `AgentSession`/`AgentView` and appends `RenderBlock`s
to the scrollback. Client decisions (plan approval, permission answers,
elicitation) travel back as ACP ext responses and re-enter as actions.

## 4. Streaming turns and `AcpUpdateTracker`

Streaming turns go through `AcpUpdateTracker::handle_update`
(`acp/tracker.rs:941`). The tracker owns in-flight tool calls and orphan
updates until `finish_turn` (`:1034`) commits them to the scrollback.
Anything read from the tracker by the view is a bug; it must first become an
entry ([02 §8](02-state-model.md#8-acpupdatetracker--the-projection-layer)).

Key tracker fields:

| Field | Purpose |
|---|---|
| `current_agent_msg` | Running agent message ID |
| `current_thinking` | In-flight thinking block ID |
| `pending_tools` | Tool calls awaiting `ToolCallEnd` |
| `pending_compaction` | Compaction progress |
| `orphan_updates` | Updates that arrived before the turn start was seen |

Replay is fenced by `AgentView.last_applied_event_seq` /
`last_seen_event_seq` ([02 §4](02-state-model.md#4-agentview--session-scope)).

## 5. What does not go through dispatch

ACP notifications are the only path that mutates `AppView`/`AgentView` without
an `Action`. They write scrollback directly. All other mutations (keystrokes,
effect completions, config reload) go through dispatch ([04](04-dispatch-and-effects.md)).

## 6. Source map

| Concern | Path |
|---|---|
| Spawn | `src/acp/spawn.rs` |
| Tracker | `src/acp/tracker.rs:941` (`handle_update`), `:1034` (`finish_turn`) |
| Handler entry | `src/app/acp_handler/mod.rs` |
| Session updates | `src/app/acp_handler/session_notification.rs` |
| Permissions | `src/app/acp_handler/permissions.rs` |
| Interactions | `src/app/acp_handler/interactions.rs` |
| Queue | `src/app/acp_handler/queue.rs` |
| MCP | `src/app/acp_handler/mcp.rs` |
| Background | `src/app/acp_handler/background.rs` |
| Subagents | `src/app/acp_handler/subagent_*.rs` |
| Architecture index | `docs/architectures/index.md` |
| State model (tracker) | `docs/architectures/02-state-model.md` |