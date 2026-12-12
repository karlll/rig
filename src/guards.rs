//! The pure logic that decides when a run must stop (D9). No I/O and no clock of its own:
//! the loop passes `Instant`s in, so every guard is tested without sleeping.
//!
//! - `Budget`: the hard limits, checked before each model call.
//! - `Repetition`: the same tool call with the same result, within a sliding window.
//! - `Stall`: consecutive replies with neither a tool call nor an answer.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use crate::agent::{StallKind, StopReason};
use crate::api::{Choice, Message, ToolCall};
use crate::client::CallCost;
use crate::config::Limits;
use crate::history::History;
use crate::tools::UPDATE_PLAN;

/// What the loop tells the model after a stalled reply that does not stop the run.
pub const NUDGE: &str = "Continue, or give your final answer.";

/// Steps, tokens, wall-clock time and history size.
///
/// Steps and tokens are spent budgets: reaching the limit stops the run, since nothing is
/// left for another call. The history is a size: it may be exactly `max_history`, and
/// stops the run only when over it.
#[derive(Debug, Clone)]
pub struct Budget {
    max_steps: u32,
    max_tokens: u64,
    max_time: Duration,
    max_history: usize,
    start: Instant,
    paused: Duration,
    steps: u32,
    tokens: u64,
}

impl Budget {
    pub fn new(limits: &Limits, start: Instant) -> Budget {
        Budget {
            max_steps: limits.max_steps,
            max_tokens: limits.max_tokens,
            max_time: limits.max_time,
            max_history: limits.max_history,
            start,
            paused: Duration::ZERO,
            steps: 0,
            tokens: 0,
        }
    }

    /// One model call made, at this cost.
    pub fn record_call(&mut self, cost: &CallCost) {
        self.steps = self.steps.saturating_add(1);
        self.tokens = self.tokens.saturating_add(cost.tokens);
    }

    /// Time spent waiting for the user, which does not count against `max_time`.
    pub fn pause(&mut self, d: Duration) {
        self.paused = self.paused.saturating_add(d);
    }

    /// Before each model call: steps, tokens, time, history, in that order.
    pub fn check(&self, history: &History, now: Instant) -> Result<(), StopReason> {
        if self.steps >= self.max_steps {
            return Err(StopReason::StepLimit { steps: self.steps });
        }
        if self.tokens >= self.max_tokens {
            return Err(StopReason::TokenLimit {
                used: self.tokens,
                limit: self.max_tokens,
            });
        }
        let elapsed = self.elapsed(now);
        if elapsed >= self.max_time {
            return Err(StopReason::TimeLimit { elapsed });
        }
        if history.bytes() > self.max_history {
            return Err(StopReason::HistoryLimit {
                bytes: history.bytes(),
                limit: self.max_history,
            });
        }
        Ok(())
    }

    /// The time left before `max_time`; zero once it is used up.
    pub fn remaining(&self, now: Instant) -> Duration {
        self.max_time.saturating_sub(self.elapsed(now))
    }

    /// Wall-clock time since `start`, less the paused time.
    pub fn elapsed(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.start)
            .saturating_sub(self.paused)
    }

    pub fn steps(&self) -> u32 {
        self.steps
    }

    pub fn tokens(&self) -> u64 {
        self.tokens
    }
}

/// The same tool call (name and normalized arguments) with the same result, `limit` times
/// within the last `window` calls.
#[derive(Debug, Clone)]
pub struct Repetition {
    window: usize,
    limit: u32,
    recent: VecDeque<u64>,
}

impl Repetition {
    pub fn new(window: usize, limit: u32) -> Repetition {
        Repetition {
            window,
            limit,
            recent: VecDeque::with_capacity(window),
        }
    }

    /// After each tool call. `arguments` is the model's JSON text, normalized here.
    pub fn observe(&mut self, name: &str, arguments: &str, result: &str) -> Result<(), StopReason> {
        if self.window == 0 {
            return Ok(());
        }
        let mut h = DefaultHasher::new();
        (name, normalize(arguments).as_str(), result).hash(&mut h);
        let key = h.finish();
        if self.recent.len() == self.window {
            self.recent.pop_front();
        }
        self.recent.push_back(key);
        let count = self.recent.iter().filter(|k| **k == key).count() as u32;
        if count >= self.limit {
            return Err(StopReason::Repetition {
                tool: name.to_owned(),
                count,
            });
        }
        Ok(())
    }
}

/// JSON arguments parsed and written again, so key order and spacing do not matter
/// (serde_json's map is sorted); the raw text when it does not parse.
pub fn normalize(arguments: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(arguments) {
        Ok(v) => v.to_string(),
        Err(_) => arguments.to_owned(),
    }
}

/// What to do after a reply.
#[derive(Debug, Clone, PartialEq)]
pub enum StallVerdict {
    /// Not stalled.
    Ok,
    /// Stalled, under the limit: tell the model `NUDGE` and go on.
    Nudge,
    Stop(StopReason),
}

/// Consecutive stalled replies. A reply is stalled when it has no tool calls and either
/// its content is empty or whitespace, or it was cut off (`finish_reason: "length"`).
#[derive(Debug, Clone)]
pub struct Stall {
    limit: u32,
    count: u32,
}

impl Stall {
    pub fn new(limit: u32) -> Stall {
        Stall { limit, count: 0 }
    }

    /// After each reply.
    pub fn observe(&mut self, choice: &Choice) -> StallVerdict {
        if !is_stalled(choice) {
            self.count = 0;
            return StallVerdict::Ok;
        }
        self.count = self.count.saturating_add(1);
        if self.count >= self.limit {
            StallVerdict::Stop(StopReason::Stalled {
                replies: self.count,
                kind: StallKind::Empty,
            })
        } else {
            StallVerdict::Nudge
        }
    }
}

fn is_stalled(choice: &Choice) -> bool {
    match &choice.message {
        Message::Assistant { tool_calls, .. } if !tool_calls.is_empty() => false,
        Message::Assistant { content, .. } => {
            choice.finish_reason.as_deref() == Some("length")
                || content.as_deref().is_none_or(|c| c.trim().is_empty())
        }
        // Any other role from the model is no answer either.
        _ => true,
    }
}

/// Counts replies in a row whose tool calls are all `update_plan` (D31). A model that keeps
/// rewording its plan never makes the same call twice, so `Repetition` does not see it.
#[derive(Debug, Clone)]
pub struct PlanOnly {
    limit: u32,
    count: u32,
}

impl PlanOnly {
    pub fn new(limit: u32) -> PlanOnly {
        PlanOnly { limit, count: 0 }
    }

    /// Looks at one reply's tool calls, refused plans included; the `limit`-th reply in a
    /// row is a stop. Only a call to another tool starts the count again: a reply without
    /// calls is not passed here, so empty replies between plans do not hide them.
    pub fn observe(&mut self, calls: &[ToolCall]) -> Result<(), StopReason> {
        if calls.iter().any(|c| c.function.name != UPDATE_PLAN) {
            self.count = 0;
            return Ok(());
        }
        self.count = self.count.saturating_add(1);
        if self.count >= self.limit {
            return Err(StopReason::Stalled {
                replies: self.count,
                kind: StallKind::PlanOnly,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{FunctionCall, ToolCall};

    fn limits() -> Limits {
        Limits {
            max_steps: 3,
            max_tokens: 1_000,
            max_time: Duration::from_secs(10),
            max_history: 100,
            ..Limits::default()
        }
    }

    fn cost(tokens: u64) -> CallCost {
        CallCost {
            tokens,
            request_bytes: 0,
            response_bytes: 0,
        }
    }

    /// A history of exactly `bytes` serialized bytes (`{"role":"user","content":""}` is 28).
    fn history(bytes: usize) -> History {
        let mut h = History::new();
        h.push(Message::User {
            content: "x".repeat(bytes - 28),
        });
        assert_eq!(h.bytes(), bytes);
        h
    }

    // --- Budget ---

    #[test]
    fn steps_below_the_limit_pass_at_the_limit_stop() {
        let t0 = Instant::now();
        let mut b = Budget::new(&limits(), t0);
        let h = History::new();
        for _ in 0..2 {
            b.record_call(&cost(1));
            assert_eq!(b.check(&h, t0), Ok(()));
        }
        b.record_call(&cost(1));
        assert_eq!(b.check(&h, t0), Err(StopReason::StepLimit { steps: 3 }));
        b.record_call(&cost(1));
        assert_eq!(b.check(&h, t0), Err(StopReason::StepLimit { steps: 4 }));
    }

    #[test]
    fn tokens_below_the_limit_pass_at_and_above_stop() {
        let t0 = Instant::now();
        let h = History::new();
        let at = |tokens| {
            let mut b = Budget::new(&limits(), t0);
            b.record_call(&cost(tokens));
            b.check(&h, t0)
        };
        assert_eq!(at(999), Ok(()));
        assert_eq!(
            at(1_000),
            Err(StopReason::TokenLimit {
                used: 1_000,
                limit: 1_000
            })
        );
        assert_eq!(
            at(1_001),
            Err(StopReason::TokenLimit {
                used: 1_001,
                limit: 1_000
            })
        );
    }

    #[test]
    fn time_below_the_limit_passes_at_and_above_stops() {
        let t0 = Instant::now();
        let b = Budget::new(&limits(), t0);
        let h = History::new();
        let s = Duration::from_secs;
        assert_eq!(b.check(&h, t0 + Duration::from_millis(9_999)), Ok(()));
        assert_eq!(
            b.check(&h, t0 + s(10)),
            Err(StopReason::TimeLimit { elapsed: s(10) })
        );
        assert_eq!(
            b.check(&h, t0 + s(11)),
            Err(StopReason::TimeLimit { elapsed: s(11) })
        );
    }

    #[test]
    fn paused_time_is_not_counted() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let mut b = Budget::new(&limits(), t0);
        b.pause(s(5));
        let h = History::new();
        assert_eq!(b.check(&h, t0 + s(14)), Ok(()));
        assert_eq!(b.remaining(t0 + s(14)), s(1));
        assert_eq!(
            b.check(&h, t0 + s(15)),
            Err(StopReason::TimeLimit { elapsed: s(10) })
        );
    }

    #[test]
    fn remaining_counts_down_to_zero() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let b = Budget::new(&limits(), t0);
        assert_eq!(b.remaining(t0), s(10));
        assert_eq!(b.remaining(t0 + s(4)), s(6));
        assert_eq!(b.remaining(t0 + s(10)), Duration::ZERO);
        assert_eq!(b.remaining(t0 + s(60)), Duration::ZERO);
    }

    #[test]
    fn history_below_and_at_the_limit_passes_above_stops() {
        let t0 = Instant::now();
        let b = Budget::new(&limits(), t0);
        assert_eq!(b.check(&history(99), t0), Ok(()));
        assert_eq!(b.check(&history(100), t0), Ok(()));
        assert_eq!(
            b.check(&history(101), t0),
            Err(StopReason::HistoryLimit {
                bytes: 101,
                limit: 100
            })
        );
    }

    #[test]
    fn limits_are_checked_in_order_steps_tokens_time_history() {
        let t0 = Instant::now();
        let late = t0 + Duration::from_secs(60);
        let big = history(200);
        let mut b = Budget::new(&limits(), t0);
        assert!(matches!(
            b.check(&big, late),
            Err(StopReason::TimeLimit { .. })
        ));
        b.record_call(&cost(5_000));
        assert!(matches!(
            b.check(&big, late),
            Err(StopReason::TokenLimit { .. })
        ));
        b.record_call(&cost(0));
        b.record_call(&cost(0));
        assert!(matches!(
            b.check(&big, late),
            Err(StopReason::StepLimit { .. })
        ));
        assert_eq!((b.steps(), b.tokens()), (3, 5_000));
    }

    // --- Repetition ---

    #[test]
    fn the_same_call_and_result_three_times_stops() {
        let mut r = Repetition::new(8, 3);
        assert_eq!(r.observe("list_dir", r#"{"path":"."}"#, "a\nb"), Ok(()));
        assert_eq!(r.observe("read_file", r#"{"path":"a"}"#, "x"), Ok(()));
        assert_eq!(r.observe("list_dir", r#"{"path":"."}"#, "a\nb"), Ok(()));
        assert_eq!(
            r.observe("list_dir", r#"{"path":"."}"#, "a\nb"),
            Err(StopReason::Repetition {
                tool: "list_dir".into(),
                count: 3
            })
        );
    }

    #[test]
    fn the_same_call_with_different_results_does_not_stop() {
        let mut r = Repetition::new(8, 3);
        for i in 0..8 {
            assert_eq!(
                r.observe("shell", r#"{"command":"date"}"#, &i.to_string()),
                Ok(())
            );
        }
    }

    #[test]
    fn argument_key_order_and_spacing_do_not_matter() {
        let mut r = Repetition::new(8, 3);
        assert_eq!(r.observe("f", r#"{"a":1,"b":2}"#, "r"), Ok(()));
        assert_eq!(r.observe("f", r#"{"b":2,"a":1}"#, "r"), Ok(()));
        assert!(matches!(
            r.observe("f", r#"{ "a" : 1 , "b" : 2 }"#, "r"),
            Err(StopReason::Repetition { count: 3, .. })
        ));
    }

    #[test]
    fn unparseable_arguments_are_compared_as_text() {
        assert_eq!(normalize("{not json"), "{not json");
        let mut r = Repetition::new(8, 3);
        assert_eq!(r.observe("f", "{not json", "error: bad"), Ok(()));
        assert_eq!(r.observe("f", "{not  json", "error: bad"), Ok(()));
        assert_eq!(r.observe("f", "{not json", "error: bad"), Ok(()));
        assert!(r.observe("f", "{not json", "error: bad").is_err());
    }

    #[test]
    fn the_tool_name_is_part_of_the_key() {
        let mut r = Repetition::new(8, 3);
        for name in ["a", "b", "a", "b"] {
            assert_eq!(r.observe(name, "{}", "r"), Ok(()));
        }
    }

    #[test]
    fn a_repeat_that_falls_out_of_the_window_is_forgotten() {
        let mut r = Repetition::new(8, 3);
        let same = |r: &mut Repetition| r.observe("list_dir", "{}", "a");
        assert_eq!(same(&mut r), Ok(()));
        assert_eq!(same(&mut r), Ok(()));
        // Six other calls fill the window of 8: [S, S, o0..o5].
        for i in 0..6 {
            assert_eq!(
                r.observe("read_file", &format!("{{\"n\":{i}}}"), "x"),
                Ok(())
            );
        }
        // The third repeat pushes the first out: [S, o0..o5, S], 2 within the window.
        assert_eq!(same(&mut r), Ok(()), "the first repeat is forgotten");
        // And the fourth pushes the second out: [o0..o5, S, S].
        assert_eq!(same(&mut r), Ok(()), "the second repeat is forgotten");
        // The fifth pushes out o0: three within the window.
        assert_eq!(
            same(&mut r),
            Err(StopReason::Repetition {
                tool: "list_dir".into(),
                count: 3
            }),
            "[o1..o5, S, S, S]"
        );
    }

    // --- Stall ---

    fn reply(content: Option<&str>, finish: &str, tool_calls: bool) -> Choice {
        let tool_calls = if tool_calls {
            vec![ToolCall {
                id: "c1".into(),
                kind: "function".into(),
                function: FunctionCall {
                    name: "list_dir".into(),
                    arguments: "{}".into(),
                },
            }]
        } else {
            vec![]
        };
        Choice {
            message: Message::Assistant {
                content: content.map(str::to_owned),
                tool_calls,
            },
            finish_reason: Some(finish.to_owned()),
        }
    }

    #[test]
    fn empty_content_nudges_then_stops() {
        let mut s = Stall::new(2);
        assert_eq!(
            s.observe(&reply(Some(""), "stop", false)),
            StallVerdict::Nudge
        );
        assert_eq!(
            s.observe(&reply(Some(" \n\t"), "stop", false)),
            StallVerdict::Stop(StopReason::Stalled {
                replies: 2,
                kind: StallKind::Empty
            })
        );
    }

    #[test]
    fn no_content_at_all_is_a_stall() {
        let mut s = Stall::new(2);
        assert_eq!(s.observe(&reply(None, "stop", false)), StallVerdict::Nudge);
    }

    #[test]
    fn a_tool_call_in_between_resets_the_count() {
        let mut s = Stall::new(2);
        assert_eq!(
            s.observe(&reply(Some(""), "stop", false)),
            StallVerdict::Nudge
        );
        assert_eq!(
            s.observe(&reply(None, "tool_calls", true)),
            StallVerdict::Ok
        );
        assert_eq!(
            s.observe(&reply(Some(""), "stop", false)),
            StallVerdict::Nudge
        );
    }

    #[test]
    fn a_reply_cut_off_without_tool_calls_is_a_stall() {
        let mut s = Stall::new(2);
        assert_eq!(
            s.observe(&reply(Some("The answer is"), "length", false)),
            StallVerdict::Nudge
        );
        // Cut off, but with a tool call: the call still runs.
        assert_eq!(s.observe(&reply(None, "length", true)), StallVerdict::Ok);
    }

    #[test]
    fn an_answer_is_not_a_stall() {
        let mut s = Stall::new(1);
        assert_eq!(
            s.observe(&reply(Some("42"), "stop", false)),
            StallVerdict::Ok
        );
        assert_eq!(
            s.observe(&reply(Some(""), "stop", false)),
            StallVerdict::Stop(StopReason::Stalled {
                replies: 1,
                kind: StallKind::Empty
            })
        );
    }

    // PlanOnly

    fn calls(names: &[&str]) -> Vec<ToolCall> {
        names
            .iter()
            .map(|name| ToolCall {
                id: "c".into(),
                kind: "function".into(),
                function: FunctionCall {
                    name: (*name).into(),
                    arguments: "{}".into(),
                },
            })
            .collect()
    }

    #[test]
    fn plan_only_replies_stop_at_the_limit() {
        let mut p = PlanOnly::new(3);
        assert_eq!(p.observe(&calls(&[UPDATE_PLAN])), Ok(()));
        assert_eq!(p.observe(&calls(&[UPDATE_PLAN, UPDATE_PLAN])), Ok(()));
        assert_eq!(
            p.observe(&calls(&[UPDATE_PLAN])),
            Err(StopReason::Stalled {
                replies: 3,
                kind: StallKind::PlanOnly
            })
        );
    }

    #[test]
    fn another_tool_in_the_reply_resets_the_plan_count() {
        let mut p = PlanOnly::new(2);
        for _ in 0..5 {
            assert_eq!(p.observe(&calls(&[UPDATE_PLAN])), Ok(()));
            assert_eq!(p.observe(&calls(&[UPDATE_PLAN, "read_file"])), Ok(()));
        }
    }
}
