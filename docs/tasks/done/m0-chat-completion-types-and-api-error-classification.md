---
id: "9f08569a-aa7c-4a0f-9ecf-82e08d2f9e25"
number: 2
title: "M0: chat-completion types and API error classification"
createdAt: "2026-12-05T23:39:37.934053Z"
updatedAt: "2026-12-06T16:11:42.682810Z"
assignees:
- "Claude Code"
categories:
- "m0"
- "api"
priority: "high"
order: 2
---

## Overview

Define the request, response and message types rig sends and receives, and turn any
non-200 `Reply` into a classified `ApiError` (D12).

## Context

Plan: `docs/plans/m0.md`, section T2. Depends on: #1 (T1).

Design: "API types". Decisions D2, D12; valet's error format in `docs/architecture.md` § 4 and `/Users/karl/Projects/valet-proxy/docs/openapi.json`.

What exists already: From T1: the crate, `src/platform/mod.rs` with `Reply`.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, and (from T1 on) `cargo waos` followed by `scripts/check-waos-imports.sh` and `cargo waos-clippy`.

## Requirements

- `src/api.rs`: `ChatRequest`, `Message`, `ToolCall`, `FunctionCall`, `ToolSchema`,
  `ChatResponse`, `Choice`, `Usage`, `ApiError` as in the Design.
- `ApiError::from_reply(&Reply) -> ApiError` and `ApiError::from_io(&io::Error) -> ApiError`
  with the classification of the Design and architecture § 4: 400, 401, 402, 403, 413 and
  other 4xx → `Fatal`; 429 → `RateLimited` (`retry-after` in seconds parsed; unparseable →
  `None`); 5xx, `TimedOut`, `ConnectionReset`, `ConnectionAborted`, `UnexpectedEof` →
  `Transient`; `ConnectionRefused` → `Unreachable`.
- `ApiError` implements `Display` with one line naming status and valet's `code` when
  present, e.g. `403 model_not_allowed: …`.
- `ChatResponse::parse(&[u8]) -> Result<ChatResponse, ApiError>`: `Malformed` when it does
  not parse or `choices` is empty.

## Acceptance Criteria

- [x] Unit tests: a `Message::Assistant` with two tool calls serializes to the chat-completions shape (`role`, `tool_calls[].id`, `type: "function"`, `function.arguments` as a string) and parses back.
- [x] Unit tests: each status in the classification table maps to the stated variant; valet's body `{"error":{"message":"m","type":"t","code":"model_not_allowed"}}` yields `code = Some("model_not_allowed")`; a non-JSON 502 body yields `Transient` with the body's first 200 bytes.
- [x] Unit test: a response without `usage` parses with `usage: None`; one with unknown extra fields parses.
- [x] Standard gates and the waos build.
## Implementation notes

- `src/api.rs`, registered in `src/lib.rs`. All types derive `Debug`; `Message`, `ToolCall`, `FunctionCall`, `ApiError` also `PartialEq` (for tests and the loop's repetition check).
- `ToolSchema` was not spelled out in the Design: `ToolSchema { kind: "function", function: FunctionSchema { name, description, parameters: serde_json::Value } }`, built with `ToolSchema::function(name, description, parameters)`.
- `ToolCall.kind` defaults to `"function"` when a provider leaves `type` out.
- Gaps the Design left, filled as:
  - `from_io`: `BrokenPipe` is also `Transient` (a dropped connection). Every other kind (DNS, TLS, a bad address, `ureq`'s own errors) is `Unreachable`: retrying does not help, and it keeps the retry paths few.
  - `from_reply` on a status that is neither 4xx, 429 nor 5xx (1xx, 3xx, a non-200 2xx) gives `Fatal`.
  - OpenRouter's pass-through errors carry a numeric `code` that repeats the status; only string codes are kept.
  - Messages and excerpts have whitespace runs collapsed to one space, so `Display` is always one line.
  - `retry-after` is parsed only as whole seconds; an HTTP date gives `None`.
- `TooLarge` is not produced here: the client (T4) returns it for a `Reply` with `truncated`.
- Tests (15 in `api::tests`): `assistant_with_two_tool_calls_round_trips`, `other_messages_serialize_by_role`, `request_carries_model_messages_and_tools`, `tool_schema_has_the_chat_completions_shape`, `response_without_usage_and_with_unknown_fields_parses`, `response_with_usage_and_missing_tool_call_type_parses`, `unparseable_or_empty_response_is_malformed`, `statuses_map_to_their_class`, `valet_error_body_gives_code_and_message`, `openrouter_numeric_code_is_dropped`, `non_json_502_keeps_the_first_200_bytes`, `display_is_one_line`, `retry_after_in_seconds_is_parsed_other_forms_are_not`, `io_errors_map_to_their_class`.