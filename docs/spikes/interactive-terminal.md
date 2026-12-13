# Spike: the terminal and Ctrl-C in an interactive mode

Status: **done**, 2026-12-13. macOS by the agent, waos by Karl.

## Question

M4 reads tasks from the terminal rig also asks its y/N questions on, for as long as the
user likes. Three things could change its design:

1. Can Ctrl-C stop the task and leave rig running, on both targets: at the prompt, and while
   a model call or a command is waited for?
2. Can input typed or pasted before a y/N question be kept from answering it?
3. Is a paste of several lines one task or several?

## What is already known

From waos v0.5.5's source and documents (`docs/waos-doc/08-files-and-tty.md`,
`11-signals.md`):

- `^C` sends `SIGINT` to the foreground group and flushes the input. `waos::signal` has
  handlers, and a blocked call then fails with `EINTR`.
- A handler runs only when a thread returns from a system call, so a wait must be made of
  short sleeps, not one long wait on a channel.
- A new thread inherits its creator's signal mask. Any thread that does not block the signal
  may take it, and the main thread is interrupted first.
- There is no `tcflush`. Clearing `ICANON` releases the half-typed line as readable bytes.
- A line holds at most 4 095 typed bytes.

From Rust's `std`: `BufRead::read_line` retries on `EINTR`, so the prompt needs a plain
`read`.

## Code

[`interactive-terminal/`](interactive-terminal/): one program for both targets, with a crate
of its own. Build in that directory with `cargo build --release`, for waos with
`--target wasm32-wasip1-threads`. Its parts: 1 the prompt, 2 and 3 a worker blocked on a
child's output while the main thread sleeps in 50 ms slices, 4a and 4b input typed ahead.

## Results

macOS, 2026-12-12, run by the agent in a pseudo-terminal:

| Part | Result |
|---|---|
| 1 Ctrl-C at the prompt | The half-typed line is gone, rig's prompt comes back |
| 1 A paste of four lines, one empty | One task, when lines that arrive within 50 ms are joined |
| 1 A long line | At most 1 023 typed bytes. Of 1 500, the rest **and Enter** were refused, until the line was erased with Ctrl-U |
| 2, 3 Ctrl-C while waiting | Noticed by the main thread; the worker's read stayed blocked, masked or not. The child, in a process group of its own, lived until it was killed |
| 4a Dropping only the finished lines | **Not safe**: a `y` typed without Enter stayed in the terminal, and Enter alone at the question then answered `y` |
| 4b Dropping all input (`tcflush`) | Safe: the same keys answer with an empty line, which is a no |

waos, run by Karl:

| Part | Result |
|---|---|
| 1 | As on macOS: Ctrl-C clears the half-typed line, a paste of three lines is one task, Ctrl-D is the end of input |
| 2 Ctrl-C while waiting, first run | **Panic** in `std::thread::sleep` on the main thread: `left: 58, right: 27` |
| 2, 3 Ctrl-C while waiting, second run | As on macOS: noticed by the main thread, the worker's read stayed blocked masked or not, the child lived until it was killed |
| 4a Dropping only the finished lines | **Not safe**, as on macOS: Enter alone answered `y` |
| 4b Dropping all input (canonical mode off, read, on) | Safe: the same keys answer with an empty line; the shell's prompt came back afterwards |

After the kill in parts 2 and 3 the group still counted as alive. That is the spike's check:
in waos a killed child stays in its group as a zombie until its parent waits for it
(`kernel/src/proc.rs`), and the spike never does. rig's `supervise` does. The spike did not
check separately that the child had ended.

The panic: wasi-libc's `clock_nanosleep` returns `ENOTSUP` (58) for every failed
`poll_oneoff`, an interrupted one included, and `std` accepts only `EINTR` (27). So a waos
program that catches a signal must not call `thread::sleep` on a thread that can take it.
waos has a card for it (#110 on its board). The spike now waits with `waos::poll::poll` and a timeout, which returns `EINTR`. rig has two
such sleeps on its main thread: `supervise` (`src/platform/mod.rs`) and the waits between
attempts (`src/client.rs`). Both must go through the platform before rig catches Ctrl-C.

## Verdict

All three questions have an answer that works on both targets:

1. **Ctrl-C can stop a task and leave rig running.** A handler sets a flag; the main thread
   waits in short slices and checks it; the prompt uses a plain `read`. In waos no
   `thread::sleep` on the main thread. Commands stay in their own process group, so rig ends
   them itself.
2. **Earlier input can be kept from a question,** but only by dropping the half-typed line as
   well: `tcflush` on macOS, canonical mode off and on again in waos.
3. **A paste can be one task:** lines that arrive within 50 ms of each other belong together.

Not tried: an HTTP call as the blocked worker (a pipe read stood in for it).
