---
id: "e58e1b37-4d59-4e1f-bd8b-c3b97b957f88"
number: 7
title: "M0: shell tool with confirmation, timeout and caps"
createdAt: "2026-12-05T23:39:38.408059Z"
updatedAt: "2026-12-06T16:09:48.960774Z"
assignees: []
categories:
- "m0"
- "tools"
priority: "high"
order: 7
---

## Overview

The `shell` tool (D15–D17): ask before each command, run it with `sh -c` in its own
process group, kill the group at the timeout, and cap what it returns.

## Context

Plan: `docs/plans/m0.md`, section T7. Depends on: #6 (T6).

Design: "The platform boundary", "Tools". Decisions D15, D16, D17. waos APIs: `waos::Command` (`process_group`, `Stdio::piped`), `waos::wait(Some(pid), true)`, `waos::signal::kill_group` in `/Users/karl/Projects/waos/waos/src/`.

What exists already: From T1: `Platform::run_shell` returning `Unsupported`, `RunLimits`, `RunOutput`. From T6: `Tool`, `Registry`.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, and (from T1 on) `cargo waos` followed by `scripts/check-waos-imports.sh` and `cargo waos-clippy`.

## Requirements

- `src/platform/native.rs` and `src/platform/waos_impl.rs`: `run_shell` as in the Design.
- `src/tools/shell.rs`: `Confirm` trait; `ShellTool::new(&dyn Platform, &mut dyn Confirm, RunLimits)`;
  the result format of the Design's table; a refusal returns
  `error: the user declined to run this command` without calling the platform.
- `ShellTool` reports the time spent in `confirm` (e.g. `take_paused() -> Duration`) so
  the agent can pass it to `Budget::pause` in T8.

## Acceptance Criteria

- [ ] Native tests of `Host::run_shell`: `echo hi; echo err >&2; exit 3` gives status 3, `hi\n`, `err\n`; `yes | head -c 100000` with `max_output` 1000 gives 1000 bytes and `truncated`; `sleep 30 & sleep 30` with a 1 s timeout returns `timed_out` within 3 s, and afterwards no process of that group is alive (`kill(-pgid, 0)` fails with `ESRCH`).
- [ ] Unit tests of `ShellTool` with a fake `Confirm`: refused → the decline text and no command run; accepted → the formatted output.
- [ ] `cargo waos` and the import check pass (the waos `run_shell` is exercised in T10's hand check).
- [ ] Standard gates.