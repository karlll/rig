---
id: "148fc262-50f9-4a67-ba42-328c6ffaf8cf"
number: 3
title: "M0: scripted fake model server for tests"
createdAt: "2026-12-05T23:39:38.037994Z"
updatedAt: "2026-12-06T16:09:48.179471Z"
assignees: []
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

- [ ] `tests/fake_model.rs`: a raw `std::net::TcpStream` POST gets the scripted status and body; `requests()` returns the posted JSON; the last entry repeats.
- [ ] `Hang(2 s)` sends nothing for 2 s; `Close` closes without a response.
- [ ] Standard gates.