//! `Host::post` against a local `std::net` listener (native only).
#![cfg(not(target_os = "wasi"))]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use rig::interrupt::Interrupt;
use rig::platform::{Host, HttpLimits, Platform};

/// Read one request's head and its `content-length` body, so the client is not cut off
/// mid-send.
fn read_request(stream: &TcpStream) {
    let mut r = BufReader::new(stream);
    let mut len = 0usize;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
            break;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body).unwrap();
}

#[test]
fn post_truncates_a_body_over_max_body() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        read_request(&s);
        let body = vec![b'x'; 10_000];
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nretry-after: 7\r\nconnection: close\r\n\r\n",
            body.len()
        );
        s.write_all(head.as_bytes()).unwrap();
        // The client may close once it has its 1 001 bytes; ignore the broken pipe.
        let _ = s.write_all(&body);
    });

    let limits = HttpLimits {
        timeout: Duration::from_secs(5),
        max_body: 1_000,
    };
    let reply = Host
        .post(
            &format!("http://{addr}/v1/chat/completions"),
            &[("content-type", "application/json")],
            b"{}",
            &limits,
            &Interrupt::new(),
        )
        .unwrap();
    assert_eq!(reply.status, 200);
    assert!(reply.truncated);
    assert_eq!(reply.body.len(), 1_000);
    assert_eq!(reply.retry_after.as_deref(), Some("7"));
    server.join().unwrap();
}

#[test]
fn post_keeps_a_body_of_exactly_max_body_and_any_status() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        read_request(&s);
        s.write_all(b"HTTP/1.1 503 Service Unavailable\r\ncontent-length: 5\r\nconnection: close\r\n\r\nbusy!")
            .unwrap();
    });

    let limits = HttpLimits {
        timeout: Duration::from_secs(5),
        max_body: 5,
    };
    let reply = Host
        .post(
            &format!("http://{addr}/"),
            &[],
            b"{}",
            &limits,
            &Interrupt::new(),
        )
        .unwrap();
    assert_eq!(reply.status, 503);
    assert!(!reply.truncated);
    assert_eq!(reply.body, b"busy!");
    assert_eq!(reply.retry_after, None);
    server.join().unwrap();
}

#[test]
fn post_times_out_when_the_server_never_answers() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    // Accept and hold the connection open without ever answering.
    let _server = thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        read_request(&s);
        thread::sleep(Duration::from_secs(10));
        drop(s);
    });

    let timeout = Duration::from_millis(500);
    let limits = HttpLimits {
        timeout,
        max_body: 1_000,
    };
    let start = Instant::now();
    let err = Host
        .post(
            &format!("http://{addr}/"),
            &[],
            b"{}",
            &limits,
            &Interrupt::new(),
        )
        .unwrap_err();
    let elapsed = start.elapsed();
    assert_eq!(err.kind(), std::io::ErrorKind::TimedOut, "{err}");
    // Well before the server's 10 s; not tighter, since the suite's load can delay it.
    assert!(elapsed < Duration::from_secs(5), "took {elapsed:?}");
}
