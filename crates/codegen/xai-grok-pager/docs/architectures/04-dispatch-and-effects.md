# 04 — Dispatch and effects

Status: draft for `crates/codegen/xai-grok-pager/docs/architectures/04-dispatch-and-effects.md`.
Derived from codegraph and module docs at `7025243c`.

Companion notes: [01 — TUI](01-tui.md) §6.2 (the sequence diagram),
[03 — Input and actions](03-input-and-actions.md) (how a key becomes an
`Action`), [02 — State model](02-state-model.md) (who owns the fields dispatch
writes), [index](index.md). User-visible queue and cancel behavior is
[tutorial/02-first-prompt.md](../../tutorial/02-first-prompt.md).

## 1. Scope

`dispatch` turns an `Action` into a synchronous state change and a `Vec<Effect>`.
The event loop runs those effects as tasks. A finished task re-enters dispatch
as `TaskResult`. This note stops at that loop. Key lookup is [03](03-input-and-actions.md);
ACP notification routing is planned as `06`.

## 2. The three types

| Type | Defined | Role |
|---|---|---|
| `Action` | `app/actions.rs:55` | Input to the reducer. Produced by `handle_input` and by `Action::TaskComplete`. |
| `Effect` | `app/actions.rs:1410` | Description of async work. Not executed inside dispatch. |
| `TaskResult` | `app/actions.rs:2386` | What a finished task reports. Fed back through dispatch. |

`pub(crate) fn dispatch(action: Action, app: &mut AppView) -> Vec<Effect>` lives
in `app/dispatch/router.rs:156`.

Module contract (`app/dispatch/mod.rs:1-8`): no terminal, network, or
filesystem; mutations are synchronous; async work is an `Effect` value. That is
why dispatch tests do not need tokio.

The runner (`app/effects/mod.rs:1-3`) takes those values, spawns them on a
`JoinSet`, and the event loop turns completions into `TaskResult`.

## 3. One wave

```mermaid
sequenceDiagram
  participant EL as event_loop
  participant D as dispatch
  participant E as effects
  participant T as Task
  EL->>D: Action
  D->>D: mutate AppView
  D-->>EL: Vec of Effect
  EL->>E: spawn
  E->>T: JoinSet
  T-->>EL: TaskResult
  EL->>D: Action::TaskComplete
```

Same picture as [01 §6.2](01-tui.md#62-action--effect--taskresult). Effects
emitted while dispatch is already on the stack go into
`AppView.pending_effects` (`app/app_view.rs:682`) and drain after the call
returns. `dispatch_depth` (`app/app_view.rs:754`) refuses re-entrant dispatch.
Writer rules: [02 §10](02-state-model.md#10-mutation-rules).

`InputOutcome::ActionThenForward` and `ActionPair` ([03 §2](03-input-and-actions.md#2-event-loop))
are two dispatches in one frame. The loop decides whether their effect lists
share one wave.

## 4. What a user key becomes

| Tutorial gesture | Action path | Effect shape |
|---|---|---|
| `Enter` on a draft while idle | submit prompt | ACP prompt request |
| `Enter` while a turn runs | enqueue | no prompt until the turn ends, or an interrupt if the empty-prompt stop path runs |
| `Ctrl+C` | `CancelTurn` after the draft-clear step in [03 §3](03-input-and-actions.md#3-bubbling-contract) | cancel request to the agent |
| `Ctrl+Q` twice | `Quit` / `QuitConfirmed` | shutdown tasks, then exit |

The pager does not run the model. An effect asks the ACP client; scrollback
updates arrive later as notifications ([01 §6.3](01-tui.md#63-acp-update)).

## 5. Module split

`app/dispatch/` groups reducers by concern: `router`, `prompt`, `queue`,
`turn`, `session`, `auth`, `permissions`, `rewind`, `task_result`, `voice`,
and the rest listed in `dispatch/mod.rs`. `app/effects/` is the matching async
side (`helpers`, `session_list`). A new action adds a variant on `Action`, a
match arm in the router, and an `Effect` only when the work cannot finish
inside the reducer.

## 6. Invariants

- Dispatch never performs IO.
- Effects do not write `AppView`; they return `TaskResult`.
- The event loop is the only task spawner for this path.
- A `TaskResult` is an `Action`, so the same reducer owns both the keystroke
  and the completion.

## 7. Source map

| Concern | Path |
|---|---|
| `Action`, `Effect`, `TaskResult` | `src/app/actions.rs` |
| Reducer | `src/app/dispatch/router.rs:156` |
| Effect runner | `src/app/effects/mod.rs` |
| Pending effects | `src/app/app_view.rs:682` |
| Input bridge | `docs/architectures/03-input-and-actions.md` |
| Sequence diagram | `docs/architectures/01-tui.md` |
