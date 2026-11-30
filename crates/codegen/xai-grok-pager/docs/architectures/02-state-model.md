# 02 — State model

How the pager stores state: who owns what, how long it lives, and which code is
allowed to change it. Codegraph-verified at `main` after `7025243c`.

Companion notes: [01 — TUI architecture](01-tui.md) (flow and composition),
[index](index.md) (layer model and document map). `01` describes how a frame is
assembled; this note describes the state that frame reads. Where a section below
names a surface or flow, it links back to the section of `01` that describes it.

## 1. Ownership hierarchy

Ownership is by value and by map; there is no global singleton. Every lookup
starts at `AppView` and walks down.

```text
AppView                      (process)
├─ active_view: ActiveView
├─ agents: IndexMap<AgentId, AgentView>
│  └─ AgentView             (one per session)
│     ├─ session: AgentSession
│     │  ├─ state: AgentState
│     │  ├─ models: ModelState
│     │  └─ tracker: AcpUpdateTracker
│     ├─ scrollback: ScrollbackState
│     ├─ prompt / todo / tasks / queue panes
│     └─ plan + permission + modal + selection state
├─ models: ModelState        (shared catalog)
├─ dashboard: DashboardState
└─ chrome: status line, appearance, overlays, pending effects
```

`AgentView` holds `AgentSession` by value (`app/agent_view/mod.rs:741`), so an
agent cannot be moved without its view and there is no dangling-session case.
`AppView.agents` is an `IndexMap` (`app/app_view.rs:507`), so insertion order is
the dashboard order and `shift_remove` keeps IDs stable.

The three surfaces that sit on top of this tree are described in
[01 §4.1](01-tui.md#41-surfaces); the one-paragraph version is in
[01 §5](01-tui.md#5-state-model).

## 2. Lifetimes

| Scope | Owner | Contents | Dies with |
|---|---|---|---|
| Process | `AppView` | agents map, shared model catalog, config snapshot, appearance, overlays, auth, dashboard | process exit |
| Session | `AgentView` | session, scrollback, prompt, panes, mode, plan state | `/home`, exit, dashboard delete |
| Turn | `AgentState` | running / cancelling state and started-at | turn end |
| Stream | `AcpUpdateTracker` | in-flight tool calls, thinking buffer, pending commands | turn finish |
| Frame | `ScrollbackState::layout_cache`, `AppView::scratch` | layout and render scratch | next invalidation |

## 3. AppView — process scope

`AppView` (`app/app_view.rs:499`) is documented as "Root view component: owns all
application state". Fields group into clusters; know which one you are touching
before you add a field.

| Cluster | Representative fields | Notes |
|---|---|---|
| Navigation | `active_view` (:502), `auth_return_view` (:506), `dashboard_return` (:1063) | One surface visible at a time |
| Agents | `agents` (:507), `next_agent_id` (:510) | IDs are monotonic, never reused |
| Shared models | `models` (:512) | Catalog + selection shared across agents |
| Input/actions | `registry` (:514), `pending_action` (:534), `dispatch_depth` (:754) | `dispatch_depth` guards re-entrant dispatch |
| Effect buffer | `pending_effects` (:682) | Effects produced during dispatch, drained by the loop |
| Rendering | `scratch` (:529), `cursor` (:532), `appearance` (:545) | The only state `draw` may touch |
| Chrome | `status_line` (:549), `notification_service` (:547), `escape_writer` (:554) | Terminal-adjacent |
| Account | `auth_state` (:931), `trust_state` (:937), `gate` (:1009), `credit_balance` (:613) | Mirrored from the shell |
| Dashboard | `dashboard` (:1061), `dashboard_persisted` (:1067) | The only persisted layout |
| Voice/media | `voice_state` (:1092), `inline_media_cache` (:1138) | Device- and terminal-owned |

The status row that renders `status_line` and reads `models` is described in
[01 §4.5](01-tui.md#45-status-line-and-context-bar).

## 4. AgentView — session scope

`AgentView` (`app/agent_view/mod.rs:740`) is explicitly a view-model: it owns
business state and UI state together (module doc, lines 1–5). The split into
`AgentData` + `AgentViewState` is planned, not done.

| Group | Fields |
|---|---|
| Composition | `session` (:741), `scrollback` (:743), `prompt` (:744), `todo` (:747), `tasks` (:748), `queue` (:749) |
| Queue mirror | `pending_prompts` (on session), `shared_queue` (:752) |
| Focus/input | `active_pane` (:815), `input_mode` (:856), `vim_mode` (:852), `multiline_mode` (:850) |
| Transport seq | `last_applied_event_seq` (:765), `last_seen_event_id` (:771), `acp_synced_generation` (:1323) |
| Turn UX | `turn_start_ms` (:925), `turn_started_at` (:933), `cancel_turn_view` (:1367), `rewind_state` (:1376) |
| Plan | `plan_mode_active` (:1277), `plan_mode_pending` (:1281), `plan_approval_view` (:1345), `kept_plan` (:1347), `plan_comments` (:1355) |
| Permissions | `permission_queue` (:1327), `next_perm_req_id` (:1329), `permission_stashed_prompt` (:1332) |
| Modals | `active_modal` (:876), `question_view` (:1245), `elicitation_view` (:1246), `block_viewer` (:1234) |
| Geometry | `pane_areas` (:967), `hit_*` fields, `last_terminal_size` (:1173) |
| Media | `inline_media_cache` (:1138), `image_viewer` (:1127), `video_viewer` (:1133) |
| Subagents | `subagent_sessions` (:1395), `subagent_views` (:1399), `active_subagent` (:1402) |

Two properties matter more than the field list:

- `session_binding_epoch` (:742) changes when the view is rebound to another
  session; anything cached from the old session must be dropped on mismatch.
- The `last_applied_event_seq` / `last_seen_event_seq` pair (`:765`, `:775`) is
  the replay fence. A load that replays events older than the fence is dropped.

The regions that render these fields, and the pane/focus model that reads
`active_pane`, are described in
[01 §4.2](01-tui.md#42-screen-regions) and
[01 §4.3](01-tui.md#43-panes-and-focus).

## 5. AgentSession and AgentState

`AgentSession` (`app/agent.rs:672`) is the business half: ACP handle
(`acp_tx` :674), `session_id` (:675), `models` (:676), `state` (:677), queue,
permission mode, prompt history, tracker, and in-flight prompt bookkeeping.

Mutate it only through the facade methods documented at `app/agent.rs:670`:
`handle_update` (:848), `start_turn` (:860), `finish_turn` (:872),
`cancel_turn` (:892), `start_command` (:931), `finish_command` (:938).

`AgentState` (`app/agent.rs:573`) enforces mutual exclusivity: `Idle`,
`TurnRunning`, `TurnCancelling`, `CommandRunning { command, started_at }`,
`CommandCancelling { command }`. Predicates (`is_idle`, `is_turn_running`,
`is_compact_running`) are the supported way to branch; do not pattern-match on
the whole enum at call sites.

The queue drains only from `Idle`, which is why every transition out of `Idle`
must be paired with a `finish_*` call.

## 6. ModelState — two instances, one rule

`ModelState` (`acp/model_state.rs:55`) holds `available`, `current`,
`reasoning_effort`, context-window selection, and `model_changed_during_switch`.

There are two instances:

- `AppView.models` — the shared catalog and the selection used by the welcome
  screen and dashboard.
- `AgentSession.models` — the selection and effort applied to that session.

A model switch updates both in the same handler
(`app/dispatch/settings/setters.rs:1704` and `:1710`). Update one without the
other and the footer disagrees with the session.

Read through the accessors (`current_model_name`, `footer_label`,
`resolve_by_name_or_id`, `next_model`), not the raw fields: `served_model_name`
and `model_changed_during_switch` exist to reconcile a late ACP notification
with a switch already in flight.

The model notice row and the footer that read `footer_label` are described in
[01 §4.2](01-tui.md#42-screen-regions) and
[01 §4.5](01-tui.md#45-status-line-and-context-bar).

## 7. ScrollbackState — conversation plus viewport

`ScrollbackState` (`scrollback/state/mod.rs:53`) is one object for entries,
scroll, selection, and turn navigation, by design (module doc, lines 1–3).

| Concern | Fields |
|---|---|
| Content | `entries` (:57), `next_id` (:60), `turns` (:149), `current_turn` (:152) |
| Viewport | `scroll_offset` (:94), `total_height` (:99), `viewport_height` (:103), `follow_mode` (:106) |
| Pinning | `pin_reserve_*` (:119–:137) |
| Selection | `selected` (:141), `selection_box` (:145) |
| Layout cache | `layout_cache` (:162), `last_width` (:159), `dirty_heights` (:73) |
| Invalidation | `generation` (:206), `content_generation` (:211), `layout_rebuilds` (:215) |

Rules that follow from those fields:

- Content mutation bumps `content_generation`; anything that changes geometry
  (appearance, grouping, width) bumps `generation` instead.
- `last_width` is the cache key. A width change invalidates heights once, not
  per entry.
- `follow_mode` is sticky-to-bottom. Reading `scroll_offset` during a frame
  without respecting `follow_mode` produces a jump when new output arrives.
- `begin_batch` / `end_batch` (:511, :517) coalesce a burst of pushes; skipping
  them turns an N-chunk turn into N layout passes.

The scrollback region that renders these entries, and the draw pipeline that
consumes the layout cache, are described in
[01 §4.2](01-tui.md#42-screen-regions) and
[01 §7](01-tui.md#7-rendering-pipeline).

## 8. AcpUpdateTracker — the projection layer

`AcpUpdateTracker` (`acp/tracker.rs:360`) is the only state that translates ACP
notifications into scrollback entries. It is per session, created in
`AgentSession`, and reset per turn by `finish_turn` (:1034).

It holds in-flight data that has no entry yet: `current_agent_msg` (:363),
`pending_tools` (:369), `orphan_updates` (:372), `blocking_waits` (:389),
`pending_acp_commands` (:430). Entry points are `handle_update` (:941) and the
chunk/tool/user handlers it dispatches to.

Because it is projection state, it must never be read by the view. If a widget
needs tracker data, the tracker should have already turned it into an entry.

The ACP flow that feeds it is described in
[01 §6.3](01-tui.md#63-acp-update).

## 9. Persistence

| State | Persisted by | Location |
|---|---|---|
| Conversation, turns, tool calls | shell session store | read back through `session/load` replay |
| Prompt history | shell (`x.ai/prompt_history`) | refetched per session |
| Dashboard layout | pager | `dashboard_persisted` (`app/app_view.rs:1067`, written in `app/dispatch/dashboard.rs:2322`) |
| Config | shell | `config.toml` / `pager.toml`, reloaded by `ConfigWatcher` |

No pager UI state survives a restart except the dashboard layout. That is
deliberate: the pager is a client, and the shell is the source of truth.

The services that own each of these are listed in
[01 §8](01-tui.md#8-integration-with-core-services).

## 10. Mutation rules

| Writer | May write | Never writes |
|---|---|---|
| `dispatch` | any `AppView` field | terminal, filesystem, network |
| `AgentSession` facade | `AgentState`, queue, tracker | scrollback entries |
| `AcpUpdateTracker` | scrollback entries via `ScrollbackState` push API | `AppView` |
| `acp_handler` | session + view fields for one notification | effects (it returns actions) |
| `draw` | `scratch`, `cursor`, layout cache | business state |
| `effects` | nothing directly | `AppView` (returns `TaskResult`) |

`dispatch_depth` (`app/app_view.rs:754`) exists because dispatch can re-enter
itself through a synchronous handler. Any new re-entrant path must use it rather
than assume single entry.

The `Action → Effect → TaskResult` barrier that these rules enforce is described
in [01 §6.2](01-tui.md#62-action--effect--taskresult).

## 11. Invariants and gotchas

- `AgentState` is mutually exclusive; one transition in, one transition out.
- Only `Idle` drains `pending_prompts`.
- `AppView.models` and `AgentSession.models` move together.
- `AgentView` is rebound by `session_binding_epoch`; stale caches must be dropped.
- Event replay is fenced by `last_applied_event_seq` / `last_seen_event_seq`.
- Scrollback geometry changes bump `generation`, content changes bump
  `content_generation`; mixing them causes either stale layout or full rebuilds.
- `follow_mode` must be honored when adjusting `scroll_offset`.
- The tracker is projection state; the view never reads it.
- `draw` may touch `scratch` and `cursor` only.

## 12. Where to add new state

| New state | Owner | Why |
|---|---|---|
| Applies to every session | `AppView` | One reader, one writer |
| One session's UI | `AgentView` | Dies with the session |
| Turn or command lifecycle | `AgentState` | Enforces exclusivity |
| Transient ACP data | `AcpUpdateTracker` | Reset per turn |
| Anything rendered in scrollback | `ScrollbackState` entry | Survives scrolling, batched layout |
| Survives restart | shell, exposed via ACP | Pager stays stateless |

## 13. Source map

| Concern | Path |
|---|---|
| Root view | `src/app/app_view.rs` |
| Agent view | `src/app/agent_view/mod.rs` |
| Session state | `src/app/agent.rs` |
| Model state | `src/acp/model_state.rs` |
| Scrollback state | `src/scrollback/state/mod.rs` |
| ACP projection | `src/acp/tracker.rs` |
| Dispatch writers | `src/app/dispatch/` |

See also [01 §11](01-tui.md#11-source-map) for the flow-oriented map and
[index](index.md) for the full document set.