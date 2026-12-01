# TD-01 — Unknown Responses SSE events are fatal

| | |
|---|---|
| Status | mitigated — terminal payload risk still open |
| Severity | high — every ChatGPT turn failed |
| Area | `xai-grok-sampler` (SSE decode), `xai-grok-sampling-types` |
| Surfaced by | ChatGPT backend support, see [09](../09-chatgpt-backend.md) |

## Symptom

```
Turn failed in 3.1s: Request failed: serialization error: unknown variant
`response.metadata`, expected one of `response.created`, `response.in_progress`,
`response.completed`, `response.failed`, `response.incomplete`.
```

The turn dies mid-stream even though the answer was already arriving, and the
assistant message is never committed because the terminal event is never
reached.

## Failure chain

1. `deserialize_response_event` (`crates/codegen/xai-grok-sampler/src/client.rs:93`)
   decodes every SSE frame into `rs::ResponseStreamEvent`.
2. `response.metadata` is not a variant of that enum, so serde fails with
   `unknown variant` and the function returns `SamplingError::Serialization`.
3. The Responses stream transform turns any raw error into
   `SamplingEvent::Failed` and returns
   (`crates/codegen/xai-grok-sampler/src/stream/responses.rs:276`).
4. `SamplingError::Serialization` is non-retryable
   (`crates/codegen/xai-grok-sampling-types/src/error.rs:416`), so there is no
   retry and no fallback: the turn is over.
5. The text already streamed is dropped with it — the final response only exists
   once `response.completed` is decoded
   (`crates/codegen/xai-grok-sampler/src/stream/responses.rs:643`).

## Root cause

The enum is closed. `async-openai` (pinned git rev, `Cargo.toml:4`) declares
`#[serde(tag = "type")]` with 48 `response.*` variants and no catch-all, so any
new server-side event type is a decode error. The ChatGPT backend emits
extension events (today `response.metadata`); the bundled enum cannot grow
without a fork change.

This is a **client strictness** issue, not a malformed server payload: the
`response.metadata` frame is valid, and carries only auxiliary data.

## Upstream reference

`openai/codex` `codex-rs/codex-api/src/sse/responses.rs` (main):

- `process_responses_event` lists `response.metadata` among the unhandled
  events and returns `Ok(None)` — an unknown kind is a no-op, not an error.
- `process_sse_with_treatment` logs a parse failure at `debug` and `continue`s.
- The terminal `ResponseCompleted` struct is deliberately loose (`id`, `usage`,
  `end_turn`) so unknown optional fields can never fail a turn.

## Mitigation

Skip frames whose `type` is not a variant of the local enum (`Ok(None)` from the
decoder, `debug!` with the type name). Keep known-but-malformed frames fatal:
swallowing those would degrade into the generic
`No ResponseCompleted or ResponseIncomplete event received`
(`crates/codegen/xai-grok-sampler/src/stream/responses.rs:598`) and could hide
truncated tool arguments.

Landed in `deserialize_response_event`
(`crates/codegen/xai-grok-sampler/src/client.rs:93`); `is_unknown_event_type`
matches the serde `unknown variant` message against the frame's `type`, so only
the tag is skipped and a broken body still errors.

`error` frames stay fatal: `try_parse_stream_error`
(`crates/codegen/xai-grok-sampling-types/src/error.rs:727`) runs before the typed
decode and matches the `{"error": {…}}` envelope regardless of the extra `type`
field.

## Residual risk (open)

`rs::Response` requires `created_at`, `id`, `model`, `object`, `output`,
`status`. A lean `response.completed` payload fails as `missing field`, which the
mitigation does not cover — and `output` cannot be synthesized, because the final
conversation items come from it
(`crates/codegen/xai-grok-sampler/src/stream/responses.rs:643`). Resolution must
pick one:

1. normalize the terminal payload (fill the non-semantic fields, keep `output`
   and `usage` required), or
2. give the sampler its own loose terminal struct, like Codex.

## Deliberately not implemented

`response.metadata` payload consumers, none of which chat needs today:

| Field | Would enable |
|---|---|
| `headers."x-codex-turn-state"` | session affinity / remote compaction |
| `metadata.openai_verification_recommendation` | analytics, UI notice |
| `metadata.openai_chatgpt_moderation_metadata` | moderation UI |
| `safety_buffering` (`retry_model`, `use_cases`) | UI hint, retry-model switch |

If needed, parse them in `xai-grok-sampling-types` next to
`try_parse_stream_error` (side-car), not by extending the forked enum — a new
variant would also force new match arms in `stream/responses.rs`, `client.rs`
and `session_compact.rs`.

## Resolution criteria

Delete this entry when the fork's enum has a catch-all (or the sampler owns a
loose event struct) **and** the terminal-payload decision above is recorded.

## References

- [09 — ChatGPT backend](../09-chatgpt-backend.md) §5, §6.5, §8
- Detection: `sse_chunk` logs the raw payload at `info`; the skip path logs
  `unsupported responses event` at `debug`.