---
id: "e58e1b37-4d59-4e1f-bd8b-c3b97b957f88"
number: 7
title: "M0: shell tool with confirmation, timeout and caps"
createdAt: "2026-12-05T23:39:38.408059Z"
updatedAt: "2026-12-07T19:17:44.234509Z"
assignees:
- "Claude Code"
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
- `src/tools/shell.rs`: `Confirm` trait; `ShellTool::new(&dyn Platform, &mut dyn Confirm, RunLimits)`;
  the result format of the Design's table; a refusal returns
  `error: the user declined to run this command` without calling the platform.
- `ShellTool` reports the time spent in `confirm` (e.g. `take_paused() -> Duration`) so
  the agent can pass it to `Budget::pause` in T8.

## Acceptance Criteria

- [x] Native tests of `Host::run_shell`: `echo hi; echo err >&2; exit 3` gives status 3, `hi\n`, `err\n`; `yes | head -c 100000` with `max_output` 1000 gives 1000 bytes and `truncated`; `sleep 30 & sleep 30` with a 1 s timeout returns `timed_out` within 3 s, and afterwards no process of that group is alive (`kill(-pgid, 0)` fails with `ESRCH`).
- [x] Unit tests of `ShellTool` with a fake `Confirm`: refused → the decline text and no command run; accepted → the formatted output.
- [x] `cargo waos` and the import check pass. (The waos hand check moved to T10, #10: rig has no CLI before T9.)
- [x] Standard gates.

## Implementation notes

- `src/platform/mod.rs`: `RunLimits::from_limits` (`shell_timeout`, `tool_output / 2` per stream, so a full stdout leaves room for stderr); `RunOutput` now has `stdout_truncated` and `stderr_truncated` instead of one `truncated`; `READER_GRACE` (1 s); the shared `supervise()` over a `Process` trait (`poll_exited`, `kill_group`, `wait`): two reader threads into `Arc<Mutex<Capture>>` (capped, draining after the cap), polling every 20 ms, and a SIGKILL to the group **when the shell exits or at the timeout**. A reader not done within `READER_GRACE` is abandoned with what it read; its stream is marked truncated. `SHELL` and `SHELL_KIND` re-exported per target.
- Agreed with Karl 2026-12-07: the group is killed also when the shell exits (D16 updated), so `server &` cannot outlive the command or leave a blocked reader thread; and the waos hand check moved to T10 (#10).
- `src/platform/native.rs`: `/bin/sh`; exit detected with `waitid(P_PID, WEXITED | WNOHANG | WNOWAIT)` so the shell stays an unreaped zombie and its pid (the group id) cannot be reused before the kill; then `Child::wait`. A signal-ended shell gives `status: None`.
- `src/platform/waos_impl.rs`: `/bin/hush`; `waos::wait(Some(pid), true)` reaps while polling (waos never reuses pids within a session) and stores the code; `waos::signal::kill_group(pid, Signal::KILL)`.
- `src/tools/shell.rs`: `Confirm`, `DECLINED`, `ShellTool<'a>::new(&dyn Platform, &mut dyn Confirm, RunLimits)`. Missing `command` → `error: missing string argument \`command\`` without asking; spawn failure → `error: cannot run <SHELL>: <io error>`. Format: `exit status: N` / `killed after 30 s` / `killed by a signal`, then `stdout:` and `stderr:` sections (`stdout: (empty)`), each followed by `[truncated]` when bytes are missing; invalid UTF-8 replaced. Description names `SHELL_KIND`, the timeout and the per-stream cap.
- Paused time: `Tool::take_paused()` (default zero) and `Registry::take_paused()` (sum), so T8 calls `budget.pause(registry.take_paused())` after each tool call. `path_arg` became `string_arg(arguments, name)`.
- Tests: native `run_shell` (7): status and both streams, `yes | head -c 100000` capped at 1000 + truncated, exactly-the-cap not truncated, empty stdin, `sleep 30 & sleep 30` with 1 s → `timed_out` in < 3 s and the group gone (`kill(-pgid, 0)` → `ESRCH`, polled up to 2 s for launchd's reaping), `kill -9 $$` → no status, `echo early; sleep 30 &` returns in < 1 s with its output and the group gone. `ShellTool` (10): refusal runs nothing, accepted output, missing argument, spawn failure, paused time reported once and summed by the registry, schema, formatting of empty/truncated/killed/invalid UTF-8. Native shell tests stable over 5 repeated runs.
- Gates: build, test, clippy, fmt, `cargo waos`, import check, `cargo waos-clippy` all pass.