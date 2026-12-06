//! The fake model server itself, driven over raw `std::net` sockets.

mod common;

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use common::{FakeModel, Scripted, answer, stalled, tool_call, valet_error};
use rig::api::{ApiError, ChatResponse, Message};
use rig::platform::Reply;
use serde_json::json;

/// POST `body` to the fake and return everything it sends back before closing, and how
/// long that took. Reads with a 5 s timeout so a broken fake fails the test instead of
/// hanging it.
fn post(fake: &FakeModel, body: &str) -> (std::io::Result<String>, Duration) {
    let mut s = TcpStream::connect(fake.addr()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let req = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer tok\r\ncontent-type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).unwrap();
    let start = Instant::now();
    let mut out = Vec::new();
    let result = s
        .read_to_end(&mut out)
        .map(|_| String::from_utf8(out).unwrap());
    (result, start.elapsed())
}

/// Split a raw response into its status, headers (lower case) and body.
fn parse(raw: &str) -> (u16, Vec<(String, String)>, String) {
    let (head, body) = raw.split_once("\r\n\r\n").expect("a response head");
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .unwrap()
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    (status, headers, body.to_owned())
}

#[test]
fn replies_follow_the_script_and_the_last_entry_repeats() {
    let fake = FakeModel::start(vec![
        valet_error(403, "model_not_allowed").header("retry-after", "3"),
        answer("hello"),
    ]);

    let (raw, _) = post(&fake, r#"{"n":1}"#);
    let (status, headers, body) = parse(&raw.unwrap());
    assert_eq!(status, 403);
    assert!(headers.contains(&("retry-after".into(), "3".into())));
    assert!(headers.contains(&("connection".into(), "close".into())));
    let reply = Reply {
        status,
        retry_after: None,
        body: body.into_bytes(),
        truncated: false,
    };
    assert_eq!(
        ApiError::from_reply(&reply).to_string(),
        "403 model_not_allowed: fake model_not_allowed"
    );

    for n in 2..=4 {
        let (raw, _) = post(&fake, &format!(r#"{{"n":{n}}}"#));
        let (status, _, body) = parse(&raw.unwrap());
        assert_eq!(status, 200, "request {n}");
        let resp = ChatResponse::parse(body.as_bytes()).unwrap();
        assert_eq!(
            resp.choices[0].message,
            Message::Assistant {
                content: Some("hello".into()),
                tool_calls: vec![]
            }
        );
    }

    assert_eq!(
        fake.requests(),
        vec![
            json!({"n": 1}),
            json!({"n": 2}),
            json!({"n": 3}),
            json!({"n": 4})
        ]
    );
    let first = &fake.recorded()[0];
    assert_eq!(first.method, "POST");
    assert_eq!(first.path, "/v1/chat/completions");
    assert_eq!(first.header("Authorization"), Some("Bearer tok"));
}

#[test]
fn helpers_build_chat_completions_bodies() {
    let fake = FakeModel::start(vec![
        tool_call("read_file", json!({"path": "a.txt"})),
        stalled(),
    ]);

    let (raw, _) = post(&fake, "{}");
    let (_, _, body) = parse(&raw.unwrap());
    let resp = ChatResponse::parse(body.as_bytes()).unwrap();
    assert_eq!(resp.usage.unwrap().total_tokens, 100);
    assert_eq!(resp.choices[0].finish_reason.as_deref(), Some("tool_calls"));
    match &resp.choices[0].message {
        Message::Assistant {
            content: None,
            tool_calls,
        } => {
            assert_eq!(tool_calls.len(), 1);
            assert!(tool_calls[0].id.starts_with("call_"));
            assert_eq!(tool_calls[0].function.name, "read_file");
            let args: serde_json::Value =
                serde_json::from_str(&tool_calls[0].function.arguments).unwrap();
            assert_eq!(args, json!({"path": "a.txt"}));
        }
        m => panic!("expected one tool call, got {m:?}"),
    }

    let (raw, _) = post(&fake, "{}");
    let (_, _, body) = parse(&raw.unwrap());
    let resp = ChatResponse::parse(body.as_bytes()).unwrap();
    assert_eq!(
        resp.choices[0].message,
        Message::Assistant {
            content: Some(String::new()),
            tool_calls: vec![]
        }
    );
}

#[test]
fn hang_sends_nothing_for_its_duration() {
    let fake = FakeModel::start(vec![Scripted::Hang(Duration::from_secs(2))]);
    let (raw, elapsed) = post(&fake, "{}");
    assert_eq!(raw.unwrap(), "", "a hang sends no bytes");
    assert!(
        elapsed >= Duration::from_millis(1_900) && elapsed < Duration::from_secs(4),
        "closed after {elapsed:?}"
    );
    assert_eq!(
        fake.requests(),
        vec![json!({})],
        "the request is still recorded"
    );
}

#[test]
fn close_ends_the_connection_without_a_response() {
    let fake = FakeModel::start(vec![Scripted::Close]);
    let (raw, elapsed) = post(&fake, "{}");
    match raw {
        Ok(s) => assert_eq!(s, "", "no response bytes"),
        Err(e) => assert_eq!(e.kind(), ErrorKind::ConnectionReset),
    }
    assert!(elapsed < Duration::from_secs(1), "took {elapsed:?}");
    assert_eq!(fake.requests().len(), 1);
}

#[test]
fn a_hang_does_not_hold_up_the_next_connection() {
    let fake = FakeModel::start(vec![Scripted::Hang(Duration::from_secs(30)), answer("a")]);
    // Open the hanging connection and leave it.
    let mut hung = TcpStream::connect(fake.addr()).unwrap();
    hung.write_all(b"POST / HTTP/1.1\r\nContent-Length: 2\r\n\r\n{}")
        .unwrap();
    // Wait until the fake has the request, so the next connection takes entry 2.
    let start = Instant::now();
    while fake.requests().is_empty() {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "first request never arrived"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let (raw, elapsed) = post(&fake, "{}");
    assert_eq!(parse(&raw.unwrap()).0, 200);
    assert!(elapsed < Duration::from_secs(1), "took {elapsed:?}");
}

#[test]
fn drop_stops_the_server_promptly() {
    let fake = FakeModel::start(vec![Scripted::Hang(Duration::from_secs(60))]);
    let addr = fake.addr();
    let mut hung = TcpStream::connect(&addr).unwrap();
    hung.write_all(b"POST / HTTP/1.1\r\nContent-Length: 2\r\n\r\n{}")
        .unwrap();
    let start = Instant::now();
    while fake.requests().is_empty() {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "request never arrived"
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    let start = Instant::now();
    drop(fake);
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "drop took {:?} with a 60 s hang in progress",
        start.elapsed()
    );
    let err = TcpStream::connect(&addr).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::ConnectionRefused);
}
