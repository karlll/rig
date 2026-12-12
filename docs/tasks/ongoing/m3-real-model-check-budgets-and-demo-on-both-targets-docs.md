---
id: "d1165d45-e2fe-4d4e-a998-fc209298b32a"
number: 30
title: "M3: real-model check, budgets and demo on both targets, docs"
createdAt: "2026-12-12T12:34:11.398448Z"
updatedAt: "2026-12-12T12:37:31.360431Z"
assignees:
- "Claude Code"
categories:
- "m3"
- "docs"
priority: "medium"
order: 13
---

## Overview

The new prompt tried on the real model, D24's budgets on both targets, and the reader docs
brought up to M3.

## Context

Plan: `docs/plans/m3.md`, section T4. Depends on: #28 (T2), #29 (T3).

Decisions D24, D29–D34 (`docs/architecture.md` § 6). Spike: `docs/spikes/update-plan-tool.md`; benchmark setup: `docs/plans/m1.md`, Log 2026-12-09 (T7), and `docs/plans/m2.md`, Log 2026-12-11. The demo is the plan's Test plan.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `scripts/check-waos-size.sh`, `cargo waos-clippy`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- Run the spike's three tasks twice each with the finished rig
  (`docs/spikes/update-plan-tool/run.sh`, about 110 000 tokens); record
  steps, tokens and plan calls in the Log, compared with the spike. If *simple* is planned,
  or plan-only replies stop a working run, stop and take it to Karl.
- Re-run M2's benchmark (`plans/m2.md`, Log 2026-12-11) on macOS; Karl runs it in waos.
- `docs/architecture.md`: § 2 Planning row, § 3.2, the `StopReason` listing, § 5
  `tools/plan.rs`, the *Covers* line; `docs/waos.md` if waos shows anything new; `README.md`.

## Acceptance Criteria

- [ ] Peak memory ≤ 8 MiB on both targets; `rig.wasm` ≤ 512 KiB; recorded in the Log.
- [ ] The spike's tasks re-run and recorded.
- [ ] `cargo test -- --ignored real_model` passes.
- [ ] Docs updated as listed; no *(planned)* marker left for M3's parts.
- [ ] Hand check (Karl, macOS and waos): the demo below.