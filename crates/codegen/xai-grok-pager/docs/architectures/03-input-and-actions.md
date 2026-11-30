# 03 — Input and actions

Status: draft for `crates/codegen/xai-grok-pager/docs/architectures/03-input-and-actions.md`.
Derived from codegraph and module docs at `7025243c`.

Companion notes: [01 — TUI overview](01-tui.md) (flow and composition),
[02 — State model](02-state-model.md) (ownership, lifetimes, mutation rules),
[index](index.md) (layer model and document map). This note describes
*keystroke routing and the `InputOutcome` contract*. The reducer that consumes
`Action` is [04 — Dispatch and effects](04-dispatch-and-effects.md). User-facing keys
appear in [tutorial/02-first-prompt.md](../../tutorial/02-first-prompt.md).

## 1. Scope

A crossterm `KeyEvent` enters `event_loop.rs`, is routed through the active
view, and produces an `InputOutcome` (`app/app_view.rs:355`). The outcome is
either a state mutation via an `Action`, an armed double-press pending action,
a visual change, or nothing. The event loop consumes `InputOutcome`; it does
not inspect individual keys.

Reader map:

| Reader | Start here |
|---|---|
| Keybinding author | §4, §5, `actions/defaults.rs` |
| Dispatch/effects writer | §2, then [04](04-dispatch-and-effects.md) |
| Tutorial reader | §5 (why Esc doesn't cancel) |

## 2. Event loop

`event_loop.rs` (`app/event_loop.rs:220`) reads `crossterm::event::read()`,
passes the `KeyEvent` to the active view's `handle_input`, and matches the
resulting `InputOutcome`:

```rust
match outcome {
    InputOutcome::Action(action) => dispatch(action),
    InputOutcome::ActionThenForward(action) => {
        // AppView and AgentView both use this. The forward re-enters
        // handle_input with the same event so the new state can produce
        // a second action in one frame. Effects from both dispatches are
        // batched into one wave (see effects/shared.rs:3922).
    }
    InputOutcome::ActionPair(a, b) => { dispatch(a); dispatch(b); }
    InputOutcome::ArmPending { action, shortcut, label, ttl } => {
        pending_action = Some(PendingAction { action, shortcut, label, expires_at: now + ttl });
    }
    InputOutcome::Changed => request_redraw(),
    InputOutcome::Unchanged => {} // preserves cursor blink
}
```

`ActionThenForward` is the only variant that re-enters the input path. It is
used by the welcome screen (`Create` then `CycleMode` share flags) and by
tests. The effect barrier between the two dispatches is intentional; the
forward pass runs after the first action's effects are queued.

## 3. Bubbling contract

The module comment at `app/agent_view/mod.rs:7-44` defines the three-level
bubbling:

```text
key press
  → overlays / modals / dropdowns / voice / search / selection steal Esc first
  → 1. pane level (exact context match):
      prompt focused:
        prompt.handle_key(key) → Submit / Edited / Ignored
        if Ignored → registry.lookup(key, PromptFocused) → pane-specific actions
        if still unmatched → Tab structural FocusScrollback
      scrollback focused:
        Space/i → FocusPrompt
        registry.lookup(key, ScrollbackFocused) → navigation, view, etc.
  → 2. agent level (if pane returned Unchanged):
      registry.lookup(key, AgentScreen) → CancelTurn (Ctrl+C), ToggleYolo, NextModel
      CancelTurn has runtime guards (Running→cancel, Cancelling→quit on Ctrl+C).
      From the prompt pane, Ctrl+C CancelTurn is a two-step gesture:
      a non-empty prompt skips the AgentScreen promotion so the key
      falls through to the widget's clear path; the next Ctrl+C (now
      on an empty prompt) re-enters this level and runs CancelTurn.
  → 3. Esc policy (try_handle_esc_policy) on Prompt or Scrollback only,
      after overlays/dropdowns/selection returned Changed / stole Esc:
      turn running (every mode) → Changed (never cancels; shows a toast
        naming the registry CancelTurn key, Ctrl+C by default)
      turn cancelling → Changed (swallow)
      idle + non-empty prompt, prompt pane only → ArmPending ClearPrompt (2× within 800ms, hint)
      idle + empty + messages, either pane (Normal composer mode, no
        needs-input overlay pending, no open history search, and not
        within ESC_CANCEL_REWIND_GRACE of a mid-turn Esc) →
        ArmPending RewindShowPicker (2×, silent)
      idle otherwise (scrollback-pane draft / latent mode / pending overlay /
        open history search / mid-turn Esc grace, or empty + no messages) →
        Changed (swallow Esc; not FocusScrollback)
  → 4. return Unchanged → bubbles to app_view for global actions (quit)
```

No Esc-policy branch depends on `[ui].vim_mode` (scrollback nav) or
`[ui].simple_mode` (prompt editor). Tab remains leave-prompt in both modes.

Implementation entry points:

- `AgentView::handle_input` — `app/agent_view/input.rs:234`
- `AppView::handle_input` — `app/app_view.rs:2220`
- `try_handle_esc_policy` — `app/agent_view/input.rs:1470`
- Registry lookup — `actions/defaults.rs`, `dispatch/router.rs`

## 4. `InputOutcome` and `PendingAction`

```rust
// app/app_view.rs:355
pub enum InputOutcome {
    Action(Action),
    ActionThenForward(Action),
    ActionPair(Action, Action),
    ArmPending { action: Action, shortcut: KeyShortcut, label: Option<&'static str>, ttl: Duration },
    Changed,
    Unchanged,
}
```

`PendingAction` (`app/app_view.rs:396`) carries the action, the exact
`KeyShortcut` pressed, an optional `label` for the shortcuts bar
("press again to {label}"), and `expires_at`. Two timeouts:

| Constant | Value | Use |
|---|---|---|
| `PendingAction::TTL` | 1000 ms | General double-press |
| `PendingAction::ESC_DOUBLE_PRESS_TTL` | 800 ms | Idle Esc clear/rewind |

Arm paths:

| Outcome | Source | Label shown |
|---|---|---|
| `ArmPending ClearPrompt` | idle + non-empty prompt, prompt pane | "press again to clear prompt" |
| `ArmPending RewindShowPicker` | idle + empty + messages | none (silent arm) |

## 5. Esc policy rationale

The tutorial states:

> `Esc` does not cancel; it reminds you to use `Ctrl+C`.

The policy enforces this:

- **Running turn** (any mode, any pane) — never cancels. Returns `Changed`
  so the shortcuts bar can show a toast: "press Ctrl+C to cancel".
- **Cancelling turn** — swallows Esc (returns `Changed`).
- **Idle, non-empty prompt** (prompt pane only) — arms `ClearPrompt` with a
  visible label. Second `Esc` within 800 ms clears the prompt.
- **Idle, empty prompt, messages exist** — arms `RewindShowPicker` silently.
  Second `Esc` opens the rewind picker (session history).
- **Idle, otherwise** (scrollback draft, latent mode, overlay pending,
  history search, mid-turn grace, empty + no messages) — swallows Esc.

This is why `Esc Esc` in the tutorial clears the prompt *or* opens the
rewind picker depending on whether the prompt has text. `Ctrl+C` is the
only cancel key; the first `Ctrl+C` on a non-empty prompt clears it (via
widget path), the second fires `CancelTurn` via `AgentScreen`.

## 6. `ActionId` and the registry

`ActionId` (`actions/mod.rs:36`) is a `#[non_exhaustive] enum` with one
variant per user-visible action. The registry in `actions/defaults.rs`
binds `KeyShortcut` → `ActionId` per context:

| Context | Where defined | Typical actions |
|---|---|---|
| `PromptFocused` | `actions/defaults.rs:prompt_focused_defaults` | Submit, FocusScrollback, ClearPrompt |
| `ScrollbackFocused` | `actions/defaults.rs:scrollback_focused_defaults` | FocusPrompt, PageUp/Down, GotoTop/Bottom, Yank |
| `AgentScreen` | `actions/defaults.rs:agent_screen_defaults` | CancelTurn (Ctrl+C), ToggleYolo, NextModel |

`ActivePane` (`views/agent.rs:31`) is `Scrollback`, `Todo`, `Queue`,
`Prompt`, `Tasks`, `Dock`. `active_contexts_for_pane`
(`app/agent_view/mod.rs:198`) maps each pane to its context(s).
`PaneAreas::hit_test` (`views/agent.rs:967`) maps a mouse click to a pane
so clicks follow the same bubbling.

Slash commands are not in this registry; they are parsed by the prompt
widget on `Submit` and dispatched as `Action::Slash` with the command
string. See `slash/registry.rs` and [08 — Extension guide](08-extension-guide.md).

## 7. What this note does not cover

- **Reducer and effects** — synchronous `dispatch` and async `effects`
  live in [04 — Dispatch and effects](04-dispatch-and-effects.md).
  `InputOutcome::Action` is the only bridge.
- **State owners** — `AppView`, `AgentView`, `AgentSession`,
  `ScrollbackState`, `PendingAction` fields, mutation rules are in
  [02 — State model](02-state-model.md).
- **Rendering** — layout, scrollback, overlays are in
  [05 — Rendering pipeline](05-rendering.md).
- **ACP notifications** — inbound messages that mutate state outside
  the input path are in [06 — ACP integration](06-acp-integration.md).

## 8. Source map

| Concern | Path |
|---|---|
| Event loop | `src/app/event_loop.rs` |
| `InputOutcome`, `PendingAction` | `src/app/app_view.rs:355` |
| `ActionId` | `src/actions/mod.rs:36` |
| Registry, defaults | `src/actions/defaults.rs` |
| Bubbling, `handle_input` | `src/app/agent_view/input.rs` |
| Esc policy | `src/app/agent_view/input.rs:1470` |
| Context mapping | `src/app/agent_view/mod.rs:198` |
| Pane enum, hit-test | `src/views/agent.rs:31` |
| Architecture index | `docs/architectures/index.md` |
| State model | `docs/architectures/02-state-model.md` |
| Tutorial (user keys) | `docs/tutorial/02-first-prompt.md` |