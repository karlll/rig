//! `Agent::run` against the fake model: every way a run can end, reached and reported
//! (plans/m0.md, T8). Each test also asserts how many requests the model got, so no
//! scenario makes more calls than its limit allows.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::{FakeModel, Scripted, answer, stalled, tool_call, tool_calls, valet_error};
use rig::agent::{Agent, Event, Outcome, Stats, StopReason};
use rig::api::ApiError;
use rig::client::ModelClient;
use rig::config::{Config, Limits};
use rig::guards::NUDGE;
use rig::history::TRIMMED_PREFIX;
use rig::platform::{Host, RunLimits};
use rig::tools::{
    Confirm, DECLINED, Decision, EditFile, Registry, Request, Root, ShellTool, WriteBudget,
    WriteFile,
};
use serde_json::{Value, json};

/// Answers every question with `answer`, and records each: a command as itself, a file
/// change as `write <path>` or `edit <path>`.
struct FakeConfirm {
    answer: bool,
    asked: Vec<String>,
}

impl Confirm for FakeConfirm {
    fn confirm(&mut self, request: &Request) -> Decision {
        self.asked.push(match request {
            Request::Command { command } => (*command).to_owned(),
            Request::Write { path, .. } => format!("write {path}"),
            Request::Edit { path, .. } => format!("edit {path}"),
        });
        Decision::from(self.answer)
    }
}

/// A fresh directory under the system temp dir, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("rig-scenario-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// One run's result, with what the fake model received.
struct Run {
    outcome: Outcome,
    stats: Stats,
    requests: Vec<Value>,
    confirm: FakeConfirm,
    events: Vec<String>,
    elapsed: Duration,
}

fn run_with(script: Vec<Scripted>, limits: Limits, confirm_answer: bool) -> Run {
    let model = FakeModel::start(script);
    let config = Config {
        base_url: model.base_url(),
        api_key: "valet-test-token".into(),
        model: "test/model".into(),
    };
    let mut confirm = FakeConfirm {
        answer: confirm_answer,
        asked: Vec::new(),
    };
    let mut events = Vec::new();
    let start = Instant::now();
    let (outcome, stats) = {
        let mut agent = Agent {
            client: ModelClient::new(&Host, &config, &limits),
            tools: Registry::with_file_tools(limits.tool_output).with(ShellTool::new(
                &Host,
                &mut confirm,
                RunLimits::from_limits(&limits),
            )),
            limits: limits.clone(),
        };
        agent.run("the task", &mut |e| {
            events.push(match e {
                Event::ToolCall { step, name, .. } => format!("call {step} {name}"),
                Event::ToolResult { step, name, .. } => format!("result {step} {name}"),
                Event::Retry { attempt, .. } => format!("retry {attempt}"),
                Event::Trimmed { results, .. } => format!("trimmed {results}"),
            })
        })
    };
    Run {
        outcome,
        stats,
        requests: model.requests(),
        confirm,
        events,
        elapsed: start.elapsed(),
    }
}

fn run(script: Vec<Scripted>, limits: Limits) -> Run {
    run_with(script, limits, true)
}

/// The messages of request `i`.
fn messages(r: &Run, i: usize) -> &Vec<Value> {
    r.requests[i]["messages"].as_array().unwrap()
}

/// The ids of the tool calls in an assistant message.
fn call_ids(message: &Value) -> Vec<String> {
    message["tool_calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn tool_calls_then_an_answer() {
    let dir = TempDir::new("answer");
    fs::write(dir.path("notes.txt"), "the secret is 42\n").unwrap();
    let r = run(
        vec![
            tool_call("list_dir", json!({"path": dir.path("")})),
            tool_call("read_file", json!({"path": dir.path("notes.txt")})),
            answer("It is 42."),
        ],
        Limits::default(),
    );
    assert_eq!(r.outcome, Outcome::Answer("It is 42.".into()));
    assert_eq!(r.requests.len(), 3);
    assert_eq!((r.stats.steps, r.stats.tokens), (3, 300));

    let m = messages(&r, 2);
    let roles: Vec<_> = m.iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(
        roles,
        ["system", "user", "assistant", "tool", "assistant", "tool"]
    );
    assert!(
        m[0]["content"]
            .as_str()
            .unwrap()
            .contains("Working directory: ")
    );
    assert_eq!(m[1]["content"], "the task");
    assert_eq!(m[3]["tool_call_id"], call_ids(&m[2])[0].as_str());
    assert_eq!(m[3]["content"], "notes.txt");
    assert_eq!(m[5]["tool_call_id"], call_ids(&m[4])[0].as_str());
    assert_eq!(m[5]["content"], "the secret is 42\n");
    // The tools are offered on every request.
    let names: Vec<_> = r.requests[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["read_file", "list_dir", "shell"]);
    assert_eq!(
        r.events,
        [
            "call 1 list_dir",
            "result 1 list_dir",
            "call 2 read_file",
            "result 2 read_file"
        ]
    );
}

#[test]
fn two_calls_in_one_reply_run_in_order() {
    let dir = TempDir::new("two");
    fs::write(dir.path("a"), "A").unwrap();
    fs::write(dir.path("b"), "B").unwrap();
    let r = run(
        vec![
            tool_calls(&[
                ("read_file", json!({"path": dir.path("a")})),
                ("read_file", json!({"path": dir.path("b")})),
            ]),
            answer("done"),
        ],
        Limits::default(),
    );
    assert_eq!(r.outcome, Outcome::Answer("done".into()));
    assert_eq!(r.requests.len(), 2);
    let m = messages(&r, 1);
    assert_eq!(m.len(), 5);
    let ids = call_ids(&m[2]);
    assert_eq!(
        (m[3]["role"].as_str(), m[3]["content"].as_str()),
        (Some("tool"), Some("A"))
    );
    assert_eq!(
        (m[4]["role"].as_str(), m[4]["content"].as_str()),
        (Some("tool"), Some("B"))
    );
    assert_eq!(m[3]["tool_call_id"], ids[0].as_str());
    assert_eq!(m[4]["tool_call_id"], ids[1].as_str());
}

#[test]
fn the_same_call_forever_is_a_repetition() {
    let r = run(
        vec![tool_call("list_dir", json!({"path": "."}))],
        Limits::default(),
    );
    assert_eq!(
        r.outcome,
        Outcome::Stopped(StopReason::Repetition {
            tool: "list_dir".into(),
            count: 3
        })
    );
    assert_eq!(r.requests.len(), 3);
}

#[test]
fn a_repetition_still_answers_every_call_of_its_reply() {
    let dir = TempDir::new("rep");
    let same = ("list_dir", json!({"path": dir.path("")}));
    let r = run(
        vec![
            tool_call("list_dir", json!({"path": dir.path("")})),
            tool_call("list_dir", json!({"path": dir.path("")})),
            tool_calls(&[same.clone(), ("read_file", json!({"path": dir.path("x")}))]),
        ],
        Limits::default(),
    );
    assert!(matches!(
        r.outcome,
        Outcome::Stopped(StopReason::Repetition { .. })
    ));
    assert_eq!(r.requests.len(), 3);
    // The read_file after the breach did not run.
    assert_eq!(
        r.events.iter().filter(|e| e.contains("read_file")).count(),
        0
    );
}

/// `n` replies, each a tool call with different arguments, so nothing repeats.
fn distinct_calls(n: usize) -> Vec<Scripted> {
    (0..n)
        .map(|i| {
            tool_call(
                "read_file",
                json!({"path": format!("/nonexistent/rig/{i}")}),
            )
        })
        .collect()
}

#[test]
fn steps_run_out() {
    let limits = Limits {
        max_steps: 5,
        ..Limits::default()
    };
    let r = run(distinct_calls(20), limits);
    assert_eq!(
        r.outcome,
        Outcome::Stopped(StopReason::StepLimit { steps: 5 })
    );
    assert_eq!(r.requests.len(), 5);
}

#[test]
fn tokens_run_out() {
    let limits = Limits {
        max_tokens: 250,
        ..Limits::default()
    };
    let r = run(distinct_calls(20), limits);
    assert_eq!(
        r.outcome,
        Outcome::Stopped(StopReason::TokenLimit {
            used: 300,
            limit: 250
        })
    );
    assert_eq!(r.requests.len(), 3);
}

#[test]
fn a_large_tool_result_overfills_the_history() {
    let dir = TempDir::new("big");
    fs::write(dir.path("big"), "x".repeat(10_000)).unwrap();
    let limits = Limits {
        max_history: 8 * 1024,
        ..Limits::default()
    };
    let r = run(
        vec![tool_call("read_file", json!({"path": dir.path("big")}))],
        limits,
    );
    match r.outcome {
        Outcome::Stopped(StopReason::HistoryLimit { bytes, limit }) => {
            assert_eq!(limit, 8 * 1024);
            assert!(bytes > limit && bytes == r.stats.history_bytes, "{bytes}");
        }
        o => panic!("{o:?}"),
    }
    assert_eq!(r.requests.len(), 1);
}

#[test]
fn old_tool_results_are_trimmed_and_the_run_answers() {
    let dir = TempDir::new("trim");
    let mut script = Vec::new();
    for i in 0..6 {
        fs::write(dir.path(&format!("f{i}")), format!("{i}").repeat(3000)).unwrap();
        script.push(tool_call(
            "read_file",
            json!({"path": dir.path(&format!("f{i}"))}),
        ));
    }
    script.push(answer("done"));
    let limits = Limits {
        history_target: 8 * 1024,
        keep_results: 2,
        ..Limits::default()
    };
    let r = run(script, limits);
    assert_eq!(r.outcome, Outcome::Answer("done".into()));
    assert_eq!(r.requests.len(), 7);
    assert!(r.stats.trimmed > 0, "{:?}", r.stats);
    assert!(
        r.events.iter().any(|e| e.starts_with("trimmed ")),
        "{:?}",
        r.events
    );

    // The last request: system, task, then six (assistant, tool) pairs.
    let last = messages(&r, 6);
    let results: Vec<&str> = last
        .iter()
        .filter(|m| m["role"] == "tool")
        .map(|m| m["content"].as_str().unwrap())
        .collect();
    assert_eq!(results.len(), 6, "every call still has its result");
    assert!(results[0].starts_with(TRIMMED_PREFIX), "{}", results[0]);
    assert!(results[0].contains("3000 bytes"), "{}", results[0]);
    for (i, r) in results.iter().enumerate().skip(4) {
        assert!(
            r.contains(&format!("{i}").repeat(3000)),
            "result {i} kept whole"
        );
    }
    let size: usize = last
        .iter()
        .map(|m| serde_json::to_vec(m).unwrap().len())
        .sum();
    assert!(
        size <= 8 * 1024 + 4 * 1024,
        "{size}: at most the target plus one step"
    );
}

#[test]
fn two_stalls_stop_the_run_after_a_nudge() {
    let r = run(vec![stalled(), stalled()], Limits::default());
    assert_eq!(
        r.outcome,
        Outcome::Stopped(StopReason::Stalled { replies: 2 })
    );
    assert_eq!(r.requests.len(), 2);
    let m = messages(&r, 1);
    let last = m.last().unwrap();
    assert_eq!(
        (last["role"].as_str(), last["content"].as_str()),
        (Some("user"), Some(NUDGE))
    );
}

#[test]
fn a_nudge_can_lead_to_an_answer() {
    let r = run(vec![stalled(), answer("ok")], Limits::default());
    assert_eq!(r.outcome, Outcome::Answer("ok".into()));
    assert_eq!(r.requests.len(), 2);
}

#[test]
fn an_unauthorized_token_stops_after_one_request() {
    let r = run(vec![valet_error(401, "invalid_token")], Limits::default());
    match r.outcome {
        Outcome::Stopped(StopReason::Api(ApiError::Fatal { status, .. })) => {
            assert_eq!(status, 401)
        }
        o => panic!("{o:?}"),
    }
    assert_eq!(r.requests.len(), 1);
}

#[test]
fn a_hanging_model_hits_the_time_limit() {
    let limits = Limits {
        max_time: Duration::from_secs(2),
        ..Limits::default()
    };
    let r = run(vec![Scripted::Hang(Duration::from_secs(10))], limits);
    assert!(
        matches!(r.outcome, Outcome::Stopped(StopReason::TimeLimit { .. })),
        "{:?}",
        r.outcome
    );
    assert!(r.elapsed < Duration::from_secs(4), "{:?}", r.elapsed);
    // The hang is retried while time is left, but never past it.
    assert!((1..=3).contains(&r.requests.len()), "{}", r.requests.len());
}

#[test]
fn a_refused_shell_command_goes_back_to_the_model() {
    let r = run_with(
        vec![
            tool_call("shell", json!({"command": "rm -rf /tmp/nothing"})),
            answer("ok, not done"),
        ],
        Limits::default(),
        false,
    );
    assert_eq!(r.outcome, Outcome::Answer("ok, not done".into()));
    assert_eq!(r.requests.len(), 2);
    assert_eq!(r.confirm.asked, ["rm -rf /tmp/nothing"]);
    let m = messages(&r, 1);
    assert_eq!(m.last().unwrap()["content"], DECLINED);
}

#[test]
fn an_accepted_shell_command_runs() {
    let r = run(
        vec![
            tool_call("shell", json!({"command": "echo hello"})),
            answer("said hello"),
        ],
        Limits::default(),
    );
    assert_eq!(r.outcome, Outcome::Answer("said hello".into()));
    let m = messages(&r, 1);
    assert_eq!(
        m.last().unwrap()["content"],
        "exit status: 0\nstdout:\nhello\nstderr: (empty)"
    );
}

#[test]
fn a_file_is_written_then_edited() {
    let tmp = TempDir::new("write-edit");
    let root = Root::new(&tmp.0).unwrap();
    let model = FakeModel::start(vec![
        tool_call(
            "write_file",
            json!({"path": "notes/todo.md", "content": "# Todo\n- buy milk\n- call Ada\n"}),
        ),
        tool_call(
            "edit_file",
            json!({"path": "notes/todo.md", "old_text": "- buy milk\n", "new_text": "- buy oat milk\n"}),
        ),
        answer("done"),
    ]);
    let config = Config {
        base_url: model.base_url(),
        api_key: "valet-test-token".into(),
        model: "test/model".into(),
    };
    let limits = Limits::default();
    let budget = WriteBudget::new(limits.max_written);
    let confirm = std::cell::RefCell::new(FakeConfirm {
        answer: true,
        asked: Vec::new(),
    });
    let (mut ask_write, mut ask_edit) = (&confirm, &confirm);
    let (outcome, _) = {
        let mut agent = Agent {
            client: ModelClient::new(&Host, &config, &limits),
            tools: Registry::with_file_tools(limits.tool_output)
                .with(WriteFile::new(
                    &root,
                    &budget,
                    &mut ask_write,
                    limits.max_file,
                ))
                .with(EditFile::new(
                    &root,
                    &budget,
                    &mut ask_edit,
                    limits.max_file,
                )),
            limits: limits.clone(),
        };
        agent.run("the task", &mut |_| {})
    };
    assert_eq!(outcome, Outcome::Answer("done".into()));
    assert_eq!(
        confirm.borrow().asked,
        ["write notes/todo.md", "edit notes/todo.md"]
    );
    assert_eq!(
        fs::read_to_string(tmp.0.join("notes/todo.md")).unwrap(),
        "# Todo\n- buy oat milk\n- call Ada\n"
    );
    let requests = model.requests();
    assert_eq!(requests.len(), 3);
    let last = requests[2]["messages"].as_array().unwrap();
    assert_eq!(
        last.last().unwrap()["content"],
        "edited notes/todo.md: 29 → 33 bytes"
    );
    assert_eq!(budget.used(), 29 + 33);
}
