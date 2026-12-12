---
id: "bb56aab3-9744-4186-bd39-7f4311ba6142"
number: 12
title: "Flaky: background-job test's 1 s bound fails under suite load"
createdAt: "2026-12-07T20:18:58.386426Z"
updatedAt: "2026-12-12T18:01:14.241360Z"
assignees:
- "Claude Code"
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

- [x] The test asserts `< 5 s`, with the comment.
- [x] `cargo test` passes 10 times in a row (a shell loop; result noted on the card).
- [x] Standard gates and the waos build.

## Implementation Notes

- 2026-12-12: `cargo test` passed 10 of 10 after the change.
- The failure was **not reproduced**, so its cause is not proven. With the old 1 s bound:
  0 failures in 120 runs of the library tests alone, 160 runs eight at a time, and 1 374
  runs of only the shell tests, six at a time.
- Another possible cause: macOS has no atomic close-on-exec pipe, so a shell started by
  another test at the same moment could inherit this one's pipe and hold it past
  `READER_GRACE` (1 s). The looser bound does not cover that. It would now fail as truncated
  output, and the message prints the elapsed time and the whole `RunOutput`. If that is seen,
  the tests that start shells should take turns; a run of rig starts one shell at a time.
- Also loosened: `post_times_out_when_the_server_never_answers` in
  `tests/platform_native.rs`, from 1.5 s to 5 s (the server holds for 10 s).
- Left alone, outside this card's files: bounds of 1 s in `tests/client.rs` and
  `tests/fake_model.rs`. They have not been seen to fail.