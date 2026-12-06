# Spike: `hush -c` as the waos shell for the `shell` tool

Status: **open**, waiting for Karl's run in waos. Started 2026-12-06.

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

Part 2 needs rig's waos `run_shell` (T7), since nothing at the prompt starts a command in a
new group and kills that group. T7's hand check runs it: a `shell` call of
`sleep 30 & x=$(sleep 30); echo done` with a 1 s timeout must return `killed after 1 s`
within a few seconds, and `ls /proc` must list the same processes afterwards as before the
run: no `sleep`, `hush` or `busybox` left from it.

## Results

*(Karl: fill in per row: ok, or what was printed.)*

## Verdict

*(Pending.)* If globbing (row 3) or `&&` (row 4) fails, hush is still far ahead of `/bin/sh`
for this use; the tool's description then names what is missing. If part 2 leaves
processes behind, T7's waos `run_shell` also kills the re-executed children it can find,
or the gap goes on a waos card.
