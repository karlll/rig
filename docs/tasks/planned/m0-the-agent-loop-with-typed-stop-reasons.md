---
id: "07a6a864-b4d7-4666-8e7d-822f092a6339"
number: 8
title: "M0: the agent loop with typed stop reasons"
createdAt: "2026-12-05T23:39:38.501821Z"
updatedAt: "2026-12-06T16:09:49.155160Z"
assignees: []
categories:
- "m0"
- "loop"
priority: "high"
order: 8
---

## Overview

Put model, memory, tools and guards together into `Agent::run` (architecture § 3, D9), and
prove against the fake model that every way a run can end is reached and reported.

## Context

Plan: `docs/plans/m0.md`, section T8. Depends on: #4 (T4), #5 (T5), #7 (T7).

Design: "The loop", "Tools". `docs/architecture.md` § 3. Decisions D5, D7, D9.

What exists already: From T4: `ModelClient`, `CallCost`, `Config`, `Limits`. From T5: `History`, `Budget`, `Repetition`, `Stall`. From T6/T7: `Registry`, `ShellTool`, `Confirm`. From T3: `FakeModel`.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, and (from T1 on) `cargo waos` followed by `scripts/check-waos-imports.sh` and `cargo waos-clippy`.

## Requirements

- `src/agent.rs`: `Outcome`, `StopReason`, `Event`, `Stats { steps, tokens, elapsed, history_bytes }`,
  `Agent::run` following the eight steps of the Design's "The loop", with a fixed system
  prompt constant `SYSTEM_PROMPT`.
- Several tool calls in one reply run in order; each gets its own `Tool` message with its
  `tool_call_id`, before the next model call.
- Confirmation time from `ShellTool` goes to `Budget::pause`.

## Acceptance Criteria

- [ ] `tests/scenarios.rs`, one test per outcome, against `FakeModel` (tools working in a temp directory, a fake `Confirm`):
  - [ ] `[tool_call(list_dir), tool_call(read_file), answer]` → `Answer`, and the third request's messages hold both tool results with the right `tool_call_id`s.
  - [ ] One reply with two tool calls → both `Tool` messages, in order, before the next request.
  - [ ] `[tool_call(list_dir {"path": "."})]` repeated forever → `Repetition { tool: "list_dir", count: 3 }` after 3 requests.
  - [ ] Tool calls with different arguments forever, `max_steps = 5` → `StepLimit { steps: 5 }` after exactly 5 requests.
  - [ ] `max_tokens = 250` with 100 tokens per reply → `TokenLimit` after 3 requests.
  - [ ] `max_history` small, a `read_file` of a large file → `HistoryLimit`.
  - [ ] `[stalled, stalled]` → `Stalled { replies: 2 }`, and the second request carries the nudge message.
  - [ ] `valet_error(401)` → `Api(Fatal)` after one request.
  - [ ] `max_time = 2 s`, `Hang(10 s)` → `TimeLimit` within 4 s.
  - [ ] A shell call refused by `Confirm`, then `answer` → `Answer`, and the tool message holds the decline text.
- [ ] A test that no scenario makes more requests than its limit allows (`requests().len()` asserted in each).
- [ ] Standard gates and the waos build.