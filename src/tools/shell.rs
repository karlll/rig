//! The `shell` tool (D15–D17): asks the user before each command, then runs it with the
//! platform's shell (`/bin/sh` on macOS, `/bin/hush` in waos), with a timeout that kills
//! its process group and a cap on each stream.

use std::fmt::Write;
use std::time::{Duration, Instant};

use super::confirm::{CANNOT_ASK, Confirm, DECLINED, Decision, Request};
use super::{Output, Tool, string_arg};
use crate::agent::NOT_RUN;
use crate::api::ToolSchema;
use crate::interrupt::Interrupt;
use crate::platform::{Platform, RunLimits, RunOutput, SHELL, SHELL_KIND};

/// The tool's name.
pub const SHELL_TOOL: &str = "shell";

/// How the result of a command that the user's interrupt ended begins.
const STOPPED: &str = "killed: the user stopped the task";

pub struct ShellTool<'a> {
    platform: &'a dyn Platform,
    confirm: &'a mut dyn Confirm,
    limits: RunLimits,
    stop: &'a Interrupt,
    granted: bool,
    paused: Duration,
}

impl<'a> ShellTool<'a> {
    /// `stop` ends a running command as the timeout does.
    pub fn new(
        platform: &'a dyn Platform,
        confirm: &'a mut dyn Confirm,
        limits: RunLimits,
        stop: &'a Interrupt,
    ) -> ShellTool<'a> {
        ShellTool {
            platform,
            confirm,
            limits,
            stop,
            granted: false,
            paused: Duration::ZERO,
        }
    }

    /// Whether `--yes=shell` lets commands run without asking; the description then does
    /// not promise that the user confirms them.
    pub fn granted(mut self, granted: bool) -> ShellTool<'a> {
        self.granted = granted;
        self
    }
}

impl Tool for ShellTool<'_> {
    fn name(&self) -> &'static str {
        SHELL_TOOL
    }

    fn schema(&self) -> ToolSchema {
        let asked = if self.granted {
            ""
        } else {
            " The user confirms each command first and may refuse."
        };
        let description = format!(
            "Run a command line with {SHELL_KIND} in the working directory and return its \
             exit status, stdout and stderr.{asked} stdin is empty, so nothing interactive \
             works. Commands are killed after {}; each stream is cut at {} bytes.",
            duration(self.limits.timeout),
            self.limits.max_output,
        );
        ToolSchema::function(
            SHELL_TOOL,
            &description,
            serde_json::json!({
                "type": "object",
                "properties": {
                    "command": {"type": "string", "description": "The command line, e.g. `ls -la | head`."}
                },
                "required": ["command"],
            }),
        )
    }

    fn run(&mut self, arguments: &serde_json::Value) -> Output {
        let command = match string_arg(arguments, "command") {
            Ok(c) => c,
            Err(e) => return e,
        };
        let asked = Instant::now();
        let decision = self.confirm.confirm(&Request::Command { command });
        self.paused += asked.elapsed();
        match decision {
            Decision::Yes => {}
            Decision::No => return Output::from(DECLINED.to_owned()),
            Decision::CannotAsk => return Output::from(CANNOT_ASK.to_owned()),
            Decision::Interrupted => return Output::from(NOT_RUN.to_owned()),
        }
        Output::from(
            match self.platform.run_shell(command, &self.limits, self.stop) {
                Ok(out) => format_output(&out, self.limits.timeout),
                Err(e) => format!("error: cannot run {SHELL}: {e}"),
            },
        )
    }

    fn take_paused(&mut self) -> Duration {
        std::mem::take(&mut self.paused)
    }
}

/// `exit status: N` (or how the command ended), then a `stdout:` and a `stderr:` section,
/// each followed by `[truncated]` when bytes are missing.
fn format_output(out: &RunOutput, timeout: Duration) -> String {
    let mut text = match (out.timed_out, out.status) {
        _ if out.interrupted => format!("{STOPPED}\n"),
        (true, _) => format!("killed after {}\n", duration(timeout)),
        (false, Some(code)) => format!("exit status: {code}\n"),
        (false, None) => "killed by a signal\n".to_owned(),
    };
    for (name, bytes, truncated) in [
        ("stdout", &out.stdout, out.stdout_truncated),
        ("stderr", &out.stderr, out.stderr_truncated),
    ] {
        if bytes.is_empty() && !truncated {
            let _ = writeln!(text, "{name}: (empty)");
            continue;
        }
        let _ = writeln!(text, "{name}:");
        text.push_str(&String::from_utf8_lossy(bytes));
        if !text.ends_with('\n') {
            text.push('\n');
        }
        if truncated {
            text.push_str("[truncated]\n");
        }
    }
    text.pop(); // the last newline
    text
}

/// `30 s`, or `1500 ms` when not a whole number of seconds.
fn duration(d: Duration) -> String {
    if d.subsec_nanos() == 0 {
        format!("{} s", d.as_secs())
    } else {
        format!("{} ms", d.as_millis())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{HttpLimits, Reply};
    use serde_json::json;
    use std::cell::RefCell;
    use std::io;

    static NEVER: Interrupt = Interrupt::new();

    /// Records the commands it is asked to run and answers each with a copy of `output`.
    struct FakePlatform {
        ran: RefCell<Vec<String>>,
        output: fn() -> io::Result<RunOutput>,
    }

    impl Platform for FakePlatform {
        fn post(
            &self,
            _: &str,
            _: &[(&str, &str)],
            _: &[u8],
            _: &HttpLimits,
            _: &Interrupt,
        ) -> io::Result<Reply> {
            unreachable!("the shell tool makes no HTTP calls")
        }
        fn run_shell(&self, command: &str, _: &RunLimits, _: &Interrupt) -> io::Result<RunOutput> {
            self.ran.borrow_mut().push(command.to_owned());
            (self.output)()
        }
    }

    /// Answers from a list, waiting `delay` before each answer.
    struct FakeConfirm {
        answers: Vec<Decision>,
        asked: Vec<String>,
        delay: Duration,
    }

    impl Confirm for FakeConfirm {
        fn confirm(&mut self, request: &Request) -> Decision {
            let Request::Command { command } = request else {
                panic!("the shell asks only about commands: {request:?}")
            };
            self.asked.push((*command).to_owned());
            std::thread::sleep(self.delay);
            self.answers.remove(0)
        }
    }

    fn confirm(answers: &[bool]) -> FakeConfirm {
        FakeConfirm {
            answers: answers.iter().map(|&a| Decision::from(a)).collect(),
            asked: Vec::new(),
            delay: Duration::ZERO,
        }
    }

    fn ok_output() -> io::Result<RunOutput> {
        Ok(RunOutput {
            status: Some(3),
            stdout: b"hi\n".to_vec(),
            stderr: b"err\n".to_vec(),
            stdout_truncated: false,
            stderr_truncated: false,
            timed_out: false,
            interrupted: false,
        })
    }

    fn platform(output: fn() -> io::Result<RunOutput>) -> FakePlatform {
        FakePlatform {
            ran: RefCell::new(Vec::new()),
            output,
        }
    }

    const LIMITS: RunLimits = RunLimits {
        timeout: Duration::from_secs(30),
        max_output: 8192,
    };

    fn run(tool: &mut ShellTool, command: &str) -> String {
        tool.run(&json!({ "command": command })).text
    }

    #[test]
    fn refused_runs_nothing() {
        let p = platform(ok_output);
        let mut c = confirm(&[false]);
        let mut tool = ShellTool::new(&p, &mut c, LIMITS, &NEVER);
        assert_eq!(run(&mut tool, "rm -rf /"), DECLINED);
        assert!(p.ran.borrow().is_empty());
        assert_eq!(c.asked, ["rm -rf /"]);
    }

    #[test]
    fn cannot_ask_runs_nothing_and_says_so() {
        let p = platform(ok_output);
        let mut c = confirm(&[]);
        c.answers.push(Decision::CannotAsk);
        let mut tool = ShellTool::new(&p, &mut c, LIMITS, &NEVER);
        assert_eq!(run(&mut tool, "echo hello"), CANNOT_ASK);
        assert!(p.ran.borrow().is_empty());
        assert_eq!(c.asked, ["echo hello"]);
    }

    #[test]
    fn accepted_gives_the_formatted_output() {
        let p = platform(ok_output);
        let mut c = confirm(&[true]);
        let mut tool = ShellTool::new(&p, &mut c, LIMITS, &NEVER);
        assert_eq!(
            run(&mut tool, "echo hi; echo err >&2; exit 3"),
            "exit status: 3\nstdout:\nhi\nstderr:\nerr"
        );
        assert_eq!(*p.ran.borrow(), ["echo hi; echo err >&2; exit 3"]);
    }

    #[test]
    fn missing_command_asks_nothing() {
        let p = platform(ok_output);
        let mut c = confirm(&[]);
        let mut tool = ShellTool::new(&p, &mut c, LIMITS, &NEVER);
        assert_eq!(
            tool.run(&json!({"cmd": "ls"})).text,
            "error: missing string argument `command`"
        );
        assert!(c.asked.is_empty());
    }

    #[test]
    fn a_shell_that_does_not_start_is_an_error_result() {
        let p = platform(|| Err(io::Error::from(io::ErrorKind::NotFound)));
        let mut c = confirm(&[true]);
        let mut tool = ShellTool::new(&p, &mut c, LIMITS, &NEVER);
        let out = run(&mut tool, "ls");
        assert!(
            out.starts_with(&format!("error: cannot run {SHELL}: ")),
            "{out}"
        );
    }

    #[test]
    fn time_spent_asking_is_reported_once() {
        let p = platform(ok_output);
        let mut c = confirm(&[true, false]);
        c.delay = Duration::from_millis(30);
        let mut tool = ShellTool::new(&p, &mut c, LIMITS, &NEVER);
        run(&mut tool, "a");
        run(&mut tool, "b");
        let paused = tool.take_paused();
        assert!(paused >= Duration::from_millis(60), "{paused:?}");
        assert_eq!(tool.take_paused(), Duration::ZERO);
    }

    #[test]
    fn registry_sums_the_paused_time() {
        let p = platform(ok_output);
        let mut c = confirm(&[true]);
        c.delay = Duration::from_millis(20);
        let mut r = crate::tools::Registry::with_file_tools(16384)
            .with(ShellTool::new(&p, &mut c, LIMITS, &NEVER));
        let call = crate::api::ToolCall {
            id: "c".into(),
            kind: "function".into(),
            function: crate::api::FunctionCall {
                name: "shell".into(),
                arguments: r#"{"command":"ls"}"#.into(),
            },
        };
        assert!(r.run(&call).starts_with("exit status: 3"));
        assert!(r.take_paused() >= Duration::from_millis(20));
        assert_eq!(r.take_paused(), Duration::ZERO);
    }

    #[test]
    fn schema_names_the_shell_and_requires_command() {
        let p = platform(ok_output);
        let mut c = confirm(&[]);
        let tool = ShellTool::new(&p, &mut c, LIMITS, &NEVER);
        let v = serde_json::to_value(tool.schema()).unwrap();
        assert_eq!(v["type"], "function");
        assert_eq!(v["function"]["name"], "shell");
        let d = v["function"]["description"].as_str().unwrap();
        assert!(d.contains(SHELL_KIND) && d.contains("30 s"), "{d}");
        assert_eq!(v["function"]["parameters"]["required"], json!(["command"]));
        assert!(d.contains("The user confirms each command"), "{d}");
    }

    #[test]
    fn a_granted_shell_does_not_promise_a_prompt() {
        let p = platform(ok_output);
        let mut c = confirm(&[]);
        let tool = ShellTool::new(&p, &mut c, LIMITS, &NEVER).granted(true);
        let v = serde_json::to_value(tool.schema()).unwrap();
        let d = v["function"]["description"].as_str().unwrap();
        assert!(!d.contains("confirms"), "{d}");
        assert!(d.contains("stdout and stderr. stdin is empty"), "{d}");
    }

    fn output(stdout: &[u8], stdout_truncated: bool) -> RunOutput {
        RunOutput {
            status: Some(0),
            stdout: stdout.to_vec(),
            stderr: Vec::new(),
            stdout_truncated,
            stderr_truncated: false,
            timed_out: false,
            interrupted: false,
        }
    }

    #[test]
    fn format_marks_empty_and_truncated_streams() {
        assert_eq!(
            format_output(&output(b"", false), LIMITS.timeout),
            "exit status: 0\nstdout: (empty)\nstderr: (empty)"
        );
        assert_eq!(
            format_output(&output(b"yyy", true), LIMITS.timeout),
            "exit status: 0\nstdout:\nyyy\n[truncated]\nstderr: (empty)"
        );
    }

    #[test]
    fn format_says_how_the_command_ended() {
        let mut out = output(b"x\n", false);
        out.timed_out = true;
        out.status = None;
        assert!(format_output(&out, Duration::from_secs(30)).starts_with("killed after 30 s\n"));
        assert!(
            format_output(&out, Duration::from_millis(1500)).starts_with("killed after 1500 ms\n")
        );
        out.timed_out = false;
        assert!(format_output(&out, LIMITS.timeout).starts_with("killed by a signal\n"));
    }

    #[test]
    fn invalid_utf8_is_replaced() {
        assert_eq!(
            format_output(&output(b"a\xffb", false), LIMITS.timeout),
            "exit status: 0\nstdout:\na\u{fffd}b\nstderr: (empty)"
        );
    }

    #[test]
    fn an_interrupted_command_says_that_the_user_stopped_it() {
        let mut out = ok_output().unwrap();
        out.status = None;
        out.interrupted = true;
        assert_eq!(
            format_output(&out, Duration::from_secs(30)),
            "killed: the user stopped the task\nstdout:\nhi\nstderr:\nerr"
        );
    }
}
