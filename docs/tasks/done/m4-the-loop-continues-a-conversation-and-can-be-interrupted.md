---
id: "82dc4937-4cf5-4086-a008-2b509df120f4"
number: 33
title: "M4: The loop continues a conversation and can be interrupted"
createdAt: "2026-12-13T13:16:18.371432Z"
updatedAt: "2026-12-13T13:21:03.568271Z"
assignees:
- "Claude Code"
categories:
- "m4"
- "loop"
priority: "medium"
order: 2
---

## Overview

`Agent::run` works on a borrowed history, stops on the flag, and reports the answer as an event.

## Context

Plan: `docs/plans/m4.md`, section T2; "as in Design" means that plan's Design section (The loop), which has the signatures and the behaviour. Depends on: #32 (T1).

Decisions D35–D46 (`docs/architecture.md` § 6). Spike: `docs/spikes/interactive-terminal.md`, with a working program in `docs/spikes/interactive-terminal/src/main.rs`.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/agent.rs`, `src/tools/confirm.rs`, `shell.rs`, `write.rs`: as in Design § The loop.
- `WriteBudget::reset`.
- `src/main.rs`: prints the answer from `Event::Answer`; the output is unchanged.
- `architecture.md` § 3.2: the new stop, and who owns the history.

## Acceptance Criteria

- [x] `tests/scenarios.rs`: two runs on one history; the second request holds both tasks and the
      first answer, one system message, and has its own step count.
- [x] Interrupted in a model call, in the first of two tool calls, and at a question: each ends
      in `StopReason::Interrupted` with no further request, every tool call has a result, and
      the next run on the same history works.
- [x] Interrupted at a question: the command is not run and the file is not written.
- [x] After a guard's stop, the next run on the same history works.
- [x] `tests/cli.rs` passes unchanged.
- [x] The standard gates.

## Implementation Notes

- As in the plan. `Agent` has a field `stop: &Interrupt`, the same flag that the client and the
  shell tool are given.
- `Event::Answer` is sent after the last save, so a save error is still printed before the answer.
- The flag is checked before and after each tool call. An interrupt wins over a repetition found
  by the same call.
- `shell_line` prints nothing for `NOT_RUN`, as for a declined command.
- For T4: `WriteBudget::reset` is there but nothing calls it yet, and `exit_code` gives 3 for
  `Interrupted`, which cannot happen in `rig "task"` before #37.
- `rig.wasm` 481 989 bytes, of 524 288 allowed.