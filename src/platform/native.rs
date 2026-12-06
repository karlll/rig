//! macOS: HTTP through `ureq`. Shell commands arrive in T7.

use std::io;

use super::{HttpLimits, Platform, Reply, RunLimits, RunOutput, read_capped};

pub struct Native;

impl Platform for Native {
    fn post(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &[u8],
        limits: &HttpLimits,
    ) -> io::Result<Reply> {
        let mut req = ureq::post(url)
            .config()
            .http_status_as_error(false)
            .timeout_global(Some(limits.timeout))
            .build();
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut resp = req.send(body).map_err(to_io)?;
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let (body, truncated) = read_capped(resp.body_mut().as_reader(), limits.max_body)?;
        Ok(Reply {
            status,
            retry_after,
            body,
            truncated,
        })
    }

    fn run_shell(&self, _command: &str, _limits: &RunLimits) -> io::Result<RunOutput> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "run_shell: not implemented yet",
        ))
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
