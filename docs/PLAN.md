# rig: milestone outline

*Last updated: 2026-12-06.*

The milestones in outline: goal, scope, exit criteria, and the decisions each still needs.
Each milestone gets a detailed plan in `plans/mN.md` (from
[`plan-template.md`](plan-template.md)) before any task is created. Settled decisions live in
[`architecture.md`](architecture.md) § 6, which wins over this outline.

The order follows the harness parts (`architecture.md` § 2): first the loop and its guards
with the smallest useful set of tools (M0), then tools that act (M1), then memory that lasts
(M2), then planning (M3). The guards come first because a runaway loop is the riskiest
mechanism (D7), and every later part makes runs longer.

## M0: a guarded loop, on both targets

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
- Two read-only tools.
- A scripted fake model server for tests, answering like valet (its error bodies and codes).
- Measuring peak memory and the waos binary's size, to set the budgets for later milestones.

**Exit criteria.**

- `cargo test` covers every stop reason against scripted runs of the fake model: a model
  that never stops, one that repeats the same call, one that stalls, one that finishes,
  and each class of API error.
- `cargo waos` builds, and the import check shows only `env.memory` (shared),
  `wasi_snapshot_preview1`, `waos_v0` and `wasi`.
- Demo, seen by Karl: the same task run through valet to an answer on macOS and in waos;
  a run with a tight limit (e.g. two steps) stopped with its stop reason printed.
- Peak memory and binary size measured on both targets and recorded in the plan's Log.

**Decisions needed** (each with a recommendation):

1. **Runaway detection.** Recommendation: hard limits (steps, tokens, time, history bytes)
   checked before every model call; repetition detected by hashing each tool call (name and
   normalised arguments) with its result, within a sliding window; a stall counter for
   replies with neither a tool call nor an answer. Whether repetition first injects a
   warning message or stops at once is decided in the plan.
2. **Testing without a real model.** Recommendation: a small fake server, run in-process by
   the tests, that replays scripted replies and returns valet's error bodies. One opt-in
   test against real valet.
3. **Streaming.** Recommendation: no streaming in M0; one request, one response per step.
4. **API error reactions.** Recommendation: the table in `architecture.md` § 4.
5. **Configuration.** Recommendation: environment variables `RIG_BASE_URL` (default
   `http://127.0.0.1:8080/v1`), `RIG_API_KEY` (the valet token) and `RIG_MODEL`.
6. **Interface.** Recommendation: one-shot, `rig "task"`, printing the answer on stdout and
   the stop reason on stderr with a non-zero exit code. A REPL is later (R14).
7. **Tools in M0.** Recommendation: `read_file` and `list_dir`, read-only, with capped output.
8. **Default model.** Settled: `deepseek/deepseek-v4.1-flash-1017` (D8).
9. **Memory and storage budgets.** Recommendation: set them from M0's measurements, unless
   Karl has numbers already.

## M1: tools that act *(outline)*

**Goal.** The agent can change things: run commands and write files, on both targets.

**Scope.** A shell tool (`std::process` on macOS, `waos::Command` in waos); `write_file`;
caps on tool output and run time; how dangerous actions are confirmed or limited.

**Decisions needed.** Which tools; confirmation before actions with side effects; per-tool
time and output limits.

## M2: memory that lasts *(outline)*

**Goal.** Long runs stay within the memory budget, and a session can be saved and resumed.

**Scope.** Trimming or compacting the history within a byte budget; sessions persisted
under `/home` in waos (which survives a reload; `/tmp` does not), with a size limit.

**Decisions needed.** Trimming versus summarising; the session file format; where sessions
live on macOS.

## M3: planning *(outline)*

**Goal.** The agent breaks a task into steps and tracks them, the fourth harness part.

**Scope.** To be designed. Candidates: a plan tool the model writes and updates, or a
separate planning step before the loop.

**Decisions needed.** What planning means in rig; how it interacts with the guards
(a plan's steps versus the step limit).

## Later, unscheduled

- Streamed replies (R13); an interactive mode (R14).
