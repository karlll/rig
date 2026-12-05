# PRD: rig, a small agent harness (Rust)

*2026-12-06 · Karl · v1, written at bootstrap. Milestones are in [`PLAN.md`](PLAN.md); settled
decisions (D*) in [`architecture.md`](architecture.md) § 6, which wins over this document.*

## Summary

rig is a small agent harness: a program that gives a language model a task, lets it call
tools, feeds the results back, and repeats until the model has an answer. It follows the
ReAct loop (reason, act, observe) and is built from four parts: the model, memory, tools
and planning (D5, `architecture.md` §§ 2–3).

rig is written in Rust and builds for two targets from one source (D1): macOS, and waos,
an operating system that runs in a browser tab. It reaches models through valet, a local
proxy that holds the OpenRouter key, so rig itself only ever holds a revocable valet token
(D2).

Two properties shape the design more than any feature:

- **It must stop.** A loop that calls a model without end spends money without end. rig
  detects runaway loops and stops them with a stated reason (D7).
- **It must be frugal.** rig runs where memory and storage are limited, in waos in
  particular, where a program's memory never shrinks once it has grown (D4).

## Goals and non-goals

**Goals**

- Run a task to an answer through the ReAct loop, with tools, on macOS and in waos.
- Never run unbounded: every run ends in an answer or a typed stop reason.
- Keep memory and storage use small and bounded, whatever the model or the tools return.
- Hold no provider key: only a valet token, read from the environment.
- One core of plain `std` code, tested natively; the per-target code stays thin.

**Non-goals**

- Voice-to-text input (D3).
- Holding or managing provider keys; spend accounting beyond rig's own guards (valet and
  OpenRouter cover that).
- An async runtime, or any dependency that does not build for `wasm32-wasip1-threads` in
  the shared core (D6).
- Calling a model without valet, unless a later decision adds it.

## Requirements

IDs are stable; priorities are Must, Should, Could.

| ID | Requirement | Priority |
|---|---|---|
| R1 | Run the ReAct loop (`architecture.md` § 3): send the history and tool schemas, run requested tool calls, append the results, repeat until a reply has no tool calls | Must |
| R2 | Every run ends in an answer or a typed stop reason; nothing loops or waits without a limit | Must |
| R3 | Hard limits per run: steps, tokens (from the API's `usage`), wall-clock time, history size | Must |
| R4 | Detect repetition (the same tool call with the same result, repeated) and stalls (replies with neither a tool call nor an answer), and stop | Must |
| R5 | Classify API errors: stop on those retrying cannot fix, wait out rate limits within the time limit, retry transient failures a bounded number of times | Must |
| R6 | Build and run on macOS and in waos from the same source (D1, D6) | Must |
| R7 | Call models through valet with an OpenAI-style chat-completions request; configuration (base URL, token, model) from the environment | Must |
| R8 | Tools with JSON schemas the model sees: reading files, listing directories, and a shell tool that asks before each command (D15–D17) | Must |
| R9 | Cap every input to memory: response bodies, tool output, the history | Must |
| R10 | Tools that change files directly (writing, editing), and a way to run actions with side effects without a prompt for each | Should |
| R11 | Keep memory within a byte budget across a long run (trimming or compaction); persist a session under `/home` in waos, with a size limit | Should |
| R12 | Planning: break a task into steps and track them | Should |
| R13 | Streamed replies, shown as they arrive | Could |
| R14 | An interactive mode (a REPL) as well as one-shot runs | Could |

## Non-functional requirements

| Area | Target |
|---|---|
| Memory | A bounded peak per run, independent of how much a model or a tool returns. Concrete number to be set from M0's measurements (`PLAN.md`) |
| Binary size | The waos `.wasm` small enough to upload and start quickly. Number to be set from M0's measurements |
| Storage | Nothing written by default in M0; later, session files under a size limit |
| Dependencies | Few, pure Rust in the core; native-only crates only under `cfg(not(target_os = "wasi"))` |
| Testing | The loop and every guard tested natively and deterministically, without a real model |

## Risks

| Risk | Mitigation |
|---|---|
| **A runaway loop spends tokens without end** (the main risk, D7) | Hard limits checked before every model call; repetition and stall detection; typed stop reasons; tested against a scripted fake model in M0. valet's rate limit and OpenRouter's credit limit are backstops |
| Memory grows without bound in waos, where it is never returned | Caps on every input (R9); a history budget; peak memory measured on both targets |
| Errors from the browser path are indistinguishable from a dead proxy | valet sends CORS headers on errors; rig names the likely causes (valet not running, Loopback permission blocked) when it sees `ConnectionRefused` |
| A dependency breaks the waos build | Import check after every waos build (`waos.md` § 5); native-only crates kept under `cfg` |
| The `waos` crate changes under rig | Pinned to a release tag; upgraded on purpose |

## Open questions

Tracked per milestone in `PLAN.md` ("Decisions needed").
