---
id: "01a5967f-b7af-484d-b8d9-9e6e32848088"
number: 6
title: "M0: tool registry with read_file and list_dir"
createdAt: "2026-12-05T23:39:38.313553Z"
updatedAt: "2026-12-06T16:09:48.768218Z"
assignees: []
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

- [ ] Unit tests in a temporary directory under `std::env::temp_dir()`: a small file is read whole; a 64 MiB sparse file (`File::set_len`) gives `tool_output` bytes and `[truncated: 16384 of 67108864 bytes shown]`.
- [ ] `list_dir` output is sorted with `/` on directories; 250 entries give 200 lines and `[truncated: 50 more entries]`.
- [ ] Unknown tool, bad JSON, and missing file each give their `error:` text.
- [ ] Each schema serializes to `{"type":"function","function":{"name","description","parameters"}}` with `parameters` a JSON Schema object requiring `path`.
- [ ] Standard gates and the waos build.