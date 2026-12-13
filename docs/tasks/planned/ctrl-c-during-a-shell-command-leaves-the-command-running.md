---
id: "70bc64b8-105a-44f8-8778-54be8fcc0a1f"
number: 37
title: "Ctrl-C during a shell command leaves the command running"
createdAt: "2026-12-13T13:16:18.750644Z"
updatedAt: "2026-12-13T13:16:18.750644Z"
assignees: []
categories:
- "standalone"
- "platform"
priority: "medium"
order: 6
---

## Overview

Ctrl-C in `rig "task"` ends rig but not the shell command it is running. D16 says that
nothing a command starts outlives it.

## Context

Not part of a milestone plan. Found on 2026-12-13 while planning M4. Tried on macOS: with
`--yes=shell` and a command `sleep 7.31`, `SIGINT` to rig's process group ended rig and `sleep`
was still running afterwards. Not tried in waos; the code is the same there.

The cause: each command runs in a process group of its own (`src/platform/native.rs`,
`src/platform/waos_impl.rs`), so the terminal's `SIGINT` reaches rig only, and rig dies of the
default action without killing the group. M4's interactive mode catches Ctrl-C and kills the
group, but `rig "task"` is left as it is there (D41).

Decision needed before implementing: how. Recommendation: catch the first Ctrl-C in
`rig "task"` too, with M4's `catch_interrupt`, let the run stop as `Interrupted`, which kills
the group and saves the session, then end with exit code 130. That changes D41's last part, so
it needs Karl's agreement. Best done after M4's #35.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/main.rs`: as decided. `README.md`: the exit code.
- `docs/architecture.md`: D41, changed in the same commit.
- Out of scope: `SIGKILL` and `SIGHUP`.

## Acceptance Criteria

- [ ] A test on macOS: `SIGINT` during a command ends rig, and the command's group is gone.
- [ ] The exit code says that the run was interrupted.
- [ ] The standard gates.
- [ ] Hand check (Karl, waos): Ctrl-C during `sleep 60`; `ls /proc` then lists no `sleep`.