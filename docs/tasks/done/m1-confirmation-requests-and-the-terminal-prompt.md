---
id: "92d9cd31-39c5-4dd1-b6a2-25bc8fa27e5f"
number: 13
title: "M1: confirmation requests and the terminal prompt"
createdAt: "2026-12-08T20:30:31.607620Z"
updatedAt: "2026-12-09T17:49:15.849528Z"
assignees:
- "Claude Code"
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

- [x] Unit tests of `render`: each request kind; a preview cut at 10 / 20 lines with `… N
      more lines`; a line cut at 200 characters; `\x1b[2J` in a command and in content
      shown as `?[2J`; tab and newline kept.
- [x] The existing shell tests pass unchanged apart from the `Confirm` signature.
- [x] Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D
      warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`,
      `cargo waos-clippy`.

## Implementation notes

- `src/tools/confirm.rs`: `Request { Command, Write, Edit }` (`Copy`), `Confirm::confirm(&Request)`, `Decision` (with `From<bool>`), `DECLINED`, `CANNOT_ASK` (moved from `shell.rs`, texts unchanged), `CANNOT_ASK_WRITE`, `DECLINED_WRITE`; all re-exported from `tools`. `shell.rs` asks with `Request::Command`.
- `src/main.rs`: `render(&Request) -> String` gives the whole question, ending in `[y/N] ` with no newline; `TerminalConfirm` prints it. Byte counts are grouped by spaces (`2 048`, `group`). A preview line longer than 200 characters is cut and ends in `…`; `… 1 more line` is singular. Lines come from `str::lines`, so a trailing `\r` of a CRLF line is not shown; any other `\r` becomes `?`. `clean` replaces every `char::is_control` (C0, DEL, C1) other than tab and newline. An empty write or an empty side of an edit shows no preview lines.
- The not-a-terminal notice is the Design's, including `(see --yes)`; the flag itself arrives with T5 (#17), which also makes the notice conditional.
- Tests: 8 in `main.rs` (`render_*`, `group_digits_in_threes`): each kind, 48 lines → 10 + `… 38 more lines`, 21/20 lines in an edit, 250 `é` → 200 + `…` and exactly 200 uncut, `\x1b[2J`, BEL, `\r` and C1 CSI in command, path, content and edit; tab and newline kept. Shell tests and `tests/scenarios.rs` / `tests/real_model.rs` changed only in their fake `Confirm`.
- Docs: `architecture.md` § 5 layout gains `confirm.rs` and `paths.rs` (missed in #14); README says control characters are shown as `?`.
- Gates: build, test, clippy, fmt, `cargo waos`, import check, `cargo waos-clippy` all pass.