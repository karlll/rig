//! The platform boundary: every operation that WASI preview 1 lacks goes here, and
//! nowhere else. One implementation per target, chosen by `cfg(target_os = "wasi")`.

use std::io;
use std::time::Duration;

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

/// What a shell command left behind.
#[derive(Debug)]
pub struct RunOutput {
    /// `None` when killed.
    pub status: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub truncated: bool,
    pub timed_out: bool,
}

pub trait Platform {
    /// POST `body` to `url`. Any HTTP status is a `Reply`; only transport failures and
    /// the timeout (`io::ErrorKind::TimedOut`) are errors.
    fn post(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &[u8],
        limits: &HttpLimits,
    ) -> io::Result<Reply>;

    /// Run `<shell> -c <command>` in its own process group, stdin from /dev/null. The
    /// shell is `/bin/sh` on macOS and `/bin/hush` in waos (D17).
    fn run_shell(&self, command: &str, limits: &RunLimits) -> io::Result<RunOutput>;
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

#[cfg(not(target_os = "wasi"))]
mod native;
#[cfg(not(target_os = "wasi"))]
pub use native::Native as Host;

#[cfg(target_os = "wasi")]
mod waos_impl;
#[cfg(target_os = "wasi")]
pub use waos_impl::Waos as Host;

#[cfg(test)]
mod tests {
    use super::read_capped;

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
