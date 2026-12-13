//! waos: HTTP through `waos::net` (the browser's `fetch`), shell commands through
//! `waos::Command` and `waos::signal::kill_group`.
//!
//! This file can only be exercised inside waos, so it stays thin.

use std::io;
use std::time::Duration;

use waos::net::HttpRequest;
use waos::poll::{Interest, PollFd, poll};
use waos::signal::{self, SigFlags, SigSet, Signal};
use waos::{Command, Stdio, tty};

use super::terminal::{self, Keyboard};
use super::{
    CTRL_C, HttpLimits, Platform, Process, Reply, RunLimits, RunOutput, read_capped, supervise,
    wait_for,
};
use crate::interrupt::Interrupt;

/// The shell that runs the `shell` tool's command lines (D17): waos's `/bin/sh` has no
/// `;`, `&&`, `||`, globbing, `2>` or `$(…)` (`docs/spikes/hush-in-waos.md`).
pub const SHELL: &str = "/bin/hush";
/// The shell as the model is told about it.
pub const SHELL_KIND: &str = "busybox hush, a POSIX-like shell (not bash)";

/// The size of the linear memory in bytes, for `--stats`. In waos memory never shrinks
/// once grown, so its size is the peak.
pub fn peak_memory() -> Option<u64> {
    Some(core::arch::wasm32::memory_size(0) as u64 * 65536)
}

/// A short sleep, for `pause` and the other sliced waits; a signal ends it early. Not
/// `thread::sleep`: wasi-libc reports an interrupted sleep as `ENOTSUP`, on which `std`
/// panics (docs/spikes/interactive-terminal.md).
pub(super) fn nap(d: Duration) {
    let _ = poll(&mut [], Some(d));
}

fn on_interrupt(_: Signal) {
    CTRL_C.raise();
}

/// Clears [`CTRL_C`] and lets the next Ctrl-C raise it, once: the one after that ends rig,
/// as without this call. A blocked read then fails with `Interrupted`.
pub fn catch_interrupt() -> io::Result<()> {
    CTRL_C.clear();
    signal::set_handler_with(
        Signal::INT,
        on_interrupt,
        SigFlags::RESETHAND,
        SigSet::EMPTY,
    )
}

/// The terminal on stdin.
pub struct Terminal<'a> {
    stop: &'a Interrupt,
}

impl<'a> Terminal<'a> {
    /// `stop` is what Ctrl-C raises, if anything does.
    pub fn stdin(stop: &'a Interrupt) -> Terminal<'a> {
        Terminal { stop }
    }

    /// Everything typed so far, the half-typed line too, and whether that was all: leaving
    /// canonical mode releases that line as readable bytes.
    fn take_all(&mut self) -> io::Result<(Vec<u8>, bool)> {
        /// `ICANON` in `Termios::lflag`.
        const ICANON: u32 = 0x2;
        let old = tty::attributes(0)?;
        let mut raw = old;
        raw.lflag &= !ICANON;
        raw.vmin = 0;
        raw.vtime = 0;
        tty::set_attributes(0, &raw)?;
        let taken = terminal::drain(0);
        tty::set_attributes(0, &old)?;
        taken
    }
}

impl Keyboard for Terminal<'_> {
    fn read(&mut self) -> io::Result<Vec<u8>> {
        terminal::read_line(0, self.stop)
    }

    fn ready(&mut self, wait: Duration) -> bool {
        let n = poll(&mut [PollFd::new(0, Interest::Read)], Some(wait));
        n.is_ok_and(|n| n > 0) || self.stop.is_raised()
    }

    fn take_partial(&mut self) -> io::Result<Vec<u8>> {
        Ok(self.take_all()?.0)
    }

    /// waos has no `tcflush`.
    fn discard(&mut self) -> io::Result<()> {
        match self.take_all()? {
            (_, true) => Ok(()),
            (_, false) => Err(io::Error::other("more input than the terminal can hold")),
        }
    }
}

pub struct Waos;

impl Platform for Waos {
    fn post(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &[u8],
        limits: &HttpLimits,
        stop: &Interrupt,
    ) -> io::Result<Reply> {
        let mut req = HttpRequest::new("POST", url);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        let req = req.body(body.to_vec());
        let max_body = limits.max_body;

        // `HttpRequest` has no timeout and cannot be interrupted.
        wait_for(limits.timeout, stop, move || {
            let mut resp = req.send()?;
            let retry_after = resp.header("retry-after").map(str::to_owned);
            let (body, truncated) = read_capped(&mut resp, max_body)?;
            Ok(Reply {
                status: resp.status,
                retry_after,
                body,
                truncated,
            })
        })
    }

    fn run_shell(
        &self,
        command: &str,
        limits: &RunLimits,
        stop: &Interrupt,
    ) -> io::Result<RunOutput> {
        let mut child = Command::new(SHELL)
            .arg("-c")
            .arg(command)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take().expect("stderr is piped");
        supervise(&mut Shell(child.pid, None), stdout, stderr, limits, stop)
    }
}

/// A started shell: its pid, which is also its process group's id, and its exit code once
/// reaped.
struct Shell(u32, Option<Option<i32>>);

impl Process for Shell {
    fn poll_exited(&mut self) -> io::Result<bool> {
        // waos never reuses a pid within a session, so reaping here is safe: the
        // `kill_group` that follows cannot reach another group.
        if self.1.is_none() {
            self.1 = waos::wait(Some(self.0), true)?.map(|(_, status)| status.code());
        }
        Ok(self.1.is_some())
    }

    fn kill_group(&mut self) -> io::Result<()> {
        signal::kill_group(self.0, Signal::KILL)
    }

    fn wait(&mut self) -> io::Result<Option<i32>> {
        if let Some(code) = self.1 {
            return Ok(code);
        }
        match waos::wait(Some(self.0), false)? {
            Some((_, status)) => Ok(status.code()),
            None => Err(io::Error::other("wait returned no child")),
        }
    }
}
