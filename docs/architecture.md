# rig: architecture and decisions

*Covers: M0 to M4. Last updated: 2026-12-14.*

This document holds the design and every settled decision. When it disagrees with
[`PRD.md`](PRD.md) or [`PLAN.md`](PLAN.md), this document and the current milestone plan
win. Parts not yet built are marked *(planned)*.

## 1. Shape

rig is one Rust program, built for two targets from the same source (D1, D6): natively for
macOS, and as a WebAssembly program for waos, an operating system in the browser. It
talks to a model through valet, a local proxy that holds the OpenRouter key (D2).

```mermaid
flowchart LR
  subgraph rig["rig (one binary per target)"]
    core["core: the loop, guards,<br/>memory, tools, API types<br/>(plain std)"]
    plat["Platform trait<br/>native: ureq · waos: waos::net"]
    core --> plat
  end
  plat -->|"Bearer valet token<br/>http://127.0.0.1:8080/v1"| valet["valet"]
  valet -->|"Bearer OpenRouter key"| or["OpenRouter"]
```

## 2. The harness: four parts

An agent harness has four parts (D5). rig builds them in this order, so the loop and its
guards exist before anything that makes a run longer or more expensive.

| Part | What it is | In rig | Milestone |
|---|---|---|---|
| **Model** | The LLM that reasons and chooses the next action | An OpenAI-compatible chat-completions client behind the `Platform` trait, reached through valet | M0 |
| **Memory** | What the model sees of the run so far | The conversation history: user, assistant and tool messages, held in memory with a size limit; above a target, old tool results are trimmed to a stub (D25). With `--session NAME` it is saved to a file after every step and the next run continues it (D26–D28). In the interactive mode one history holds all the tasks (D36, § 3.3) | M0 (bounded history), M2 (trimming, sessions) |
| **Tools** | Actions the harness carries out for the model | A registry of tools, each with a JSON schema the model sees and a function the harness runs | M0 (`read_file`, `list_dir`, `shell`), M1 (`write_file`, `edit_file`), M3 (`update_plan`) |
| **Planning** | Breaking a task into steps and tracking them | A tool, `update_plan`, that the model may use to write its plan and keep it current; the plan lives in the history and changes no limit. Each update, and what is left when a run ends, is shown on stderr (D29–D34) | M3 |

## 3. The core loop

### 3.1 The model: Reason, Act, Observe

rig's loop follows ReAct (Yao et al., *ReAct: Synergizing Reasoning and Acting in Language
Models*, <https://arxiv.org/html/2210.03629v3#S2>).

On every turn of the loop the model first reasons about what to do next, then the harness
carries out that action, and the model observes what the action led to. This repeats until
the model decides it has gathered enough to answer.

Each step:

- **Reason:** the model thinks about the next best step to take.
- **Call a tool:** it outputs a tool call, which the harness executes.
- **Observe:** the tool's output is added to its memory.

The reference pseudocode (Karl's overview, D5):

```
function RUN(user_input):
    append to memory: role = "user", content = user_input

    repeat up to MAX_STEPS times:
        answer = STEP()
        if answer exists:
            return answer

function STEP():
    # Ask the model what to do next, given the conversation so far
    response = LLM.generate(conversation history, available tool schemas)

    # Record the model's reply (and any tool call it requested)
    append to memory: role = "assistant", content = response.content, tool call = response.tool_call

    # Finished? Hand back the final answer
    if response signals "done":
        return response.content

    # Otherwise run the requested tool
    result = run tool described in response

    # Turn the tool's output into a message the model can read
    (role, observation) = format result as observation

    append to memory: role, observation

    return nothing   # caller loops and calls STEP() again
```

### 3.2 What rig adds to it (D9)

The pseudocode is the shape of the loop. rig keeps that shape and makes five points
explicit, because the riskiest part of the project is a loop that never stops (D7):

1. **"Done" is a reply without tool calls.** In the chat-completions API the model signals
   that it is finished by answering with no `tool_calls` (`finish_reason: "stop"`).
2. **A reply may hold several tool calls.** Each one runs, in order, and each result goes
   into memory as its own `tool` message carrying the call's `tool_call_id`. When a
   guard trips on one of them, the calls after it are not run, but still get a result
   (`error: not run, the run was stopped`), so the history stays a valid conversation.
3. **Running out of steps is an outcome, not "nothing".** `RUN` returns either an answer
   or a typed reason for stopping. `MAX_STEPS` is one of several guards.
4. **Guards are checked at fixed points in every step**, not only by counting steps:
   - before each model call, and before and after each tool call: the user's interrupt
     (`Interrupt`, D41). It also ends a model call, a wait and a running command at once;
   - before each model call: steps, tokens used (from the API's `usage`), wall-clock
     time, and the size of the history. Just before these checks, a history over
     `history_target` has its oldest tool results replaced by a stub naming their size,
     the last `keep_results` kept whole (D25, `History::trim`), so `HistoryLimit` is
     reached only when trimming cannot keep up;
   - after each reply: a reply with neither a tool call nor an answer counts as a stall;
   - after a reply's tool calls: 5 replies in a row that call nothing but `update_plan`
     count as a stall too (D31, `PlanOnly`). Only a call to another tool resets the
     count;
   - after each tool call: the same call with the same result, repeated within a window,
     counts as repetition.
5. **Errors from the model API are classified.** Some end the run, some are waited out,
   some are retried a bounded number of times (see § 4).

A run works on a history that its caller owns: empty, a session loaded by `main.rs` before
the loop (`Session::load`, size-checked, D26), or what earlier runs of the same conversation
left (D36). However a run ends, the history stays a valid conversation, so the next run can go
on from it. Its system message is replaced by the current
prompt, then the task is appended (D28). After every step, once the step's messages are
all in the history (the assistant reply and every tool result, the answer, or the stop),
the loop calls a save hook, and once more before it returns, so a session file always
holds a valid conversation and an interrupt loses at most the step in progress. With
`--session` the hook is `Session::save`, an atomic rewrite of the whole file; without it,
the hook does nothing. A failed save is reported (`Event::SaveFailed`) and the run goes
on: the work in the working directory matters more than its record.

The outcome type (`Outcome`, `StopReason` and the loop are in `src/agent.rs`, the guards
that produce the stops in `src/guards.rs`):

```rust
pub enum Outcome {
    Answer(String),
    Stopped(StopReason),
}

pub enum StopReason {
    StepLimit { steps: u32 },
    TokenLimit { used: u64, limit: u64 },
    TimeLimit { elapsed: Duration },
    HistoryLimit { bytes: usize, limit: usize },
    Repetition { tool: String, count: u32 },
    Stalled { replies: u32, kind: StallKind }, // Empty, or PlanOnly (D31)
    Interrupted, // by the user (D41)
    Api(ApiError), // a refusal that retrying cannot fix: 401, 402, 403
}
```

### 3.3 Several tasks: the interactive mode

`rig` without a task, on a terminal, prompts for one task after another (D35). The loop of
§ 3.1 does not change: `src/interactive.rs` reads a task, calls `Agent::run` on the history
the tasks before it left, and prompts again, whether the task ended in an answer or a stop
(D37).

- **Limits.** Every run makes its guards anew, and the write budget starts over. Only the
  history carries on. After a `HistoryLimit` stop no further task is run, since each attempt
  would add its text to the history (D44).
- **The interrupt** (`src/interrupt.rs`) is a flag. The first Ctrl-C raises it and restores
  the signal's default action, so a second one ends rig even if rig hangs (D41). It is set up
  again before each prompt. `rig "task"` sets it up once, before the run, and ends with exit
  code 130 after an interrupt: a running command is in a process group of its own, which
  the terminal's signal does not reach, so rig has to live long enough to kill it (D16).
- **Waiting.** The main thread never waits in one piece. A model call runs on a thread of its
  own (`wait_for`), while the main thread looks for the result, the flag and the timeout at
  least every 20 ms. An interrupted call is abandoned, not cancelled: its thread keeps 0.5
  to 1 MiB until the call ends (on macOS at most `call_timeout`, 120 s).
- **Reading the terminal** (`src/platform/terminal.rs`) goes past `io::stdin()`, whose buffer
  would hide what has been typed. Lines that arrive together are one task (D43), and
  everything typed before a y/N question is discarded (D42), in `rig "task"` too.

## 4. Talking to the model: valet

rig sends OpenAI-style chat-completion requests to valet (D2). valet's own documents are
in the valet-proxy repository: `docs/PRD.md` and `docs/openapi.json`. What rig depends on:

- **Address:** `http://127.0.0.1:8080/v1` by default. Use the address, never `localhost`:
  the name can resolve to `::1`, and a browser treats the two as different origins.
- **Credential:** a valet proxy token as the bearer token. rig never holds the OpenRouter
  key.
- **From waos** the call is the browser's `fetch`, through `waos::net`. valet answers CORS
  for the waos origins in its config, on error responses too, so an error reaches rig as a
  status and a body, not as a network failure (valet spike S1, 2026-12-03). The first call
  from `https://waos.computer` triggers Chrome's "Loopback network" permission prompt; a
  blocked permission looks like a stopped proxy (`ConnectionRefused`).
- **Request rules:** `model` is required and must be on the token's allowlist; tools must
  be of type `function`; the body is at most 4 MiB.
- **Errors:** valet's own are `{"error": {"message", "type", "code"}}`; any other status is
  OpenRouter's, passed through.

Handling (D12; `src/client.rs`, `ModelClient::call`):

| Response | rig's reaction |
|---|---|
| 401; 403 `model_not_allowed`, `extra_not_allowed`, `origin_not_allowed`; 402 (out of credit) | Stop with `StopReason::Api`; retrying cannot help |
| 429 | Wait for `retry-after`; the wait counts against the time limit |
| 502, 504, a dropped connection | A few retries with backoff, then stop |
| 400, 413 | Stop: the request rig built is wrong, or the history is too large |

Every attempt and every wait is bounded by the run's deadline: an attempt's timeout is
`min(call_timeout, time left)`, no attempt starts once the deadline has passed, and a
backoff (1 s, then 4 s) or 429 wait (`retry-after`, else 5 s) is cut short at the deadline.
Connection refused, a 200 that does not parse, and a body over `max_response` are returned
at once. Each wait is reported as `Event::Retry`.

**Layers of spend protection.** rig's guards come first. Behind them are valet's per-token
rate limit, and OpenRouter's credit limit on the key. The outer layers are backstops; rig's
guards are the ones meant to fire.

## 5. Code layout

As in [`waos.md`](waos.md) § 2: one crate, a library and a binary, a core that is plain
`std`, and the few operations WASI preview 1 lacks (HTTP, running commands, peak memory)
behind the `platform` module, chosen with `cfg(target_os = "wasi")` (D6). Everything
outside `src/platform/` and `src/main.rs` is plain `std`.

```
src/
  main.rs            # the CLI: flags (--yes, --session), Config::from_env, loading the session, building the agent; Runner, which runs one task with its save hook and output; the Policy around the terminal Confirm; exit codes
  interactive.rs     # `rig` without a task: the prompt loop (D35)
  show.rs            # every line rig prints: events, stops, plans, stats, the previews before a question
  lib.rs             # the modules below, public so the tests can use them
  config.rs          # Config (RIG_* variables), Limits and their defaults
  api.rs             # chat-completion types; ApiError and its classification
  interrupt.rs       # Interrupt: the flag Ctrl-C raises (D41)
  client.rs          # ModelClient: one model call with deadline, body cap, retries, 429 waits
  history.rs         # History: the messages and their serialized size; trim (D25)
  guards.rs          # Budget (steps, tokens, time, history), Repetition, Stall, PlanOnly
  agent.rs           # Agent::run, the loop of § 3, from a starting history with a save hook; Outcome, StopReason, Event, Stats
  session.rs         # SessionName, session_dir, Session::load and save: the session files (D26, D27)
  tools/
    mod.rs           # Tool trait, Registry (dispatch, the cap on each result)
    confirm.rs       # Request, Confirm, Decision; Grants and Policy (--yes); the decline and cannot-ask texts
    files.rs         # read_file, list_dir
    plan.rs          # update_plan; Plan and its rules (D32)
    paths.rs         # Root::resolve_for_write: where the file tools may write (D20)
    shell.rs         # shell
    write.rs         # write_file, edit_file; WriteBudget, write_atomic and write_atomic_path
  platform/
    mod.rs           # trait Platform, its types, CTRL_C, catch_interrupt, pause and wait_for (waits an interrupt can end), supervise (timeouts, capped readers), the cfg switch
    terminal.rs      # the Keyboard trait; read_task (a paste is one task, D43), read_answer (earlier input is discarded, D42)
    native.rs        # macOS: ureq, std::process + libc (waitid, kill, getrusage), the terminal (poll, tcflush, termios)
    waos_impl.rs     # waos: waos::net, waos::Command, waos::signal, waos::tty
tests/
  common/mod.rs      # FakeModel: a scripted chat-completions server on 127.0.0.1
  client.rs scenarios.rs cli.rs platform_native.rs fake_model.rs
  interactive.rs     # rig in a pseudo-terminal (macOS)
  real_model.rs      # #[ignore]: one run against real valet
scripts/
  check-waos-imports.sh
  check-waos-size.sh # rig.wasm within D24's 512 KiB
```

## 6. Decisions

Every settled decision, with the date and who agreed. Change one only as `CLAUDE.md`
describes: explain, get Karl's agreement, and change this table and the affected section
in the same commit.

| ID | Decision | Choice (date, who agreed) | Rejected alternatives |
|---|---|---|---|
| D1 | Language and targets | Rust. Two targets: macOS (native) and waos (`wasm32-wasip1-threads`). 2026-12-05, Karl | Browser wasm in general (`wasm32-unknown-unknown`) or generic WASI: the wasm target is specifically waos |
| D2 | How rig reaches a model | An OpenRouter-compatible (OpenAI-style) chat-completions API, called through valet. rig holds only a valet token. 2026-12-06, Karl | Calling OpenRouter directly: the key would sit in the agent's environment, and in waos in the browser |
| D3 | Voice input | Voice-to-text input from the user is a non-goal. 2026-12-05, Karl | — |
| D4 | Resource use | rig must run where memory and storage are limited, and be frugal with both. Concrete budgets to be set (`PLAN.md`, M0). 2026-12-05, Karl | — |
| D5 | Harness structure | Four parts (Model, Memory, Tools, Planning) and the ReAct loop of § 3.1. 2026-12-06, Karl (his overview) | — |
| D6 | Code structure | One crate; a core that is plain `std`; one `Platform` trait for what WASI preview 1 lacks; target chosen with `cfg(target_os = "wasi")`; synchronous, no async runtime ([`waos.md`](waos.md)). Follows from D1, 2026-12-06 | An async core (tokio and similar do not build for the waos target); a Cargo feature per target (it can be forgotten; the target already says which build it is) |
| D7 | The riskiest mechanism | A model loop that never stops and keeps spending tokens. M0 proves that rig detects and stops it. 2026-12-05, Karl | — |
| D8 | Default model | `deepseek/deepseek-v4.1-flash-1017`; the valet token for rig must allow it. 2026-12-06, Karl | — |
| D9 | Runaway detection | Hard limits checked before every model call: steps, tokens (from `usage`), wall-clock time, history bytes. Repetition: the same tool call (name and normalised arguments) with the same result, repeated within a sliding window. Stalls: replies with neither a tool call nor an answer, counted. Every stop has a typed `StopReason` (§ 3.2). 2026-12-06, Karl | Hard limits only (a looping agent spends its whole budget before it is stopped); warning the model before stopping on repetition (more state for a first version) |
| D10 | Testing the loop | A scripted fake model server, run in-process by the tests: it replays scripted replies (never stops, repeats, stalls, finishes) and returns valet's error bodies and codes. One opt-in test against real valet. 2026-12-06, Karl | A fake `Platform` with no HTTP (leaves the native HTTP path untested); both |
| D11 | Streaming in M0 | None: one request and one complete response per step. Streaming is R13, later. 2026-12-06, Karl | Streaming in M0 (more parsing and buffering; does not help prove D7) |
| D12 | API error reactions | Classified, as in the table in § 4: stop on 400, 401, 402, 403, 413; wait out 429 per `retry-after`, counted against the time limit; retry 502, 504 and dropped connections a bounded number of times with backoff, then stop. 2026-12-06, Karl | Stopping on any error (a transient 502 or a rate limit would end a run that could continue) |
| D13 | Configuration | Environment variables: `RIG_BASE_URL` (default `http://127.0.0.1:8080/v1`), `RIG_API_KEY` (the valet token, required), `RIG_MODEL` (default D8). 2026-12-06, Karl | `OPENAI_*` names (could pick up a key meant for something else); a config file as well (more to build in M0) |
| D14 | Interface in M0 | One-shot: `rig "task"`. The answer goes to stdout; a stop reason to stderr, with a non-zero exit code. A REPL is later (R14). 2026-12-06, Karl | A REPL in M0 as well |
| D15 | Tools in M0 | `read_file` and `list_dir` (read-only, output capped), and `shell` (D16, D17). 2026-12-06, Karl | Read-only tools only (recommended, but Karl chose to include the shell); a single trivial tool |
| D16 | Shell tool safety | rig prints each command and asks for y/n on the terminal before running it; this is the default, and only `--yes=shell` (D22), given for one run, skips it. A refusal goes back to the model as the tool's result. Time spent waiting for the answer does not count against the wall-clock limit. Each command runs in a process group of its own, which is killed at a timeout and also when the command's shell exits, so nothing a command starts outlives it; captured output is capped. 2026-12-06, Karl; kill at exit 2026-12-07, Karl; `--yes=shell` as an opt-in addition 2026-12-08, Karl | An opt-in `--shell` flag without prompts *instead of* prompting; always on with limits only (nothing stops a looping agent from destructive commands) |
| D17 | Shell tool input | A command line, run as `<shell> -c <command>`: `{"command": "ls -la \| head"}`. The shell is `/bin/sh` on macOS and `/bin/hush` (busybox) in waos, whose `/bin/sh` has no `;`, `&&`, `\|\|`, globbing, `2>` or `$(…)`; the tool's description names the shell. 2026-12-06, Karl; hush for waos 2026-12-06, Karl ([spike](spikes/hush-in-waos.md)) | A program and an argument list run without a shell (no pipes or redirects; models are worse at it); waos's `/bin/sh` with its limits listed in the tool's description (half of a model's usual commands would fail) |
| D18 | Memory and storage budgets | Set from M0's measurements of peak memory and the waos binary's size on both targets; they become exit criteria from M1 on. M0 still caps every input. 2026-12-06, Karl | Fixed numbers now, before any measurement |
| D19 | Tools in M1 | `write_file {path, content}` creates a file or replaces it whole; `edit_file {path, old_text, new_text}` replaces text that occurs exactly once, and otherwise returns an error with the number of matches. Writes are atomic (a temporary file in the same directory, renamed over the target), keep the file's mode where the platform allows it, and go through a symlink to its target. Missing parent directories are created. 2026-12-08, Karl | Unified diffs or patches (models get line numbers and context wrong); edits by line range (the numbers go stale after the first edit); delete and move tools (the shell does these, behind its prompt) |
| D20 | Where the file tools write | Only under the working directory. A path is resolved first (`..`, absolute paths and symlinks followed; for a new file, its deepest existing ancestor) and compared with the resolved working directory. A path with a `.git` component, at any depth and in any case, is refused: git runs hooks without asking. This guards the file tools against a model's mistakes; it is not a sandbox (the shell writes anywhere) and does not limit reads. 2026-12-08, Karl | No limit (`--yes=write` would let the model overwrite any file the user can); a `--root DIR` flag (later, if the working directory proves too narrow); a longer deny list (`.envrc`, build scripts and the like are ordinary project files; the docs say they can be changed); limiting reads as well (changes M0's tools, not needed for this) |
| D21 | Confirming file changes | Asked like shell commands (y/N on the terminal; `CANNOT_ASK` when stdin is not a terminal), with a preview: for `write_file` the path, whether it is new or replaces N bytes, and the first lines; for `edit_file` the path and the old and new text, about 20 lines of each. 2026-12-08, Karl | No prompt for writes under the working directory (a write is as destructive as a command) |
| D22 | Running without prompts | `--yes=<tools>`, comma-separated: `write` (`write_file`, `edit_file`), `shell`, or `all`. Prompting stays the default. A flag only, no `RIG_*` variable. No allowlist of shell commands. 2026-12-08, Karl | A `RIG_*` variable (set once and forgotten); allowing commands by prefix or pattern (on a `-c` command line, `ls; rm -rf ~` or `$(…)` gets around it, so it looks safe without being safe) |
| D23 | Limits on the file tools | `max_file`, 512 KiB: the largest file `edit_file` loads and the largest content `write_file` writes. `max_written`, 4 MiB: the bytes written per run; past it the tools return an error. Neither is a stop reason. 2026-12-08, Karl | A `StopReason` for the write budget (the model can still answer; the repetition guard catches a retry loop) |
| D24 | Budgets (from D18) | `rig.wasm` at most 512 KiB, checked by a script after every waos build. Peak memory at most 8 MiB on both targets in a fixed benchmark run (M0's five-tool-call run plus one `write_file` and one `edit_file` of a 512 KiB file), measured with `--stats` and recorded in the plan's Log. M0 measured 3.0–3.6 MiB and 391 853 bytes. 2026-12-08, Karl | — |
| D25 | Keeping the history within budget | Trimming, no summarising. Before each model call, when the history is over `history_target` (default half of `max_history`, 256 KiB), the oldest tool results are replaced by a short stub naming their size, oldest first, until it is under the target; the system prompt, the task, assistant messages and the most recent tool results stay whole, and every `tool_call_id` keeps its result. `HistoryLimit` stays as the hard stop. 2026-12-10, Karl | Summarising old turns with a model call (an extra call needing its own guard, not deterministic, memory spent when it is short); dropping whole turns (breaks tool-call pairing, loses the model's own reasoning) |
| D26 | Session file format | One JSON file per session: a header (format version, model, created and updated times) and the messages as the model sees them, trimmed. Rewritten atomically after every step, so an interrupt loses at most the step in progress. Bounded by the history budget; a file larger than that (plus slack) is refused on load. No cap on all sessions together. 2026-12-10, Karl | JSON Lines appended per message (grows without bound unless rewritten, which trimming already does); writing only at the end of a run (Ctrl-C loses the session); a total cap over all sessions |
| D27 | Where sessions live | `$HOME/.local/state/rig/sessions/<name>.json`, on both targets: waos sets `HOME=/home`, which survives a reload. No `RIG_*` variable for it. 2026-12-10, Karl | `~/Library/Application Support/rig` on macOS (a second path rule for one target); a `RIG_SESSION_DIR` variable (tests can set `HOME`) |
| D28 | Using sessions | Opt-in: `--session NAME` creates the session or continues it, the new task added as a user message; without the flag rig writes nothing. The system prompt is replaced on load (the working directory may differ). Limits count per run; only the history carries over. Names `[A-Za-z0-9._-]`, not starting with `.`. Listing and deleting are left to the shell. 2026-12-10, Karl | Saving every run by default (storage spent unasked); separate `--save`/`--resume` flags; subcommands to list and delete sessions |
| D29 | What planning is | One tool, `update_plan`, which the model chooses to use; it sends the whole list each time: `{"steps": [{"text", "status": "pending\|in_progress\|done"}]}`. The model judges when: the system prompt suggests it for tasks of about five steps or more, and rig neither counts nor enforces. 2026-12-12, Karl; `in_progress` (was `active`) and five steps (was three) after the [spike](spikes/update-plan-tool.md), 2026-12-12, Karl | A `--plan` or `--no-plan` flag (the user would have to judge the task up front; easy to add later); A separate planning call before the loop (a call on every run, and a plan made before the model has seen any file); adding and ticking steps by id (fewer tokens, but the model can lose track of the ids) |
| D30 | Where the plan lives | In the history only, as the arguments of the model's own tool call. Trimming never touches assistant messages (D25), so it survives a long run, and `--session` saves it with no change to the file format. 2026-12-12, Karl | Adding the plan to every request (tokens on each call for text the model already has) |
| D31 | The plan and the guards | A plan never changes a limit: its steps are not model calls. `update_plan` counts towards repetition like any other tool. 5 replies in a row that only update the plan stop the run as `Stalled`, since a model that keeps rewording its plan never repeats itself exactly. 2026-12-12, Karl | More steps for a longer plan; the hard limits alone for plan-only replies; a lower number (could stop a model ticking off its last steps one by one) |
| D32 | Limits on a plan | At most 20 steps of 200 bytes each, with exactly one `in_progress` step while any are unfinished. Anything else is an `error:` result the model can correct. 2026-12-12, Karl | — |
| D33 | Answering with unfinished steps | The answer is accepted. rig prints the plan's progress and the open steps to stderr, then and when a guard stops the run; stdout and exit codes are unchanged. 2026-12-12, Karl | Pushing the model to finish the plan (plans go stale for good reasons; it spends calls on bookkeeping) |
| D34 | The user and the plan | Shown, not approved: each update prints as a short checklist on stderr. Shell commands and file changes still ask (D16, D21). 2026-12-12, Karl | Approving the plan first (one more prompt, no more safety) |
| D35 | Starting the interactive mode | `rig` without a task, when stdin is a terminal; otherwise no task is a usage error, as before. 2026-12-12, Karl | — |
| D36 | Limits in the interactive mode | Steps, tokens and time start over for each task; the history budget covers the whole conversation. 2026-12-12, Karl | — |
| D37 | After a stop in the interactive mode | The reason is printed and the prompt returns. 2026-12-12, Karl | — |
| D38 | Saving in the interactive mode | Only with `--session`, as for a single run (D28). 2026-12-12, Karl | — |
| D39 | Editing the input line | What the terminal itself offers; no line editor and no input history at first. 2026-12-12, Karl | — |
| D40 | Streaming and M4 | Streamed replies (R13) stay out of M4 and come later; where M4 has a choice, it takes the one that makes them easy to add. 2026-12-12, Karl | Both in one milestone |
| D41 | Ctrl-C | In the interactive mode: at the prompt it clears the line. During a task or at a y/N question it stops the task, and the prompt returns. A second press while rig is still stopping ends rig; Ctrl-D at the prompt leaves it. A model call in progress is abandoned, and may still be finished and billed. `rig "task"` stops in the same way, which kills a running command and saves the session, and then ends with exit code 130. 2026-12-13, Karl ([spike](spikes/interactive-terminal.md)); `rig "task"` changed 2026-12-14, Karl (#37) | Leaving `rig "task"` to the signal's default action, as first decided: rig ended but its running command did not, against D16 |
| D42 | Input typed before a y/N question | Discarded before every question, the half-typed line included, so that only what is typed after the question can answer it. 2026-12-13, Karl | Dropping only the finished lines (a `y` typed without Enter then answers: shown by the spike) |
| D43 | A paste of several lines | Lines that arrive together are one task. 2026-12-13, Karl | One task per line |
| D44 | A full conversation | rig says so and suggests starting again. No `/commands`. 2026-12-13, Karl | — |
| D45 | Control characters in answers | Shown as `?` when the interactive mode prints to a terminal, colours included. Otherwise the answer is written as it came. 2026-12-13, Karl | — |
| D46 | Long input lines | The terminal's own limit stands (1 023 bytes a line on macOS, 4 095 in waos) and is documented. Lifting it needs a line editor, described in `PLAN.md` under "Later". 2026-12-13, Karl | A line editor in M4 |
| D47 | The later line editor | `waos-line`, a crate of our own in the waos repository, shared with waos's shell (card #114 there); not in M4. 2026-12-13, Karl. Replaces `noline`, chosen earlier that day, after the spike on it (`docs/spikes/line-editing.md` in waos) | `noline` (characters counted as columns, no resize; a fork would rewrite both); `rustyline`, `reedline` and `crossterm` (do not build for waos) |
| D48 | Releases | `scripts/release.sh` on Karl's Mac makes the tag and a GitHub release with `rig.wasm` and a macOS arm64 archive, unsigned ([`releasing.md`](releasing.md)). Before 1.0.0 the minor version follows the milestone; the first release is 0.4.0. 2026-12-19, Karl | Building in CI (needs a key for the private waos repository); publishing only `rig.wasm` |
| D49 | Licence | MIT. 2026-12-19, Karl | `MIT OR Apache-2.0` |
