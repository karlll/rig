---
id: "6a0a47b7-0700-4f11-8edc-9429cf76cf73"
number: 18
title: "M1: waos size check"
createdAt: "2026-12-08T20:30:32.170963Z"
updatedAt: "2026-12-09T19:34:59.305726Z"
assignees:
- "Claude Code"
categories:
- "m1"
- "platform"
priority: "medium"
order: 7
---

## Overview

`scripts/check-waos-size.sh` fails when `rig.wasm` is over 512 KiB (D24), and joins the
standard gates.

## Context

Plan: `docs/plans/m1.md`, section T6. Depends on: —.

Decision D24 (`rig.wasm` ≤ 512 KiB = 524 288 bytes). M0 measured 391 853 bytes.

What exists already: `scripts/check-waos-imports.sh` (its style: `set -eu`, default path `target/wasm32-wasip1-threads/release/rig.wasm`, exit 2 when missing).

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`, `cargo waos-clippy`, and once T6 is done `scripts/check-waos-size.sh`. Hand checks: write a numbered script for Karl; the task stays open until Karl confirms.

## Requirements

- `scripts/check-waos-size.sh [module.wasm]`: prints the size and the limit; exit 1 over
  the limit, 2 when the file is missing.
- `CLAUDE.md` (Commands), `docs/waos.md` § 5, `README.md`: the new check.

## Acceptance Criteria

- [ ] The script passes on the current build and fails on a file of 524 289 bytes.
- [ ] Standard gates, now including the size check.