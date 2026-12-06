---
id: "e58e1b37-4d59-4e1f-bd8b-c3b97b957f88"
number: 7
title: "M0: shell tool with confirmation, timeout and caps"
createdAt: "2026-12-05T23:39:38.408059Z"
updatedAt: "2026-12-06T18:30:21.788310Z"
assignees: []
categories:
- "m0"
- "tools"
priority: "high"
order: 7
---

## Overview

The `shell` tool (D15–D17): ask before each command, run it with `/bin/sh -c` (macOS) or
`/bin/hush -c` (waos) in its own process group, kill the group at the timeout, and cap
what it returns.

## Context

Plan: `docs/plans/m0.md`, section T7. Depends on: #6 (T6).

Design: "The platform boundary", "Tools". Decisions D15, D16, D17 (revised 2026-12-06: hush in waos, since waos's `/bin/sh` has no `;`, `&&`, `||`, globbing, `2>` or `$(…)`). Spike: `docs/spikes/hush-in-waos.md` (what waos's own tests already show about `hush -c`; part 1 for Karl at the prompt, part 2 is this task's hand check). waos APIs: `waos::Command` (`process_group`, `Stdio::piped`), `waos::wait(Some(pid), true)`, `waos::signal::kill_group` in `/Users/karl/Projects/waos/waos/src/`.

What exists already: From T1: `Platform::run_shell` returning `Unsupported`, `RunLimits`, `RunOutput`. From T6: `Tool`, `Registry`.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, and (from T1 on) `cargo waos` followed by `scripts/check-waos-imports.sh` and `cargo waos-clippy`.

## Requirements

- `src/platform/native.rs` and `src/platform/waos_impl.rs`: `run_shell` as in the Design,
  with the shell's path in a `pub const SHELL` per target (D17). A missing `/bin/hush`
  is an `error:` result naming it, not a fallback to `/bin/sh`.
- The `shell` tool's description names the shell (`/bin/sh` or busybox hush, POSIX-like,
  not bash), from `SHELL`.
  In waos it adds that a glob in a pipeline stage is not expanded, and to expand it first
  (`f=$(echo *.rs); ls $f | wc -l`; `docs/spikes/hush-in-waos.md`, Verdict).
- `src/tools/shell.rs`: `Confirm` trait; `ShellTool::new(&dyn Platform, &mut dyn Confirm, RunLimits)`;
  the result format of the Design's table; a refusal returns
  `error: the user declined to run this command` without calling the platform.
- `ShellTool` reports the time spent in `confirm` (e.g. `take_paused() -> Duration`) so
  the agent can pass it to `Budget::pause` in T8.

## Acceptance Criteria

- [ ] Native tests of `Host::run_shell`: `echo hi; echo err >&2; exit 3` gives status 3, `hi\n`, `err\n`; `yes | head -c 100000` with `max_output` 1000 gives 1000 bytes and `truncated`; `sleep 30 & sleep 30` with a 1 s timeout returns `timed_out` within 3 s, and afterwards no process of that group is alive (`kill(-pgid, 0)` fails with `ESRCH`).
- [ ] Unit tests of `ShellTool` with a fake `Confirm`: refused → the decline text and no command run; accepted → the formatted output.
- [ ] `cargo waos` and the import check pass.
- [ ] Hand check in waos (Karl), part 2 of `docs/spikes/hush-in-waos.md`: a `shell` call of
  `sleep 30 & x=$(sleep 30); echo done` with a 1 s timeout returns `killed after 1 s` within
  a few seconds and leaves no process behind; part 1's results and the verdict are written
  into the spike.
- [ ] Standard gates.