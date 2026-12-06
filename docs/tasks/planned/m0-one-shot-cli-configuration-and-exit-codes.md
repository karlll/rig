---
id: "dc8ccc9b-f5b0-4a12-87a9-b6b8c4eea85b"
number: 9
title: "M0: one-shot CLI, configuration and exit codes"
createdAt: "2026-12-05T23:39:38.595541Z"
updatedAt: "2026-12-06T16:09:49.351280Z"
assignees: []
categories:
- "m0"
- "cli"
priority: "high"
order: 9
---

## Overview

Make `rig "task"` a usable program on both targets: configuration from the environment,
flags for the limits, the terminal confirmation, the output and the exit codes of the
Design.

## Context

Plan: `docs/plans/m0.md`, section T9. Depends on: #8 (T8).

Design: "Configuration and the command line", "Output and exit codes", "Tools" (the terminal `Confirm`). Decisions D13, D14, D16.

What exists already: From T8: `Agent::run`, `Outcome`, `StopReason`, `Event`, `Stats`. `src/main.rs` is still T1's stub.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, and (from T1 on) `cargo waos` followed by `scripts/check-waos-imports.sh` and `cargo waos-clippy`.

## Requirements

- `src/config.rs`: `Config::from_env()` reading `RIG_BASE_URL`, `RIG_API_KEY`, `RIG_MODEL`
  with the Design's defaults; a missing `RIG_API_KEY` is an error naming the variable.
- `src/main.rs`: parse `--max-steps`, `--max-tokens`, `--max-seconds`, `--stats` and one
  task argument by hand (no argument-parsing crate); usage text on error, exit 2.
- The terminal `Confirm` of the Design, including the not-a-terminal rule.
- Output to stdout and stderr and the exit codes 0, 2, 3, 4 as in the Design; the
  `Unreachable` hint; `--stats` with peak memory per target.
- Out of scope: a REPL, a config file, streaming.

## Acceptance Criteria

- [ ] Unit tests of `Config::from_env` (through a function taking a lookup closure, not the process environment) and of flag parsing: defaults, overrides, missing key, unknown flag, missing task.
- [ ] `tests/cli.rs` runs the built binary (`env!("CARGO_BIN_EXE_rig")`) against `FakeModel`: an answer goes to stdout with exit 0; `--max-steps 2` with an endless script exits 3 with `stopped: step limit` on stderr; a 401 exits 4; stdin from `/dev/null` and a scripted shell call → the command is refused without a prompt and stderr says so once.
- [ ] `RIG_API_KEY`'s value appears in no output of these tests.
- [ ] Standard gates and the waos build.