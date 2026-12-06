---
id: "9f08569a-aa7c-4a0f-9ecf-82e08d2f9e25"
number: 2
title: "M0: chat-completion types and API error classification"
createdAt: "2026-12-05T23:39:37.934053Z"
updatedAt: "2026-12-06T16:09:47.981330Z"
assignees: []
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

- [ ] Unit tests: a `Message::Assistant` with two tool calls serializes to the chat-completions shape (`role`, `tool_calls[].id`, `type: "function"`, `function.arguments` as a string) and parses back.
- [ ] Unit tests: each status in the classification table maps to the stated variant; valet's body `{"error":{"message":"m","type":"t","code":"model_not_allowed"}}` yields `code = Some("model_not_allowed")`; a non-JSON 502 body yields `Transient` with the body's first 200 bytes.
- [ ] Unit test: a response without `usage` parses with `usage: None`; one with unknown extra fields parses.
- [ ] Standard gates and the waos build.