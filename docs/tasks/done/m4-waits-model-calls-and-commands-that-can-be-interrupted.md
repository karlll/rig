---
id: "01fb469d-26ee-404e-b9b3-414861c787d9"
number: 32
title: "M4: Waits, model calls and commands that can be interrupted"
createdAt: "2026-12-13T13:16:18.280500Z"
updatedAt: "2026-12-13T13:18:57.561367Z"
assignees:
- "Claude Code"
categories:
- "m4"
- "platform"
priority: "medium"
order: 1
---

## Overview

Give every wait a flag that ends it early. Nothing raises it yet.

## Context

Plan: `docs/plans/m4.md`, section T1; "as in Design" means that plan's Design section (Waiting, The interrupt), which has the signatures and the behaviour. Depends on: —.

Decisions D35–D46 (`docs/architecture.md` § 6). Spike: `docs/spikes/interactive-terminal.md`, with a working program in `docs/spikes/interactive-terminal/src/main.rs`.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/interrupt.rs`, and `pause`, `wait_for`, `CTRL_C` and `catch_interrupt` in
  `src/platform/`, as in Design.
- `Platform::post` and `run_shell` take `&Interrupt`; `ModelClient` and `ShellTool` are given
  one when made. `RunOutput.interrupted`; `ApiError::Interrupted`.
- No `thread::sleep` left in `src/client.rs` or `supervise`.
- `docs/waos.md`: the `thread::sleep` trap, in § 4.
- Out of scope: the loop's reaction (T2), installing the handler (T4).

## Acceptance Criteria

- [x] `tests/client.rs`: a flag raised during a hanging call returns `ApiError::Interrupted`
      long before the timeout, after one request; raised during a retry wait, no further
      request is made.
- [x] `src/platform/native.rs`: a flag raised during `sleep 30 & sleep 30` returns long before
      the timeout, and the group is gone.
- [x] `src/tools/shell.rs`: the result of an interrupted command starts
      `killed: the user stopped the task`.
- [x] A raised flag makes `pause` return at once.
- [x] The existing tests pass with no change but the new argument.
- [x] The standard gates.

## Implementation Notes

- As in the plan. `wait_for` naps from 1 ms up to 20 ms, so a quick reply is not held up.
- On macOS too the HTTP call now runs on a thread: `ureq` cannot be interrupted.
- `docs/waos.md` § 4 has the `thread::sleep` trap.
- `catch_interrupt` has not been run on either target: T4 is the first to call it.
- `rig.wasm` 481 105 bytes, of 524 288 allowed.