---
id: "bb56aab3-9744-4186-bd39-7f4311ba6142"
number: 12
title: "Flaky: background-job test's 1 s bound fails under suite load"
createdAt: "2026-12-07T20:18:58.386426Z"
updatedAt: "2026-12-07T20:18:58.386426Z"
assignees: []
categories:
- "standalone"
- "platform"
priority: "low"
order: 1
---

## Overview

`platform::native::tests::a_background_job_does_not_outlive_its_command` in
`src/platform/native.rs` failed once in seven full `cargo test` runs (2026-12-07) at its
first assertion, `start.elapsed() < Duration::from_secs(1)`. Alone it passed 10 of 10. The
1 s bound is too tight under the parallel load of the full suite.

## Context

Not part of a milestone plan. Found while running #10's gates. The test comes from #7
(D16: the process group is killed when the shell exits). What it must prove is that
`run_shell("echo early; sleep 30 &", …)` returns long before the background `sleep` would
end (30 s) and before the 10 s timeout in `limits(10_000, 100)`, not that it takes under 1 s.

## Requirements

- In that test, raise the bound to 5 s (still far below the 10 s timeout and the 30 s
  sleep), with a comment saying why it is not tighter.
- Look for other wall-clock bounds of 1 s or less in `src/platform/` tests and
  `tests/platform_native.rs`; loosen any that test "much sooner than X" the same way.
- Out of scope: changing `supervise` or `READER_GRACE`.

## Acceptance Criteria

- [ ] The test asserts `< 5 s`, with the comment.
- [ ] `cargo test` passes 10 times in a row (a shell loop; result noted on the card).
- [ ] Standard gates and the waos build.