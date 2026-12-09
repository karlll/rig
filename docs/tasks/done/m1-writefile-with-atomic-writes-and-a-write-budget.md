---
id: "2110f3cf-2594-439a-b31b-4e1ff576ba90"
number: 15
title: "M1: write_file with atomic writes and a write budget"
createdAt: "2026-12-08T20:30:31.831436Z"
updatedAt: "2026-12-09T19:13:01.515748Z"
assignees:
- "Claude Code"
categories:
- "m1"
- "tools"
priority: "medium"
order: 4
---

## Overview

The `write_file` tool (D19), asking before each write (D21), registered in the CLI so it
can be tried on both targets; plus the shared `WriteBudget` and `write_atomic`.

## Context

Plan: `docs/plans/m1.md`, section T3. Depends on: #13 (T1), #14 (T2).

Design: "Writing", "The terminal prompt". Decisions D19, D20, D21, D23.

What exists already: From T1: `Request::Write`, `CANNOT_ASK_WRITE`, `DECLINED_WRITE`. From T2: `Root`, `Target`. `Limits` in `src/config.rs`; the `Tool` trait (`run`, `take_paused`) and `Registry` in `src/tools/mod.rs`; the registry is built in `src/main.rs` `run()`.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `cargo waos-clippy`, and once T6 is done `scripts/check-waos-size.sh`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/config.rs`: `max_file`, `max_written` in `Limits`.
- `src/tools/write.rs`: `WriteBudget`, `write_atomic`, `WriteFile`, as in the Design.
  `take_paused` reports time spent at the prompt.
- `src/main.rs`: the `Root` from `current_dir()` (an error there is a usage error, exit 2);
  `WriteFile` registered after `list_dir`.
- `README.md`: `write_file` and the working-directory rule in "Running it".
- Out of scope: `--yes` (T5).

## Acceptance Criteria

- [x] Unit tests: a new file with missing parents; replacing a file keeps its mode
      (`0o755` stays executable); writing through a symlink inside the root changes the
      target and keeps the link; no `.<name>.rig-*` file is left after a success or a
      failed write (a target whose parent is a file); content over `max_file` and a used-up
      budget are refused before the prompt; a decline and `CannotAsk` write nothing; the
      budget is charged only for written bytes.
- [x] Standard gates.
- [x] Hand check by Karl, in waos (the open facts): `rig "Write hello to /home/t/a.txt"`
      run from `/home/t` asks with a preview and writes the file; run again, it replaces it
      (this is `rename` over an existing file); `ln -s` in waos's shell either works (then
      a write through a link changes the target) or is unsupported (noted in the Log).

## Implementation notes

- `src/config.rs`: `Limits.max_file: usize` (512 KiB), `Limits.max_written: u64` (4 MiB). No flags.
- `src/tools/write.rs`: `WriteBudget { new, used, check, charge }` (the Design's `take` split in two, since checking comes before the prompt and charging after the write); `write_atomic`; `WriteFile::new(root, budget, confirm, max_file)`. Errors: `error: the content is N bytes, over the limit of 512 KiB for one file`; `error: the write budget for this run (4 MiB) is used up; N bytes left`; `error: cannot write <shown>: <io error>`. Messages and the prompt use `Target.shown` (the resolved path relative to the root). `replaces` is the target's size from `fs::metadata` just before asking.
- `write_atomic`: the temporary name is `.<name>.rig-<k>` beside the resolved target; a name that exists is skipped (`create_new`), 16 taken is `AlreadyExists`. Permissions are copied with `set_permissions` from the old file before `sync_all` and `rename`; any error after the temporary file exists removes it.
- Sharing the terminal: `ShellTool` and `WriteFile` both take `&mut dyn Confirm`, so `src/tools/confirm.rs` gained `impl<C: Confirm + ?Sized> Confirm for &RefCell<C>`, and `main.rs` holds `RefCell<TerminalConfirm>` with one `&RefCell` per tool. The not-a-terminal notice is still printed once. Recorded in the Design ("Asking").
- `src/main.rs`: `Root::new(current_dir())`; an error prints `rig: cannot use the working directory: …` and exits 2 (no usage text, like a missing `RIG_API_KEY`). `write_file` is registered after `list_dir`, before `shell`. `show_arguments` now prefers a string `path` argument, so the stderr line reads `rig: [2] write_file: notes.md`, not the JSON with the content.
- Tests (14 in `tools::write`): new file with missing parents; `0o755` kept on replace; write through a symlink changes `docs/real.md` and keeps the link; no temporary file after a failed rename (target a non-empty directory) or a parent that is a file; a taken temporary name skipped; all 16 taken is an error; content over `max_file` (and exactly `max_file` allowed) and a used-up budget refused without asking; decline and `CannotAsk` write and charge nothing; a write failing in a read-only directory charges nothing; refused paths not asked; missing arguments; schema; `size`. Plus a `show_arguments` case in `main.rs`.
- Docs: README "Running it" (the prompt, the working-directory rule, atomic writes, the limits) and status line; `architecture.md` § 2 table and § 5 layout.
- Found on the way: the tool-call line on stderr prints model text without cleaning control characters → #20.
- `rig.wasm`: 433 663 bytes after this task (budget 524 288, D24).
- Gates: build, test, clippy, fmt, `cargo waos`, import check, `cargo waos-clippy` all pass.
- waos hand check (Karl, 2026-12-09): `current_dir` works; new file and replace (`rename` over an existing file) work; symlinks exist, and a write through `link.txt` was shown as `write a.txt (replaces …)`, changed `a.txt` and kept the link. waos shows all modes as `r-x` though files are writable. Recorded in `docs/waos.md` § 1.