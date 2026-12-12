//! The tools the model can call (architecture.md § 2, D15): each has a schema the model
//! sees and a function the harness runs. The `Registry` dispatches a call by name and caps
//! every result at `tool_output` bytes.
//!
//! A tool never fails the run: bad arguments, an unknown tool, a missing file all come back
//! as the tool's result, a text starting `error:`.

mod confirm;
mod files;
mod paths;
mod plan;
mod shell;
mod write;

pub use confirm::{
    CANNOT_ASK, CANNOT_ASK_WRITE, Confirm, DECLINED, DECLINED_WRITE, Decision, Grants, Policy,
    Request,
};
pub use files::{ListDir, ReadFile};
pub use paths::{MAX_LINKS, Root, Target};
pub use plan::{
    MAX_PLAN_STEPS, MAX_STEP_TEXT, Plan, PlanStep, StepStatus, UPDATE_PLAN, UpdatePlan,
};
pub use shell::{SHELL_TOOL, ShellTool};
pub use write::{EditFile, WriteBudget, WriteFile, write_atomic, write_atomic_path};

use std::time::Duration;

use crate::api::{ToolCall, ToolSchema};

/// What a tool returns: its text and the full size of what that text is the start of.
///
/// `full_len` is larger than `text.len()` when the tool already left something out, such
/// as `read_file` reading only the start of a large file; the `Registry` then reports the
/// cut with the full size. `Output::from(String)` is a complete result.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub text: String,
    pub full_len: u64,
}

impl From<String> for Output {
    fn from(text: String) -> Output {
        let full_len = text.len() as u64;
        Output { text, full_len }
    }
}

/// One tool.
pub trait Tool {
    fn name(&self) -> &'static str;
    /// `{"type": "function", "function": {name, description, parameters}}`.
    fn schema(&self) -> ToolSchema;
    /// Runs the tool. `arguments` is the parsed JSON the model sent. The `Registry` caps
    /// the result, so a tool may return more than `tool_output`, but should not read
    /// unbounded input to produce it.
    fn run(&mut self, arguments: &serde_json::Value) -> Output;
    /// Time spent waiting for the user since the last call, which the run's time budget
    /// does not count (D16). Reading it resets it.
    fn take_paused(&mut self) -> Duration {
        Duration::ZERO
    }
}

/// The tools of a run, in the order they are offered to the model.
pub struct Registry<'a> {
    tools: Vec<Box<dyn Tool + 'a>>,
    tool_output: usize,
}

impl<'a> Registry<'a> {
    /// An empty registry whose results are capped at `tool_output` bytes.
    pub fn new(tool_output: usize) -> Registry<'a> {
        Registry {
            tools: Vec::new(),
            tool_output,
        }
    }

    /// `read_file` and `list_dir`.
    pub fn with_file_tools(tool_output: usize) -> Registry<'a> {
        Registry::new(tool_output)
            .with(ReadFile::new(tool_output))
            .with(ListDir)
    }

    /// Adds a tool. A later tool with the same name as an earlier one is never called.
    pub fn with(mut self, tool: impl Tool + 'a) -> Registry<'a> {
        self.tools.push(Box::new(tool));
        self
    }

    pub fn schemas(&self) -> Vec<ToolSchema> {
        self.tools.iter().map(|t| t.schema()).collect()
    }

    /// Time all tools spent waiting for the user since the last call; resets it. The agent
    /// passes it to `Budget::pause` after each tool call.
    pub fn take_paused(&mut self) -> Duration {
        self.tools.iter_mut().map(|t| t.take_paused()).sum()
    }

    /// Runs `call` and returns the observation for the model, at most `tool_output` bytes
    /// plus a truncation line.
    pub fn run(&mut self, call: &ToolCall) -> String {
        let name = call.function.name.as_str();
        let Some(tool) = self.tools.iter_mut().find(|t| t.name() == name) else {
            return format!("error: unknown tool {name}");
        };
        // Some models send "" for a call without arguments.
        let raw = call.function.arguments.trim();
        let raw = if raw.is_empty() { "{}" } else { raw };
        let arguments: serde_json::Value = match serde_json::from_str(raw) {
            Ok(v) => v,
            Err(e) => return format!("error: arguments are not valid JSON: {e}"),
        };
        cap(tool.run(&arguments), self.tool_output)
    }
}

/// Cuts `out.text` at `limit` bytes on a UTF-8 boundary. When anything is left out (by the
/// cut, or by the tool), appends `[truncated: N of M bytes shown]` on its own line.
fn cap(out: Output, limit: usize) -> String {
    let Output { mut text, full_len } = out;
    if text.len() <= limit && full_len <= text.len() as u64 {
        return text;
    }
    text.truncate(text.floor_char_boundary(limit));
    let shown = text.len();
    let full = full_len.max(shown as u64);
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("[truncated: {shown} of {full} bytes shown]"));
    text
}

/// The string argument `name`, or the error result for its absence.
fn string_arg<'v>(arguments: &'v serde_json::Value, name: &str) -> Result<&'v str, Output> {
    match arguments.get(name).and_then(|p| p.as_str()) {
        Some(p) => Ok(p),
        None => Err(Output::from(format!(
            "error: missing string argument `{name}`"
        ))),
    }
}

/// The schema of a tool whose only argument is a required string `path`.
fn path_schema(name: &str, description: &str, path_description: &str) -> ToolSchema {
    ToolSchema::function(
        name,
        description,
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": path_description}
            },
            "required": ["path"],
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::FunctionCall;
    use serde_json::json;

    fn call(name: &str, arguments: &str) -> ToolCall {
        ToolCall {
            id: "call_1".into(),
            kind: "function".into(),
            function: FunctionCall {
                name: name.into(),
                arguments: arguments.into(),
            },
        }
    }

    struct Echo(String);

    impl Tool for Echo {
        fn name(&self) -> &'static str {
            "echo"
        }
        fn schema(&self) -> ToolSchema {
            ToolSchema::function("echo", "d", json!({"type": "object"}))
        }
        fn run(&mut self, _: &serde_json::Value) -> Output {
            Output::from(self.0.clone())
        }
    }

    #[test]
    fn unknown_tool_is_an_error_result() {
        let mut r = Registry::with_file_tools(100);
        assert_eq!(r.run(&call("rm_rf", "{}")), "error: unknown tool rm_rf");
    }

    #[test]
    fn bad_json_is_an_error_result() {
        let mut r = Registry::with_file_tools(100);
        let out = r.run(&call("read_file", r#"{"path": "a"#));
        assert!(
            out.starts_with("error: arguments are not valid JSON: "),
            "{out}"
        );
    }

    #[test]
    fn empty_arguments_mean_an_empty_object() {
        let mut r = Registry::with_file_tools(100);
        assert_eq!(
            r.run(&call("list_dir", "")),
            "error: missing string argument `path`"
        );
        assert_eq!(
            r.run(&call("read_file", r#"{"path": 3}"#)),
            "error: missing string argument `path`"
        );
    }

    #[test]
    fn short_result_is_unchanged() {
        let mut r = Registry::new(5).with(Echo("hello".into()));
        assert_eq!(r.run(&call("echo", "{}")), "hello");
    }

    #[test]
    fn long_result_is_cut_on_a_char_boundary() {
        // "é" is two bytes: a cut at 4 bytes would split the third one.
        let mut r = Registry::new(5).with(Echo("ééé".into()));
        assert_eq!(
            r.run(&call("echo", "{}")),
            "éé\n[truncated: 4 of 6 bytes shown]"
        );
    }

    #[test]
    fn cut_reported_by_the_tool_uses_its_full_size() {
        let out = Output {
            text: "abc".into(),
            full_len: 1000,
        };
        assert_eq!(cap(out, 10), "abc\n[truncated: 3 of 1000 bytes shown]");
    }

    #[test]
    fn schemas_have_the_function_shape_and_require_path() {
        let r = Registry::with_file_tools(100);
        let schemas = r.schemas();
        let names: Vec<_> = schemas.iter().map(|s| s.function.name.as_str()).collect();
        assert_eq!(names, ["read_file", "list_dir"]);
        for s in &schemas {
            let v = serde_json::to_value(s).unwrap();
            let obj = v.as_object().unwrap();
            assert_eq!(obj.len(), 2, "{v}");
            assert_eq!(v["type"], "function");
            let f = v["function"].as_object().unwrap();
            let mut keys: Vec<_> = f.keys().map(String::as_str).collect();
            keys.sort();
            assert_eq!(keys, ["description", "name", "parameters"]);
            assert!(!f["description"].as_str().unwrap().is_empty());
            assert_eq!(f["parameters"]["type"], "object");
            assert_eq!(f["parameters"]["required"], json!(["path"]));
            assert_eq!(f["parameters"]["properties"]["path"]["type"], "string");
        }
    }
}
