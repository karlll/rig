---
id: "e1a01b36-19c1-4eec-bfd9-d9eb2a70672e"
number: 23
title: "M2: session files: name, directory, load and save"
createdAt: "2026-12-10T20:00:21.370402Z"
updatedAt: "2026-12-10T20:10:06.782723Z"
assignees:
- "Claude Code"
categories:
- "m2"
- "memory"
priority: "high"
order: 12
---

## Overview

`src/session.rs`: the session name, its directory, and the JSON file, saved atomically
and loaded with a size cap (D26, D27).

## Context

Plan: `docs/plans/m2.md`, section T3. Depends on: none.

Design: "Session files (D26, D27)". Decisions D26, D27.

What exists already: `write_atomic(&Target, &[u8])` in `src/tools/write.rs` (temporary file, sync, rename); `Target` in `src/tools/paths.rs`; `Message` (serde, `role`-tagged) in `src/api.rs`; `History` in `src/history.rs`; `Config::from_lookup` in `src/config.rs` shows the lookup-closure pattern for the environment.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `src/session.rs` as in the Design; `pub mod session` in `src/lib.rs`.
- `src/history.rs`: `History::from_messages`.
- `src/tools/write.rs`: `write_atomic_path`, with `write_atomic` built on it (behaviour
  unchanged; existing tests pass).
- Times from `SystemTime::now()` as Unix seconds (no date crate).
- Out of scope: the loop and the CLI.

## Acceptance Criteria

- [x] Tests: valid and invalid names (`""`, `.x`, `a/b`, `..`, 65 bytes, non-ASCII);
      `session_dir` with `HOME` set, unset and empty; save then load gives the same
      messages and `created`; load of a missing file is `Ok(None)`; a file over
      `max + LOAD_SLACK` is refused before it is read; bad JSON, version 2, no messages and
      a first message that is not System are each refused with their own error; save
      creates the directory and leaves no temporary file.
- [x] Standard gates, including `cargo waos` and `cargo waos-clippy`.

## Implementation notes

- `src/session.rs`: `SessionName::parse`, `session_dir`, `SessionFile`, `Session::{new, load, save}`, `SessionError`, `FORMAT_VERSION`, `LOAD_SLACK`, `MAX_NAME`. Saving serializes a borrowing struct, so the history is not copied.
- Deviation from the plan's signature (logged in `docs/plans/m2.md`): `load(&mut self, …)` sets `created` from the file.
- Load reads a `{version}` probe first, then the full file; each refusal has its own `SessionError` variant.
- `History::from_messages` in `src/history.rs`; `write_atomic_path` in `src/tools/write.rs`, re-exported from `tools`, with `write_atomic` now a wrapper.
- Tests: 8 in `session::tests`, plus `history::tests::from_messages_counts_the_bytes_afresh`. All gates pass; `rig.wasm` 447 658 bytes.