---
id: "104920da-7292-41d2-9544-7ca118a472ef"
number: 22
title: "M2: a long scripted run stays within the history and memory budgets"
createdAt: "2026-12-10T20:00:21.277008Z"
updatedAt: "2026-12-10T20:00:21.277008Z"
assignees: []
categories:
- "m2"
- "memory"
priority: "high"
order: 11
---

## Overview

The exit criterion as a test: 200 steps of large tool results end in an answer, not
`HistoryLimit`, with peak memory within D24's 8 MiB.

## Context

Plan: `docs/plans/m2.md`, section T2. Depends on: #21 (T1).

Design: "Trimming (D25)". Decisions D25, D24 (peak memory ≤ 8 MiB).

What exists already: `tests/cli.rs` runs the rig binary against `FakeModel` (`rig_in`, `tool_call`, `answer` in `tests/common/mod.rs`); `--stats` prints peak memory; `--max-steps` sets the step limit.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `tests/cli.rs`: a fake model scripted for 200 `read_file` calls, each of a different
  16 KiB file in a temporary directory (different files, so repetition does not trip),
  then an answer; rig run with `--max-steps 201 --stats`.
- Out of scope: real models.

## Acceptance Criteria

- [ ] The run exits 0 with the answer; stderr shows `trimmed` events and a stats line with
      history bytes ≤ `max_history` and peak memory ≤ 8 MiB.
- [ ] The last request the fake model received is ≤ `history_target` + one step's growth.
- [ ] The test runs in under 10 s natively.
- [ ] Standard gates.