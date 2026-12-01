# Architecture index

Architecture notes for `xai-grok-pager`. These describe the TUI as a system;
user-facing behavior lives in `../user-guide/`, onboarding in `../tutorial/`.

## Layer model

The pager follows a Model–View–Controller split with the controller split into
input routing, a synchronous reducer, and an async effect runner. Data flows one
way: event → action → reducer → state → view.

| Layer | Responsibility | Entry points |
|---|---|---|
| Model | Session, turn, conversation, app state | `app/agent.rs`, `scrollback/state/`, `acp/model_state.rs`, `acp/tracker.rs` |
| View | Render state, no mutation | `app/app_view.rs`, `app/agent_view/render.rs`, `views/`, `xai-grok-pager-render` |
| Controller | Input, transition, async | `app/event_loop.rs`, `app/dispatch/`, `app/effects/`, `app/acp_handler/`, `actions/` |

## Documents

| # | Document | Status | Scope |
|---|---|---|---|
| 01 | [TUI overview](01-tui.md) | done | Process model, UI surfaces, data flow, service integration |
| 02 | [State model](02-state-model.md) | done | Ownership tree, lifetimes, per-struct field maps, mutation rules, persistence, where to add state |
| 03 | [Input and actions](03-input-and-actions.md) | done | Event loop, pane bubbling, `ActionId`, `InputOutcome`, Esc policy |
| 04 | [Dispatch and effects](04-dispatch-and-effects.md) | done | Reducer, `Action`/`Effect`/`TaskResult`, async execution |
| 05 | [Rendering pipeline](05-rendering.md) | done | Layout, scrollback, `SafeBuf`, theme, media overlays |
| 06 | [ACP integration](06-acp-integration.md) | done | `acp/spawn.rs`, tracker, `acp_handler`, ext methods |
| 07 | [Core services](07-core-services.md) | done | Config, auth, sessions, worktrees, memory, MCP, hooks, telemetry |
| 08 | [Extension guide](08-extension-guide.md) | done | Keybindings, views, config keys, notifications, docs |
| 09 | [ChatGPT backend](09-chatgpt-backend.md) | done | ChatGPT login, model discovery, inference against the codex backend |

## Tech debt

Deliberate gaps and deferred mitigations. Ids are independent from the document
numbers above; every entry states its resolution criteria.

| ID | Entry | Severity | Status |
|---|---|---|---|
| TD-01 | [Unknown Responses SSE events are fatal](techdebt/01-responses-stream-unknown-events.md) | high | mitigated |

## Conventions

- One document per layer or concern; keep the number stable.
- Status is `done`, `planned`, or `stale`.
- Every claim cites `path:line`; verify with codegraph before editing.
- Architecture notes stay outside `user-guide/` because `src/docs.rs` embeds
  that directory into the binary.
- Update the table when adding a document.

## Reading order

01 → 02 → 03 → 04 → 05 → 06 → 07 → 08 → 09.

09 is cross-crate: it spans `xai-grok-login`, `xai-grok-shell` and
`xai-grok-sampler`, so read it after 07 (auth) and 08 (extension points).

Tech debt entries are read on demand; TD-01 accompanies 09.
