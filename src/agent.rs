//! The agent loop (architecture.md § 3, D5, D9): ask the model, run the tools it asks
//! for, feed the results back, until it answers or a guard stops the run.

use std::io;
use std::time::{Duration, Instant};

use crate::api::{ApiError, Message, ToolCall};
use crate::client::ModelClient;
use crate::config::Limits;
use crate::guards::{Budget, NUDGE, PlanOnly, Repetition, Stall, StallVerdict};
use crate::history::History;
use crate::interrupt::Interrupt;
use crate::tools::Registry;

/// What the model is told about itself before the task. The working directory follows it.
pub const SYSTEM_PROMPT: &str = "You are rig, a small agent that completes a task for the \
user by calling tools. You can read files (read_file), list directories (list_dir) and run \
shell commands (shell); the user confirms each shell command and may refuse it. Tool \
results are cut when long, which the result says. Old tool results may be trimmed to \
save space; the result then says so, and you can call the tool again. Work in small steps, and do not repeat \
a call that has already given its result. For a task of about five steps or more, write a \
plan with update_plan once you know what the work involves, and keep it current in the \
same reply as the next step's tool calls. Do not plan a smaller task. When the task is done, reply with the final \
answer as plain text and no tool call.";

/// The result of a call that was not run because the run stopped before it.
pub const NOT_RUN: &str = "error: not run, the run was stopped";

/// How a run ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The model's final answer.
    Answer(String),
    Stopped(StopReason),
}

/// What a run used, for `--stats`.
#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    /// Model calls made.
    pub steps: u32,
    /// Tokens, as counted for the budget.
    pub tokens: u64,
    /// Wall-clock time, less time spent waiting for the user.
    pub elapsed: Duration,
    /// The history's serialized size at the end.
    pub history_bytes: usize,
    /// Tool results trimmed to keep the history near its target (D25).
    pub trimmed: u32,
}

/// Something worth telling the person running rig, as it happens.
#[derive(Debug, Clone, PartialEq)]
pub enum Event<'a> {
    /// The model asked for a tool call, about to run. `step` is the model call it came from.
    ToolCall {
        step: u32,
        name: &'a str,
        arguments: &'a str,
    },
    /// A tool call finished; `result` is what the model sees.
    ToolResult {
        step: u32,
        name: &'a str,
        result: &'a str,
    },
    /// The model call failed and will be tried again after `wait`: a retry (`Transient`)
    /// or a wait for a 429 (`RateLimited`). `attempt` counts the attempts of this call,
    /// the next one included (2 for the first retry). `reason` is the error's text.
    /// A wait cut short by the deadline is followed by no attempt.
    Retry {
        attempt: u32,
        wait: Duration,
        reason: &'a str,
    },
    /// Before a model call, `results` old tool results were trimmed, taking the history
    /// from `before` to `after` bytes (D25).
    Trimmed {
        results: u32,
        before: usize,
        after: usize,
    },
    /// The model's final answer, once the run is over and saved. Also in the `Outcome`.
    Answer { text: &'a str },
    /// Saving the history failed; the run goes on. `error` is the error's text.
    SaveFailed { error: &'a str },
}

/// Why a run stopped without an answer (D9).
#[derive(Debug, Clone, PartialEq)]
pub enum StopReason {
    /// `steps` model calls made, the limit.
    StepLimit { steps: u32 },
    /// `used` tokens reached `limit`.
    TokenLimit { used: u64, limit: u64 },
    /// The run took `elapsed`, not counting time waiting for the user.
    TimeLimit { elapsed: Duration },
    /// The history's serialized size `bytes` is over `limit`.
    HistoryLimit { bytes: usize, limit: usize },
    /// The same call to `tool` with the same result `count` times within the window.
    Repetition { tool: String, count: u32 },
    /// `replies` replies in a row that got the task no further, in the way `kind` says.
    Stalled { replies: u32, kind: StallKind },
    /// A model API error that retrying cannot fix.
    Api(ApiError),
    /// The user stopped the run (D41).
    Interrupted,
}

/// What the replies of a `StopReason::Stalled` had in common.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StallKind {
    /// Neither a tool call nor an answer.
    Empty,
    /// No tool call but `update_plan` (D31).
    PlanOnly,
}

impl std::fmt::Display for StopReason {
    /// One line, as rig prints it after `stopped: `.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StopReason::StepLimit { steps } => write!(f, "step limit reached ({steps} steps)"),
            StopReason::TokenLimit { used, limit } => {
                write!(f, "token limit reached ({used} of {limit} tokens)")
            }
            StopReason::TimeLimit { elapsed } => {
                write!(f, "time limit reached ({:.1} s)", elapsed.as_secs_f64())
            }
            StopReason::HistoryLimit { bytes, limit } => {
                write!(f, "history limit reached ({bytes} of {limit} bytes)")
            }
            StopReason::Repetition { tool, count } => write!(
                f,
                "repetition: the same {tool} call gave the same result {count} times"
            ),
            StopReason::Stalled { replies, kind } => {
                write!(f, "stalled: {replies} replies in a row ")?;
                f.write_str(match kind {
                    StallKind::Empty => "with neither a tool call nor an answer",
                    StallKind::PlanOnly => "that only updated the plan",
                })
            }
            StopReason::Api(e) => write!(f, "model API error: {e}"),
            StopReason::Interrupted => f.write_str("interrupted"),
        }
    }
}

/// The four parts of a run (D5): the model, its memory (given to each run), the tools, and
/// the limits the guards enforce. `stop` is what ends a run early: the same flag that the
/// client and the tools were given.
pub struct Agent<'a> {
    pub client: ModelClient<'a>,
    pub tools: Registry<'a>,
    pub limits: Limits,
    pub stop: &'a Interrupt,
}

impl Agent<'_> {
    /// Runs `task` to an answer or a stop (architecture.md § 3, plans/m0.md "The loop").
    /// Every way out is an `Outcome`; nothing here waits without a bound.
    ///
    /// `history` is empty, a loaded session (D28), or what earlier runs left (D36): its
    /// system message is replaced by the current system prompt (or one is inserted), then
    /// `task` is appended. However the run ends, it is left a valid conversation that the
    /// next run can go on from. The limits count for this run alone. `save` is called after every step, once the
    /// step's messages are all in the history (the reply and every tool result, or the
    /// answer, or the nudge), and once more before returning; a save error is reported as
    /// [`Event::SaveFailed`] and the run goes on.
    pub fn run(
        &mut self,
        history: &mut History,
        task: &str,
        on_event: &mut dyn FnMut(Event),
        save: &mut dyn FnMut(&History) -> io::Result<()>,
    ) -> (Outcome, Stats) {
        let mut save = |history: &History, on_event: &mut dyn FnMut(Event)| {
            if let Err(e) = save(history) {
                on_event(Event::SaveFailed {
                    error: &e.to_string(),
                });
            }
        };
        let started = Instant::now();
        let mut budget = Budget::new(&self.limits, started);
        let mut repetition = Repetition::new(self.limits.repeat_window, self.limits.repeat_limit);
        let mut stall = Stall::new(self.limits.stall_limit);
        let mut plan_only = PlanOnly::new(self.limits.plan_only_limit);
        let schemas = self.tools.schemas();

        history.replace_system(system_prompt());
        history.push(Message::User {
            content: task.to_owned(),
        });

        let mut trimmed = 0;
        let outcome = loop {
            // 1. Old tool results trimmed when the history is over its target (D25).
            if history.bytes() > self.limits.history_target
                && let Some(t) = history.trim(self.limits.history_target, self.limits.keep_results)
            {
                trimmed += t.results;
                on_event(Event::Trimmed {
                    results: t.results,
                    before: t.before,
                    after: t.after,
                });
            }

            // 2. The user's interrupt and the hard limits, before every model call.
            if self.stop.is_raised() {
                break Outcome::Stopped(StopReason::Interrupted);
            }
            let now = Instant::now();
            if let Err(stop) = budget.check(history, now) {
                break Outcome::Stopped(stop);
            }

            // 3. One model call, bounded by the time left.
            let deadline = now + budget.remaining(now);
            let (response, cost) =
                match self
                    .client
                    .call(history.messages(), &schemas, deadline, on_event)
                {
                    Ok(r) => r,
                    Err(e) => break Outcome::Stopped(api_stop(e, &budget)),
                };
            budget.record_call(&cost);
            let step = budget.steps();
            let choice = response
                .choices
                .into_iter()
                .next()
                .expect("ChatResponse::parse rejects a response without choices");

            // 4.–5. Remember the reply; a reply with nothing in it is a stall.
            let verdict = stall.observe(&choice);
            let (content, calls) = match choice.message {
                Message::Assistant {
                    content,
                    tool_calls,
                } => (content, tool_calls),
                // Not an assistant message: kept as an empty one, which `Stall` counted.
                _ => (None, Vec::new()),
            };
            history.push(Message::Assistant {
                content: content.clone(),
                tool_calls: calls.clone(),
            });
            let end = match verdict {
                StallVerdict::Stop(stop) => Some(Outcome::Stopped(stop)),
                StallVerdict::Nudge => {
                    history.push(Message::User {
                        content: NUDGE.to_owned(),
                    });
                    None
                }
                // 6. No tool calls (and, not being a stall, some text): the answer.
                StallVerdict::Ok if calls.is_empty() => {
                    Some(Outcome::Answer(content.unwrap_or_default()))
                }
                // 7. Each tool call in order, each result its own message. Then, with every
                // call answered, whether the replies do anything but plan (D31).
                StallVerdict::Ok => self
                    .run_calls(
                        step,
                        &calls,
                        history,
                        &mut budget,
                        &mut repetition,
                        on_event,
                    )
                    .and_then(|()| plan_only.observe(&calls))
                    .err()
                    .map(Outcome::Stopped),
            };

            // 8. The step's messages are all in: saved, then again or the end.
            save(history, on_event);
            if let Some(outcome) = end {
                break outcome;
            }
        };
        save(history, on_event);
        if let Outcome::Answer(text) = &outcome {
            on_event(Event::Answer { text });
        }

        let stats = Stats {
            steps: budget.steps(),
            tokens: budget.tokens(),
            elapsed: budget.elapsed(Instant::now()),
            history_bytes: history.bytes(),
            trimmed,
        };
        (outcome, stats)
    }

    /// Runs one reply's tool calls in order. A repetition or an interrupt stops the run, but
    /// only after every call has a result in the history, so the history stays a valid
    /// conversation: the calls after that point are answered with [`NOT_RUN`].
    fn run_calls(
        &mut self,
        step: u32,
        calls: &[ToolCall],
        history: &mut History,
        budget: &mut Budget,
        repetition: &mut Repetition,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(), StopReason> {
        let mut stop = None;
        for call in calls {
            let (name, arguments) = (
                call.function.name.as_str(),
                call.function.arguments.as_str(),
            );
            if self.stop.is_raised() {
                stop = Some(StopReason::Interrupted);
            }
            let result = if stop.is_some() {
                NOT_RUN.to_owned()
            } else {
                on_event(Event::ToolCall {
                    step,
                    name,
                    arguments,
                });
                let result = self.tools.run(call);
                budget.pause(self.tools.take_paused());
                on_event(Event::ToolResult {
                    step,
                    name,
                    result: &result,
                });
                if let Err(s) = repetition.observe(name, arguments, &result) {
                    stop = Some(s);
                }
                result
            };
            history.push(Message::Tool {
                tool_call_id: call.id.clone(),
                content: result,
            });
        }
        if self.stop.is_raised() {
            stop = Some(StopReason::Interrupted);
        }
        stop.map_or(Ok(()), Err)
    }
}

/// The system prompt with the working directory.
fn system_prompt() -> String {
    let cwd = std::env::current_dir()
        .map(|d| d.display().to_string())
        .unwrap_or_else(|e| format!("unknown ({e})"));
    format!("{SYSTEM_PROMPT}\n\nWorking directory: {cwd}")
}

/// The stop for a model call that failed. A `Transient` error after which no time is left
/// was ended by the deadline, not the network: that is the time limit.
fn api_stop(e: ApiError, budget: &Budget) -> StopReason {
    let now = Instant::now();
    match e {
        ApiError::Interrupted => StopReason::Interrupted,
        ApiError::Transient { .. } if budget.remaining(now).is_zero() => StopReason::TimeLimit {
            elapsed: budget.elapsed(now),
        },
        e => StopReason::Api(e),
    }
}
