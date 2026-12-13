//! One model call as the loop sees it: build the request, send it within the time left,
//! classify the result, and retry or wait only as D12 allows.
//!
//! Every path ends: each attempt's timeout is `min(call_timeout, deadline - now)`, no
//! attempt starts at or after the deadline, retries and 429 waits are counted, and every
//! wait is cut short by the deadline. An interrupt ends a call or a wait at once.

use std::fmt;
use std::time::{Duration, Instant};

use crate::agent::Event;
use crate::api::{ApiError, ChatRequest, ChatResponse, Message, ToolSchema};
use crate::config::{Config, Limits};
use crate::interrupt::Interrupt;
use crate::platform::{HttpLimits, Platform, pause};

/// The wait before the first retry, the second, and every later one.
const RETRY_BACKOFF: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(4)];
/// The wait for a 429 without a usable `retry-after`.
const RATE_WAIT: Duration = Duration::from_secs(5);

/// What one successful call cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallCost {
    /// `usage.total_tokens`, or `(request_bytes + response_bytes) / 4` when the response
    /// has no `usage`, so a missing field cannot switch the token limit off.
    pub tokens: u64,
    /// The request body of the successful attempt.
    pub request_bytes: usize,
    /// The response body of the successful attempt.
    pub response_bytes: usize,
}

/// Sends chat-completion requests to valet. `Debug` never shows the key.
pub struct ModelClient<'a> {
    platform: &'a dyn Platform,
    url: String,
    api_key: String,
    /// `Bearer <api_key>`, built once.
    auth: String,
    model: String,
    call_timeout: Duration,
    max_response: usize,
    max_retries: u32,
    max_rate_waits: u32,
    stop: &'a Interrupt,
}

impl fmt::Debug for ModelClient<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelClient")
            .field("url", &self.url)
            .field("api_key", &"<redacted>")
            .field("model", &self.model)
            .field("call_timeout", &self.call_timeout)
            .field("max_response", &self.max_response)
            .field("max_retries", &self.max_retries)
            .field("max_rate_waits", &self.max_rate_waits)
            .finish()
    }
}

impl<'a> ModelClient<'a> {
    /// `stop` ends a call in progress with `ApiError::Interrupted`.
    pub fn new(
        platform: &'a dyn Platform,
        config: &Config,
        limits: &Limits,
        stop: &'a Interrupt,
    ) -> ModelClient<'a> {
        ModelClient {
            platform,
            url: format!("{}/chat/completions", config.base_url.trim_end_matches('/')),
            api_key: config.api_key.clone(),
            auth: format!("Bearer {}", config.api_key),
            model: config.model.clone(),
            call_timeout: limits.call_timeout,
            max_response: limits.max_response,
            max_retries: limits.max_retries,
            max_rate_waits: limits.max_rate_waits,
            stop,
        }
    }

    /// One model call, finished by `deadline` at the latest. `Transient` errors are retried
    /// up to `max_retries` times and 429s waited out up to `max_rate_waits` times, each wait
    /// reported as `Event::Retry`; everything else is returned at once. When the deadline
    /// ends the retries, the last error is returned.
    pub fn call(
        &self,
        messages: &[Message],
        tools: &[ToolSchema],
        deadline: Instant,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(ChatResponse, CallCost), ApiError> {
        let body = serde_json::to_vec(&ChatRequest {
            model: &self.model,
            messages,
            tools,
        })
        // Strings, numbers and `serde_json::Value`s only: serializing cannot fail.
        .expect("a ChatRequest always serializes");
        let headers = [
            ("Authorization", self.auth.as_str()),
            ("Content-Type", "application/json"),
        ];

        let mut attempt = 1u32;
        let mut retries = 0u32;
        let mut rate_waits = 0u32;
        let mut last: Option<ApiError> = None;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(last.unwrap_or_else(|| ApiError::Transient {
                    status: None,
                    detail: "no time left for the model call".to_owned(),
                }));
            }
            let limits = HttpLimits {
                timeout: self.call_timeout.min(left),
                max_body: self.max_response,
            };
            let err = match self
                .platform
                .post(&self.url, &headers, &body, &limits, self.stop)
            {
                Ok(reply) if reply.truncated => return Err(ApiError::TooLarge),
                Ok(reply) if reply.status == 200 => {
                    let resp = ChatResponse::parse(&reply.body).map_err(|e| self.redact(e))?;
                    let (request_bytes, response_bytes) = (body.len(), reply.body.len());
                    let tokens = match &resp.usage {
                        Some(u) => u.total_tokens,
                        None => ((request_bytes + response_bytes) / 4) as u64,
                    };
                    let cost = CallCost {
                        tokens,
                        request_bytes,
                        response_bytes,
                    };
                    return Ok((resp, cost));
                }
                Ok(reply) => ApiError::from_reply(&reply),
                Err(e) => ApiError::from_io(&e),
            };
            let err = self.redact(err);

            let wait = match &err {
                ApiError::Transient { .. } if retries < self.max_retries => {
                    retries += 1;
                    RETRY_BACKOFF[(retries as usize - 1).min(RETRY_BACKOFF.len() - 1)]
                }
                ApiError::RateLimited { retry_after } if rate_waits < self.max_rate_waits => {
                    rate_waits += 1;
                    retry_after.unwrap_or(RATE_WAIT)
                }
                _ => return Err(err),
            };
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(err);
            }
            let wait = wait.min(left);
            attempt += 1;
            on_event(Event::Retry {
                attempt,
                wait,
                reason: &err.to_string(),
            });
            pause(wait, self.stop);
            if self.stop.is_raised() {
                return Err(ApiError::Interrupted);
            }
            last = Some(err);
        }
    }

    /// The error with every occurrence of the key's text replaced, in case a server
    /// echoed it back.
    fn redact(&self, err: ApiError) -> ApiError {
        if self.api_key.is_empty() {
            return err;
        }
        let r = |s: String| s.replace(&self.api_key, "<redacted>");
        match err {
            ApiError::Fatal {
                status,
                code,
                message,
            } => ApiError::Fatal {
                status,
                code: code.map(r),
                message: r(message),
            },
            ApiError::Transient { status, detail } => ApiError::Transient {
                status,
                detail: r(detail),
            },
            ApiError::Unreachable { detail } => ApiError::Unreachable { detail: r(detail) },
            ApiError::Malformed { detail } => ApiError::Malformed { detail: r(detail) },
            e @ (ApiError::RateLimited { .. } | ApiError::TooLarge | ApiError::Interrupted) => e,
        }
    }
}
