//! `rig` without a task: one task after another in the same conversation (D35-D46;
//! plans/m4.md, "The prompt loop").

use std::io::{self, Write};

use rig::agent::{Outcome, StopReason};
use rig::platform::terminal::{Input, read_task};
use rig::platform::{CTRL_C, Terminal, catch_interrupt};

use crate::show::{full_line, too_long_line};
use crate::{EXIT_ANSWER, EXIT_USAGE, Runner};

/// Prompts and runs tasks until Ctrl-D. The exit code says whether rig could go on until
/// then, whatever became of the tasks.
pub fn run(runner: &mut Runner) -> u8 {
    eprintln!("rig: interactive; Ctrl-C stops a task, Ctrl-D leaves");
    let max = runner.agent.limits.max_task;
    // Once the conversation is full no task can run, and adding more would only make it
    // grow without end.
    let mut full = false;
    loop {
        // For the prompt and the task after it: Ctrl-C raises the flag once, and the next
        // one ends rig. Not again before the task, which would lose a Ctrl-C in between.
        if let Err(e) = catch_interrupt() {
            eprintln!("rig: cannot catch Ctrl-C: {e}");
            return EXIT_USAGE;
        }
        eprint!("rig> ");
        let _ = io::stderr().flush();
        match read_task(&mut Terminal::stdin(&CTRL_C), max) {
            Ok(Input::Task(_)) if full => eprintln!("{}", full_line(runner.session.is_some())),
            Ok(Input::Task(task)) => {
                if let Outcome::Stopped(StopReason::HistoryLimit { .. }) = runner.run(&task) {
                    full = true;
                    eprintln!("{}", full_line(runner.session.is_some()));
                }
            }
            Ok(Input::Empty) => {}
            Ok(Input::TooLong) => eprintln!("{}", too_long_line(max)),
            // The `^C` or the prompt is still on the line.
            Ok(Input::Interrupted) => eprintln!(),
            Ok(Input::End) => {
                eprintln!();
                return EXIT_ANSWER;
            }
            Err(e) => {
                eprintln!("\nrig: cannot read the terminal: {e}");
                return EXIT_USAGE;
            }
        }
    }
}
