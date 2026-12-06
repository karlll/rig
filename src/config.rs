//! What rig needs to reach valet (`Config`) and every limit that makes a run end
//! (`Limits`). Defaults as in `docs/plans/m0.md`, "Configuration and the command line".

use std::fmt;
use std::time::Duration;

/// valet's address when `RIG_BASE_URL` is not set (D13).
pub const DEFAULT_BASE_URL: &str = "http://127.0.0.1:8080/v1";
/// The model when `RIG_MODEL` is not set (D8).
pub const DEFAULT_MODEL: &str = "deepseek/deepseek-v4.1-flash-1017";

/// How to reach the model. `Debug` never shows the key.
#[derive(Clone)]
pub struct Config {
    /// valet's base URL; rig appends `/chat/completions`.
    pub base_url: String,
    /// The valet token, sent as `Authorization: Bearer …`.
    pub api_key: String,
    pub model: String,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("base_url", &self.base_url)
            .field("api_key", &"<redacted>")
            .field("model", &self.model)
            .finish()
    }
}

/// Every bound on a run. `Limits::default()` holds the documented defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    /// Model calls per run.
    pub max_steps: u32,
    /// Sum of `usage.total_tokens` over the run.
    pub max_tokens: u64,
    /// Wall clock, excluding time waiting for a y/n answer.
    pub max_time: Duration,
    /// Serialized size of the history, in bytes.
    pub max_history: usize,
    /// One response body, in bytes.
    pub max_response: usize,
    /// One model call (or the time left, if less).
    pub call_timeout: Duration,
    /// One tool result, in bytes.
    pub tool_output: usize,
    /// One shell command.
    pub shell_timeout: Duration,
    /// How many recent tool calls repetition looks at.
    pub repeat_window: usize,
    /// The same call with the same result this often within the window stops the run.
    pub repeat_limit: u32,
    /// Consecutive stalled replies that stop the run.
    pub stall_limit: u32,
    /// Retries of one model call on 5xx, timeout or a dropped connection.
    pub max_retries: u32,
    /// Waits of one model call on 429.
    pub max_rate_waits: u32,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_steps: 30,
            max_tokens: 200_000,
            max_time: Duration::from_secs(600),
            max_history: 512 * 1024,
            max_response: 1024 * 1024,
            call_timeout: Duration::from_secs(120),
            tool_output: 16 * 1024,
            shell_timeout: Duration::from_secs(30),
            repeat_window: 8,
            repeat_limit: 3,
            stall_limit: 2,
            max_retries: 2,
            max_rate_waits: 3,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_hides_the_key() {
        let c = Config {
            base_url: DEFAULT_BASE_URL.into(),
            api_key: "sekrit-token".into(),
            model: DEFAULT_MODEL.into(),
        };
        let s = format!("{c:?}");
        assert!(!s.contains("sekrit-token"), "{s}");
        assert!(s.contains(DEFAULT_MODEL));
    }
}
