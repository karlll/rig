---
id: "01a5967f-b7af-484d-b8d9-9e6e32848088"
number: 6
title: "M0: tool registry with read_file and list_dir"
createdAt: "2026-12-05T23:39:38.313553Z"
updatedAt: "2026-12-06T18:09:51.144161Z"
assignees:
- "Claude Code"
categories:
- "m0"
- "tools"
priority: "medium"
order: 6
---

## Overview

The tool side of the loop: schemas the model sees, dispatch by name, and the two
read-only tools, with every result capped.

## Context

Plan: `docs/plans/m0.md`, section T6. Depends on: #2 (T2).

Design: "Tools". Decision D15.

What exists already: From T2: `ToolSchema`, `ToolCall`.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, and (from T1 on) `cargo waos` followed by `scripts/check-waos-imports.sh` and `cargo waos-clippy`.

## Requirements

- `src/tools/mod.rs`: the `Tool` trait; `Registry` with `schemas() -> Vec<ToolSchema>` and
  `run(&ToolCall) -> String`, which parses `arguments` as JSON (`error: arguments are not valid JSON: …`
  otherwise), dispatches by name (`error: unknown tool <name>` otherwise), and cuts the
  result at `tool_output` bytes on a UTF-8 boundary with `[truncated: N of M bytes shown]`.
- `src/tools/files.rs`: `read_file` and `list_dir` as in the Design's table. `read_file`
  reads at most `tool_output + 1` bytes from the file (`Read::take`), so a large file is
  never loaded whole, and reports the file's full size from metadata.
- Errors (missing path argument, not found, permission, a directory given to `read_file`)
  are results starting `error:`.
- Paths are used as given, relative to the working directory; no sandboxing in M0.

## Acceptance Criteria

- [x] Unit tests in a temporary directory under `std::env::temp_dir()`: a small file is read whole; a 64 MiB sparse file (`File::set_len`) gives `tool_output` bytes and `[truncated: 16384 of 67108864 bytes shown]`.
- [x] `list_dir` output is sorted with `/` on directories; 250 entries give 200 lines and `[truncated: 50 more entries]`.
- [x] Unknown tool, bad JSON, and missing file each give their `error:` text.
- [x] Each schema serializes to `{"type":"function","function":{"name","description","parameters"}}` with `parameters` a JSON Schema object requiring `path`.
- [x] Standard gates and the waos build.

## Implementation notes

- `src/tools/mod.rs`: `Tool { name, schema, run }`, `Output { text, full_len }` (with `From<String>`), `Registry { new(tool_output), with_file_tools(tool_output), with(tool), schemas(), run(&ToolCall) -> String }`. `Tool::run` returns `Output` rather than `String` so `read_file` can report the file's full size while reading only `tool_output + 1` bytes; `cap` cuts on a UTF-8 boundary (`floor_char_boundary`) and appends `[truncated: N of M bytes shown]` on its own line. Plan Design updated.
- Dispatch order: unknown tool first, then JSON. Empty or whitespace `arguments` count as `{}` (some models send `""`). Missing or non-string `path` → `error: missing string argument \`path\``.
- `src/tools/files.rs`: `ReadFile::new(limit)` (opens, rejects a directory with `error: cannot read <p>: it is a directory (use list_dir)`, `take(limit + 1)`, `from_utf8_lossy`, `full_len = max(metadata, read)`); `ListDir` keeps only the 200 smallest names in a `BinaryHeap` while reading (memory bounded however large the directory), follows symlinks for the `/`, and returns `(empty directory)` for an empty one. I/O errors → `error: cannot read|list <path>: <io error>`. `MAX_ENTRIES = 200`.
- Tests (7 in `tools`, 9 in `tools::files`), temp dirs under `std::env::temp_dir()` removed on drop: small file whole, exactly-limit file uncut, 64 MiB sparse file → 16384 bytes + `[truncated: 16384 of 67108864 bytes shown]`, invalid UTF-8 replaced, missing file (both tools), directory to `read_file`, sorted listing with `/`, empty dir, 250 entries → 200 + `[truncated: 50 more entries]`, unknown tool, bad JSON, empty arguments, char-boundary cut, schema shape.
- Gates: build, test, clippy, fmt, `cargo waos`, import check, `cargo waos-clippy` all pass.