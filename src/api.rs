//! The chat-completion types rig sends to valet and reads back, and the classification of
//! everything that is not a usable answer (D12, `docs/architecture.md` § 4).
//!
//! Only the fields rig uses are modelled; unknown fields are ignored on input.

use std::fmt;
use std::io;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::platform::Reply;

/// The request body for `POST /v1/chat/completions`.
#[derive(Debug, Serialize)]
pub struct ChatRequest<'a> {
    pub model: &'a str,
    pub messages: &'a [Message],
    pub tools: &'a [ToolSchema],
}

/// One message of the conversation, tagged by `role`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "lowercase")]
pub enum Message {
    System {
        content: String,
    },
    User {
        content: String,
    },
    Assistant {
        content: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tool_calls: Vec<ToolCall>,
    },
    Tool {
        tool_call_id: String,
        content: String,
    },
}

/// A tool call the model asks for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    /// Always `"function"`; filled in when a provider leaves it out.
    #[serde(rename = "type", default = "function_kind")]
    pub kind: String,
    pub function: FunctionCall,
}

/// The function part of a tool call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionCall {
    pub name: String,
    /// The arguments as a JSON text, exactly as the model wrote them.
    pub arguments: String,
}

/// A tool as offered to the model:
/// `{"type": "function", "function": {name, description, parameters}}`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolSchema {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub function: FunctionSchema,
}

/// The function part of a [`ToolSchema`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FunctionSchema {
    pub name: String,
    pub description: String,
    /// A JSON Schema object describing the arguments.
    pub parameters: serde_json::Value,
}

impl ToolSchema {
    /// A tool of type `function`, the only type valet accepts.
    pub fn function(name: &str, description: &str, parameters: serde_json::Value) -> ToolSchema {
        ToolSchema {
            kind: "function",
            function: FunctionSchema {
                name: name.to_owned(),
                description: description.to_owned(),
                parameters,
            },
        }
    }
}

fn function_kind() -> String {
    "function".to_owned()
}

/// A successful (200) response.
#[derive(Debug, Deserialize)]
pub struct ChatResponse {
    pub choices: Vec<Choice>,
    pub usage: Option<Usage>,
}

#[derive(Debug, Deserialize)]
pub struct Choice {
    pub message: Message,
    pub finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Usage {
    pub total_tokens: u64,
}

impl ChatResponse {
    /// Parse a 200 body. `Malformed` when it does not parse or has no choices.
    pub fn parse(body: &[u8]) -> Result<ChatResponse, ApiError> {
        let resp: ChatResponse = serde_json::from_slice(body).map_err(|e| ApiError::Malformed {
            detail: e.to_string(),
        })?;
        if resp.choices.is_empty() {
            return Err(ApiError::Malformed {
                detail: "no choices in response".to_owned(),
            });
        }
        Ok(resp)
    }
}

/// Why a model call gave no usable answer. The variant decides what the client does:
/// `RateLimited` waits, `Transient` retries, the rest stop the run.
#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    /// 400, 401, 402, 403, 413, any other 4xx, and statuses rig does not expect.
    Fatal {
        status: u16,
        code: Option<String>,
        message: String,
    },
    /// 429.
    RateLimited { retry_after: Option<Duration> },
    /// 5xx, a timeout, a dropped connection.
    Transient { status: Option<u16>, detail: String },
    /// Connection refused, or any other failure to reach valet at all.
    Unreachable { detail: String },
    /// A 200 that does not parse, or has no choices.
    Malformed { detail: String },
    /// A body over `max_response`.
    TooLarge,
    /// The user stopped the call (D41). It may still be finished and billed.
    Interrupted,
}

/// How much of an unparseable body is kept.
const BODY_EXCERPT: usize = 200;

impl ApiError {
    /// Classify a non-200 reply. valet's `{"error": {"message", "type", "code"}}` is read
    /// when present (OpenRouter's pass-through errors have the same shape; their numeric
    /// `code` repeats the status and is dropped); otherwise the message is the first 200
    /// bytes of the body.
    pub fn from_reply(reply: &Reply) -> ApiError {
        let status = reply.status;
        if status == 429 {
            return ApiError::RateLimited {
                retry_after: reply.retry_after.as_deref().and_then(parse_retry_after),
            };
        }
        let (code, message) = match error_body(&reply.body) {
            Some((code, message)) => (code, one_line(&message)),
            None => (None, excerpt(&reply.body)),
        };
        if (500..600).contains(&status) {
            ApiError::Transient {
                status: Some(status),
                detail: message,
            }
        } else {
            ApiError::Fatal {
                status,
                code,
                message,
            }
        }
    }

    /// Classify a transport failure.
    pub fn from_io(err: &io::Error) -> ApiError {
        use io::ErrorKind::*;
        let detail = one_line(&err.to_string());
        match err.kind() {
            TimedOut | ConnectionReset | ConnectionAborted | UnexpectedEof | BrokenPipe => {
                ApiError::Transient {
                    status: None,
                    detail,
                }
            }
            Interrupted => ApiError::Interrupted,
            // Refused, and everything else (DNS, TLS, a bad address): retrying does not help.
            _ => ApiError::Unreachable { detail },
        }
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::Fatal {
                status,
                code: Some(code),
                message,
            } => write!(f, "{status} {code}: {message}"),
            ApiError::Fatal {
                status,
                code: None,
                message,
            } => write!(f, "{status}: {message}"),
            ApiError::RateLimited {
                retry_after: Some(d),
            } => write!(f, "429 rate limited, retry after {} s", d.as_secs()),
            ApiError::RateLimited { retry_after: None } => write!(f, "429 rate limited"),
            ApiError::Transient {
                status: Some(status),
                detail,
            } => write!(f, "{status}: {detail}"),
            ApiError::Transient {
                status: None,
                detail,
            } => write!(f, "network error: {detail}"),
            ApiError::Unreachable { detail } => write!(f, "cannot reach valet: {detail}"),
            ApiError::Malformed { detail } => write!(f, "malformed response: {detail}"),
            ApiError::TooLarge => write!(f, "response too large"),
            ApiError::Interrupted => write!(f, "interrupted"),
        }
    }
}

impl std::error::Error for ApiError {}

/// `retry-after` in whole seconds; an HTTP date or anything else is `None`.
fn parse_retry_after(v: &str) -> Option<Duration> {
    v.trim().parse::<u64>().ok().map(Duration::from_secs)
}

/// `(code, message)` from `{"error": {"message": …, "code": …}}`, if the body has that shape.
fn error_body(body: &[u8]) -> Option<(Option<String>, String)> {
    #[derive(Deserialize)]
    struct Envelope {
        error: Inner,
    }
    #[derive(Deserialize)]
    struct Inner {
        message: String,
        #[serde(default)]
        code: Option<serde_json::Value>,
    }
    let env: Envelope = serde_json::from_slice(body).ok()?;
    let code = match env.error.code {
        Some(serde_json::Value::String(s)) => Some(s),
        _ => None,
    };
    Some((code, env.error.message))
}

/// The first `BODY_EXCERPT` bytes of a body, as one line of text.
fn excerpt(body: &[u8]) -> String {
    let cut = &body[..body.len().min(BODY_EXCERPT)];
    one_line(&String::from_utf8_lossy(cut))
}

/// Runs of whitespace (newlines included) as single spaces, so `Display` stays one line.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn reply(status: u16, body: &str) -> Reply {
        Reply {
            status,
            retry_after: None,
            body: body.as_bytes().to_vec(),
            truncated: false,
        }
    }

    const VALET_ERROR: &str = r#"{"error":{"message":"m","type":"t","code":"model_not_allowed"}}"#;

    #[test]
    fn assistant_with_two_tool_calls_round_trips() {
        let call = |id: &str, name: &str, args: &str| ToolCall {
            id: id.into(),
            kind: "function".into(),
            function: FunctionCall {
                name: name.into(),
                arguments: args.into(),
            },
        };
        let msg = Message::Assistant {
            content: None,
            tool_calls: vec![
                call("call_1", "read_file", r#"{"path":"a.txt"}"#),
                call("call_2", "list_dir", r#"{"path":"."}"#),
            ],
        };
        let v = serde_json::to_value(&msg).unwrap();
        assert_eq!(
            v,
            json!({
                "role": "assistant",
                "content": null,
                "tool_calls": [
                    {"id": "call_1", "type": "function",
                     "function": {"name": "read_file", "arguments": "{\"path\":\"a.txt\"}"}},
                    {"id": "call_2", "type": "function",
                     "function": {"name": "list_dir", "arguments": "{\"path\":\".\"}"}}
                ]
            })
        );
        assert!(v["tool_calls"][0]["function"]["arguments"].is_string());
        let back: Message = serde_json::from_value(v).unwrap();
        assert_eq!(back, msg);
    }

    #[test]
    fn other_messages_serialize_by_role() {
        let msgs = [
            Message::System {
                content: "s".into(),
            },
            Message::User {
                content: "u".into(),
            },
            Message::Tool {
                tool_call_id: "call_1".into(),
                content: "out".into(),
            },
            Message::Assistant {
                content: Some("done".into()),
                tool_calls: vec![],
            },
        ];
        let v = serde_json::to_value(&msgs).unwrap();
        assert_eq!(
            v,
            json!([
                {"role": "system", "content": "s"},
                {"role": "user", "content": "u"},
                {"role": "tool", "tool_call_id": "call_1", "content": "out"},
                {"role": "assistant", "content": "done"}
            ])
        );
    }

    #[test]
    fn request_carries_model_messages_and_tools() {
        let messages = [Message::User {
            content: "hi".into(),
        }];
        let tools = [ToolSchema::function(
            "read_file",
            "Read a file",
            json!({"type": "object", "properties": {"path": {"type": "string"}}}),
        )];
        let req = ChatRequest {
            model: "m",
            messages: &messages,
            tools: &tools,
        };
        let v = serde_json::to_value(&req).unwrap();
        assert_eq!(v["model"], "m");
        assert_eq!(v["messages"][0]["role"], "user");
        assert_eq!(v["tools"][0]["type"], "function");
        assert_eq!(v["tools"][0]["function"]["name"], "read_file");
        assert_eq!(v["tools"][0]["function"]["parameters"]["type"], "object");
    }

    #[test]
    fn response_without_usage_and_with_unknown_fields_parses() {
        let body = br#"{
            "id": "gen-1", "object": "chat.completion", "provider": "x",
            "choices": [{
                "index": 0, "logprobs": null, "finish_reason": "tool_calls",
                "message": {
                    "role": "assistant", "content": "", "refusal": null, "reasoning": "hm",
                    "tool_calls": [{"id": "c1", "index": 0, "type": "function",
                                    "function": {"name": "list_dir", "arguments": "{}"}}]
                }
            }]
        }"#;
        let resp = ChatResponse::parse(body).unwrap();
        assert!(resp.usage.is_none());
        assert_eq!(resp.choices[0].finish_reason.as_deref(), Some("tool_calls"));
        match &resp.choices[0].message {
            Message::Assistant { tool_calls, .. } => assert_eq!(tool_calls[0].id, "c1"),
            m => panic!("not an assistant message: {m:?}"),
        }
    }

    #[test]
    fn response_with_usage_and_missing_tool_call_type_parses() {
        let body = br#"{"choices":[{"message":{"role":"assistant","content":"hi",
            "tool_calls":[{"id":"c1","function":{"name":"f","arguments":"{}"}}]},
            "finish_reason":"stop"}],
            "usage":{"prompt_tokens":3,"completion_tokens":4,"total_tokens":7}}"#;
        let resp = ChatResponse::parse(body).unwrap();
        assert_eq!(resp.usage.unwrap().total_tokens, 7);
        match &resp.choices[0].message {
            Message::Assistant { tool_calls, .. } => assert_eq!(tool_calls[0].kind, "function"),
            m => panic!("not an assistant message: {m:?}"),
        }
    }

    #[test]
    fn unparseable_or_empty_response_is_malformed() {
        for body in [&b"not json"[..], br#"{"choices":[]}"#, br#"{"id":"x"}"#] {
            assert!(
                matches!(ChatResponse::parse(body), Err(ApiError::Malformed { .. })),
                "{}",
                String::from_utf8_lossy(body)
            );
        }
    }

    #[test]
    fn statuses_map_to_their_class() {
        for status in [400, 401, 402, 403, 404, 413, 418, 499] {
            assert!(
                matches!(
                    ApiError::from_reply(&reply(status, VALET_ERROR)),
                    ApiError::Fatal { status: s, .. } if s == status
                ),
                "{status}"
            );
        }
        for status in [500, 502, 503, 504, 599] {
            assert!(
                matches!(
                    ApiError::from_reply(&reply(status, "x")),
                    ApiError::Transient { status: Some(s), .. } if s == status
                ),
                "{status}"
            );
        }
        assert!(matches!(
            ApiError::from_reply(&reply(429, "")),
            ApiError::RateLimited { retry_after: None }
        ));
    }

    #[test]
    fn valet_error_body_gives_code_and_message() {
        let e = ApiError::from_reply(&reply(403, VALET_ERROR));
        assert_eq!(
            e,
            ApiError::Fatal {
                status: 403,
                code: Some("model_not_allowed".into()),
                message: "m".into(),
            }
        );
        assert_eq!(e.to_string(), "403 model_not_allowed: m");
    }

    #[test]
    fn openrouter_numeric_code_is_dropped() {
        let e = ApiError::from_reply(&reply(
            402,
            r#"{"error":{"message":"Insufficient credits","code":402}}"#,
        ));
        assert_eq!(e.to_string(), "402: Insufficient credits");
    }

    #[test]
    fn non_json_502_keeps_the_first_200_bytes() {
        let body = "x".repeat(300);
        let e = ApiError::from_reply(&reply(502, &body));
        assert_eq!(
            e,
            ApiError::Transient {
                status: Some(502),
                detail: "x".repeat(200),
            }
        );
    }

    #[test]
    fn display_is_one_line() {
        let e = ApiError::from_reply(&reply(
            502,
            "<html>\n<body>\n  Bad gateway\n</body>\n</html>\n",
        ));
        assert_eq!(
            e.to_string(),
            "502: <html> <body> Bad gateway </body> </html>"
        );
    }

    #[test]
    fn retry_after_in_seconds_is_parsed_other_forms_are_not() {
        let with = |v: &str| {
            let mut r = reply(429, "");
            r.retry_after = Some(v.into());
            ApiError::from_reply(&r)
        };
        assert_eq!(
            with(" 12 "),
            ApiError::RateLimited {
                retry_after: Some(Duration::from_secs(12))
            }
        );
        for v in ["Wed, 21 Oct 2026 07:28:00 GMT", "1.5", "-3", ""] {
            assert_eq!(
                with(v),
                ApiError::RateLimited { retry_after: None },
                "{v:?}"
            );
        }
    }

    #[test]
    fn io_errors_map_to_their_class() {
        use io::ErrorKind::*;
        for kind in [TimedOut, ConnectionReset, ConnectionAborted, UnexpectedEof] {
            let e = ApiError::from_io(&io::Error::new(kind, "x"));
            assert!(
                matches!(e, ApiError::Transient { status: None, .. }),
                "{kind:?}"
            );
        }
        let e = ApiError::from_io(&io::Error::new(ConnectionRefused, "refused"));
        assert_eq!(
            e,
            ApiError::Unreachable {
                detail: "refused".into()
            }
        );
        assert_eq!(e.to_string(), "cannot reach valet: refused");
    }

    #[test]
    fn tool_schema_has_the_chat_completions_shape() {
        let s = ToolSchema::function("f", "d", json!({"type": "object"}));
        let v: Value = serde_json::to_value(&s).unwrap();
        assert_eq!(
            v,
            json!({"type": "function",
                   "function": {"name": "f", "description": "d", "parameters": {"type": "object"}}})
        );
    }
}
