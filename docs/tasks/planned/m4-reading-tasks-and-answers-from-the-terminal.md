---
id: "53b9bd7a-ec28-47f9-8632-7ebc9d5e312d"
number: 34
title: "M4: Reading tasks and answers from the terminal"
createdAt: "2026-12-13T13:16:18.471824Z"
updatedAt: "2026-12-13T13:16:18.471824Z"
assignees: []
categories:
- "m4"
- "platform"
priority: "high"
order: 3
---

## Overview

Read whole pastes as one task, and make sure that nothing typed earlier answers a question.

## Context

Plan: `docs/plans/m4.md`, section T3; "as in Design" means that plan's Design section (Reading the terminal), which has the signatures and the behaviour. Depends on: #32 (T1).

Decisions D35–D46 (`docs/architecture.md` § 6). Spike: `docs/spikes/interactive-terminal.md`, with a working program in `docs/spikes/interactive-terminal/src/main.rs`.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/platform/terminal.rs` and the `Keyboard` of each target, as in Design.
- `TerminalConfirm` in `src/main.rs` asks through `read_answer`, so `rig "task"` is covered too.
- `README.md`: that earlier input is discarded before a question.
- Out of scope: the prompt loop (T4).

## Acceptance Criteria

- [ ] Unit tests with a fake `Keyboard`: one line; a paste with and without a last line break;
      an empty line; too long; the end of input; an interrupt; a failed `discard` is a no.
- [ ] `tests/interactive.rs`, `rig "task"` in a pseudo-terminal: `y` with Enter and then `y`
      without Enter, both typed before the question, followed by Enter alone after it: the
      command is not run. `y` and Enter after the question: it is run.
- [ ] The terminal's settings are the same before and after.
- [ ] The standard gates.
- [ ] Hand check (Karl, waos): the same two cases with `rig "task"`.