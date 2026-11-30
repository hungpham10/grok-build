# 05 — Rendering pipeline

Status: draft for `crates/codegen/xai-grok-pager/docs/architectures/05-rendering.md`.
Derived from codegraph and module docs at `7025243c`.

Companion notes: [01 — TUI](01-tui.md) §7 (the five-step summary),
[02 — State model](02-state-model.md) §10 (what draw may touch),
[04 — Dispatch and effects](04-dispatch-and-effects.md) (render is not an effect),
[06 — ACP integration](06-acp-integration.md) (scrollback is where updates land),
[index](index.md).

## 1. Scope

Render turns state into a frame. It is read-only with respect to business
state; the exceptions are `AppView.scratch` (`app/app_view.rs:529`),
`AppView.cursor` (`:532`), and the scrollback layout cache
(`scrollback/state/mod.rs:162`). Geometry changes must bump
`ScrollbackState::generation`; content changes bump `content_generation`, or
the cache serves stale layout ([02 §10](02-state-model.md#10-mutation-rules)).

## 2. Entry points

| Call site | What it draws |
|---|---|
| `AppView::draw` (`app/app_view.rs:4225`) | Top-level dispatch: welcome, agent surface, dashboard overlay, minimal mode |
| `AgentView::draw` (`app/agent_view/render.rs:562`) | Agent layout panes, overlays, scrollback blocks, inline media, prompt |

`AppView::draw_inner` selects the surface, computes per-frame params (voice,
status line, banners, mouse position), then calls `crate::render::draw::draw_frame`
which in turn invokes `AgentView::draw` for the agent surface.

## 3. Layout computation

`AgentViewLayout::compute` (`views/agent.rs:178`) produces `AgentViewLayout`
from `AgentViewLayoutParams`. Regions stack top to bottom; short terminals
force `cta_height` and `follow_ups_height` to zero so prompt and scrollback
are never starved. See [01 §4.2](01-tui.md#42-screen-regions) for the region
table and `pane_areas` hit-test map used by input.

## 4. Scrollback render

`scrollback::render` walks `ScrollbackState.entries` with a `ScratchBuffer`
(`scrollback/state/mod.rs:53`). Each entry’s `BlockContent` is rendered by
its wrapper in `wrappers/`. A block can hold text, code, tool call, tool
result, or media. Selection overlays (`render_active_selection_overlay`,
`render_persistent_selection_overlay`, `render_block_drag_overlay`) are drawn
after the base pass.

Layout cache lives in `ScrollbackState`. `generation` is incremented on
geometry change (resize, pane split). `content_generation` on entry insert,
edit, or remove. The render path reads the cache if both match; otherwise it
recomputes and stores.

## 5. `SafeBuf` and terminal flush

`pager-render` wraps ratatui’s `Buffer` with the `SafeBuf` trait
(`xai-grok-pager-render/src/render/safe_buf.rs:30`). `draw.rs` owns cursor
state and escape writing; `draw_frame` flushes at the end of the frame.
`AppView::draw` calls `xai_grok_telemetry::startup::record_first_draw()` and
runs deferred memory release.

## 6. Theming, syntax, media

- Theme: `Theme::current()` reads process-global `AppearanceConfig`.
- Syntax: `xai-ratatui-textarea`/`xai-ratatui-inline` for code blocks.
- Glyph fallback: `pager-render` substitutes missing glyphs.
- Inline media: images, video, OSC-8 links, diagrams — drawn as overlays after
  the base buffer. Hit areas for clicks are collected into
  `InlineMediaHitAreas` (`app/agent_view/mod.rs:66`).

## 7. Invariants

- Draw does not write business state.
- Exceptions: `scratch`, `cursor`, scrollback layout cache.
- No async in the render path; `draw` runs on the event loop thread.
- `AppView::draw` is the only place that touches the terminal
  ([01 §10](01-tui.md#10-invariants-and-gotchas)).

## 8. Source map

| Concern | Path |
|---|---|
| Top-level draw | `src/app/app_view.rs:4225` |
| Agent draw | `src/app/agent_view/render.rs:562` |
| Layout | `src/views/agent.rs:178` |
| Scrollback render | `src/scrollback/render/` |
| ScratchBuffer / cache | `src/scrollback/state/mod.rs` |
| SafeBuf | `xai-grok-pager-render/src/render/safe_buf.rs:30` |
| draw_frame / flush | `src/render/draw.rs` |
| Theme | `src/theme.rs` |
| Media overlays | `src/inline_media_ffmpeg.rs`, `xai-grok-pager-render/src/render/image_overlay.rs` |
| Architecture index | `docs/architectures/index.md` |
| State model | `docs/architectures/02-state-model.md` |