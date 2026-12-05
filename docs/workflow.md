# The milestone workflow: plans, a board, and agents

*A description of a workflow involving a human and one or more agents*

One person decides and an agent does most of the writing and implementing. Work moves through **milestones**, each with an approved **plan**. Every task in a plan becomes a card on a **Kanban board**. The plan holds the design, the board holds the status, and a small set of documents holds everything that must outlive a conversation.

The workflow exists because an agent starts every session with no memory. Everything it needs to pick up the work has to be written down, in a known place, in a form it can act on: what has been decided, what is being built, what "done" means for each piece, and how far it has got.

## 1. The documents

All documentation lives in `docs/`. At the repository root, only `README.md` and `CLAUDE.md` (the agent's entry point).

| Document                                              | Holds                                                                                                        | Changes                               |
| ----------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ | ------------------------------------- |
| `CLAUDE.md`                                           | How to work in this repo: the workflow, the document map, commands, conventions, hard constraints            | Rarely; when a rule is learned        |
| `docs/PRD.md`                                         | Goals, non-goals, requirements, risks                                                                        | Rarely                                |
| `docs/PLAN.md`                                        | The milestones in outline: goal, scope, exit criteria and the decisions each needs                           | When a milestone is added or reshaped |
| `docs/architecture.md`                                | The design, and the **decisions table**: every settled decision, with date, who agreed and what was rejected | Every time something is decided       |
| `docs/plan-template.md`, `docs/plans/mN.md`         | One detailed plan per milestone                                                                              | During its milestone                  |
| `docs/spikes/`                                        | Experiments run before a plan: question, code, results, verdict                                              | Once per spike                        |
| Topic documents (e.g. `security.md`, `hosting.md`, …) | Findings that need tracking across milestones, each mapped to the task that fixes it                         | When reviewed                         |
| **The board** (Knutpunkt)                             | One card per task: description, acceptance criteria, status (`planned`, `ongoing`, `done`)                   | Continuously                          |

**Precedence.** When two documents disagree, the architecture document and the current milestone plan win over the PRD and the outline. The decisions are what was actually agreed; the outline is what was guessed first.

**Settled decisions are not changed silently.** If one looks wrong or blocks the work, the agent stops and explains the problem and the trade-off. Only when the person agrees does it change, and then the decisions table and the affected section change in the same commit.

## 2. A milestone, phase by phase

The phases run in order. No tasks before an approved plan, no code before the tasks exist.

```mermaid
flowchart LR
  A["1 Discuss and analyze"] --> B["2 Detailed plan<br/>(draft → approved)"]
  B --> C["3 Break down into<br/>board tasks"]
  C --> D["4 Implement,<br/>task by task"]
  D --> E["5 Exit check<br/>(demo + docs)"]
  A -.->|"an open question<br/>needs evidence"| S["Spike"]
  S -.-> A
```

**1. Discuss and analyze.** The agent and the person go through the milestone's scope, its risks, and the decisions listed for it in the outline. The agent comes with a recommendation for each decision rather than a survey of options. When a question can only be answered by trying something (does the browser allow X, how fast is Y), run a **spike**: a small throwaway experiment with a written report in `docs/spikes/`. Every settled decision goes into the decisions table straight away.

**2. Write the detailed plan** `docs/plans/mN.md` from the template (`plan-template.md`):

- **Goal:** one or two sentences on what works at the end that did not before.
- **Decisions:** a table pointing into the architecture document.
- **Open questions:** must be empty before approval.
- **Design:** concrete material such as signatures, memory layouts, message formats, file layout and state machines. Code over prose.
- **Task breakdown:** a table (task, title, board number, depends on, status) and one `### T<k>` section per task.
- **Test plan**, **exit criteria**, and a dated **Log**.

The status goes `draft` → `approved` (once the person agrees and no questions remain) → `in progress` → `done`.

**3. Break the plan into board tasks.** Each `### T<k>` section becomes exactly one card, created in dependency order so the board's order matches the plan's. The board number is written back into the plan's table and the task's header line, so each can be found from the other.

**4. Implement, one task at a time,** in dependency order (see section 4).

**5. Exit check.** The milestone is done when:

- every exit criterion holds;
- the person has **seen the demo**, not just the tests;
- the reader documentation describes what was built: new building blocks explained, *(planned)* markers removed, every document's *Covers / Last updated* line moved to the milestone.

Only then is the plan set to `done`, with a final Log entry recording what the demo showed. Demos regularly find things the tests missed; those become tasks (section 5).

## 3. Writing a task

A task is written so that an agent with **no other context** can implement and verify it. The board's house structure:

```markdown
## Overview
What changes and why, in one or two sentences.

## Context
Plan: docs/plans/mN.md, section T<k>. Depends on #12, #13.
What exists already: files, symbols, earlier decisions, with exact paths.
Decisions still needed, each with a recommendation, marked "Decision needed before implementing".

## Requirements
- `path/to/file.rs`: add `function_name()` that …
- What is explicitly out of scope.

## Acceptance Criteria
- [ ] A test that checks a specific, observable behaviour.
- [ ] An end-to-end check, named by file.
- [ ] The standard gates: build, tests, linter, formatter.
- [ ] A hand check by <person>, if only a human can judge it.

## Examples
Expected output, a session transcript, a file layout.
```

- **Title:** `M<n>: <title>`, under about 70 characters. Categories: the milestone plus one area of the code.
- **Name things exactly:** file paths, symbols, commands, error messages. "Improve error handling" is not a task; "`open` of a directory returns `EISDIR`" is.
- **Make criteria checkable,** and push claims down into automated tests wherever possible. A hand check is reserved for what tests genuinely cannot reach (rendering, gestures, focus, how something feels), and is labelled as one.
- **State what stays unchanged** as well as what changes: the cases that must keep working are where regressions hide.

## 4. Working a task

1. Read the card and the linked plan section.
2. Claim it on the board (`ongoing`, assigned to the agent).
3. Implement in **small steps; each step builds and passes the tests.** Run the full gates (build, tests, linter, formatter, generated-code checks) before calling anything finished.
4. Update the reader documentation **in the same change** as any code that makes it outdated.
5. **Hand checks:** the agent does not drive a GUI to verify its own work. It writes a numbered verification script for the person, with:
   - exact steps;
   - the expected outcome of each step;
   - the contrast with the old behaviour;
   - which step is most likely to fail.

   The task stays open until the person confirms.
6. Mark it done only when **every** acceptance criterion holds. Tick the boxes on the card, add implementation notes (choices made, deviations), update the plan's task table, and commit. The commit message starts with the board number: `#100 done: …`.

**When the work shows a task is wrong or incomplete,** change the plan section and the card together: edit the card, or add a new one, and add a dated line to the plan's Log. *The plan is the design and the board is the status; they must not drift apart.*

## 5. Work outside milestones

Not everything fits a milestone. A demo finds a bug, a review finds a weakness, a hand check finds a missing shell feature. These become **standalone tasks** on the same board, written the same way, with a Context section that starts `Not part of a milestone plan` and says where the need came from (a date, a task, a review).

- **Reviews** (security, privacy, performance) produce a findings document: an ID per finding, its severity, and the task that fixes it. When a task closes a finding, the finding gets a dated *Fixed* line.
- **Decisions** made in standalone tasks still go into the decisions table. If the task changes an interface, it is blocked on the person's choice, and the card says so with a recommendation.
- **Small discoveries** during other work ("the shell does not support `VAR=x cmd`") get their own card at once, linked to related ones, rather than growing the current task.

## 6. Why it works

- **The agent's memory is the repository.** A new session reads `CLAUDE.md`, the plan and the card, and can continue. Nothing depends on a previous conversation.
- **Decisions are made once.** The decisions table stops the same question being reopened, and records why the alternative lost.
- **The plan and the board each have one job.** The plan is reviewed once as a whole; the board tracks progress without rewriting the design.
- **Tasks are small and self-contained,** so each can be implemented, verified and committed on its own, and a failure is local.
- **The human checkpoints are few and deliberate:** approving each decision, approving the plan, judging the hand checks and the exit demo. The rest is the agent's.
- **Documentation does not rot,** because updating it is part of the definition of done, both per change and per milestone.

## 7. Starting a new project

1. Create `CLAUDE.md` with:
   - a one-paragraph description of the project;
   - the document map (section 1);
   - the milestone workflow (sections 2–4, shortened);
   - the board instructions (tool, house structure, categories);
   - commands, conventions and hard constraints.
2. Write the PRD and the outline (`PLAN.md`), with goal, scope, exit criteria and the decisions each milestone needs.
3. Create `architecture.md` with an empty decisions table: decision, choice (with date and who agreed), and rejected alternatives.
4. Set up the board for the repository, with categories per milestone (`m0`, `m1`, …) and per area.
5. Start M0 at phase 1. Make M0 the smallest thing that proves the riskiest mechanism end to end.
6. Add the reader documentation at the first milestone exit, with an index and a rule for when it is updated.
