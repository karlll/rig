---
id: "5610ae68-e7e6-4c2d-8b3c-97d410cb202d"
number: 14
title: "M1: resolve write paths under the working directory"
createdAt: "2026-12-08T20:30:31.718646Z"
updatedAt: "2026-12-08T20:30:43.216730Z"
assignees: []
categories:
- "m1"
- "tools"
priority: "medium"
order: 3
---

## Overview

`Root::resolve_for_write` turns a path from the model into the file rig would write, or a
refusal, by the steps in the Design's "Resolving a path" (D20).

## Context

Plan: `docs/plans/m1.md`, section T2. Depends on: —.

Design: "Resolving a path". Decision D20.

What exists already: Nothing for writing yet. `src/tools/files.rs` resolves nothing (reads are unrestricted and stay so). `std::fs::canonicalize` is deliberately not used (needs waos's `realpath`; fails for files that do not exist).

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `cargo waos-clippy`, and once T6 is done `scripts/check-waos-size.sh`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/tools/paths.rs`: `Root`, `Target`, `MAX_LINKS`, as in the Design. Plain `std`
  (`symlink_metadata`, `read_link`), no `canonicalize`.
- Out of scope: writing; reads (`read_file` and `list_dir` stay unrestricted).

## Acceptance Criteria

- [ ] Unit tests in a temporary directory, one per row: `src/main.rs` and an absolute path
      inside are allowed; `src/../README.md` is allowed; `../y/file` is refused;
      `docs/new/deep/note.md` with `new/` missing is allowed with `exists: false`; a symlink
      to a directory outside is refused; a symlink to a directory inside is allowed and
      resolved; a symlinked file inside resolves to its target; `.git/hooks/pre-commit`,
      `sub/.git/config` and `.GIT/x` are refused; an existing directory is refused; a
      symlink loop is an error, not a hang.
- [ ] A test that a root given through a symlink (a temporary directory reached through a
      link to it) compares equal to its resolved form.
- [ ] Standard gates.