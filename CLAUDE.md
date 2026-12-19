# CLAUDE.md

rig is a small agent harness in Rust. It gives a model a task, runs the tools the model
asks for, feeds the results back, and repeats until the model answers: the ReAct loop,
built from four parts (model, memory, tools, planning). It builds from one source for
macOS and for waos, an operating system in the browser (`wasm32-wasip1-threads`), and
reaches models through valet, a local proxy that holds the OpenRouter key, so rig holds
only a valet token. Its two defining properties: every run ends (runaway loops are
detected and stopped with a typed reason), and it is frugal with memory and storage.

## Document map

All documentation lives in `docs/`. At the root, only `README.md` and this file.

| Document | Holds |
|---|---|
| `docs/workflow.md` | The full milestone workflow; this file is the short version |
| `docs/PRD.md` | Goals, non-goals, requirements (R*), risks |
| `docs/PLAN.md` | Milestones in outline: goal, scope, exit criteria, decisions needed |
| `docs/architecture.md` | The design (the harness parts, the core loop, talking to valet) and the **decisions table** (D*, § 6) |
| `docs/waos.md` | How to build one program for macOS and waos: layout, config files, rules, checks |
| `docs/plan-template.md`, `docs/plans/mN.md` | One detailed plan per milestone |
| `docs/releasing.md`, `docs/CHANGELOG.md` | How a release is cut (`scripts/release.sh`); what changed in each version |
| `docs/spikes/` | Experiments run before a plan: question, code, results, verdict |
| The board (Knutpunkt) | One card per task, with status |

valet's own documents are in `/Users/karl/Projects/valet-proxy/docs/` (`PRD.md`,
`openapi.json`).

**Precedence:** `architecture.md` and the current milestone plan win over `PRD.md` and
`PLAN.md`.

**Settled decisions are not changed silently.** If one looks wrong or blocks the work,
stop and explain the problem and the trade-off. Only when Karl agrees does it change,
and then the decisions table and the affected section change in the same commit.

## Workflow (short)

Phases per milestone, in order. No tasks before an approved plan, no code before the tasks exist.

1. **Discuss and analyze** scope, risks and the decisions listed in `PLAN.md`. Bring a
   recommendation for each decision. Questions that need evidence get a spike in
   `docs/spikes/`. Record each settled decision in `architecture.md` § 6 at once.
2. **Write `docs/plans/mN.md`** from the template. Status `draft` → `approved` (Karl
   agrees, open questions empty) → `in progress` → `done`.
3. **Create one board card per `### T<k>`**, in dependency order. Write the board number
   back into the plan's table and the task header.
4. **Implement task by task** (below).
5. **Exit check:** every exit criterion holds, Karl has seen the demo, reader docs
   describe what was built. Then the plan is `done`, with a Log entry on the demo.

### Working a task

1. Read the card and its plan section. Claim it (`ongoing`, assigned to the agent).
2. Small steps; each builds and passes the tests. Run all gates before calling it done.
3. Update reader documentation in the same change as the code that outdates it, and add
   what a user will notice to `docs/CHANGELOG.md` under Unreleased.
4. **Hand checks:** don't drive a GUI to verify. Write a numbered script for Karl: exact
   steps, expected outcome per step, contrast with the old behaviour, the step most
   likely to fail. The task stays open until Karl confirms. Running rig in waos, and
   Chrome's permission prompts, are Karl's.
5. Done only when every acceptance criterion holds: tick boxes, add implementation
   notes, update the plan's task table, commit with `#<board number> done: …`.

When work shows a task is wrong or incomplete, change the plan section and the card
together, with a dated line in the plan's Log. Discoveries outside the current task get
their own card (Context starts `Not part of a milestone plan` and says where it came from).

## The board

Knutpunkt, through the `knutpunkt` skill's `kp` CLI run from this repo (it finds the
board by project path). Task files live in `docs/tasks/` and are committed; never edit
them by hand. If `kp where` finds no board, start it from the Knutpunkt checkout:
`java -jar build/knutpunkt-0.10.0.jar /Users/karl/Projects/rig/docs/tasks --port=8087 --project-path=/Users/karl/Projects/rig --title=rig`.

Card title `M<n>: <title>` (under ~70 characters). Categories: the milestone (`m0`, `m1`,
…, `spike`, or `standalone`) plus one area: `loop`, `guards`, `api`, `tools`, `memory`,
`planning`, `platform`, `cli`, `docs`.

Card body, house structure: `## Overview`, `## Context` (plan section, dependencies,
existing files and symbols, decisions still needed with a recommendation),
`## Requirements` (exact paths and symbols; what is out of scope), `## Acceptance Criteria`
(checkable; tests named; standard gates; labelled hand checks), `## Examples`.

## Commands

Run all of these before calling a task done:

```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo waos                      # the waos build: target/wasm32-wasip1-threads/release/rig.wasm
scripts/check-waos-imports.sh   # the waos binary's imports (docs/waos.md § 5)
scripts/check-waos-size.sh      # rig.wasm at most 512 KiB (D24)
cargo waos-clippy               # clippy for the waos target: native clippy never sees waos_impl.rs
```

The import check allows only `env.memory` (shared), `wasi_snapshot_preview1`, `waos_v0` and
`wasi`. The size check fails over 524 288 bytes.

Opt-in, against real valet (costs a few tokens; needs valet running and `RIG_API_KEY`):
`cargo test -- --ignored real_model`.

## Hard constraints

- **Every run ends.** No model call without the guards checked first; no wait, retry or
  read without a limit. A new loop or retry path gets a test that proves it stops.
- **The core is plain `std`** (D6): no async runtime, no sockets, no `std::process`.
  Everything WASI preview 1 lacks goes through the `Platform` trait. Native-only crates go
  under `cfg(not(target_os = "wasi"))`, `waos` under `cfg(target_os = "wasi")`.
- **Bounded memory.** Every input (response bodies, tool output, the history) has a cap.
  In waos, memory never shrinks once grown.
- **No provider key.** rig holds only a valet token; it never appears in output or logs.
- **The waos build calls `waos::link_startup()`.**
- **Tests never call a real model by default.** The real-model test is opt-in.
