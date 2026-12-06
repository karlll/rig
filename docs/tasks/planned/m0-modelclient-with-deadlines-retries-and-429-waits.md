---
id: "d202191d-5950-4905-bbd8-057604a2caaf"
number: 4
title: "M0: ModelClient with deadlines, retries and 429 waits"
createdAt: "2026-12-05T23:39:38.129661Z"
updatedAt: "2026-12-06T16:09:48.374193Z"
assignees: []
categories:
- "m0"
- "api"
priority: "high"
order: 4
---

## Overview

One model call as the loop sees it: build the request, send it within the time left,
classify the result, and retry or wait only as D12 allows.

## Context

Plan: `docs/plans/m0.md`, section T4. Depends on: #2 (T2), #3 (T3).

Design: "Configuration and the command line" (the limits table), "API types". Decisions D12, D13.

What exists already: From T1: `Platform::post`, `HttpLimits`, `Reply`. From T2: `ApiError`, `ChatResponse`. From T3: `tests/common/mod.rs` (`FakeModel`).

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, and (from T1 on) `cargo waos` followed by `scripts/check-waos-imports.sh` and `cargo waos-clippy`.

## Requirements

- `src/config.rs`: `Config { base_url, api_key, model }` and `Limits` with the defaults of
  the Design (no `from_env` yet; that is T9).
- `src/client.rs`: `ModelClient::new(&dyn Platform, &Config, &Limits)`;
  `ModelClient::call(&self, messages, tools, deadline: Instant, on_event) -> Result<(ChatResponse, CallCost), ApiError>`.
  - URL `<base_url>/chat/completions`; headers `Authorization: Bearer <api_key>`,
    `Content-Type: application/json`; body `ChatRequest`.
  - Each attempt's timeout: `min(call_timeout, deadline - now)`; no attempt starts after
    the deadline.
  - `Transient`: up to `max_retries` retries, waiting 1 s then 4 s, each wait reported as
    `Event::Retry` and cut short by the deadline.
  - `RateLimited`: up to `max_rate_waits` waits of `retry-after` (else 5 s), never past
    the deadline.
  - `Fatal`, `Unreachable`, `Malformed`, `TooLarge` (a `Reply` with `truncated`): returned at once.
  - `CallCost { tokens, request_bytes, response_bytes }`: `usage.total_tokens`, or
    `(request_bytes + response_bytes) / 4` when `usage` is missing.
- The API key never appears in an error, an event or `Debug` output.

## Acceptance Criteria

- [ ] `tests/client.rs` against `FakeModel`: the request carries the bearer token, the model and the tools; `[valet_error(502), valet_error(502), answer]` succeeds with two `Retry` events; three 502s return `Transient`.
- [ ] `[valet_error(429) with retry-after: 1, answer]` succeeds after ≥ 1 s; four 429s return `RateLimited`.
- [ ] `valet_error(403, "model_not_allowed")` returns `Fatal` with that code after exactly one request.
- [ ] `Hang(10 s)` with a deadline 1 s away returns `Transient` (timed out) in under 3 s total, with no retry started after the deadline.
- [ ] A port with no listener returns `Unreachable` and is not retried.
- [ ] A response without `usage` gives `tokens = (request_bytes + response_bytes) / 4`.
- [ ] A test asserts the API key's text is absent from the `Display` and `Debug` output of every error above.
- [ ] Standard gates and the waos build.