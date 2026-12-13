//! The built `rig` binary in a pseudo-terminal, against the fake model (plans/m4.md, T3).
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

use common::{FakeModel, answer, tool_call};
use rig::tools::DECLINED;
use serde_json::json;

/// How long anything may take; far more than it does, for a loaded machine.
const PATIENCE: Duration = Duration::from_secs(20);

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

    /// Waits until `text` is on the screen.
    fn wait_for(&mut self, text: &str) {
        let start = Instant::now();
        while !self.screen.contains(text) {
            assert!(
                start.elapsed() < PATIENCE,
                "no {text:?} in:\n{}",
                self.screen
            );
            self.look(Duration::from_millis(50));
        }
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
