---
id: "148fc262-50f9-4a67-ba42-328c6ffaf8cf"
number: 3
title: "M0: scripted fake model server for tests"
createdAt: "2026-12-05T23:39:38.037994Z"
updatedAt: "2026-12-06T17:00:27.739426Z"
assignees:
- "Claude Code"
categories:
- "m0"
- "api"
priority: "high"
order: 3
---

## Overview

A test-only HTTP server that answers like valet from a script, so every guard and error
path can be tested deterministically without spending tokens (D10).

## Context

Plan: `docs/plans/m0.md`, section T3. Depends on: #2 (T2).

Design: "The fake model server (tests)". Decision D10.

What exists already: From T2: `src/api.rs` (the chat-completions shapes the helpers produce).

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, and (from T1 on) `cargo waos` followed by `scripts/check-waos-imports.sh` and `cargo waos-clippy`.

## Requirements

- `tests/common/mod.rs`: `FakeModel`, `Scripted`, and the helpers `tool_call`, `answer`,
  `stalled`, `valet_error`, as in the Design.
- Each connection: read the request head and `Content-Length` body, record the body as
  JSON, answer the next script entry, close. After the last entry, repeat the last entry.
- `FakeModel` stops its thread on `Drop`.
- Out of scope: chunked requests, keep-alive, streaming.

## Acceptance Criteria

- [x] `tests/fake_model.rs`: a raw `std::net::TcpStream` POST gets the scripted status and body; `requests()` returns the posted JSON; the last entry repeats.
- [x] `Hang(2 s)` sends nothing for 2 s; `Close` closes without a response.
- [x] Standard gates.
## Implementation notes

- `tests/common/mod.rs` (`#![allow(dead_code)]`: each test crate uses only some helpers), `tests/fake_model.rs`.
- Beyond the Design, for T4's checks of URL and bearer token: `FakeModel::recorded() -> Vec<Recorded>` (method, path, lower-case headers, body) with `Recorded::header(name)`; `FakeModel::addr()` (`127.0.0.1:<port>`) for raw sockets; `Scripted::header(name, value)` to add a response header, e.g. `valet_error(429, "rate_limited").header("retry-after", "1")`.
- One thread per connection, so a `Hang` does not hold up the next request; the script entry is taken at accept time. A body that is not JSON is recorded as a JSON string.
- Bounds: the server reads a request with a 5 s timeout; `Hang` and the accept loop look at the stop flag every 10 ms, so `Drop` returns at once even during a long hang (test: under 1 s with a 60 s hang), and the port then refuses connections.
- `tool_call` ids are `call_1`, `call_2`, … unique per test binary; `args` is sent as a JSON string.
- Tests (6): `replies_follow_the_script_and_the_last_entry_repeats`, `helpers_build_chat_completions_bodies` (parsed with `rig::api::ChatResponse::parse`), `hang_sends_nothing_for_its_duration` (2 s), `close_ends_the_connection_without_a_response`, `a_hang_does_not_hold_up_the_next_connection`, `drop_stops_the_server_promptly`. Run 5 times in a row without a failure.