# rig

A small agent harness in Rust. rig gives a language model a task, runs the tools the model
asks for and feeds the results back, until the model answers (the ReAct loop). It builds
for macOS and for waos, an operating system in the browser, and calls models through the
valet proxy, so it never holds a provider key.

Every run ends: a loop that does not converge is stopped with a stated reason. And rig is
frugal with memory and storage: a run uses a few MiB, and every input it reads is capped.

**Status:** M4 done — six tools (`read_file`, `list_dir`,
`write_file`, `edit_file`, `shell`, and `update_plan` for longer tasks), every guard in place, `--yes` for runs without
prompts, old tool results trimmed so long runs fit, `--session` to continue a
conversation in the next run, and `rig` without a task for several tasks in one
conversation. See [`docs/PLAN.md`](docs/PLAN.md) for the milestones and
[`docs/architecture.md`](docs/architecture.md) for the design.

## Installing

The [releases](https://github.com/karlll/rig/releases) have two builds:

- **macOS (Apple silicon):** `rig-v<version>-macos-arm64.tar.gz`. Unpack it and put `rig` on
  your `PATH`. The binary is not notarised, so macOS blocks it if a browser downloaded it;
  check it against `SHA256SUMS`, then run `xattr -d com.apple.quarantine rig`.
- **waos:** `rig.wasm`; see [In waos](#in-waos).

`rig --version` says which version you have.

## Building

rig pins its toolchain in `rust-toolchain.toml` (rustup installs it, with the waos target).

```sh
cargo build --release          # macOS: target/release/rig
cargo waos                     # waos:  target/wasm32-wasip1-threads/release/rig.wasm
scripts/check-waos-imports.sh  # the waos binary imports only what waos provides
scripts/check-waos-size.sh     # and is at most 512 KiB
```

The waos build needs SSH access to the waos repository (a git dependency). `cargo test`
runs every test without a model; `cargo test -- --ignored real_model` adds one run
against real valet (needs `RIG_API_KEY`). How one source builds for both targets:
[`docs/waos.md`](docs/waos.md).

## Configuration

rig reaches a model through valet, a local proxy that holds the
OpenRouter key. rig holds only a valet token. Everything comes from the environment:

| Variable | Meaning | Default |
|---|---|---|
| `RIG_API_KEY` | the valet token | required |
| `RIG_BASE_URL` | valet's base URL; rig appends `/chat/completions` | `http://127.0.0.1:8080/v1` |
| `RIG_MODEL` | the model id; must be on the token's allowlist | `deepseek/deepseek-v4.1-flash-1017` |

Use `127.0.0.1`, not `localhost`: in the browser the two are different origins.

valet ties each token to where it is used, so rig needs two: on macOS a token with no
allowed origins, and in waos one allowed for the waos page's origin. Either one used in the
other place is refused with `403 origin_not_allowed` (exit 4).

## Running it

```
rig [--session NAME] [--max-steps N] [--max-tokens N] [--max-seconds N] [--yes=KINDS] [--stats] ["task"]
```

With a task, rig runs it and ends. Without one, on a terminal, it prompts for one task after
another (see "Several tasks in one conversation" below).

| Flag | Limit | Default |
|---|---|---|
| `--session NAME` | keep the conversation in the session NAME and continue it next time (see below) | none |
| `--max-steps N` | model calls per run | 30 |
| `--max-tokens N` | tokens per run (the API's `usage.total_tokens`) | 200 000 |
| `--max-seconds N` | wall-clock time, not counting time spent at a y/N prompt | 600 |
| `--yes=KINDS` | do these without asking (see below): `write`, `shell`, `all`, comma-separated | ask |
| `--stats` | print steps, tokens, time, history size, trimmed tool results and peak memory at the end | off |

The answer goes to stdout and nothing else does. stderr gets one line per tool call
(`rig: [2] read_file: Cargo.toml`), retries, plan updates (see
`update_plan` below), the stop reason, and the `--stats` line. Control characters in text
from the model or the server are shown as `?` in these lines.

The conversation is kept under 512 KiB. Once it passes 256 KiB, rig replaces the oldest
tool results with a short stub naming their size, keeping the last six whole, and says
so: `rig: trimmed 3 old tool results (268114 → 251002 history bytes)`. The model can
read a file again if it needs it.

Before each shell command rig asks on the terminal: `rig: run `ls -la`? [y/N]`. Only `y`
or `yes` runs it; a refusal goes back to the model. What was typed or pasted before a
question is discarded, a half-typed line too, so only what is typed after it can answer.
When stdin is not a terminal (a pipe, `< /dev/null`), no command runs, and rig says so
once. Control characters in what the model sends (other than tab and newline) are shown as
`?`, so a command cannot move the cursor or clear the screen while it is being asked about. Commands are killed after 30 s,
along with anything they started. When a command has run, one line says how it ended and
how much the model was told, `rig: [3] shell: exit status: 1 (97 bytes to the model)`; the
output itself is not shown.

`write_file` creates or replaces a whole file, and asks the same way, with a preview:

```
rig: write notes/todo.md (new file, 1 234 bytes):
  | # Todo
  | - first item
  | … 38 more lines
rig: write it? [y/N]
```

It writes only under the working directory: `..`, absolute paths and symlinks are
followed first, and a path that ends up outside is refused, as is any path under a `.git`
directory (git runs its hooks without asking). This guards against the model's mistakes;
it is not a sandbox: an approved shell command can still write anywhere. Reading is not
limited. A write goes to a temporary file beside the target and is renamed over it, so a
file is never left half-written; a replaced file keeps its permissions, and writing
through a symlink changes the file it points to. One file may be at most 512 KiB, and a
run writes at most 4 MiB in all.

`edit_file` replaces a piece of text in a file, and asks with the old and new text:

```
rig: edit src/main.rs:
  - let x = 1;
  + let x = 2;
rig: apply it? [y/N]
```

The text to replace must occur exactly once in the file; if it is missing, or occurs more
than once, nothing changes and the model is told how many times it occurs, so it can quote
more of the surrounding text. It edits only UTF-8 text files of at most 512 KiB, follows the
same working-directory rule as `write_file`, writes the same atomic way, and counts the
whole new file against the run's 4 MiB.

`update_plan` lets the model write a plan for a longer task and keep it current. The model
decides when to: rig suggests it for tasks of about five steps or more, and you can ask for
a plan, or for none, in the task. A plan has at most 20 steps and changes no limit. Each
update is shown on stderr, and nothing is asked:

```
rig: [4] plan: 1 of 3 done
rig:   [x] Rename total in prices.py and cart.py
rig:   [>] Add the negative-price test
rig:   [ ] Write CHANGES.md
```

When a run ends, with an answer or stopped, while the plan has open steps, rig names them:
`rig: plan: 1 of 3 done, left:` and one line each. With `--session` the model still has the
plan in the next run and can go on from it.

### Several tasks in one conversation

`rig` without a task prompts for one, runs it and prompts again. Each task goes on from the
ones before:

```
$ rig
rig: interactive; Ctrl-C stops a task, Ctrl-D leaves
rig> what does main.rs do?
rig: [1] read_file: src/main.rs
It parses the arguments and …
rig> and how long is it?
```

- **Ctrl-C** at the prompt drops the line. During a task, or at a y/N question, it stops the
  task (`rig: stopped: interrupted`) and the prompt returns: a running command is killed, and
  a model call is abandoned, though the model may still finish it and bill for it, and it
  keeps 0.5 to 1 MiB of memory until it ends (on macOS, two minutes at most). A second
  Ctrl-C while rig is still stopping ends rig. (In `rig "task"`, Ctrl-C stops the task in
  the same way, and rig then ends with exit code 130.)
- **Ctrl-D** at an empty prompt leaves, with exit code 0, whatever became of the tasks.
- **A paste** of several lines is one task. If its last line has no line break, rig waits for
  Enter; you can type on, but no longer erase what was pasted.
- **A line** can be as long as the terminal allows: 1 023 bytes on macOS, 4 095 in waos. On
  macOS a longer one is stuck, Enter included, until Ctrl-U erases it. A task can be 64 KiB in
  all; for more, put the text in a file and name it.
- **The limits** (steps, tokens, time, bytes written) start over for each task, and any stop
  returns to the prompt. The 512 KiB for the conversation hold for all tasks together; when it
  is full, rig says so and runs no more tasks: leave and start again.
- **Nothing is kept** after you leave, unless you give `--session`.
- The answer goes to stdout and everything else, the prompt too, to stderr. On a terminal,
  control characters in an answer are shown as `?`.

### Running without prompts: `--yes`

`--yes=write` lets `write_file` and `edit_file` change files without asking,
`--yes=shell` runs commands without asking, and `--yes=all` (or `--yes=write,shell`) both;
`--yes shell` works too. It holds for this one run; there is no environment variable for
it, so it cannot be left on by accident. What is not granted is still asked about, or,
when stdin is not a terminal, refused, and the notice then names only that: `rig: stdin
is not a terminal, so shell commands are refused without asking (see --yes)`.

Know what you give away:

- `--yes=write` lets the model change **any file under the working directory**, with no
  preview and no question (stderr still names each file). That includes files that run later: build scripts (`build.rs`,
  `Makefile`, `package.json` scripts), `.envrc` (direnv runs it on `cd`), shell
  scripts, CI configuration. The next build runs what the model wrote. Only `.git` is kept
  out of reach.
- `--yes=shell` runs **any command, anywhere**: the working-directory rule applies to the
  file tools only, and there is no list of allowed commands. A command can read, change
  or delete anything your user can, and reach the network.

The limits still hold with `--yes`: the step, token and time limits, 512 KiB per file and
4 MiB written per run, the 30 s command timeout.

### Continuing a conversation: `--session`

Without `--session`, every run starts fresh and nothing is kept. With `--session NAME`,
the conversation is saved after every step and the next run with the same name continues
it:

```sh
rig --session notes "create notes.txt with one line: first"
rig: session notes (new)
rig --session notes "what did you write in the last run, and where?"
rig: session notes: 5 messages, 2 140 bytes, last updated 2026-12-11 09:14 UTC
```

A name is 1 to 64 letters, digits, `.`, `_` and `-`, not starting with `.`. Each session is
one JSON file, `~/.local/state/rig/sessions/NAME.json` (in waos `HOME` is `/home`, so it
survives a reload). It holds the system prompt, every task, answer, tool call and tool
result, the old tool results trimmed to a stub as in the run. The system prompt is
replaced by the current one on each run, the limits (`--max-steps` and the others) count
per run, and the model may change between runs.

rig neither lists nor deletes sessions: use `ls ~/.local/state/rig/sessions` and `rm`.
A file that cannot be read (not JSON, another format version, over 576 KiB) stops rig
with exit 2 before any model call and is left as it is; `HOME` unset does too. If a save
fails (a full disk, say) rig says so once and the run goes on unsaved. Two rigs on the
same session at once do not wait for each other: each rewrites the whole file, and the
last save wins.

### On macOS

```sh
export RIG_API_KEY=valet_…
target/release/rig "Which Rust toolchain does this project use?"
```

### In waos

1. Download `rig.wasm` from the releases, or build it (above), and open waos.
2. Drop `rig.wasm` on the page, or use **Upload files…** in the gear menu. It lands in
   `/home/uploads/`. If a `rig.wasm` is already there, the new one is named `rig (1).wasm`:
   remove the old one first, or step 3 installs it again.
3. Install it; `/home/.local/bin` is first on `PATH` and survives reloads:
   ```sh
   mkdir -p /home/.local/bin
   mv /home/uploads/rig.wasm /home/.local/bin/rig
   ```
4. Set the variables with `export` (the waos shell has no `VAR=value command`):
   ```sh
   export RIG_API_KEY=valet_…
   rig "list the files in /home"
   ```
5. The first call to valet makes Chrome ask for the **Loopback network** permission; allow
   it. If it is blocked, rig cannot reach valet and says so (exit 4); allow it again in Chrome's
   site settings for the page.

In waos the shell tool runs commands with `/bin/hush` (busybox), since waos's `/bin/sh`
has no `&&`, `;`, globs or `$(…)`.

## Exit codes and stop reasons

| Exit | Meaning |
|---|---|
| 0 | An answer, on stdout |
| 2 | Usage or configuration error: no task and no terminal to ask for one on, a bad flag, `RIG_API_KEY` not set |
| 3 | Stopped by a guard (below) |
| 4 | Stopped by a model API error, including valet not reachable |
| 130 | Stopped by Ctrl-C in `rig "task"` |

A stop prints `rig: stopped: <reason>` on stderr:

| Reason | When |
|---|---|
| `step limit reached` | `--max-steps` model calls made |
| `token limit reached` | `--max-tokens` used |
| `time limit reached` | `--max-seconds` passed, also when a model call was still running |
| `history limit reached` | the conversation grew past 512 KiB, even after old tool results were trimmed (rig trims them above 256 KiB, keeping the last six whole) |
| `repetition` | the same tool call gave the same result 3 times within the last 8 calls |
| `stalled` | 2 replies in a row with neither a tool call nor an answer, or 5 that only updated the plan |
| `interrupted` | Ctrl-C |
| `model API error` | a 4xx from valet or OpenRouter (bad token, model not allowed, out of credit), valet not reachable, or a response rig cannot use; a 5xx or dropped connection is retried twice first, a 429 waited out up to 3 times |

## Licence

MIT, see [`LICENSE`](LICENSE).
