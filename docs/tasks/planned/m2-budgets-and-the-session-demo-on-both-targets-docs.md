---
id: "838efe89-9187-4ac5-ad5e-da8f9ac77e57"
number: 26
title: "M2: budgets and the session demo on both targets, docs"
createdAt: "2026-12-10T20:00:21.638592Z"
updatedAt: "2026-12-10T20:00:21.638592Z"
assignees: []
categories:
- "m2"
- "docs"
priority: "medium"
order: 15
---

## Overview

D24's benchmark again with `--session`, on both targets; the reader docs brought up to M2.

## Context

Plan: `docs/plans/m2.md`, section T6. Depends on: #22 (T2), #25 (T5).

Decisions D24, D26, D27. M1's benchmark setup: `docs/plans/m1.md`, Log 2026-12-09 (T7).

What exists already: everything from T1–T5; reader docs `docs/architecture.md`, `docs/waos.md`, `README.md`.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- Re-run M1's benchmark (`plans/m1.md`, Log 2026-12-09) with `--session bench --stats`
  on macOS; Karl runs it in waos. Record peak memory, the session file's size and the
  binary sizes in the Log.
- `docs/architecture.md`: § 2 Memory row, § 3 where trimming and saving happen, § 5
  `session.rs`, the *Covers* line; `docs/waos.md`: sessions under `/home`; `README.md`.

## Acceptance Criteria

- [ ] Peak memory ≤ 8 MiB on both targets; `rig.wasm` ≤ 512 KiB; recorded in the Log.
- [ ] `cargo test -- --ignored real_model` passes.
- [ ] Docs updated as listed; no *(planned)* marker left for M2's parts.
- [ ] Hand check (Karl, waos), the demo below.