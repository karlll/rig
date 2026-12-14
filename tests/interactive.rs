//! The built `rig` binary in a pseudo-terminal, against the fake model (plans/m4.md, T3
//! and T4).
#![cfg(not(target_os = "wasi"))]

mod common;

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::ptr::null_mut;
use std::time::{Duration, Instant};

use common::{FakeModel, Scripted, answer, tool_call};
use rig::tools::DECLINED;
use serde_json::{Value, json};

/// How long anything may take; far more than it does, for a loaded machine.
const PATIENCE: Duration = Duration::from_secs(20);

const PROMPT: &str = "rig> ";
const CTRL_C: &str = "\x03";
const CTRL_D: &str = "\x04";

/// A pseudo-terminal and everything that has appeared on it.
struct Pty {
    keys: File,
    tty: File,
    screen: String,
}

impl Pty {
    fn new() -> Pty {
        let (mut master, mut slave) = (-1, -1);
        // SAFETY: both fds are written by `openpty` and owned by nobody else.
        let (keys, tty) = unsafe {
            let r = libc::openpty(&mut master, &mut slave, null_mut(), null_mut(), null_mut());
            assert_eq!(r, 0, "{}", io::Error::last_os_error());
            // The child must not hold the typing side.
            libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC);
            (File::from_raw_fd(master), File::from_raw_fd(slave))
        };
        Pty {
            keys,
            tty,
            screen: String::new(),
        }
    }

    fn type_keys(&mut self, keys: &str) {
        self.keys.write_all(keys.as_bytes()).unwrap();
    }

    /// Starts rig in `dir` from a shell that has this as its controlling terminal, as in
    /// real use. The shell prints the terminal's settings before and after ([`settings`]),
    /// and ends with rig's exit code. (Without a shell rig would lead the session, and macOS
    /// takes the terminal away when the leader ends, so nobody could look at it.)
    fn rig(&self, dir: &TempDir, model: &FakeModel, args: &[&str]) -> Rig {
        let stdio = || Stdio::from(self.tty.try_clone().unwrap());
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c")
            .arg(r#"stty -g; "$0" "$@"; code=$?; stty -g; exit $code"#)
            .arg(env!("CARGO_BIN_EXE_rig"))
            .args(args)
            .current_dir(&dir.0)
            .env_remove("RIG_MODEL")
            .env("HOME", &dir.0)
            .env("RIG_BASE_URL", model.base_url())
            .env("RIG_API_KEY", "valet-pty-test-token")
            .stdin(stdio())
            .stdout(stdio())
            .stderr(stdio());
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                // Ignored when the tests run in the background of a script, and inherited.
                libc::signal(libc::SIGINT, libc::SIG_DFL);
                Ok(())
            });
        }
        Rig(cmd.spawn().unwrap())
    }

    /// Adds what appears within `wait` to the screen; false when nothing did.
    fn look(&mut self, wait: Duration) -> bool {
        let mut p = libc::pollfd {
            fd: self.keys.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `p` is one live pollfd.
        if unsafe { libc::poll(&mut p, 1, wait.as_millis() as i32) } <= 0 {
            return false;
        }
        let mut buf = [0; 4096];
        let n = self.keys.read(&mut buf).unwrap_or(0);
        self.screen.push_str(&String::from_utf8_lossy(&buf[..n]));
        n > 0
    }

    /// Waits until `done`, looking at the screen meanwhile.
    fn until(&mut self, what: &str, done: impl Fn(&Pty) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(
                start.elapsed() < PATIENCE,
                "waiting for {what}:\n{}",
                self.screen
            );
            self.look(Duration::from_millis(20));
        }
    }

    /// Waits until `text` is on the screen.
    fn wait_for(&mut self, text: &str) {
        self.until(text, |p| p.screen.contains(text));
    }

    /// Waits until rig has prompted `n` times in all.
    fn wait_prompt(&mut self, n: usize) {
        self.until(&format!("prompt {n}"), |p| {
            p.screen.matches(PROMPT).count() >= n
        });
        assert_eq!(self.screen.matches(PROMPT).count(), n, "{}", self.screen);
    }

    /// Ctrl-D at the prompt: rig ends with 0 and the terminal is as it was.
    fn leave(&mut self, rig: &mut Rig) {
        self.type_keys(CTRL_D);
        assert_eq!(self.wait_exit(rig), Some(0), "{}", self.screen);
        let settings = self.settings();
        assert_eq!(settings.len(), 2, "{}", self.screen);
        assert_eq!(settings[0], settings[1]);
    }

    /// Waits for rig to end; its exit code.
    fn wait_exit(&mut self, rig: &mut Rig) -> Option<i32> {
        let start = Instant::now();
        loop {
            while self.look(Duration::from_millis(20)) {}
            if let Some(status) = rig.0.try_wait().unwrap() {
                while self.look(Duration::ZERO) {}
                return status.code();
            }
            assert!(
                start.elapsed() < PATIENCE,
                "still running:\n{}",
                self.screen
            );
        }
    }

    /// The terminal's settings as `stty -g` gave them, before and after rig.
    fn settings(&self) -> Vec<&str> {
        self.screen
            .match_indices("gfmt1:")
            .map(|(i, _)| self.screen[i..].lines().next().unwrap().trim_end())
            .collect()
    }
}

/// A running rig and its shell, killed if the test ends before it does.
struct Rig(Child);

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A fresh directory under the system temp dir, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("rig-pty-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs a task whose one command makes the file `ran`, with `before` typed before rig
/// starts and `after` once it has asked. Whether the command ran, and its result.
fn one_question(name: &str, before: &str, after: &str) -> (bool, String) {
    let dir = TempDir::new(name);
    let model = FakeModel::start(vec![
        tool_call("shell", json!({"command": "touch ran"})),
        answer("All done."),
    ]);
    let mut pty = Pty::new();
    pty.type_keys(before);
    let mut rig = pty.rig(&dir, &model, &["touch a file"]);
    pty.wait_for("rig: run `touch ran`? [y/N] ");
    pty.type_keys(after);
    assert_eq!(pty.wait_exit(&mut rig), Some(0), "{}", pty.screen);
    assert!(pty.screen.contains("All done."), "{}", pty.screen);
    let settings = pty.settings();
    assert_eq!(settings.len(), 2, "{}", pty.screen);
    assert_eq!(settings[0], settings[1]);

    let requests = model.requests();
    let result = requests[1]["messages"].as_array().unwrap().last().unwrap()["content"].clone();
    (dir.0.join("ran").exists(), result.as_str().unwrap().into())
}

#[test]
fn earlier_input_does_not_answer_a_question() {
    let (ran, result) = one_question("before", "y\ny", "\n");
    assert!(!ran);
    assert_eq!(result, DECLINED);
}

#[test]
fn a_yes_after_the_question_runs_the_command() {
    let (ran, result) = one_question("after", "", "y\n");
    assert!(ran);
    assert!(result.contains("exit status: 0"), "{result}");
    // Also when something was typed earlier.
    assert!(one_question("both", "n\nn", "y\n").0);
}

/// `rig` without a task, at its first prompt.
fn interactive(dir: &TempDir, model: &FakeModel, args: &[&str]) -> (Pty, Rig) {
    let mut pty = Pty::new();
    let rig = pty.rig(dir, model, args);
    pty.wait_prompt(1);
    (pty, rig)
}

/// The content of a request's user messages: the tasks so far.
fn tasks(request: &Value) -> Vec<&str> {
    let messages = request["messages"].as_array().unwrap();
    messages
        .iter()
        .filter(|m| m["role"] == "user")
        .map(|m| m["content"].as_str().unwrap())
        .collect()
}

#[test]
fn the_second_task_continues_the_first() {
    let dir = TempDir::new("two");
    let model = FakeModel::start(vec![answer("It is 42."), answer("Because.")]);
    let (mut pty, mut rig) = interactive(&dir, &model, &["--stats"]);
    pty.type_keys("what is it?\n");
    pty.wait_prompt(2);
    // An empty line is only a new prompt.
    pty.type_keys("\n");
    pty.wait_prompt(3);
    pty.type_keys("and why?\n");
    pty.wait_prompt(4);
    assert!(pty.screen.contains("\nIt is 42."), "{}", pty.screen);
    assert!(pty.screen.contains("\nBecause."), "{}", pty.screen);
    // The stats are each task's own.
    assert_eq!(pty.screen.matches("stats: 1 steps, 100 tokens").count(), 2);
    pty.leave(&mut rig);

    let requests = model.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(tasks(&requests[1]), ["what is it?", "and why?"]);
    assert_eq!(requests[1]["messages"][2]["content"], "It is 42.");
}

#[test]
fn ctrl_c_stops_the_task_and_not_rig() {
    let dir = TempDir::new("ctrl-c");
    let model = FakeModel::start(vec![
        Scripted::Hang(Duration::from_secs(60)),
        answer("After the model call."),
        tool_call(
            "shell",
            json!({"command": "touch started; sleep 30; touch late"}),
        ),
        answer("After the command."),
        tool_call("shell", json!({"command": "touch asked"})),
        answer("After the question."),
    ]);
    let (mut pty, mut rig) = interactive(&dir, &model, &[]);

    // In a model call that hangs.
    pty.type_keys("one\n");
    pty.until("the first request", |_| model.requests().len() == 1);
    pty.type_keys(CTRL_C);
    pty.wait_prompt(2);
    assert_eq!(pty.screen.matches("\nrig: stopped: interrupted").count(), 1);

    // At the prompt, with a half-typed line. The abandoned call is still running.
    pty.type_keys("dropped");
    pty.type_keys(CTRL_C);
    pty.wait_prompt(3);
    pty.type_keys("two\n");
    pty.wait_prompt(4);
    assert!(pty.screen.contains("After the model call."));

    // In a command.
    pty.type_keys("three\n");
    pty.wait_for("[y/N] ");
    pty.type_keys("y\n");
    pty.until("the command", |_| dir.0.join("started").exists());
    pty.type_keys(CTRL_C);
    pty.wait_prompt(5);
    assert!(
        pty.screen
            .contains("\nrig: [1] shell: killed: the user stopped the task"),
        "{}",
        pty.screen
    );
    assert_eq!(pty.screen.matches("\nrig: stopped: interrupted").count(), 2);
    pty.type_keys("four\n");
    pty.wait_prompt(6);
    assert!(pty.screen.contains("After the command."));

    // At a question.
    pty.type_keys("five\n");
    pty.wait_for("run `touch asked`? [y/N] ");
    pty.type_keys(CTRL_C);
    pty.wait_prompt(7);
    assert_eq!(pty.screen.matches("\nrig: stopped: interrupted").count(), 3);
    pty.type_keys("six\n");
    pty.wait_prompt(8);
    assert!(pty.screen.contains("After the question."));
    pty.leave(&mut rig);

    assert!(!dir.0.join("asked").exists() && !dir.0.join("late").exists());
    let requests = model.requests();
    assert_eq!(requests.len(), 6);
    assert_eq!(
        tasks(&requests[5]),
        ["one", "two", "three", "four", "five", "six"]
    );
}

#[test]
fn a_second_ctrl_c_ends_rig() {
    let dir = TempDir::new("second");
    // A process that leaves the group and holds the output: after the first Ctrl-C rig
    // waits a second for it (READER_GRACE).
    let command =
        "perl -MPOSIX -e 'fork and exit; POSIX::setsid(); sleep 5'; touch started; sleep 30";
    let model = FakeModel::start(vec![
        tool_call("shell", json!({"command": command})),
        answer("Never said."),
    ]);
    let (mut pty, mut rig) = interactive(&dir, &model, &["--yes=shell"]);
    pty.type_keys("go\n");
    pty.until("the command", |_| dir.0.join("started").exists());
    pty.type_keys(CTRL_C);
    pty.wait_for("^C");
    // Until rig has taken the first one; well within the second it then waits.
    std::thread::sleep(Duration::from_millis(200));
    pty.type_keys(CTRL_C);
    let code = pty.wait_exit(&mut rig);
    assert_ne!(code, Some(0), "{}", pty.screen);
    assert_eq!(pty.screen.matches(PROMPT).count(), 1, "{}", pty.screen);
    assert!(!pty.screen.contains("rig: stopped"), "{}", pty.screen);
}

/// Whether process group `pgid` is gone, allowing a moment for its members to be reaped.
fn group_gone(pgid: i32) -> bool {
    (0..100).any(|_| {
        // SAFETY: signal 0 only checks that the group exists.
        let r = unsafe { libc::kill(-pgid, 0) };
        let gone = r == -1 && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        if !gone {
            std::thread::sleep(Duration::from_millis(20));
        }
        gone
    })
}

#[test]
fn ctrl_c_in_a_single_task_kills_its_command_and_exits_130() {
    let dir = TempDir::new("single-command");
    // The shell leads the command's process group, so its pid is the group's id.
    let command = "echo $$ > pid; touch started; sleep 30 & sleep 30; touch late";
    let model = FakeModel::start(vec![
        tool_call("shell", json!({"command": command})),
        answer("Never said."),
    ]);
    let mut pty = Pty::new();
    let mut rig = pty.rig(&dir, &model, &["--yes=shell", "--session", "s", "go"]);
    pty.until("the command", |_| dir.0.join("started").exists());
    pty.type_keys(CTRL_C);
    assert_eq!(pty.wait_exit(&mut rig), Some(130), "{}", pty.screen);

    let pid = fs::read_to_string(dir.0.join("pid")).unwrap();
    let pgid = pid.trim().parse().unwrap();
    assert!(group_gone(pgid), "process group {pgid} still alive");
    assert!(!dir.0.join("late").exists());
    assert!(
        pty.screen.contains("\nrig: stopped: interrupted"),
        "{}",
        pty.screen
    );
    assert_eq!(model.requests().len(), 1);
    // The interrupted step is in the session.
    let session = dir.0.join(".local/state/rig/sessions/s.json");
    let session = fs::read_to_string(session).unwrap();
    assert!(session.contains("the user stopped the task"), "{session}");
}

#[test]
fn ctrl_c_in_a_single_tasks_model_call_or_question_exits_130() {
    let dir = TempDir::new("single-call");
    let model = FakeModel::start(vec![Scripted::Hang(Duration::from_secs(60))]);
    let mut pty = Pty::new();
    let mut rig = pty.rig(&dir, &model, &["go"]);
    pty.until("the request", |_| model.requests().len() == 1);
    pty.type_keys(CTRL_C);
    assert_eq!(pty.wait_exit(&mut rig), Some(130), "{}", pty.screen);

    let model = FakeModel::start(vec![tool_call("shell", json!({"command": "touch asked"}))]);
    let mut pty = Pty::new();
    let mut rig = pty.rig(&dir, &model, &["go"]);
    pty.wait_for("run `touch asked`? [y/N] ");
    pty.type_keys(CTRL_C);
    assert_eq!(pty.wait_exit(&mut rig), Some(130), "{}", pty.screen);
    assert!(!dir.0.join("asked").exists());
    let settings = pty.settings();
    assert_eq!(settings.len(), 2, "{}", pty.screen);
    assert_eq!(settings[0], settings[1]);
}

#[test]
fn a_guards_stop_returns_to_the_prompt() {
    let dir = TempDir::new("guard");
    let model = FakeModel::start(vec![
        tool_call("list_dir", json!({"path": "."})),
        answer("Fine now."),
    ]);
    let (mut pty, mut rig) = interactive(&dir, &model, &["--max-steps", "1"]);
    pty.type_keys("one\n");
    pty.wait_prompt(2);
    assert!(
        pty.screen.contains("rig: stopped: step limit reached"),
        "{}",
        pty.screen
    );
    pty.type_keys("two\n");
    pty.wait_prompt(3);
    assert!(pty.screen.contains("Fine now."), "{}", pty.screen);
    pty.leave(&mut rig);
}

#[test]
fn a_paste_is_one_task() {
    let dir = TempDir::new("paste");
    let model = FakeModel::start(vec![answer("Read.")]);
    let (mut pty, mut rig) = interactive(&dir, &model, &[]);
    pty.type_keys("first\nsecond\nthird");
    // Well after the paste was taken: nothing starts before Enter.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(model.requests().len(), 0);
    pty.type_keys("\n");
    pty.wait_prompt(2);
    pty.leave(&mut rig);
    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(tasks(&requests[0]), ["first\nsecond\nthird"]);
}

#[test]
fn a_task_over_the_cap_is_refused() {
    let dir = TempDir::new("cap");
    let model = FakeModel::start(vec![answer("Short.")]);
    let (mut pty, mut rig) = interactive(&dir, &model, &[]);
    // In pieces, and the echo read in between, so that neither side's buffer fills.
    let line = format!("{}\n", "x".repeat(500));
    for _ in 0..140 {
        pty.type_keys(&line);
        while pty.look(Duration::ZERO) {}
    }
    pty.wait_for("rig: a task can be at most 65 536 bytes");
    pty.wait_prompt(2);
    pty.type_keys("short\n");
    pty.wait_prompt(3);
    pty.leave(&mut rig);
    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(tasks(&requests[0]), ["short"]);
}

#[test]
fn control_characters_in_an_answer_are_shown_as_question_marks() {
    let dir = TempDir::new("escape");
    let model = FakeModel::start(vec![answer("a\x1b[2Jb\tc\nd")]);
    let (mut pty, mut rig) = interactive(&dir, &model, &[]);
    pty.type_keys("one\n");
    pty.wait_prompt(2);
    assert!(pty.screen.contains("a?[2Jb\tc\r\nd"), "{:?}", pty.screen);
    assert!(!pty.screen.contains('\x1b'), "{:?}", pty.screen);
    pty.leave(&mut rig);
}

#[test]
fn a_session_holds_every_task() {
    let dir = TempDir::new("session");
    let model = FakeModel::start(vec![answer("One."), answer("Two.")]);
    let (mut pty, mut rig) = interactive(&dir, &model, &["--session", "s"]);
    pty.type_keys("first task\n");
    pty.wait_prompt(2);
    pty.type_keys("second task\n");
    pty.wait_prompt(3);
    pty.leave(&mut rig);
    let file = fs::read(dir.0.join(".local/state/rig/sessions/s.json")).unwrap();
    let file: Value = serde_json::from_slice(&file).unwrap();
    assert_eq!(tasks(&file), ["first task", "second task"]);
}

/// Fills the conversation with one answer, then tries twice to go on. What rig says.
fn full_conversation(name: &str, args: &[&str]) -> String {
    let dir = TempDir::new(name);
    // Lines, since the history cannot be trimmed of an answer.
    let model = FakeModel::start(vec![answer(&"0123456789\n".repeat(50_000))]);
    let (mut pty, mut rig) = interactive(&dir, &model, args);
    pty.type_keys("write a lot\n");
    pty.wait_prompt(2);
    pty.type_keys("go on\n");
    pty.wait_prompt(3);
    pty.type_keys("go on\n");
    pty.wait_prompt(4);
    pty.leave(&mut rig);
    assert_eq!(model.requests().len(), 1);
    pty.screen.rsplit("0123456789").next().unwrap().to_owned()
}

#[test]
fn a_full_conversation_is_said() {
    let full = "rig: this conversation is full; start rig again for a new one";
    let said = full_conversation("full", &[]);
    assert_eq!(said.matches("stopped: history limit").count(), 1, "{said}");
    assert_eq!(said.matches(&format!("{full}\r\n")).count(), 2, "{said}");
    let said = full_conversation("full-session", &["--session", "s"]);
    let full = format!("{full}, with another --session name\r\n");
    assert_eq!(said.matches(&full).count(), 2, "{said}");
}
