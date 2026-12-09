//! The built `rig` binary against the fake model: what goes to stdout and stderr, and the
//! exit codes (plans/m0.md, T9, "Output and exit codes"). Every test also checks that
//! the valet token appears in no output.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use common::{FakeModel, answer, tool_call, valet_error};
use rig::tools::{CANNOT_ASK, CANNOT_ASK_WRITE};
use serde_json::{Value, json};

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

/// `rig` with `dir` as its working directory.
fn rig_in(dir: &Path, base_url: &str, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rig"));
    cmd.args(args)
        .current_dir(dir)
        .env_remove("RIG_MODEL")
        .env("RIG_BASE_URL", base_url)
        .env("RIG_API_KEY", KEY);
    finish(cmd)
}

/// A fresh directory under the system temp dir, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("rig-cli-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The content of the last message in each request after the first: the tool results.
fn tool_results(model: &FakeModel) -> Vec<Value> {
    model
        .requests()
        .iter()
        .skip(1)
        .map(|r| r["messages"].as_array().unwrap().last().unwrap()["content"].clone())
        .collect()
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

/// A write, a shell command, an answer.
fn write_then_shell() -> FakeModel {
    FakeModel::start(vec![
        tool_call(
            "write_file",
            json!({"path": "out.txt", "content": "hello\n"}),
        ),
        tool_call("shell", json!({"command": "echo hi > shell.txt"})),
        answer("done"),
    ])
}

#[test]
fn yes_write_writes_without_a_prompt_and_still_refuses_the_shell() {
    let tmp = TempDir::new("yes-write");
    let model = write_then_shell();
    let r = rig_in(&tmp.0, &model.base_url(), &["--yes=write", "write and run"]);
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    assert_eq!(r.stdout, "done\n");
    assert!(!r.stderr.contains("[y/N]"), "{}", r.stderr);
    assert_eq!(
        fs::read_to_string(tmp.0.join("out.txt")).unwrap(),
        "hello\n"
    );
    assert!(!tmp.0.join("shell.txt").exists());
    assert_eq!(
        tool_results(&model),
        [
            json!("wrote 6 bytes to out.txt (new file)"),
            json!(CANNOT_ASK)
        ]
    );
    // The notice names only what is still refused, once.
    assert_eq!(
        r.stderr
            .matches("rig: stdin is not a terminal, so shell commands are refused without asking (see --yes)")
            .count(),
        1,
        "{}",
        r.stderr
    );
    // The model is not told the user confirms writes, and is told so about commands.
    let tools = model.requests()[0]["tools"].as_array().unwrap().clone();
    let description = |name: &str| {
        tools
            .iter()
            .find(|t| t["function"]["name"] == name)
            .unwrap()["function"]["description"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(!description("write_file").contains("confirms"));
    assert!(!description("edit_file").contains("confirms"));
    assert!(description("shell").contains("The user confirms each command"));
}

#[test]
fn without_yes_the_write_cannot_be_asked_about() {
    let tmp = TempDir::new("no-yes");
    let model = write_then_shell();
    let r = rig_in(&tmp.0, &model.base_url(), &["write and run"]);
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    assert!(!tmp.0.join("out.txt").exists());
    assert!(!tmp.0.join("shell.txt").exists());
    assert_eq!(
        tool_results(&model),
        [json!(CANNOT_ASK_WRITE), json!(CANNOT_ASK)]
    );
    assert_eq!(
        r.stderr
            .matches("so shell commands and file changes are refused without asking")
            .count(),
        1,
        "{}",
        r.stderr
    );
}

#[test]
fn yes_all_runs_everything_and_says_nothing_about_the_terminal() {
    let tmp = TempDir::new("yes-all");
    let model = write_then_shell();
    let r = rig_in(
        &tmp.0,
        &model.base_url(),
        &["--yes", "all", "write and run"],
    );
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    assert!(
        !r.stderr.contains("stdin is not a terminal"),
        "{}",
        r.stderr
    );
    assert_eq!(
        fs::read_to_string(tmp.0.join("out.txt")).unwrap(),
        "hello\n"
    );
    assert_eq!(fs::read_to_string(tmp.0.join("shell.txt")).unwrap(), "hi\n");
}
