# Spike: does the default model use an `update_plan` tool well?

Status: **done**, 2026-12-12. Run on macOS against real valet, model
`deepseek/deepseek-v4.1-flash-1017` (D8).

## Question

M3 gives the model a plan tool it may choose to use (D29–D34). A scripted fake model cannot
show whether a real one does. Does the default model:

1. leave the tool alone for a simple task, and use it for one with several parts;
2. keep the plan current, within the rules of D32;
3. do better with it, and at what cost?

## Code

A throwaway copy of rig at `33fc016` with a stateless `update_plan` (validates per D32,
answers `plan updated: 1 of 3 done`), offered only when `SPIKE_PLAN` is set, together with
this addition to the system prompt:

> For a task of about three steps or more, write a plan with update_plan first and keep it
> current: update it in the same reply as the next step's tool calls. Do not plan a simple
> task.

Three tasks on a fixture of five small Python files and a README, each run twice without
the tool and twice with it, `--yes=write`, no terminal (so `shell` is refused):

- **simple**: "What does the function area return for a circle? Look in shapes.py."
- **docs**: a `docs/<name>.md` per Python file, then an index, then a README section.
- **change**: rename a function everywhere, raise on a negative price, change the default
  currency, add a test, and list every change in `CHANGES.md`.

The fixture, the exact tasks and a runner for the finished rig are in
[`update-plan-tool/`](update-plan-tool/) (`run.sh RIG OUTDIR`), for the re-run in M3 T4.

## Results

Steps / tokens per run; 193 809 tokens in all.

| Task | Without, run 1 | Without, run 2 | With, run 1 | With, run 2 | Mean tokens |
|---|---|---|---|---|---|
| simple | 3 / 3 621 | 2 / 2 315 | 4 / 5 685 | 2 / 2 654 | 2 968 → 4 170 |
| docs | 7 / 19 016 | 6 / 15 125 | 9 / 23 895 | 8 / 23 278 | 17 071 → 23 587 (+38 %) |
| change | 5 / 12 689 | 10 / 26 154 | 11 / 30 826 | 10 / 28 551 | 19 422 → 29 689 (+53 %) |

- **When it plans:** never for *simple*, always for *docs* and *change* (plans of 3 to 6
  steps), each time after reading the files.
- **Keeping it current:** every plan ended fully done. In one run of four the plan was
  updated after each step; in the others several steps were ticked off at once.
- **Rules:** 1 of the 12 plan calls was refused: the first one of a run used the status
  `in_progress` instead of `active`. The model corrected it in the next reply.
- **Cost:** three of the four runs spent whole replies on the plan alone, 2 or 3 each,
  despite the prompt. At most 2 such replies came in a row (the refused call and its
  correction), under D31's limit of 5.
- **Quality:** no difference. Every run, with or without the tool, completed every part of
  its task, checked by reading the files (the generated tests were not run).

Two runs per case is a small sample: the two *change* runs without the tool differ by a
factor of two, so the percentages are rough.

## Verdict

The design of D29–D34 works with the default model: it plans when it should, keeps to the
rules and finishes its plans. On tasks this small a plan buys no better result and costs
about 40 to 50 % more tokens; what it gives is visible progress and, for a stopped run, the
list of what is left. Whether it helps on long tasks was not tested.

Two changes to the decisions followed, agreed by Karl on 2026-12-12:

- the status `in_progress` instead of `active` (D29, D32), the word the model reached for;
- a plan suggested for tasks of about five steps or more instead of three (D29).
