---
id: "70bc64b8-105a-44f8-8778-54be8fcc0a1f"
number: 37
title: "Ctrl-C during a shell command leaves the command running"
createdAt: "2026-12-13T13:16:18.750644Z"
updatedAt: "2026-12-14T19:25:08.655805Z"
assignees:
- "Claude Code"
categories:
- "standalone"
- "platform"
priority: "medium"
order: 6
---

## Overview

Ctrl-C in `rig "task"` ends rig but not the shell command it is running. D16 says that
nothing a command starts outlives it.

## Context

Not part of a milestone plan. Found on 2026-12-13 while planning M4. Tried on macOS: with
`--yes=shell` and a command `sleep 7.31`, `SIGINT` to rig's process group ended rig and `sleep`
was still running afterwards. Not tried in waos; the code is the same there.

The cause: each command runs in a process group of its own (`src/platform/native.rs`,
`src/platform/waos_impl.rs`), so the terminal's `SIGINT` reaches rig only, and rig dies of the
default action without killing the group. M4's interactive mode catches Ctrl-C and kills the
group, but `rig "task"` is left as it is there (D41).

Decision needed before implementing: how. Recommendation: catch the first Ctrl-C in
`rig "task"` too, with M4's `catch_interrupt`, let the run stop as `Interrupted`, which kills
the group and saves the session, then end with exit code 130. That changes D41's last part, so
it needs Karl's agreement. Best done after M4's #35.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/main.rs`: as decided. `README.md`: the exit code.
- `docs/architecture.md`: D41, changed in the same commit.
- Out of scope: `SIGKILL` and `SIGHUP`.

## Acceptance Criteria

- [x] A test on macOS: `SIGINT` during a command ends rig, and the command's group is gone.
- [x] The exit code says that the run was interrupted.
- [x] The standard gates.
- [x] Hand check (Karl, waos): Ctrl-C during `sleep 60`; `ls /proc` then lists no `sleep`.

## Implementation notes

- 2026-12-14: Karl agreed to the recommendation; D41 changed. `src/main.rs` calls `catch_interrupt` before the run, and `Interrupted` gives exit code 130.
- `catch_interrupt` on macOS leaves `SIGINT` ignored if it was when rig started, so Ctrl-C still leaves a script's `rig "task" &` alone.
- Tests: `ctrl_c_in_a_single_task_kills_its_command_and_exits_130` and `ctrl_c_in_a_single_tasks_model_call_or_question_exits_130` in `tests/interactive.rs` (both failed before the change), `an_ignored_interrupt_stays_ignored` in `tests/cli.rs`.
- `rig.wasm`: 489 821 bytes.
- 2026-12-14: hand check in waos, by Karl: Ctrl-C during `sleep 60` stopped the run, `$?` was 130, `ls /proc` showed nothing left over, and the next run with the same `--session` knew which command had been stopped.