---
id: "78a36404-93ca-4a04-9dab-ac667f09ec75"
number: 36
title: "M4: Docs, budgets and the demo on both targets"
createdAt: "2026-12-13T13:16:18.655384Z"
updatedAt: "2026-12-13T16:19:52.352526Z"
assignees:
- "Claude Code"
categories:
- "m4"
- "docs"
priority: "medium"
order: 5
---

## Overview

The reader docs describe the interactive mode, the budgets are measured on both targets, and Karl has seen the demo.

## Context

Plan: `docs/plans/m4.md`, section T5; "as in Design" means that plan's Design section (all of it), which has the signatures and the behaviour. Depends on: #35 (T4).

Decisions D35–D46 (`docs/architecture.md` § 6). Spike: `docs/spikes/interactive-terminal.md`, with a working program in `docs/spikes/interactive-terminal/src/main.rs`.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `architecture.md` §§ 1–5, `README.md` and `PLAN.md` describe what was built; *Covers* lines
  moved to M4.
- The benchmark of D24 as two tasks in one interactive process; peak memory on both targets in
  the Log, also after a model call was interrupted, since an abandoned call keeps its memory for
  a while and waos never gives memory back.
- `cargo test -- --ignored real_model`.

## Acceptance Criteria

- [x] Peak memory at most 8 MiB on both targets; `rig.wasm` at most 512 KiB.
- [x] Hand check (Karl): the demo below, in waos and on macOS.

## Examples

Demo (exit check), in a small project directory:
  1. `rig`, then a question about a file, then a follow-up that needs the first answer.
  2. A task that runs `sleep 20`; answer `y`, then Ctrl-C: the prompt returns at once.
  3. Ctrl-C during a model call (most likely to fail in waos: the spike did not try a real
     call): the prompt returns at once, and the next task works.
  4. Ctrl-C at a y/N question: nothing runs, the prompt returns.
  5. `y` typed ahead without Enter, then Enter alone at the question: the command is refused.
  6. A paste of three lines without a last line break, then Enter, is one task.
  7. Ctrl-D: the shell's prompt is back and shows what is typed.

## Implementation notes

- Peak memory, two tasks in one process: macOS 6.1 / 6.3 MiB, with three interrupted model calls between them 7.1 / 7.5; waos 7.5 with the interrupts. `rig.wasm` 489 315 bytes.
- Demo: all seven steps passed, in waos by Karl, on macOS run by the agent at Karl's request. The real-model test passed.
- Found: interrupted model calls add up in memory, #38. Details in the Log of `docs/plans/m4.md`.