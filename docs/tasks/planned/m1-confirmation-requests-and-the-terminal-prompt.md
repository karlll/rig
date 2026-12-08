---
id: "92d9cd31-39c5-4dd1-b6a2-25bc8fa27e5f"
number: 13
title: "M1: confirmation requests and the terminal prompt"
createdAt: "2026-12-08T20:30:31.607620Z"
updatedAt: "2026-12-08T20:30:43.108537Z"
assignees: []
categories:
- "m1"
- "tools"
priority: "medium"
order: 2
---

## Overview

`Confirm` asks about a `Request` (a command, a write, an edit) instead of a command
string, so the file tools can ask through it; the terminal prompt renders previews and
stops model text from sending control characters to the terminal.

## Context

Plan: `docs/plans/m1.md`, section T1. Depends on: —.

Design: "Asking: requests, grants, the policy", "The terminal prompt". Decisions D16, D21.

What exists already: `Confirm`, `Decision`, `DECLINED`, `CANNOT_ASK` in `src/tools/shell.rs`; `TerminalConfirm` and `is_yes` in `src/main.rs`; `ShellTool::run` asks with the command string.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `cargo waos-clippy`, and once T6 is done `scripts/check-waos-size.sh`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/tools/confirm.rs`: `Request`, `Confirm`, `Decision` (moved from `shell.rs`),
  `CANNOT_ASK_WRITE`, `DECLINED_WRITE`. `Grants` and `Policy` are T5's.
- `src/tools/shell.rs`: asks with `Request::Command`; its texts and behaviour unchanged.
- `src/main.rs`: `TerminalConfirm` renders the three requests as in the Design, through a
  pure function `render(&Request) -> String` that the tests call; control characters
  replaced; the not-a-terminal notice as in the Design.
- Out of scope: the file tools themselves.

## Acceptance Criteria

- [ ] Unit tests of `render`: each request kind; a preview cut at 10 / 20 lines with `… N
      more lines`; a line cut at 200 characters; `\x1b[2J` in a command and in content
      shown as `?[2J`; tab and newline kept.
- [ ] The existing shell tests pass unchanged apart from the `Confirm` signature.
- [ ] Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D
      warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`,
      `cargo waos-clippy`.