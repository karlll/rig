//! waos: HTTP through `waos::net` (the browser's `fetch`), shell commands through
//! `waos::Command` and `waos::signal::kill_group`.
//!
//! This file can only be exercised inside waos, so it stays thin.

use std::io;
use std::sync::mpsc;
use std::thread;

use waos::net::HttpRequest;
use waos::signal::Signal;
use waos::{Command, Stdio};

use super::{HttpLimits, Platform, Process, Reply, RunLimits, RunOutput, read_capped, supervise};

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

pub struct Waos;

impl Platform for Waos {
    fn post(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &[u8],
        limits: &HttpLimits,
    ) -> io::Result<Reply> {
        let mut req = HttpRequest::new("POST", url);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        let req = req.body(body.to_vec());
        let max_body = limits.max_body;

        // `HttpRequest` has no timeout: run it on a thread and wait with one. On timeout
        // the thread is abandoned; its send into the dropped channel then fails quietly.
        let (tx, rx) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("rig-post".into())
            .spawn(move || {
                let result = req.send().and_then(|mut resp| {
                    let retry_after = resp.header("retry-after").map(str::to_owned);
                    let (body, truncated) = read_capped(&mut resp, max_body)?;
                    Ok(Reply {
                        status: resp.status,
                        retry_after,
                        body,
                        truncated,
                    })
                });
                let _ = tx.send(result);
            })?;

        match rx.recv_timeout(limits.timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "HTTP request timed out",
            )),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(io::Error::other(
                "HTTP request thread ended without a reply",
            )),
        }
    }

    fn run_shell(&self, command: &str, limits: &RunLimits) -> io::Result<RunOutput> {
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
        supervise(&mut Shell(child.pid, None), stdout, stderr, limits)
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
        waos::signal::kill_group(self.0, Signal::KILL)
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
