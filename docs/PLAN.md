# rig: milestone outline

*Last updated: 2026-12-13.*

The milestones in outline: goal, scope, exit criteria, and the decisions each still needs.
Each milestone gets a detailed plan in `plans/mN.md` (from
[`plan-template.md`](plan-template.md)) before any task is created. Settled decisions live in
[`architecture.md`](architecture.md) § 6, which wins over this outline.

The order follows the harness parts (`architecture.md` § 2): first the loop and its guards
with the smallest useful set of tools (M0), then tools that act (M1), then memory that lasts
(M2), then planning (M3), then an interactive mode (M4). The guards come first because a runaway loop is the riskiest
mechanism (D7), and every later part makes runs longer.

## M0: a guarded loop, on both targets

*Done 2026-12-08: [`plans/m0.md`](plans/m0.md).*

**Goal.** rig runs a task through the ReAct loop to an answer, on macOS and in waos, and
a loop that does not finish is stopped with a typed reason instead of spending tokens.

**Scope.**

- The project skeleton from [`waos.md`](waos.md): `rust-toolchain.toml`, `.cargo/config.toml`
  (with the `cargo waos` alias), the `Platform` trait with native (`ureq`) and waos
  (`waos::net`) implementations.
- Configuration from the environment: base URL, valet token, model.
- The loop of `architecture.md` § 3, with several tool calls per reply.
- All guards: steps, tokens, wall-clock time, history size, repetition, stalls; typed stop
  reasons.
- API error handling as in `architecture.md` § 4.
- Three tools: `read_file` and `list_dir` (read-only), and `shell`, which asks for y/n
  before each command and kills a command that runs past its timeout (D15–D17).
- A scripted fake model server for tests, answering like valet (its error bodies and codes).
- Measuring peak memory and the waos binary's size, to set the budgets for later milestones.

**Exit criteria.**

- `cargo test` covers every stop reason against scripted runs of the fake model: a model
  that never stops, one that repeats the same call, one that stalls, one that finishes,
  and each class of API error.
- `cargo waos` builds, and the import check shows only `env.memory` (shared),
  `wasi_snapshot_preview1`, `waos_v0` and `wasi`.
- Demo, seen by Karl: the same task run through valet to an answer on macOS and in waos;
  a run with a tight limit (e.g. two steps) stopped with its stop reason printed; a shell
  command asked for, refused, and the refusal seen by the model.
- Peak memory and binary size measured on both targets and recorded in the plan's Log.

**Decisions.** All settled on 2026-12-06 and recorded in `architecture.md` § 6: runaway
detection (D9), testing with a scripted fake server (D10), no streaming (D11), API error
reactions (D12), configuration from `RIG_*` variables (D13), one-shot interface (D14),
tools `read_file`, `list_dir` and `shell` (D15), confirmation before each shell command
(D16), `<shell> -c` input (D17: `/bin/sh` on macOS, `/bin/hush` in waos), budgets from measurements (D18), default model (D8).

## M1: tools that act

*Done 2026-12-10: [`plans/m1.md`](plans/m1.md).*

**Goal.** The agent can change files, and runs that should not stop for a prompt can still
be made safe.

**Scope.** `write_file` (and perhaps an edit tool); a policy for actions with side effects
beyond M0's per-command y/n (D16), such as allowed commands or a non-interactive mode.

**Decisions.** Settled on 2026-12-08 and recorded in `architecture.md` § 6: `write_file`
and `edit_file` (D19), writes only under the working directory and never under `.git`
(D20), a prompt with a preview for file changes (D21), `--yes=<tools>` to run without
prompts (D22, D16), limits on the file tools (D23), and the memory and size budgets (D24).

## M2: memory that lasts

*Done 2026-12-11: [`plans/m2.md`](plans/m2.md).*

**Goal.** Long runs stay within the memory budget, and a session can be saved and resumed.

**Scope.** Trimming or compacting the history within a byte budget; sessions persisted
under `/home` in waos (which survives a reload; `/tmp` does not), with a size limit.

**Decisions.** Settled on 2026-12-10 and recorded in `architecture.md` § 6: trimming old
tool results, no summarising (D25); one JSON file per session, rewritten after every step
(D26); `$HOME/.local/state/rig/sessions` on both targets (D27); `--session NAME`, opt-in
(D28).

## M3: planning

*Done 2026-12-12: [`plans/m3.md`](plans/m3.md).*

**Goal.** For a task with several parts the model writes a short plan and keeps it current
while it works; the user sees the progress, and a run that stops early shows what was left.

**Scope.** The `update_plan` tool, its display on stderr, and the guard on replies that only
update the plan.

**Decisions.** Settled on 2026-12-12 and recorded in `architecture.md` § 6: a tool the model
chooses to use (D29), the plan kept in the history only (D30), no effect on the limits and a
stop after plan-only replies (D31), limits on a plan (D32), unfinished steps at the answer
(D33), shown but not approved (D34). Tried on the default model in a
[spike](spikes/update-plan-tool.md).

## M4: an interactive mode

*Done 2026-12-13: [`plans/m4.md`](plans/m4.md).*

**Goal.** `rig` without a task takes one task after another in the same conversation (R14),
and every task still ends in an answer or a stated stop.

**Scope.** Reading tasks from the terminal, one history across them, stopping a running task
without leaving rig, and y/N questions that earlier input cannot answer. Streamed replies are
not in it, but its design leaves room for them (D40).

**Exit criteria.**

- A follow-up task uses what an earlier one found, on both targets.
- After a guard's stop or an interrupt the next task runs, and the history is a valid
  conversation.
- Nothing typed or pasted before a y/N question answers it: shown by a test on macOS and by
  hand in waos.
- `rig "task"` behaves as before, except that earlier input no longer answers its questions.
- D24's budgets hold, with peak memory measured after several tasks in one process.

**Decisions.** Settled on 2026-12-12 and 2026-12-13, after a
[spike](spikes/interactive-terminal.md): D35–D46. Detailed plan:
[`plans/m4.md`](plans/m4.md).

## Later, unscheduled

- Streamed replies (R13).
- A line editor for the interactive mode (D39, D46).
  - **Why it would be needed.** Until Enter is pressed, the line belongs to the terminal and
    not to rig. The terminal decides its length (1 023 bytes on macOS; past that even Enter is
    refused), offers only Backspace and Ctrl-U, prints `^[[D` for an arrow key, and does not
    say whether text was typed or pasted. Lifting any of these means switching the terminal's
    line mode off, and then rig must do all of it: read each key, keep the line, draw it.
  - **How hard.** Reading keys and keeping the line is easy, and waos has the calls
    (`waos::tty::set_attributes`). The work is in the rest: redrawing a line that wraps over
    several rows; characters that are two columns wide or combine; a window that changes size;
    marking pastes (bracketed paste); and giving the terminal back in order after every way
    out, Ctrl-C and a panic included.
  - **The choice** (D47): `waos-line`, a crate of our own in the waos repository, shared with
    waos's shell. It is planned there as card #114. `rustyline`, `reedline` and `crossterm` do
    not build for waos. `noline` does, but a spike (`docs/spikes/line-editing.md` in waos)
    showed that it draws wide characters and a prompt that is not ASCII wrongly, and cannot
    follow a window that changes size.
  - **Estimate.** With `waos-line` done, rig's part is using it. Binary size needs watching:
    34 973 bytes of D24's budget are left after M4, and `noline` with its glue took about
    33 KB in the spike. The size of `waos-line` is not known yet.
- Stripping the function names from `rig.wasm`, an option if D24's 512 KiB gets tight. Measured
  on 2026-12-13, after #35: 399 039 bytes instead of 489 315. `strip = true` in the release
  profile should do it. The cost: stack traces in waos show function numbers, not names.
