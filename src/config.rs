//! What rig needs to reach valet (`Config`) and every limit that makes a run end
//! (`Limits`). Defaults as in `docs/plans/m0.md`, "Configuration and the command line".
//! `Config` comes from the environment (D13); there is no config file.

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

impl Config {
    /// `RIG_BASE_URL`, `RIG_API_KEY` and `RIG_MODEL` from the process environment.
    pub fn from_env() -> Result<Config, ConfigError> {
        Config::from_lookup(|name| std::env::var(name).ok())
    }

    /// The same, reading each variable through `lookup`. A variable that is set but empty
    /// counts as not set.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Config, ConfigError> {
        let get = |name: &str| lookup(name).filter(|v| !v.trim().is_empty());
        Ok(Config {
            base_url: get("RIG_BASE_URL").unwrap_or_else(|| DEFAULT_BASE_URL.to_owned()),
            api_key: get("RIG_API_KEY").ok_or(ConfigError::Missing("RIG_API_KEY"))?,
            model: get("RIG_MODEL").unwrap_or_else(|| DEFAULT_MODEL.to_owned()),
        })
    }
}

/// Why the environment gives no usable `Config`.
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigError {
    /// A required variable is not set (or empty).
    Missing(&'static str),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Missing(name) => write!(f, "{name} is not set"),
        }
    }
}

impl std::error::Error for ConfigError {}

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
    /// Above this serialized size, old tool results are trimmed before a model call (D25).
    pub history_target: usize,
    /// The most recent tool results, never trimmed.
    pub keep_results: usize,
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
    /// Replies in a row that only update the plan, which stop the run (D31).
    pub plan_only_limit: u32,
    /// Retries of one model call on 5xx, timeout or a dropped connection.
    pub max_retries: u32,
    /// Waits of one model call on 429.
    pub max_rate_waits: u32,
    /// One file the file tools write or edit, in bytes (D23).
    pub max_file: usize,
    /// All bytes the file tools write in one run (D23).
    pub max_written: u64,
    /// One task typed or pasted at the prompt, in bytes.
    pub max_task: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_steps: 30,
            max_tokens: 200_000,
            max_time: Duration::from_secs(600),
            max_history: 512 * 1024,
            history_target: 256 * 1024,
            keep_results: 6,
            max_response: 1024 * 1024,
            call_timeout: Duration::from_secs(120),
            tool_output: 16 * 1024,
            shell_timeout: Duration::from_secs(30),
            repeat_window: 8,
            repeat_limit: 3,
            stall_limit: 2,
            plan_only_limit: 5,
            max_retries: 2,
            max_rate_waits: 3,
            max_file: 512 * 1024,
            max_written: 4 * 1024 * 1024,
            max_task: 64 * 1024,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_trim_target_is_under_the_history_limit() {
        let l = Limits::default();
        assert!(l.history_target < l.max_history);
        assert_eq!(l.history_target, l.max_history / 2);
    }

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

    fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            vars.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    #[test]
    fn from_lookup_defaults() {
        let c = Config::from_lookup(env(&[("RIG_API_KEY", "tok")])).unwrap();
        assert_eq!(c.base_url, DEFAULT_BASE_URL);
        assert_eq!(c.api_key, "tok");
        assert_eq!(c.model, DEFAULT_MODEL);
    }

    #[test]
    fn from_lookup_overrides() {
        let c = Config::from_lookup(env(&[
            ("RIG_BASE_URL", "http://valet:9000/v1"),
            ("RIG_API_KEY", "tok"),
            ("RIG_MODEL", "some/model"),
        ]))
        .unwrap();
        assert_eq!(c.base_url, "http://valet:9000/v1");
        assert_eq!(c.model, "some/model");
    }

    #[test]
    fn from_lookup_missing_key_names_the_variable() {
        let err = Config::from_lookup(env(&[("RIG_MODEL", "m")])).unwrap_err();
        assert_eq!(err, ConfigError::Missing("RIG_API_KEY"));
        assert_eq!(err.to_string(), "RIG_API_KEY is not set");
    }

    #[test]
    fn from_lookup_empty_counts_as_unset() {
        let err = Config::from_lookup(env(&[("RIG_API_KEY", " ")])).unwrap_err();
        assert_eq!(err, ConfigError::Missing("RIG_API_KEY"));
        let c = Config::from_lookup(env(&[("RIG_API_KEY", "t"), ("RIG_BASE_URL", "")])).unwrap();
        assert_eq!(c.base_url, DEFAULT_BASE_URL);
    }
}
