# rig: architecture and decisions

*Covers: nothing built yet (bootstrap). Last updated: 2026-12-06.*

This document holds the design and every settled decision. When it disagrees with
[`PRD.md`](PRD.md) or [`PLAN.md`](PLAN.md), this document and the current milestone plan
win. Parts not yet built are marked *(planned)*; at this point that is all of them.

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
| **Memory** | What the model sees of the run so far | The conversation history: user, assistant and tool messages, held in memory with a size limit. Persisting and compacting it come later | M0 (bounded history), M2 |
| **Tools** | Actions the harness carries out for the model | A registry of tools, each with a JSON schema the model sees and a function the harness runs | M0 (read-only), M1 |
| **Planning** | Breaking a task into steps and tracking them | Not yet designed; see `PLAN.md`, M3 | M3 |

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

### 3.2 What rig adds to it *(planned; proposals until M0's plan is approved)*

The pseudocode is the shape of the loop. rig keeps that shape and makes five points
explicit, because the riskiest part of the project is a loop that never stops (D7):

1. **"Done" is a reply without tool calls.** In the chat-completions API the model signals
   that it is finished by answering with no `tool_calls` (`finish_reason: "stop"`).
2. **A reply may hold several tool calls.** Each one runs, in order, and each result goes
   into memory as its own `tool` message carrying the call's `tool_call_id`.
3. **Running out of steps is an outcome, not "nothing".** `RUN` returns either an answer
   or a typed reason for stopping. `MAX_STEPS` is one of several guards.
4. **Guards are checked at fixed points in every step**, not only by counting steps:
   - before each model call: steps, tokens used (from the API's `usage`), wall-clock
     time, and the size of the history;
   - after each reply: a reply with neither a tool call nor an answer counts as a stall;
   - after each tool call: the same call with the same result, repeated within a window,
     counts as repetition.
5. **Errors from the model API are classified.** Some end the run, some are waited out,
   some are retried a bounded number of times (see § 4).

A sketch of the outcome type, to be fixed in M0's plan:

```rust
pub enum Outcome {
    Answer(String),
    Stopped(StopReason),
}

pub enum StopReason {
    StepLimit { steps: u32 },
    TokenLimit { used: u64, limit: u64 },
    TimeLimit { elapsed: Duration },
    HistoryLimit { bytes: usize },
    Repetition { tool: String, count: u32 },
    Stalled { turns: u32 },
    Api(ApiError), // a refusal that retrying cannot fix: 401, 402, 403
}
```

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

Proposed handling *(planned; to be settled in M0's plan)*:

| Response | rig's reaction |
|---|---|
| 401; 403 `model_not_allowed`, `extra_not_allowed`, `origin_not_allowed`; 402 (out of credit) | Stop with `StopReason::Api`; retrying cannot help |
| 429 | Wait for `retry-after`; the wait counts against the time limit |
| 502, 504, a dropped connection | A few retries with backoff, then stop |
| 400, 413 | Stop: the request rig built is wrong, or the history is too large |

**Layers of spend protection.** rig's guards come first. Behind them are valet's per-token
rate limit, and OpenRouter's credit limit on the key. The outer layers are backstops; rig's
guards are the ones meant to fire.

## 5. Code layout *(planned)*

As in [`waos.md`](waos.md) § 2: one crate, a core that is plain `std`, and the few
operations WASI preview 1 lacks behind one `Platform` trait, chosen with
`cfg(target_os = "wasi")` (D6). The module split inside `core` is decided in M0's plan.

```
src/
  main.rs            # arguments and environment, then calls the core
  core/              # plain std, unit-tested natively: loop, guards, memory, tools, API types
  platform/
    mod.rs           # trait Platform + the cfg switch
    native.rs        # macOS: ureq
    waos_impl.rs     # waos: waos::net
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
