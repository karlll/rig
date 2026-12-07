//! The built `rig` binary against the fake model: what goes to stdout and stderr, and the
//! exit codes (plans/m0.md, T9, "Output and exit codes"). Every test also checks that
//! the valet token appears in no output.

mod common;

use std::process::{Command, Output, Stdio};

use common::{FakeModel, answer, tool_call, valet_error};
use rig::tools::CANNOT_ASK;
use serde_json::json;

const KEY: &str = "valet-cli-test-token-5f3a";

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// Runs the binary with `args`, the key and `base_url` set, stdin from /dev/null.
fn rig(base_url: &str, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rig"));
    cmd.args(args)
        .env_remove("RIG_MODEL")
        .env("RIG_BASE_URL", base_url)
        .env("RIG_API_KEY", KEY);
    finish(cmd)
}

fn finish(mut cmd: Command) -> Run {
    let Output {
        status,
        stdout,
        stderr,
    } = cmd
        .stdin(Stdio::null())
        .output()
        .expect("run the rig binary");
    let run = Run {
        code: status.code(),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    };
    assert!(
        !run.stdout.contains(KEY) && !run.stderr.contains(KEY),
        "the key leaked:\nstdout: {}\nstderr: {}",
        run.stdout,
        run.stderr
    );
    run
}

#[test]
fn an_answer_goes_to_stdout_with_exit_0() {
    let model = FakeModel::start(vec![answer("It is 42.")]);
    let r = rig(&model.base_url(), &["what is the answer?"]);
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    assert_eq!(r.stdout, "It is 42.\n");
    assert_eq!(r.stderr, "");
    assert_eq!(model.requests().len(), 1);
}

#[test]
fn step_limit_exits_3() {
    let model = FakeModel::start(vec![tool_call("list_dir", json!({"path": "."}))]);
    let r = rig(&model.base_url(), &["--max-steps", "2", "loop forever"]);
    assert_eq!(r.code, Some(3), "stderr: {}", r.stderr);
    assert_eq!(r.stdout, "");
    assert!(
        r.stderr.contains("rig: stopped: step limit"),
        "{}",
        r.stderr
    );
    assert!(r.stderr.contains("rig: [1] list_dir: ."), "{}", r.stderr);
    assert_eq!(model.requests().len(), 2);
}

#[test]
fn a_401_exits_4() {
    let model = FakeModel::start(vec![valet_error(401, "invalid_token")]);
    let r = rig(&model.base_url(), &["anything"]);
    assert_eq!(r.code, Some(4), "stderr: {}", r.stderr);
    assert_eq!(r.stdout, "");
    assert!(
        r.stderr.contains("rig: stopped: model API error: 401"),
        "{}",
        r.stderr
    );
    assert_eq!(model.requests().len(), 1);
}

#[test]
fn unreachable_exits_4_with_the_hint() {
    // A port that was just free: nothing listens on it.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let base = format!("http://127.0.0.1:{port}/v1");
    let r = rig(&base, &["anything"]);
    assert_eq!(r.code, Some(4), "stderr: {}", r.stderr);
    assert!(r.stderr.contains("cannot reach valet"), "{}", r.stderr);
    assert!(
        r.stderr.contains(&format!("is valet running at {base}")),
        "{}",
        r.stderr
    );
    assert!(
        r.stderr.contains("Loopback network permission"),
        "{}",
        r.stderr
    );
}

#[test]
fn shell_without_a_terminal_is_refused_without_a_prompt() {
    let model = FakeModel::start(vec![
        tool_call("shell", json!({"command": "echo first"})),
        tool_call("shell", json!({"command": "echo second"})),
        answer("done"),
    ]);
    let r = rig(&model.base_url(), &["run two commands"]);
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    assert_eq!(r.stdout, "done\n");
    assert!(!r.stderr.contains("[y/N]"), "{}", r.stderr);
    assert_eq!(
        r.stderr.matches("stdin is not a terminal").count(),
        1,
        "{}",
        r.stderr
    );
    // Neither command ran, and the model was told rig could not ask (not that the user
    // declined), both times.
    let requests = model.requests();
    assert_eq!(requests.len(), 3);
    for (i, req) in requests.iter().enumerate().skip(1) {
        let last = req["messages"].as_array().unwrap().last().unwrap().clone();
        assert_eq!(last["role"], "tool", "request {i}");
        assert_eq!(last["content"], CANNOT_ASK, "request {i}");
    }
}

#[test]
fn stats_line_on_stderr() {
    let model = FakeModel::start(vec![answer("ok")]);
    let r = rig(&model.base_url(), &["--stats", "say ok"]);
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    assert_eq!(r.stdout, "ok\n");
    let line = r.stderr.lines().last().unwrap_or_default();
    assert!(
        line.starts_with("rig: stats: 1 steps, 100 tokens, ") && line.contains("peak memory "),
        "{line}"
    );
    assert!(!line.ends_with("unknown"), "{line}");
}

#[test]
fn missing_key_exits_2_naming_the_variable() {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rig"));
    cmd.arg("a task")
        .env_remove("RIG_API_KEY")
        .env("RIG_BASE_URL", "http://127.0.0.1:9/v1");
    let r = finish(cmd);
    assert_eq!(r.code, Some(2));
    assert!(r.stderr.contains("RIG_API_KEY is not set"), "{}", r.stderr);
    assert_eq!(r.stdout, "");
}

#[test]
fn usage_errors_exit_2_with_usage() {
    for args in [&[][..], &["--max-steps", "x", "task"], &["--bogus", "task"]] {
        let r = rig("http://127.0.0.1:9/v1", args);
        assert_eq!(r.code, Some(2), "{args:?}: {}", r.stderr);
        assert!(r.stderr.contains("usage: rig"), "{args:?}: {}", r.stderr);
        assert_eq!(r.stdout, "");
    }
}

#[test]
fn a_retry_is_reported_on_stderr() {
    let model = FakeModel::start(vec![valet_error(502, "upstream_error"), answer("fine")]);
    let r = rig(&model.base_url(), &["task"]);
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    assert!(
        r.stderr.contains("rig: model call failed (502: ")
            && r.stderr.contains("trying again in 1 s (attempt 2)"),
        "{}",
        r.stderr
    );
}
