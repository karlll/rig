---
id: "7c35c342-7d74-4422-83c8-71c19bf5004b"
number: 10
title: "M0: measure budgets and document running rig"
createdAt: "2026-12-05T23:39:38.687990Z"
updatedAt: "2026-12-07T19:17:44.026305Z"
assignees: []
categories:
- "m0"
- "docs"
priority: "medium"
order: 10
---

## Overview

Run rig for real on both targets, record peak memory and binary size so the budgets can
be set (D18), and write the reader documentation for M0.

## Context

Plan: `docs/plans/m0.md`, section T10. Depends on: #9 (T9).

Design: "Output and exit codes" (`--stats`). Decision D18. Exit criteria: `docs/plans/m0.md` § Exit criteria.

What exists already: rig is complete for M0; this task measures it and documents it.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, and (from T1 on) `cargo waos` followed by `scripts/check-waos-imports.sh` and `cargo waos-clippy`.

## Requirements

- `tests/real_model.rs`: one `#[ignore]` test that runs a small task through real valet
  (reads `RIG_API_KEY` from the environment; skipped with a message when absent).
- Measure on macOS (`--stats`, and `/usr/bin/time -l` for comparison) and in waos
  (`--stats`) for: a one-step answer, and a run with five tool calls. Record the numbers
  and the release `.wasm` size in this plan's Log.
- `README.md`: what rig is, building for both targets, configuration, running it on
  macOS and in waos (upload, install in `/home/.local/bin`, `export` the variables, the
  Loopback network permission), the exit codes, the stop reasons.
- `docs/architecture.md`: remove *(planned)* from what M0 built; *Covers: M0*; § 5 updated
  to the real layout.
- `CLAUDE.md`: commands section no longer marked planned.

## Acceptance Criteria

- [ ] `cargo test -- --ignored real_model` passes against valet with a token allowing `deepseek/deepseek-v4.1-flash-1017` (run by Karl or with his token in the environment).
- [ ] The Log holds peak memory for both runs on both targets, and the `.wasm` size.
- [ ] Hand check by Karl in waos (script written in the session): the import check passes, `rig` answers a task, a shell command is asked for and refused, and `rig --max-steps 2` on a longer task stops with exit 3.
- [ ] Hand check by Karl in waos, part 2 of `docs/spikes/hush-in-waos.md` (moved from T7): with the default 30 s shell timeout, a task that makes rig run `sleep 60 & x=$(sleep 60); echo done` gets `killed after 30 s` after about 30 s, and one that runs `sleep 60 &` gets its result at once; `ls /proc` lists no process left from either. The result and verdict go into the spike.
- [ ] README, architecture and CLAUDE.md updated as required.
- [ ] Standard gates and the waos build.