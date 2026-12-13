//! One run against real valet (plans/m0.md, T10). Opt-in: it is `#[ignore]`d, costs a few
//! tokens, and needs valet running and `RIG_API_KEY` set:
//!
//! ```sh
//! RIG_API_KEY=… cargo test -- --ignored real_model
//! ```
//!
//! `RIG_BASE_URL` and `RIG_MODEL` are honoured as by rig itself. Without `RIG_API_KEY` the
//! test says so and passes.

use std::fs;

use rig::agent::{Agent, Outcome};
use rig::client::ModelClient;
use rig::config::{Config, Limits};
use rig::interrupt::Interrupt;
use rig::platform::{Host, RunLimits};
use rig::tools::{Confirm, Decision, Registry, Request, ShellTool};

/// The model should not need the shell; if it asks anyway, it is refused.
struct Refuse;

impl Confirm for Refuse {
    fn confirm(&mut self, _request: &Request) -> Decision {
        Decision::No
    }
}

/// Never raised.
static NEVER: Interrupt = Interrupt::new();

#[test]
#[ignore = "calls a real model through valet; run with --ignored real_model"]
fn real_model_reads_a_file_and_answers() {
    let config = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("real_model: skipped: {e}");
            return;
        }
    };
    let dir = std::env::temp_dir().join(format!("rig-real-model-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("word.txt");
    fs::write(&file, "periwinkle\n").unwrap();

    let limits = Limits {
        max_steps: 6,
        max_tokens: 30_000,
        max_time: std::time::Duration::from_secs(120),
        ..Limits::default()
    };
    let mut refuse = Refuse;
    let mut calls = Vec::new();
    let (outcome, stats) = {
        let mut agent = Agent {
            client: ModelClient::new(&Host, &config, &limits, &NEVER),
            tools: Registry::with_file_tools(limits.tool_output).with(ShellTool::new(
                &Host,
                &mut refuse,
                RunLimits::from_limits(&limits),
                &NEVER,
            )),
            limits: limits.clone(),
            stop: &NEVER,
        };
        let task = format!(
            "Read the file {} with read_file and reply with only the word it contains.",
            file.display()
        );
        agent.run(
            &mut rig::history::History::new(),
            &task,
            &mut |e| {
                if let rig::agent::Event::ToolCall { name, .. } = e {
                    calls.push(name.to_owned());
                }
            },
            &mut |_| Ok(()),
        )
    };
    let _ = fs::remove_dir_all(&dir);

    eprintln!("real_model: {outcome:?}, {stats:?}, tool calls {calls:?}");
    match outcome {
        Outcome::Answer(text) => {
            assert!(text.to_lowercase().contains("periwinkle"), "{text}")
        }
        Outcome::Stopped(stop) => panic!("stopped: {stop}"),
    }
    assert!(calls.iter().any(|c| c == "read_file"), "{calls:?}");
    assert!(stats.steps >= 2 && stats.tokens > 0, "{stats:?}");
}
