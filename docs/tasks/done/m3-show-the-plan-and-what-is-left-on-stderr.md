---
id: "56692c92-a0df-4a96-aae8-02ec4493fc74"
number: 29
title: "M3: show the plan and what is left on stderr"
createdAt: "2026-12-12T12:34:11.308510Z"
updatedAt: "2026-12-12T12:37:31.219462Z"
assignees:
- "Claude Code"
categories:
- "m3"
- "cli"
priority: "medium"
order: 12
---

## Overview

The user sees each plan update as a checklist, and the open steps when a run ends (D33, D34).

## Context

Plan: `docs/plans/m3.md`, section T3. Depends on: #27 (T1).

Design section "What the user sees" of the plan holds the exact output.

Decisions D33, D34 (`docs/architecture.md` § 6).

What exists already: `print_event`, `show_arguments`, `clean` and the end of `run()` (`src/main.rs`); `Plan::parse` (`src/tools/plan.rs`, from T1). Related: #20 (control characters in other tool-call lines).

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/main.rs`: the checklist and the closing lines as in the Design.
- `README.md`: both, with the example.
- Out of scope: control characters in other tool-call lines (the board's standalone card).

## Acceptance Criteria

- [x] Unit tests for the checklist and closing lines, including a control character and a
      newline in a step.
- [x] `tests/cli.rs`: a run answering with open steps prints them on stderr, only the answer
      on stdout, and exits 0.
- [x] `tests/cli.rs`: a run stopped by `--max-steps` prints `stopped:`, then the open steps,
      and exits 3.
- [x] `tests/cli.rs`: a finished plan prints no closing lines; an invalid plan prints the
      ordinary tool-call line.
- [x] The standard gates.

## Implementation notes

- `parse_plan`, `plan_lines`, `plan_left` in `src/main.rs`; `Event` is unchanged.
- A refused plan prints the ordinary tool-call line (JSON, cut as before) and does not replace the last valid plan.
- `rig.wasm`: 478 957 of 524 288 bytes.