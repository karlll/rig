//! The platform boundary: every operation that WASI preview 1 lacks goes here, and
//! nowhere else. One implementation per target, chosen by `cfg(target_os = "wasi")`.

use std::io;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::interrupt::Interrupt;

/// Limits on one HTTP call.
#[derive(Debug, Clone)]
pub struct HttpLimits {
    /// The whole call, connect to last byte.
    pub timeout: Duration,
    /// Response bytes kept; more → `Reply::truncated`.
    pub max_body: usize,
}

/// The answer to one HTTP call, whatever its status.
#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    /// The `retry-after` header, if any.
    pub retry_after: Option<String>,
    pub body: Vec<u8>,
    pub truncated: bool,
}

/// Limits on one shell command.
#[derive(Debug, Clone)]
pub struct RunLimits {
    /// Then the command's process group gets SIGKILL.
    pub timeout: Duration,
    /// Per stream; the rest is read and discarded.
    pub max_output: usize,
}

impl RunLimits {
    /// `shell_timeout`, and half of `tool_output` per stream, so that a full stdout still
    /// leaves room for stderr in the result.
    pub fn from_limits(limits: &crate::config::Limits) -> RunLimits {
        RunLimits {
            timeout: limits.shell_timeout,
            max_output: limits.tool_output / 2,
        }
    }
}

/// What a shell command left behind.
#[derive(Debug)]
pub struct RunOutput {
    /// The exit code; `None` when a signal ended the shell (our timeout's, or another).
    pub status: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// More stdout came than `max_output`, or a reader was abandoned (see [`supervise`]).
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    /// The timeout ended the command.
    pub timed_out: bool,
    /// The user's interrupt ended the command.
    pub interrupted: bool,
}

pub trait Platform {
    /// POST `body` to `url`. Any HTTP status is a `Reply`; only transport failures and
    /// the timeout (`io::ErrorKind::TimedOut`) are errors, and `stop`
    /// (`io::ErrorKind::Interrupted`), which abandons the call: the server may still
    /// finish it.
    fn post(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &[u8],
        limits: &HttpLimits,
        stop: &Interrupt,
    ) -> io::Result<Reply>;

    /// Run `<shell> -c <command>` in its own process group, stdin from /dev/null. The
    /// shell is [`SHELL`]: `/bin/sh` on macOS and `/bin/hush` in waos (D17). When the shell
    /// exits, or at the timeout, the whole group is killed, so nothing the command started
    /// outlives it. Returns within about `limits.timeout` plus [`READER_GRACE`]. An error
    /// means the shell did not start. `stop` ends the command as the timeout does.
    fn run_shell(
        &self,
        command: &str,
        limits: &RunLimits,
        stop: &Interrupt,
    ) -> io::Result<RunOutput>;
}

/// What Ctrl-C raises, once [`catch_interrupt`] has been called. Only the program itself
/// names it; everything else is given an `&Interrupt`.
pub static CTRL_C: Interrupt = Interrupt::new();

/// How long the readers of a finished command may take to reach the end of its output.
/// A reader still blocked after that (a process that left the group holds a pipe) is
/// abandoned, with what it had read so far, and its stream counts as truncated.
pub const READER_GRACE: Duration = Duration::from_secs(1);

/// How often a running command is checked for exit, and every wait for an interrupt.
const POLL: Duration = Duration::from_millis(20);

/// Waits `d`, or less when `stop` is raised. The one way to sleep on the main thread: in
/// waos a signal makes `thread::sleep` panic (docs/waos.md § 4).
pub fn pause(d: Duration, stop: &Interrupt) {
    let start = Instant::now();
    while !stop.is_raised() {
        let left = d.saturating_sub(start.elapsed());
        if left.is_zero() {
            return;
        }
        nap(POLL.min(left));
    }
}

/// Runs `work` on a thread and waits for its result. After `timeout`, or when `stop` is
/// raised, the thread is abandoned and the error is `TimedOut` or `Interrupted`; its result
/// then goes nowhere.
///
/// The wait is made of short naps and not of one `recv_timeout`: in waos a signal handler
/// runs only when the thread makes a system call, which waiting on a channel is not.
pub(crate) fn wait_for<T: Send + 'static>(
    timeout: Duration,
    stop: &Interrupt,
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    let start = Instant::now();
    let (tx, rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("rig-wait".into())
        .spawn(move || {
            let _ = tx.send(work());
        })?;
    // From 1 ms up to POLL, so that a quick result is not waited for longer than it took.
    let mut slice = Duration::from_millis(1);
    loop {
        match rx.try_recv() {
            Ok(result) => return result,
            Err(mpsc::TryRecvError::Disconnected) => {
                return Err(io::Error::other("the thread ended without a result"));
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if stop.is_raised() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "interrupted"));
        }
        let left = timeout.saturating_sub(start.elapsed());
        if left.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "timed out"));
        }
        nap(slice.min(left));
        slice = (slice * 2).min(POLL);
    }
}

/// A started shell, as `supervise` needs it.
pub(crate) trait Process {
    /// Whether the shell has exited. Where pids can be reused (macOS) this must not reap
    /// it: while the shell is an unreaped zombie, no other process group can take its id,
    /// so the `kill_group` that follows cannot hit a stranger.
    fn poll_exited(&mut self) -> io::Result<bool>;
    /// SIGKILL to the whole process group.
    fn kill_group(&mut self) -> io::Result<()>;
    /// Reaps the shell, blocking until it has exited: `Some(code)` for an exit code,
    /// `None` for a signal.
    fn wait(&mut self) -> io::Result<Option<i32>>;
}

/// One stream's captured bytes, shared with its reader thread.
#[derive(Default)]
struct Capture {
    bytes: Vec<u8>,
    truncated: bool,
}

/// Reads `r` to its end on a thread: the first `max` bytes are kept, the rest is read and
/// discarded so the writer never blocks. Returns the capture and a channel that gets one
/// message when the reader is done.
fn spawn_reader(
    mut r: impl io::Read + Send + 'static,
    max: usize,
) -> io::Result<(Arc<Mutex<Capture>>, mpsc::Receiver<()>)> {
    let capture = Arc::new(Mutex::new(Capture::default()));
    let (tx, rx) = mpsc::sync_channel(1);
    let shared = Arc::clone(&capture);
    thread::Builder::new()
        .name("rig-shell-reader".into())
        .spawn(move || {
            let mut chunk = [0u8; 8192];
            loop {
                let n = match r.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                };
                let mut c = shared.lock().unwrap_or_else(|p| p.into_inner());
                let room = max - c.bytes.len();
                if n > room {
                    c.truncated = true;
                }
                c.bytes.extend_from_slice(&chunk[..n.min(room)]);
            }
            let _ = tx.send(());
        })?;
    Ok((capture, rx))
}

/// What a reader left: its bytes, and whether anything is missing. A reader that did not
/// finish by `deadline` is abandoned, and its stream counts as truncated.
fn take_capture(
    capture: &Mutex<Capture>,
    done: &mpsc::Receiver<()>,
    deadline: Instant,
) -> (Vec<u8>, bool) {
    let finished = done
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .is_ok();
    let mut c = capture.lock().unwrap_or_else(|p| p.into_inner());
    (std::mem::take(&mut c.bytes), c.truncated || !finished)
}

/// Runs a started shell to its end within `limits`: captures both streams (capped), polls
/// for exit, and kills the process group when the shell exits, at the timeout or when
/// `stop` is raised. Every wait here is bounded.
pub(crate) fn supervise(
    process: &mut impl Process,
    stdout: impl io::Read + Send + 'static,
    stderr: impl io::Read + Send + 'static,
    limits: &RunLimits,
    stop: &Interrupt,
) -> io::Result<RunOutput> {
    let start = Instant::now();
    let out = spawn_reader(stdout, limits.max_output);
    let err = spawn_reader(stderr, limits.max_output);
    let (out, err) = match (out, err) {
        (Ok(out), Ok(err)) => (out, err),
        (Err(e), _) | (_, Err(e)) => {
            // No thread to drain the pipes: do not leave the command running.
            let _ = process.kill_group();
            let _ = process.wait();
            return Err(e);
        }
    };

    let mut timed_out = false;
    let mut interrupted = false;
    loop {
        if process.poll_exited()? {
            // Nothing the command started outlives it: a background job would otherwise
            // keep running, and hold the pipes the readers wait on. The group is often
            // empty by now, and then the kill fails harmlessly.
            let _ = process.kill_group();
            break;
        }
        let elapsed = start.elapsed();
        if elapsed >= limits.timeout {
            timed_out = true;
            process.kill_group()?;
            break;
        }
        if stop.is_raised() {
            interrupted = true;
            process.kill_group()?;
            break;
        }
        nap(POLL.min(limits.timeout - elapsed));
    }
    let status = process.wait()?;

    let deadline = Instant::now() + READER_GRACE;
    let (stdout, stdout_truncated) = take_capture(&out.0, &out.1, deadline);
    let (stderr, stderr_truncated) = take_capture(&err.0, &err.1, deadline);
    Ok(RunOutput {
        status: if timed_out || interrupted {
            None
        } else {
            status
        },
        stdout,
        stderr,
        stdout_truncated,
        stderr_truncated,
        timed_out,
        interrupted,
    })
}

/// Read at most `max` bytes from `r` into a buffer; `true` when more was available.
/// Reads `max + 1` bytes so that a body of exactly `max` bytes is not called truncated.
pub(crate) fn read_capped(r: impl io::Read, max: usize) -> io::Result<(Vec<u8>, bool)> {
    use io::Read;
    let mut buf = Vec::new();
    r.take(max as u64 + 1).read_to_end(&mut buf)?;
    let truncated = buf.len() > max;
    buf.truncate(max);
    Ok((buf, truncated))
}

pub mod terminal;

#[cfg(not(target_os = "wasi"))]
mod native;
#[cfg(not(target_os = "wasi"))]
use native::nap;
#[cfg(not(target_os = "wasi"))]
pub use native::{Native as Host, SHELL, SHELL_KIND, Terminal, catch_interrupt, peak_memory};

#[cfg(target_os = "wasi")]
mod waos_impl;
#[cfg(target_os = "wasi")]
use waos_impl::nap;
#[cfg(target_os = "wasi")]
pub use waos_impl::{SHELL, SHELL_KIND, Terminal, Waos as Host, catch_interrupt, peak_memory};

#[cfg(test)]
mod tests {
    use super::{pause, read_capped, wait_for};
    use crate::interrupt::Interrupt;
    use std::io;
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    #[test]
    fn pause_lasts_its_time_and_a_raised_flag_ends_it() {
        let stop = Interrupt::new();
        let start = Instant::now();
        pause(Duration::from_millis(50), &stop);
        assert!(start.elapsed() >= Duration::from_millis(50));

        stop.raise();
        let start = Instant::now();
        pause(Duration::from_secs(30), &stop);
        // Far below the 30 s; not tighter, for a loaded machine.
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn wait_for_gives_the_result_the_timeout_or_the_interrupt() {
        let stop = Arc::new(Interrupt::new());
        let long = Duration::from_secs(30);
        assert_eq!(wait_for(long, &stop, || Ok(7)).unwrap(), 7);
        let e = wait_for(long, &stop, || Err::<(), _>(io::Error::other("no"))).unwrap_err();
        assert_eq!(e.to_string(), "no");

        let hang = || {
            thread::sleep(Duration::from_secs(10));
            Ok(())
        };
        let start = Instant::now();
        let e = wait_for(Duration::from_millis(50), &stop, hang).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);

        let raise = Arc::clone(&stop);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            raise.raise();
        });
        let e = wait_for(long, &stop, hang).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::Interrupted);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn read_capped_keeps_exactly_max() {
        let (b, t) = read_capped(&b"abcdef"[..], 6).unwrap();
        assert_eq!((b.as_slice(), t), (&b"abcdef"[..], false));
        let (b, t) = read_capped(&b"abcdefg"[..], 6).unwrap();
        assert_eq!((b.as_slice(), t), (&b"abcdef"[..], true));
        let (b, t) = read_capped(&b""[..], 0).unwrap();
        assert_eq!((b.len(), t), (0, false));
    }
}
