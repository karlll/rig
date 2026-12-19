//! The command line: `rig "task"` is one run (D14), and `rig` alone prompts for one task
//! after another (D35, `interactive.rs`). The answer goes to stdout; tool
//! calls, retries, the stop reason and `--stats` go to stderr. Exit codes: 0 an answer,
//! 2 usage or configuration, 3 stopped by a guard, 4 stopped by an API error (plans/m0.md,
//! "Output and exit codes"), 130 stopped by Ctrl-C (D41).

mod interactive;
mod show;

use std::cell::RefCell;
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;
use std::time::Duration;

use rig::agent::{Agent, Event, Outcome, StopReason};
use rig::api::ApiError;
use rig::client::ModelClient;
use rig::config::{Config, Limits};
use rig::history::History;
use rig::platform::terminal::{Answer, read_answer};
use rig::platform::{CTRL_C, Host, RunLimits, Terminal, catch_interrupt, peak_memory};
use rig::session::{Session, SessionFile, SessionName, session_dir};
use rig::tools::{
    Confirm, Decision, EditFile, Grants, Plan, Policy, Registry, Request, Root, ShellTool,
    UPDATE_PLAN, UpdatePlan, WriteBudget, WriteFile,
};

use crate::show::{
    not_a_terminal, parse_plan, plan_left, plan_lines, print_event, render, save_failed_line,
    session_line, stats_line, stopped_line, unreachable_hint,
};

const USAGE: &str =
    "usage: rig [--session NAME] [--max-steps N] [--max-tokens N] [--max-seconds N] [--yes=KINDS]
           [--stats] [\"task\"]
       rig --version

Runs one task with a model reached through valet and prints the answer. Shell commands
and file changes are asked about on the terminal first. Ctrl-C stops the task and any
command it is running; a second one, while rig is still stopping, ends rig at once.

Without a task, on a terminal, rig prompts for one task after another in the same
conversation. Ctrl-C then returns to the prompt, and Ctrl-D at the prompt leaves. Lines
pasted together are one task. The limits below count for each task.

  --session NAME    keep this run's conversation in the session NAME and continue it next
                    time (~/.local/state/rig/sessions/NAME.json); created if missing
  --max-steps N     model calls per run (default 30)
  --max-tokens N    tokens per run (default 200000)
  --max-seconds N   wall-clock seconds per run, not counting y/n prompts (default 600)
  --yes=KINDS       do these without asking: write (write_file, edit_file), shell, or
                    all; comma-separated. write lets the model change any file under the
                    working directory; shell runs any command, anywhere.
  --stats           print steps, tokens, time, history size and peak memory at the end
  -V, --version     print rig's version

Environment: RIG_API_KEY (the valet token, required), RIG_BASE_URL
(default http://127.0.0.1:8080/v1), RIG_MODEL (default deepseek/deepseek-v4.1-flash-1017).

Exit codes: 0 an answer, 2 usage or configuration error, 3 stopped by a limit,
4 stopped by a model API error, 130 stopped by Ctrl-C.";

const EXIT_ANSWER: u8 = 0;
const EXIT_USAGE: u8 = 2;
const EXIT_GUARD: u8 = 3;
const EXIT_API: u8 = 4;
/// 128 + SIGINT, as a shell reports a program that Ctrl-C ended.
const EXIT_INTERRUPTED: u8 = 130;

fn main() -> ExitCode {
    #[cfg(target_os = "wasi")]
    waos::link_startup();

    ExitCode::from(run())
}

fn run() -> u8 {
    let args = match std::env::args_os()
        .skip(1)
        .map(|a| a.into_string())
        .collect::<Result<Vec<String>, _>>()
    {
        Ok(args) => args,
        Err(_) => return usage_error("an argument is not valid UTF-8"),
    };
    let cli = match parse_args(args, Limits::default()) {
        Ok(Parsed::Run(cli)) => cli,
        Ok(Parsed::Help) => {
            println!("{USAGE}");
            return EXIT_ANSWER;
        }
        Ok(Parsed::Version) => {
            println!("rig {}", env!("CARGO_PKG_VERSION"));
            return EXIT_ANSWER;
        }
        Err(e) => return usage_error(&e),
    };
    let on_terminal = io::stdin().is_terminal();
    if cli.task.is_none() && !on_terminal {
        return usage_error("no task given");
    }
    let config = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("rig: {e}: set it to your valet token");
            return EXIT_USAGE;
        }
    };

    // A session is loaded before any model call; a bad one stops the run here (D28).
    let (session, history) = match &cli.session {
        None => (None, History::new()),
        Some(name) => match open_session(name.clone(), cli.limits.max_history) {
            Ok((session, history)) => (Some(session), history),
            Err(e) => {
                eprintln!("rig: {e}");
                return EXIT_USAGE;
            }
        },
    };

    // The file tools write only under the working directory (D20).
    let root = match std::env::current_dir().and_then(|cwd| Root::new(&cwd)) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("rig: cannot use the working directory: {e}");
            return EXIT_USAGE;
        }
    };

    // One terminal, asked by every tool that acts, except about what --yes granted.
    let grants = cli.grants;
    let mut terminal = TerminalConfirm::new(on_terminal, grants);
    let confirm = RefCell::new(Policy {
        grants,
        inner: &mut terminal,
    });
    let (mut ask_write, mut ask_edit, mut ask_shell) = (&confirm, &confirm, &confirm);
    let limits = cli.limits;
    let budget = WriteBudget::new(limits.max_written);
    let agent = Agent {
        client: ModelClient::new(&Host, &config, &limits, &CTRL_C),
        tools: Registry::with_file_tools(limits.tool_output)
            .with(
                WriteFile::new(&root, &budget, &mut ask_write, limits.max_file)
                    .granted(grants.write),
            )
            .with(
                EditFile::new(&root, &budget, &mut ask_edit, limits.max_file).granted(grants.write),
            )
            .with(
                ShellTool::new(
                    &Host,
                    &mut ask_shell,
                    RunLimits::from_limits(&limits),
                    &CTRL_C,
                )
                .granted(grants.shell),
            )
            .with(UpdatePlan),
        limits: limits.clone(),
        stop: &CTRL_C,
    };
    let mut runner = Runner {
        agent,
        history,
        budget: &budget,
        session,
        config: &config,
        stats: cli.stats,
        clean_answers: cli.task.is_none() && io::stdout().is_terminal(),
    };
    match &cli.task {
        Some(task) => {
            // Ctrl-C stops the run and does not just end rig: a running command is in a
            // process group of its own, which only rig can end (D16, D41).
            if let Err(e) = catch_interrupt() {
                eprintln!("rig: cannot catch Ctrl-C: {e}");
                return EXIT_USAGE;
            }
            match runner.run(task) {
                Outcome::Answer(_) => EXIT_ANSWER,
                Outcome::Stopped(stop) => exit_code(&stop),
            }
        }
        None => interactive::run(&mut runner),
    }
}

/// The agent and the conversation it works on, for one task or several.
struct Runner<'a> {
    agent: Agent<'a>,
    history: History,
    budget: &'a WriteBudget,
    session: Option<Session>,
    config: &'a Config,
    stats: bool,
    /// Control characters in answers are shown as `?` (D45).
    clean_answers: bool,
}

impl Runner<'_> {
    /// Runs `task` and prints everything about it: the events, the answer, why it stopped,
    /// what its plan left open and its stats.
    fn run(&mut self, task: &str) -> Outcome {
        self.budget.reset();
        let session = self.session.as_ref();
        let model = self.config.model.as_str();
        let mut save = |history: &History| match session {
            Some(s) => s.save(model, history),
            None => Ok(()),
        };
        // The last valid plan of this task, for what is left at the end (D33).
        let mut plan: Option<Plan> = None;
        // The first save failure is reported; repeats would only repeat it.
        let mut save_failed = false;
        // The terminal shows `^C` where the cursor was: the next line of ours starts anew.
        let mut on_new_line = false;
        let mut leave_interrupted_line = || {
            if CTRL_C.is_raised() && !on_new_line {
                on_new_line = true;
                eprintln!();
            }
        };
        let mut on_event = |event: Event| {
            leave_interrupted_line();
            match event {
                Event::SaveFailed { error } => {
                    if !save_failed {
                        save_failed = true;
                        let name = session.map(|s| s.name.as_str()).unwrap_or("");
                        eprintln!("{}", save_failed_line(name, error));
                    }
                }
                Event::ToolCall {
                    step,
                    name: UPDATE_PLAN,
                    arguments,
                } if let Some(new) = parse_plan(arguments) => {
                    eprintln!("{}", plan_lines(step, &new));
                    plan = Some(new);
                }
                other => print_event(other, self.clean_answers),
            }
        };
        let (outcome, stats) = self
            .agent
            .run(&mut self.history, task, &mut on_event, &mut save);
        leave_interrupted_line();

        if let Outcome::Stopped(stop) = &outcome {
            eprintln!("{}", stopped_line(stop));
            if let StopReason::Api(ApiError::Unreachable { .. }) = stop {
                eprintln!("{}", unreachable_hint(&self.config.base_url));
            }
        }
        if let Some(left) = plan.as_ref().and_then(plan_left) {
            eprintln!("{left}");
        }
        if self.stats {
            eprintln!("rig: {}", stats_line(&stats, peak_memory()));
        }
        outcome
    }
}

/// The session `name` in `$HOME/.local/state/rig/sessions`, loaded if its file exists, and
/// the history to start from; the start line is printed on stderr. The error is the line
/// to print after `rig: `.
fn open_session(name: SessionName, max_history: usize) -> Result<(Session, History), String> {
    let dir = session_dir(|k| std::env::var(k).ok())?;
    let mut session = Session::new(name, &dir);
    match session.load(max_history) {
        Ok(None) => {
            eprintln!("rig: session {} (new)", session.name);
            Ok((session, History::new()))
        }
        Ok(Some(file)) => {
            let SessionFile {
                updated, messages, ..
            } = file;
            let history = History::from_messages(messages);
            eprintln!(
                "{}",
                session_line(
                    session.name.as_str(),
                    history.len(),
                    history.bytes(),
                    updated
                )
            );
            Ok((session, history))
        }
        Err(e) => Err(format!("cannot load session {}: {e}", session.name)),
    }
}

fn usage_error(message: &str) -> u8 {
    eprintln!("rig: {message}\n\n{USAGE}");
    EXIT_USAGE
}

/// The command line, parsed.
#[derive(Debug, Clone, PartialEq)]
struct Cli {
    limits: Limits,
    grants: Grants,
    stats: bool,
    session: Option<SessionName>,
    /// `None` starts the interactive mode.
    task: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Parsed {
    Run(Box<Cli>),
    Help,
    Version,
}

/// Parses the flags and the task argument, if any, starting from `limits`. Flags take their
/// value as the next argument or after `=`; `--` ends the flags.
fn parse_args(args: impl IntoIterator<Item = String>, limits: Limits) -> Result<Parsed, String> {
    let mut cli = Cli {
        limits,
        grants: Grants::default(),
        stats: false,
        session: None,
        task: None,
    };
    let mut args = args.into_iter();
    let mut flags_done = false;
    while let Some(arg) = args.next() {
        if flags_done || !arg.starts_with('-') || arg == "-" {
            if cli.task.is_some() {
                return Err(format!(
                    "unexpected argument `{arg}`: give the task as one argument, in quotes"
                ));
            }
            cli.task = Some(arg);
            continue;
        }
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) => (f.to_owned(), Some(v.to_owned())),
            None => (arg.clone(), None),
        };
        let mut value = || -> Result<u64, String> {
            let v = inline
                .clone()
                .or_else(|| args.next())
                .ok_or_else(|| format!("{flag} needs a number"))?;
            match v.parse::<u64>() {
                Ok(n) if n > 0 => Ok(n),
                _ => Err(format!("{flag} needs a positive whole number, not `{v}`")),
            }
        };
        match flag.as_str() {
            "--" if inline.is_none() => flags_done = true,
            "-h" | "--help" if inline.is_none() => return Ok(Parsed::Help),
            "-V" | "--version" if inline.is_none() => return Ok(Parsed::Version),
            "--stats" if inline.is_none() => cli.stats = true,
            "--max-steps" => {
                cli.limits.max_steps =
                    u32::try_from(value()?).map_err(|_| "--max-steps is too large".to_owned())?
            }
            "--max-tokens" => cli.limits.max_tokens = value()?,
            "--max-seconds" => cli.limits.max_time = Duration::from_secs(value()?),
            "--session" => {
                let name = inline
                    .clone()
                    .or_else(|| args.next())
                    .ok_or("--session needs a name")?;
                cli.session = Some(SessionName::parse(&name)?);
            }
            "--yes" => {
                let kinds = inline
                    .clone()
                    .or_else(|| args.next())
                    .ok_or("--yes needs write, shell or all")?;
                cli.grants = cli.grants.and(Grants::parse(&kinds)?);
            }
            _ => return Err(format!("unknown option `{arg}`")),
        }
    }
    if cli.task.as_ref().is_some_and(|t| t.trim().is_empty()) {
        return Err("the task is empty".to_owned());
    }
    Ok(Parsed::Run(Box::new(cli)))
}

/// 3 for a guard, 4 for an API error, 130 for Ctrl-C.
fn exit_code(stop: &StopReason) -> u8 {
    match stop {
        StopReason::Api(_) => EXIT_API,
        StopReason::Interrupted => EXIT_INTERRUPTED,
        _ => EXIT_GUARD,
    }
}

/// Asks on the terminal before each shell command and file change (D16, D21). When stdin
/// is not a terminal, nothing is asked and every request gets `CannotAsk`; that is said
/// once on stderr, naming what `grants` leaves to be refused. Granted requests never get
/// here (`Policy`), so with everything granted the notice never appears.
struct TerminalConfirm {
    interactive: bool,
    grants: Grants,
    told: bool,
}

impl TerminalConfirm {
    fn new(interactive: bool, grants: Grants) -> TerminalConfirm {
        TerminalConfirm {
            interactive,
            grants,
            told: false,
        }
    }
}

impl Confirm for TerminalConfirm {
    fn confirm(&mut self, request: &Request) -> Decision {
        if !self.interactive {
            if !self.told {
                eprintln!("{}", not_a_terminal(self.grants));
                self.told = true;
            }
            return Decision::CannotAsk;
        }
        decision(read_answer(&mut Terminal::stdin(&CTRL_C), || {
            eprint!("{}", render(request));
            let _ = io::stderr().flush();
        }))
    }
}

/// What the answer means. At the end of input the question's own line is ended first; after
/// Ctrl-C `Runner::run` does that.
fn decision(answer: io::Result<Answer>) -> Decision {
    match answer {
        Ok(Answer::Yes) => Decision::Yes,
        Ok(Answer::No) => Decision::No,
        Ok(Answer::End) => {
            eprintln!();
            Decision::No
        }
        Ok(Answer::Interrupted) => Decision::Interrupted,
        Err(e) => {
            eprintln!("\nrig: cannot read an answer, so it is a no: {e}");
            Decision::No
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Parsed, String> {
        parse_args(args.iter().map(|s| s.to_string()), Limits::default())
    }

    fn cli(args: &[&str]) -> Cli {
        match parse(args) {
            Ok(Parsed::Run(c)) => *c,
            other => panic!("{args:?}: {other:?}"),
        }
    }

    #[test]
    fn defaults() {
        let c = cli(&["list the files"]);
        assert_eq!(c.task.as_deref(), Some("list the files"));
        assert_eq!(c.limits, Limits::default());
        assert!(!c.stats);
    }

    #[test]
    fn overrides() {
        let c = cli(&[
            "--max-steps",
            "5",
            "--max-tokens=1000",
            "--stats",
            "--max-seconds",
            "60",
            "do it",
        ]);
        assert_eq!(c.limits.max_steps, 5);
        assert_eq!(c.limits.max_tokens, 1000);
        assert_eq!(c.limits.max_time, Duration::from_secs(60));
        assert!(c.stats);
        assert_eq!(c.task.as_deref(), Some("do it"));
        // The flags change only their own limits.
        let d = Limits::default();
        assert_eq!(
            (c.limits.max_history, c.limits.shell_timeout),
            (d.max_history, d.shell_timeout)
        );
    }

    #[test]
    fn flags_after_the_task_and_double_dash() {
        assert_eq!(cli(&["task", "--stats"]).task.as_deref(), Some("task"));
        assert_eq!(cli(&["--", "--stats"]).task.as_deref(), Some("--stats"));
    }

    #[test]
    fn unknown_flag() {
        let e = parse(&["--max-step", "3", "task"]).unwrap_err();
        assert!(e.contains("unknown option `--max-step`"), "{e}");
        assert!(parse(&["--stats=yes", "task"]).is_err());
    }

    #[test]
    fn yes_takes_its_kinds_inline_or_as_the_next_argument() {
        let g = |write, shell| Grants { write, shell };
        assert_eq!(cli(&["task"]).grants, Grants::default());
        assert_eq!(cli(&["--yes=write", "task"]).grants, g(true, false));
        assert_eq!(cli(&["--yes", "shell", "task"]).grants, g(false, true));
        assert_eq!(cli(&["--yes=write,shell", "task"]).grants, g(true, true));
        assert_eq!(cli(&["task", "--yes=all"]).grants, g(true, true));
        // Given twice, the grants add up.
        assert_eq!(
            cli(&["--yes=write", "--yes=shell", "task"]).grants,
            g(true, true)
        );
        // The flag changes nothing else.
        let c = cli(&["--yes=all", "task"]);
        assert_eq!(
            (c.limits, c.stats, c.task.as_deref()),
            (Limits::default(), false, Some("task"))
        );
    }

    #[test]
    fn yes_errors_name_the_value() {
        assert_eq!(
            parse(&["--yes=read", "task"]).unwrap_err(),
            "--yes: unknown kind `read`; use write, shell or all"
        );
        assert_eq!(
            parse(&["--yes=", "task"]).unwrap_err(),
            "--yes needs write, shell or all, not ``"
        );
        assert_eq!(
            parse(&["--yes"]).unwrap_err(),
            "--yes needs write, shell or all"
        );
        // A bare --yes takes the next argument as its kinds, even the task.
        assert_eq!(
            parse(&["--yes", "list the files"]).unwrap_err(),
            "--yes: unknown kind `list the files`; use write, shell or all"
        );
    }

    #[test]
    fn missing_task() {
        assert_eq!(cli(&[]).task, None);
        assert!(cli(&["--stats"]).task.is_none() && cli(&["--stats"]).stats);
        assert_eq!(parse(&["  "]).unwrap_err(), "the task is empty");
    }

    #[test]
    fn two_tasks() {
        let e = parse(&["list", "files"]).unwrap_err();
        assert!(e.contains("in quotes"), "{e}");
    }

    #[test]
    fn bad_values() {
        for args in [
            &["--max-steps"][..],
            &["--max-steps", "task"],
            &["--max-steps", "0", "task"],
            &["--max-steps", "-1", "task"],
            &["--max-tokens", "1e5", "task"],
            &["--max-steps", "99999999999", "task"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn help() {
        assert_eq!(parse(&["--help"]), Ok(Parsed::Help));
        assert_eq!(parse(&["-h", "task"]), Ok(Parsed::Help));
    }

    #[test]
    fn version() {
        assert_eq!(parse(&["--version"]), Ok(Parsed::Version));
        assert_eq!(parse(&["-V", "task"]), Ok(Parsed::Version));
        assert!(parse(&["--version=1"]).is_err());
        // After `--` it is a task.
        assert_eq!(cli(&["--", "--version"]).task.as_deref(), Some("--version"));
    }

    #[test]
    fn exit_codes() {
        assert_eq!(exit_code(&StopReason::StepLimit { steps: 3 }), 3);
        assert_eq!(
            exit_code(&StopReason::Stalled {
                replies: 2,
                kind: rig::agent::StallKind::Empty
            }),
            3
        );
        assert_eq!(
            exit_code(&StopReason::TimeLimit {
                elapsed: Duration::from_secs(1)
            }),
            3
        );
        let unreachable = ApiError::Unreachable {
            detail: "refused".into(),
        };
        assert_eq!(exit_code(&StopReason::Api(unreachable)), 4);
        assert_eq!(exit_code(&StopReason::Interrupted), 130);
    }

    #[test]
    fn only_a_yes_is_a_yes() {
        assert_eq!(decision(Ok(Answer::Yes)), Decision::Yes);
        assert_eq!(decision(Ok(Answer::No)), Decision::No);
        assert_eq!(decision(Ok(Answer::End)), Decision::No);
        assert_eq!(decision(Ok(Answer::Interrupted)), Decision::Interrupted);
        assert_eq!(decision(Err(io::Error::other("x"))), Decision::No);
    }

    #[test]
    fn session_takes_a_valid_name_inline_or_as_the_next_argument() {
        assert_eq!(cli(&["task"]).session, None);
        let s1 = SessionName::parse("s1").unwrap();
        assert_eq!(cli(&["--session", "s1", "task"]).session, Some(s1.clone()));
        assert_eq!(cli(&["task", "--session=s1"]).session, Some(s1));
        let e = parse(&["--session", "../x", "task"]).unwrap_err();
        assert!(e.starts_with("invalid session name \"../x\""), "{e}");
        assert!(parse(&["--session=", "task"]).is_err());
        assert_eq!(parse(&["--session"]).unwrap_err(), "--session needs a name");
    }
}
