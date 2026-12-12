# Spike: the terminal and Ctrl-C in an interactive mode

Status: **macOS done, waos open** (Karl runs it), 2026-12-12.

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

From Rust's `std`: `thread::sleep` sleeps on after `EINTR`, and `BufRead::read_line` retries
on it, so the prompt needs a plain `read`.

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

waos: open.

## Verdict

Open until the waos run.
