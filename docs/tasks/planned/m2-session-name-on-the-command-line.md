---
id: "409bf934-1b04-4e1e-a857-6a8bfd37ca51"
number: 25
title: "M2: `--session NAME` on the command line"
createdAt: "2026-12-10T20:00:21.547328Z"
updatedAt: "2026-12-10T20:00:21.547328Z"
assignees: []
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

- [ ] `tests/cli.rs`, with `HOME` set to a temporary directory: a first run creates
      `.local/state/rig/sessions/s1.json` and prints `(new)`; a second run with
      `--session s1` sends the first run's messages and its own task, and the file then
      holds both; an invalid name, an unset `HOME` and a corrupt file each exit 2 before
      any model call, the corrupt file unchanged; without `--session` nothing is written
      under `HOME`.
- [ ] Standard gates.
- [ ] Hand check (Karl, waos): see T6.