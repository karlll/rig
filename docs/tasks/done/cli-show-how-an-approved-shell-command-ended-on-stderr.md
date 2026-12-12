---
id: "96243e68-7b5a-4bb7-aa55-c02bc4d8588d"
number: 31
title: "CLI: show how an approved shell command ended on stderr"
createdAt: "2026-12-12T16:34:45.500289Z"
updatedAt: "2026-12-12T17:49:29.089268Z"
assignees:
- "Claude Code"
categories:
- "standalone"
- "cli"
priority: "medium"
order: 10
---

## Overview

After the user approves a shell command, rig prints nothing about how it went: a command
that worked and one that failed look the same. Print one short line with the outcome.

## Context

Not part of a milestone plan. Found by Karl on 2026-12-12 in M3's waos demo (#30): after `y`
to a `for` loop nothing appeared, and since waos's `/bin/sh` has no `for`, it looked like a
silent failure. rig runs commands with `/bin/hush -c` in waos (D17), which has it.

What exists already:

- `src/agent.rs`: `Event::ToolResult { step, name, bytes }`, sent after each tool call.
- `src/main.rs`: `print_event` ignores `Event::ToolResult`; `clean` replaces control characters.
- `src/tools/shell.rs`: a result starts with `exit status: N`, `killed after 30 s` or
  `killed by a signal`, then the `stdout:` and `stderr:` sections; a shell that does not start
  gives `error: cannot run …`. A refusal is `DECLINED` or `CANNOT_ASK`
  (`src/tools/confirm.rs`).

Related: #20 (control characters in the tool-call line).

Decision needed before implementing: show the command's output as well? Recommendation: no,
only how it ended and the size of the result. The output can be 16 KiB, and stderr is meant to
hold one line per event.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`.

## Requirements

- `src/agent.rs`: `Event::ToolResult` also carries the result as the model sees it
  (`result: &str`; `bytes` can then go). Update `tests/scenarios.rs`.
- `src/main.rs`: for `shell`, print the first line of the result and the size of the whole
  result, as in the Examples, through `clean`. Also with `--yes=shell`.
- Nothing is printed for a command that was declined or could not be asked about: the user
  already knows.
- `README.md`: the new line, where stderr's output is described.
- Out of scope: other tools' results; what the model receives, which does not change.

## Acceptance Criteria

- [x] `tests/cli.rs`, with `--yes=shell`: `echo hi` prints `exit status: 0`, `exit 3` prints
      `exit status: 3`, each on one stderr line; stdout holds only the answer.
- [x] `tests/cli.rs`: without a terminal and without `--yes`, no such line is printed.
- [x] Unit tests for the line: a killed command, a shell that does not start, a declined one.
- [x] The standard gates.
- [x] Hand check (Karl, waos): approve a command that works and one that fails
      (`ls /nonexistent`); the two lines differ.

## Examples

```
rig: run `ls /nonexistent`? [y/N] y
rig: [3] shell: exit status: 1 (97 bytes to the model)
```

## Implementation Notes

- Decision: the recommendation was taken. The line shows how the command ended and the size
  of the result, not the output.
- `Event::ToolResult` carries `result: &str` in place of `bytes`. `shell_line` in
  `src/main.rs` builds the line, and gives none for `DECLINED` and `CANNOT_ASK`.
- `src/tools/shell.rs` exports the tool's name as `SHELL_TOOL`.
- `rig.wasm` is 479 505 bytes, of 524 288 allowed.
- Hand check in waos confirmed by Karl on 2026-12-12.