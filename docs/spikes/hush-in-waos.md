# Spike: `hush -c` as the waos shell for the `shell` tool

Status: **done**. Part 1 2026-12-06, part 2 2026-12-08 (T10's hand check), both run by Karl in waos.

## Question

D17 (revised 2026-12-06) runs the `shell` tool's command line with `/bin/hush -c` in waos,
because waos's `/bin/sh` (the Rust shell) has no `;`, `&&`, `||`, globbing, `2>`, `$(…)` or
`VAR=value cmd`, and models write all of these. Does hush in waos do what the tool needs?

1. The syntax models write most: `&&`, `||`, `;`, `2>&1`, `>&2`, globs, `$(…)`.
2. Started in a process group of its own, does a kill of that group end hush **and**
   everything it started, including the `/bin/busybox` re-executions hush uses for
   subshells, `$(…)` and builtins in pipelines?

## What is already known

From waos's own tests (`host/test/e2e-busybox.test.js`, "hush runs the spike's eight
cases") and its spike (`waos/docs/spikes/m3-fork-free-shell.md`): `hush -c` runs `;`,
`$((…))`, `for`/`if`, external commands, `>` redirection, pipes (a builtin in a pipeline
included), `x=$(…)` and `( … ); echo $?`. A `$(…)` or an external command costs about
7 ms (spawning dominates). Not covered there: `&&`, `||`, `2>&1`, globbing, a group kill.

busybox is built `CONFIG_NOMMU` (fork-free): hush re-executes `/bin/busybox` for subshells,
`$(…)` and builtins in pipelines. A non-interactive `hush -c` does no job control, so its
children should stay in its process group. Part 2 checks that.

## Code

Part 1: typed at the waos shell prompt (`/bin/sh`). Expected output after each. In the
raw Markdown, `\|` stands for `|`.

| # | Command | Expected |
|---|---|---|
| 1 | `mkdir -p /tmp/sp`, then `cd /tmp/sp` (two lines: `/bin/sh` has no `&&`) | — |
| 2 | `hush -c 'echo a > x.rs; echo b > y.rs; echo c > z.md'` | nothing |
| 3 | `hush -c 'ls *.rs'` | `x.rs` and `y.rs`, not `z.md`. **Most likely to fail**: a literal `*.rs` (no globbing) |
| 4 | `hush -c 'cd /tmp && pwd && false && echo no; echo status $?'` | `/tmp`, then `status 1` |
| 5 | `hush -c 'false \|\| echo fallback'` | `fallback` |
| 6 | `hush -c 'ls nope 2>&1 \| head -1'` | `ls`'s error, through the pipe |
| 7 | `hush -c 'echo "$(ls *.md \| wc -l) md files"'` | `1 md files` |
| 8 | `hush -c 'echo hi; echo err >&2; exit 3'; echo $?` | `hi`, `err`, `3` (T7's native test command) |

Part 2 needs rig's waos `run_shell` (T7) and its CLI (T9), since nothing at the prompt
starts a command in a new group and kills that group. T10's hand check runs it, with the
default 30 s timeout: a task that makes rig run `sleep 60 & x=$(sleep 60); echo done` must
get `killed after 30 s` after about 30 s, and one that runs `sleep 60 &` must get its
result at once (since 2026-12-07 the group is also killed when the shell exits, D16).
`ls /proc` must list the same processes afterwards as before: no `sleep`, `hush` or
`busybox` left from either.

## Results

Part 1, run by Karl in waos on 2026-12-06:

| # | Result |
|---|---|
| 1, 2 | ok (`ls` shows `x.rs  y.rs  z.md`) |
| 3 | ok: `x.rs  y.rs` |
| 4 | ok: `/tmp`, `status 1` |
| 5 | ok: `fallback` |
| 6 | ok: `ls: cannot access 'nope': No such file or directory` |
| 7 | **fails**: `ls: cannot access '*.md': No such file or directory`, then `0 md files` |
| 8 | ok: `hi`, `err`, status `3` |

Follow-ups to place row 7's failure:

| Command | Result | Shows |
|---|---|---|
| `hush -c 'echo "$(pwd)"'` | `/tmp/sp` | a `$(…)` runs in the right directory |
| `hush -c 'echo "$(cat x.rs)"'` | `a` | relative paths work in `$(…)` |
| `hush -c 'echo "$(echo *.rs)"'` | `x.rs y.rs` | globs expand in `$(…)` |
| `hush -c 'ls *.rs \| wc -l'` | `ls: cannot access '*.rs'`, `0` | **a glob in a pipeline stage is not expanded** |

Cause, from the sources (not confirmed by a test in waos): for a pipeline of more than
one command, hush expands each stage's words in the vfork child (`pseudo_exec_argv` in
`shell/hush.c`, `expand_strvec_to_strvec`, which globs), while a single command is
expanded before the vfork. waos's libc emulates vfork (`libc/patches/0010-vfork.patch`):
the child runs in the parent in *child mode*, where `open` and `close` are recorded as the
spawn's file actions. `glob()`'s `opendir`/`readdir` evidently fail there, so the pattern
matches nothing and stays literal. Row 7 failed for the same reason: its glob was in a
pipeline inside `$(…)`.

Part 2, run by Karl in waos on 2026-12-08 through rig (T10's hand check), default 30 s
shell timeout, each command confirmed with `y`:

| Step | Result |
|---|---|
| `ls /proc` before | `1  2  25  cmdline  self  uptime  version` |
| `sleep 60 & x=$(sleep 60); echo done` | ok: the tool result was `killed after 30 s` (the model reported it), no `done` |
| `ls /proc` after | `1  2  35  cmdline  self  uptime  version` |
| `sleep 60 &` | ok: exit status 0, answered without hitting the timeout |
| `ls /proc` after | `1  2  44  cmdline  self  uptime  version` |

The one numbered entry besides 1 and 2 changes each time: it is the `ls` reading `/proc`
(waos never reuses a pid). No `sleep`, `hush` or `busybox` was left after either command.
The `sleep 60 &` case would have kept a `sleep` alive for 60 s without the kill at the
shell's exit (D16), and the `/proc` listing right after shows none.

## Verdict

**hush stays** (D17). It runs everything models usually write: `;`, `&&`, `||`, `2>&1`,
`>&2`, globs, `$(…)`, with the right directory and exit status.

One gap, in waos itself: a glob in a stage of a pipeline was not expanded
(`ls *.rs | wc -l`). Fixed in waos v0.5.6 (waos #105, commit `1ea6014`). The cause was
close to the one above: hush closes the pipe ends in the vfork child, child mode only
recorded those closes, so `opendir` was renumbered onto a closed pipe fd and `readdir`
read the pipe. waos's libc now maps every fd a vfork child uses to the real one
(`libc/patches/0014-vfork-fd-map.patch`), with `vftest` checks and a hush end-to-end test
for `ls *.rs | wc -l`. The fix is in the waos image, not the `waos` crate rig links, so
rig needs no change; under waos older than 0.5.6 the gap remains.

Part 2: **a kill of hush's process group ends hush and everything it started**, both at
the timeout and when hush exits with a job still in the background. `run_shell` in waos
(`waos::signal::kill_group`) needs no change.
