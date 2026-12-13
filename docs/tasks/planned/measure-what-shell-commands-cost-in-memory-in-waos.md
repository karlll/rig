---
id: "05965a9d-bdd7-4f1c-9d1b-b083668b797d"
number: 39
title: "Measure what shell commands cost in memory in waos"
createdAt: "2026-12-13T16:21:13.349756Z"
updatedAt: "2026-12-13T16:21:13.349756Z"
assignees: []
categories:
- "standalone"
- "platform"
priority: "medium"
order: 8
---

## Overview

A run in waos that used shell commands peaked at 7.1 MiB, close to D24's 8 MiB, with a history of only 16 KB. Find out what a shell command costs in memory there, and whether it adds up from one command to the next.

## Context

Not part of a milestone plan. Found on 2026-12-13 in the waos demo of #36 (M4, T5); see the Log of `docs/plans/m4.md`.

Repository root: `/Users/karl/Projects/rig`. D24 (`docs/architecture.md` § 6) allows 8 MiB in a benchmark that runs no shell command, so nothing measures this case.

Seen in waos, interactive mode, `rig.wasm` of 489 315 bytes:
- First task, four approved commands (`grep` and `sed`, 50 to 4 137 bytes to the model), 6 model calls: peak 7.1 MiB. It stayed at 7.1 through `sleep 20`, an interrupted model call and the remaining tasks.
- The benchmark's first task, no command run, 81 KB of history: 5.1 MiB.

The commands are the likely difference, not a proven one. In waos the peak is the size of the linear memory, which never shrinks. Each command is run by `run_shell` in `src/platform/waos_impl.rs` and watched by `supervise` in `src/platform/mod.rs`, which reads stdout and stderr on a thread each. Possible causes to check: the stacks of those threads, memory not reused once they end, the captured output.

Related: #38 (interrupted model calls also add up; both draw on the same budget).

## Requirements

- Measure peak memory in waos (`--stats`) after 0, 1, 4 and 20 approved commands with small output, in one interactive process, and once with a command whose output passes the cap. The same on macOS, for comparison.
- Running rig in waos is Karl's: prepare a numbered script with exact tasks and what to note.
- Name the cause, with the measurement that shows it.
- Record the numbers and the cause in this card, and any lasting fact about waos in `docs/waos.md`.
- If it grows with every command, or passes 8 MiB, propose a fix and whether D24's benchmark should run commands. Both are Karl's decisions.
- Out of scope: making the fix, and interrupted model calls (#38).

## Acceptance Criteria

- [ ] Peak memory after 0, 1, 4 and 20 commands, on both targets, is in this card.
- [ ] The card says whether memory grows with every command or levels off.
- [ ] The cause is named and backed by a measurement, or the card says what was ruled out.
- [ ] A fix, if one is needed, has a card of its own.
- [ ] Hand check (Karl): the measurements in waos.