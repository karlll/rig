---
id: "2533bc84-a952-401a-b87c-04114e7f80e9"
number: 28
title: "M3: stop after replies that only update the plan"
createdAt: "2026-12-12T12:34:11.219613Z"
updatedAt: "2026-12-12T12:37:06.429779Z"
assignees:
- "Claude Code"
categories:
- "m3"
- "guards"
priority: "high"
order: 11
---

## Overview

A model that keeps rewording its plan is stopped, since repetition never sees the same call
twice (D31).

## Context

Plan: `docs/plans/m3.md`, section T2. Depends on: #27 (T1).

Design section "The guard" of the plan holds the signatures and the stop text.

Decision D31 (`docs/architecture.md` § 6).

What exists already: `Stall`, `Repetition` (`src/guards.rs`); `StopReason::Stalled { replies }` and `Agent::run`, `run_calls` (`src/agent.rs`); `exit_code` (`src/main.rs`); `UPDATE_PLAN` (`src/tools/plan.rs`, from T1).

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/config.rs`: `Limits::plan_only_limit`, default 5. No flag.
- `src/guards.rs`: `PlanOnly`; `src/agent.rs`: `StallKind`, the new field and text, the
  check after `run_calls`. Update every existing use of `StopReason::Stalled`.
- `README.md`: the `stalled` row of the stop-reason table; `docs/architecture.md` § 3.2.

## Acceptance Criteria

- [x] Unit tests: the 5th reply stops; another tool in the reply resets the count.
- [x] `tests/scenarios.rs`: a model that sends a differently worded plan forever stops after
      5 model calls as `Stalled { replies: 5, kind: PlanOnly }`, every call with its result.
- [x] `tests/scenarios.rs`: 4 plan-only replies and then an answer end in the answer.
- [x] `tests/scenarios.rs`: alternating empty and plan-only replies stop the run.
- [x] `tests/scenarios.rs`: the identical plan 3 times stops as `Repetition`.
- [x] The standard gates.

## Implementation notes

- `StallKind::{Empty, PlanOnly}` in `src/agent.rs`; `PlanOnly` in `src/guards.rs`.
- Alternating plan-only and empty replies stop after 9 model calls (5 plans, 4 empty).
- Repetition wins when both trip on the same reply: `run_calls` returns first.