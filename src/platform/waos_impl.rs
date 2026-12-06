//! waos: HTTP through `waos::net` (the browser's `fetch`). Shell commands arrive in T7.
//!
//! This file can only be exercised inside waos, so it stays thin.

use std::io;
use std::sync::mpsc;
use std::thread;

use waos::net::HttpRequest;

use super::{HttpLimits, Platform, Reply, RunLimits, RunOutput, read_capped};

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

    fn run_shell(&self, _command: &str, _limits: &RunLimits) -> io::Result<RunOutput> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "run_shell: not implemented yet",
        ))
    }
}
