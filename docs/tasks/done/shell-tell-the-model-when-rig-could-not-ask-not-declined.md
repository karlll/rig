---
id: "7797ed41-716a-4f62-935c-0567763985c5"
number: 11
title: "Shell: tell the model when rig could not ask, not 'declined'"
createdAt: "2026-12-07T20:06:31.528733Z"
updatedAt: "2026-12-07T20:07:26.144075Z"
assignees:
- "Claude Code"
categories:
- "standalone"
- "tools"
priority: "medium"
order: 11
---

## Overview

When stdin is not a terminal, rig refuses every shell command without asking, but the model
gets the same result as when the user said no: `error: the user declined to run this
command`. The model then reports that the user declined at a prompt that was never shown.
Give the model a distinct result for "rig could not ask", so it can tell the two apart and
knows that no shell command will run in this run.

## Context

Not part of a milestone plan. Found in #9's hand check (2026-12-07): with stdin from
`/dev/null`, the model answered "it was declined at the confirmation prompt".

Existing code: `src/tools/shell.rs` (`trait Confirm { fn confirm(&mut self, command: &str) -> bool; }`,
`DECLINED`, `ShellTool::run`), `src/main.rs` (`TerminalConfirm`, which returns `false`
when not interactive and prints the notice once), fakes in `src/tools/shell.rs` tests and
`tests/scenarios.rs`, and `tests/cli.rs::shell_without_a_terminal_is_refused_without_a_prompt`.
Design: `docs/plans/m0.md`, "Tools".

Decision (recommended, taken): `Confirm::confirm` returns a `Decision` enum instead of
`bool`, rather than adding a `can_ask()` query beside it: one call, no side effect hidden
in a query, and the type says there are three outcomes.

## Requirements

- `src/tools/shell.rs`: `pub enum Decision { Yes, No, CannotAsk }` (with `From<bool>`
  for fakes); `Confirm::confirm(&mut self, command: &str) -> Decision`.
- New constant `CANNOT_ASK`: `error: not run: rig cannot ask the user to confirm commands
  (stdin is not a terminal), so no shell command can run in this run`. `ShellTool` returns
  it for `CannotAsk`, `DECLINED` for `No`; neither runs the command. Both re-exported from
  `rig::tools`.
- `src/main.rs`: `TerminalConfirm` returns `CannotAsk` when stdin is not a terminal (the
  once-only stderr notice stays), `Yes`/`No` otherwise.
- `docs/plans/m0.md` "Tools": the trait and the result text updated, with a Log line.
- Out of scope: any other change to the prompt, to `DECLINED`, or to what the notice says.

## Acceptance Criteria

- [x] Unit test in `src/tools/shell.rs`: `CannotAsk` → `CANNOT_ASK`, and the platform is not called.
- [x] `tests/cli.rs::shell_without_a_terminal_is_refused_without_a_prompt` expects `CANNOT_ASK` in both tool messages.
- [x] Existing tests of `No` → `DECLINED` still pass.
- [x] Standard gates and the waos build.

## Examples

```
$ rig "run the shell command: echo hello" < /dev/null
rig: [1] shell: echo hello
rig: stdin is not a terminal, so shell commands are refused without asking
I couldn't run `echo hello`: rig can't ask for confirmation here because stdin is not a terminal.
```

## Implementation notes

- `src/tools/shell.rs`: `Decision { Yes, No, CannotAsk }` with `From<bool>`; `Confirm::confirm` returns it; `CANNOT_ASK` constant; `ShellTool::run` maps `No` → `DECLINED`, `CannotAsk` → `CANNOT_ASK`, neither calls the platform. `Decision` and `CANNOT_ASK` re-exported from `rig::tools`.
- `src/main.rs`: `TerminalConfirm` returns `CannotAsk` when stdin is not a terminal (notice once on stderr, unchanged); end of input at the prompt stays `No`.
- Tests: new `cannot_ask_runs_nothing_and_says_so` in `src/tools/shell.rs`; `tests/cli.rs` now expects `CANNOT_ASK` in both tool messages; the fakes in `shell.rs` tests and `tests/scenarios.rs` return `Decision::from(bool)`; `refused_runs_nothing` and the scenario's refusal still get `DECLINED`.
- `docs/plans/m0.md` "Tools" updated, with a Log line.
- Gates: build, test, clippy, fmt, `cargo waos`, import check, `cargo waos-clippy` all pass.