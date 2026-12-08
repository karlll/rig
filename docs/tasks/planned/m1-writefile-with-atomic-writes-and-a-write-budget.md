---
id: "2110f3cf-2594-439a-b31b-4e1ff576ba90"
number: 15
title: "M1: write_file with atomic writes and a write budget"
createdAt: "2026-12-08T20:30:31.831436Z"
updatedAt: "2026-12-08T20:30:43.326187Z"
assignees: []
categories:
- "m1"
- "tools"
priority: "medium"
order: 4
---

## Overview

The `write_file` tool (D19), asking before each write (D21), registered in the CLI so it
can be tried on both targets; plus the shared `WriteBudget` and `write_atomic`.

## Context

Plan: `docs/plans/m1.md`, section T3. Depends on: #13 (T1), #14 (T2).

Design: "Writing", "The terminal prompt". Decisions D19, D20, D21, D23.

What exists already: From T1: `Request::Write`, `CANNOT_ASK_WRITE`, `DECLINED_WRITE`. From T2: `Root`, `Target`. `Limits` in `src/config.rs`; the `Tool` trait (`run`, `take_paused`) and `Registry` in `src/tools/mod.rs`; the registry is built in `src/main.rs` `run()`.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `cargo waos-clippy`, and once T6 is done `scripts/check-waos-size.sh`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/config.rs`: `max_file`, `max_written` in `Limits`.
- `src/tools/write.rs`: `WriteBudget`, `write_atomic`, `WriteFile`, as in the Design.
  `take_paused` reports time spent at the prompt.
- `src/main.rs`: the `Root` from `current_dir()` (an error there is a usage error, exit 2);
  `WriteFile` registered after `list_dir`.
- `README.md`: `write_file` and the working-directory rule in "Running it".
- Out of scope: `--yes` (T5).

## Acceptance Criteria

- [ ] Unit tests: a new file with missing parents; replacing a file keeps its mode
      (`0o755` stays executable); writing through a symlink inside the root changes the
      target and keeps the link; no `.<name>.rig-*` file is left after a success or a
      failed write (a target whose parent is a file); content over `max_file` and a used-up
      budget are refused before the prompt; a decline and `CannotAsk` write nothing; the
      budget is charged only for written bytes.
- [ ] Standard gates.
- [ ] Hand check by Karl, in waos (the open facts): `rig "Write hello to /home/t/a.txt"`
      run from `/home/t` asks with a preview and writes the file; run again, it replaces it
      (this is `rename` over an existing file); `ln -s` in waos's shell either works (then
      a write through a link changes the target) or is unsupported (noted in the Log).