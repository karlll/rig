---
id: "428a4b40-367b-4e4f-adb2-f1a2336d15b4"
number: 20
title: "CLI: clean control characters in the tool-call line on stderr"
createdAt: "2026-12-09T17:53:45.212114Z"
updatedAt: "2026-12-12T17:50:44.582394Z"
assignees:
- "Claude Code"
categories:
- "standalone"
- "cli"
priority: "low"
order: 9
---

## Overview

The per-call stderr line (`rig: [2] read_file: Cargo.toml`) prints the model's argument
text unfiltered. A path or command holding an escape sequence (`\x1b[2J`, `\x1b[1A`, a
bare `\r`) reaches the terminal raw and can clear the screen or overwrite earlier lines,
including the y/N prompt just above. The prompt itself has been cleaned since #13; this
line was not.

## Context

Not part of a milestone plan. Found while working on #15 (2026-12-09), reading
`show_arguments` to make it show `write_file`'s path.

Existing code, `src/main.rs`:
- `show_arguments(arguments: &str) -> String`: picks the `path` argument, else the single
  string argument, else the raw JSON; replaces `\n` and `\r` with spaces; cuts at
  `SHOWN_ARGUMENTS` bytes on a char boundary and appends `…`.
- `print_event` prints it after `rig: [<step>] <tool>: `.
- `clean(s: &str) -> String` (added in #13): replaces every `char::is_control` other than
  tab and newline with `?`.

The JSON fallback is already safe (serde escapes control characters); the string forms
are not. The tool's *name* comes from the model too and is printed raw in the same line.

Decision (recommended): pass the shown text and the tool name through `clean`, after the
newline replacement, so `\n` and `\r` keep becoming spaces and everything else becomes `?`.

## Requirements

- `src/main.rs`: `show_arguments` returns cleaned text; the tool name in `print_event`'s
  tool-call line is cleaned as well.
- Added 2026-12-12, same fault found while working: the stop line (a repetition names the
  model's tool; an API error holds the server's text) and the retry line's reason are
  cleaned too.
- Out of scope: the answer on stdout (it is the model's output, meant to be piped as is);
  tool results (not printed).

## Acceptance Criteria

- [x] Unit test: `show_arguments(r#"{"path":"a\u001b[2Jb"}"#)` is `a?[2Jb`;
      `{"command":"x\ty"}` keeps the tab; `{"path":"a\nb"}` is still `a b`.
- [x] Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D
      warnings`, `cargo fmt --check`, `cargo waos`, `scripts/check-waos-imports.sh`,
      `cargo waos-clippy`.

## Examples

Before: a model calling `read_file` with path `"\u001b[2J\u001b[Hnotes"` clears the
terminal when rig logs the call. After: the line reads `rig: [1] read_file: ?[2J?[Hnotes`.

## Implementation Notes

- `clean_line` in `src/main.rs` is `clean` after line breaks become spaces. `clean` alone
  keeps newlines, so a tool name holding one could have passed for a line of rig's own.
- The Context is wrong on one point: the JSON fallback was not always safe. Arguments that
  are not valid JSON are shown as they came, so an escape sequence in them got through. They
  are cleaned now.
- `tool_call_line` and `stopped_line` hold the two lines, with unit tests. The retry line's
  reason has no test of its own.
- `rig.wasm` is 479 948 bytes, of 524 288 allowed.