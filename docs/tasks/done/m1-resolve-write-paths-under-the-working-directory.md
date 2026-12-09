---
id: "5610ae68-e7e6-4c2d-8b3c-97d410cb202d"
number: 14
title: "M1: resolve write paths under the working directory"
createdAt: "2026-12-08T20:30:31.718646Z"
updatedAt: "2026-12-09T17:43:05.509219Z"
assignees:
- "Claude Code"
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

- [x] Unit tests in a temporary directory, one per row: `src/main.rs` and an absolute path
      inside are allowed; `src/../README.md` is allowed; `../y/file` is refused;
      `docs/new/deep/note.md` with `new/` missing is allowed with `exists: false`; a symlink
      to a directory outside is refused; a symlink to a directory inside is allowed and
      resolved; a symlinked file inside resolves to its target; `.git/hooks/pre-commit`,
      `sub/.git/config` and `.GIT/x` are refused; an existing directory is refused; a
      symlink loop is an error, not a hang.
- [x] A test that a root given through a symlink (a temporary directory reached through a
      link to it) compares equal to its resolved form.
- [x] Standard gates.

## Implementation notes

- `src/tools/paths.rs`: `Root { real }` with `new(cwd)`, `display()`, `resolve_for_write(path) -> Result<Target, String>`; `Target { real, shown, exists }`; `MAX_LINKS = 40`; re-exported from `tools`. `Root::new` resolves `cwd` with the same walk from `/` and fails if it is relative or does not exist.
- The walk keeps the components still to visit in a queue; a symlink's `read_link` target is put in front of the rest (an absolute target restarts at `/`, a relative one from the link's directory). So symlinks and `..` inside a link's target are resolved too, and a link to a link counts against `MAX_LINKS`. After the first missing component the rest is appended without lookups; `..` still pops. A lookup error other than not-found is an error, not "missing".
- A dangling symlink resolves to where it points, with `exists: false` (writes go through symlinks, D19). `shown` is the resolved path relative to the root, so `code/main.rs` through a link to `src` is shown as `src/main.rs`. The `.git` check runs on the resolved path, so a link into `.git` is refused as well.
- Tests (18 in `tools::paths`, temp dirs under `std::env::temp_dir()` with the root `work/` and a sibling `y/`): every row of the criteria, plus a symlink into `.git`, `.gitignore` and `x.git/y` allowed, `.` as a directory, a dangling symlink, `..` after a missing directory leaving the root, a link to itself, a root that is relative or missing. The root-through-a-symlink test also checks that no component of the resolved root is a link (macOS's `/var` → `/private/var` is covered by `temp_dir` itself).
- Gates: build, test, clippy, fmt, `cargo waos`, import check, `cargo waos-clippy` all pass. Whether waos has symlinks at all is still T3's hand check; the walk works either way.