---
id: "9951e76a-33c8-4a9f-88bb-432d897d4681"
number: 17
title: "M1: --yes to run tools without prompts"
createdAt: "2026-12-08T20:30:32.058307Z"
updatedAt: "2026-12-09T19:29:47.017368Z"
assignees:
- "Claude Code"
categories:
- "m1"
- "cli"
priority: "medium"
order: 6
---

## Overview

`--yes=write`, `--yes=shell`, `--yes=all` (comma-separated) skip the prompt for the tools
named (D22); without the flag nothing changes.

## Context

Plan: `docs/plans/m1.md`, section T5. Depends on: #13 (T1), #15 (T3).

Design: "Asking: requests, grants, the policy". Decisions D22, D16.

What exists already: From T1: `Request`, `Confirm`, `TerminalConfirm`. From T3/T4: the file tools in the registry. Flag parsing in `parse_args` in `src/main.rs`; `tests/cli.rs` runs the binary against `FakeModel`.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `cargo waos-clippy`, and once T6 is done `scripts/check-waos-size.sh`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/tools/confirm.rs`: `Grants::parse`, `Policy`.
- `src/main.rs`: the flag (`--yes=X` and `--yes X`); all tools ask through one `Policy`
  around `TerminalConfirm`; the usage text; the not-a-terminal notice appears only when
  something can still be refused.
- `README.md`: the flag, and plainly what it does not protect: `--yes=write` lets the model
  change any file under the working directory, including files that are run later (build
  scripts, `.envrc`); `--yes=shell` runs any command, anywhere.
- `docs/architecture.md`: § 5's layout with the new files.
- Out of scope: a `RIG_*` variable; a command allowlist.

## Acceptance Criteria

- [ ] Unit tests: `Grants::parse` of `write`, `shell`, `all`, `write,shell`, and errors for
      `""`, `read`, `write,`; `Policy` answers Yes for granted kinds without calling
      `inner`, and calls `inner` for the rest; argument parsing of `--yes`.
- [ ] `tests/cli.rs`: with stdin from `/dev/null` and `--yes=write`, a scripted run writes
      its file and refuses its shell command with `CANNOT_ASK`; without the flag the write
      gets `CANNOT_ASK_WRITE`.
- [ ] Standard gates.