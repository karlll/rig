---
id: "af0c95c3-4a97-4137-aa82-b77863bd7660"
number: 40
title: "The memory budget test fails about one run in three"
createdAt: "2026-12-14T19:10:36.509694Z"
updatedAt: "2026-12-14T19:10:36.509694Z"
assignees: []
categories:
- "standalone"
- "platform"
priority: "medium"
order: 9
---

## Overview

`a_long_run_stays_within_the_history_and_memory_budgets` in `tests/cli.rs` fails about one run in three on macOS: peak memory lands on either side of D24's 8 MiB.

## Context

Not part of a milestone plan. Found on 2026-12-14 while working on #37, and not caused by it.

Repository root: `/Users/karl/Projects/rig`. The test runs the debug binary for 201 steps against the fake model and asserts that `--stats` reports at most 8.0 MiB (`getrusage`'s `ru_maxrss`, `peak_memory` in `src/platform/native.rs`).

Measured on 2026-12-14, 15 runs each, the test alone:
- Before #37's change: 7.0 to 8.3 MiB, 5 of 15 over 8.0.
- With it: 7.0 to 8.7 MiB, 6 of 15 over 8.0.

The cause of the spread is not known. Each model call runs on a thread of its own (`wait_for`, `src/platform/mod.rs`); allocator behaviour across those threads is one thing to check.

Decision needed (Karl), once the cause is known: reduce the memory use, measure the release binary instead, or change what the test or D24 allows. Recommendation: find the cause and measure the release binary first; do not just raise the limit.

Related: #38 and #39, which draw on the same budget.

## Requirements

- Name the cause of the spread, with the measurement that shows it, and compare debug and release builds.
- Carry out the decision; if it changes D24, change `docs/architecture.md` § 6 in the same commit.
- Out of scope: interrupted model calls (#38) and shell commands in waos (#39).

## Acceptance Criteria

- [ ] The card names the cause and has the numbers for debug and release builds.
- [ ] The test passes 30 times in a row.
- [ ] The standard gates (`CLAUDE.md`, Commands).