//! Every line rig prints: the events of a run, how it ended, and the questions before a
//! command or a file change. Text from the model or the server never reaches the terminal
//! with its control characters, except the answer (D45).

use std::io::{self, Write};
use std::time::Duration;

use rig::agent::{Event, NOT_RUN, Stats, StopReason};
use rig::tools::{CANNOT_ASK, DECLINED, Grants, Plan, PlanStep, Request, SHELL_TOOL, StepStatus};

/// How much of a tool call's arguments goes on its stderr line.
const SHOWN_ARGUMENTS: usize = 200;

/// `rig: session foo: 23 messages, 41 230 bytes, last updated 2026-12-10 14:02 UTC`.
pub fn session_line(name: &str, messages: usize, bytes: usize, updated: u64) -> String {
    let what = if messages == 1 { "message" } else { "messages" };
    format!(
        "rig: session {name}: {messages} {what}, {} bytes, last updated {}",
        group(bytes as u64),
        utc_minute(updated)
    )
}

/// `rig: could not save session foo: <error>; the run goes on unsaved`.
pub fn save_failed_line(name: &str, error: &str) -> String {
    format!("rig: could not save session {name}: {error}; the run goes on unsaved")
}

/// Unix seconds as `2026-12-10 14:02 UTC` (the proleptic Gregorian calendar; no time zone
/// data, so UTC on both targets).
fn utc_minute(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    // Howard Hinnant's days_from_civil, inverted.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rest / 3_600,
        rest % 3_600 / 60
    )
}

pub fn unreachable_hint(base_url: &str) -> String {
    format!(
        "rig: is valet running at {base_url} (RIG_BASE_URL)? In waos, also check that the \
         browser has not blocked the page's Loopback network permission."
    )
}

/// The conversation has reached the history limit (D44).
pub fn full_line(session: bool) -> String {
    let with = if session {
        ", with another --session name"
    } else {
        ""
    };
    format!("rig: this conversation is full; start rig again for a new one{with}")
}

/// A task over the cap, which was dropped.
pub fn too_long_line(max: usize) -> String {
    format!(
        "rig: a task can be at most {} bytes; nothing was run. Put long text in a file and \
         name it.",
        group(max as u64)
    )
}

/// The answer on stdout, ending in a line break.
fn print_answer(text: &str) {
    let mut out = io::stdout().lock();
    // A closed stdout (`rig … | head -0`) is not worth a panic.
    let _ = out.write_all(text.as_bytes());
    if !text.ends_with('\n') {
        let _ = out.write_all(b"\n");
    }
    let _ = out.flush();
}

/// Prints an event: the answer on stdout, everything else as one stderr line. With
/// `clean_answer`, control characters in the answer are shown as `?` (D45).
pub fn print_event(event: Event, clean_answer: bool) {
    match event {
        Event::ToolCall {
            step,
            name,
            arguments,
        } => eprintln!("{}", tool_call_line(step, name, arguments)),
        Event::ToolResult {
            step,
            name: SHELL_TOOL,
            result,
        } => {
            if let Some(line) = shell_line(step, result) {
                eprintln!("{line}");
            }
        }
        Event::ToolResult { .. } => {}
        Event::Retry {
            attempt,
            wait,
            reason,
        } => eprintln!(
            "rig: model call failed ({}); trying again in {} (attempt {attempt})",
            clean_line(reason),
            seconds(wait)
        ),
        Event::Trimmed {
            results,
            before,
            after,
        } => eprintln!("{}", trimmed_line(results, before, after)),
        Event::Answer { text } if clean_answer => print_answer(&clean(text)),
        Event::Answer { text } => print_answer(text),
        // `Runner::run` reports it with the session's name, once.
        Event::SaveFailed { error } => eprintln!("rig: could not save the session: {error}"),
    }
}

/// A tool call as one line. The name comes from the model as well: it may be no tool of ours.
fn tool_call_line(step: u32, name: &str, arguments: &str) -> String {
    format!(
        "rig: [{step}] {}: {}",
        clean_line(name),
        show_arguments(arguments)
    )
}

/// Why the run stopped. The reason can hold the model's tool name or the server's error text.
pub fn stopped_line(stop: &StopReason) -> String {
    format!("rig: stopped: {}", clean_line(&stop.to_string()))
}

/// How a shell command ended: the first line of its result, and the size of all of it. The
/// output itself is only for the model. `None` when the command was not allowed to run,
/// which the user already knows.
fn shell_line(step: u32, result: &str) -> Option<String> {
    if [DECLINED, CANNOT_ASK, NOT_RUN].contains(&result) {
        return None;
    }
    let ended = clean(result.lines().next().unwrap_or_default());
    Some(format!(
        "rig: [{step}] {SHELL_TOOL}: {ended} ({} bytes to the model)",
        result.len()
    ))
}

/// The plan in an `update_plan` call's arguments, `None` if the tool will refuse it.
pub fn parse_plan(arguments: &str) -> Option<Plan> {
    Plan::parse(&serde_json::from_str(arguments).ok()?).ok()
}

/// A plan update as a checklist (D34).
pub fn plan_lines(step: u32, plan: &Plan) -> String {
    let mut text = format!("rig: [{step}] plan: {}", progress(plan));
    for s in plan.steps() {
        text.push_str(&plan_step_line(s));
    }
    text
}

/// The steps a run left open (D33); `None` for a finished plan.
pub fn plan_left(plan: &Plan) -> Option<String> {
    if plan.is_finished() {
        return None;
    }
    let mut text = format!("rig: plan: {}, left:", progress(plan));
    for s in plan.steps() {
        if s.status != StepStatus::Done {
            text.push_str(&plan_step_line(s));
        }
    }
    Some(text)
}

fn progress(plan: &Plan) -> String {
    format!("{} of {} done", plan.done(), plan.steps().len())
}

/// A line break, then the step on one line, whatever its text holds.
fn plan_step_line(step: &PlanStep) -> String {
    let mark = match step.status {
        StepStatus::Pending => ' ',
        StepStatus::InProgress => '>',
        StepStatus::Done => 'x',
    };
    let text = clean(&step.text.replace(['\n', '\r', '\t'], " "));
    format!("\nrig:   [{mark}] {}", text.trim())
}

/// A tool call's arguments on one line: a string `path` argument alone (the file tools),
/// else the value alone when there is one string argument (`ls -la`), else the JSON; without
/// control characters, cut at `SHOWN_ARGUMENTS` bytes.
fn show_arguments(arguments: &str) -> String {
    let single = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(arguments)
        .ok()
        .and_then(|mut m| match m.remove("path") {
            Some(serde_json::Value::String(path)) => Some(path),
            Some(_) => None,
            None if m.len() == 1 => m.into_iter().next()?.1.as_str().map(str::to_owned),
            None => None,
        });
    let mut text = clean_line(single.as_deref().unwrap_or(arguments.trim()));
    if text.len() > SHOWN_ARGUMENTS {
        text.truncate(text.floor_char_boundary(SHOWN_ARGUMENTS));
        text.push('…');
    }
    text
}

/// `4 s`, or `0.3 s` for a wait cut short.
fn seconds(d: Duration) -> String {
    if d.subsec_millis() == 0 {
        format!("{} s", d.as_secs())
    } else {
        format!("{:.1} s", d.as_secs_f64())
    }
}

pub fn stats_line(stats: &Stats, peak: Option<u64>) -> String {
    let peak = peak.map_or_else(
        || "unknown".to_owned(),
        |b| format!("{:.1} MiB", b as f64 / (1024.0 * 1024.0)),
    );
    format!(
        "stats: {} steps, {} tokens, {:.1} s, {} history bytes, {} trimmed, peak memory {peak}",
        stats.steps,
        stats.tokens,
        stats.elapsed.as_secs_f64(),
        stats.history_bytes,
        stats.trimmed,
    )
}

/// `rig: trimmed 3 old tool results (268 114 → 251 002 history bytes)`.
fn trimmed_line(results: u32, before: usize, after: usize) -> String {
    let what = if results == 1 { "result" } else { "results" };
    format!("rig: trimmed {results} old tool {what} ({before} → {after} history bytes)")
}

/// The notice when stdin is not a terminal: what is refused without asking.
pub fn not_a_terminal(grants: Grants) -> String {
    let refused = match (grants.shell, grants.write) {
        (false, false) => "shell commands and file changes are",
        (false, true) => "shell commands are",
        (true, false) => "file changes are",
        (true, true) => "nothing is",
    };
    format!("rig: stdin is not a terminal, so {refused} refused without asking (see --yes)")
}

/// Lines of the new content shown before a write.
const WRITE_PREVIEW: usize = 10;

/// Lines of each side shown before an edit.
const EDIT_PREVIEW: usize = 20;

/// Characters of a preview line shown; the rest is cut and marked with `…`.
const PREVIEW_LINE: usize = 200;

/// The question for `request`, as printed on stderr, ending in `[y/N] ` with no newline.
/// Every text from the model in it is passed through `clean`.
pub fn render(request: &Request) -> String {
    match *request {
        Request::Command { command } => format!("rig: run `{}`? [y/N] ", clean(command)),
        Request::Write {
            path,
            replaces,
            content,
        } => {
            let new = group(content.len() as u64);
            let size = match replaces {
                None => format!("new file, {new} bytes"),
                Some(old) => format!("replaces {} bytes with {new} bytes", group(old)),
            };
            let mut text = format!("rig: write {} ({size}):\n", clean(path));
            preview(&mut text, "  | ", content, WRITE_PREVIEW);
            text.push_str("rig: write it? [y/N] ");
            text
        }
        Request::Edit {
            path,
            old_text,
            new_text,
        } => {
            let mut text = format!("rig: edit {}:\n", clean(path));
            preview(&mut text, "  - ", old_text, EDIT_PREVIEW);
            preview(&mut text, "  + ", new_text, EDIT_PREVIEW);
            text.push_str("rig: apply it? [y/N] ");
            text
        }
    }
}

/// Appends the first `max` lines of `content`, each after `prefix` and cut at
/// `PREVIEW_LINE` characters, then `… N more lines` if any are left out.
fn preview(text: &mut String, prefix: &str, content: &str, max: usize) {
    let mut lines = content.lines();
    for line in lines.by_ref().take(max) {
        text.push_str(prefix);
        let mut chars = line.chars();
        text.push_str(&clean(
            &chars.by_ref().take(PREVIEW_LINE).collect::<String>(),
        ));
        if chars.next().is_some() {
            text.push('…');
        }
        text.push('\n');
    }
    let more = lines.count();
    if more > 0 {
        let s = if more == 1 { "" } else { "s" };
        text.push_str(&format!("{prefix}… {more} more line{s}\n"));
    }
}

/// `s` with every control character other than tab and newline replaced by `?`, so model
/// text cannot move the cursor, clear the screen or rewrite a line on the terminal.
fn clean(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_control() && c != '\t' && c != '\n' {
                '?'
            } else {
                c
            }
        })
        .collect()
}

/// `clean`, and on one line: line breaks become spaces, so the text cannot pass for a line
/// of rig's own.
fn clean_line(s: &str) -> String {
    clean(&s.replace(['\n', '\r'], " "))
}

/// `n` with its digits grouped in threes by spaces: `1 234 567`.
fn group(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(d);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rig::api::ApiError;

    #[test]
    fn the_notice_names_only_what_is_still_refused() {
        let g = |write, shell| Grants { write, shell };
        assert_eq!(
            not_a_terminal(g(false, false)),
            "rig: stdin is not a terminal, so shell commands and file changes are refused \
             without asking (see --yes)"
        );
        assert!(not_a_terminal(g(true, false)).contains("so shell commands are refused"));
        assert!(not_a_terminal(g(false, true)).contains("so file changes are refused"));
    }

    #[test]
    fn arguments_on_one_line() {
        assert_eq!(show_arguments(r#"{"command":"ls -la"}"#), "ls -la");
        assert_eq!(show_arguments(r#"{"path":"a\nb"}"#), "a b");
        assert_eq!(
            show_arguments(r#"{"path":"notes.md","content":"long text"}"#),
            "notes.md"
        );
        assert_eq!(show_arguments(r#"{"a":1,"b":"x"}"#), r#"{"a":1,"b":"x"}"#);
        assert_eq!(show_arguments("not json"), "not json");
        let long = format!(r#"{{"command":"{}"}}"#, "é".repeat(300));
        let shown = show_arguments(&long);
        assert!(
            shown.len() <= SHOWN_ARGUMENTS + '…'.len_utf8(),
            "{}",
            shown.len()
        );
        assert!(shown.ends_with('…'));
    }

    #[test]
    fn wait_and_stats_formatting() {
        assert_eq!(seconds(Duration::from_secs(4)), "4 s");
        assert_eq!(seconds(Duration::from_millis(300)), "0.3 s");
        let stats = Stats {
            steps: 3,
            tokens: 300,
            elapsed: Duration::from_millis(1500),
            history_bytes: 2048,
            trimmed: 4,
        };
        assert_eq!(
            stats_line(&stats, Some(3 * 1024 * 1024)),
            "stats: 3 steps, 300 tokens, 1.5 s, 2048 history bytes, 4 trimmed, peak memory 3.0 MiB"
        );
        assert_eq!(
            trimmed_line(1, 300_000, 250_000),
            "rig: trimmed 1 old tool result (300000 → 250000 history bytes)"
        );
        assert_eq!(
            trimmed_line(3, 300_000, 250_000),
            "rig: trimmed 3 old tool results (300000 → 250000 history bytes)"
        );
        assert!(stats_line(&stats, None).ends_with("peak memory unknown"));
    }

    /// `n` numbered lines, `line 1` to `line n`, each ending in a newline.
    fn numbered(n: usize) -> String {
        (1..=n).map(|i| format!("line {i}\n")).collect()
    }

    #[test]
    fn render_a_command() {
        assert_eq!(
            render(&Request::Command { command: "ls -la" }),
            "rig: run `ls -la`? [y/N] "
        );
    }

    #[test]
    fn render_a_new_file() {
        let content = "# Todo\n- first item\n";
        assert_eq!(
            render(&Request::Write {
                path: "notes/todo.md",
                replaces: None,
                content,
            }),
            "rig: write notes/todo.md (new file, 20 bytes):\n  | # Todo\n  | - first item\nrig: write it? [y/N] "
        );
    }

    #[test]
    fn render_a_replacement_cut_at_ten_lines() {
        let content = numbered(48);
        let text = render(&Request::Write {
            path: "src/lib.rs",
            replaces: Some(2048),
            content: &content,
        });
        let mut want = format!(
            "rig: write src/lib.rs (replaces 2 048 bytes with {} bytes):\n",
            content.len()
        );
        for i in 1..=10 {
            want.push_str(&format!("  | line {i}\n"));
        }
        want.push_str("  | … 38 more lines\nrig: write it? [y/N] ");
        assert_eq!(text, want);
    }

    #[test]
    fn render_an_edit() {
        assert_eq!(
            render(&Request::Edit {
                path: "src/main.rs",
                old_text: "let x = 1;",
                new_text: "let x = 2;\nlet y = 3;",
            }),
            "rig: edit src/main.rs:\n  - let x = 1;\n  + let x = 2;\n  + let y = 3;\nrig: apply it? [y/N] "
        );
    }

    #[test]
    fn render_an_edit_cut_at_twenty_lines_each() {
        let old = numbered(21);
        let new = numbered(20);
        let text = render(&Request::Edit {
            path: "a",
            old_text: &old,
            new_text: &new,
        });
        assert!(
            text.contains("  - line 20\n  - … 1 more line\n  + line 1\n"),
            "{text}"
        );
        assert!(!text.contains("line 21"), "{text}");
        assert!(
            text.ends_with("  + line 20\nrig: apply it? [y/N] "),
            "{text}"
        );
    }

    #[test]
    fn render_cuts_a_long_line_at_200_characters() {
        let long = "é".repeat(250);
        let text = render(&Request::Write {
            path: "a",
            replaces: None,
            content: &long,
        });
        let line = text.lines().nth(1).unwrap();
        assert_eq!(line, format!("  | {}…", "é".repeat(200)));
        let exact = "x".repeat(200);
        let text = render(&Request::Write {
            path: "a",
            replaces: None,
            content: &exact,
        });
        assert_eq!(text.lines().nth(1).unwrap(), format!("  | {exact}"));
    }

    #[test]
    fn render_replaces_control_characters() {
        assert_eq!(
            render(&Request::Command {
                command: "echo \x1b[2J\tdone\nls\r"
            }),
            "rig: run `echo ?[2J\tdone\nls?`? [y/N] "
        );
        let text = render(&Request::Write {
            path: "a\x1b[2J",
            replaces: None,
            content: "x\x1b[2J\ty\x07\n",
        });
        assert!(text.starts_with("rig: write a?[2J (new file"), "{text}");
        assert!(text.contains("\n  | x?[2J\ty?\n"), "{text}");
        let text = render(&Request::Edit {
            path: "a",
            old_text: "\x1b[1A",
            new_text: "\u{9b}2J",
        });
        assert!(text.contains("  - ?[1A\n  + ?2J\n"), "{text}");
    }

    #[test]
    fn session_lines() {
        assert_eq!(
            session_line("foo", 23, 41_230, 1_765_375_320),
            "rig: session foo: 23 messages, 41 230 bytes, last updated 2025-12-10 14:02 UTC"
        );
        assert!(session_line("foo", 1, 10, 0).contains(": 1 message, 10 bytes,"));
        assert_eq!(
            save_failed_line("foo", "disk full"),
            "rig: could not save session foo: disk full; the run goes on unsaved"
        );
    }

    #[test]
    fn what_the_prompt_says_about_a_limit() {
        assert_eq!(
            full_line(false),
            "rig: this conversation is full; start rig again for a new one"
        );
        assert_eq!(
            full_line(true),
            "rig: this conversation is full; start rig again for a new one, with another \
             --session name"
        );
        assert!(too_long_line(64 * 1024).contains("at most 65 536 bytes;"));
    }

    #[test]
    fn utc_minutes() {
        assert_eq!(utc_minute(0), "1970-01-01 00:00 UTC");
        assert_eq!(utc_minute(951_782_400), "2000-02-29 00:00 UTC");
        assert_eq!(utc_minute(1_798_761_599), "2026-12-31 23:59 UTC");
        assert_eq!(utc_minute(1_798_761_600), "2027-01-01 00:00 UTC");
    }

    #[test]
    fn group_digits_in_threes() {
        assert_eq!(group(0), "0");
        assert_eq!(group(999), "999");
        assert_eq!(group(1234), "1 234");
        assert_eq!(group(4_194_304), "4 194 304");
    }

    fn plan(steps: &[(&str, &str)]) -> Plan {
        let steps: Vec<_> = steps
            .iter()
            .map(|(text, status)| serde_json::json!({"text": text, "status": status}))
            .collect();
        parse_plan(&serde_json::json!({ "steps": steps }).to_string()).unwrap()
    }

    #[test]
    fn a_plan_is_a_checklist() {
        let p = plan(&[
            ("one", "done"),
            ("two", "in_progress"),
            ("three", "pending"),
        ]);
        assert_eq!(
            plan_lines(4, &p),
            "rig: [4] plan: 1 of 3 done\nrig:   [x] one\nrig:   [>] two\nrig:   [ ] three"
        );
        assert_eq!(
            plan_left(&p).unwrap(),
            "rig: plan: 1 of 3 done, left:\nrig:   [>] two\nrig:   [ ] three"
        );
    }

    #[test]
    fn a_finished_plan_leaves_nothing() {
        assert_eq!(plan_left(&plan(&[("one", "done")])), None);
    }

    #[test]
    fn a_plan_step_is_one_line_without_control_characters() {
        let p = plan(&[("a\nb\tc\r\u{1b}[2J", "in_progress")]);
        assert_eq!(
            plan_lines(1, &p),
            "rig: [1] plan: 0 of 1 done\nrig:   [>] a b c ?[2J"
        );
    }

    #[test]
    fn a_plan_the_tool_refuses_is_not_shown_as_one() {
        assert_eq!(parse_plan("{"), None);
        assert_eq!(parse_plan(r#"{"steps": []}"#), None);
    }

    #[test]
    fn a_tool_call_is_one_line_without_control_characters() {
        assert_eq!(show_arguments(r#"{"path":"a\u001b[2Jb"}"#), "a?[2Jb");
        assert_eq!(show_arguments(r#"{"command":"x\ty"}"#), "x\ty");
        // Not JSON, so nothing has escaped it.
        assert_eq!(show_arguments("{\u{1b}[2J"), "{?[2J");
        assert_eq!(
            tool_call_line(1, "read_file", r#"{"path":"\u001b[2J\u001b[Hnotes"}"#),
            "rig: [1] read_file: ?[2J?[Hnotes"
        );
        assert_eq!(
            tool_call_line(2, "x\u{1b}[1A\r\nrig: y", "{}"),
            "rig: [2] x?[1A  rig: y: {}"
        );
    }

    #[test]
    fn a_stop_is_one_line_without_control_characters() {
        let repetition = StopReason::Repetition {
            tool: "x\u{1b}[2J\ny".to_owned(),
            count: 3,
        };
        assert_eq!(
            stopped_line(&repetition),
            "rig: stopped: repetition: the same x?[2J y call gave the same result 3 times"
        );
        let api = StopReason::Api(ApiError::Fatal {
            status: 400,
            code: None,
            message: "bad\u{1b}[1A".to_owned(),
        });
        assert_eq!(
            stopped_line(&api),
            "rig: stopped: model API error: 400: bad?[1A"
        );
    }

    #[test]
    fn a_shell_command_shows_how_it_ended() {
        let ended = "exit status: 1\nstdout: (empty)\nstderr:\nls: no such file";
        assert_eq!(
            shell_line(3, ended).unwrap(),
            format!(
                "rig: [3] shell: exit status: 1 ({} bytes to the model)",
                ended.len()
            )
        );
        assert_eq!(
            shell_line(1, "killed after 30 s\nstdout: (empty)\nstderr: (empty)").unwrap(),
            "rig: [1] shell: killed after 30 s (49 bytes to the model)"
        );
        assert_eq!(
            shell_line(1, "error: cannot run /bin/sh: gone").unwrap(),
            "rig: [1] shell: error: cannot run /bin/sh: gone (31 bytes to the model)"
        );
    }

    #[test]
    fn a_command_that_was_not_allowed_shows_nothing() {
        assert_eq!(shell_line(1, DECLINED), None);
        assert_eq!(shell_line(1, CANNOT_ASK), None);
        assert_eq!(shell_line(1, NOT_RUN), None);
    }
}
