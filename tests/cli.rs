//! The built `rig` binary against the fake model: what goes to stdout and stderr, and the
//! exit codes (plans/m0.md, T9, "Output and exit codes"). Every test also checks that
//! the valet token appears in no output.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use common::{FakeModel, Scripted, answer, tool_call, valet_error};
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
    assert!(!r.stderr.contains("to the model"), "{}", r.stderr);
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
fn a_command_that_ran_shows_how_it_ended_but_not_its_output() {
    let model = FakeModel::start(vec![
        tool_call("shell", json!({"command": "echo hi"})),
        tool_call("shell", json!({"command": "echo oops >&2; exit 3"})),
        answer("done"),
    ]);
    let r = rig(&model.base_url(), &["--yes=shell", "run two commands"]);
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    assert_eq!(r.stdout, "done\n");
    let sizes: Vec<usize> = tool_results(&model)
        .iter()
        .map(|c| c.as_str().unwrap().len())
        .collect();
    assert_eq!(
        r.stderr,
        format!(
            "rig: [1] shell: echo hi\n\
             rig: [1] shell: exit status: 0 ({} bytes to the model)\n\
             rig: [2] shell: echo oops >&2; exit 3\n\
             rig: [2] shell: exit status: 3 ({} bytes to the model)\n",
            sizes[0], sizes[1]
        )
    );
}

/// A script's `rig "task" &` starts with `SIGINT` ignored, so that Ctrl-C leaves it alone.
#[test]
fn an_ignored_interrupt_stays_ignored() {
    // The command's parent is rig.
    let model = FakeModel::start(vec![
        tool_call("shell", json!({"command": "kill -INT $PPID; sleep 0.3"})),
        answer("Still here."),
    ]);
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c")
        .arg(r#"trap '' INT; exec "$0" --yes=shell go"#)
        .arg(env!("CARGO_BIN_EXE_rig"))
        .env_remove("RIG_MODEL")
        .env("RIG_BASE_URL", model.base_url())
        .env("RIG_API_KEY", KEY);
    let r = finish(cmd);
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    assert_eq!(r.stdout, "Still here.\n");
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
fn version_needs_no_configuration() {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rig"));
    cmd.arg("--version").env_remove("RIG_API_KEY");
    let run = finish(cmd);
    assert_eq!(run.code, Some(0));
    assert_eq!(run.stdout, format!("rig {}\n", env!("CARGO_PKG_VERSION")));
    assert_eq!(run.stderr, "");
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

/// The M2 exit criterion (D25, D24): 200 steps of large tool results end in an answer, not
/// `HistoryLimit`, with the history kept near its target and peak memory within 8 MiB.
#[test]
fn a_long_run_stays_within_the_history_and_memory_budgets() {
    const STEPS: usize = 200;
    // Under the 16 KiB tool_output cap, so each result is whole.
    const FILE: usize = 16 * 1024 - 512;
    const TARGET: usize = 256 * 1024; // Limits::default().history_target
    const MAX_HISTORY: usize = 512 * 1024;

    let dir = TempDir::new("long");
    let mut script = Vec::with_capacity(STEPS + 1);
    for i in 0..STEPS {
        let name = format!("f{i:03}.txt");
        // Different files and contents, so the repetition guard never trips.
        fs::write(dir.0.join(&name), format!("{i:03}").repeat(FILE / 3)).unwrap();
        script.push(tool_call("read_file", json!({ "path": name })));
    }
    script.push(answer("read them all"));
    let model = FakeModel::start(script);

    let started = std::time::Instant::now();
    let r = rig_in(
        &dir.0,
        &model.base_url(),
        &["--max-steps", "201", "--stats", "read every file"],
    );
    let took = started.elapsed();
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    assert_eq!(r.stdout, "read them all\n");
    assert!(r.stderr.contains("rig: trimmed "), "{}", r.stderr);
    assert!(took.as_secs() < 10, "took {took:?}");

    // rig: stats: 201 steps, … tokens, … s, N history bytes, M trimmed, peak memory X MiB
    let stats = r.stderr.lines().last().unwrap_or_default();
    let number_before = |unit: &str| -> f64 {
        let end = stats
            .find(unit)
            .unwrap_or_else(|| panic!("{unit} in {stats}"));
        stats[..end]
            .trim_end()
            .rsplit(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    eprintln!("{stats}");
    assert!(stats.starts_with("rig: stats: 201 steps, "), "{stats}");
    let history = number_before(" history bytes") as usize;
    let trimmed = number_before(" trimmed") as usize;
    let peak = number_before(" MiB");
    assert!(history <= MAX_HISTORY, "{stats}");
    assert!(trimmed >= STEPS - 6 - 20, "most results trimmed: {stats}");
    assert!(peak <= 8.0, "peak memory over D24's 8 MiB: {stats}");

    // The last request: at most the target plus one step's growth (an assistant message
    // and one whole result).
    let requests = model.requests();
    assert_eq!(requests.len(), STEPS + 1);
    let last: usize = requests[STEPS]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| serde_json::to_vec(m).unwrap().len())
        .sum();
    assert!(
        last <= TARGET + 17 * 1024,
        "last request's messages: {last} bytes"
    );
}

/// `rig` with `home` as `HOME` (or no `HOME` at all) and `work` as its working directory.
fn rig_home(home: Option<&Path>, work: &Path, base_url: &str, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rig"));
    cmd.args(args)
        .current_dir(work)
        .env_remove("RIG_MODEL")
        .env("RIG_BASE_URL", base_url)
        .env("RIG_API_KEY", KEY);
    match home {
        Some(h) => cmd.env("HOME", h),
        None => cmd.env_remove("HOME"),
    };
    finish(cmd)
}

/// Each message as (role, content), content `null` when there is none.
fn roles_and_contents(messages: &Value) -> Vec<(String, Value)> {
    messages
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["role"].as_str().unwrap().to_owned(), m["content"].clone()))
        .collect()
}

const SESSION_FILE: &str = ".local/state/rig/sessions/s1.json";

#[test]
fn a_session_is_created_then_continued() {
    let home = TempDir::new("session-home");
    let work = TempDir::new("session-work");

    let first = FakeModel::start(vec![answer("first answer")]);
    let r = rig_home(
        Some(&home.0),
        &work.0,
        &first.base_url(),
        &["--session", "s1", "first task"],
    );
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    assert_eq!(r.stderr, "rig: session s1 (new)\n");
    let file = home.0.join(SESSION_FILE);
    let saved: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["version"], 1);
    assert_eq!(saved["model"], "deepseek/deepseek-v4.1-flash-1017");
    let after_first = roles_and_contents(&saved["messages"]);
    assert_eq!(
        after_first[1..],
        [
            ("user".to_owned(), json!("first task")),
            ("assistant".to_owned(), json!("first answer")),
        ]
    );
    assert_eq!(after_first[0].0, "system");

    let second = FakeModel::start(vec![answer("second answer")]);
    let r = rig_home(
        Some(&home.0),
        &work.0,
        &second.base_url(),
        &["--session=s1", "second task"],
    );
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    assert!(
        r.stderr.starts_with("rig: session s1: 3 messages, ")
            && r.stderr.contains(" bytes, last updated ")
            && r.stderr.ends_with(" UTC\n"),
        "{}",
        r.stderr
    );
    // The model sees the first run's messages, then the new task.
    let requests = second.requests();
    assert_eq!(requests.len(), 1);
    let sent = roles_and_contents(&requests[0]["messages"]);
    assert_eq!(sent[..3], after_first[..]);
    assert_eq!(sent[3..], [("user".to_owned(), json!("second task"))]);
    // And the file then holds both runs.
    let saved: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    let mut want = sent.clone();
    want.push(("assistant".to_owned(), json!("second answer")));
    assert_eq!(roles_and_contents(&saved["messages"]), want);
}

#[test]
fn an_invalid_session_name_exits_2_before_any_model_call() {
    let home = TempDir::new("session-bad-name");
    let model = FakeModel::start(vec![answer("never")]);
    let r = rig_home(
        Some(&home.0),
        &home.0,
        &model.base_url(),
        &["--session", "../x", "task"],
    );
    assert_eq!(r.code, Some(2), "stderr: {}", r.stderr);
    assert!(
        r.stderr.starts_with("rig: invalid session name \"../x\": "),
        "{}",
        r.stderr
    );
    assert!(model.requests().is_empty());
    assert_eq!(fs::read_dir(&home.0).unwrap().count(), 0);
}

#[test]
fn a_session_without_home_exits_2_before_any_model_call() {
    let work = TempDir::new("session-no-home");
    let model = FakeModel::start(vec![answer("never")]);
    let r = rig_home(
        None,
        &work.0,
        &model.base_url(),
        &["--session", "s1", "task"],
    );
    assert_eq!(r.code, Some(2), "stderr: {}", r.stderr);
    assert_eq!(
        r.stderr,
        "rig: HOME is not set, so there is no place for sessions\n"
    );
    assert!(model.requests().is_empty());
}

#[test]
fn a_corrupt_session_exits_2_and_is_left_alone() {
    let home = TempDir::new("session-corrupt");
    let file = home.0.join(SESSION_FILE);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "{not json").unwrap();
    let model = FakeModel::start(vec![answer("never")]);
    let r = rig_home(
        Some(&home.0),
        &home.0,
        &model.base_url(),
        &["--session", "s1", "task"],
    );
    assert_eq!(r.code, Some(2), "stderr: {}", r.stderr);
    assert!(
        r.stderr
            .starts_with("rig: cannot load session s1: not a session file: "),
        "{}",
        r.stderr
    );
    assert!(model.requests().is_empty());
    assert_eq!(fs::read_to_string(&file).unwrap(), "{not json");
}

#[test]
fn without_session_nothing_is_written_under_home() {
    let home = TempDir::new("no-session-home");
    let work = TempDir::new("no-session-work");
    let model = FakeModel::start(vec![answer("done")]);
    let r = rig_home(Some(&home.0), &work.0, &model.base_url(), &["task"]);
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    assert_eq!(r.stderr, "");
    assert_eq!(fs::read_dir(&home.0).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn a_failing_save_is_reported_once_and_the_run_goes_on() {
    use std::os::unix::fs::PermissionsExt;
    let home = TempDir::new("session-read-only");
    let dir = home.0.join(".local/state/rig/sessions");
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
    let model = FakeModel::start(vec![
        tool_call("list_dir", json!({"path": "."})),
        answer("done anyway"),
    ]);
    let r = rig_home(
        Some(&home.0),
        &home.0,
        &model.base_url(),
        &["--session", "s1", "task"],
    );
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    assert_eq!(r.stdout, "done anyway\n");
    // Three saves failed (two steps and the last); one line says so.
    assert_eq!(
        r.stderr.matches("rig: could not save session s1: ").count(),
        1,
        "{}",
        r.stderr
    );
    assert!(
        r.stderr.contains("; the run goes on unsaved\n"),
        "{}",
        r.stderr
    );
    assert!(!dir.join("s1.json").exists());
}

// Planning (plans/m3.md).

/// An `update_plan` call's arguments with these (text, status) steps.
fn plan(steps: &[(&str, &str)]) -> Value {
    let steps: Vec<Value> = steps
        .iter()
        .map(|(text, status)| json!({"text": text, "status": status}))
        .collect();
    json!({ "steps": steps })
}

#[test]
fn a_plan_is_offered_and_kept_in_the_session() {
    let home = TempDir::new("plan-home");
    let work = TempDir::new("plan-work");
    let steps = plan(&[("write a", "in_progress"), ("write b", "pending")]);

    let first = FakeModel::start(vec![
        tool_call("update_plan", steps.clone()),
        answer("not finished"),
    ]);
    let args = ["--session", "s1", "task"];
    let r = rig_home(Some(&home.0), &work.0, &first.base_url(), &args);
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    let offered = first.requests()[0]["tools"].clone();
    assert!(
        offered
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["function"]["name"] == "update_plan"),
        "{offered}"
    );
    assert_eq!(tool_results(&first), [json!("plan updated: 0 of 2 done")]);
    let file = fs::read_to_string(home.0.join(SESSION_FILE)).unwrap();
    let saved: Value = serde_json::from_str(&file).unwrap();
    assert_eq!(saved["version"], 1);

    let second = FakeModel::start(vec![answer("done")]);
    let r = rig_home(Some(&home.0), &work.0, &second.base_url(), &args);
    assert_eq!(r.code, Some(0), "stderr: {}", r.stderr);
    let sent = second.requests()[0]["messages"].clone();
    assert_eq!(
        sent[2]["tool_calls"][0]["function"]["arguments"],
        steps.to_string(),
        "{sent}"
    );
}

const CHECKLIST: &str = "rig: [1] plan: 1 of 3 done
rig:   [x] one
rig:   [>] two
rig:   [ ] three
";
const LEFT: &str = "rig: plan: 1 of 3 done, left:
rig:   [>] two
rig:   [ ] three
";

fn one_of_three() -> Scripted {
    tool_call(
        "update_plan",
        plan(&[
            ("one", "done"),
            ("two", "in_progress"),
            ("three", "pending"),
        ]),
    )
}

#[test]
fn an_answer_with_open_steps_names_them_on_stderr() {
    let model = FakeModel::start(vec![one_of_three(), answer("enough")]);
    let r = rig(&model.base_url(), &["--stats", "task"]);
    assert_eq!(r.code, Some(0));
    assert_eq!(r.stdout, "enough\n");
    let want = format!("{CHECKLIST}{LEFT}rig: stats: ");
    assert!(r.stderr.starts_with(&want), "{}", r.stderr);
}

#[test]
fn a_stopped_run_names_the_open_steps_after_the_reason() {
    let model = FakeModel::start(vec![one_of_three()]);
    let r = rig(&model.base_url(), &["--max-steps", "1", "task"]);
    assert_eq!(r.code, Some(3));
    assert_eq!(r.stdout, "");
    assert_eq!(
        r.stderr,
        format!("{CHECKLIST}rig: stopped: step limit reached (1 steps)\n{LEFT}")
    );
}

#[test]
fn a_finished_plan_and_a_refused_one_leave_nothing_to_name() {
    let model = FakeModel::start(vec![
        tool_call("update_plan", plan(&[("one", "done")])),
        tool_call("update_plan", plan(&[("one", "active")])),
        answer("done"),
    ]);
    let r = rig(&model.base_url(), &["task"]);
    assert_eq!(r.code, Some(0));
    assert_eq!(
        r.stderr,
        "rig: [1] plan: 1 of 1 done\nrig:   [x] one\n\
         rig: [2] update_plan: {\"steps\":[{\"status\":\"active\",\"text\":\"one\"}]}\n"
    );
}
