//! The agent loop (architecture.md § 3). So far only `Event`, which the model client
//! reports its retries with; the loop itself, `Outcome` and `StopReason` come with T8.

use std::time::Duration;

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
