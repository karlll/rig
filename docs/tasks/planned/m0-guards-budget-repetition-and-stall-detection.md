---
id: "d73d0ee6-c547-4f29-a80f-dc06889404d9"
number: 5
title: "M0: guards: budget, repetition and stall detection"
createdAt: "2026-12-05T23:39:38.221806Z"
updatedAt: "2026-12-06T16:09:48.572969Z"
assignees: []
categories:
- "m0"
- "guards"
priority: "high"
order: 5
---

## Overview

The pure logic that decides when a run must stop (D9), unit-tested without any I/O.

## Context

Plan: `docs/plans/m0.md`, section T5. Depends on: #2 (T2).

Design: "The loop" (steps 2, 5, 7), the limits table. Decision D9.

What exists already: From T2: `Message`, `Choice`. `Limits` arrives with T4 (`src/config.rs`); if T4 is not done yet, add `Limits` there as the Design specifies.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, and (from T1 on) `cargo waos` followed by `scripts/check-waos-imports.sh` and `cargo waos-clippy`.

## Requirements

- `src/history.rs`: `History` holding `Vec<Message>` and its serialized size in bytes,
  updated on `push` (size of each message's JSON).
- `src/guards.rs`:
  - `Budget::new(&Limits, start: Instant)`; `record_call(&CallCost)`; `pause(Duration)` (time
    spent waiting for the user); `check(&History, now: Instant) -> Result<(), StopReason>`
    in the order steps, tokens, time, history; `remaining(now) -> Duration`.
  - `Repetition::new(window, limit)`; `observe(name, arguments: &str, result: &str) -> Result<(), StopReason>`;
    the key hashes name, normalized arguments and result with `std::hash::DefaultHasher`.
  - `Stall::new(limit)`; `observe(&Choice) -> StallVerdict { Ok, Nudge, Stop(StopReason) }`.
- `StopReason` lives in `src/agent.rs` (or `guards.rs`, re-exported by `agent`); either is fine.

## Acceptance Criteria

- [ ] Unit tests for each `Budget` limit at, below and above its value; time uses injected `Instant`s, not sleeps; paused time is excluded.
- [ ] Unit tests: the same call and result 3 times within 8 → `Repetition`; the same call with different results → no stop; `{"a":1,"b":2}` and `{"b":2,"a":1}` count as the same arguments; a repeat that falls out of the window is forgotten.
- [ ] Unit tests: empty content without tool calls → `Nudge`, twice in a row → `Stop(Stalled)`; a tool call in between resets the count; `finish_reason: "length"` without tool calls counts as a stall.
- [ ] Standard gates and the waos build.