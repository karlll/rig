---
id: "832f5185-d33d-4cb3-ba60-e897f86fdb16"
number: 21
title: "M2: trim old tool results to keep the history near its target"
createdAt: "2026-12-10T20:00:21.184507Z"
updatedAt: "2026-12-10T20:00:21.184507Z"
assignees: []
categories:
- "m2"
- "memory"
priority: "high"
order: 10
---

## Overview

Before each model call, when the history is over `history_target`, replace the oldest tool
results with a stub so long runs do not reach `HistoryLimit` (D25).

## Context

Plan: `docs/plans/m2.md`, section T1. Depends on: none.

Design: "Limits", "Trimming (D25)". Decision D25.

What exists already: `History` in `src/history.rs` (messages and their serialized size, `json_len`); `Limits` in `src/config.rs` (`max_history` 512 KiB); `Agent::run` in `src/agent.rs` checks `Budget::check` (`src/guards.rs`) before each model call; `Event` and `Stats` in `src/agent.rs`; `stats_line` and the event printer in `src/main.rs`; `tests/scenarios.rs` runs scripted runs against `FakeModel` (`tests/common/mod.rs`).

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/config.rs`: `Limits::history_target` (256 KiB) and `Limits::keep_results` (6).
- `src/history.rs`: `TRIMMED_PREFIX`, the stub, `Trim`, `History::trim` as in the Design.
- `src/agent.rs`: trim before the budget check; `Event::Trimmed`; `Stats::trimmed`; the
  sentence added to `SYSTEM_PROMPT`.
- `src/main.rs`: print `Event::Trimmed`; `trimmed` in the stats line.
- Out of scope: sessions; flags for the new limits.

## Acceptance Criteria

- [ ] Unit tests in `src/history.rs`: trims oldest first and stops at the target; never
      trims the last `keep` tool results, system, user or assistant messages; never trims
      a stub again; `bytes()` equals the recounted sum after trimming; returns `None` when
      nothing can be trimmed.
- [ ] `tests/scenarios.rs`: a scripted run whose tool results pass the target sends a
      later request in which the oldest result is the stub and the newest are whole.
- [ ] A test that `history_target < max_history` for the defaults.
- [ ] Standard gates (`CLAUDE.md`, Commands).