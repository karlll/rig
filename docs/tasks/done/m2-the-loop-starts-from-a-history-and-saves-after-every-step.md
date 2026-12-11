---
id: "14c38ace-2a1e-4bae-9ce2-45e9a8ad9243"
number: 24
title: "M2: the loop starts from a history and saves after every step"
createdAt: "2026-12-10T20:00:21.459166Z"
updatedAt: "2026-12-11T18:31:43.489815Z"
assignees:
- "Claude Code"
categories:
- "m2"
- "loop"
priority: "high"
order: 13
---

## Overview

`Agent::run` takes a starting `History` and a save hook, so a session can be continued
and saved after every step (D28).

## Context

Plan: `docs/plans/m2.md`, section T4. Depends on: #21 (T1), #23 (T3).

Design: "The loop with a starting history and a save hook (D28)". Decision D28.

What exists already: `Agent::run(task, on_event)` in `src/agent.rs` builds a fresh `History` with `system_prompt()` and the task; from T1 trimming before the budget check; from T3 `History::from_messages`. Callers: `src/main.rs`, `tests/scenarios.rs`.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/agent.rs`: the new `run` signature; `replace_system`; save after every step and
  before returning; `Event::SaveFailed`.
- `src/history.rs`: `History::replace_system`.
- Update every caller (`src/main.rs` passes an empty history and a no-op save for now;
  the tests).
- Out of scope: the CLI flag.

## Acceptance Criteria

- [x] `tests/scenarios.rs`: a run started from a saved history sends the old messages, the
      new system prompt in place of the old one, and the new task last; a run started
      from a history that ended in a stop with `NOT_RUN` results is accepted by the fake
      model and answers.
- [x] The save hook is called after every step and once at the end (counted), and sees a
      valid conversation each time (every tool call has a result).
- [x] A save hook that always fails: the run still answers, with `SaveFailed` events.
- [x] Limits are per run: a resumed run gets its full `max_steps`.
- [x] Standard gates.

## Implementation notes

- `Agent::run(start, task, on_event, save)`: `start.replace_system(system_prompt())`, then the task is pushed. Each step ends in one place: `end: Option<Outcome>`, then `save`, then break if `end` is set. One more `save` before returning, so a run makes `steps + 1` saves.
- `Event::SaveFailed { error }`; `main.rs` prints it, but nothing can fail before T5 (no-op save).
- `History::replace_system` in `src/history.rs`, with a unit test.
- `tests/scenarios.rs`: `run_from` (start history, failing saves) and `assert_valid` (every tool call answered in order). New tests: `a_resumed_run_sends_the_old_messages_the_new_prompt_and_the_task_last`, `a_history_without_a_system_prompt_gets_one`, `a_run_that_ended_in_a_stop_can_be_continued`, `the_history_is_saved_after_every_step_and_at_the_end`, `a_stop_is_saved_with_every_call_answered`, `a_run_stopped_before_any_call_is_still_saved_once`, `failing_saves_do_not_stop_the_run`, `a_resumed_run_gets_its_full_step_limit`.
- The fake model does not check tool-call pairing; `assert_valid` checks the request it received instead.
- All gates pass; `rig.wasm` 448 625 bytes.