//! macOS: HTTP through `ureq`, shell commands through `std::process` and `libc::kill`.

use std::io;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus, Stdio};

use std::thread;
use std::time::Duration;

use super::{
    CTRL_C, HttpLimits, Platform, Process, Reply, RunLimits, RunOutput, read_capped, supervise,
    wait_for,
};
use crate::interrupt::Interrupt;

/// The shell that runs the `shell` tool's command lines (D17).
pub const SHELL: &str = "/bin/sh";
/// The shell as the model is told about it.
pub const SHELL_KIND: &str = "/bin/sh, a POSIX shell (not bash)";

/// The process's peak resident memory in bytes (`getrusage`'s `ru_maxrss`), for
/// `--stats`. `None` if the call fails.
pub fn peak_memory() -> Option<u64> {
    // SAFETY: `rusage` is plain data, and `getrusage` only writes into it.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } != 0 {
        return None;
    }
    let maxrss = u64::try_from(usage.ru_maxrss).ok()?;
    // Bytes on macOS; kilobytes on Linux and the other Unixes.
    Some(if cfg!(target_os = "macos") {
        maxrss
    } else {
        maxrss * 1024
    })
}

/// A short sleep, for `pause` and the other sliced waits.
pub(super) fn nap(d: Duration) {
    thread::sleep(d);
}

extern "C" fn on_interrupt(_: libc::c_int) {
    CTRL_C.raise();
}

/// Clears [`CTRL_C`] and lets the next Ctrl-C raise it, once: the one after that ends rig,
/// as without this call. A blocked read then fails with `Interrupted`.
pub fn catch_interrupt() -> io::Result<()> {
    CTRL_C.clear();
    // SAFETY: `sigaction` is plain data, the handler only touches an atomic, and no old
    // action is asked for. No SA_RESTART, so that a blocked read returns.
    let r = unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_interrupt as *const () as libc::sighandler_t;
        action.sa_flags = libc::SA_RESETHAND;
        libc::sigemptyset(&mut action.sa_mask);
        libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut())
    };
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub struct Native;

impl Platform for Native {
    fn post(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &[u8],
        limits: &HttpLimits,
        stop: &Interrupt,
    ) -> io::Result<Reply> {
        let mut req = ureq::post(url)
            .config()
            .http_status_as_error(false)
            .timeout_global(Some(limits.timeout))
            .build();
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let body = body.to_vec();
        let max_body = limits.max_body;
        // `ureq` has a timeout of its own but cannot be interrupted.
        wait_for(limits.timeout, stop, move || {
            let mut resp = req.send(&body[..]).map_err(to_io)?;
            let status = resp.status().as_u16();
            let retry_after = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let (body, truncated) = read_capped(resp.body_mut().as_reader(), max_body)?;
            Ok(Reply {
                status,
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
        run_shell(command, limits, stop).map(|(out, _)| out)
    }
}

/// `run_shell`, and the shell's pid, which is also its process group's id.
fn run_shell(command: &str, limits: &RunLimits, stop: &Interrupt) -> io::Result<(RunOutput, u32)> {
    let mut child = Command::new(SHELL)
        .arg("-c")
        .arg(command)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let pid = child.id();
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");
    let out = supervise(&mut Shell(child), stdout, stderr, limits, stop)?;
    Ok((out, pid))
}

struct Shell(Child);

fn code(status: ExitStatus) -> Option<i32> {
    status.code().filter(|_| status.signal().is_none())
}

impl Process for Shell {
    fn poll_exited(&mut self) -> io::Result<bool> {
        // waitid with WNOWAIT reports the exit but leaves the shell a zombie, so its pid,
        // the group's id, stays reserved until `wait` reaps it.
        loop {
            // SAFETY: siginfo_t is plain data; zeroed is a valid value for it.
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            // SAFETY: `info` is a live, writable siginfo_t.
            let r = unsafe {
                libc::waitid(
                    libc::P_PID,
                    self.0.id() as libc::id_t,
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            };
            if r == 0 {
                return Ok(info.si_pid != 0);
            }
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
    }

    fn kill_group(&mut self) -> io::Result<()> {
        let pgid = self.0.id() as libc::pid_t;
        // SAFETY: kill has no memory effects; a negative pid names the process group.
        if unsafe { libc::kill(-pgid, libc::SIGKILL) } == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn wait(&mut self) -> io::Result<Option<i32>> {
        Ok(code(self.0.wait()?))
    }
}

/// `ureq`'s errors as `io::Error`, keeping the timeout recognisable.
fn to_io(e: ureq::Error) -> io::Error {
    match e {
        ureq::Error::Timeout(_) => io::Error::new(io::ErrorKind::TimedOut, e),
        ureq::Error::Io(e) => e,
        e => io::Error::other(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn limits(timeout_ms: u64, max_output: usize) -> RunLimits {
        RunLimits {
            timeout: Duration::from_millis(timeout_ms),
            max_output,
        }
    }

    #[test]
    fn status_and_both_streams() {
        let (out, _) = run_shell(
            "echo hi; echo err >&2; exit 3",
            &limits(10_000, 1000),
            &Interrupt::new(),
        )
        .unwrap();
        assert_eq!(out.status, Some(3));
        assert_eq!(out.stdout, b"hi\n");
        assert_eq!(out.stderr, b"err\n");
        assert!(!out.stdout_truncated && !out.stderr_truncated && !out.timed_out);
    }

    #[test]
    fn output_is_capped_and_the_rest_drained() {
        let (out, _) = run_shell(
            "yes | head -c 100000",
            &limits(10_000, 1000),
            &Interrupt::new(),
        )
        .unwrap();
        assert_eq!(out.status, Some(0));
        assert_eq!(out.stdout.len(), 1000);
        assert!(out.stdout_truncated);
        assert!(!out.stderr_truncated);
    }

    #[test]
    fn output_of_exactly_the_cap_is_not_truncated() {
        let (out, _) = run_shell("printf 12345", &limits(10_000, 5), &Interrupt::new()).unwrap();
        assert_eq!(
            (out.stdout.as_slice(), out.stdout_truncated),
            (&b"12345"[..], false)
        );
    }

    #[test]
    fn stdin_is_empty() {
        let (out, _) =
            run_shell("cat; echo done", &limits(10_000, 100), &Interrupt::new()).unwrap();
        assert_eq!(out.stdout, b"done\n");
    }

    #[test]
    fn timeout_kills_the_whole_group() {
        let start = Instant::now();
        let (out, pgid) =
            run_shell("sleep 30 & sleep 30", &limits(1000, 100), &Interrupt::new()).unwrap();
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "{:?}",
            start.elapsed()
        );
        assert!(out.timed_out);
        assert_eq!(out.status, None);
        assert!(group_gone(pgid), "process group {pgid} still alive");
    }

    #[test]
    fn an_interrupt_kills_the_whole_group() {
        let stop = Interrupt::new();
        let start = Instant::now();
        let (out, pgid) = thread::scope(|s| {
            s.spawn(|| {
                thread::sleep(Duration::from_millis(200));
                stop.raise();
            });
            run_shell(
                "echo early; sleep 30 & sleep 30",
                &limits(20_000, 100),
                &stop,
            )
            .unwrap()
        });
        // Far below the 20 s timeout; not tighter, for a loaded machine.
        assert!(start.elapsed() < Duration::from_secs(5), "{out:?}");
        assert!(out.interrupted && !out.timed_out);
        assert_eq!(out.status, None);
        assert_eq!(out.stdout, b"early\n");
        assert!(group_gone(pgid), "process group {pgid} still alive");
    }

    #[test]
    fn a_signal_gives_no_status() {
        let (out, _) = run_shell("kill -9 $$", &limits(10_000, 100), &Interrupt::new()).unwrap();
        assert_eq!(out.status, None);
        assert!(!out.timed_out);
    }

    /// Whether process group `pgid` is gone, allowing a moment for launchd to reap
    /// killed members whose parent has exited.
    fn group_gone(pgid: u32) -> bool {
        (0..100).any(|_| {
            // SAFETY: signal 0 only checks that the group exists.
            let r = unsafe { libc::kill(-(pgid as libc::pid_t), 0) };
            let esrch = r == -1 && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
            if !esrch {
                std::thread::sleep(Duration::from_millis(20));
            }
            esrch
        })
    }

    #[test]
    fn a_background_job_does_not_outlive_its_command() {
        // The shell exits at once; `sleep` would keep running and hold the pipes.
        let start = Instant::now();
        let (out, pgid) = run_shell(
            "echo early; sleep 30 &",
            &limits(10_000, 100),
            &Interrupt::new(),
        )
        .unwrap();
        let elapsed = start.elapsed();
        // Well before the 10 s timeout and the 30 s sleep. Not tighter: under the full
        // suite's load, starting a shell can take a while. A job that held the pipes
        // until READER_GRACE ran out shows as truncated output, not here.
        assert!(elapsed < Duration::from_secs(5), "{elapsed:?}: {out:?}");
        assert_eq!(out.status, Some(0));
        assert_eq!(out.stdout, b"early\n");
        assert!(
            !out.stdout_truncated && !out.stderr_truncated && !out.timed_out,
            "{elapsed:?}: {out:?}"
        );
        assert!(group_gone(pgid), "process group {pgid} still alive");
    }
}
