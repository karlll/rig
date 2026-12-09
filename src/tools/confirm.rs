//! Asking the user before a tool acts (D16, D21): a `Request` says what would happen, a
//! `Confirm` answers it with a `Decision`. The tools turn a decision other than `Yes` into
//! one of the result texts here, so the model can tell a refusal from no one to ask.

use std::cell::RefCell;

/// The shell's result when the user says no.
pub const DECLINED: &str = "error: the user declined to run this command";

/// The shell's result when there is no one to ask (stdin is not a terminal), so that the
/// model does not take it for the user's refusal, and knows no shell command will run.
pub const CANNOT_ASK: &str = "error: not run: rig cannot ask the user to confirm commands \
(stdin is not a terminal), so no shell command can run in this run";

/// The file tools' result when the user says no.
pub const DECLINED_WRITE: &str = "error: the user declined this change";

/// The file tools' result when there is no one to ask.
pub const CANNOT_ASK_WRITE: &str = "error: not changed: rig cannot ask the user to confirm \
file changes (stdin is not a terminal), so no file can be written in this run";

/// What a tool asks the user to allow. Every text in it comes from the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request<'r> {
    /// Run a shell command line.
    Command { command: &'r str },
    /// Write a whole file. `replaces` is the old file's size, `None` for a new file.
    Write {
        path: &'r str,
        replaces: Option<u64>,
        content: &'r str,
    },
    /// Replace `old_text` with `new_text` in a file.
    Edit {
        path: &'r str,
        old_text: &'r str,
        new_text: &'r str,
    },
}

/// What the user (or the absence of one) said about a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Go ahead.
    Yes,
    /// The user refused.
    No,
    /// The user could not be asked; nothing happens.
    CannotAsk,
}

impl From<bool> for Decision {
    fn from(yes: bool) -> Decision {
        if yes { Decision::Yes } else { Decision::No }
    }
}

/// Asks the user whether a request may go ahead.
pub trait Confirm {
    /// The time spent here is not counted against max_time (D16).
    fn confirm(&mut self, request: &Request) -> Decision;
}

/// Several tools asking through one `Confirm` (the terminal is one): each holds a
/// `&RefCell` of it. Asking never calls back into a tool, so the borrow cannot clash.
impl<C: Confirm + ?Sized> Confirm for &RefCell<C> {
    fn confirm(&mut self, request: &Request) -> Decision {
        self.borrow_mut().confirm(request)
    }
}
