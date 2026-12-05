# M<n> — <name>: detailed plan

*Status: draft | approved | in progress | done. Last updated: YYYY-MM-DD.*

- Outline: [`../PLAN.md`](../PLAN.md) (section M<n>)
- Design and decisions: [`../architecture.md`](../architecture.md)
- Specs: <links to any milestone spec, if there is one>

## Goal

One or two sentences: what works at the end of this milestone that did not before.

## Decisions

Settled during "discuss and analyze". Each one is also recorded in `architecture.md`.

| Decision | Choice | Recorded in |
|---|---|---|
| | | `architecture.md` § … |

## Open questions

Must be empty before the status becomes `approved`.

## Design

Concrete material the tasks rely on: for example call signatures, types, message formats, module and file layout, state machines. Prefer code blocks over prose.

## Task breakdown

| Task | Title | Board | Depends on | Status |
|---|---|---|---|---|
| T1 | M<n>: … | #— | — | planned |
| T2 | M<n>: … | #— | T1 | planned |

Each `### T<k>` section below becomes exactly one Knutpunkt task (see "The board" in `CLAUDE.md`). Write each one so an agent with no other context can implement and verify it: absolute repo paths, exact symbols, one objective, testable criteria.

### T1 — <title>

*Categories: m<n>, <area> · Priority: medium · Depends on: — · Board: #—*

#### Overview

What this task changes and why, in one or two sentences.

#### Requirements

- `path/to/file.rs` — add `function_name()` that …
- …

#### Acceptance Criteria

- [ ] …
- [ ] `cargo test` passes with a new test covering …

#### Examples

Optional: code snippets, expected output, file layout.

### T2 — <title>

…

## Test plan

`cargo test` coverage, the checks of the waos build, and the manual demo steps for the exit check.

## Exit criteria

Copied from `PLAN.md` for this milestone, plus anything the plan adds.


## Log

Dated notes on scope changes, decisions taken during implementation, and anything that made the board and this plan change.
