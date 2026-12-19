# Changelog

All notable changes to rig. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). Before 1.0.0 the minor version
follows the milestone (`0.4.x` is M4, see [`PLAN.md`](PLAN.md)).

Add an entry under Unreleased in the same change as the code. `scripts/release.sh` turns that
section into the new version's, and it becomes the text of the GitHub release
([`releasing.md`](releasing.md)).

## [Unreleased]

## [0.4.0] - 2026-12-19

The first release, for macOS (arm64) and waos.

### Added

- `rig "task"` runs one task with a model reached through the valet proxy and prints the
  answer. `rig` alone prompts for one task after another in the same conversation.
- Tools for the model: `read_file`, `list_dir`, `write_file`, `edit_file`, `shell`, and
  `update_plan` for longer tasks. Shell commands and file changes are asked about first;
  `--yes=KINDS` allows them without asking.
- Every run ends: limits on steps, tokens, time and history size, and detection of repeated
  tool calls and stalled replies. Each stop has a stated reason and an exit code.
- `--session NAME` keeps a conversation and continues it in the next run.
- Old tool results are trimmed, so that long runs fit.
- Ctrl-C stops the task and any command it is running.
- `--stats` prints steps, tokens, time, history size and peak memory.
- `--version` prints rig's version.

[Unreleased]: https://github.com/karlll/rig/compare/v0.4.0...HEAD
[0.4.0]: https://github.com/karlll/rig/releases/tag/v0.4.0
