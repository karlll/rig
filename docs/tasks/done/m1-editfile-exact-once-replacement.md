---
id: "d31ae591-c298-44d6-b303-dcaa062401ac"
number: 16
title: "M1: edit_file, exact-once replacement"
createdAt: "2026-12-08T20:30:31.945395Z"
updatedAt: "2026-12-09T19:16:46.193241Z"
assignees:
- "Claude Code"
categories:
- "m1"
- "tools"
priority: "medium"
order: 5
---

## Overview

The `edit_file` tool (D19): replace text that occurs exactly once, previewed and
confirmed, written with `write_atomic` and charged to the shared budget.

## Context

Plan: `docs/plans/m1.md`, section T4. Depends on: #15 (T3).

Design: "Writing". Decisions D19, D21, D23.

What exists already: From T3: `WriteBudget`, `write_atomic`, `WriteFile` in `src/tools/write.rs`. `tests/scenarios.rs` and `FakeModel` (`tests/common/mod.rs`) for scripted runs.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `cargo waos-clippy`, and once T6 is done `scripts/check-waos-size.sh`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/tools/write.rs`: `EditFile`, as in the Design; registered in `src/main.rs` after
  `write_file`; `README.md` updated.
- Out of scope: a replace-all option; line-based edits.

## Acceptance Criteria

- [ ] Unit tests: one match is replaced and the rest of the file is byte-identical; zero
      matches and three matches give their errors and change nothing; an empty `old_text`
      is an error; a file over `max_file` is refused without reading it (a sparse file);
      a result over `max_file` is refused; invalid UTF-8 is refused; the prompt shows the
      old and new text.
- [ ] `tests/scenarios.rs`: a scripted run against the fake model that writes a file, edits
      it, and answers, with a `Confirm` that says yes, in a temporary root; the file's final
      contents are checked.
- [ ] Standard gates.