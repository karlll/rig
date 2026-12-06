//! The agent loop (architecture.md § 3). So far `Event`, which the model client reports
//! its retries with, and `StopReason`, which the guards return; the loop itself and
//! `Outcome` come with T8.

use std::time::Duration;

use crate::api::ApiError;

/// Something worth telling the person running rig, as it happens.
#[derive(Debug, Clone, PartialEq)]
pub enum Event<'a> {
    /// The model call failed and will be tried again after `wait`: a retry (`Transient`)
    /// or a wait for a 429 (`RateLimited`). `attempt` counts the attempts of this call,
    /// the next one included (2 for the first retry). `reason` is the error's text.
    /// A wait cut short by the deadline is followed by no attempt.
    Retry {
        attempt: u32,
        wait: Duration,
        reason: &'a str,
    },
}

/// Why a run stopped without an answer (D9).
#[derive(Debug, Clone, PartialEq)]
pub enum StopReason {
    /// `steps` model calls made, the limit.
    StepLimit { steps: u32 },
    /// `used` tokens reached `limit`.
    TokenLimit { used: u64, limit: u64 },
    /// The run took `elapsed`, not counting time waiting for the user.
    TimeLimit { elapsed: Duration },
    /// The history's serialized size `bytes` is over `limit`.
    HistoryLimit { bytes: usize, limit: usize },
    /// The same call to `tool` with the same result `count` times within the window.
    Repetition { tool: String, count: u32 },
    /// `replies` consecutive replies with neither a tool call nor an answer.
    Stalled { replies: u32 },
    /// A model API error that retrying cannot fix.
    Api(ApiError),
}
