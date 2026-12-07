//! A scripted fake of valet's chat-completions endpoint, for tests (native only).
//!
//! It answers one HTTP/1.1 request per connection with `Connection: close`: each
//! accepted connection takes the next script entry, and after the last entry the last
//! one repeats. Every request is recorded. Out of scope: chunked requests, keep-alive,
//! streaming.
#![allow(dead_code)] // each test crate uses only some of these helpers

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// What the fake does with one connection.
#[derive(Debug, Clone)]
pub enum Scripted {
    Reply {
        status: u16,
        headers: Vec<(String, String)>,
        body: String,
    },
    /// Accept, read the request, send nothing for this long, then close.
    Hang(Duration),
    /// Accept, read the request, close the connection without a response.
    Close,
}

impl Scripted {
    /// The same reply with one more response header. No effect on `Hang` and `Close`.
    pub fn header(mut self, name: &str, value: &str) -> Scripted {
        if let Scripted::Reply { headers, .. } = &mut self {
            headers.push((name.to_owned(), value.to_owned()));
        }
        self
    }
}

/// One request as the fake received it.
#[derive(Debug, Clone)]
pub struct Recorded {
    pub method: String,
    pub path: String,
    /// Header names in lower case, in the order sent.
    pub headers: Vec<(String, String)>,
    /// The body as JSON, or as a JSON string when it does not parse.
    pub body: Value,
}

impl Recorded {
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// How long a connection may take to send its request before the fake gives up on it.
const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// How often the threads look at the stop flag.
const TICK: Duration = Duration::from_millis(10);

pub struct FakeModel {
    port: u16,
    recorded: Arc<Mutex<Vec<Recorded>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FakeModel {
    /// Listen on `127.0.0.1:0` and answer from `script`. Panics on an empty script.
    pub fn start(script: Vec<Scripted>) -> FakeModel {
        assert!(!script.is_empty(), "FakeModel needs at least one entry");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
        listener.set_nonblocking(true).expect("set_nonblocking");
        let port = listener.local_addr().unwrap().port();
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));

        let thread = {
            let (recorded, stop) = (recorded.clone(), stop.clone());
            thread::spawn(move || accept_loop(listener, script, recorded, stop))
        };
        FakeModel {
            port,
            recorded,
            stop,
            thread: Some(thread),
        }
    }

    /// `http://127.0.0.1:<port>/v1`
    pub fn base_url(&self) -> String {
        format!("http://{}/v1", self.addr())
    }

    /// `127.0.0.1:<port>`, for raw sockets.
    pub fn addr(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    /// The request bodies, in the order they arrived.
    pub fn requests(&self) -> Vec<Value> {
        self.recorded().into_iter().map(|r| r.body).collect()
    }

    /// The whole requests (method, path, headers, body), in the order they arrived.
    pub fn recorded(&self) -> Vec<Recorded> {
        self.recorded.lock().unwrap().clone()
    }
}

impl Drop for FakeModel {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn accept_loop(
    listener: TcpListener,
    script: Vec<Scripted>,
    recorded: Arc<Mutex<Vec<Recorded>>>,
    stop: Arc<AtomicBool>,
) {
    let mut next = 0;
    let mut handlers = Vec::new();
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                let entry = script[next.min(script.len() - 1)].clone();
                next += 1;
                let (recorded, stop) = (recorded.clone(), stop.clone());
                // One thread per connection, so a `Hang` does not hold up the next request.
                handlers.push(thread::spawn(move || {
                    let _ = serve(stream, entry, &recorded, &stop);
                }));
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => thread::sleep(TICK),
            Err(_) => thread::sleep(TICK),
        }
    }
    for h in handlers {
        let _ = h.join();
    }
}

fn serve(
    stream: TcpStream,
    entry: Scripted,
    recorded: &Mutex<Vec<Recorded>>,
    stop: &AtomicBool,
) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    let request = read_request(&stream)?;
    recorded.lock().unwrap().push(request);

    match entry {
        Scripted::Reply {
            status,
            headers,
            body,
        } => {
            let mut out = format!(
                "HTTP/1.1 {status} {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n",
                reason(status),
                body.len()
            );
            for (k, v) in headers {
                out.push_str(&format!("{k}: {v}\r\n"));
            }
            out.push_str("\r\n");
            out.push_str(&body);
            let mut stream = stream;
            stream.write_all(out.as_bytes())?;
            stream.flush()
        }
        Scripted::Hang(d) => {
            let until = Instant::now() + d;
            while Instant::now() < until && !stop.load(Ordering::SeqCst) {
                thread::sleep(TICK);
            }
            Ok(())
        }
        Scripted::Close => Ok(()),
    }
}

/// The request line, headers and `Content-Length` body.
fn read_request(stream: &TcpStream) -> std::io::Result<Recorded> {
    let mut r = BufReader::new(stream);
    let mut line = String::new();
    r.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts.next().unwrap_or_default().to_owned();

    let mut headers = Vec::new();
    let mut len = 0usize;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_owned());
            if k == "content-length" {
                len = v.parse().unwrap_or(0);
            }
            headers.push((k, v));
        }
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    let body = serde_json::from_slice(&body)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&body).into_owned()));
    Ok(Recorded {
        method,
        path,
        headers,
        body,
    })
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Status",
    }
}

/// Tool-call ids, unique across a test binary: `call_1`, `call_2`, …
static NEXT_CALL: AtomicUsize = AtomicUsize::new(1);

/// A 200 chat-completions body with this message, the finish reason and
/// `usage.total_tokens = 100`.
fn completion(message: Value, finish_reason: &str) -> Scripted {
    let body = json!({
        "id": "gen-fake",
        "object": "chat.completion",
        "model": "fake",
        "choices": [{"index": 0, "message": message, "finish_reason": finish_reason}],
        "usage": {"prompt_tokens": 60, "completion_tokens": 40, "total_tokens": 100}
    });
    Scripted::Reply {
        status: 200,
        headers: Vec::new(),
        body: body.to_string(),
    }
}

/// The model asks for one tool call; `args` is sent as a JSON string, as the API does.
pub fn tool_call(name: &str, args: Value) -> Scripted {
    let id = format!("call_{}", NEXT_CALL.fetch_add(1, Ordering::Relaxed));
    completion(
        json!({
            "role": "assistant",
            "content": null,
            "tool_calls": [{
                "id": id,
                "type": "function",
                "function": {"name": name, "arguments": args.to_string()}
            }]
        }),
        "tool_calls",
    )
}

/// The model asks for several tool calls in one reply, in this order.
pub fn tool_calls(calls: &[(&str, Value)]) -> Scripted {
    let calls: Vec<Value> = calls
        .iter()
        .map(|(name, args)| {
            let id = format!("call_{}", NEXT_CALL.fetch_add(1, Ordering::Relaxed));
            json!({
                "id": id,
                "type": "function",
                "function": {"name": name, "arguments": args.to_string()}
            })
        })
        .collect();
    completion(
        json!({"role": "assistant", "content": null, "tool_calls": calls}),
        "tool_calls",
    )
}

/// The model answers with text and no tool calls.
pub fn answer(text: &str) -> Scripted {
    completion(json!({"role": "assistant", "content": text}), "stop")
}

/// The model says nothing: content `""`, no tool calls.
pub fn stalled() -> Scripted {
    completion(json!({"role": "assistant", "content": ""}), "stop")
}

/// valet's own error body: `{"error": {"message", "type", "code"}}`.
pub fn valet_error(status: u16, code: &str) -> Scripted {
    Scripted::Reply {
        status,
        headers: Vec::new(),
        body: json!({"error": {"message": format!("fake {code}"), "type": "fake", "code": code}})
            .to_string(),
    }
}
