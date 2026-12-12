---
id: "06ee149c-21fb-4ae7-a78d-7cf66d3e8c33"
number: 27
title: "M3: the update_plan tool and its prompt"
createdAt: "2026-12-12T12:34:11.128518Z"
updatedAt: "2026-12-12T12:36:17.715169Z"
assignees:
- "Claude Code"
categories:
- "m3"
- "planning"
priority: "medium"
order: 10
---

## Overview

The model can write and update a plan, checked against D32 and kept in the history.

## Context

Plan: `docs/plans/m3.md`, section T1. Depends on: —.

Design sections "The plan and the tool" and "File layout" of the plan hold the types, every result text, the tool description and the prompt sentence.

Decisions D29, D30, D32 (`docs/architecture.md` § 6).

What exists already: `Tool`, `Registry`, `Output` (`src/tools/mod.rs`); `ToolSchema::function` (`src/api.rs`); `SYSTEM_PROMPT` (`src/agent.rs`); the registry built in `run()` (`src/main.rs`); `History::trim` (`src/history.rs`); the scripted `FakeModel` (`tests/common/mod.rs`).

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/tools/plan.rs` as in the Design, exported from `src/tools/mod.rs`.
- `src/agent.rs`: the planning sentence in `SYSTEM_PROMPT`.
- `src/main.rs`: `.with(UpdatePlan)` in the registry.
- `README.md`: the tool, and that the model decides when to use it.
- Out of scope: the guard (T2) and the checklist (T3).

## Acceptance Criteria

- [x] Unit tests: each row of the results table; 20 steps and 200 bytes pass, 21 and 201 do
      not; a 200-byte limit counted in bytes with non-ASCII text; all steps done passes.
- [x] `tests/scenarios.rs`: a refused plan returns its error to the model and the run goes on.
- [x] `tests/scenarios.rs`: after trimming, the plan in the assistant message is unchanged.
- [x] `tests/cli.rs`: the request offers `update_plan`; a plan saved with `--session` is in
      the next run's first request, and the file's `version` is still 1.
- [x] The standard gates (`CLAUDE.md`, Commands).

## Implementation notes

- As in the plan; no deviations. The first problem in a plan is the one reported.
- `tests/scenarios.rs` now offers `update_plan` in every scenario.
- `rig.wasm`: 476 354 of 524 288 bytes.