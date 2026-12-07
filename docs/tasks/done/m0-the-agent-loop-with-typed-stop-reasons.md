---
id: "07a6a864-b4d7-4666-8e7d-822f092a6339"
number: 8
title: "M0: the agent loop with typed stop reasons"
createdAt: "2026-12-05T23:39:38.501821Z"
updatedAt: "2026-12-07T19:23:10.231237Z"
assignees:
- "Claude Code"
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

- [x] `tests/scenarios.rs`, one test per outcome, against `FakeModel` (tools working in a temp directory, a fake `Confirm`):
  - [x] `[tool_call(list_dir), tool_call(read_file), answer]` → `Answer`, and the third request's messages hold both tool results with the right `tool_call_id`s.
  - [x] One reply with two tool calls → both `Tool` messages, in order, before the next request.
  - [x] `[tool_call(list_dir {"path": "."})]` repeated forever → `Repetition { tool: "list_dir", count: 3 }` after 3 requests.
  - [x] Tool calls with different arguments forever, `max_steps = 5` → `StepLimit { steps: 5 }` after exactly 5 requests.
  - [x] `max_tokens = 250` with 100 tokens per reply → `TokenLimit` after 3 requests.
  - [x] `max_history` small, a `read_file` of a large file → `HistoryLimit`.
  - [x] `[stalled, stalled]` → `Stalled { replies: 2 }`, and the second request carries the nudge message.
  - [x] `valet_error(401)` → `Api(Fatal)` after one request.
  - [x] `max_time = 2 s`, `Hang(10 s)` → `TimeLimit` within 4 s.
  - [x] A shell call refused by `Confirm`, then `answer` → `Answer`, and the tool message holds the decline text.
- [x] A test that no scenario makes more requests than its limit allows (`requests().len()` asserted in each).
- [x] Standard gates and the waos build.

## Implementation notes

- `src/agent.rs`: `Outcome { Answer, Stopped }`, `Stats { steps, tokens, elapsed, history_bytes }`, `Event::ToolCall { step, name, arguments }` and `Event::ToolResult { step, name, bytes }` (besides `Retry`), `SYSTEM_PROMPT`, `NOT_RUN`, and `Agent { client, tools, limits }` with `run(&mut self, task, on_event) -> (Outcome, Stats)`.
- The loop follows the plan's eight steps. The history is built per run: the system prompt (`SYSTEM_PROMPT` plus `Working directory: <cwd>`), then the task. Each model call's deadline is `now + budget.remaining(now)`. A `Transient` error with no time left → `TimeLimit`; any other error → `Api(e)`.
- After each tool call, `budget.pause(registry.take_paused())`, so time spent on y/n does not count.
- A repetition stops the run after its reply's calls all have a result: the calls after the breach are not run and get `NOT_RUN` (`error: not run, the run was stopped`). A reply whose message is not an assistant message is kept as an empty assistant message, which `Stall` counts.
- `tests/common/mod.rs`: `tool_calls(&[(name, args)])` for a reply with several calls. `tests/client.rs`: the event match now panics on non-`Retry` events, since `Event` has more variants.
- `tests/scenarios.rs` (13 tests, each asserting `requests().len()`): list_dir + read_file + answer (roles, `tool_call_id`s, contents, tools offered, events); two calls in one reply in order; `list_dir "."` forever → `Repetition { list_dir, 3 }` after 3; a breach mid-reply does not run the later call; `max_steps = 5` → `StepLimit { 5 }` after 5; `max_tokens = 250` → `TokenLimit { 300, 250 }` after 3; an 8 KiB `max_history` and a 10 KB file → `HistoryLimit` after 1; two stalls → `Stalled { 2 }` with the nudge in request 2; stall then answer; 401 → `Api(Fatal { 401 })` after 1; `max_time = 2 s` with `Hang(10 s)` → `TimeLimit` in < 4 s; refused shell → `DECLINED` in the tool message, then `Answer`; accepted `echo hello` → its formatted output. Stable over 4 repeated runs.
- Gates: build, test, clippy, fmt, `cargo waos`, import check, `cargo waos-clippy` all pass.