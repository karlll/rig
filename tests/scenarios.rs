//! `Agent::run` against the fake model: every way a run can end, reached and reported
//! (plans/m0.md, T8). Each test also asserts how many requests the model got, so no
//! scenario makes more calls than its limit allows.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::{FakeModel, Scripted, answer, stalled, tool_call, tool_calls, valet_error};
use rig::agent::{Agent, Event, NOT_RUN, Outcome, SYSTEM_PROMPT, StallKind, Stats, StopReason};
use rig::api::{ApiError, FunctionCall, Message, ToolCall};
use rig::client::ModelClient;
use rig::config::{Config, Limits};
use rig::guards::NUDGE;
use rig::history::{History, TRIMMED_PREFIX};
use rig::interrupt::Interrupt;
use rig::platform::{Host, RunLimits};
use rig::tools::{
    Confirm, DECLINED, Decision, EditFile, Registry, Request, Root, ShellTool, UPDATE_PLAN,
    UpdatePlan, WriteBudget, WriteFile,
};
use serde_json::{Value, json};

/// Never raised.
static NEVER: Interrupt = Interrupt::new();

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
    /// The history as each call of the save hook saw it.
    saves: Vec<Vec<Message>>,
}

fn run_with(script: Vec<Scripted>, limits: Limits, confirm_answer: bool) -> Run {
    run_from(History::new(), script, limits, confirm_answer, false)
}

/// A run started from `start`; with `fail_saves`, every save fails.
fn run_from(
    mut start: History,
    script: Vec<Scripted>,
    limits: Limits,
    confirm_answer: bool,
    fail_saves: bool,
) -> Run {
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
    let mut saves = Vec::new();
    let started = Instant::now();
    let (outcome, stats) = {
        let mut agent = Agent {
            client: ModelClient::new(&Host, &config, &limits, &NEVER),
            tools: Registry::with_file_tools(limits.tool_output)
                .with(ShellTool::new(
                    &Host,
                    &mut confirm,
                    RunLimits::from_limits(&limits),
                    &NEVER,
                ))
                .with(UpdatePlan),
            limits: limits.clone(),
            stop: &NEVER,
        };
        agent.run(
            &mut start,
            "the task",
            &mut |e| {
                events.push(match e {
                    Event::ToolCall { step, name, .. } => format!("call {step} {name}"),
                    Event::ToolResult { step, name, .. } => format!("result {step} {name}"),
                    Event::Retry { attempt, .. } => format!("retry {attempt}"),
                    Event::Trimmed { results, .. } => format!("trimmed {results}"),
                    Event::Answer { text } => format!("answer {text}"),
                    Event::SaveFailed { error } => format!("save failed: {error}"),
                })
            },
            &mut |h| {
                saves.push(h.messages().to_vec());
                if fail_saves {
                    Err(std::io::Error::other("disk full"))
                } else {
                    Ok(())
                }
            },
        )
    };
    Run {
        outcome,
        stats,
        requests: model.requests(),
        confirm,
        events,
        elapsed: started.elapsed(),
        saves,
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
    assert_eq!(names, ["read_file", "list_dir", "shell", UPDATE_PLAN]);
    assert_eq!(
        r.events,
        [
            "call 1 list_dir",
            "result 1 list_dir",
            "call 2 read_file",
            "result 2 read_file",
            "answer It is 42."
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
        Outcome::Stopped(StopReason::Stalled {
            replies: 2,
            kind: StallKind::Empty
        })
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
            client: ModelClient::new(&Host, &config, &limits, &NEVER),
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
            stop: &NEVER,
        };
        agent.run(
            &mut History::new(),
            "the task",
            &mut |_| {},
            &mut |_| Ok(()),
        )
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

// Starting from a history, and saving (plans/m2.md, T4).

fn system(c: &str) -> Message {
    Message::System { content: c.into() }
}

fn user(c: &str) -> Message {
    Message::User { content: c.into() }
}

fn said(c: &str) -> Message {
    Message::Assistant {
        content: Some(c.into()),
        tool_calls: Vec::new(),
    }
}

fn calls(ids: &[&str]) -> Message {
    Message::Assistant {
        content: None,
        tool_calls: ids
            .iter()
            .map(|id| ToolCall {
                id: (*id).into(),
                kind: "function".into(),
                function: FunctionCall {
                    name: "list_dir".into(),
                    arguments: format!(r#"{{"path":"/nonexistent/{id}"}}"#),
                },
            })
            .collect(),
    }
}

fn result(id: &str, c: &str) -> Message {
    Message::Tool {
        tool_call_id: id.into(),
        content: c.into(),
    }
}

/// A valid conversation: a system prompt first, and every tool call answered by a tool
/// message, in order, right after the assistant message that made it.
fn assert_valid(messages: &[Message]) {
    assert!(matches!(messages.first(), Some(Message::System { .. })));
    let mut open: Vec<&str> = Vec::new();
    for m in messages {
        match m {
            Message::Tool { tool_call_id, .. } => {
                assert_eq!(open.first(), Some(&tool_call_id.as_str()), "{messages:?}");
                open.remove(0);
            }
            other => {
                assert!(open.is_empty(), "unanswered calls {open:?} in {messages:?}");
                if let Message::Assistant { tool_calls, .. } = other {
                    open = tool_calls.iter().map(|c| c.id.as_str()).collect();
                }
            }
        }
    }
    assert!(open.is_empty(), "unanswered calls {open:?} in {messages:?}");
}

fn as_messages(r: &Run, i: usize) -> Vec<Message> {
    serde_json::from_value(Value::Array(messages(r, i).clone())).unwrap()
}

#[test]
fn a_resumed_run_sends_the_old_messages_the_new_prompt_and_the_task_last() {
    let start = History::from_messages(vec![
        system("an old system prompt"),
        user("the first task"),
        said("the first answer"),
    ]);
    let r = run_from(start, vec![answer("again")], Limits::default(), true, false);
    assert_eq!(r.outcome, Outcome::Answer("again".into()));
    let sent = as_messages(&r, 0);
    assert_eq!(sent.len(), 4);
    let Message::System { content } = &sent[0] else {
        panic!("{sent:?}")
    };
    assert!(content.starts_with(SYSTEM_PROMPT), "{content}");
    assert_eq!(
        sent[1..],
        [
            user("the first task"),
            said("the first answer"),
            user("the task")
        ]
    );
}

#[test]
fn a_history_without_a_system_prompt_gets_one() {
    let start = History::from_messages(vec![user("the first task"), said("done")]);
    let r = run_from(start, vec![answer("ok")], Limits::default(), true, false);
    let sent = as_messages(&r, 0);
    assert_eq!(sent.len(), 4);
    assert!(matches!(&sent[0], Message::System { content } if content.starts_with(SYSTEM_PROMPT)));
}

#[test]
fn a_run_that_ended_in_a_stop_can_be_continued() {
    // As a repetition leaves it: the calls after the one that tripped it are NOT_RUN.
    let start = History::from_messages(vec![
        system("old"),
        user("the first task"),
        calls(&["c1", "c2"]),
        result("c1", "error: not found"),
        result("c2", NOT_RUN),
    ]);
    let r = run_from(
        start,
        vec![answer("carried on")],
        Limits::default(),
        true,
        false,
    );
    assert_eq!(r.outcome, Outcome::Answer("carried on".into()));
    assert_eq!(r.requests.len(), 1);
    let sent = as_messages(&r, 0);
    assert_valid(&sent);
    assert_eq!(
        sent[2..5],
        [
            calls(&["c1", "c2"]),
            result("c1", "error: not found"),
            result("c2", NOT_RUN)
        ]
    );
    assert_eq!(sent[5], user("the task"));
}

#[test]
fn the_history_is_saved_after_every_step_and_at_the_end() {
    let r = run(
        vec![
            tool_call("list_dir", json!({"path": "/nonexistent/a"})),
            tool_calls(&[
                ("list_dir", json!({"path": "/nonexistent/b"})),
                ("list_dir", json!({"path": "/nonexistent/c"})),
            ]),
            stalled(),
            answer("done"),
        ],
        Limits::default(),
    );
    assert_eq!(r.outcome, Outcome::Answer("done".into()));
    assert_eq!(r.stats.steps, 4);
    assert_eq!(r.saves.len(), 4 + 1);
    for saved in &r.saves {
        assert_valid(saved);
    }
    // Each step's save holds everything the next request sends.
    for i in 1..4 {
        assert_eq!(r.saves[i - 1], as_messages(&r, i));
    }
    // After the nudge step: the empty reply and the nudge.
    assert_eq!(r.saves[2].last(), Some(&user(NUDGE)));
    // The last two: the answer, the same both times.
    assert_eq!(r.saves[3].last(), Some(&said("done")));
    assert_eq!(r.saves[3], r.saves[4]);
}

#[test]
fn a_stop_is_saved_with_every_call_answered() {
    // A repetition trips on the third identical call; the call after it is NOT_RUN.
    let same = || ("list_dir", json!({"path": "/nonexistent/same"}));
    let r = run(
        vec![tool_calls(&[
            same(),
            same(),
            same(),
            ("list_dir", json!({"path": "/x"})),
        ])],
        Limits::default(),
    );
    assert!(
        matches!(r.outcome, Outcome::Stopped(StopReason::Repetition { .. })),
        "{:?}",
        r.outcome
    );
    assert_eq!(r.saves.len(), r.stats.steps as usize + 1);
    let last = r.saves.last().unwrap();
    assert_valid(last);
    assert!(matches!(last.last(), Some(Message::Tool { content, .. }) if content == NOT_RUN));
}

#[test]
fn a_run_stopped_before_any_call_is_still_saved_once() {
    let limits = Limits {
        max_steps: 0,
        ..Limits::default()
    };
    let r = run(vec![answer("never")], limits);
    assert!(r.requests.is_empty());
    assert_eq!(r.saves.len(), 1);
    assert_eq!(r.saves[0].last(), Some(&user("the task")));
}

#[test]
fn failing_saves_do_not_stop_the_run() {
    let r = run_from(
        History::new(),
        vec![
            tool_call("list_dir", json!({"path": "/nonexistent/a"})),
            answer("done anyway"),
        ],
        Limits::default(),
        true,
        true,
    );
    assert_eq!(r.outcome, Outcome::Answer("done anyway".into()));
    let failed: Vec<_> = r
        .events
        .iter()
        .filter(|e| e.starts_with("save failed"))
        .collect();
    assert_eq!(failed, ["save failed: disk full"; 3]);
}

#[test]
fn a_resumed_run_gets_its_full_step_limit() {
    // A history of 5 earlier steps; this run may take 2 more.
    let mut earlier = vec![system("old"), user("the first task")];
    for i in 0..5 {
        let id = format!("old{i}");
        earlier.push(calls(&[&id]));
        earlier.push(result(&id, "error: not found"));
    }
    earlier.push(said("the first answer"));
    let limits = Limits {
        max_steps: 2,
        ..Limits::default()
    };
    let r = run_from(
        History::from_messages(earlier),
        vec![
            tool_call("list_dir", json!({"path": "/nonexistent/new"})),
            answer("done"),
        ],
        limits,
        true,
        false,
    );
    assert_eq!(r.outcome, Outcome::Answer("done".into()));
    assert_eq!(r.stats.steps, 2);
    assert_eq!(r.requests.len(), 2);
}

// Planning (plans/m3.md).

/// An `update_plan` call with these (text, status) steps.
fn plan(steps: &[(&str, &str)]) -> Value {
    let steps: Vec<Value> = steps
        .iter()
        .map(|(text, status)| json!({"text": text, "status": status}))
        .collect();
    json!({ "steps": steps })
}

#[test]
fn a_refused_plan_goes_back_to_the_model_and_the_run_goes_on() {
    let r = run(
        vec![
            tool_call(UPDATE_PLAN, plan(&[("one", "active")])),
            tool_call(UPDATE_PLAN, plan(&[("one", "in_progress")])),
            answer("done"),
        ],
        Limits::default(),
    );
    assert_eq!(r.outcome, Outcome::Answer("done".into()));
    assert_eq!(
        messages(&r, 1).last().unwrap()["content"],
        "error: step 1: `status` must be pending, in_progress or done"
    );
    assert_eq!(
        messages(&r, 2).last().unwrap()["content"],
        "plan updated: 0 of 1 done"
    );
}

#[test]
fn trimming_leaves_the_plan_as_the_model_wrote_it() {
    let steps = plan(&[("read it all", "in_progress"), ("answer", "pending")]);
    let long = |c: &str| {
        tool_call(
            "shell",
            json!({"command": format!("printf '{c}%.0s' $(seq 1 3000)")}),
        )
    };
    let r = run(
        vec![
            tool_call(UPDATE_PLAN, steps.clone()),
            long("a"),
            long("b"),
            long("c"),
            answer("done"),
        ],
        Limits {
            history_target: 5_000,
            keep_results: 1,
            ..Limits::default()
        },
    );
    assert_eq!(r.outcome, Outcome::Answer("done".into()));
    assert!(r.stats.trimmed >= 2, "{:?}", r.stats);
    let last = messages(&r, 4);
    let sent = last
        .iter()
        .find(|m| m["tool_calls"][0]["function"]["name"] == UPDATE_PLAN)
        .expect("the plan is still in the history");
    assert_eq!(
        sent["tool_calls"][0]["function"]["arguments"],
        steps.to_string()
    );
}

/// The `n`-th of a series of plans that all differ.
fn reworded(n: usize) -> Scripted {
    tool_call(UPDATE_PLAN, plan(&[(&format!("idea {n}"), "in_progress")]))
}

#[test]
fn a_model_that_only_rewords_its_plan_is_stopped() {
    let r = run((0..10).map(reworded).collect(), Limits::default());
    let stop = StopReason::Stalled {
        replies: 5,
        kind: StallKind::PlanOnly,
    };
    assert_eq!(
        stop.to_string(),
        "stalled: 5 replies in a row that only updated the plan"
    );
    assert_eq!(r.outcome, Outcome::Stopped(stop));
    assert_eq!(r.requests.len(), 5);
    // The last plan has its result too, so a session can go on from here.
    assert_valid(r.saves.last().unwrap());
    assert_eq!(
        r.saves.last().unwrap().last(),
        Some(&Message::Tool {
            tool_call_id: match &r.saves.last().unwrap()[r.saves.last().unwrap().len() - 2] {
                Message::Assistant { tool_calls, .. } => tool_calls[0].id.clone(),
                other => panic!("{other:?}"),
            },
            content: "plan updated: 0 of 1 done".into(),
        })
    );
}

#[test]
fn four_plan_only_replies_and_an_answer_are_an_answer() {
    let mut script: Vec<_> = (0..4).map(reworded).collect();
    script.push(answer("done"));
    let r = run(script, Limits::default());
    assert_eq!(r.outcome, Outcome::Answer("done".into()));
    assert_eq!(r.requests.len(), 5);
}

#[test]
fn empty_replies_between_plans_do_not_hide_them() {
    let script = (0..10).flat_map(|n| [reworded(n), stalled()]).collect();
    let r = run(script, Limits::default());
    assert_eq!(
        r.outcome,
        Outcome::Stopped(StopReason::Stalled {
            replies: 5,
            kind: StallKind::PlanOnly
        })
    );
    assert_eq!(r.requests.len(), 9);
}

#[test]
fn the_same_plan_three_times_is_repetition() {
    let r = run((0..5).map(|_| reworded(0)).collect(), Limits::default());
    assert_eq!(
        r.outcome,
        Outcome::Stopped(StopReason::Repetition {
            tool: UPDATE_PLAN.into(),
            count: 3
        })
    );
    assert_eq!(r.requests.len(), 3);
}

/// What ends a task early in `converse`.
#[derive(Clone, Copy)]
enum Stop {
    /// Raised this long after the task started.
    After(Duration),
    /// Raised at the first question, which is then not answered.
    AtQuestion,
    Never,
}

/// Says yes, or raises the flag instead.
struct Asked<'a> {
    stop: &'a Interrupt,
    interrupt: bool,
}

impl Confirm for Asked<'_> {
    fn confirm(&mut self, _: &Request) -> Decision {
        if !self.interrupt {
            return Decision::Yes;
        }
        self.stop.raise();
        Decision::Interrupted
    }
}

/// How one task ended: its outcome, its steps, and the first line of each tool result.
type Ended = (Outcome, u32, Vec<String>);

/// Several tasks on one history, as the interactive mode runs them. Returns how
/// each task ended, the requests and the history.
fn converse(
    script: Vec<Scripted>,
    limits: &Limits,
    root: &Root,
    tasks: &[(&str, Stop)],
) -> (Vec<Ended>, Vec<Value>, History) {
    let model = FakeModel::start(script);
    let config = Config {
        base_url: model.base_url(),
        api_key: "valet-test-token".into(),
        model: "test/model".into(),
    };
    let mut history = History::new();
    let mut ended = Vec::new();
    for (task, how) in tasks {
        let stop = Interrupt::new();
        let interrupt = matches!(how, Stop::AtQuestion);
        let asked = || Asked {
            stop: &stop,
            interrupt,
        };
        let (mut ask_shell, mut ask_write) = (asked(), asked());
        let budget = WriteBudget::new(limits.max_written);
        let mut agent = Agent {
            client: ModelClient::new(&Host, &config, limits, &stop),
            tools: Registry::with_file_tools(limits.tool_output)
                .with(ShellTool::new(
                    &Host,
                    &mut ask_shell,
                    RunLimits::from_limits(limits),
                    &stop,
                ))
                .with(WriteFile::new(
                    root,
                    &budget,
                    &mut ask_write,
                    limits.max_file,
                )),
            limits: limits.clone(),
            stop: &stop,
        };
        let mut events = Vec::new();
        let started = Instant::now();
        let (outcome, stats) = std::thread::scope(|s| {
            if let Stop::After(d) = how {
                s.spawn(|| {
                    std::thread::sleep(*d);
                    stop.raise();
                });
            }
            agent.run(
                &mut history,
                task,
                &mut |e| {
                    if let Event::ToolResult { name, result, .. } = e {
                        events.push(format!("{name}: {}", result.lines().next().unwrap()));
                    }
                },
                &mut |_| Ok(()),
            )
        });
        // Far below the 10 s and 30 s that the interrupted things take.
        assert!(started.elapsed() < Duration::from_secs(5), "{task}");
        assert_valid(history.messages());
        ended.push((outcome, stats.steps, events));
    }
    (ended, model.requests(), history)
}

const INTERRUPTED: Outcome = Outcome::Stopped(StopReason::Interrupted);

#[test]
fn a_second_task_goes_on_from_the_first() {
    let tmp = TempDir::new("converse");
    let limits = Limits {
        max_steps: 2,
        ..Limits::default()
    };
    let (ended, requests, history) = converse(
        vec![
            tool_call("list_dir", json!({"path": "/nonexistent"})),
            answer("one"),
            tool_call("list_dir", json!({"path": "/nonexistent"})),
            answer("two"),
        ],
        &limits,
        &Root::new(&tmp.0).unwrap(),
        &[("first", Stop::Never), ("second", Stop::Never)],
    );
    // Two steps each: the limit counts for each task alone.
    assert_eq!(ended[0].0, Outcome::Answer("one".into()));
    assert_eq!(ended[1].0, Outcome::Answer("two".into()));
    assert_eq!((ended[0].1, ended[1].1), (2, 2));
    let sent: Vec<Message> = serde_json::from_value(requests[2]["messages"].clone()).unwrap();
    assert_eq!(sent.len(), 6);
    assert_eq!(sent[1], user("first"));
    assert_eq!(sent[4..], [said("one"), user("second")]);
    let systems = |m: &&Message| matches!(m, Message::System { .. });
    assert_eq!(history.messages().iter().filter(systems).count(), 1);
}

#[test]
fn a_task_after_a_guards_stop_is_answered() {
    let tmp = TempDir::new("converse-stop");
    let limits = Limits {
        max_steps: 1,
        ..Limits::default()
    };
    let (ended, requests, _) = converse(
        vec![
            tool_call("list_dir", json!({"path": "/nonexistent"})),
            answer("ok"),
        ],
        &limits,
        &Root::new(&tmp.0).unwrap(),
        &[("first", Stop::Never), ("second", Stop::Never)],
    );
    assert_eq!(
        ended[0].0,
        Outcome::Stopped(StopReason::StepLimit { steps: 1 })
    );
    assert_eq!(ended[1].0, Outcome::Answer("ok".into()));
    assert_eq!(requests.len(), 2);
}

#[test]
fn an_interrupted_model_call_stops_the_task_and_not_the_conversation() {
    let tmp = TempDir::new("converse-call");
    let (ended, requests, _) = converse(
        vec![Scripted::Hang(Duration::from_secs(10)), answer("ok")],
        &Limits::default(),
        &Root::new(&tmp.0).unwrap(),
        &[
            ("first", Stop::After(Duration::from_millis(300))),
            ("second", Stop::Never),
        ],
    );
    assert_eq!(ended[0].0, INTERRUPTED);
    assert_eq!(ended[1].0, Outcome::Answer("ok".into()));
    assert_eq!(requests.len(), 2);
}

#[test]
fn an_interrupted_command_leaves_the_calls_after_it_undone() {
    let tmp = TempDir::new("converse-command");
    let (ended, requests, history) = converse(
        vec![
            tool_calls(&[
                ("shell", json!({"command": "sleep 30"})),
                ("write_file", json!({"path": "a", "content": "x"})),
            ]),
            answer("ok"),
        ],
        &Limits::default(),
        &Root::new(&tmp.0).unwrap(),
        &[
            ("first", Stop::After(Duration::from_millis(500))),
            ("second", Stop::Never),
        ],
    );
    assert_eq!(ended[0].0, INTERRUPTED);
    assert_eq!(ended[0].2, ["shell: killed: the user stopped the task"]);
    assert!(!tmp.0.join("a").exists());
    assert!(matches!(&history.messages()[4], Message::Tool { content, .. } if content == NOT_RUN));
    assert_eq!(ended[1].0, Outcome::Answer("ok".into()));
    assert_eq!(requests.len(), 2);
}

#[test]
fn an_interrupt_at_a_question_does_nothing_that_was_asked_about() {
    let tmp = TempDir::new("converse-question");
    let marker = tmp.path("ran");
    let (ended, requests, _) = converse(
        vec![
            tool_calls(&[
                ("shell", json!({"command": format!("touch {marker}")})),
                ("write_file", json!({"path": "a", "content": "x"})),
            ]),
            tool_calls(&[("write_file", json!({"path": "a", "content": "x"}))]),
            answer("ok"),
        ],
        &Limits::default(),
        &Root::new(&tmp.0).unwrap(),
        &[
            ("first", Stop::AtQuestion),
            ("second", Stop::AtQuestion),
            ("third", Stop::Never),
        ],
    );
    assert_eq!(ended[0].0, INTERRUPTED);
    assert_eq!(ended[0].2, [format!("shell: {NOT_RUN}")]);
    assert_eq!(ended[1].0, INTERRUPTED);
    assert_eq!(ended[1].2, [format!("write_file: {NOT_RUN}")]);
    assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 0, "nothing ran");
    assert_eq!(ended[2].0, Outcome::Answer("ok".into()));
    assert_eq!(requests.len(), 3);
}
