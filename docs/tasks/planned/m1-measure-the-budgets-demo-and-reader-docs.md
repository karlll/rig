---
id: "41afbea7-463f-4235-9500-4c6c18544a61"
number: 19
title: "M1: measure the budgets, demo and reader docs"
createdAt: "2026-12-08T20:30:32.282817Z"
updatedAt: "2026-12-08T20:30:43.747463Z"
assignees: []
categories:
- "m1"
- "docs"
priority: "medium"
order: 8
---

## Overview

Measure peak memory against D24 on both targets with the benchmark run, prepare the exit
demo, and bring the reader docs up to M1.

## Context

Plan: `docs/plans/m1.md`, section T7. Depends on: #16 (T4), #17 (T5), #18 (T6).

Decision D24; the exit criteria and Test plan of `docs/plans/m1.md`. M0's measurements in `docs/plans/m0.md` Log (2026-12-07, 2026-12-08).

What exists already: `--stats` prints peak memory per target (`platform::peak_memory()`). Running rig in waos is Karl's (README "In waos").

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `cargo waos-clippy`, and once T6 is done `scripts/check-waos-size.sh`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- The benchmark (D24), in a scratch directory holding a copy of this repository's `src/`
  and a 512 KiB `big.txt` with one line `MARKER one`: `rig --yes=write --stats "List the
  directory, read four of the source files, write a one-line summary to notes.md, then in
  big.txt replace MARKER one with MARKER two."` Release build, the default model, two runs
  per target; the setup commands go in the Log.
- Reader docs: `README.md` status line; `architecture.md` *(planned)* markers removed and
  the Covers line moved to M1; `PLAN.md` M1 marked done at the exit check.

## Acceptance Criteria

- [ ] macOS: peak memory ≤ 8 MiB in both runs, recorded in the Log with tokens and steps.
- [ ] waos, by Karl: the same, ≤ 8 MiB.
- [ ] `cargo test -- --ignored real_model` passes.
- [ ] Standard gates.