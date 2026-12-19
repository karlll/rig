---
id: "adf90687-b1b5-4f57-9395-d7c01fc54a75"
number: 41
title: "Release script, changelog and rig --version"
createdAt: "2026-12-19T18:39:05.677125Z"
updatedAt: "2026-12-19T18:42:00.671853Z"
assignees:
- "Claude Code"
categories:
- "standalone"
- "cli"
priority: "medium"
order: 10
---

## Overview

A script that cuts a rig release: checks, version, changelog, commit, tag, and with `--push`
a GitHub release with binaries for macOS and waos.

## Context

Not part of a milestone plan. Asked for by Karl on 2026-12-19, modelled on
`scripts/release.sh` in waos. `.herald.json` already links to `releases/tag/{tag}`.

Decided by Karl on 2026-12-19: the first release is 0.4.0 (the minor version follows the
milestone), the licence is MIT, and both binaries are published, the macOS one unsigned and
for arm64 only. Built locally, not in CI, since the waos dependency is a private repository.

Related: #40. The release runs `cargo test`, so that flaky test also stops releases.

Repository root: `/Users/karl/Projects/rig`. Standard gates: the commands in `CLAUDE.md`.

## Requirements

- `scripts/release.sh <X.Y.Z[-rc.N]> [--push]` and `--check [<tag>]`. Without `--push` nothing
  leaves the machine. A failure puts the version files back.
- Assets: `rig.wasm`, a macOS arm64 archive, `SHA256SUMS`. No path from the build machine's
  home directory in the binaries.
- `docs/CHANGELOG.md` (Keep a Changelog), `LICENSE`, `license` in `Cargo.toml`.
- `src/main.rs`: `rig --version` and `-V` print `rig <version>`.
- `docs/releasing.md`, `README.md`, `CLAUDE.md`, and the decisions in `docs/architecture.md` § 6.
- Out of scope: cutting or pushing a release; CI; signing; running herald.

## Acceptance Criteria

- [x] Unit and `tests/cli.rs` tests for `--version`, without `RIG_API_KEY`.
- [x] In a scratch clone with a local origin, 0.4.0 is committed and tagged, the assets exist
      and their checksums match, and the binary says `rig 0.4.0`.
- [x] In the same clone each refusal is shown: wrong branch, changed tree, behind origin,
      existing tag, version not greater, empty Unreleased; and a failed gate restores the files.
- [x] The standard gates.

## Examples

```
scripts/release.sh 0.4.0          # check, commit, tag; nothing pushed
scripts/release.sh 0.4.0 --push   # and push, and create the GitHub release
```

## Implementation Notes

- The gates were run by the script itself, twice, in a scratch clone with the same sources
  and a local bare origin: 0.4.0 without `--push`, then 0.4.1-rc.1 with `--push` and a stub in
  place of `gh` that failed. A real `gh release create` has not been run.
- The flags for path remapping go through `cargo --config`, which adds to those in
  `.cargo/config.toml`; `RUSTFLAGS` would replace them and lose `--max-memory`.
- `rig.wasm` is 489 910 bytes, of 524 288 allowed. A release takes about a minute.
- `--check` fails until the first release: the changelog has no section for 0.1.0.
- Decisions D48 and D49.