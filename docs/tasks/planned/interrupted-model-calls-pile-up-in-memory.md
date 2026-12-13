---
id: "0b490b1b-e206-40c1-af0e-ef2c89d4be26"
number: 38
title: "Interrupted model calls pile up in memory"
createdAt: "2026-12-13T14:21:06.696348Z"
updatedAt: "2026-12-13T16:21:13.241091Z"
assignees: []
categories:
- "standalone"
- "platform"
priority: "medium"
order: 7
---

## Overview

Every model call stopped with Ctrl-C keeps about 0.5 MiB until it ends by itself, at most 120 s later. Nothing limits how many such calls there are at once, so quick repeated interrupts take rig past D24's 8 MiB.

## Context

Not part of a milestone plan. Found on 2026-12-13 while measuring #36 (M4, T5); see the Log of `docs/plans/m4.md`.

Repository root: `/Users/karl/Projects/rig`. `wait_for` in `src/platform/mod.rs` runs the call on a thread and abandons the thread on an interrupt (D41). The thread keeps its copy of the request body, its HTTP buffers and its stack until the call returns or, on macOS, `call_timeout` (120 s, `src/config.rs`) ends it. In waos `HttpRequest` has no timeout, so there the thread stays until the browser's fetch ends, and linear memory never shrinks.

Measured on macOS (release build, a local server that reads the request and never answers): with a 100 KB history the peak went from 3.4 MiB to 5.8 after 5 interrupts and 13.2 after 20; with 250 KB, from 3.7 to 6.9 and 16.4. In waos, with an 81 KB history and the real model, three interrupted calls took the peak from 5.1 to 7.5 MiB.

Decision needed (Karl): what happens when too many abandoned calls are still open.
- Recommended: allow a small fixed number (4, say). At the cap, the next task waits for one to end, with a message, and Ctrl-C stops that wait too.
- Or: end the call itself on an interrupt. On macOS that needs access to the socket under `ureq`; in waos, a way to cancel a fetch in the `waos` crate.
- Or: accept it and document it, since it takes a person pressing Ctrl-C many times within two minutes.

## Requirements

- Carry out the decision in `src/platform/mod.rs` (`wait_for`) and both `post` implementations (`src/platform/native.rs`, `src/platform/waos_impl.rs`), and record it in `docs/architecture.md` § 6.
- Any new wait has a limit and can be interrupted.
- Out of scope: timed-out calls in `rig "task"`, unless the same change covers them.

## Acceptance Criteria

- [ ] A test with a fake model that never answers: after 20 interrupted calls, the number of abandoned calls is at most the cap, and a later task still gets its answer.
- [ ] If a cap is chosen, a test proves that the wait at the cap ends.
- [ ] The standard gates (`CLAUDE.md`, Commands).