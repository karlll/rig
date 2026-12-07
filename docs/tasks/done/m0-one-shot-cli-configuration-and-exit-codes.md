---
id: "dc8ccc9b-f5b0-4a12-87a9-b6b8c4eea85b"
number: 9
title: "M0: one-shot CLI, configuration and exit codes"
createdAt: "2026-12-05T23:39:38.595541Z"
updatedAt: "2026-12-07T19:48:49.330934Z"
assignees:
- "Claude Code"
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

- [x] Unit tests of `Config::from_env` (through a function taking a lookup closure, not the process environment) and of flag parsing: defaults, overrides, missing key, unknown flag, missing task.
- [x] `tests/cli.rs` runs the built binary (`env!("CARGO_BIN_EXE_rig")`) against `FakeModel`: an answer goes to stdout with exit 0; `--max-steps 2` with an endless script exits 3 with `stopped: step limit` on stderr; a 401 exits 4; stdin from `/dev/null` and a scripted shell call → the command is refused without a prompt and stderr says so once.
- [x] `RIG_API_KEY`'s value appears in no output of these tests.
- [x] Standard gates and the waos build.

## Implementation notes

- `src/config.rs`: `Config::from_env()` over `Config::from_lookup(impl Fn(&str) -> Option<String>)`; `ConfigError::Missing("RIG_API_KEY")` displays `RIG_API_KEY is not set`. A set but empty (blank) variable counts as unset.
- `src/main.rs`: `parse_args` by hand → `Parsed::{Run(Cli), Help}`. `--flag N` and `--flag=N`; values must be positive whole numbers; `--` ends the flags; one task only (a second positional is an error asking for quotes); `-h`/`--help` prints the usage to stdout, exit 0. Non-UTF-8 arguments → exit 2.
- Output: the answer on stdout (a newline added if missing; a write error is ignored). stderr: `rig: [step] tool: <args>` (the value alone for a single string argument, one line, cut at 200 bytes), `rig: model call failed (<error>); trying again in N s (attempt k)`, `rig: stopped: <reason>`, for `Unreachable` a hint line (valet at `RIG_BASE_URL`, waos Loopback network permission), and with `--stats` `rig: stats: S steps, T tokens, E s, H history bytes, peak memory M MiB`.
- `StopReason` got a `Display` in `src/agent.rs`. Exit codes: answer 0, usage/config 2, guards (including `TimeLimit` from a timed-out call) 3, `Api(_)` 4.
- `TerminalConfirm` in `main.rs`: stdin `IsTerminal` checked once at start; not a terminal → refuse, say so once. Otherwise prompt `rig: run `<cmd>`? [y/N] ` on stderr, read one line capped at 1 KiB; `y`/`yes` (any case) is yes, end of input is no.
- `platform::peak_memory()`: native `getrusage(RUSAGE_SELF).ru_maxrss` (bytes on macOS, KiB elsewhere); waos `memory_size(0) * 65536`.
- In waos, `IsTerminal` goes through wasi-libc `isatty` (`fd_fdstat_get`); whether waos reports its terminal as one is unchecked here. T10's waos hand check ("a shell command is asked for and refused") covers it.
- Tests: 12 unit tests in `main.rs` (defaults, overrides, unknown flag, missing task, bad values, help, exit codes, argument display, y/n, formatting), 4 in `config.rs` (defaults, overrides, missing key, empty as unset). `tests/cli.rs` (9): answer → stdout exit 0; `--max-steps 2` → exit 3 `stopped: step limit` after 2 requests; 401 → exit 4; no listener → exit 4 with the hint; `/dev/null` stdin + two shell calls → both `DECLINED`, no prompt, notice once; `--stats` line; missing key → exit 2; usage errors → exit 2; 502 then answer → retry line. Every test asserts the key appears in neither stream. Stable over 3 repeated runs.
- Gates: build, test, clippy, fmt, `cargo waos`, import check, `cargo waos-clippy` all pass.