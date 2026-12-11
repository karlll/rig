---
id: "409bf934-1b04-4e1e-a857-6a8bfd37ca51"
number: 25
title: "M2: `--session NAME` on the command line"
createdAt: "2026-12-10T20:00:21.547328Z"
updatedAt: "2026-12-11T18:56:23.798359Z"
assignees:
- "Claude Code"
categories:
- "m2"
- "cli"
priority: "high"
order: 14
---

## Overview

The flag that creates or continues a session, with the messages and errors of the Design.

## Context

Plan: `docs/plans/m2.md`, section T5. Depends on: #24 (T4).

Design: "The command line", "Session files". Decisions D27, D28, D14.

What exists already: `parse_args` and `USAGE` in `src/main.rs`; from T3 `SessionName`, `session_dir`, `Session::load`/`save` in `src/session.rs`; from T4 `Agent::run(start, task, on_event, save)` and `Event::SaveFailed`. `tests/cli.rs` runs the binary (set `HOME` on the `Command`).

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/main.rs`: parse `--session NAME` (and `--session=NAME`); resolve the directory from
  the environment; load; build the save hook on `Session::save`; print the start line and
  the first save failure; USAGE text.
- `README.md`: sessions, where they live, deleting them with `rm`, last save wins.
- Out of scope: listing or deleting sessions from rig.

## Acceptance Criteria

- [x] `tests/cli.rs`, with `HOME` set to a temporary directory: a first run creates
      `.local/state/rig/sessions/s1.json` and prints `(new)`; a second run with
      `--session s1` sends the first run's messages and its own task, and the file then
      holds both; an invalid name, an unset `HOME` and a corrupt file each exit 2 before
      any model call, the corrupt file unchanged; without `--session` nothing is written
      under `HOME`.
- [x] Standard gates.
- [x] Hand check (Karl, waos): see T6. Karl ran the macOS hand check on 2026-12-11 and it passed; the waos run is part of T6's demo.

## Implementation notes

- `parse_args` takes `--session NAME` / `--session=NAME` into `Cli.session: Option<SessionName>`; an invalid name is a usage error (exit 2, with the usage text, like every other flag error).
- `open_session` in `src/main.rs`: `session_dir` from the environment, `Session::new`, `load(max_history)`; prints `rig: session s1 (new)` or `rig: session s1: N messages, B bytes, last updated YYYY-MM-DD HH:MM UTC` (bytes grouped like the write preview; `utc_minute` converts Unix seconds without a time-zone crate). Its error is printed as `rig: …` with exit 2, after the config check and before the agent is built.
- The save hook calls `Session::save(config.model, history)`, a no-op without `--session`. `run` wraps `print_event` to print the first `SaveFailed` as `rig: could not save session s1: <error>; the run goes on unsaved` and drop repeats.
- Tests in `tests/cli.rs` (helper `rig_home`, `HOME` set or removed): `a_session_is_created_then_continued`, `an_invalid_session_name_exits_2_before_any_model_call`, `a_session_without_home_exits_2_before_any_model_call`, `a_corrupt_session_exits_2_and_is_left_alone`, `without_session_nothing_is_written_under_home`, `a_failing_save_is_reported_once_and_the_run_goes_on` (read-only session directory). Unit tests in `main.rs`: `session_takes_a_valid_name_inline_or_as_the_next_argument`, `session_lines`, `utc_minutes`.
- README: the flag in the table and a section "Continuing a conversation: `--session`".
- All gates pass; `rig.wasm` 468 558 bytes.