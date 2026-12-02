# 08 — Extension guide

Status: draft for `crates/codegen/xai-grok-pager/docs/architectures/08-extension-guide.md`.
Derived from codegraph and module docs at `7025243c`.

Companion notes: [01 — TUI](01-tui.md) §9 (the change table),
[03 — Input and actions](03-input-and-actions.md) §6 (keybinding registry),
[06 — ACP integration](06-acp-integration.md) (adding a notification handler),
[index](index.md).

## 1. Scope

How to extend the pager without forking. Each row points at the files that
change.

| Change | Files |
|---|---|
| Keybinding or hint | `actions/defaults.rs`, `ActionId`, `dispatch/router.rs` |
| Slash command | `slash/commands/`, `slash/registry.rs` |
| New view or overlay | `views/`, `ActiveView` or `AppView` overlay state |
| New ACP notification | `acp_handler/session_notification.rs` |
| New config key | `agent/config.rs`, `user-guide/26-config-reference.md` |
| New user doc | `docs/user-guide/`, `src/docs.rs` |
| New architecture note | `docs/architectures/` |

## 2. Keybinding or hint

1. Add a variant to `ActionId` (`actions/mod.rs:36`) if the action is new.
2. Add a default binding in `actions/defaults.rs` under the appropriate
   context (`PromptFocused`, `ScrollbackFocused`, `AgentScreen`).
3. Add a match arm in `dispatch/router.rs` if the action is not already
   handled there.
4. The shortcuts bar shows the key automatically; add a `PendingHint` label
   only for double-press arms.

`ActivePane` (`views/agent.rs:31`) and `active_contexts_for_pane`
(`app/agent_view/mod.rs:198`) control which context is active.

## 3. Slash command

1. Create a file in `slash/commands/` implementing `SlashCommand`.
2. Register it in `slash/registry.rs`.
3. The prompt widget parses `Submit` and dispatches `Action::Slash` with the
   command string. The registry routes to the command’s `execute`.
4. Document in `docs/user-guide/14-slash-commands.md`.

See [03 §6](03-input-and-actions.md#6-actionid-and-the-registry) for why
slash commands are not in the keybinding registry.

## 4. New view or overlay

Surfaces are `ActiveView` variants (`app/app_view.rs:207`): `Welcome`,
`Agent(AgentId)`, `AgentDashboard`. A new top-level surface adds a variant
and a match arm in `AppView::draw_inner` (`app/app_view.rs:4230`).

Overlays live on `AgentView` (`active_modal`, `question_view`,
`elicitation_view`, `block_viewer`, `plan_approval_view`) or on `AppView`
(`dashboard`, `import_claude_modal`). Add a field, a draw call after the base
surface, and input stealing in `handle_input`.

## 5. New ACP notification

1. Add the message variant to the ACP proto if it does not exist.
2. Add a handler module in `app/acp_handler/` (see the module list in
   `app/acp_handler/mod.rs`).
3. Register the handler in `acp_handler/mod.rs`’s routing match.
4. The handler mutates `AgentSession`/`AgentView` and appends `RenderBlock`s
   to the scrollback. It must not read from `AcpUpdateTracker` directly
   ([02 §8](02-state-model.md#8-acpupdatetracker--the-projection-layer)).
5. If the notification requires a client reply, send an ACP ext response that
   re-enters dispatch as an `Action`.

## 6. New config key

1. Add the field to `AppearanceConfig` or the appropriate settings struct in
   `agent/config.rs`.
2. Add a default in `AppearanceConfig::default` or `Settings::default`.
3. Document in `docs/user-guide/26-config-reference.md`.
4. The `ConfigWatcher` picks it up on reload; no code change needed for hot
   reload ([01 §6.4](01-tui.md#64-config-reload)).

## 7. New user doc vs architecture note

- **User doc** — `docs/user-guide/`. Embedded into the binary by `src/docs.rs`.
  Ships to users via the in-app `/docs` command.
- **Architecture note** — `docs/architectures/`. Not embedded. For
  contributors and AI agents reading the codebase.

## 8. Source map

| Concern | Path |
|---|---|
| Keybinding registry | `src/actions/defaults.rs` |
| ActionId | `src/actions/mod.rs:36` |
| Router | `src/app/dispatch/router.rs` |
| Slash commands | `src/slash/commands/`, `src/slash/registry.rs` |
| Views, overlays | `src/views/`, `src/app/agent_view/mod.rs`, `src/app/app_view.rs` |
| ACP handlers | `src/app/acp_handler/` |
| Config | `src/agent/config.rs`, `docs/user-guide/26-config-reference.md` |
| User docs | `docs/user-guide/`, `src/docs.rs` |
| Architecture notes | `docs/architectures/` |
| Architecture index | `docs/architectures/index.md` |