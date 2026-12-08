---
id: "7c35c342-7d74-4422-83c8-71c19bf5004b"
number: 10
title: "M0: measure budgets and document running rig"
createdAt: "2026-12-05T23:39:38.687990Z"
updatedAt: "2026-12-08T20:06:45.207880Z"
assignees:
- "Claude Code"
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

- [x] `cargo test -- --ignored real_model` passes against valet with a token allowing `deepseek/deepseek-v4.1-flash-1017` (run by Karl or with his token in the environment).
- [x] The Log holds peak memory for both runs on both targets, and the `.wasm` size.
- [ ] Hand check by Karl in waos (script written in the session): the import check passes, `rig` answers a task, a shell command is asked for and refused, and `rig --max-steps 2` on a longer task stops with exit 3.
- [x] Hand check by Karl in waos, part 2 of `docs/spikes/hush-in-waos.md` (moved from T7): with the default 30 s shell timeout, a task that makes rig run `sleep 60 & x=$(sleep 60); echo done` gets `killed after 30 s` after about 30 s, and one that runs `sleep 60 &` gets its result at once; `ls /proc` lists no process left from either. The result and verdict go into the spike.
- [x] README, architecture and CLAUDE.md updated as required.
- [x] Standard gates and the waos build.

## Implementation notes

- `tests/real_model.rs`: `real_model_reads_a_file_and_answers` (`#[ignore]`): writes `periwinkle` to a temp file, asks the model to `read_file` it and answer with the word; limits 6 steps, 30 000 tokens, 120 s; shell refused. Without `RIG_API_KEY` it prints `real_model: skipped: RIG_API_KEY is not set` and passes. Passed against valet 2026-12-07: 2 steps, 1 536 tokens, 2.6 s.
- macOS measurements in the plan's Log (2026-12-07): one step 3.0 MiB; five tool calls 3.3–3.6 MiB; `--stats` equals `/usr/bin/time -l` max RSS. `rig.wasm` 391 853 bytes. waos numbers pending Karl's hand check.
- `README.md` rewritten for M0 (build, configuration, macOS and waos, flags, confirmation, exit codes, stop reasons). `docs/architecture.md`: *Covers: M0*, *(planned)* removed from § 3.2 and § 5, § 5 is the real layout. `CLAUDE.md`: commands no longer planned; the `real_model` command added.
- Found while running the gates: `a_background_job_does_not_outlive_its_command` fails about 1 run in 7 under suite load (1 s bound) → #12.
- waos (Karl, 2026-12-08): one step 3.1 MiB, five tool calls 3.1 MiB; in the Log. Spike part 2 passed; results and verdict in `docs/spikes/hush-in-waos.md`. Hand check 1: answer, y/N prompt and refusal, and the step-limit stop all as expected.
- Open: the exit code of `rig --max-steps 2 …` in waos was not printed (`echo $?`); hand check 1 stays open until it shows 3.