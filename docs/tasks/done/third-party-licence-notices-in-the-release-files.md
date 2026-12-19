---
id: "66333e55-7c1c-4507-8120-141831e8fae3"
number: 42
title: "Third-party licence notices in the release files"
createdAt: "2026-12-19T18:49:19.692859Z"
updatedAt: "2026-12-19T18:51:07.138351Z"
assignees:
- "Claude Code"
categories:
- "standalone"
- "docs"
priority: "medium"
order: 10
---

## Overview

Publish the licence notices of everything compiled into rig's binaries with each release.

## Context

Not part of a milestone plan. Found on 2026-12-19 while working on #41: the release files held
only rig's own licence, while most dependencies ask for theirs to come with binaries.
Asked for by Karl the same day, before 0.4.0.

Repository root: `/Users/karl/Projects/rig`. Standard gates: the commands in `CLAUDE.md`.

## Requirements

- `scripts/third-party-notices.py` writes the notices for both targets: the crates linked into
  them (no build dependencies or procedural macros), Rust's standard library, and wasi-libc.
- It fails when a crate has no licence text, so a new dependency cannot slip through.
- `scripts/release.sh` puts `THIRD-PARTY-NOTICES.txt` in the macOS archive and beside
  `rig.wasm`, with its checksum. `docs/releasing.md` and `README.md` say so.
- Out of scope: changing which licences are acceptable.

## Acceptance Criteria

- [x] Every crate of `cargo tree` for both targets is in the file.
- [x] A crate without a licence text makes the script fail.
- [x] A release in a scratch clone has the file in the archive and as an asset.
- [x] The standard gates.

## Implementation Notes

- The gates ran inside `scripts/release.sh 0.4.0 --push`, in a scratch clone with a local
  origin and a stub in place of `gh`.
- Rust's own notices leave out `addr2line`, `adler2`, `miniz_oxide`, `object` and the text of
  `compiler_builtins`, and the toolchain ships wasi-libc and libunwind without licences. Their
  texts are in `scripts/notices/`, kept by hand; compare them when the toolchain changes.
- The script fails for a linked crate, or a crate shipped with the standard library, that has
  no text. Both were tried.