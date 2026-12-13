---
id: "4113735b-4806-4786-b0f6-2dc4b651a7f7"
number: 35
title: "M4: The interactive mode"
createdAt: "2026-12-13T13:16:18.563764Z"
updatedAt: "2026-12-13T13:16:18.563764Z"
assignees: []
categories:
- "m4"
- "cli"
priority: "medium"
order: 4
---

## Overview

`rig` without a task: the prompt loop.

## Context

Plan: `docs/plans/m4.md`, section T4; "as in Design" means that plan's Design section (The prompt loop, The interrupt), which has the signatures and the behaviour. Depends on: #33 (T2), #34 (T3).

Decisions D35–D46 (`docs/architecture.md` § 6). Spike: `docs/spikes/interactive-terminal.md`, with a working program in `docs/spikes/interactive-terminal/src/main.rs`.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/show.rs`: the display code of `main.rs`, moved without change, in a commit of its own.
- `src/interactive.rs` and `src/main.rs`: as in Design § The prompt loop.
- The usage text and `README.md`: the mode, Ctrl-C and Ctrl-D, pastes, the limit on a line.

## Acceptance Criteria

- [ ] `tests/interactive.rs`, in a pseudo-terminal against the fake model:
      - two tasks, the second request holding the first exchange; Ctrl-D gives exit code 0;
      - Ctrl-C at the prompt, during a hanging model call, during `sleep 30` and at a question:
        each returns to the prompt, and the next task is answered;
      - a guard's stop returns to the prompt;
      - a paste of three lines without a last line break, then Enter, is one task;
      - an escape sequence in an answer is shown as `?`;
      - with `--session`, the file holds both tasks.
- [ ] A second Ctrl-C ends rig: tested where the first one has been taken but the prompt has
      not returned.
- [ ] `tests/cli.rs`: no task and no terminal is still exit code 2.
- [ ] A full conversation is said, with and without `--session`.
- [ ] The standard gates.