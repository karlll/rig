//! `ModelClient` against the fake model server (native only).

mod common;

use std::net::TcpListener;
use std::time::{Duration, Instant};

use common::{FakeModel, Scripted, answer, valet_error};
use rig::agent::Event;
use rig::api::{ApiError, ChatRequest, ChatResponse, Message, ToolSchema};
use rig::client::{CallCost, ModelClient};
use rig::config::{Config, Limits};
use rig::interrupt::Interrupt;
use rig::platform::Host;
use serde_json::json;

/// Never raised.
static NEVER: Interrupt = Interrupt::new();

const KEY: &str = "valet-test-token-8f3a";
const MODEL: &str = "test/model";

fn config(base_url: String) -> Config {
    Config {
        base_url,
        api_key: KEY.into(),
        model: MODEL.into(),
    }
}

fn messages() -> Vec<Message> {
    vec![Message::User {
        content: "hi".into(),
    }]
}

fn tools() -> Vec<ToolSchema> {
    vec![ToolSchema::function(
        "read_file",
        "Read a file",
        json!({"type": "object", "properties": {"path": {"type": "string"}}}),
    )]
}

/// What one call returned, the events it reported and how long it took.
struct Outcome {
    result: Result<(ChatResponse, CallCost), ApiError>,
    events: Vec<(u32, Duration, String)>,
    elapsed: Duration,
}

fn call_with(base_url: String, limits: &Limits, deadline: Duration) -> Outcome {
    let client = ModelClient::new(&Host, &config(base_url), limits, &NEVER);
    let mut events = Vec::new();
    let start = Instant::now();
    let result = client.call(
        &messages(),
        &tools(),
        start + deadline,
        &mut |e: Event| match e {
            Event::Retry {
                attempt,
                wait,
                reason,
            } => events.push((attempt, wait, reason.to_owned())),
            e => panic!("the client reports only retries, got {e:?}"),
        },
    );
    let elapsed = start.elapsed();
    Outcome {
        result,
        events,
        elapsed,
    }
}

fn call(fake: &FakeModel) -> Outcome {
    call_with(fake.base_url(), &Limits::default(), Duration::from_secs(60))
}

/// The error, after checking that the key's text is in neither its `Display` nor `Debug`.
fn error(o: &Outcome) -> &ApiError {
    let e = o.result.as_ref().expect_err("expected an error");
    for text in [e.to_string(), format!("{e:?}")] {
        assert!(!text.contains(KEY), "key leaked: {text}");
    }
    for (_, _, reason) in &o.events {
        assert!(!reason.contains(KEY), "key leaked in an event: {reason}");
    }
    e
}

fn ok(o: Outcome) -> (ChatResponse, CallCost) {
    o.result.expect("expected an answer")
}

#[test]
fn request_carries_the_token_the_model_and_the_tools() {
    let fake = FakeModel::start(vec![answer("hello")]);
    let o = call(&fake);
    assert!(o.events.is_empty());
    let (resp, cost) = ok(o);
    assert_eq!(
        resp.choices[0].message,
        Message::Assistant {
            content: Some("hello".into()),
            tool_calls: vec![]
        }
    );
    assert_eq!(cost.tokens, 100, "usage.total_tokens");

    let reqs = fake.recorded();
    assert_eq!(reqs.len(), 1);
    let r = &reqs[0];
    assert_eq!(r.method, "POST");
    assert_eq!(r.path, "/v1/chat/completions");
    assert_eq!(r.header("authorization"), Some(&*format!("Bearer {KEY}")));
    assert_eq!(r.header("content-type"), Some("application/json"));
    assert_eq!(r.body["model"], MODEL);
    assert_eq!(r.body["messages"][0]["content"], "hi");
    assert_eq!(r.body["tools"][0]["function"]["name"], "read_file");
}

#[test]
fn two_502s_then_an_answer_succeeds_after_two_retries() {
    let fake = FakeModel::start(vec![
        valet_error(502, "upstream"),
        valet_error(502, "upstream"),
        answer("ok"),
    ]);
    let o = call(&fake);
    let waits: Vec<_> = o.events.iter().map(|(a, w, _)| (*a, *w)).collect();
    assert_eq!(
        waits,
        vec![(2, Duration::from_secs(1)), (3, Duration::from_secs(4))]
    );
    assert!(o.events[0].2.starts_with("502"), "{}", o.events[0].2);
    assert!(o.elapsed >= Duration::from_secs(5), "{:?}", o.elapsed);
    ok(o);
    assert_eq!(fake.requests().len(), 3);
}

#[test]
fn three_502s_return_transient() {
    let fake = FakeModel::start(vec![valet_error(502, "upstream")]);
    let o = call(&fake);
    assert!(matches!(
        error(&o),
        ApiError::Transient {
            status: Some(502),
            ..
        }
    ));
    assert_eq!(o.events.len(), 2);
    assert_eq!(
        fake.requests().len(),
        3,
        "the first attempt and two retries"
    );
}

#[test]
fn a_dropped_connection_is_retried() {
    let fake = FakeModel::start(vec![Scripted::Close, answer("ok")]);
    let o = call(&fake);
    assert_eq!(o.events.len(), 1);
    ok(o);
    assert_eq!(fake.requests().len(), 2);
}

#[test]
fn a_429_is_waited_out_for_its_retry_after() {
    let fake = FakeModel::start(vec![
        valet_error(429, "rate_limited").header("retry-after", "1"),
        answer("ok"),
    ]);
    let o = call(&fake);
    assert!(o.elapsed >= Duration::from_secs(1), "{:?}", o.elapsed);
    let waits: Vec<_> = o.events.iter().map(|(a, w, _)| (*a, *w)).collect();
    assert_eq!(waits, vec![(2, Duration::from_secs(1))]);
    ok(o);
    assert_eq!(fake.requests().len(), 2);
}

#[test]
fn four_429s_return_rate_limited() {
    let fake = FakeModel::start(vec![
        valet_error(429, "rate_limited").header("retry-after", "1"),
    ]);
    let o = call(&fake);
    assert!(matches!(error(&o), ApiError::RateLimited { .. }));
    assert_eq!(o.events.len(), 3);
    assert_eq!(
        fake.requests().len(),
        4,
        "the first attempt and three waits"
    );
}

#[test]
fn a_429_wait_never_goes_past_the_deadline() {
    let fake = FakeModel::start(vec![
        valet_error(429, "rate_limited").header("retry-after", "30"),
    ]);
    let o = call_with(fake.base_url(), &Limits::default(), Duration::from_secs(1));
    assert!(matches!(error(&o), ApiError::RateLimited { .. }));
    assert!(o.elapsed < Duration::from_secs(2), "{:?}", o.elapsed);
    assert!(
        o.events[0].1 <= Duration::from_secs(1),
        "wait cut to the deadline"
    );
    assert_eq!(fake.requests().len(), 1);
}

#[test]
fn a_403_is_fatal_after_one_request() {
    let fake = FakeModel::start(vec![valet_error(403, "model_not_allowed")]);
    let o = call(&fake);
    match error(&o) {
        ApiError::Fatal {
            status: 403, code, ..
        } => assert_eq!(code.as_deref(), Some("model_not_allowed")),
        e => panic!("expected Fatal 403, got {e:?}"),
    }
    assert!(o.events.is_empty());
    assert_eq!(fake.requests().len(), 1);
}

#[test]
fn a_hang_past_the_deadline_times_out_without_a_retry() {
    let fake = FakeModel::start(vec![Scripted::Hang(Duration::from_secs(10))]);
    let o = call_with(fake.base_url(), &Limits::default(), Duration::from_secs(1));
    assert!(
        matches!(error(&o), ApiError::Transient { status: None, .. }),
        "{:?}",
        o.result.as_ref().err()
    );
    assert!(o.elapsed < Duration::from_secs(3), "{:?}", o.elapsed);
    assert_eq!(fake.requests().len(), 1, "no retry after the deadline");
}

#[test]
fn call_timeout_bounds_each_attempt() {
    let fake = FakeModel::start(vec![Scripted::Hang(Duration::from_secs(10)), answer("ok")]);
    let limits = Limits {
        call_timeout: Duration::from_millis(500),
        ..Limits::default()
    };
    let o = call_with(fake.base_url(), &limits, Duration::from_secs(60));
    assert_eq!(o.events.len(), 1);
    assert!(o.elapsed < Duration::from_secs(3), "{:?}", o.elapsed);
    ok(o);
}

#[test]
fn no_listener_is_unreachable_and_not_retried() {
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let o = call_with(
        format!("http://127.0.0.1:{port}/v1"),
        &Limits::default(),
        Duration::from_secs(60),
    );
    assert!(
        matches!(error(&o), ApiError::Unreachable { .. }),
        "{:?}",
        o.result.as_ref().err()
    );
    assert!(o.events.is_empty());
    assert!(o.elapsed < Duration::from_secs(1), "{:?}", o.elapsed);
}

#[test]
fn a_response_without_usage_costs_its_bytes_over_four() {
    let body = json!({"choices": [{"message": {"role": "assistant", "content": "hi"},
                                   "finish_reason": "stop"}]})
    .to_string();
    let fake = FakeModel::start(vec![Scripted::Reply {
        status: 200,
        headers: vec![],
        body: body.clone(),
    }]);
    let (resp, cost) = ok(call(&fake));
    assert!(resp.usage.is_none());
    let (msgs, tools) = (messages(), tools());
    let request = serde_json::to_vec(&ChatRequest {
        model: MODEL,
        messages: &msgs,
        tools: &tools,
    })
    .unwrap();
    assert_eq!(cost.request_bytes, request.len());
    assert_eq!(cost.response_bytes, body.len());
    assert_eq!(cost.tokens, ((request.len() + body.len()) / 4) as u64);
}

#[test]
fn a_body_over_max_response_is_too_large_and_not_retried() {
    let fake = FakeModel::start(vec![answer(&"x".repeat(2_000))]);
    let limits = Limits {
        max_response: 1_000,
        ..Limits::default()
    };
    let o = call_with(fake.base_url(), &limits, Duration::from_secs(60));
    assert_eq!(error(&o), &ApiError::TooLarge);
    assert_eq!(fake.requests().len(), 1);
}

#[test]
fn an_unparseable_200_is_malformed_and_not_retried() {
    let fake = FakeModel::start(vec![Scripted::Reply {
        status: 200,
        headers: vec![],
        body: "not json".into(),
    }]);
    let o = call(&fake);
    assert!(matches!(error(&o), ApiError::Malformed { .. }));
    assert_eq!(fake.requests().len(), 1);
}

#[test]
fn a_key_echoed_by_the_server_is_redacted() {
    let fake = FakeModel::start(vec![Scripted::Reply {
        status: 401,
        headers: vec![],
        body: json!({"error": {"message": format!("bad token {KEY}"), "code": "unauthorized"}})
            .to_string(),
    }]);
    let o = call(&fake);
    let e = error(&o);
    assert!(e.to_string().contains("<redacted>"), "{e}");
}

#[test]
fn the_client_debug_hides_the_key() {
    let client = ModelClient::new(
        &Host,
        &config("http://127.0.0.1:1/v1".into()),
        &Limits::default(),
        &NEVER,
    );
    let s = format!("{client:?}");
    assert!(!s.contains(KEY), "{s}");
}

/// One call with `stop` raised after 300 ms.
fn interrupted_call(fake: &FakeModel) -> (ApiError, Vec<String>) {
    let stop = Interrupt::new();
    let config = config(fake.base_url());
    let client = ModelClient::new(&Host, &config, &Limits::default(), &stop);
    let mut events = Vec::new();
    let start = Instant::now();
    let result = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(300));
            stop.raise();
        });
        client.call(
            &messages(),
            &tools(),
            start + Duration::from_secs(60),
            &mut |e| events.push(format!("{e:?}")),
        )
    });
    // Far below what is waited for (10 s); not tighter, for a loaded machine.
    assert!(start.elapsed() < Duration::from_secs(5));
    (result.map(|_| ()).unwrap_err(), events)
}

#[test]
fn an_interrupt_ends_a_hanging_call_without_a_retry() {
    let fake = FakeModel::start(vec![Scripted::Hang(Duration::from_secs(10)), answer("ok")]);
    let (error, events) = interrupted_call(&fake);
    assert_eq!(error, ApiError::Interrupted);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(fake.requests().len(), 1);
}

#[test]
fn an_interrupt_ends_the_wait_before_a_retry() {
    let fake = FakeModel::start(vec![
        valet_error(429, "rate_limited").header("retry-after", "10"),
        answer("ok"),
    ]);
    let (error, events) = interrupted_call(&fake);
    assert_eq!(error, ApiError::Interrupted);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(fake.requests().len(), 1, "no attempt after the interrupt");
}
