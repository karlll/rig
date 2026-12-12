//! `update_plan` (D29–D32): the model writes its plan and keeps it current. The tool only
//! checks the plan and answers; the plan itself stays in the history, as the arguments of
//! the model's call, which trimming never touches.

use serde_json::{Value, json};

use super::{Output, Tool};
use crate::api::ToolSchema;

/// The tool's name, which the guard on plan-only replies looks for (D31).
pub const UPDATE_PLAN: &str = "update_plan";
/// The most steps in a plan.
pub const MAX_PLAN_STEPS: usize = 20;
/// The longest text of a step, in bytes.
pub const MAX_STEP_TEXT: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    Pending,
    InProgress,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanStep {
    pub text: String,
    pub status: StepStatus,
}

/// A plan that keeps to D32: 1 to `MAX_PLAN_STEPS` steps, each with a text of at most
/// `MAX_STEP_TEXT` bytes, and exactly one in progress while any are unfinished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    steps: Vec<PlanStep>,
}

impl Plan {
    /// The plan in a call's arguments, or the first problem found (without `error: `).
    pub fn parse(arguments: &Value) -> Result<Plan, String> {
        let steps = arguments
            .get("steps")
            .and_then(Value::as_array)
            .ok_or("missing array argument `steps`")?;
        if steps.is_empty() || steps.len() > MAX_PLAN_STEPS {
            return Err(format!(
                "a plan has 1 to {MAX_PLAN_STEPS} steps, not {}",
                steps.len()
            ));
        }
        let steps = steps
            .iter()
            .enumerate()
            .map(|(i, step)| parse_step(step).map_err(|e| format!("step {}: {e}", i + 1)))
            .collect::<Result<Vec<_>, _>>()?;
        let plan = Plan { steps };
        let in_progress = plan.count(StepStatus::InProgress);
        if !plan.is_finished() && in_progress != 1 {
            return Err(format!(
                "exactly one step must be in_progress while any are unfinished, not {in_progress}"
            ));
        }
        Ok(plan)
    }

    pub fn steps(&self) -> &[PlanStep] {
        &self.steps
    }

    /// How many steps are done.
    pub fn done(&self) -> usize {
        self.count(StepStatus::Done)
    }

    /// Whether every step is done.
    pub fn is_finished(&self) -> bool {
        self.done() == self.steps.len()
    }

    fn count(&self, status: StepStatus) -> usize {
        self.steps.iter().filter(|s| s.status == status).count()
    }
}

fn parse_step(step: &Value) -> Result<PlanStep, String> {
    let text = step.get("text").and_then(Value::as_str).unwrap_or("");
    if text.trim().is_empty() || text.len() > MAX_STEP_TEXT {
        return Err(format!("`text` must be 1 to {MAX_STEP_TEXT} bytes"));
    }
    let status = match step.get("status").and_then(Value::as_str) {
        Some("pending") => StepStatus::Pending,
        Some("in_progress") => StepStatus::InProgress,
        Some("done") => StepStatus::Done,
        _ => return Err("`status` must be pending, in_progress or done".to_owned()),
    };
    Ok(PlanStep {
        text: text.to_owned(),
        status,
    })
}

/// The tool. It keeps nothing between calls.
pub struct UpdatePlan;

impl Tool for UpdatePlan {
    fn name(&self) -> &'static str {
        UPDATE_PLAN
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema::function(
            UPDATE_PLAN,
            &format!(
                "Write or update your plan for the task. Send the whole list of steps each \
                 time; it replaces the previous plan. Exactly one step is in_progress until \
                 all are done. At most {MAX_PLAN_STEPS} steps of at most {MAX_STEP_TEXT} \
                 bytes. Send it together with the next step's tool calls, not alone."
            ),
            json!({
                "type": "object",
                "properties": {
                    "steps": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "text": {"type": "string"},
                                "status": {
                                    "type": "string",
                                    "enum": ["pending", "in_progress", "done"]
                                }
                            },
                            "required": ["text", "status"]
                        }
                    }
                },
                "required": ["steps"],
            }),
        )
    }

    /// Says how far the plan is, and nothing that changes by itself (such as the steps left
    /// in the budget): that would hide a repeated call from the repetition guard.
    fn run(&mut self, arguments: &Value) -> Output {
        Output::from(match Plan::parse(arguments) {
            Ok(plan) => format!("plan updated: {} of {} done", plan.done(), plan.steps.len()),
            Err(e) => format!("error: {e}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(arguments: Value) -> String {
        UpdatePlan.run(&arguments).text
    }

    fn step(text: &str, status: &str) -> Value {
        json!({"text": text, "status": status})
    }

    /// `n` steps, the first in progress.
    fn steps(n: usize) -> Value {
        let steps: Vec<Value> = (0..n)
            .map(|i| step("s", if i == 0 { "in_progress" } else { "pending" }))
            .collect();
        json!({ "steps": steps })
    }

    #[test]
    fn a_valid_plan_says_how_far_it_is() {
        let args = json!({"steps": [
            step("a", "done"),
            step("b", "in_progress"),
            step("c", "pending"),
        ]});
        assert_eq!(run(args.clone()), "plan updated: 1 of 3 done");
        let plan = Plan::parse(&args).unwrap();
        assert_eq!(plan.done(), 1);
        assert!(!plan.is_finished());
        assert_eq!(
            plan.steps()[1],
            PlanStep {
                text: "b".into(),
                status: StepStatus::InProgress
            }
        );
    }

    #[test]
    fn a_finished_plan_needs_no_step_in_progress() {
        let args = json!({"steps": [step("a", "done"), step("b", "done")]});
        assert_eq!(run(args.clone()), "plan updated: 2 of 2 done");
        assert!(Plan::parse(&args).unwrap().is_finished());
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let args = json!({"note": 1, "steps": [{"text": "a", "status": "in_progress", "id": 7}]});
        assert_eq!(run(args), "plan updated: 0 of 1 done");
    }

    #[test]
    fn steps_must_be_an_array() {
        for args in [json!({}), json!({"steps": "a"}), json!([]), json!(null)] {
            assert_eq!(run(args), "error: missing array argument `steps`");
        }
    }

    #[test]
    fn one_to_twenty_steps() {
        assert_eq!(run(steps(0)), "error: a plan has 1 to 20 steps, not 0");
        assert_eq!(run(steps(20)), "plan updated: 0 of 20 done");
        assert_eq!(run(steps(21)), "error: a plan has 1 to 20 steps, not 21");
    }

    #[test]
    fn text_is_one_to_200_bytes() {
        let with = |text: &str| json!({"steps": [step("a", "done"), step(text, "in_progress")]});
        let bad = "error: step 2: `text` must be 1 to 200 bytes";
        assert_eq!(run(with(&"x".repeat(200))), "plan updated: 1 of 2 done");
        assert_eq!(run(with(&"x".repeat(201))), bad);
        // Two bytes each: bytes are counted, not characters.
        assert_eq!(run(with(&"é".repeat(100))), "plan updated: 1 of 2 done");
        assert_eq!(run(with(&"é".repeat(101))), bad);
        assert_eq!(run(with(" \n")), bad);
        let missing = json!({"steps": [step("a", "done"), {"status": "in_progress"}]});
        assert_eq!(run(missing), bad);
    }

    #[test]
    fn status_is_one_of_three() {
        let bad = "error: step 1: `status` must be pending, in_progress or done";
        assert_eq!(run(json!({"steps": [step("a", "active")]})), bad);
        assert_eq!(run(json!({"steps": [{"text": "a"}]})), bad);
    }

    #[test]
    fn exactly_one_step_in_progress_while_unfinished() {
        let none = json!({"steps": [step("a", "done"), step("b", "pending")]});
        assert_eq!(
            run(none),
            "error: exactly one step must be in_progress while any are unfinished, not 0"
        );
        let two = json!({"steps": [step("a", "in_progress"), step("b", "in_progress")]});
        assert_eq!(
            run(two),
            "error: exactly one step must be in_progress while any are unfinished, not 2"
        );
    }
}
